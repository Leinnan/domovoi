//! Native filesystem watcher for open workspaces (FSEvents / inotify /
//! ReadDirectoryChangesW via `notify`), with debounced tree invalidation and
//! shared per-`cwd` VCS status refreshes.
//!
//! Multiple clients watching the same workspace share one OS watcher and one
//! VCS status cache. If registering a native watcher fails (OS watch limit,
//! network filesystem, permission error), the root falls back cleanly to the
//! optimized polling loop.

use crate::vcs;
use crate::workspace;
use domovoi_model::typed::{VcsBranchStatus, VcsStatusLocal, VcsStatusRemote};
use domovoi_vcs::GitDirs;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{OnceCell, broadcast, watch};

const TREE_DEBOUNCE: Duration = Duration::from_millis(150);
const VCS_DEBOUNCE: Duration = Duration::from_millis(250);
/// Changes that keep coming do not put the status off for longer than this.
const VCS_MAX_WAIT: Duration = Duration::from_secs(2);
const FALLBACK_POLL: Duration = Duration::from_secs(4);
const SAFETY_POLL: Duration = Duration::from_secs(30);
const IDLE_GRACE: Duration = Duration::from_secs(30);
const MAX_DIR_BATCH: usize = 64;
/// Past this many rewritten files in one batch the workspace is reloaded.
const MAX_MODIFIED_BATCH: usize = 512;
/// Raw events waiting for the debouncer; past this the workspace is reloaded.
const DIRTY_QUEUE: usize = 4096;

/// A debounced filesystem change pushed to `projects.subscribeChanges` clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChangeEvent {
    /// Relative parent directories (`""` = workspace root) whose entries changed.
    pub directories: Vec<String>,
    /// True when too many directories changed (or watcher overflowed): reload visible dirs.
    pub reset: bool,
    /// Relative paths of files rewritten in place, which no directory lists.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub modified: Vec<String>,
}

impl WorkspaceChangeEvent {
    /// Everything shown may be out of date.
    pub fn reset() -> Self {
        Self {
            directories: Vec::new(),
            reset: true,
            modified: Vec::new(),
        }
    }
}

/// Shared VCS status snapshot computed once per workspace and fanned out to all
/// subscribers of that `cwd`.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedVcsStatus {
    pub local: VcsStatusLocal,
    pub remote: Option<VcsStatusRemote>,
}

/// Shared VCS branch snapshot computed once per workspace.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedBranchStatus {
    pub branch: VcsBranchStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawKind {
    Tree,
    /// A work-tree file's contents, with the tree as it was.
    Content,
    Vcs,
    GitAttributes,
    /// What git ignores changed.
    Ignores,
}

struct RootState {
    root: PathBuf,
    canonical_key: PathBuf,
    fallback_poll: AtomicBool,
    tree_tx: broadcast::Sender<WorkspaceChangeEvent>,
    vcs_tx: watch::Sender<Option<SharedVcsStatus>>,
    branch_tx: watch::Sender<Option<SharedBranchStatus>>,
    dirty_tx: tokio::sync::mpsc::Sender<(RawKind, PathBuf)>,
    /// Events were dropped because the queue was full.
    overflowed: AtomicBool,
    /// Dropped with the state, which ends the debouncer.
    watcher: Mutex<Option<RecommendedWatcher>>,
    /// The OS watch is set up once, off the async threads.
    registered: OnceCell<()>,
    subscribers: Mutex<usize>,
    vcs_refresh_lock: tokio::sync::Mutex<()>,
    branch_refresh_lock: tokio::sync::Mutex<()>,
}

/// Manages reference-counted native watchers and shared VCS status snapshots.
pub struct WorkspaceWatcher {
    roots: Mutex<HashMap<PathBuf, Arc<RootState>>>,
    idle_grace: Duration,
}

/// Keeps a workspace watch alive while a client subscription is open.
pub struct WatchGuard {
    manager: Arc<WorkspaceWatcher>,
    state: Arc<RootState>,
}

impl WatchGuard {
    pub fn subscribe_tree(&self) -> broadcast::Receiver<WorkspaceChangeEvent> {
        self.state.tree_tx.subscribe()
    }

    pub fn subscribe_vcs(&self) -> watch::Receiver<Option<SharedVcsStatus>> {
        self.state.vcs_tx.subscribe()
    }

