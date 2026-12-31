//! Git queries behind the `vcs.*` / `subscribeVcs*` RPCs.
//!
//! Reads of refs, config and history are made with gix (`gix_repo`), and
//! fall back to the `git` CLI when gix has no answer. Diffs, the list of
//! untracked files and everything that changes a repository use the CLI.

use crate::gix_repo;
use domovoi_model::typed::{
    RepositoryIdentity, RepositoryIdentityLocator, SourceControlProviderInfo, VcsBranchChanges,
    VcsBranchStatus, VcsListRefsResult, VcsRef, VcsStatusLocal, VcsStatusRemote, VcsWorkingTree,
    VcsWorkingTreeFile,
};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const UNTRACKED_LINE_SCAN_LIMIT: u64 = 2 * 1024 * 1024;
const UNTRACKED_CACHE_MAX: usize = 4096;

#[derive(Clone, Copy)]
struct UntrackedLineCacheEntry {
    size: u64,
    mtime: Option<SystemTime>,
    lines: u64,
}

fn untracked_line_cache() -> &'static Mutex<HashMap<PathBuf, UntrackedLineCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, UntrackedLineCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Counts lines in an untracked file on a blocking thread without reading
/// binaries or multi-megabyte files into UTF-8 Strings. Cached by `(size, mtime)`.
pub fn count_untracked_lines_fast(path: &Path) -> u64 {
    use std::io::Read;
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if !meta.is_file() {
        return 0;
    }
    let size = meta.len();
    if size == 0 || size > UNTRACKED_LINE_SCAN_LIMIT {
        return 0;
    }
    let mtime = meta.modified().ok();
    if let Some(hit) = untracked_line_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(path)
        && hit.size == size
        && hit.mtime == mtime
    {
        return hit.lines;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut buf = [0u8; 16 * 1024];
    let mut first = true;
    let mut lines: u64 = 0;
    let mut last_byte: Option<u8> = None;
    loop {
        let Ok(n) = file.read(&mut buf) else {
            return 0;
        };
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if first {
            let probe = &chunk[..chunk.len().min(8192)];
            if memchr::memchr(0, probe).is_some() {
                let mut cache = untracked_line_cache()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if cache.len() >= UNTRACKED_CACHE_MAX {
                    cache.clear();
                }
                cache.insert(
                    path.to_owned(),
                    UntrackedLineCacheEntry {
                        size,
                        mtime,
                        lines: 0,
                    },
                );
                return 0;
            }
            first = false;
        }
        lines += memchr::memchr_iter(b'\n', chunk).count() as u64;
        last_byte = chunk.last().copied();
    }
    if last_byte.is_some_and(|b| b != b'\n') {
        lines += 1;
    }
    let mut cache = untracked_line_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= UNTRACKED_CACHE_MAX {
        cache.clear();
    }
    cache.insert(
        path.to_owned(),
        UntrackedLineCacheEntry { size, mtime, lines },
    );
    lines
}

/// Counts lines for a batch of untracked relative paths off the async runtime.
pub async fn count_untracked_batch(root: &str, paths: Vec<String>) -> Vec<(String, u64)> {
    if paths.is_empty() {
        return Vec::new();
    }
    let root_path = PathBuf::from(root);
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|rel| {
                let lines = count_untracked_lines_fast(&root_path.join(&rel));
                (rel, lines)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// These are quick reads. One that takes this long is stuck, most often on
/// a macOS prompt for access to the folder (Documents, Desktop) that nobody
/// at the Mac has answered; giving up keeps it from holding up the caller.
pub(crate) const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

pub async fn git(cwd: &str, args: &[&str]) -> Option<String> {
    let run = crate::process::command("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .kill_on_drop(true)
        .output();
    let out = match tokio::time::timeout(GIT_TIMEOUT, run).await {
        Ok(out) => out.ok()?,
        Err(_) => {
            tracing::warn!(
                "git {} in {cwd} took over {}s; gave up (is a macOS folder access prompt waiting on the Mac?)",
                args.join(" "),
                GIT_TIMEOUT.as_secs()
            );
            return None;
        }
    };
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether `path` is a folder, without blocking the caller on a stuck
/// filesystem call (see `GIT_TIMEOUT`).
pub async fn is_dir(path: &str) -> bool {
    let path = path.to_owned();
    let check = tokio::task::spawn_blocking(move || Path::new(&path).is_dir());
    matches!(tokio::time::timeout(GIT_TIMEOUT, check).await, Ok(Ok(true)))
}

pub async fn is_repo(cwd: &str) -> bool {
    if !is_dir(cwd).await {
        return false;
    }
    let path = cwd.to_owned();
    if let Ok(inside) = gix_repo::read(cwd, move |r| Ok(gix_repo::inside_work_tree(r, &path))).await
    {
        return inside;
    }
    git(cwd, &["rev-parse", "--is-inside-work-tree"])
        .await
        .is_some_and(|s| s.trim() == "true")
}

/// The top folder of the checkout `cwd` is in, as `git rev-parse
/// --show-toplevel` names it.
pub async fn toplevel(cwd: &str) -> Option<String> {
    if let Ok(top) = gix_repo::read(cwd, |r| Ok(gix_repo::toplevel(r))).await {
        return top;
    }
    git(cwd, &["rev-parse", "--show-toplevel"])
        .await
        .map(|s| crate::util::without_line_ending(&s).to_owned())
}

/// The branch checked out in `cwd`: none on a detached head.
pub(crate) async fn current_branch(cwd: &str) -> Option<String> {
    if let Ok(branch) = gix_repo::read(cwd, gix_repo::head_branch).await {
        return branch;
    }
    git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .map(|s| s.trim().to_owned())
}

/// Whether the local branch or remote branch `full_name` (`refs/heads/main`)
/// exists.
pub async fn ref_exists(cwd: &str, full_name: &str) -> bool {
    let name = full_name.to_owned();
    if let Ok(exists) = gix_repo::read(cwd, move |r| gix_repo::ref_exists(r, &name)).await {
        return exists;
    }
    git(cwd, &["show-ref", "--verify", "--quiet", full_name])
        .await
        .is_some()
}

/// The names of the remotes, as `git remote` lists them.
pub async fn remote_names(cwd: &str) -> Option<Vec<String>> {
    if let Ok(names) = gix_repo::read(cwd, |r| Ok(gix_repo::remote_names(r))).await {
        return Some(names);
    }
    git(cwd, &["remote"])
        .await
        .map(|out| out.lines().map(str::to_owned).collect())
}

/// `git config --get <key>`, none when it is not set.
pub async fn config_value(cwd: &str, key: &str) -> Option<String> {
    let name = key.to_owned();
    if let Ok(value) = gix_repo::read(cwd, move |r| Ok(gix_repo::config_value(r, &name))).await {
        return value;
    }
    git(cwd, &["config", "--get", key])
        .await
        .map(|s| s.trim().to_owned())
}

/// Whether this user owns `path` (`git`'s `safe.directory` rule; anything
/// else is left to `git` to judge).
#[cfg(unix)]
fn owned_by_me(_path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    meta.uid() == unsafe { libc::geteuid() }
}

#[cfg(windows)]
fn owned_by_me(path: &Path, _meta: &std::fs::Metadata) -> bool {
    crate::win::owned_by_current_user(path)
}

/// The branch checked out in `cwd`, read from the repository's files with no
/// `git` process: `Some(None)` outside a repository or on a detached head,
/// `None` when the layout is one only `git` reads (the caller then asks it).
///
/// Finds `.git` the way `git` does (walking up; a `gitdir:` file for a linked
/// worktree), then reads `HEAD`. Anything unusual is left to `git`: the `GIT_*`
/// variables that move discovery, a `.git` owned by someone else (`git`'s
/// `safe.directory` rule), a HEAD that is no plain branch ref (reftable), a
/// folder inside `.git`.
pub fn head_branch_in_process(cwd: &str) -> Option<Option<String>> {
    if [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_COMMON_DIR",
    ]
    .iter()
    .any(|v| std::env::var_os(v).is_some())
    {
        return None;
    }
    let start = Path::new(cwd);
    if !start.is_absolute() || start.components().any(|c| c.as_os_str() == ".git") {
        return None;
    }
    if !start.is_dir() {
        return Some(None);
    }
    let mut dir = Some(start);
    while let Some(d) = dir {
        let dot_git = d.join(".git");
        match std::fs::symlink_metadata(&dot_git) {
            Ok(meta) => {
                if !owned_by_me(&dot_git, &meta) {
                    return None;
                }
                let git_dir = if meta.is_dir() {
                    dot_git
                } else if meta.is_file() {
                    let text = std::fs::read_to_string(&dot_git).ok()?;
                    let target = text.strip_prefix("gitdir:")?.trim();
                    let target = Path::new(target);
                    if target.is_absolute() {
                        target.to_owned()
                    } else {
                        d.join(target)
                    }
                } else {
                    return None;
                };
                let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
                let head = head.trim_end_matches(['\n', '\r']);
                if let Some(name) = head.strip_prefix("ref: refs/heads/") {
                    // reftable keeps a placeholder here; a name git would refuse is left to it.
                    return (!name.is_empty()
                        && name != ".invalid"
                        && !name.contains(char::is_whitespace))
                    .then(|| Some(name.to_owned()));
                }
                // A detached head is an object id.
                return (head.len() >= 40 && head.chars().all(|c| c.is_ascii_hexdigit()))
                    .then_some(None);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => dir = d.parent(),
            Err(_) => return None,
        }
    }
    Some(None)
}

/// The branch checked out in `cwd`, if it is a repository on a branch: from
/// the repository's files when they say, else from `git`.
pub async fn checked_out_branch(cwd: &str) -> Option<String> {
    let path = cwd.to_owned();
    let read = tokio::task::spawn_blocking(move || head_branch_in_process(&path));
    match tokio::time::timeout(GIT_TIMEOUT, read).await {
        Ok(Ok(Some(branch))) => branch,
        _ => branch_status(cwd).await.ref_name,
    }
}

/// `VcsBranchStatus`.
pub async fn branch_status(cwd: &str) -> VcsBranchStatus {
    if !is_repo(cwd).await {
        return VcsBranchStatus {
            ref_name: None,
            is_repo: Some(false),
        };
    }
    let name = current_branch(cwd).await;
    VcsBranchStatus {
        ref_name: name.filter(|s| !s.is_empty()),
        is_repo: Some(true),
    }
}

async fn primary_remote(cwd: &str) -> Option<(String, String)> {
    if let Ok(found) = gix_repo::read(cwd, gix_repo::primary_remote).await {
        return found;
    }
    let remotes = git(cwd, &["remote"]).await?;
    let name = remotes
        .lines()
        .find(|r| *r == "origin")
        .or_else(|| remotes.lines().next())?
        .to_owned();
    let url = git(cwd, &["remote", "get-url", &name])
        .await?
        .trim()
        .to_owned();
    Some((name, url))
}

/// How long what a remote said of its default branch is taken as current.
const REMOTE_HEAD_FRESH: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Asks `remote` which branch is its default and notes it (`<remote>/HEAD`):
/// a fetch or a pull never moves one that is there, so a remote that changed
/// its default would keep the old one here. Asked again after
/// [`REMOTE_HEAD_FRESH`]; a remote that does not answer changes nothing.
pub async fn refresh_remote_head(cwd: &str, remote: &str) {
    type Asked = std::collections::HashMap<(String, String), std::time::Instant>;
    static ASKED: std::sync::LazyLock<std::sync::Mutex<Asked>> =
        std::sync::LazyLock::new(Default::default);
    if remote.starts_with('-') {
        return;
    }
    {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        asked.retain(|_, at| at.elapsed() < REMOTE_HEAD_FRESH);
        let key = (cwd.to_owned(), remote.to_owned());
        if asked.contains_key(&key) {
            return;
        }
        asked.insert(key, std::time::Instant::now());
    }
    let mut ask = crate::process::git(cwd);
    ask.env("GIT_TERMINAL_PROMPT", "0")
        .args(["remote", "set-head", remote, "--auto"]);
    match crate::process::output(ask, std::time::Duration::from_secs(10)).await {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            tracing::debug!(%cwd, %remote, "the remote's default branch was not read: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Err(e) => {
            tracing::debug!(%cwd, %remote, "the remote's default branch was not read: {e}");
        }
    }
}

async fn default_branch(cwd: &str, remote: Option<&str>) -> Option<String> {
    if let Some(remote) = remote {
        let name = remote.to_owned();
        if let Ok(branch) =
            gix_repo::read(cwd, move |r| gix_repo::remote_default_branch(r, &name)).await
        {
            return branch;
        }
        if let Some(head) = git(
            cwd,
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                &format!("refs/remotes/{remote}/HEAD"),
            ],
        )
        .await
        {
            let head = crate::util::without_line_ending(&head);
            return head
                .strip_prefix(remote)
                .and_then(|rest| rest.strip_prefix('/'))
                .map(str::to_owned);
        }
    }
    None
}

/// Parsed host/owner/name for common remote URL forms.
pub fn parse_remote(url: &str) -> Option<(String, String, String)> {
    let rest = url
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .split_once("://")
        .map(|(_, r)| r.split_once('@').map_or(r, |(_, h)| h).to_owned())
        .or_else(|| {
            url.split_once('@')
                .map(|(_, r)| r.replacen(':', "/", 1).trim_end_matches(".git").to_owned())
        })?;
    let mut parts = rest.splitn(2, '/');
    let host = parts.next()?.split(':').next()?.to_owned();
    let path = parts.next()?;
    let (owner, name) = path.rsplit_once('/')?;
    Some((host, owner.to_owned(), name.to_owned()))
}

fn provider_kind(host: &str) -> Option<(&'static str, &'static str)> {
    match host {
        "github.com" => Some(("github", "GitHub")),
        "gitlab.com" => Some(("gitlab", "GitLab")),
        "bitbucket.org" => Some(("bitbucket", "Bitbucket")),
        // t3code's GitLab `recognizeRemote`: a host with a `gitlab` label.
        _ if crate::glab::recognizes_host(host) => Some(("gitlab", "GitLab Self-Hosted")),
        _ => None,
    }
}

/// `RepositoryIdentity` for a workspace, or none when it has no recognizable remote.
pub async fn repository_identity(cwd: &str) -> Option<RepositoryIdentity> {
    if !is_repo(cwd).await {
        return None;
    }
    let (remote_name, remote_url) = primary_remote(cwd).await?;
    let (host, owner, name) = parse_remote(&remote_url)?;
    let root = toplevel(cwd).await;
    Some(RepositoryIdentity {
        canonical_key: format!("{host}/{owner}/{name}").to_lowercase(),
        locator: RepositoryIdentityLocator {
            source: "git-remote".into(),
            remote_name,
            remote_url,
        },
        web_url: None,
        root_path: root,
        display_name: Some(format!("{owner}/{name}")),
        provider: provider_kind(&host).map(|(kind, _)| kind.to_owned()),
        owner: Some(owner),
        name: Some(name),
        origin: None,
    })
}

async fn numstat(cwd: &str, args: &[&str]) -> Vec<(String, u64, u64)> {
    let Some(out) = git(cwd, args).await else {
        return vec![];
    };
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let ins = it.next()?.parse().unwrap_or(0);
            let del = it.next()?.parse().unwrap_or(0);
            Some((it.next()?.to_owned(), ins, del))
        })
        .collect()
}

/// Whether `HEAD` is at a commit: not in a repository with none yet.
pub(crate) async fn has_head(cwd: &str) -> bool {
    if let Ok(head) = gix_repo::read(cwd, gix_repo::head_commit).await {
        return head.is_some();
    }
    git(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_some()
}

/// `VcsStatusLocalResult`.
pub async fn local_status(cwd: &str) -> VcsStatusLocal {
    if !is_dir(cwd).await {
        return VcsStatusLocal {
            is_repo: false,
            source_control_provider: None,
            has_primary_remote: false,
            is_default_ref: false,
            ref_name: None,
            has_working_tree_changes: false,
            working_tree: VcsWorkingTree {
                root_path: None,
                files: vec![],
                insertions: 0,
                deletions: 0,
            },
            branch_changes: None,
            untrusted: None,
        };
    }
    // Single gix repository open for all metadata (replaces 6 separate opens).
    let path_for_gix = cwd.to_owned();
    let (root, ref_name, remote, default, has_head) =
        match gix_repo::read(cwd, move |r| gix_repo::status_meta(r, &path_for_gix)).await {
            Ok(meta) if !meta.inside_work_tree => {
                return VcsStatusLocal {
                    is_repo: false,
                    source_control_provider: None,
                    has_primary_remote: false,
                    is_default_ref: false,
                    ref_name: None,
                    has_working_tree_changes: false,
                    working_tree: VcsWorkingTree {
                        root_path: None,
                        files: vec![],
                        insertions: 0,
                        deletions: 0,
                    },
                    branch_changes: None,
                    untrusted: None,
                };
            }
            Ok(meta) => (
                meta.toplevel.unwrap_or_else(|| cwd.into()),
                meta.branch,
                meta.primary_remote,
                meta.default_branch,
                meta.has_head,
            ),
            Err(_) => {
                if !is_repo(cwd).await {
                    return VcsStatusLocal {
                        is_repo: false,
                        source_control_provider: None,
                        has_primary_remote: false,
                        is_default_ref: false,
                        ref_name: None,
                        has_working_tree_changes: false,
                        working_tree: VcsWorkingTree {
                            root_path: None,
                            files: vec![],
                            insertions: 0,
                            deletions: 0,
                        },
                        branch_changes: None,
                        untrusted: None,
                    };
                }
                let root = toplevel(cwd).await.unwrap_or_else(|| cwd.into());
                let ref_name = current_branch(cwd).await;
                let remote = primary_remote(cwd).await;
                let default = default_branch(cwd, remote.as_ref().map(|r| r.0.as_str())).await;
                let has_head = self::has_head(cwd).await;
                (root, ref_name, remote, default, has_head)
            }
        };

    let mut files: HashMap<String, (u64, u64)> = HashMap::new();
    let numstat_fut = async {
        if has_head {
            numstat(&root, &["diff", "--numstat", "HEAD"]).await
        } else {
            Vec::new()
        }
    };
    let untracked_fut = git(&root, &["ls-files", "--others", "--exclude-standard", "-z"]);
    let (tracked_stats, untracked_out) = tokio::join!(numstat_fut, untracked_fut);
    for (p, i, d) in tracked_stats {
        files.insert(p, (i, d));
    }
    if let Some(untracked) = untracked_out {
        let missing: Vec<String> = untracked
            .split('\0')
            .filter(|l| !l.is_empty() && !files.contains_key(*l))
            .map(str::to_owned)
            .collect();
        for (p, lines) in count_untracked_batch(&root, missing).await {
            files.entry(p).or_insert((lines, 0));
        }
    }
    let mut list: Vec<_> = files.into_iter().collect();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    let (ins, del) = list
        .iter()
        .fold((0, 0), |(i, d), (_, (a, b))| (i + a, d + b));
    let has_working_tree_changes = !list.is_empty();
    let files: Vec<VcsWorkingTreeFile> = list
        .into_iter()
        .map(|(path, (insertions, deletions))| VcsWorkingTreeFile {
            path,
            insertions,
            deletions,
        })
        .collect();
    let remote_host = remote
        .as_ref()
        .and_then(|r| parse_remote(&r.1))
        .map(|(h, _, _)| h);
    let provider = remote_host.as_deref().and_then(provider_kind);

    VcsStatusLocal {
        is_repo: true,
        source_control_provider: provider.map(|(kind, label)| SourceControlProviderInfo {
            kind: kind.to_owned(),
            name: label.to_owned(),
            base_url: format!(
                "https://{}",
                match kind {
                    "github" => "github.com",
                    "gitlab" if label != "GitLab" => remote_host.as_deref().unwrap_or("gitlab.com"),
                    "gitlab" => "gitlab.com",
                    _ => "bitbucket.org",
                }
            ),
        }),
        has_primary_remote: remote.is_some(),
        is_default_ref: match (&ref_name, &default) {
            (Some(r), Some(d)) => r == d,
            (Some(r), None) => r == "main" || r == "master",
            _ => false,
        },
        ref_name,
        has_working_tree_changes,
        working_tree: VcsWorkingTree {
            root_path: Some(root),
            files,
            insertions: ins,
            deletions: del,
        },
        branch_changes: Some(VcsBranchChanges {
            base_ref: default
                .as_ref()
                .zip(remote.as_ref())
                .map(|(d, r)| format!("{}/{d}", r.0)),
            insertions: ins,
            deletions: del,
        }),
        untrusted: crate::folder_trust::untrusted_here(cwd).await,
    }
}

/// How many commits the checked-out branch is ahead of and behind its
/// upstream: none when it follows nothing.
pub async fn upstream_counts(cwd: &str) -> Option<(u64, u64)> {
    if let Ok(found) = gix_repo::read(cwd, gix_repo::ahead_behind).await {
        return found;
    }
    git(
        cwd,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .await?;
    Some(
        git(
            cwd,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        )
        .await
        .and_then(|s| {
            let mut it = s.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .unwrap_or((0u64, 0u64)),
    )
}

/// `VcsStatusRemoteResult` (none when not a repo).
pub async fn remote_status(cwd: &str) -> Option<VcsStatusRemote> {
    if !is_dir(cwd).await {
        return None;
    }
    let path_for_gix = cwd.to_owned();
    let counts = match gix_repo::read(cwd, move |r| {
        if !gix_repo::inside_work_tree(r, &path_for_gix) {
            return Ok(None);
        }
        Ok(Some(gix_repo::ahead_behind(r)?))
    })
    .await
    {
        Ok(None) => return None,
        Ok(Some(counts)) => counts,
        Err(_) => {
            if !is_repo(cwd).await {
                return None;
            }
            upstream_counts(cwd).await
        }
    };
    let (ahead, behind) = counts.unwrap_or((0, 0));
    Some(VcsStatusRemote {
        has_upstream: counts.is_some(),
        ahead_count: ahead,
        behind_count: behind,
        ahead_of_default_count: Some(0),
        pr: None,
    })
}

/// Lists every worktree of the repository `cwd` belongs to, including detached
/// and prunable entries (main checkout first).
pub async fn list_worktrees(cwd: &str) -> Vec<gix_repo::WorktreeEntry> {
    if let Ok(entries) = gix_repo::read(cwd, gix_repo::list_worktrees).await {
        return entries;
    }
    let Some(out) = git(cwd, &["worktree", "list", "--porcelain"]).await else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for block in out.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        let mut head = None;
        let mut detached = false;
        let mut prunable = false;
        let mut bare = false;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(p.to_owned());
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                branch = Some(b.to_owned());
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                head = Some(h.to_owned());
            } else if line == "detached" {
                detached = true;
            } else if line.starts_with("prunable") {
                prunable = true;
            } else if line == "bare" {
                bare = true;
            }
        }
        if bare {
            continue;
        }
        if let Some(path) = path {
            let main = entries.is_empty();
            entries.push(gix_repo::WorktreeEntry {
                path,
                branch,
                head,
                main,
                detached,
                prunable,
            });
        }
    }
    entries
}

/// The folder each branch is checked out in, and the full names of the
/// branches and remote branches, the most recently committed to first.
async fn branches_and_worktrees(cwd: &str) -> (HashMap<String, String>, Vec<String>) {
    let read = gix_repo::read(cwd, |r| {
        Ok((gix_repo::worktree_branches(r)?, gix_repo::list_branches(r)?))
    })
    .await;
    if let Ok((trees, listed)) = read {
        // The last folder named counts, as in the output of `git` below.
        let mut worktrees = HashMap::new();
        for (branch, path) in trees {
            worktrees.insert(branch, path);
        }
        return (worktrees, listed.into_iter().map(|l| l.full_name).collect());
    }
    let mut worktrees: HashMap<String, String> = HashMap::new();
    if let Some(out) = git(cwd, &["worktree", "list", "--porcelain"]).await {
        let mut path = None;
        for line in out.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(p.to_owned());
            } else if let (Some(b), Some(p)) = (line.strip_prefix("branch refs/heads/"), &path) {
                worktrees.insert(b.to_owned(), p.clone());
            }
        }
    }
    let out = git(
        cwd,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ],
    )
    .await
    .unwrap_or_default();
    (worktrees, out.lines().map(str::to_owned).collect())
}

/// `VcsListRefsResult`.
pub async fn list_refs(cwd: &str, query: Option<&str>, limit: usize) -> VcsListRefsResult {
    if !is_repo(cwd).await {
        return VcsListRefsResult {
            is_at_repository_root: None,
            refs: vec![],
            is_repo: false,
            has_primary_remote: false,
            next_cursor: None,
            total_count: 0,
        };
    }
    let current = current_branch(cwd).await;
    let remote = primary_remote(cwd).await;
    let default = default_branch(cwd, remote.as_ref().map(|r| r.0.as_str())).await;
    let (worktrees, names) = branches_and_worktrees(cwd).await;
    let query = query.map(crate::util::fold);
    let mut refs = Vec::new();
    for full in names.iter().map(String::as_str) {
        let (name, is_remote, remote_name) = if let Some(b) = full.strip_prefix("refs/heads/") {
            (b.to_owned(), false, None)
        } else if let Some(r) = full.strip_prefix("refs/remotes/") {
            if r.ends_with("/HEAD") {
                continue;
            }
            (
                r.to_owned(),
                true,
                r.split_once('/').map(|(n, _)| n.to_owned()),
            )
        } else {
            continue;
        };
        if query
            .as_ref()
            .is_some_and(|q| !crate::util::fold(&name).contains(q))
        {
            continue;
        }
        refs.push(VcsRef {
            current: !is_remote && current.as_deref() == Some(&name),
            is_default: !is_remote && default.as_deref() == Some(&name),
            worktree_path: if is_remote {
                None
            } else {
                worktrees.get(&name).cloned()
            },
            name,
            is_remote: Some(is_remote),
            upstream_ref: remote_name.as_ref().map(|_| full.to_owned()),
            remote_name,
        });
    }
    let total = refs.len();
    refs.truncate(limit);
    let top = toplevel(cwd).await;
    let at_root = top
        .as_deref()
        .map(|t| Path::new(t) == Path::new(cwd))
        .unwrap_or(false);
    VcsListRefsResult {
        is_at_repository_root: Some(at_root),
        next_cursor: (total > refs.len()).then_some(refs.len() as u64),
        refs,
        is_repo: true,
        has_primary_remote: remote.is_some(),
        total_count: total as u64,
    }
}

const MAX_BRANCH_COMMITS: usize = 200;

/// One commit of `ReviewBranchCommitsResult.commits`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchCommit {
    pub sha: String,
    pub subject: String,
    /// The committer date as git writes it (`%cI`).
    pub committed_at: String,
}

