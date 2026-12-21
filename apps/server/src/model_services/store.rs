//! Where model services are kept: `model-services.json` for what they are,
//! the server secret store for their keys.
//!
//! The file is versioned (`{"version": 2, "defaults": …, "services": […]}`);
//! the bare array the first release wrote is read as version 1 and rewritten
//! on the next change. Writes are atomic, readable by this user only, and
//! serialised by a lock file, so the server and an offline
//! `domovoi-server services` cannot interleave. Reads come from a cache that
//! is checked against the file's size and modification time.

use domovoi_model::typed::{
    ModelServiceAnthropicEndpoint, ModelServiceAuth, ModelServiceCheck,
    ModelServiceCredentialPolicy, ModelServiceDefaults, ModelServiceEndpoints, ModelServiceModel,
    ModelServiceResponsesEndpoint,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub const FILE: &str = "model-services.json";
const LOCK: &str = "model-services.lock";
pub const VERSION: u32 = 2;

/// A connection check as it is remembered: valid only for the revision and
/// key it was made with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCheck {
    pub check: ModelServiceCheck,
    pub revision: u64,
    /// SHA-256 of the key it was made with; empty when there was none.
    pub credential: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_version: Option<u64>,
    #[serde(default = "one")]
    pub revision: u64,
    pub endpoints: ModelServiceEndpoints,
    pub models: Vec<ModelServiceModel>,
    #[serde(default)]
    pub credential_policy: ModelServiceCredentialPolicy,
    /// The last connection check per agent driver.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<String, StoredCheck>,
    /// Claude Code's state directory when it is not the standard one (work
    /// migrated from before services kept it where it was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_state_dir: Option<PathBuf>,
}

fn one() -> u64 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFile {
    pub version: u32,
    #[serde(default)]
    pub defaults: ModelServiceDefaults,
    #[serde(default)]
    pub services: Vec<Stored>,
}

impl StoredFile {
    pub fn find(&self, id: &str) -> Option<&Stored> {
        self.services.iter().find(|s| s.id == id)
    }
}

/// The first release's file: one service per agent, as a bare array.
#[derive(Deserialize)]
struct V1 {
    id: String,
    driver: String,
    label: String,
    endpoint: String,
    #[serde(default)]
    models: Vec<ModelServiceModel>,
    #[serde(default = "one")]
    revision: u64,
}

impl From<V1> for Stored {
    fn from(old: V1) -> Stored {
        let mut endpoints = ModelServiceEndpoints::default();
        if old.driver == super::CLAUDE {
            endpoints.anthropic = Some(ModelServiceAnthropicEndpoint {
                url: old.endpoint,
                auth: ModelServiceAuth::Bearer,
                ..Default::default()
            });
        } else {
            endpoints.responses = Some(ModelServiceResponsesEndpoint { url: old.endpoint });
        }
        Stored {
            id: old.id,
            label: old.label,
            preset_id: None,
            preset_version: None,
            revision: old.revision,
            endpoints,
            models: old.models,
            credential_policy: ModelServiceCredentialPolicy::Required,
            checks: BTreeMap::new(),
            claude_state_dir: None,
        }
    }
}

/// Parses the file's text, of any version this build reads.
pub fn parse(text: &str) -> Result<StoredFile, String> {
    if text.trim_start().starts_with('[') {
        let old: Vec<V1> = serde_json::from_str(text)
            .map_err(|e| format!("model-services.json could not be read: {e}"))?;
        return Ok(StoredFile {
            version: VERSION,
            defaults: ModelServiceDefaults::default(),
            services: old.into_iter().map(Stored::from).collect(),
        });
    }
    let file: StoredFile = serde_json::from_str(text)
        .map_err(|e| format!("model-services.json could not be read: {e}"))?;
    if file.version > VERSION {
        return Err(format!(
            "model-services.json is version {}, newer than this server reads ({VERSION}).",
            file.version
        ));
    }
    Ok(file)
}

fn secret_name(id: &str) -> String {
    format!("model-service-{}", crate::util::sha256_hex(id.as_bytes()))
}

/// The fingerprint a check remembers its key by.
pub fn fingerprint(credential: Option<&str>) -> String {
    credential
        .map(|key| crate::util::sha256_hex(key.trim().as_bytes()))
        .unwrap_or_default()
}

/// A change to a service's key, applied with the file write and undone if it fails.
pub enum CredentialChange {
    Set(String, String),
    Remove(String),
}

/// What the server knows of its services at one moment.
#[derive(Clone)]
pub struct Snapshot {
    pub file: Arc<StoredFile>,
    credentials: Arc<HashMap<String, String>>,
}

impl Snapshot {
    pub fn credential(&self, id: &str) -> Option<&str> {
        self.credentials.get(id).map(String::as_str)
    }
}

struct Cached {
    stamp: Option<(SystemTime, u64)>,
    snapshot: Snapshot,
}

/// One server home's services.
pub struct Registry {
    dir: PathBuf,
    cache: Mutex<Option<Cached>>,
    writing: Mutex<()>,
    /// Bumped when a key changes: processes started with the old key are
    /// replaced, conversations continue.
    generations: Mutex<HashMap<String, u64>>,
}

static REGISTRIES: Mutex<Option<HashMap<PathBuf, Arc<Registry>>>> = Mutex::new(None);

/// The registry for a server home's data directory.
pub fn at(userdata: &Path) -> Arc<Registry> {
    let mut all = REGISTRIES.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_with(HashMap::new)
        .entry(userdata.to_path_buf())
        .or_insert_with(|| {
            Arc::new(Registry {
                dir: userdata.to_path_buf(),
                cache: Mutex::new(None),
                writing: Mutex::new(()),
                generations: Mutex::new(HashMap::new()),
            })
        })
        .clone()
}

