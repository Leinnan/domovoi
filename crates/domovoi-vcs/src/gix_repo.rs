//! Reads of a repository's refs, config and history with gix, with no `git`
//! process.
//!
//! Every function takes an open repository and does blocking file reads. The
//! async side is [`read`]: it opens the repository on the blocking pool under
//! the same limit the `git` calls have, and says [`Unavailable`] whenever
//! gix could not answer, so the caller can ask `git` instead. A question
//! gix answered with "no" (no upstream, no such ref) is an `Ok`.
//!
//! Writes, diffs and anything that wants git's own checkout rules stay on the
//! `git` CLI.

use gix::bstr::ByteSlice;
use gix::remote::Direction;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Why a read has no answer from gix: the folder is not one gix opens as
/// the owner's own, or a read failed, or it took too long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable;

type Found<T> = Result<T, Unavailable>;

fn any<E: std::fmt::Display>(e: E) -> Unavailable {
    tracing::debug!("gix could not answer: {e}");
    Unavailable
}

/// Opens the repository `cwd` is in, as `git` would find it (the `GIT_*`
/// variables count). A repository gix would trust only in part, such as one
/// owned by someone else, is left to `git`'s `safe.directory` rule.
pub fn open(cwd: &str) -> Found<gix::Repository> {
    let repo = gix::ThreadSafeRepository::discover_with_environment_overrides(cwd)
        .map_err(any)?
        .to_thread_local();
    if repo.git_dir_trust() != gix::sec::Trust::Full {
        return Err(Unavailable);
    }
    Ok(repo)
}

/// How long a gix read gets. One is a few file reads: one that takes longer is
/// stuck (see `vcs::GIT_TIMEOUT`), and `git` is then asked, which has its own limit.
const READ_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// How many reads may be stuck at once. Unlike a `git` child, a stuck read
/// cannot be killed; its thread waits for the folder. Past this, reads go
/// straight to `git` and leave the blocking pool to the rest of the server.
const MAX_STUCK: usize = 8;

static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts a read on the blocking pool while it runs.
struct InFlight;

impl InFlight {
    fn enter() -> Option<Self> {
        use std::sync::atomic::Ordering::SeqCst;
        (IN_FLIGHT.fetch_add(1, SeqCst) < MAX_STUCK)
            .then_some(Self)
            .or_else(|| {
                IN_FLIGHT.fetch_sub(1, SeqCst);
                None
            })
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Runs `f` on the repository `cwd` is in, on the blocking pool, within
/// `READ_LIMIT`.
pub async fn read<T: Send + 'static>(
    cwd: &str,
    f: impl FnOnce(&gix::Repository) -> Found<T> + Send + 'static,
) -> Found<T> {
    let Some(counted) = InFlight::enter() else {
        tracing::debug!("{MAX_STUCK} gix reads are waiting on folders; asking git for {cwd}");
        return Err(Unavailable);
    };
    let path = cwd.to_owned();
    // The count goes down when the read ends, not when it is given up on.
    let task = tokio::task::spawn_blocking(move || {
        let _counted = counted;
        f(&open(&path)?)
    });
    match tokio::time::timeout(READ_LIMIT, task).await {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => Err(any(e)),
        Err(_) => {
            tracing::debug!("a gix read in {cwd} took over {}s", READ_LIMIT.as_secs());
            Err(Unavailable)
        }
    }
}

/// `git rev-parse --show-toplevel`: the folder of the checkout, with
/// symbolic links resolved as `git` does. `None` in a bare repository.
pub fn toplevel(repo: &gix::Repository) -> Option<String> {
    let dir = repo.workdir()?;
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    Some(plain(&real))
}

/// A path as text, without the `\\?\` prefix `canonicalize` gives on Windows.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.replace('\\', "/")
}

