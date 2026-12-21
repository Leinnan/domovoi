//! The macOS encrypted store. The login Keychain holds only the encryption
//! key. After startup, credential operations use the key already in memory.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use domovoi_core::offline::drafts_key;
use domovoi_core::store::{KEY_ACTIVE, KEY_ENVIRONMENTS, KEY_LOCAL_AUTO, token_key};
use domovoi_remote::SecretKey;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use security_framework::os::macos::keychain::{SecKeychain, SecPreferencesDomain};

use super::{DEVICE_KEY_NAME, encode_hex, parse_secret_key, read_store_file};

const FILE_NAME: &str = "credentials.enc";
const PENDING_FILE_NAME: &str = ".credentials-pending.enc";
const FILE_HEADER: &[u8] = b"DOMOVOI\x01";
type Values = BTreeMap<String, String>;
type Result<T> = std::result::Result<T, StoreOpenError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreOpenError {
    KeychainUnavailable,
    InvalidData,
    FileUnavailable,
}

impl From<io::Error> for StoreOpenError {
    fn from(error: io::Error) -> Self {
        tracing::debug!(kind = ?error.kind(), "encrypted store file operation failed");
        Self::FileUnavailable
    }
}

pub(super) struct EncryptedStore {
    dir: PathBuf,
    key: LessSafeKey,
    // Keep the last authenticated values available if the file becomes
    // unreadable while the app is running. Writes require a fresh read.
    values: Mutex<Values>,
}

impl EncryptedStore {
    pub(super) fn open(dir: &Path, service: &str) -> Result<Self> {
        Self::open_with(
            dir,
            &LoginKeychain {
                service,
                legacy_service: service,
            },
        )
    }

    fn open_with(dir: &Path, keychain: &impl Keychain) -> Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let dir = dir.canonicalize()?;
        let _lock = lock_store(&dir)?;
        let path = dir.join(FILE_NAME);
        let pending = dir.join(PENDING_FILE_NAME);
        let account = encode_hex(digest(&SHA256, dir.as_os_str().as_bytes()).as_ref());
        let existing_key = keychain.read_key(&account)?;

        let (key, values) = if path.try_exists()? {
            let key = encryption_key(&existing_key.ok_or(StoreOpenError::InvalidData)?);
            let values = read_encrypted(&path, &key)?;
            (key, values)
        } else if let Some(raw_key) = existing_key {
            // A previous launch added its key and stopped before the rename.
            if !pending.try_exists()? {
                return Err(StoreOpenError::InvalidData);
            }
            let key = encryption_key(&raw_key);
            let values = read_encrypted(&pending, &key)?;
            commit_import(&dir, &pending, &path)?;
            (key, values)
        } else {
            let values = migrate_legacy(&dir, keychain)?;
            let raw_key = random_bytes()?;
            let key = encryption_key(&raw_key);
            write_encrypted(&dir, &pending, &key, &values)?;
            keychain.add_key(&account, &raw_key)?;
            commit_import(&dir, &pending, &path)?;
            (key, values)
        };
        Ok(Self {
            dir,
            key,
            values: Mutex::new(values),
        })
    }

    pub(super) fn load(&self, name: &str) -> Option<String> {
        let mut values = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match read_encrypted(&self.dir.join(FILE_NAME), &self.key) {
            Ok(latest) => *values = latest,
            Err(error) => tracing::warn!(?error, "using last readable encrypted store values"),
        }
        values.get(name).cloned()
    }

    pub(super) fn save(&self, name: &str, value: &str) -> bool {
        self.update(|values| {
            let changed = values.get(name).is_none_or(|old| old != value);
            if changed {
                values.insert(name.to_owned(), value.to_owned());
            }
            Ok(((), changed))
        })
        .is_ok()
    }

    pub(super) fn delete(&self, name: &str) -> bool {
        self.update(|values| Ok(((), values.remove(name).is_some())))
            .is_ok()
    }

    pub(super) fn device_key(&self) -> std::result::Result<SecretKey, String> {
        self.update(|values| {
            if let Some(value) = values.get(DEVICE_KEY_NAME) {
                let key = parse_secret_key(value).map_err(|_| StoreOpenError::InvalidData)?;
                return Ok((key, false));
            }
            let key = SecretKey::generate();
            values.insert(DEVICE_KEY_NAME.to_owned(), encode_hex(&key.to_bytes()));
            Ok((key, true))
        })
        .map_err(|error| format!("could not read or persist the device key ({error:?})"))
    }

    fn update<T>(&self, change: impl FnOnce(&mut Values) -> Result<(T, bool)>) -> Result<T> {
        let mut cached = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = (|| {
            let _lock = lock_store(&self.dir)?;
            let path = self.dir.join(FILE_NAME);
            let mut values = read_encrypted(&path, &self.key)?;
            let (result, changed) = change(&mut values)?;
            if changed {
                write_encrypted(&self.dir, &path, &self.key, &values)?;
            }
            *cached = values;
            Ok(result)
        })();
        if let Err(error) = &result {
            tracing::warn!(?error, "encrypted store update failed");
        }
        result
    }
}