/// `ReviewBranchCommitsResult`: the commits a branch has on top of its base, newest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BranchCommits {
    pub commits: Vec<BranchCommit>,
    /// Whether there were more than the 200 listed.
    pub truncated: bool,
}

/// `ReviewBranchCommitsResult`: commits on HEAD since `base_ref` (none without a base).
pub async fn branch_commits(cwd: &str, base_ref: Option<&str>) -> BranchCommits {
    let Some(base) = base_ref else {
        return BranchCommits {
            commits: vec![],
            truncated: false,
        };
    };
    let wanted = base.to_owned();
    let read = gix_repo::read(cwd, move |r| {
        gix_repo::commits_since(r, &wanted, MAX_BRANCH_COMMITS + 1)
    })
    .await;
    if let Ok(Some(found)) = read {
        let mut commits: Vec<BranchCommit> = found
            .into_iter()
            .map(|c| BranchCommit {
                sha: c.sha,
                subject: c.subject,
                committed_at: c.committed_at,
            })
            .collect();
        let truncated = commits.len() > MAX_BRANCH_COMMITS;
        commits.truncate(MAX_BRANCH_COMMITS);
        return BranchCommits { commits, truncated };
    }
    let range = format!("{base}..HEAD");
    let limit = format!("--max-count={}", MAX_BRANCH_COMMITS + 1);
    let out = git(cwd, &["log", &limit, "--format=%H%x1f%s%x1f%cI", &range])
        .await
        .unwrap_or_default();
    let mut commits: Vec<BranchCommit> = out
        .lines()
        .filter_map(|l| {
            let mut it = l.split('\u{1f}');
            Some(BranchCommit {
                sha: it.next()?.to_owned(),
                subject: it.next()?.to_owned(),
                committed_at: it.next()?.to_owned(),
            })
        })
        .collect();
    let truncated = commits.len() > MAX_BRANCH_COMMITS;
    commits.truncate(MAX_BRANCH_COMMITS);
    BranchCommits { commits, truncated }
}