/// `git rev-parse --is-inside-work-tree`: false in a bare repository and
/// inside the `.git` folder.
pub fn inside_work_tree(repo: &gix::Repository, cwd: &str) -> bool {
    if repo.workdir().is_none() {
        return false;
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    !real(Path::new(cwd)).starts_with(real(repo.common_dir()))
        && !real(Path::new(cwd)).starts_with(real(repo.git_dir()))
}

/// `git symbolic-ref --short HEAD`: the branch checked out, or none on a
/// detached head.
pub fn head_branch(repo: &gix::Repository) -> Found<Option<String>> {
    Ok(repo
        .head_name()
        .map_err(any)?
        .map(|name| name.shorten().to_str_lossy().into_owned()))
}

/// The commit `HEAD` is at, none on a branch with no commits yet.
pub fn head_commit(repo: &gix::Repository) -> Found<Option<gix::ObjectId>> {
    let head = repo.head().map_err(any)?;
    if head.is_unborn() {
        return Ok(None);
    }
    Ok(Some(repo.head_id().map_err(any).map(gix::Id::detach)?))
}

/// `git remote`: the remotes' names, in the order `git` lists them.
pub fn remote_names(repo: &gix::Repository) -> Vec<String> {
    let names: BTreeSet<String> = repo
        .remote_names()
        .iter()
        .map(|name| name.to_str_lossy().into_owned())
        .collect();
    names.into_iter().collect()
}

/// `git remote get-url <name>`: where the remote fetches from, with the
/// `url.<base>.insteadOf` rules applied.
pub fn remote_url(repo: &gix::Repository, name: &str) -> Found<Option<String>> {
    let remote = match repo.try_find_remote(name) {
        Some(found) => found.map_err(any)?,
        None => return Ok(None),
    };
    Ok(remote
        .url(Direction::Fetch)
        .map(|url| url.to_bstring().to_str_lossy().into_owned()))
}

/// The remote a repository is read against: `origin`, else the first one.
pub fn primary_remote(repo: &gix::Repository) -> Found<Option<(String, String)>> {
    let names = remote_names(repo);
    let Some(name) = names
        .iter()
        .find(|name| *name == "origin")
        .or_else(|| names.first())
    else {
        return Ok(None);
    };
    Ok(remote_url(repo, name)?.map(|url| (name.clone(), url)))
}

/// What the symbolic ref `name` points at, if it is one.
fn symbolic_target(repo: &gix::Repository, name: &str) -> Found<Option<String>> {
    let Some(reference) = repo.try_find_reference(name).map_err(any)? else {
        return Ok(None);
    };
    Ok(match reference.target() {
        gix::refs::TargetRef::Symbolic(target) => {
            Some(target.as_bstr().to_str_lossy().into_owned())
        }
        gix::refs::TargetRef::Object(_) => None,
    })
}

/// The branch the remote noted as its default (`refs/remotes/<remote>/HEAD`),
/// without the remote's name.
pub fn remote_default_branch(repo: &gix::Repository, remote: &str) -> Found<Option<String>> {
    let prefix = format!("refs/remotes/{remote}/");
    Ok(symbolic_target(repo, &format!("{prefix}HEAD"))?
        .and_then(|target| target.strip_prefix(&prefix).map(str::to_owned)))
}

/// The commit the ref `name` (a full name or a short one) ends at.
fn ref_commit(repo: &gix::Repository, name: &str) -> Found<Option<gix::ObjectId>> {
    let Some(mut reference) = repo.try_find_reference(name).map_err(any)? else {
        return Ok(None);
    };
    Ok(Some(reference.peel_to_id().map_err(any)?.detach()))
}

/// `git show-ref --verify <full name>`.
pub fn ref_exists(repo: &gix::Repository, full_name: &str) -> Found<bool> {
    Ok(repo.try_find_reference(full_name).map_err(any)?.is_some())
}

/// Whether a remote branch is called `name` under some remote:
/// `git for-each-ref refs/remotes/*/<name>`.
pub fn has_remote_branch_named(repo: &gix::Repository, name: &str) -> Found<bool> {
    let suffix = format!("/{name}");
    let platform = repo.references().map_err(any)?;
    for reference in platform.prefixed("refs/remotes/").map_err(any)? {
        let reference = reference.map_err(any)?;
        let full = reference.name().as_bstr().to_str_lossy().into_owned();
        if full
            .strip_prefix("refs/remotes/")
            .is_some_and(|rest| rest.len() > suffix.len() && rest.ends_with(&suffix))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The branch the checked-out branch follows (`@{upstream}`), as a full ref
/// name, when that ref is there.
pub fn upstream(repo: &gix::Repository) -> Found<Option<(String, gix::ObjectId)>> {
    let head = repo.head().map_err(any)?;
    let Some(reference) = head.try_into_referent() else {
        return Ok(None);
    };
    let Some(tracking) = reference.remote_tracking_ref_name(Direction::Fetch) else {
        return Ok(None);
    };
    let tracking = tracking.map_err(any)?.as_bstr().to_str_lossy().into_owned();
    Ok(ref_commit(repo, &tracking)?.map(|id| (tracking, id)))
}

/// How many commits `a` has that `b` lacks.
pub fn count_missing_from(
    repo: &gix::Repository,
    a: gix::ObjectId,
    b: gix::ObjectId,
) -> Found<u64> {
    let walk = repo.rev_walk([a]).with_hidden([b]).all().map_err(any)?;
    let mut count = 0;
    for info in walk {
        info.map_err(any)?;
        count += 1;
    }
    Ok(count)
}

/// `git rev-list --left-right --count HEAD...@{upstream}`: the commits only
/// `HEAD` has and the commits only the upstream has. `None` with no upstream.
pub fn ahead_behind(repo: &gix::Repository) -> Found<Option<(u64, u64)>> {
    let Some((_, theirs)) = upstream(repo)? else {
        return Ok(None);
    };
    // A branch with no commits has none to count, as `git` takes it.
    let Some(ours) = head_commit(repo)? else {
        return Ok(Some((0, 0)));
    };
    Ok(Some((
        count_missing_from(repo, ours, theirs)?,
        count_missing_from(repo, theirs, ours)?,
    )))
}

/// The commit a revision (`HEAD`, a branch, a remote branch, a hash) names.
pub fn resolve(repo: &gix::Repository, spec: &str) -> Found<Option<gix::ObjectId>> {
    match repo.rev_parse_single(spec) {
        Ok(id) => Ok(Some(
            id.object().map_err(any)?.peel_to_commit().map_err(any)?.id,
        )),
        // A name that resolves to nothing, or a failure: `git` says which.
        Err(e) => Err(any(e)),
    }
}

/// `git merge-base <a> <b>`.
pub fn merge_base(
    repo: &gix::Repository,
    a: gix::ObjectId,
    b: gix::ObjectId,
) -> Found<Option<gix::ObjectId>> {
    Ok(repo.merge_base(a, b).map_err(any)?.map(gix::Id::detach))
}

/// `git merge-base --is-ancestor <ancestor> <of>`.
pub fn is_ancestor(
    repo: &gix::Repository,
    ancestor: gix::ObjectId,
    of: gix::ObjectId,
) -> Found<bool> {
    Ok(ancestor == of || merge_base(repo, ancestor, of)? == Some(ancestor))
}

/// A branch or remote branch, for the list of refs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// `refs/heads/main`, `refs/remotes/origin/main`.
    pub full_name: String,
    pub committed_at: i64,
}

/// `git for-each-ref --sort=-committerdate refs/heads refs/remotes`: newest
/// first, a tie in the order of the names.
pub fn list_branches(repo: &gix::Repository) -> Found<Vec<Listed>> {
    let platform = repo.references().map_err(any)?;
    let mut listed = Vec::new();
    for prefix in ["refs/heads/", "refs/remotes/"] {
        for reference in platform.prefixed(prefix).map_err(any)? {
            let mut reference = reference.map_err(any)?;
            let full_name = reference.name().as_bstr().to_str_lossy().into_owned();
            let Ok(id) = reference.peel_to_id() else {
                continue;
            };
            let committed_at = repo
                .find_commit(id.detach())
                .ok()
                .and_then(|commit| commit.committer().ok().map(|c| c.seconds()))
                .unwrap_or(i64::MIN);
            listed.push(Listed {
                full_name,
                committed_at,
            });
        }
    }
    listed.sort_by(|a, b| {
        b.committed_at
            .cmp(&a.committed_at)
            .then_with(|| a.full_name.cmp(&b.full_name))
    });
    Ok(listed)
}

/// `git worktree list --porcelain` entry, including detached and prunable worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeEntry {
    /// Folder of the worktree (canonical when it exists; forward-slashed, no Windows verbatim prefix).
    pub path: String,
    /// Branch checked out, or `None` on detached HEAD or when unreadable.
    pub branch: Option<String>,
    /// Commit id of HEAD when readable.
    pub head: Option<String>,
    /// True for the main checkout, false for linked worktrees.
    pub main: bool,
    /// True when HEAD is detached (an object id rather than a branch ref).
    pub detached: bool,
    /// True when the worktree folder is missing on disk.
    pub prunable: bool,
}

/// Lists every worktree of `repo`, main checkout first, including detached and
/// prunable entries.
pub fn list_worktrees(repo: &gix::Repository) -> Found<Vec<WorktreeEntry>> {
    let mut found = Vec::new();
    let common = repo.common_dir().to_owned();
    // Linked worktrees keep their `HEAD` and their folder in the main
    // repository's `worktrees/<id>/`.
    if let Ok(main) = gix::open(&common)
        && let Some(dir) = toplevel(&main)
    {
        let branch = head_branch(&main)?;
        let head = head_commit(&main)?.map(|id| id.to_string());
        let detached = branch.is_none() && head.is_some();
        found.push(WorktreeEntry {
            path: dir,
            branch,
            head,
            main: true,
            detached,
            prunable: false,
        });
    }
    for proxy in repo.worktrees().map_err(any)? {
        let Ok(base) = proxy.base() else { continue };
        let exists = base.is_dir();
        let raw_head = std::fs::read_to_string(proxy.git_dir().join("HEAD"))
            .unwrap_or_default()
            .trim_end_matches(['\n', '\r'])
            .to_owned();
        let (branch, head, detached) = if let Some(b) = raw_head.strip_prefix("ref: refs/heads/") {
            let head = ref_commit(repo, &format!("refs/heads/{b}"))
                .ok()
                .flatten()
                .map(|id| id.to_string());
            (Some(b.to_owned()), head, false)
        } else if !raw_head.is_empty() && raw_head.chars().all(|c| c.is_ascii_hexdigit()) {
            (None, Some(raw_head), true)
        } else {
            (None, None, false)
        };
        let real = if exists {
            std::fs::canonicalize(&base).unwrap_or(base)
        } else {
            base
        };
        found.push(WorktreeEntry {
            path: plain(&real),
            branch,
            head,
            main: false,
            detached,
            prunable: !exists,
        });
    }
    Ok(found)
}

/// `git worktree list --porcelain`, as the folder each branch is checked out
/// in. The main checkout comes first. Detached and prunable entries are omitted.
pub fn worktree_branches(repo: &gix::Repository) -> Found<Vec<(String, String)>> {
    Ok(list_worktrees(repo)?
        .into_iter()
        .filter_map(|wt| (!wt.prunable).then_some((wt.branch?, wt.path)))
        .collect())
}

/// One commit of a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    pub sha: String,
    pub subject: String,
    /// `git log --format=%cI`.
    pub committed_at: String,
}