fn lock_store(dir: &Path) -> io::Result<File> {
    // Lock a separate, stable file. The data file's inode changes on write.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(".credentials.lock"))?;
    file.lock()?;
    Ok(file)
}

fn commit_import(dir: &Path, pending: &Path, path: &Path) -> io::Result<()> {
    fs::rename(pending, path)?;
    File::open(dir)?.sync_all()
}

fn migrate_legacy(dir: &Path, keychain: &impl Keychain) -> Result<Values> {
    let mut values =
        read_store_file(&dir.join("store.json")).map_err(|_| StoreOpenError::InvalidData)?;
    values.retain(|name, _| !name.starts_with("cache:"));
    let import = |values: &mut Values, name: &str| -> Result<()> {
        if let Some(value) = keychain.read_legacy(name)? {
            values.insert(name.to_owned(), value);
        }
        Ok(())
    };
    for name in [
        KEY_ENVIRONMENTS,
        KEY_ACTIVE,
        DEVICE_KEY_NAME,
        KEY_LOCAL_AUTO,
        domovoi_core::sidebar::KEY_SIDEBAR_LAYOUT,
        domovoi_core::terminal::SPLIT_KEY,
    ] {
        import(&mut values, name)?;
    }
    let environments = values
        .get(KEY_ENVIRONMENTS)
        .map(|json| serde_json::from_str::<Vec<domovoi_core::model::Environment>>(json))
        .transpose()
        .map_err(|_| StoreOpenError::InvalidData)?
        .unwrap_or_default();
    for environment in environments {
        for name in [token_key(&environment.id), drafts_key(&environment.id)] {
            import(&mut values, &name)?;
        }
    }
    if let Some(value) = values.get(DEVICE_KEY_NAME) {
        parse_secret_key(value).map_err(|_| StoreOpenError::InvalidData)?;
    }
    Ok(values)
}

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| StoreOpenError::FileUnavailable)?;
    Ok(bytes)
}

fn encryption_key(raw_key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, raw_key).expect("a 32-byte AES-256 key"))
}

fn read_encrypted(path: &Path, key: &LessSafeKey) -> Result<Values> {
    let mut bytes = fs::read(path)?;
    let (header, encrypted) = bytes
        .split_at_mut_checked(FILE_HEADER.len())
        .ok_or(StoreOpenError::InvalidData)?;
    if header != FILE_HEADER {
        return Err(StoreOpenError::InvalidData);
    }
    let (nonce, ciphertext) = encrypted
        .split_at_mut_checked(NONCE_LEN)
        .ok_or(StoreOpenError::InvalidData)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| StoreOpenError::InvalidData)?;
    let plaintext = key
        .open_in_place(nonce, Aad::from(FILE_HEADER), ciphertext)
        .map_err(|_| StoreOpenError::InvalidData)?;
    serde_json::from_slice(plaintext).map_err(|_| StoreOpenError::InvalidData)
}