impl Registry {
    fn file(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = std::fs::metadata(self.file()).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn read(&self) -> Result<StoredFile, String> {
        match std::fs::read_to_string(self.file()) {
            Ok(text) => parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(StoredFile {
                version: VERSION,
                ..Default::default()
            }),
            Err(e) => Err(format!("Could not read model services: {e}")),
        }
    }

    fn credentials(&self, file: &StoredFile) -> HashMap<String, String> {
        file.services
            .iter()
            .filter_map(|s| {
                let key = crate::secrets::server_secret(&self.dir, &secret_name(&s.id))
                    .ok()
                    .flatten()?;
                Some((s.id.clone(), key))
            })
            .collect()
    }

    /// The current services and keys. A file that cannot be read is an
    /// error, not an empty list, so nothing is saved over it.
    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let stamp = self.stamp();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = cache.as_ref()
            && cached.stamp.is_some()
            && cached.stamp == stamp
        {
            return Ok(cached.snapshot.clone());
        }
        let file = self.read()?;
        let snapshot = Snapshot {
            credentials: Arc::new(self.credentials(&file)),
            file: Arc::new(file),
        };
        *cache = Some(Cached {
            stamp,
            snapshot: snapshot.clone(),
        });
        Ok(snapshot)
    }

    pub fn generation(&self, id: &str) -> u64 {
        *self
            .generations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .unwrap_or(&1)
    }

    fn bump(&self, id: &str) {
        *self
            .generations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_owned())
            .or_insert(1) += 1;
    }

    /// Changes the stored services under the lock, from the file as it is
    /// now. `change` returns its result and the key changes to make; the
    /// file is written only if it changed, and the keys are put back if the
    /// write fails.
    pub fn update<T>(
        &self,
        change: impl FnOnce(&mut StoredFile, &Snapshot) -> Result<(T, Vec<CredentialChange>), String>,
    ) -> Result<T, String> {
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("Could not save model services: {e}"))?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join(LOCK))
            .map_err(|e| format!("Could not lock model services: {e}"))?;
        lock.lock()
            .map_err(|e| format!("Could not lock model services: {e}"))?;
        // Fresh from disk: another process may have written since the cache.
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let before = self.snapshot()?;
        let mut file = (*before.file).clone();
        let (result, credentials) = change(&mut file, &before)?;
        file.version = VERSION;
        let mut undo = Vec::new();
        let mut failed = None;
        for change in &credentials {
            let (id, outcome) = match change {
                CredentialChange::Set(id, key) => (
                    id,
                    crate::secrets::set_server_secret(&self.dir, &secret_name(id), key),
                ),
                CredentialChange::Remove(id) => (
                    id,
                    crate::secrets::remove_server_secret(&self.dir, &secret_name(id)),
                ),
            };
            match outcome {
                Ok(()) => undo.push((id.clone(), before.credential(id).map(str::to_owned))),
                Err(e) => {
                    failed = Some(format!("Could not store the API key: {e}"));
                    break;
                }
            }
        }
        let written = match failed {
            Some(error) => Err(error),
            None if file == *before.file => Ok(()),
            None => self.write(&file),
        };
        if let Err(error) = written {
            // The stored metadata and the keys must describe the same services.
            for (id, old) in undo {
                let _ = match old {
                    Some(key) => {
                        crate::secrets::set_server_secret(&self.dir, &secret_name(&id), &key)
                    }
                    None => crate::secrets::remove_server_secret(&self.dir, &secret_name(&id)),
                };
            }
            *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Err(error);
        }
        let now = self.credentials(&file);
        for (id, old) in &undo {
            if now.get(id).map(String::as_str) != old.as_deref() {
                self.bump(id);
            }
        }
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(result)
    }

    fn write(&self, file: &StoredFile) -> Result<(), String> {
        use std::io::Write;
        let path = self.file();
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
        let result = crate::util::create_private(&tmp, false)
            .and_then(|mut out| {
                out.write_all(text.as_bytes())?;
                out.sync_all()
            })
            .and_then(|()| std::fs::rename(&tmp, &path));
        result.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Could not save model services: {e}")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-store-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_first_releases_array_is_read_as_endpoints() {
        let file = parse(
            r#"[
                {"id":"a","driver":"codex","label":"DeepSeek","endpoint":"https://api.deepseek.com","protocol":"responses","models":[{"id":"m","label":"M"}],"revision":3},
                {"id":"b","driver":"claudeAgent","label":"GLM","endpoint":"https://api.z.ai/api/anthropic","protocol":"anthropic","models":[{"id":"glm","label":"GLM"}]}
            ]"#,
        )
        .unwrap();
        assert_eq!(file.version, VERSION);
        let a = file.find("a").unwrap();
        assert_eq!(a.revision, 3);
        assert_eq!(
            a.endpoints.responses.as_ref().unwrap().url,
            "https://api.deepseek.com"
        );
        assert!(a.endpoints.anthropic.is_none());
        let b = file.find("b").unwrap();
        assert_eq!(b.revision, 1);
        assert!(b.endpoints.anthropic.is_some());
        assert!(b.endpoints.responses.is_none());
    }

    #[test]
    fn an_unreadable_file_is_an_error_not_an_empty_list() {
        let dir = temp();
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        let registry = at(&dir);
        assert!(registry.snapshot().is_err());
        assert!(registry.update(|_, _| Ok(((), vec![]))).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join(FILE)).unwrap(),
            "{ not json"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_version_is_not_overwritten() {
        assert!(parse(r#"{"version": 99, "services": []}"#).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_readable_by_this_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp();
        at(&dir)
            .update(|file, _| {
                file.defaults.codex = Some(domovoi_model::typed::ModelServiceRef::native());
                Ok(((), vec![]))
            })
            .unwrap();
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
