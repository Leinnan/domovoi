//! Git LFS files in a workspace: pointer files (spec v1), the repository's
//! local object cache, and fetching one object with git-lfs.
//!
//! Reading never runs git-lfs, its filters, remotes or credentials: an object
//! already in the cache is read from `<git common dir>/<lfs.storage>/objects`.
//! Only `fetch`, which a user asks for, reaches the network.

use crate::{process, util::sha256_hex};
use domovoi_model::typed::LfsObjectState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::fs::{self, File};
use tokio::io::AsyncReadExt;

const LFS_CACHE_TTL: Duration = Duration::from_secs(30);

fn lfs_repo_cache() -> &'static Mutex<HashMap<PathBuf, (Instant, bool)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (Instant, bool)>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Drops cached `.gitattributes` LFS checks for `root`.
pub fn invalidate_cache(root: &Path) {
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let mut cache = lfs_repo_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.retain(|k, _| k != root && k != &canonical && !k.starts_with(&canonical));
}

/// Fast check before spawning `git check-attr`: returns true only if some
/// `.gitattributes` between `directory` and the top of the repository `root` is
/// in (or `info/attributes`) mentions `filter=lfs`. Cached per directory for 30s and
/// invalidated by the workspace watcher on `.gitattributes` changes.
pub fn repo_may_use_lfs(root: &Path, directory: &Path) -> bool {
    let key = directory.to_owned();
    if let Some((at, may)) = lfs_repo_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        && at.elapsed() < LFS_CACHE_TTL
    {
        return *may;
    }
    let contains_lfs = |p: &Path| {
        std::fs::read_to_string(p)
            .map(|text| text.contains("filter=lfs"))
            .unwrap_or(false)
    };
    // A project may be a folder of its repository.
    let root = root
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .unwrap_or(root);
    let mut found = false;
    let mut dir = Some(directory);
    while let Some(d) = dir {
        if contains_lfs(&d.join(".gitattributes")) {
            found = true;
            break;
        }
        if d == root {
            break;
        }
        dir = d.parent();
    }
    if !found {
        let dot_git = root.join(".git");
        let git_dir = if dot_git.is_dir() {
            Some(dot_git)
        } else if dot_git.is_file() {
            std::fs::read_to_string(&dot_git).ok().and_then(|s| {
                let target = s.strip_prefix("gitdir:")?.trim();
                let p = Path::new(target);
                Some(if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    root.join(p)
                })
            })
        } else {
            None
        };
        if let Some(gd) = git_dir {
            if contains_lfs(&gd.join("info/attributes")) {
                found = true;
            } else if let Ok(common) = std::fs::read_to_string(gd.join("commondir")) {
                let common_dir = gd.join(common.trim());
                if contains_lfs(&common_dir.join("info/attributes")) {
                    found = true;
                }
            }
        }
    }
    let mut cache = lfs_repo_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= 1024 {
        cache.clear();
    }
    cache.insert(key, (Instant::now(), found));
    found
}

/// A pointer file is shorter than this.
pub const POINTER_LIMIT: usize = 1024;
const VERSION: &str = "version https://git-lfs.github.com/spec/v1";
/// A local git command: a path, a config value, an attribute.
const LOCAL_GIT: Duration = Duration::from_secs(5);

/// What a pointer file names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pointer {
    /// SHA-256 of the object, 64 lowercase hex digits.
    pub oid: String,
    pub size: u64,
    /// The pointer lists Git LFS extensions (`ext-0-name sha256:…`): the
    /// cache holds the object as they transformed it.
    pub extensions: bool,
}

impl Pointer {
    /// The pointer file's text, as git-lfs writes it (without extensions).
    pub fn text(&self) -> String {
        format!("{VERSION}\noid sha256:{}\nsize {}\n", self.oid, self.size)
    }
}