/// `git log --max-count=<limit> --format=… <base>..HEAD`: newest first.
/// `None` when `base` names nothing.
pub fn commits_since(
    repo: &gix::Repository,
    base: &str,
    limit: usize,
) -> Found<Option<Vec<Logged>>> {
    let (Some(base), Some(head)) = (resolve(repo, base)?, head_commit(repo)?) else {
        return Ok(None);
    };
    let walk = repo
        .rev_walk([head])
        .sorting(gix::revision::walk::Sorting::ByCommitTime(
            gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
        ))
        .with_hidden([base])
        .all()
        .map_err(any)?;
    let mut commits = Vec::new();
    for info in walk.take(limit) {
        let commit = info.map_err(any)?.object().map_err(any)?;
        let message = commit.message_raw_sloppy();
        let subject = message
            .lines()
            .next()
            .map(|line| line.to_str_lossy().into_owned())
            .unwrap_or_default();
        let time = commit.committer().map_err(any)?.time().map_err(any)?;
        commits.push(Logged {
            sha: commit.id.to_string(),
            subject,
            committed_at: iso8601(time.seconds, time.offset),
        });
    }
    Ok(Some(commits))
}

/// `%cI`: `2026-12-23T10:00:00+01:00`, `+00:00` for UTC.
pub fn iso8601(seconds: i64, offset: i32) -> String {
    let local = seconds + i64::from(offset);
    let days = local.div_euclid(86_400);
    let rest = local.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60,
        abs / 3_600,
        abs % 3_600 / 60,
    )
}