async fn version_of(exe: &str, args: &[&str]) -> Option<String> {
    let mut cmd = crate::process::command(exe);
    cmd.args(args);
    let out = crate::process::output(cmd, crate::process::QUICK)
        .await
        .ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_owned()
    })
}

/// A value that may be absent, as t3code's `Schema.Option` writes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "_tag")]
pub enum Maybe<T> {
    Some { value: T },
    None,
}

impl<T> From<Option<T>> for Maybe<T> {
    fn from(value: Option<T>) -> Self {
        match value {
            Some(value) => Maybe::Some { value },
            None => Maybe::None,
        }
    }
}

/// Whether a tool was found on the server (`SourceControlDiscoveryStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiscoveryStatus {
    Available,
    Missing,
}

/// A tool the server looked for: what is shared by `VcsDiscoveryItem` and
/// `SourceControlProviderDiscoveryItem`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredTool {
    pub kind: &'static str,
    pub label: &'static str,
    pub executable: &'static str,
    pub status: DiscoveryStatus,
    /// The first line the tool prints for `--version`.
    pub version: Maybe<String>,
    pub install_hint: &'static str,
    /// Never said by this server.
    pub detail: Maybe<domovoi_sys::never::Never>,
}

impl DiscoveredTool {
    fn found(
        kind: &'static str,
        label: &'static str,
        executable: &'static str,
        version: Option<String>,
        install_hint: &'static str,
    ) -> Self {
        let status = if version.is_some() {
            DiscoveryStatus::Available
        } else {
            DiscoveryStatus::Missing
        };
        DiscoveredTool {
            kind,
            label,
            executable,
            status,
            version: version.into(),
            install_hint,
            detail: Maybe::None,
        }
    }
}