fn write_encrypted(dir: &Path, path: &Path, key: &LessSafeKey, values: &Values) -> Result<()> {
    let mut ciphertext = serde_json::to_vec(values).map_err(|_| StoreOpenError::InvalidData)?;
    let nonce = random_bytes::<NONCE_LEN>()?;
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(FILE_HEADER),
        &mut ciphertext,
    )
    .map_err(|_| StoreOpenError::FileUnavailable)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(FILE_HEADER)?;
    file.write_all(&nonce)?;
    file.write_all(&ciphertext)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

trait Keychain {
    fn read_key(&self, account: &str) -> Result<Option<[u8; 32]>>;
    fn add_key(&self, account: &str, key: &[u8; 32]) -> Result<()>;
    fn read_legacy(&self, name: &str) -> Result<Option<String>>;
}

struct LoginKeychain<'a> {
    service: &'a str,
    legacy_service: &'a str,
}

impl Keychain for LoginKeychain<'_> {
    fn read_key(&self, account: &str) -> Result<Option<[u8; 32]>> {
        let bytes = keychain_lookup(
            keyring::Entry::new(self.service, account).and_then(|entry| entry.get_secret()),
        )?;
        bytes
            .map(|value| value.try_into().map_err(|_| StoreOpenError::InvalidData))
            .transpose()
    }

    fn add_key(&self, account: &str, key: &[u8; 32]) -> Result<()> {
        // Add only. The key must never be replaced after creating a file.
        SecKeychain::default_for_domain(SecPreferencesDomain::User)
            .and_then(|keychain| keychain.add_generic_password(self.service, account, key))
            .map_err(|error| {
                tracing::debug!(
                    status = error.code(),
                    "adding the encrypted store key failed"
                );
                StoreOpenError::KeychainUnavailable
            })
    }

    fn read_legacy(&self, name: &str) -> Result<Option<String>> {
        keychain_lookup(
            keyring::Entry::new(self.legacy_service, name).and_then(|entry| entry.get_password()),
        )
    }
}