    pub fn subscribe_branch(&self) -> watch::Receiver<Option<SharedBranchStatus>> {
        self.state.branch_tx.subscribe()
    }

    #[cfg(test)]
    pub fn fallback_poll(&self) -> bool {
        self.state.fallback_poll.load(Ordering::Relaxed)
    }

    /// Returns the shared VCS status, computing it at most once across concurrent
    /// callers if none is cached yet or `force` is requested.
    pub async fn get_or_refresh_vcs(&self, force: bool) -> SharedVcsStatus {
        if !force && let Some(snapshot) = self.state.vcs_tx.borrow().clone() {
            return snapshot;
        }
        let _guard = self.state.vcs_refresh_lock.lock().await;
        if !force && let Some(snapshot) = self.state.vcs_tx.borrow().clone() {
            return snapshot;
        }
        let cwd = self.state.root.to_string_lossy().into_owned();
        let (local, remote) = tokio::join!(vcs::local_status(&cwd), vcs::remote_status(&cwd));
        let next = SharedVcsStatus { local, remote };
        let _ = self.state.vcs_tx.send_if_modified(|current| {
            if current.as_ref() == Some(&next) {
                false
            } else {
                *current = Some(next.clone());
                true
            }
        });
        next
    }

    /// Returns the shared branch status, computing it at most once across callers.
    pub async fn get_or_refresh_branch(&self, force: bool) -> SharedBranchStatus {
        if !force && let Some(snapshot) = self.state.branch_tx.borrow().clone() {
            return snapshot;
        }
        let _guard = self.state.branch_refresh_lock.lock().await;
        if !force && let Some(snapshot) = self.state.branch_tx.borrow().clone() {
            return snapshot;
        }
        let cwd = self.state.root.to_string_lossy().into_owned();
        let next = SharedBranchStatus {
            branch: vcs::branch_status(&cwd).await,
        };
        let _ = self.state.branch_tx.send_if_modified(|current| {
            if current.as_ref() == Some(&next) {
                false
            } else {
                *current = Some(next.clone());
                true
            }
        });
        next
    }
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        let now_zero = {
            let mut count = self
                .state
                .subscribers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *count = count.saturating_sub(1);
            *count == 0
        };
        if now_zero {
            let grace = self.manager.idle_grace;
            let manager = self.manager.clone();
            let key = self.state.canonical_key.clone();
            let state = self.state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(grace).await;
                let still_idle = {
                    let count = state
                        .subscribers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *count == 0
                };
                if still_idle {
                    let mut roots = manager
                        .roots
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if roots
                        .get(&key)
                        .is_some_and(|held| Arc::ptr_eq(held, &state))
                    {
                        roots.remove(&key);
                        workspace::set_watched(&key, false);
                        tracing::debug!(root = %key.display(), "stopped idle workspace watcher");
                    }
                }
            });
        }
    }
}

impl WorkspaceWatcher {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            roots: Mutex::new(HashMap::new()),
            idle_grace: IDLE_GRACE,
        })
    }

    /// Acquires a reference-counted watch guard for `cwd`, once it is watched.
    pub async fn acquire(self: &Arc<Self>, cwd: &str) -> WatchGuard {
        let raw = PathBuf::from(crate::util::expand_home(cwd));
        let canonical_key = std::fs::canonicalize(&raw).unwrap_or_else(|_| raw.clone());
        let state = {
            let mut roots = self
                .roots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(existing) = roots.get(&canonical_key) {
                *existing
                    .subscribers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
                existing.clone()
            } else {
                let state = start_root(raw, canonical_key.clone());
                roots.insert(canonical_key, state.clone());
                state
            }
        };
        // Made before the wait, so a caller that gives up still lets go.
        let guard = WatchGuard {
            manager: self.clone(),
            state,
        };
        guard
            .state
            .registered
            .get_or_init(|| async {
                let state = guard.state.clone();
                // Walking a large tree to watch it takes a while.
                let _ = tokio::task::spawn_blocking(move || register(&state)).await;
            })
            .await;
        guard
    }

    /// Reads the shared status of a watched `cwd` again and tells its subscribers.
    pub async fn refresh(self: &Arc<Self>, cwd: &str) {
        let raw = PathBuf::from(crate::util::expand_home(cwd));
        let key = std::fs::canonicalize(&raw).unwrap_or(raw);
        let watched = self
            .roots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&key);
        if watched {
            self.acquire(cwd).await.get_or_refresh_vcs(true).await;
        }
    }
}