/// The pointer `bytes` are, if they are one: the version line, then
/// `ext-N-name sha256:<hex>` lines in order, `oid sha256:<hex>` and
/// `size <digits>`, and nothing after.
pub fn parse_pointer(bytes: &[u8]) -> Option<Pointer> {
    if bytes.len() >= POINTER_LIMIT || !bytes.starts_with(VERSION.as_bytes()) {
        return None;
    }
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    if lines.next()? != VERSION {
        return None;
    }
    let mut line = lines.next()?;
    let mut extensions = false;
    let mut previous: Option<&str> = None;
    while let Some(ext) = line.strip_prefix("ext-") {
        let (key, value) = ext.split_once(' ')?;
        let (priority, name) = key.split_once('-')?;
        let valid = priority.len() == 1
            && priority.bytes().all(|b| b.is_ascii_digit())
            && !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && value.strip_prefix("sha256:").is_some_and(is_oid)
            && previous.is_none_or(|p| p < key);
        if !valid {
            return None;
        }
        previous = Some(key);
        extensions = true;
        line = lines.next()?;
    }
    let oid = line.strip_prefix("oid sha256:").filter(|oid| is_oid(oid))?;
    let size = lines.next()?.strip_prefix("size ")?;
    if lines.next().is_some() || size.is_empty() || !size.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Pointer {
        oid: oid.to_owned(),
        size: size.parse().ok()?,
        extensions,
    })
}