fn keychain_lookup<T>(result: keyring::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(keyring::Error::BadEncoding(_)) => Err(StoreOpenError::InvalidData),
        Err(_) => Err(StoreOpenError::KeychainUnavailable),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Barrier;

    use domovoi_core::model::Environment;

    use super::*;

    #[derive(Default)]
    struct TestKeychain {
        key: Cell<Option<[u8; 32]>>,
        legacy: Values,
        deny_key: Cell<bool>,
        deny_legacy: Cell<Option<&'static str>>,
        reads: Cell<usize>,
        legacy_reads: Cell<usize>,
        writes: Cell<usize>,
    }

    impl Keychain for TestKeychain {
        fn read_key(&self, _: &str) -> Result<Option<[u8; 32]>> {
            self.reads.set(self.reads.get() + 1);
            if self.deny_key.get() {
                return Err(StoreOpenError::KeychainUnavailable);
            }
            Ok(self.key.get())
        }

        fn add_key(&self, _: &str, key: &[u8; 32]) -> Result<()> {
            assert!(self.key.replace(Some(*key)).is_none());
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }

        fn read_legacy(&self, name: &str) -> Result<Option<String>> {
            self.legacy_reads.set(self.legacy_reads.get() + 1);
            if self.deny_legacy.get() == Some(name) {
                return Err(StoreOpenError::KeychainUnavailable);
            }
            Ok(self.legacy.get(name).cloned())
        }
    }

    #[test]
    fn imports_multiple_servers_and_uses_one_keychain_read_on_relaunch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let device = SecretKey::generate();
        let environments = ["first", "second"].map(|id| Environment {
            id: id.into(),
            label: id.into(),
            ..Default::default()
        });
        let env_json = serde_json::to_string(&environments).unwrap();
        let keychain = TestKeychain {
            legacy: Values::from([
                (KEY_ENVIRONMENTS.into(), env_json.clone()),
                (KEY_ACTIVE.into(), "second".into()),
                (DEVICE_KEY_NAME.into(), encode_hex(&device.to_bytes())),
                (KEY_LOCAL_AUTO.into(), "1".into()),
                (token_key("first"), "first-keychain-token".into()),
                (token_key("second"), "second-keychain-token".into()),
            ]),
            ..Default::default()
        };
        let old_file = path.join("store.json");
        let legacy_file = serde_json::to_vec(&Values::from([
            (KEY_ENVIRONMENTS.into(), "[]".into()),
            (token_key("first"), "fallback-token".into()),
            (drafts_key("second"), "legacy draft".into()),
        ]))
        .unwrap();
        fs::write(&old_file, &legacy_file).unwrap();

        let store = EncryptedStore::open_with(path, &keychain).unwrap();
        assert_eq!(store.load(KEY_ACTIVE).as_deref(), Some("second"));
        assert_eq!(
            store.load(KEY_ENVIRONMENTS).as_deref(),
            Some(env_json.as_str())
        );
        assert_eq!(store.load(KEY_LOCAL_AUTO).as_deref(), Some("1"));
        assert_eq!(store.device_key().unwrap().to_bytes(), device.to_bytes());
        assert_eq!(fs::read(&old_file).unwrap(), legacy_file);
        assert_eq!(keychain.writes.get(), 1);
        drop(store);

        keychain.reads.set(0);
        keychain.legacy_reads.set(0);
        let store = EncryptedStore::open_with(path, &keychain).unwrap();
        for id in ["first", "second"] {
            assert_eq!(
                store.load(&token_key(id)).unwrap(),
                format!("{id}-keychain-token")
            );
        }
        assert_eq!(
            store.load(&drafts_key("second")).as_deref(),
            Some("legacy draft")
        );
        assert_eq!(store.device_key().unwrap().to_bytes(), device.to_bytes());
        assert!(store.save(KEY_ACTIVE, "first"));
        assert!(store.delete(&token_key("second")));
        assert_eq!(keychain.reads.get(), 1);
        assert_eq!(keychain.legacy_reads.get(), 0);
        assert_eq!(keychain.writes.get(), 1);
        let file = path.join(FILE_NAME);
        let encrypted = fs::read(&file).unwrap();
        let token = b"first-keychain-token";
        assert!(!encrypted.windows(token.len()).any(|window| window == token));
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let reopened = EncryptedStore::open_with(path, &keychain).unwrap();
        assert_eq!(reopened.load(KEY_ACTIVE).as_deref(), Some("first"));
        assert_eq!(reopened.load(&token_key("second")), None);
        assert_eq!(keychain.legacy_reads.get(), 0);
    }

    #[test]
    fn denial_preserves_existing_data_and_allows_explicit_retry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let legacy_file = path.join("store.json");
        let data = br#"{"activeEnvironment":"saved"}"#;
        fs::write(&legacy_file, data).unwrap();
        let keychain = TestKeychain::default();
        keychain.deny_legacy.set(Some(KEY_ACTIVE));

        assert_eq!(
            EncryptedStore::open_with(path, &keychain).err(),
            Some(StoreOpenError::KeychainUnavailable)
        );
        assert!(!path.join(FILE_NAME).exists());
        assert!(!path.join(PENDING_FILE_NAME).exists());
        assert_eq!(keychain.writes.get(), 0);
        assert_eq!(fs::read(&legacy_file).unwrap(), data);

        keychain.deny_legacy.set(None);
        let opened = EncryptedStore::open_with(path, &keychain).unwrap();
        assert_eq!(opened.load(KEY_ACTIVE).as_deref(), Some("saved"));
        let bytes = fs::read(path.join(FILE_NAME)).unwrap();
        keychain.deny_key.set(true);
        keychain.legacy_reads.set(0);

        assert_eq!(
            EncryptedStore::open_with(path, &keychain).err(),
            Some(StoreOpenError::KeychainUnavailable)
        );
        assert_eq!(keychain.legacy_reads.get(), 0);
        assert_eq!(fs::read(path.join(FILE_NAME)).unwrap(), bytes);
        keychain.deny_key.set(false);
        assert_eq!(
            EncryptedStore::open_with(path, &keychain)
                .unwrap()
                .load(KEY_ACTIVE)
                .as_deref(),
            Some("saved")
        );
    }

    #[test]
    fn resumes_interrupted_import_on_either_side_of_key_creation() {
        for key_created in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path();
            let raw_key = [17; 32];
            let pending = path.join(PENDING_FILE_NAME);
            let values = Values::from([(KEY_ACTIVE.into(), "from pending".into())]);
            write_encrypted(path, &pending, &encryption_key(&raw_key), &values).unwrap();
            let keychain = TestKeychain {
                key: Cell::new(key_created.then_some(raw_key)),
                legacy: Values::from([(KEY_ACTIVE.into(), "from legacy".into())]),
                ..Default::default()
            };
            let store = EncryptedStore::open_with(path, &keychain).unwrap();
            let expected = if key_created {
                "from pending"
            } else {
                "from legacy"
            };
            assert_eq!(store.load(KEY_ACTIVE).as_deref(), Some(expected));
            assert_eq!(keychain.writes.get(), usize::from(!key_created));
            assert_eq!(keychain.legacy_reads.get() == 0, key_created);
            assert_eq!(keychain.reads.get(), 1);
            assert!(path.join(FILE_NAME).exists());
            assert!(!pending.exists());
        }
    }

    #[test]
    fn refuses_to_reset_when_encrypted_data_is_damaged_or_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let keychain = TestKeychain::default();
        let store = EncryptedStore::open_with(path, &keychain).unwrap();
        let saved_device = store.device_key().unwrap();
        let file = path.join(FILE_NAME);
        let mut bytes = fs::read(&file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&file, &bytes).unwrap();
        keychain.legacy_reads.set(0);

        assert_eq!(
            EncryptedStore::open_with(path, &keychain).err(),
            Some(StoreOpenError::InvalidData)
        );
        assert_eq!(
            store.load(DEVICE_KEY_NAME).unwrap(),
            encode_hex(&saved_device.to_bytes())
        );
        assert!(store.device_key().is_err());
        assert!(!store.save(KEY_ACTIVE, "new server"));
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_file(&file).unwrap();
        assert_eq!(
            EncryptedStore::open_with(path, &keychain).err(),
            Some(StoreOpenError::InvalidData)
        );
        assert_eq!(keychain.legacy_reads.get(), 0);
        assert_eq!(keychain.writes.get(), 1);
    }

    #[test]
    fn concurrent_instances_keep_both_updates_and_one_device_identity() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = TestKeychain::default();
        let first = EncryptedStore::open_with(dir.path(), &keychain).unwrap();
        let second = EncryptedStore::open_with(dir.path(), &keychain).unwrap();
        let start = Barrier::new(2);
        std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                start.wait();
                assert!(first.save(&token_key("first"), "one"));
                first.device_key().unwrap().to_bytes()
            });
            let two = scope.spawn(|| {
                start.wait();
                assert!(second.save(&token_key("second"), "two"));
                second.device_key().unwrap().to_bytes()
            });
            assert_eq!(one.join().unwrap(), two.join().unwrap());
        });
        assert_eq!(second.load(&token_key("first")).as_deref(), Some("one"));
        assert_eq!(first.load(&token_key("second")).as_deref(), Some("two"));
    }
}