fn start_root(root: PathBuf, canonical_key: PathBuf) -> Arc<RootState> {
    let (tree_tx, _) = broadcast::channel(64);
    let (vcs_tx, _) = watch::channel(None);
    let (branch_tx, _) = watch::channel(None);
    let (dirty_tx, dirty_rx) = tokio::sync::mpsc::channel(DIRTY_QUEUE);

    let state = Arc::new(RootState {
        root,
        canonical_key,
        fallback_poll: AtomicBool::new(true),
        tree_tx,
        vcs_tx,
        branch_tx,
        dirty_tx,
        overflowed: AtomicBool::new(false),
        watcher: Mutex::new(None),
        registered: OnceCell::new(),
        subscribers: Mutex::new(1),
        vcs_refresh_lock: tokio::sync::Mutex::new(()),
        branch_refresh_lock: tokio::sync::Mutex::new(()),
    });
    tokio::spawn(run_debouncer(Arc::downgrade(&state), dirty_rx));
    state
}

/// Sets up the OS watch of a root; without one it is polled.
fn register(state: &Arc<RootState>) {
    let root = state.canonical_key.clone();
    let git = domovoi_vcs::git_dirs(&root);
    let mut ignored = IgnoredDirs::new(&root, git.as_ref());
    let callback_root = root.clone();
    let callback_tx = state.dirty_tx.clone();
    let callback_state = Arc::downgrade(state);
    let watcher_res = notify::recommended_watcher(move |res: notify::Result<Event>| {
        let Some(state) = callback_state.upgrade() else {
            return;
        };
        match res {
            Ok(event) => {
                if let Some(kind) = classify_event(&callback_root, &event) {
                    if kind == RawKind::Ignores {
                        ignored.forget();
                    }
                    for path in event.paths {
                        // Filtered here, so a build's output never fills the queue.
                        if ignored.covers(&path) {
                            continue;
                        }
                        if callback_tx.try_send((kind, path)).is_err() {
                            state.overflowed.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(root = %callback_root.display(), %err, "workspace watcher error; falling back to polling");
                state.fallback_poll.store(true, Ordering::Relaxed);
                workspace::set_watched(&callback_root, false);
                let _ = state.tree_tx.send(WorkspaceChangeEvent::reset());
            }
        }
    });

    match watcher_res {
        Ok(mut watcher) => {
            if watcher.watch(&root, RecursiveMode::Recursive).is_ok() {
                if let Some(git) = &git {
                    watch_git_dirs(&mut watcher, &root, git);
                }
                state.fallback_poll.store(false, Ordering::Relaxed);
                workspace::set_watched(&root, true);
                *state
                    .watcher
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(watcher);
                tracing::debug!(root = %root.display(), "started workspace watcher");
            } else {
                tracing::warn!(root = %root.display(), "could not watch workspace; using polling fallback");
            }
        }
        Err(err) => {
            tracing::warn!(root = %root.display(), %err, "native watcher unavailable; using polling fallback");
        }
    }
}

/// Watches git's state where it lies outside the root: a project in a folder of
/// its repository, or a linked worktree. Objects are left out.
fn watch_git_dirs(watcher: &mut RecommendedWatcher, root: &Path, git: &GitDirs) {
    let mut dirs = Vec::new();
    for dir in [&git.git_dir, &git.common_dir] {
        if !dir.starts_with(root) {
            dirs.push((dir.clone(), RecursiveMode::NonRecursive));
        }
    }
    if !git.common_dir.starts_with(root) {
        dirs.push((git.common_dir.join("refs"), RecursiveMode::Recursive));
        dirs.push((git.common_dir.join("info"), RecursiveMode::NonRecursive));
    }
    dirs.dedup_by(|a, b| a.0 == b.0);
    for (dir, mode) in dirs {
        if dir.is_dir()
            && let Err(err) = watcher.watch(&dir, mode)
        {
            tracing::debug!(dir = %dir.display(), %err, "could not watch git dir");
        }
    }
}

/// Which folders of a workspace git ignores, so that a build's output is not
/// reported. A file ignored in a folder that isn't stays reported: the tree
/// shows it.
struct IgnoredDirs {
    /// The work tree's top, above the root for a project in a folder of it.
    top: PathBuf,
    /// The repository's `info/exclude` and the user's own file.
    anywhere: Vec<Gitignore>,
    /// Each folder's `.gitignore`, read when first asked about.
    files: HashMap<PathBuf, Option<Gitignore>>,
    folders: HashMap<PathBuf, bool>,
}

/// Past this many remembered folders the answers are worked out again.
const MAX_REMEMBERED_FOLDERS: usize = 10_000;

fn rules_of(folder: &Path, file: &Path) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new(folder);
    if !file.is_file() || builder.add(file).is_some() {
        return None;
    }
    builder.build().ok()
}

impl IgnoredDirs {
    fn new(root: &Path, git: Option<&GitDirs>) -> Self {
        let top = git.map_or_else(|| root.to_owned(), |g| g.work_tree.clone());
        let mut this = Self {
            top,
            anywhere: Vec::new(),
            files: HashMap::new(),
            folders: HashMap::new(),
        };
        if let Some(git) = git {
            this.anywhere
                .extend(rules_of(&this.top, &git.common_dir.join("info/exclude")));
            this.anywhere.push(Gitignore::global().0);
        }
        this
    }

    fn forget(&mut self) {
        self.files.clear();
        self.folders.clear();
    }

    /// Whether `path` lies in an ignored folder.
    fn covers(&mut self, path: &Path) -> bool {
        if self.folders.len() > MAX_REMEMBERED_FOLDERS {
            self.forget();
        }
        !path.components().any(|c| c.as_os_str() == ".git")
            && path.parent().is_some_and(|folder| self.ignored(folder))
    }

    fn ignored(&mut self, folder: &Path) -> bool {
        if folder == self.top || !folder.starts_with(&self.top) {
            return false;
        }
        if let Some(known) = self.folders.get(folder) {
            return *known;
        }
        let ignored = folder.parent().is_some_and(|p| self.ignored(p)) || self.matches(folder);
        self.folders.insert(folder.to_owned(), ignored);
        ignored
    }

    /// The nearest rule that names `folder` decides.
    fn matches(&mut self, folder: &Path) -> bool {
        let mut at = folder.parent();
        while let Some(above) = at {
            let rules = self
                .files
                .entry(above.to_owned())
                .or_insert_with(|| rules_of(above, &above.join(".gitignore")));
            if let Some(rules) = rules {
                let found = rules.matched(folder, true);
                if !found.is_none() {
                    return found.is_ignore();
                }
            }
            if above == self.top {
                break;
            }
            at = above.parent();
        }
        let relative = folder.strip_prefix(&self.top).unwrap_or(folder);
        self.anywhere
            .iter()
            .map(|rules| rules.matched(relative, true))
            .find(|found| !found.is_none())
            .is_some_and(|found| found.is_ignore())
    }
}

fn is_ignored_git_noise(path: &Path) -> bool {
    let mut in_git = false;
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if s == ".git" {
            in_git = true;
            continue;
        }
        if in_git && matches!(s.as_ref(), "objects" | "logs" | "hooks" | "rr-cache") {
            return true;
        }
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    if name.starts_with("domovoi-checkpoint-") && name.ends_with(".index") {
        return true;
    }
    if in_git && name.ends_with(".lock") {
        return true;
    }
    false
}

fn is_git_metadata_path(path: &Path) -> bool {
    let mut seen_git = false;
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if s == ".git" {
            seen_git = true;
            continue;
        }
        if seen_git
            && matches!(
                s.as_ref(),
                "HEAD"
                    | "index"
                    | "packed-refs"
                    | "refs"
                    | "config"
                    | "MERGE_HEAD"
                    | "REBASE_HEAD"
                    | "CHERRY_PICK_HEAD"
                    | "info"
            )
        {
            return true;
        }
    }
    false
}

fn is_gitattributes_path(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    name == Some(".gitattributes")
        || (name == Some("attributes")
            && path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                == Some("info"))
}

fn is_ignore_rules_path(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    name == Some(".gitignore")
        || (name == Some("exclude") && path.parent().is_some_and(|p| p.ends_with(".git/info")))
}

fn classify_event(root: &Path, event: &Event) -> Option<RawKind> {
    if matches!(event.kind, EventKind::Access(_)) {
        return None;
    }
    let mut any_tree = false;
    let mut any_content = false;
    let mut any_vcs = false;
    let mut any_attrs = false;
    let mut any_ignores = false;
    for path in &event.paths {
        if is_ignored_git_noise(path) {
            continue;
        }
        if is_gitattributes_path(path) {
            any_attrs = true;
        }
        if is_ignore_rules_path(path) {
            any_ignores = true;
        }
        if is_git_metadata_path(path) || !path.starts_with(root) {
            any_vcs = true;
            continue;
        }
        match event.kind {
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any | EventKind::Other => {
                any_tree = true;
                any_vcs = true;
            }
            EventKind::Modify(modify) => {
                any_vcs = true;
                if matches!(
                    modify,
                    notify::event::ModifyKind::Name(_) | notify::event::ModifyKind::Any
                ) {
                    any_tree = true;
                } else {
                    any_content = true;
                }
            }
            EventKind::Access(_) => {}
        }
    }
    if any_ignores {
        Some(RawKind::Ignores)
    } else if any_attrs {
        Some(RawKind::GitAttributes)
    } else if any_tree {
        Some(RawKind::Tree)
    } else if any_content {
        Some(RawKind::Content)
    } else if any_vcs {
        Some(RawKind::Vcs)
    } else {
        None
    }
}

fn parent_rel_dir(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parent = rel.parent().unwrap_or(Path::new(""));
    let text = parent.to_string_lossy().replace('\\', "/");
    Some(text.trim_matches('/').to_owned())
}

/// When the status is read after a change at `now`, `first` being the oldest
/// change it has not seen.
fn vcs_due(first: &mut Option<tokio::time::Instant>) -> Option<tokio::time::Instant> {
    let now = tokio::time::Instant::now();
    let first = *first.get_or_insert(now);
    Some((now + VCS_DEBOUNCE).min(first + VCS_MAX_WAIT))
}

/// Gathers a root's raw changes into events. It holds the state only while it
/// works, and ends when the state is dropped.
async fn run_debouncer(
    weak: Weak<RootState>,
    mut rx: tokio::sync::mpsc::Receiver<(RawKind, PathBuf)>,
) {
    let mut tree_dirs: BTreeSet<String> = BTreeSet::new();
    let mut modified: BTreeSet<String> = BTreeSet::new();
    let mut tree_deadline: Option<tokio::time::Instant> = None;
    let mut vcs_deadline: Option<tokio::time::Instant> = None;
    let mut vcs_first: Option<tokio::time::Instant> = None;
    let mut next_poll = tokio::time::Instant::now() + FALLBACK_POLL;

    loop {
        let Some(fallback) = weak
            .upgrade()
            .map(|state| state.fallback_poll.load(Ordering::Relaxed))
        else {
            return;
        };
        let poll_wait = if fallback { FALLBACK_POLL } else { SAFETY_POLL };
        let sleep_until = [tree_deadline, vcs_deadline, Some(next_poll)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or_else(|| tokio::time::Instant::now() + poll_wait);

        tokio::select! {
            item = rx.recv() => {
                let (Some((kind, path)), Some(state)) = (item, weak.upgrade()) else { return };
                if state.overflowed.swap(false, Ordering::Relaxed) {
                    workspace::invalidate(&state.canonical_key);
                    let _ = state.tree_tx.send(WorkspaceChangeEvent::reset());
                }
                let tree_due = || tokio::time::Instant::now() + TREE_DEBOUNCE;
                match kind {
                    RawKind::GitAttributes => {
                        domovoi_vcs::lfs::invalidate_cache(&state.canonical_key);
                        workspace::invalidate(&state.canonical_key);
                        if let Some(dir) = parent_rel_dir(&state.canonical_key, &path) {
                            tree_dirs.insert(dir);
                        }
                        tree_deadline.get_or_insert_with(tree_due);
                    }
                    RawKind::Ignores => {
                        // Any entry may have changed how it is shown.
                        workspace::invalidate(&state.canonical_key);
                        let _ = state.tree_tx.send(WorkspaceChangeEvent::reset());
                    }
                    RawKind::Tree => {
                        if let Some(dir) = parent_rel_dir(&state.canonical_key, &path) {
                            tree_dirs.insert(dir);
                        }
                        tree_deadline.get_or_insert_with(tree_due);
                    }
                    RawKind::Content => {
                        if let Ok(rel) = path.strip_prefix(&state.canonical_key) {
                            modified.insert(rel.to_string_lossy().replace('\\', "/"));
                            tree_deadline.get_or_insert_with(tree_due);
                        }
                    }
                    RawKind::Vcs => {}
                }
                vcs_deadline = vcs_due(&mut vcs_first);
            }
            _ = tokio::time::sleep_until(sleep_until) => {
                let Some(state) = weak.upgrade() else { return };
                let fired = tokio::time::Instant::now();
                if tree_deadline.is_some_and(|d| fired >= d) {
                    tree_deadline = None;
                    let directories = std::mem::take(&mut tree_dirs);
                    let files = std::mem::take(&mut modified);
                    if directories.len() > MAX_DIR_BATCH || files.len() > MAX_MODIFIED_BATCH {
                        workspace::invalidate(&state.canonical_key);
                        let _ = state.tree_tx.send(WorkspaceChangeEvent::reset());
                    } else if !directories.is_empty() || !files.is_empty() {
                        if !directories.is_empty() {
                            workspace::invalidate_index(&state.canonical_key);
                        }
                        let _ = state.tree_tx.send(WorkspaceChangeEvent {
                            directories: directories.into_iter().collect(),
                            reset: false,
                            modified: files.into_iter().collect(),
                        });
                    }
                }
                let do_vcs = vcs_deadline.is_some_and(|d| fired >= d);
                let do_poll = fired >= next_poll;
                if do_vcs || do_poll {
                    vcs_deadline = None;
                    vcs_first = None;
                    next_poll = fired + poll_wait;
                    // With nobody listening the snapshot is dropped, so the
                    // next subscriber is not handed an old one.
                    if state.vcs_tx.receiver_count() > 0 {
                        refresh_vcs_shared(&state).await;
                    } else {
                        state.vcs_tx.send_replace(None);
                    }
                    if state.branch_tx.receiver_count() > 0 {
                        refresh_branch_shared(&state).await;
                    } else {
                        state.branch_tx.send_replace(None);
                    }
                }
            }
        }
    }
}

async fn refresh_vcs_shared(state: &RootState) {
    let _guard = state.vcs_refresh_lock.lock().await;
    let cwd = state.root.to_string_lossy().into_owned();
    let (local, remote) = tokio::join!(vcs::local_status(&cwd), vcs::remote_status(&cwd));
    let next = SharedVcsStatus { local, remote };
    let _ = state.vcs_tx.send_if_modified(|current| {
        if current.as_ref() == Some(&next) {
            false
        } else {
            *current = Some(next.clone());
            true
        }
    });
}

async fn refresh_branch_shared(state: &RootState) {
    let _guard = state.branch_refresh_lock.lock().await;
    let cwd = state.root.to_string_lossy().into_owned();
    let next = SharedBranchStatus {
        branch: vcs::branch_status(&cwd).await,
    };
    let _ = state.branch_tx.send_if_modified(|current| {
        if current.as_ref() == Some(&next) {
            false
        } else {
            *current = Some(next.clone());
            true
        }
    });
    if let Some(host) = crate::adapters::HOST.get().cloned() {
        let root = state.root.clone();
        tokio::spawn(async move {
            crate::workspace_identity::sync_branches_for_checkout(host.orch(), &root).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_noise_and_metadata_paths_are_classified() {
        let root = Path::new("/repo");
        assert!(is_ignored_git_noise(Path::new("/repo/.git/objects/ab/cd")));
        assert!(is_ignored_git_noise(Path::new("/repo/.git/index.lock")));
        assert!(is_ignored_git_noise(Path::new(
            "/repo/.git/domovoi-checkpoint-123.index"
        )));
        assert!(!is_ignored_git_noise(Path::new("/repo/.git/index")));
        assert!(is_git_metadata_path(Path::new("/repo/.git/index")));
        assert!(is_git_metadata_path(Path::new("/repo/.git/HEAD")));
        assert!(is_git_metadata_path(Path::new(
            "/repo/.git/refs/heads/main"
        )));
        assert_eq!(
            parent_rel_dir(root, Path::new("/repo/src/lib.rs")),
            Some("src".into())
        );
        assert_eq!(
            parent_rel_dir(root, Path::new("/repo/README.md")),
            Some("".into())
        );
    }

    #[tokio::test]
    async fn debouncer_invalidates_and_emits_created_file_dir() {
        let dir = std::env::temp_dir().join(format!("domovoi-watch-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let manager = WorkspaceWatcher::new();
        let guard = manager.acquire(dir.to_str().unwrap()).await;
        let mut rx = guard.subscribe_tree();
        if !guard.fallback_poll() {
            std::fs::write(dir.join("sub/new.txt"), "hi").unwrap();
            let ev = tokio::time::timeout(Duration::from_secs(3), rx.recv())
                .await
                .expect("timed out waiting for watch event")
                .expect("watch channel closed");
            assert!(
                ev.reset || ev.directories.iter().any(|d| d == "sub"),
                "unexpected event: {ev:?}"
            );
        }
        drop(rx);
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_rewritten_file_is_named() {
        let dir = std::env::temp_dir().join(format!("domovoi-watch-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.txt"), "one").unwrap();
        let manager = WorkspaceWatcher::new();
        let guard = manager.acquire(dir.to_str().unwrap()).await;
        let mut rx = guard.subscribe_tree();
        if !guard.fallback_poll() {
            std::fs::write(dir.join("sub/a.txt"), "two").unwrap();
            let named = async {
                loop {
                    let event = rx.recv().await.expect("watch channel closed");
                    if event.modified.iter().any(|f| f == "sub/a.txt") {
                        return;
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(3), named)
                .await
                .expect("the rewritten file was never named");
        }
        drop(rx);
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-{name}-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    #[tokio::test]
    async fn an_idle_root_is_let_go() {
        let dir = scratch("idle");
        let manager = Arc::new(WorkspaceWatcher {
            roots: Mutex::new(HashMap::new()),
            idle_grace: Duration::from_millis(20),
        });
        let guard = manager.acquire(dir.to_str().unwrap()).await;
        let state = Arc::downgrade(&guard.state);
        drop(guard);
        let freed = async {
            while state.upgrade().is_some() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), freed)
            .await
            .expect("the root was kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_what_lies_in_an_ignored_folder_is_dropped() {
        let dir = scratch("ignored");
        std::fs::create_dir_all(dir.join("build/deep")).unwrap();
        std::fs::create_dir_all(dir.join("src/out")).unwrap();
        std::fs::write(dir.join(".gitignore"), "build/\n.env\nout/\n").unwrap();
        std::fs::write(dir.join("src/.gitignore"), "!out/\n").unwrap();
        let mut ignored = IgnoredDirs::new(&dir, None);
        assert!(ignored.covers(&dir.join("build/a.o")));
        assert!(ignored.covers(&dir.join("build/deep/a.o")));
        assert!(!ignored.covers(&dir.join("build")), "the folder itself");
        assert!(!ignored.covers(&dir.join(".env")), "the tree shows it");
        assert!(!ignored.covers(&dir.join("src/out/a")), "the nearer rule");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_project_in_a_folder_of_its_repository_hears_of_the_index() {
        let top = scratch("subfolder");
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(args)
                .current_dir(&top)
                .output()
                .unwrap();
            assert!(done.status.success(), "git {args:?}");
        };
        git(&["init", "-q"]);
        std::fs::create_dir_all(top.join("app")).unwrap();
        std::fs::write(top.join("app/a.txt"), "a").unwrap();
        let manager = WorkspaceWatcher::new();
        let guard = manager.acquire(top.join("app").to_str().unwrap()).await;
        let mut rx = guard.subscribe_vcs();
        guard.get_or_refresh_vcs(false).await;
        rx.borrow_and_update();
        if !guard.fallback_poll() {
            git(&["config", "user.email", "a@example.com"]);
            git(&["config", "user.name", "A"]);
            git(&["add", "."]);
            git(&["commit", "-qm", "a"]);
            // Only the git folder changed, above the project.
            tokio::time::timeout(Duration::from_secs(10), rx.changed())
                .await
                .expect("the status was not read again")
                .unwrap();
        }
        let _ = std::fs::remove_dir_all(&top);
    }
}