/// `git rev-parse --git-common-dir` as an absolute folder.
pub fn common_dir(repo: &gix::Repository) -> PathBuf {
    let dir = repo.common_dir();
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned())
}

/// Where git keeps a checkout's state, for whoever watches it. The paths are
/// canonical.
pub struct GitDirs {
    pub work_tree: PathBuf,
    /// The checkout's own: `HEAD` and the index.
    pub git_dir: PathBuf,
    /// Shared by a repository's worktrees: refs and config.
    pub common_dir: PathBuf,
}

/// Strips Windows `\\?\` verbatim prefixes after canonicalization.
#[cfg(windows)]
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

#[cfg(not(windows))]
fn strip_verbatim(path: PathBuf) -> PathBuf {
    path
}

fn real_clean(path: &Path) -> PathBuf {
    strip_verbatim(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()))
}

/// The git folders of the checkout `folder` is in.
pub fn git_dirs(folder: &Path) -> Option<GitDirs> {
    let repo = open(folder.to_str()?).ok()?;
    Some(GitDirs {
        work_tree: real_clean(repo.workdir()?),
        git_dir: real_clean(repo.git_dir()),
        common_dir: real_clean(repo.common_dir()),
    })
}

/// Resolved checkout identity for a path inside a git working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    /// Top folder of this checkout (canonical; without `\\?\` on Windows).
    pub top: PathBuf,
    /// Shared git directory (`--git-common-dir`, canonical).
    pub common_dir: PathBuf,
    /// True for a linked worktree (`git_dir != common_dir`).
    pub linked: bool,
    /// Checked-out branch name, or `None` on detached HEAD.
    pub branch: Option<String>,
    /// Commit id of HEAD, or `None` on an unborn branch.
    pub head: Option<String>,
}

impl Checkout {
    /// The main working tree folder for a linked worktree, or `None` for the
    /// main checkout itself or a worktree belonging to a bare repository.
    pub fn main_checkout(&self) -> Option<PathBuf> {
        if !self.linked {
            return None;
        }
        if self.common_dir.file_name() != Some(std::ffi::OsStr::new(".git")) {
            return None;
        }
        let main = gix::open(&self.common_dir).ok()?;
        if main.is_bare() {
            return None;
        }
        self.common_dir.parent().map(Path::to_path_buf)
    }
}

/// Resolves which git checkout contains `path`, from any subfolder (or an
/// existing file inside the checkout). Returns `None` if `path` does not exist,
/// is not inside a working tree (including bare repos and `.git` internals),
/// or gix cannot open it with full trust.
pub fn checkout_of(path: &Path) -> Option<Checkout> {
    let meta = std::fs::metadata(path).ok()?;
    let start = if meta.is_file() { path.parent()? } else { path };
    let start_str = start.to_str()?;
    let repo = open(start_str).ok()?;
    if !inside_work_tree(&repo, start_str) {
        return None;
    }
    let top = real_clean(repo.workdir()?);
    let git_dir = real_clean(repo.git_dir());
    let common_dir = real_clean(repo.common_dir());
    let linked = git_dir != common_dir;
    let branch = head_branch(&repo).ok().flatten();
    let head = head_commit(&repo).ok().flatten().map(|id| id.to_string());
    Some(Checkout {
        top,
        common_dir,
        linked,
        branch,
        head,
    })
}