fn is_oid(oid: &str) -> bool {
    oid.len() == 64
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The first bytes of the file at `path`: enough to tell a pointer file.
pub async fn head(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .await?
        .take(POINTER_LIMIT as u64)
        .read_to_end(&mut bytes)
        .await?;
    Ok(bytes)
}

/// `git` in `directory`, run to its end within `LOCAL_GIT`.
async fn git(directory: &Path, args: &[&str]) -> Option<std::process::Output> {
    let mut command = process::git(directory);
    command.args(args);
    process::output(command, LOCAL_GIT).await.ok()
}

/// The repository's folder shared by its worktrees (`--git-common-dir`) and
/// what `lfs.storage` is set to there, if anything.
async fn common_dir_and_storage(directory: &Path) -> Option<(PathBuf, Option<String>)> {
    let path = directory.to_string_lossy().into_owned();
    let read = crate::gix_repo::read(&path, |repo| {
        Ok((
            crate::gix_repo::common_dir(repo),
            crate::gix_repo::config_value(repo, "lfs.storage"),
        ))
    })
    .await;
    if let Ok(found) = read {
        return Some(found);
    }
    let common = git(
        directory,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await?;
    if !common.status.success() {
        return None;
    }
    let common = PathBuf::from(crate::util::without_line_ending(
        std::str::from_utf8(&common.stdout).ok()?,
    ));
    let storage = git(directory, &["config", "--null", "--get", "lfs.storage"]).await?;
    let storage = match storage.status.code()? {
        0 => Some(
            std::str::from_utf8(storage.stdout.strip_suffix(b"\0")?)
                .ok()?
                .to_owned(),
        ),
        1 => None,
        _ => return None,
    };
    Some((common, storage))
}

/// The object store of the repository `directory` is in. Linked worktrees
/// share the main checkout's; `lfs.storage` moves it.
async fn store(directory: &Path) -> Option<PathBuf> {
    let (common, storage) = common_dir_and_storage(directory).await?;
    if !common.is_absolute() {
        return None;
    }
    let storage = match storage {
        Some(storage) => common.join(storage),
        None => common.join("lfs"),
    };
    fs::canonicalize(storage.join("objects")).await.ok()
}

/// Where the cached object `oid` is, if it is there: a file inside the store.
async fn cached(directory: &Path, oid: &str) -> Option<PathBuf> {
    let store = store(directory).await?;
    let object = fs::canonicalize(store.join(&oid[..2]).join(&oid[2..4]).join(oid))
        .await
        .ok()?;
    (object.starts_with(&store) && fs::metadata(&object).await.ok()?.is_file()).then_some(object)
}

/// The object `pointer` names, read from the cache of the repository
/// `directory` is in and checked against its size and SHA-256, or why not:
/// `limit` bounds what is read.
pub async fn read_object(
    directory: &Path,
    pointer: &Pointer,
    limit: u64,
) -> Result<Vec<u8>, LfsObjectState> {
    if pointer.extensions {
        return Err(LfsObjectState::Unsupported);
    }
    let object = cached(directory, &pointer.oid)
        .await
        .ok_or(LfsObjectState::Missing)?;
    if pointer.size > limit {
        return Err(LfsObjectState::TooLarge);
    }
    let mut contents = Vec::new();
    let file = File::open(object)
        .await
        .map_err(|_| LfsObjectState::Missing)?;
    file.take(pointer.size + 1)
        .read_to_end(&mut contents)
        .await
        .map_err(|_| LfsObjectState::Mismatch)?;
    if contents.len() as u64 != pointer.size || sha256_hex(&contents) != pointer.oid {
        return Err(LfsObjectState::Mismatch);
    }
    Ok(contents)
}

/// Whether a `.gitattributes` rule puts `name` (a file in `directory`) in
/// Git LFS. `false` outside a repository.
pub async fn tracked(directory: &Path, name: &str) -> bool {
    let Some(out) = git(directory, &["check-attr", "-z", "filter", "--", name]).await else {
        return false;
    };
    // `<path>\0filter\0<value>\0`
    out.status.success() && out.stdout.split(|&b| b == 0).nth(2) == Some(b"lfs".as_slice())
}

/// Downloads the object `pointer` names into the cache of the repository
/// `directory` is in, with git-lfs and the repository's remote and
/// credentials (`git lfs smudge`: the working tree is left as it is), then
/// checks the cached object. `name` is the file's, for git-lfs's messages.
pub async fn fetch(
    directory: &Path,
    name: &str,
    pointer: &Pointer,
) -> Result<LfsObjectState, String> {
    if pointer.extensions {
        return Ok(LfsObjectState::Unsupported);
    }
    if !git(directory, &["lfs", "version"])
        .await
        .is_some_and(|out| out.status.success())
    {
        return Err("Git LFS isn't installed on the server. Install it (https://git-lfs.com), then try again.".into());
    }
    // An empty directory: the hooks path (no hook runs) and the pointer
    // given to git-lfs on stdin.
    let scratch = std::env::temp_dir().join(format!("domovoi-lfs-{}", crate::util::new_uuid()));
    let result = async {
        fs::create_dir(&scratch).await.map_err(|e| e.to_string())?;
        let pointer_file = scratch.join("pointer");
        fs::write(&pointer_file, pointer.text())
            .await
            .map_err(|e| e.to_string())?;
        let stdin = std::fs::File::open(&pointer_file).map_err(|e| e.to_string())?;
        let hooks = format!("core.hooksPath={}", scratch.join("hooks").display());
        let mut command = process::git(directory);
        command
            .args(["-c", &hooks, "lfs", "smudge", "--", name])
            .env("GIT_LFS_SKIP_SMUDGE", "0")
            .stdin(stdin)
            .stdout(std::process::Stdio::null());
        let out = process::output(command, process::SLOW)
            .await
            .map_err(|e| format!("git lfs smudge: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let reason = stderr
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("git-lfs failed");
            return Err(format!("Git LFS couldn't fetch {name}: {reason}"));
        }
        Ok(())
    }
    .await;
    let _ = fs::remove_dir_all(&scratch).await;
    result?;
    Ok(match read_object(directory, pointer, u64::MAX).await {
        Ok(_) => LfsObjectState::Cached,
        Err(state) => state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_in_a_folder_takes_the_repository_s_attributes() {
        let top =
            std::env::temp_dir().join(format!("domovoi-lfs-top-{}", domovoi_sys::util::new_uuid()));
        let project = top.join("app");
        std::fs::create_dir_all(top.join(".git")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(top.join(".gitattributes"), "*.psd filter=lfs\n").unwrap();
        assert!(repo_may_use_lfs(&project, &project));
        let _ = std::fs::remove_dir_all(top);
    }

    const OID: &str = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";

    fn pointer(body: &str) -> Option<Pointer> {
        parse_pointer(format!("{VERSION}\n{body}").as_bytes())
    }

    #[test]
    fn a_pointer_is_its_version_oid_and_size() {
        assert_eq!(
            pointer(&format!("oid sha256:{OID}\nsize 12345\n")),
            Some(Pointer {
                oid: OID.into(),
                size: 12345,
                extensions: false
            })
        );
        // As `str::lines` reads them: no last newline, or CRLF.
        assert!(pointer(&format!("oid sha256:{OID}\nsize 1")).is_some());
        assert!(pointer(&format!("oid sha256:{OID}\r\nsize 1\r\n")).is_some());
        assert_eq!(
            parse_pointer(
                Pointer {
                    oid: OID.into(),
                    size: 7,
                    extensions: false
                }
                .text()
                .as_bytes()
            )
            .map(|p| p.size),
            Some(7)
        );
    }

    #[test]
    fn anything_else_is_no_pointer() {
        assert!(
            pointer(&format!("oid sha256:{}\nsize 1\n", OID.to_uppercase())).is_none(),
            "uppercase hex"
        );
        assert!(
            pointer(&format!("oid sha256:{}\nsize 1\n", &OID[1..])).is_none(),
            "short oid"
        );
        assert!(pointer(&format!("oid md5:{OID}\nsize 1\n")).is_none());
        assert!(pointer(&format!("oid sha256:{OID}\nsize -1\n")).is_none());
        assert!(pointer(&format!("oid sha256:{OID}\nsize \n")).is_none());
        assert!(
            pointer(&format!("oid sha256:{OID}\nsize 1\nextra 1\n")).is_none(),
            "a line after the size"
        );
        assert!(
            pointer(&format!("size 1\noid sha256:{OID}\n")).is_none(),
            "out of order"
        );
        assert!(
            parse_pointer(
                format!("version https://example.com/v1\noid sha256:{OID}\nsize 1\n").as_bytes()
            )
            .is_none()
        );
        let long = format!(
            "{VERSION}\noid sha256:{OID}\nsize 1\n{}",
            " ".repeat(POINTER_LIMIT)
        );
        assert!(
            parse_pointer(long.as_bytes()).is_none(),
            "1024 bytes or more"
        );
        assert!(parse_pointer(b"\x89PNG\r\n\x1a\n").is_none());
    }

    #[test]
    fn extensions_are_read_in_order() {
        let p = pointer(&format!(
            "ext-0-foo sha256:{OID}\next-1-bar sha256:{OID}\noid sha256:{OID}\nsize 3\n"
        ))
        .expect("a pointer");
        assert!(p.extensions);
        assert!(
            pointer(&format!(
                "ext-1-bar sha256:{OID}\next-0-foo sha256:{OID}\noid sha256:{OID}\nsize 3\n"
            ))
            .is_none(),
            "out of order"
        );
        assert!(pointer(&format!("ext-0-foo md5:{OID}\noid sha256:{OID}\nsize 3\n")).is_none());
        assert!(
            pointer(&format!(
                "ext-x-foo sha256:{OID}\noid sha256:{OID}\nsize 3\n"
            ))
            .is_none()
        );
    }

    /// `git` in `dir`, with no settings but the repository's own.
    fn git_in(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[tokio::test]
    async fn the_store_is_in_the_shared_folder_or_where_lfs_storage_says() {
        let root = std::env::temp_dir().join(format!("domovoi-lfs-{}", crate::util::new_uuid()));
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join(".git/lfs/objects")).unwrap();
        git_in(&repo, &["init", "-q", "-b", "main"]);
        git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let linked = root.join("linked");
        git_in(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "wt",
                linked.to_str().unwrap(),
            ],
        );
        let shared = std::fs::canonicalize(repo.join(".git/lfs/objects")).unwrap();
        // The same store from the main checkout, a folder of it, and a linked worktree.
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        for dir in [&repo, &repo.join("sub"), &linked] {
            assert_eq!(store(dir).await, Some(shared.clone()), "{dir:?}");
        }
        // A storage folder is taken from the shared folder.
        std::fs::create_dir_all(repo.join(".git/elsewhere/objects")).unwrap();
        git_in(&repo, &["config", "lfs.storage", "elsewhere"]);
        let moved = std::fs::canonicalize(repo.join(".git/elsewhere/objects")).unwrap();
        for dir in [&repo, &linked] {
            assert_eq!(store(dir).await, Some(moved.clone()), "{dir:?}");
        }
        // Outside a repository there is none.
        assert_eq!(store(&root).await, None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