/// A version control system the server looked for (`VcsDiscoveryItem`).
#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredVcs {
    #[serde(flatten)]
    pub tool: DiscoveredTool,
    /// Whether this server can work with repositories of the kind.
    pub implemented: bool,
}

/// Whether a provider's CLI is signed in (`SourceControlProviderAuthStatus`);
/// this server does not ask it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderAuthStatus {
    Unknown,
}

/// `SourceControlProviderAuth`, of which this server knows nothing.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderAuth {
    pub status: ProviderAuthStatus,
    pub account: Maybe<domovoi_sys::never::Never>,
    pub host: Maybe<domovoi_sys::never::Never>,
    pub detail: Maybe<domovoi_sys::never::Never>,
}

/// A source control provider's CLI the server looked for (`SourceControlProviderDiscoveryItem`).
#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredProvider {
    #[serde(flatten)]
    pub tool: DiscoveredTool,
    pub auth: ProviderAuth,
}

/// `SourceControlDiscoveryResult`: the version control systems and provider CLIs found on the server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceControlDiscovery {
    pub version_control_systems: Vec<DiscoveredVcs>,
    pub source_control_providers: Vec<DiscoveredProvider>,
}

/// `server.discoverSourceControl` result.
pub async fn discover_source_control() -> SourceControlDiscovery {
    let git_v = version_of("git", &["--version"]).await;
    let jj_v = version_of("jj", &["--version"]).await;
    let gh_v = version_of("gh", &["--version"]).await;
    SourceControlDiscovery {
        version_control_systems: vec![
            DiscoveredVcs {
                tool: DiscoveredTool::found(
                    "git",
                    "Git",
                    "git",
                    git_v,
                    "Install Git from https://git-scm.com/downloads or with your package manager.",
                ),
                implemented: true,
            },
            DiscoveredVcs {
                tool: DiscoveredTool::found(
                    "jj",
                    "Jujutsu",
                    "jj",
                    jj_v,
                    "Install Jujutsu with `brew install jj` or from https://github.com/jj-vcs/jj.",
                ),
                implemented: false,
            },
        ],
        source_control_providers: vec![DiscoveredProvider {
            tool: DiscoveredTool::found(
                "github",
                "GitHub",
                "gh",
                gh_v,
                "Install the GitHub CLI from https://cli.github.com.",
            ),
            auth: ProviderAuth {
                status: ProviderAuthStatus::Unknown,
                account: Maybe::None,
                host: Maybe::None,
                detail: Maybe::None,
            },
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, branch_status, head_branch_in_process};

    /// The branch read from a repository's files is what `git` says, in a
    /// repository, a linked worktree, on a detached head and outside any.
    #[tokio::test]
    async fn the_branch_read_from_files_is_what_git_says() {
        let dir = std::env::temp_dir().join(format!("domovoi-head-{}", crate::util::new_uuid()));
        let (repo, linked, plain) = (dir.join("repo"), dir.join("linked"), dir.join("plain"));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        let git = |cwd: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&repo, &["init", "-q", "-b", "main"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        );
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature/x",
                linked.to_str().unwrap(),
            ],
        );
        std::fs::create_dir_all(repo.join("sub/deeper")).unwrap();
        let both = |p: &Path| {
            let p = p.to_str().unwrap().to_owned();
            async move { (head_branch_in_process(&p), branch_status(&p).await.ref_name) }
        };
        let (read, asked) = both(&repo).await;
        assert_eq!(
            (read, asked.clone()),
            (Some(Some("main".into())), Some("main".into()))
        );
        let (read, asked) = both(&repo.join("sub/deeper")).await;
        assert_eq!(read, Some(asked));
        let (read, asked) = both(&linked).await;
        assert_eq!(
            (read, asked.clone()),
            (Some(Some("feature/x".into())), Some("feature/x".into()))
        );
        git(&repo, &["checkout", "-q", "--detach"]);
        let (read, asked) = both(&repo).await;
        assert_eq!((read, asked), (Some(None), None));
        // Outside a repository (the temp folder is in none), and a folder that is not there.
        if branch_status(plain.to_str().unwrap()).await.is_repo == Some(false) {
            assert_eq!(head_branch_in_process(plain.to_str().unwrap()), Some(None));
        }
        assert_eq!(
            head_branch_in_process(dir.join("gone").to_str().unwrap()),
            Some(None)
        );
        // Inside `.git`, or a relative path: left to git.
        assert_eq!(
            head_branch_in_process(repo.join(".git").to_str().unwrap()),
            None
        );
        assert_eq!(head_branch_in_process("relative"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    use super::{
        DiscoveredProvider, DiscoveredTool, DiscoveredVcs, Maybe, ProviderAuth, ProviderAuthStatus,
        parse_remote,
    };
    use serde_json::json;

    #[test]
    fn discovered_tools_are_written_as_recorded() {
        let none = json!({ "_tag": "None" });
        let git = DiscoveredVcs {
            tool: DiscoveredTool::found(
                "git",
                "Git",
                "git",
                Some("git version 2.50.1".into()),
                "Install Git.",
            ),
            implemented: true,
        };
        assert_eq!(
            json!(git),
            json!({ "kind": "git", "implemented": true, "label": "Git", "executable": "git", "status": "available",
                "version": { "_tag": "Some", "value": "git version 2.50.1" }, "installHint": "Install Git.", "detail": none })
        );
        let gh = DiscoveredProvider {
            tool: DiscoveredTool::found("github", "GitHub", "gh", None, "Install the GitHub CLI."),
            auth: ProviderAuth {
                status: ProviderAuthStatus::Unknown,
                account: Maybe::None,
                host: Maybe::None,
                detail: Maybe::None,
            },
        };
        assert_eq!(
            json!(gh),
            json!({ "kind": "github", "label": "GitHub", "executable": "gh", "status": "missing", "version": none, "installHint": "Install the GitHub CLI.",
                "detail": none, "auth": { "status": "unknown", "account": none, "host": none, "detail": none } })
        );
    }

    #[test]
    fn parses_remote_forms() {
        let want = Some(("github.com".into(), "pingdotgg".into(), "t3code".into()));
        assert_eq!(
            parse_remote("https://github.com/pingdotgg/t3code.git"),
            want
        );
        assert_eq!(parse_remote("git@github.com:pingdotgg/t3code.git"), want);
        assert_eq!(parse_remote("ssh://git@github.com/pingdotgg/t3code"), want);
    }
}

/// The branch reviews compare against: the primary remote's default branch,
/// else a local `main` or `master`.
pub async fn default_branch_for(cwd: &str) -> Option<String> {
    let remote = primary_remote(cwd).await.map(|(name, _)| name);
    if let Some(b) = default_branch(cwd, remote.as_deref()).await {
        return Some(match &remote {
            Some(r) => format!("{r}/{b}"),
            None => b,
        });
    }
    for b in ["main", "master"] {
        if ref_exists(cwd, &format!("refs/heads/{b}")).await {
            return Some(b.to_owned());
        }
    }
    None
}