/// Normalizes a path string for cross-platform comparison (strips Windows
/// `\\?\` verbatim prefix, converts `\` to `/`, drops trailing slashes except
/// roots).
#[cfg(test)]
pub(crate) fn normalize_windows_or_posix(raw: &str) -> String {
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let slashed = stripped.replace('\\', "/");
    if slashed == "/" || (slashed.len() == 3 && slashed.ends_with(":/")) {
        slashed
    } else {
        let trimmed = slashed.trim_end_matches('/');
        if trimmed.is_empty() {
            slashed
        } else {
            trimmed.to_owned()
        }
    }
}

/// `git config --get <key>`: the last value set, none if there is none.
pub fn config_value(repo: &gix::Repository, key: &str) -> Option<String> {
    repo.config_snapshot()
        .string(key)
        .map(|value| value.to_str_lossy().into_owned())
}

/// Batched metadata read in a single repository open (replaces 6–8 separate
/// `gix` opens per status poll).
#[derive(Debug, Clone)]
pub struct StatusMeta {
    pub inside_work_tree: bool,
    pub toplevel: Option<String>,
    pub branch: Option<String>,
    pub primary_remote: Option<(String, String)>,
    pub default_branch: Option<String>,
    pub has_head: bool,
}

pub fn status_meta(repo: &gix::Repository, cwd: &str) -> Found<StatusMeta> {
    let inside = inside_work_tree(repo, cwd);
    if !inside {
        return Ok(StatusMeta {
            inside_work_tree: false,
            toplevel: None,
            branch: None,
            primary_remote: None,
            default_branch: None,
            has_head: false,
        });
    }
    let toplevel = toplevel(repo);
    let branch = head_branch(repo)?;
    let primary_remote = primary_remote(repo)?;
    let default_branch = match primary_remote.as_ref() {
        Some((remote, _)) => remote_default_branch(repo, remote)?,
        None => None,
    };
    let has_head = head_commit(repo)?.is_some();
    Ok(StatusMeta {
        inside_work_tree: true,
        toplevel,
        branch,
        primary_remote,
        default_branch,
        has_head,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// A folder of a test's own, removed after it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("domovoi-gix-{name}-{}", crate::util::new_uuid()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn command(dir: &Path) -> Command {
        let mut c = Command::new("git");
        c.current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t");
        c
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        git_at(dir, "2026-12-23T10:00:00+0000", args)
    }

    fn git_at(dir: &Path, date: &str, args: &[&str]) -> String {
        let out = command(dir)
            .env("GIT_COMMITTER_DATE", date)
            .env("GIT_AUTHOR_DATE", date)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
    }

    /// What `git` says, or none when it fails.
    fn asked(dir: &Path, args: &[&str]) -> Option<String> {
        let out = command(dir).args(args).output().unwrap();
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    }

    fn open_at(dir: &Path) -> gix::Repository {
        open(dir.to_str().unwrap()).expect("gix opens it")
    }

    /// `ours` on main with a remote `origin` that has one commit more, and a
    /// local commit the remote lacks: one ahead, one behind.
    fn cloned(scratch: &Scratch) -> PathBuf {
        let remote = scratch.path("remote.git");
        git(
            &scratch.0,
            &["init", "-q", "--bare", "-b", "main", "remote.git"],
        );
        git(
            &scratch.0,
            &["clone", "-q", remote.to_str().unwrap(), "theirs"],
        );
        let theirs = scratch.path("theirs");
        git(&theirs, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&theirs, &["push", "-q", "origin", "HEAD:main"]);
        git(
            &scratch.0,
            &["clone", "-q", remote.to_str().unwrap(), "ours"],
        );
        git(&theirs, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(&theirs, &["push", "-q", "origin", "HEAD:main"]);
        let ours = scratch.path("ours");
        git(&ours, &["commit", "-q", "--allow-empty", "-m", "mine"]);
        git(&ours, &["fetch", "-q", "origin"]);
        ours
    }

    #[test]
    fn the_branch_and_the_commit_are_what_git_says() {
        let scratch = Scratch::new("head");
        let dir = scratch.path("repo");
        std::fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        let repo = open_at(&dir);
        // Unborn.
        assert_eq!(head_branch(&repo), Ok(Some("main".into())));
        assert_eq!(head_commit(&repo), Ok(None));
        assert!(asked(&dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_none());

        git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&dir, &["branch", "feature/x"]);
        git(&dir, &["checkout", "-q", "feature/x"]);
        let repo = open_at(&dir);
        assert_eq!(
            head_branch(&repo),
            Ok(asked(&dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]))
        );
        assert_eq!(
            head_commit(&repo).unwrap().map(|id| id.to_string()),
            asked(&dir, &["rev-parse", "HEAD"])
        );

        git(&dir, &["checkout", "-q", "--detach"]);
        let repo = open_at(&dir);
        assert_eq!(head_branch(&repo), Ok(None));
        assert!(asked(&dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).is_none());
    }

    #[test]
    fn the_top_folder_is_what_git_says_through_a_symbolic_link() {
        let scratch = Scratch::new("top");
        let real = scratch.path("real");
        std::fs::create_dir_all(real.join("sub/deeper")).unwrap();
        git(&real, &["init", "-q", "-b", "main"]);
        #[cfg(unix)]
        {
            let link = scratch.path("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            for start in [
                real.clone(),
                real.join("sub/deeper"),
                link.clone(),
                link.join("sub"),
            ] {
                let repo = open_at(&start);
                assert_eq!(
                    toplevel(&repo),
                    asked(&start, &["rev-parse", "--show-toplevel"]),
                    "from {start:?}"
                );
            }
        }
        let repo = open_at(&real);
        assert_eq!(
            toplevel(&repo),
            asked(&real, &["rev-parse", "--show-toplevel"])
        );
    }

    #[test]
    fn being_inside_a_work_tree_is_what_git_says() {
        let scratch = Scratch::new("inside");
        let ours = cloned(&scratch);
        std::fs::create_dir_all(ours.join("sub")).unwrap();
        let linked = scratch.path("linked");
        git(
            &ours,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "wt",
                linked.to_str().unwrap(),
            ],
        );
        let cases = [
            ours.clone(),
            ours.join("sub"),
            ours.join(".git"),
            ours.join(".git/refs"),
            linked.clone(),
            scratch.path("remote.git"),
        ];
        for dir in cases {
            let want =
                asked(&dir, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true");
            let got = open_at(&dir);
            assert_eq!(
                inside_work_tree(&got, dir.to_str().unwrap()),
                want,
                "{dir:?}"
            );
        }
    }

    #[test]
    fn a_folder_without_a_repository_is_unavailable() {
        let scratch = Scratch::new("none");
        assert_eq!(open(scratch.0.to_str().unwrap()).err(), Some(Unavailable));
    }

    #[test]
    fn remotes_urls_and_the_default_branch_are_what_git_says() {
        let scratch = Scratch::new("remotes");
        let ours = cloned(&scratch);
        git(
            &ours,
            &["remote", "add", "alpha", "https://example.com/a/b.git"],
        );
        git(&ours, &["remote", "set-head", "origin", "main"]);
        let repo = open_at(&ours);
        assert_eq!(
            remote_names(&repo).join("\n"),
            asked(&ours, &["remote"]).unwrap()
        );
        for name in ["origin", "alpha"] {
            assert_eq!(
                remote_url(&repo, name),
                Ok(asked(&ours, &["remote", "get-url", name])),
                "{name}"
            );
        }
        assert_eq!(remote_url(&repo, "nope"), Ok(None));
        assert_eq!(
            primary_remote(&repo).unwrap().map(|(name, _)| name),
            Some("origin".into())
        );
        assert_eq!(
            remote_default_branch(&repo, "origin"),
            Ok(Some("main".into()))
        );
        assert_eq!(remote_default_branch(&repo, "alpha"), Ok(None));
    }

    #[test]
    fn a_rewritten_remote_url_is_what_git_says() {
        let scratch = Scratch::new("rewrite");
        let dir = scratch.path("repo");
        std::fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["remote", "add", "origin", "gh:owner/name.git"]);
        git(
            &dir,
            &["config", "url.https://github.com/.insteadOf", "gh:"],
        );
        let repo = open_at(&dir);
        assert_eq!(
            remote_url(&repo, "origin"),
            Ok(asked(&dir, &["remote", "get-url", "origin"]))
        );
        assert_eq!(
            remote_url(&repo, "origin"),
            Ok(Some("https://github.com/owner/name.git".into()))
        );
    }

    #[test]
    fn the_upstream_and_the_counts_are_what_git_says() {
        let scratch = Scratch::new("counts");
        let ours = cloned(&scratch);
        let repo = open_at(&ours);
        let (name, id) = upstream(&repo).unwrap().expect("an upstream");
        assert_eq!(name, "refs/remotes/origin/main");
        assert_eq!(
            Some(id.to_string()),
            asked(&ours, &["rev-parse", "@{upstream}"])
        );
        let counts = asked(
            &ours,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        )
        .unwrap();
        let mut it = counts.split_whitespace().map(|n| n.parse::<u64>().unwrap());
        let want = (it.next().unwrap(), it.next().unwrap());
        assert_eq!(want, (1, 1));
        assert_eq!(ahead_behind(&repo), Ok(Some(want)));

        // A branch that follows nothing.
        git(&ours, &["checkout", "-q", "-b", "alone"]);
        let repo = open_at(&ours);
        assert!(asked(&ours, &["rev-parse", "@{u}"]).is_none());
        assert_eq!(upstream(&repo), Ok(None));
        assert_eq!(ahead_behind(&repo), Ok(None));
    }

    #[test]
    fn merge_bases_and_ancestors_are_what_git_says() {
        let scratch = Scratch::new("bases");
        let ours = cloned(&scratch);
        let repo = open_at(&ours);
        let id = |spec: &str| resolve(&repo, spec).unwrap().unwrap();
        let (head, theirs) = (id("HEAD"), id("origin/main"));
        assert_eq!(
            merge_base(&repo, head, theirs)
                .unwrap()
                .map(|id| id.to_string()),
            asked(&ours, &["merge-base", "HEAD", "origin/main"])
        );
        let first = id("HEAD~1");
        for (a, b) in [(first, head), (head, first), (head, theirs), (theirs, head)] {
            let want = command(&ours)
                .args([
                    "merge-base",
                    "--is-ancestor",
                    &a.to_string(),
                    &b.to_string(),
                ])
                .status()
                .unwrap()
                .success();
            assert_eq!(is_ancestor(&repo, a, b), Ok(want), "{a} {b}");
        }
        assert!(resolve(&repo, "no-such-branch").is_err());
        assert_eq!(
            resolve(&repo, "origin/main")
                .unwrap()
                .map(|id| id.to_string()),
            asked(&ours, &["rev-parse", "origin/main"])
        );
    }

    #[test]
    fn the_branches_are_listed_as_git_lists_them() {
        let scratch = Scratch::new("refs");
        let ours = cloned(&scratch);
        // Branches with the same time, older and newer ones.
        git_at(
            &ours,
            "2026-12-24T10:00:00+0000",
            &["commit", "-q", "--allow-empty", "-m", "late"],
        );
        git(&ours, &["branch", "b-same"]);
        git(&ours, &["branch", "a-same"]);
        git_at(
            &ours,
            "2026-01-01T10:00:00+0000",
            &["branch", "old", "HEAD~2"],
        );
        let repo = open_at(&ours);
        let got: Vec<String> = list_branches(&repo)
            .unwrap()
            .into_iter()
            .map(|l| l.full_name)
            .filter(|name| !name.ends_with("/HEAD"))
            .collect();
        let want: Vec<String> = asked(
            &ours,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname)",
                "refs/heads",
                "refs/remotes",
            ],
        )
        .unwrap()
        .lines()
        .filter(|name| !name.ends_with("/HEAD"))
        .map(str::to_owned)
        .collect();
        assert_eq!(got, want);
        assert_eq!(ref_exists(&repo, "refs/heads/old"), Ok(true));
        assert_eq!(ref_exists(&repo, "refs/heads/nope"), Ok(false));
        assert_eq!(ref_exists(&repo, "refs/heads/o"), Ok(false));
    }

    #[test]
    fn the_worktrees_are_what_git_says() {
        let scratch = Scratch::new("trees");
        let ours = cloned(&scratch);
        let linked = scratch.path("linked");
        git(
            &ours,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "wt/branch",
                linked.to_str().unwrap(),
            ],
        );
        let want: Vec<(String, String)> = {
            let out = asked(&ours, &["worktree", "list", "--porcelain"]).unwrap();
            let mut path = None;
            let mut found = vec![];
            for line in out.lines() {
                if let Some(p) = line.strip_prefix("worktree ") {
                    path = Some(p.to_owned());
                } else if let (Some(b), Some(p)) = (line.strip_prefix("branch refs/heads/"), &path)
                {
                    found.push((b.to_owned(), p.clone()));
                }
            }
            found
        };
        // From the main checkout and from the linked one.
        for start in [&ours, &linked] {
            let repo = open_at(start);
            let mut got = worktree_branches(&repo).unwrap();
            got.sort();
            let mut want = want.clone();
            want.sort();
            assert_eq!(got, want, "from {start:?}");
            assert_eq!(
                common_dir(&repo).to_string_lossy().trim_end_matches('/'),
                asked(
                    start,
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"]
                )
                .unwrap(),
                "from {start:?}"
            );
        }
    }

    #[test]
    fn the_log_is_what_git_says() {
        let scratch = Scratch::new("log");
        let dir = scratch.path("repo");
        std::fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&dir, &["checkout", "-q", "-b", "topic"]);
        // Zones east and west of UTC, UTC, and a half-hour zone.
        for (i, date) in [
            "2026-12-23T10:00:00+0000",
            "2026-12-23T11:00:00+0130",
            "2026-12-23T12:30:00-0500",
            "2026-12-31T23:59:59+0530",
            "2024-02-29T00:00:00-0800",
        ]
        .iter()
        .enumerate()
        {
            git_at(
                &dir,
                date,
                &[
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    &format!("subject {i}\n\nbody"),
                ],
            );
        }
        let repo = open_at(&dir);
        let want: Vec<Logged> = asked(
            &dir,
            &[
                "log",
                "--max-count=4",
                "--format=%H%x1f%s%x1f%cI",
                "main..HEAD",
            ],
        )
        .unwrap()
        .lines()
        .map(|line| {
            let mut it = line.split('\u{1f}');
            Logged {
                sha: it.next().unwrap().into(),
                subject: it.next().unwrap().into(),
                committed_at: it.next().unwrap().into(),
            }
        })
        .collect();
        assert_eq!(want.len(), 4);
        assert_eq!(commits_since(&repo, "main", 4), Ok(Some(want)));
    }

    #[test]
    fn a_config_value_is_what_git_says() {
        let scratch = Scratch::new("config");
        let dir = scratch.path("repo");
        std::fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "lfs.storage", "somewhere"]);
        git(&dir, &["config", "branch.main.remote", "up"]);
        let repo = open_at(&dir);
        for key in ["lfs.storage", "branch.main.remote", "branch.main.merge"] {
            assert_eq!(
                config_value(&repo, key),
                asked(&dir, &["config", "--get", key]),
                "{key}"
            );
        }
    }

    #[test]
    fn dates_are_written_as_git_writes_them() {
        assert_eq!(iso8601(0, 0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso8601(1782210600, 5_400), "2026-06-23T12:00:00+01:30");
        assert_eq!(iso8601(86_399, -18_000), "1970-01-01T18:59:59-05:00");
        assert_eq!(iso8601(-1, 0), "1969-12-31T23:59:59+00:00");
    }

    #[test]
    fn checkout_of_resolves_subfolders_linked_detached_bare_and_missing() {
        let scratch = Scratch::new("checkout-of");
        let ours = cloned(&scratch);
        std::fs::create_dir_all(ours.join("sub/deeper")).unwrap();
        let file = ours.join("sub/deeper/a.txt");
        std::fs::write(&file, "hi").unwrap();
        let real_ours = std::fs::canonicalize(&ours).unwrap();
        let real_common = std::fs::canonicalize(ours.join(".git")).unwrap();

        // Main checkout from root, subfolder, and file inside subfolder.
        for target in [ours.as_path(), ours.join("sub/deeper").as_path(), file.as_path()] {
            let c = checkout_of(target).unwrap();
            assert_eq!(c.top, real_ours);
            assert_eq!(c.common_dir, real_common);
            assert!(!c.linked);
            assert_eq!(c.branch.as_deref(), Some("main"));
            assert!(c.head.is_some());
            assert_eq!(c.main_checkout(), None);
        }

        // Bare repo and `.git` internals return None.
        assert_eq!(checkout_of(&scratch.path("remote.git")), None);
        assert_eq!(checkout_of(&ours.join(".git")), None);

        // Linked worktree on a branch, from root and subfolder.
        let wt = scratch.path("wt-branch");
        git(
            &ours,
            &["worktree", "add", "-q", "-b", "feat/x", wt.to_str().unwrap()],
        );
        std::fs::create_dir_all(wt.join("nested/dir")).unwrap();
        let real_wt = std::fs::canonicalize(&wt).unwrap();
        let c = checkout_of(&wt.join("nested/dir")).unwrap();
        assert_eq!(c.top, real_wt);
        assert_eq!(c.common_dir, real_common);
        assert!(c.linked);
        assert_eq!(c.branch.as_deref(), Some("feat/x"));
        assert!(c.head.is_some());
        assert_eq!(c.main_checkout(), Some(real_ours.clone()));

        // Detached linked worktree.
        let detached = scratch.path("wt-detached");
        git(
            &ours,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                detached.to_str().unwrap(),
            ],
        );
        let real_detached = std::fs::canonicalize(&detached).unwrap();
        let c = checkout_of(&detached).unwrap();
        assert_eq!(c.top, real_detached);
        assert_eq!(c.common_dir, real_common);
        assert!(c.linked);
        assert_eq!(c.branch, None);
        assert!(c.head.is_some());
        assert_eq!(c.main_checkout(), Some(real_ours.clone()));

        // Deleted worktree returns None (does not walk up into a parent repo).
        let nested_wt = ours.join(".claude/worktrees/gone");
        std::fs::create_dir_all(ours.join(".claude/worktrees")).unwrap();
        git(
            &ours,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/gone",
                nested_wt.to_str().unwrap(),
            ],
        );
        std::fs::remove_dir_all(&nested_wt).unwrap();
        assert_eq!(checkout_of(&nested_wt), None);

        // list_worktrees includes detached and prunable entries; worktree_branches omits them.
        let repo = open_at(&ours);
        let all = list_worktrees(&repo).unwrap();
        assert!(all.iter().any(|e| e.main && e.branch.as_deref() == Some("main")));
        assert!(all.iter().any(|e| !e.main && e.branch.as_deref() == Some("feat/x") && !e.prunable));
        assert!(all.iter().any(|e| !e.main && e.detached && e.branch.is_none() && e.head.is_some() && !e.prunable));
        assert!(all.iter().any(|e| !e.main && e.branch.as_deref() == Some("feat/gone") && e.prunable));
        let branches = worktree_branches(&repo).unwrap();
        assert!(branches.iter().any(|(b, _)| b == "feat/x"));
        assert!(!branches.iter().any(|(b, _)| b == "feat/gone"));

        // Worktree of a bare repository has linked=true and main_checkout() == None.
        let bare_wt = scratch.path("bare-wt");
        git(
            &scratch.path("remote.git"),
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "bare-topic",
                bare_wt.to_str().unwrap(),
            ],
        );
        let c = checkout_of(&bare_wt).unwrap();
        assert!(c.linked);
        assert_eq!(c.branch.as_deref(), Some("bare-topic"));
        assert_eq!(c.main_checkout(), None);

        // Windows verbatim and separator normalization.
        assert_eq!(
            normalize_windows_or_posix(r"\\?\C:\repo\sub\"),
            "C:/repo/sub"
        );
        assert_eq!(normalize_windows_or_posix(r"C:\"), "C:/");
        assert_eq!(normalize_windows_or_posix("/tmp/repo/"), "/tmp/repo");
    }
}
