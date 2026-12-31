//! What crosses FFI on each render: the parts of the view model that changed
//! since the view sent before, not the whole of it.
//!
//! At a long thread the view model is megabytes (2000 rows: 5.8 MB), and a
//! streamed token changes one row of it. `FfiApp` (the app the shells' core
//! runs) builds the full `ViewModel` as `DomovoiApp` does, compares it with the
//! one it built last time, and hands over a `ViewDelta`: each section only
//! when it changed, and of the thread page its header, its row order and its
//! changed rows. The shells keep the sections and rows and apply each delta
//! in order (`ViewDelta::apply` is the rule they follow). The first delta
//! after the core starts carries every section.

use crate::model::Mark;
use crate::present;
use crate::view::{
    AgentSessionsView, BotsView, ComposerView, ConnectionView, DiagramView, DiffFileEntryView,
    DiffPanelPatch, DiffPanelView, FilePreviewChange, FilesPanelPatch, FilesPanelView,
    FilesTreeView, FolderBrowserView, GitFileDiffView, GitPanelPatch, GitPanelView, IssuesView,
    ItemView, LimitsView, ModelGroupView, ModelRowView, PaletteView, PanelPatch, PanelView,
    ProjectCloneRowView, ProjectCloneSheetView, ProjectSettingsView, PullRequestsView,
    ScheduledThreadChoiceView, SettingsView, SideChatView, SidebarView, TaskInspectorView,
    ThreadPageView, ThreadRowView, ToastView, UsageView, ViewModel, WorkspaceTerminalsView,
};
use crate::{DomovoiApp, Effect, Event, Model};
use crux_core::{App, Command};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The view model's changes since the last view; `None` keeps a section.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewDelta {
    pub connection: Option<ConnectionView>,
    pub toast: Option<ToastChange>,
    pub sidebar: Option<SidebarPatch>,
    pub route: Option<String>,
    pub thread: Option<ThreadChange>,
    pub composer: Option<ComposerPatch>,
    pub panel: Option<PanelPatch>,
    pub side_chat: Option<SideChatChange>,
    pub task_inspector: Option<TaskInspectorChange>,
    pub palette: Option<PaletteChange>,
    pub settings: Option<SettingsPatch>,
    pub pull_requests: Option<PullRequestsView>,
    pub issues: Option<IssuesView>,
    pub limits: Option<LimitsView>,
    pub usage: Option<UsageView>,
    pub agent_sessions: Option<AgentSessionsView>,
    pub folder_browser: Option<FolderBrowserView>,
    pub clone_sheet: Option<ProjectCloneSheetView>,
    pub clones: Option<Vec<ProjectCloneRowView>>,
    pub diagrams: Option<Vec<DiagramView>>,
    pub workspace_terminals: Option<WorkspaceTerminalsView>,
    pub bots: Option<BotsView>,
}

/// How the thread list changed. A thread's row is the same wherever the list
/// shows it, so rows come once, and lists only name them.
///
/// The lists are, in this order: each section's rows, each project's threads,
/// each project's earlier threads, the settled, the snoozed and the surface threads.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarPatch {
    /// The list apart from its rows (every list in it is empty), when any of it changed.
    pub frame: Option<SidebarView>,
    /// The lists whose threads came, went or moved. Any other holds the
    /// threads the list at its place held before, or none.
    pub lists: Vec<ThreadList>,
    /// The rows that are new or changed.
    pub rows: Vec<ThreadRowView>,
}

/// One list of the thread list's.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadList {
    /// Its place among them (`SidebarPatch`).
    pub at: u32,
    pub thread_ids: Vec<String>,
}

/// How the composer changed.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ComposerPatch {
    /// The composer apart from the models it offers (`model_groups` and
    /// `favorite_models` are empty).
    pub frame: ComposerView,
    /// Those, when they changed.
    pub models: Option<OfferedModels>,
}

/// The models the composer's picker lists.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct OfferedModels {
    pub groups: Vec<ModelGroupView>,
    pub favorites: Vec<ModelRowView>,
}

/// How the settings changed: the two lists that follow threads at work come
/// without the rest.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsPatch {
    /// The settings apart from the two lists (empty in it), when any of it changed.
    pub frame: Option<SettingsView>,
    pub projects: Option<Vec<ProjectSettingsView>>,
    pub scheduled_thread_choices: Option<Vec<ScheduledThreadChoiceView>>,
}

/// The toast shown now (`None`: none).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastChange {
    pub toast: Option<ToastView>,
}

/// How the side chat changed.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum SideChatChange {
    /// No side chat open any more.
    Closed,
    /// The side chat's changes; another side chat comes whole.
    Page(Box<SideChatPatch>),
}

/// A side chat's changes.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SideChatPatch {
    /// The side chat apart from its rows (`items` is empty), when any of it changed.
    pub header: Option<SideChatView>,
    /// Every row's id in order, when rows came, went or moved.
    pub order: Option<Vec<String>>,
    /// The rows that are new or changed.
    pub rows: Vec<Arc<ItemView>>,
}

/// The task inspector open now (`None`: overview list).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskInspectorChange {
    pub task_inspector: Option<TaskInspectorView>,
}

/// The palette open now (`None`: closed).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteChange {
    pub palette: Option<PaletteView>,
}

/// How the thread page changed.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum ThreadChange {
    /// No thread page any more.
    Closed,
    /// The page's changes; a page for another thread than before comes whole.
    Page(Box<ThreadPatch>),
}

/// A thread page's changes.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadPatch {
    /// The page apart from its rows (`items` is empty), when any of it changed.
    pub header: Option<ThreadPageView>,
    /// Every row's id in order, when rows came, went or moved.
    pub order: Option<Vec<String>>,
    /// The rows that are new or changed.
    pub rows: Vec<Arc<ItemView>>,
}

impl ViewDelta {
    /// What changed from `old` (`None`: nothing sent yet, so everything) to `new`.
    pub fn between(old: Option<&ViewModel>, new: &ViewModel) -> Self {
        fn changed<T: PartialEq + Clone>(old: Option<&T>, new: &T) -> Option<T> {
            (old != Some(new)).then(|| new.clone())
        }
        ViewDelta {
            connection: changed(old.map(|v| &v.connection), &new.connection),
            toast: changed(old.map(|v| &v.toast), &new.toast).map(|toast| ToastChange { toast }),
            sidebar: SidebarPatch::between(old.map(|v| &v.sidebar), &new.sidebar),
            route: changed(old.map(|v| &v.route), &new.route),
            thread: thread_change(old.map(|v| &v.thread), &new.thread),
            composer: ComposerPatch::between(old.map(|v| &v.composer), &new.composer),
            panel: PanelPatch::between(old.map(|v| &v.panel), &new.panel),
            side_chat: side_chat_change(old.map(|v| &v.side_chat), &new.side_chat),
            task_inspector: changed(old.map(|v| &v.task_inspector), &new.task_inspector)
                .map(|task_inspector| TaskInspectorChange { task_inspector }),
            palette: changed(old.map(|v| &v.palette), &new.palette)
                .map(|palette| PaletteChange { palette }),
            settings: SettingsPatch::between(old.map(|v| &v.settings), &new.settings),
            pull_requests: changed(old.map(|v| &v.pull_requests), &new.pull_requests),
            issues: changed(old.map(|v| &v.issues), &new.issues),
            limits: changed(old.map(|v| &v.limits), &new.limits),
            usage: changed(old.map(|v| &v.usage), &new.usage),
            agent_sessions: changed(old.map(|v| &v.agent_sessions), &new.agent_sessions),
            folder_browser: changed(old.map(|v| &v.folder_browser), &new.folder_browser),
            clone_sheet: changed(old.map(|v| &v.clone_sheet), &new.clone_sheet),
            clones: changed(old.map(|v| &v.clones), &new.clones),
            diagrams: changed(old.map(|v| &v.diagrams), &new.diagrams),
            workspace_terminals: changed(
                old.map(|v| &v.workspace_terminals),
                &new.workspace_terminals,
            ),
            bots: changed(old.map(|v| &v.bots), &new.bots),
        }
    }

    /// A delta as the shells are given it, from a file the tests wrote.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        use crux_core::bridge::{BincodeFfiFormat, FfiFormat};
        BincodeFfiFormat::deserialize(bytes).ok()
    }

    /// Applies the delta to the view model it was made against.
    pub fn apply(self, view: &mut ViewModel) {
        macro_rules! set {
            ($($field:ident),*) => { $( if let Some(v) = self.$field { view.$field = v; } )* };
        }
        set!(
            connection,
            route,
            pull_requests,
            issues,
            limits,
            usage,
            agent_sessions,
            folder_browser,
            clone_sheet,
            clones,
            diagrams,
            workspace_terminals,
            bots
        );
        if let Some(patch) = self.sidebar {
            patch.apply(&mut view.sidebar);
        }
        if let Some(patch) = self.composer {
            patch.apply(&mut view.composer);
        }
        if let Some(patch) = self.panel {
            patch.apply(&mut view.panel);
        }
        if let Some(patch) = self.settings {
            patch.apply(&mut view.settings);
        }
        if let Some(c) = self.toast {
            view.toast = c.toast;
        }
        if let Some(c) = self.palette {
            view.palette = c.palette;
        }
        match self.side_chat {
            None => {}
            Some(SideChatChange::Closed) => view.side_chat = None,
            Some(SideChatChange::Page(patch)) => {
                let page = view.side_chat.get_or_insert_with(SideChatView::default);
                patch.apply(page);
            }
        }
        if let Some(c) = self.task_inspector {
            view.task_inspector = c.task_inspector;
        }
        match self.thread {
            None => {}
            Some(ThreadChange::Closed) => view.thread = None,
            Some(ThreadChange::Page(patch)) => {
                let page = view.thread.get_or_insert_with(ThreadPageView::default);
                patch.apply(page);
            }
        }
    }
}

/// Every list of threads in the thread list, in the order `SidebarPatch` tells.
macro_rules! thread_lists {
    ($view:expr, $iter:ident $(, $mutable:tt)?) => {{
        let view = $view;
        let mut lists = Vec::with_capacity(view.sections.len() + 2 * view.projects.len() + 3);
        let (mut threads, mut earlier) = (vec![], vec![]);
        for project in view.projects.$iter() {
            threads.push(& $($mutable)? project.threads);
            earlier.push(& $($mutable)? project.earlier);
        }
        lists.extend(view.sections.$iter().map(|section| & $($mutable)? section.rows));
        lists.extend(threads);
        lists.extend(earlier);
        lists.push(& $($mutable)? view.settled);
        lists.push(& $($mutable)? view.snoozed);
        lists.push(& $($mutable)? view.surface_threads);
        lists
    }};
}

impl SidebarPatch {
    /// What changed, `None` when nothing did.
    pub fn between(old: Option<&SidebarView>, new: &SidebarView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        fn frame(view: &SidebarView) -> SidebarView {
            let mut frame = view.clone();
            for list in thread_lists!(&mut frame, iter_mut, mut) {
                list.clear();
            }
            frame
        }
        fn ids(list: &[ThreadRowView]) -> impl Iterator<Item = &str> {
            list.iter().map(|row| row.id.as_str())
        }
        let before: Vec<&Vec<ThreadRowView>> =
            old.map_or_else(Vec::new, |v| thread_lists!(v, iter));
        let now: Vec<&Vec<ThreadRowView>> = thread_lists!(new, iter);
        let mut held: HashMap<&str, &ThreadRowView> = before
            .iter()
            .flat_map(|list| list.iter())
            .map(|row| (row.id.as_str(), row))
            .collect();
        let mut rows = vec![];
        for row in now.iter().flat_map(|list| list.iter()) {
            let known = held.insert(&row.id, row);
            if known.is_none_or(|known| !std::ptr::eq(known, row) && known != row) {
                rows.push(row.clone());
            }
        }
        let lists = now
            .iter()
            .enumerate()
            .filter(|(at, list)| {
                let before = before.get(*at).map_or(&[][..], |list| list.as_slice());
                // A first patch names every list: a shell that starts over keeps none.
                old.is_none() || !ids(before).eq(ids(list))
            })
            .map(|(at, list)| ThreadList {
                at: at as u32,
                thread_ids: ids(list).map(str::to_owned).collect(),
            })
            .collect();
        let framed = frame(new);
        Some(SidebarPatch {
            frame: old.is_none_or(|old| frame(old) != framed).then_some(framed),
            lists,
            rows,
        })
    }

    /// Applies the patch to the list it was made against.
    pub fn apply(self, view: &mut SidebarView) {
        let mut before: Vec<Vec<ThreadRowView>> = thread_lists!(&mut *view, iter_mut, mut)
            .into_iter()
            .map(std::mem::take)
            .collect();
        let held: HashMap<String, ThreadRowView> = before
            .iter()
            .flatten()
            .chain(&self.rows)
            .map(|row| (row.id.clone(), row.clone()))
            .collect();
        if let Some(frame) = self.frame {
            *view = frame;
        }
        let mut lists = thread_lists!(view, iter_mut, mut);
        before.resize_with(lists.len(), Vec::new);
        for (list, rows) in lists.iter_mut().zip(before) {
            **list = rows
                .into_iter()
                .filter_map(|row| held.get(&row.id).cloned())
                .collect();
        }
        for ThreadList { at, thread_ids } in self.lists {
            if let Some(list) = lists.get_mut(at as usize) {
                **list = thread_ids
                    .iter()
                    .filter_map(|id| held.get(id).cloned())
                    .collect();
            }
        }
    }
}

impl ComposerPatch {
    /// What changed, `None` when nothing did.
    pub fn between(old: Option<&ComposerView>, new: &ComposerView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        let same_models = old.is_some_and(|old| {
            old.model_groups == new.model_groups && old.favorite_models == new.favorite_models
        });
        let mut frame = new.clone();
        let models = OfferedModels {
            groups: std::mem::take(&mut frame.model_groups),
            favorites: std::mem::take(&mut frame.favorite_models),
        };
        Some(ComposerPatch {
            frame,
            models: (!same_models).then_some(models),
        })
    }

    /// Applies the patch to the composer it was made against.
    pub fn apply(self, view: &mut ComposerView) {
        let models = self.models.unwrap_or_else(|| OfferedModels {
            groups: std::mem::take(&mut view.model_groups),
            favorites: std::mem::take(&mut view.favorite_models),
        });
        *view = self.frame;
        view.model_groups = models.groups;
        view.favorite_models = models.favorites;
    }
}

fn files_tree_of(view: &FilesPanelView) -> FilesTreeView {
    FilesTreeView {
        root: view.root.clone(),
        entries: view.entries.clone(),
        loading: view.loading,
        refreshing: view.refreshing,
        query: view.query.clone(),
        results: view.results.clone(),
        modified_paths: view.modified_paths.clone(),
        show_ignored: view.show_ignored,
    }
}

fn set_files_tree_of(view: &mut FilesPanelView, t: FilesTreeView) {
    view.root = t.root;
    view.entries = t.entries;
    view.loading = t.loading;
    view.refreshing = t.refreshing;
    view.query = t.query;
    view.results = t.results;
    view.modified_paths = t.modified_paths;
    view.show_ignored = t.show_ignored;
}

impl DiffPanelPatch {
    pub fn between(old: Option<&DiffPanelView>, new: &DiffPanelView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        let new_header = new.header();
        let header = old
            .is_none_or(|o| o.header() != new_header)
            .then_some(new_header);
        let (order, files) = match old {
            None => (
                Some(new.files.iter().map(|f| f.path.clone()).collect()),
                new.files.clone(),
            ),
            Some(old) => {
                let same_order = old.files.len() == new.files.len()
                    && old
                        .files
                        .iter()
                        .zip(&new.files)
                        .all(|(a, b)| a.path == b.path);
                let files = if same_order {
                    new.files
                        .iter()
                        .zip(&old.files)
                        .filter(|(n, o)| n != o)
                        .map(|(n, _)| n.clone())
                        .collect()
                } else {
                    let before: HashMap<&str, &DiffFileEntryView> =
                        old.files.iter().map(|f| (f.path.as_str(), f)).collect();
                    new.files
                        .iter()
                        .filter(|f| before.get(f.path.as_str()).is_none_or(|o| *o != *f))
                        .cloned()
                        .collect()
                };
                let order =
                    (!same_order).then(|| new.files.iter().map(|f| f.path.clone()).collect());
                (order, files)
            }
        };
        (header.is_some() || order.is_some() || !files.is_empty()).then_some(DiffPanelPatch {
            header,
            order,
            files,
        })
    }

    pub fn apply(self, view: &mut DiffPanelView) {
        if let Some(header) = self.header {
            view.set_header(header);
        }
        if self.order.is_none() && self.files.is_empty() {
            return;
        }
        let mut changed: HashMap<String, DiffFileEntryView> = self
            .files
            .into_iter()
            .map(|f| (f.path.clone(), f))
            .collect();
        if let Some(order) = self.order {
            let mut kept: HashMap<String, DiffFileEntryView> = std::mem::take(&mut view.files)
                .into_iter()
                .map(|f| (f.path.clone(), f))
                .collect();
            view.files = order
                .into_iter()
                .filter_map(|p| changed.remove(&p).or_else(|| kept.remove(&p)))
                .collect();
        } else {
            for f in &mut view.files {
                if let Some(new) = changed.remove(&f.path) {
                    *f = new;
                }
            }
        }
    }
}

impl FilesPanelPatch {
    pub fn between(old: Option<&FilesPanelView>, new: &FilesPanelView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        let next_tree = files_tree_of(new);
        let tree = old
            .is_none_or(|o| files_tree_of(o) != next_tree)
            .then_some(next_tree);
        let preview = old
            .is_none_or(|o| o.preview != new.preview)
            .then(|| FilePreviewChange {
                preview: new.preview.clone(),
            });
        let artifact_preview = old
            .is_none_or(|o| o.artifact_preview != new.artifact_preview)
            .then(|| FilePreviewChange {
                preview: new.artifact_preview.clone(),
            });
        (tree.is_some() || preview.is_some() || artifact_preview.is_some()).then_some(
            FilesPanelPatch {
                tree,
                preview,
                artifact_preview,
            },
        )
    }

    pub fn apply(self, view: &mut FilesPanelView) {
        if let Some(tree) = self.tree {
            set_files_tree_of(view, tree);
        }
        if let Some(change) = self.preview {
            view.preview = change.preview;
        }
        if let Some(change) = self.artifact_preview {
            view.artifact_preview = change.preview;
        }
    }
}

impl GitPanelPatch {
    pub fn between(old: Option<&GitPanelView>, new: &GitPanelView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        fn frame_of(view: &GitPanelView) -> GitPanelView {
            let mut f = view.clone();
            f.file_diffs.clear();
            f
        }
        let new_frame = frame_of(new);
        let frame = old
            .is_none_or(|o| frame_of(o) != new_frame)
            .then_some(new_frame);
        let (diff_order, file_diffs) = match old {
            None => (
                Some(new.file_diffs.iter().map(|d| d.path.clone()).collect()),
                new.file_diffs.clone(),
            ),
            Some(old) => {
                let same_order = old.file_diffs.len() == new.file_diffs.len()
                    && old
                        .file_diffs
                        .iter()
                        .zip(&new.file_diffs)
                        .all(|(a, b)| a.path == b.path);
                let diffs = if same_order {
                    new.file_diffs
                        .iter()
                        .zip(&old.file_diffs)
                        .filter(|(n, o)| n != o)
                        .map(|(n, _)| n.clone())
                        .collect()
                } else {
                    let before: HashMap<&str, &GitFileDiffView> = old
                        .file_diffs
                        .iter()
                        .map(|d| (d.path.as_str(), d))
                        .collect();
                    new.file_diffs
                        .iter()
                        .filter(|d| before.get(d.path.as_str()).is_none_or(|o| *o != *d))
                        .cloned()
                        .collect()
                };
                let order =
                    (!same_order).then(|| new.file_diffs.iter().map(|d| d.path.clone()).collect());
                (order, diffs)
            }
        };
        (frame.is_some() || diff_order.is_some() || !file_diffs.is_empty()).then_some(
            GitPanelPatch {
                frame,
                diff_order,
                file_diffs,
            },
        )
    }

    pub fn apply(self, view: &mut GitPanelView) {
        let mut prev_diffs = std::mem::take(&mut view.file_diffs);
        if let Some(frame) = self.frame {
            *view = frame;
        }
        if self.diff_order.is_none() && self.file_diffs.is_empty() {
            view.file_diffs = prev_diffs;
            return;
        }
        let mut changed: HashMap<String, GitFileDiffView> = self
            .file_diffs
            .into_iter()
            .map(|d| (d.path.clone(), d))
            .collect();
        if let Some(order) = self.diff_order {
            let mut kept: HashMap<String, GitFileDiffView> = prev_diffs
                .into_iter()
                .map(|d| (d.path.clone(), d))
                .collect();
            view.file_diffs = order
                .into_iter()
                .filter_map(|p| changed.remove(&p).or_else(|| kept.remove(&p)))
                .collect();
        } else {
            for d in &mut prev_diffs {
                if let Some(new) = changed.remove(&d.path) {
                    *d = new;
                }
            }
            view.file_diffs = prev_diffs;
        }
    }
}

impl PanelPatch {
    pub fn between(old: Option<&PanelView>, new: &PanelView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        let new_chrome = new.chrome();
        let chrome = old
            .is_none_or(|o| o.chrome() != new_chrome)
            .then_some(new_chrome);
        let diff = DiffPanelPatch::between(old.map(|p| &p.diff), &new.diff);
        let terminal = old
            .is_none_or(|o| o.terminal != new.terminal)
            .then(|| new.terminal.clone());
        let files = FilesPanelPatch::between(old.map(|p| &p.files), &new.files);
        let git = GitPanelPatch::between(old.map(|p| &p.git), &new.git);
        let artifacts = old
            .is_none_or(|o| o.artifacts != new.artifacts)
            .then(|| new.artifacts.clone());
        (chrome.is_some()
            || diff.is_some()
            || terminal.is_some()
            || files.is_some()
            || git.is_some()
            || artifacts.is_some())
        .then_some(PanelPatch {
            chrome,
            diff,
            terminal,
            files,
            git,
            artifacts,
        })
    }

    pub fn apply(self, view: &mut PanelView) {
        if let Some(chrome) = self.chrome {
            view.set_chrome(chrome);
        }
        if let Some(diff) = self.diff {
            diff.apply(&mut view.diff);
        }
        if let Some(terminal) = self.terminal {
            view.terminal = terminal;
        }
        if let Some(files) = self.files {
            files.apply(&mut view.files);
        }
        if let Some(git) = self.git {
            git.apply(&mut view.git);
        }
        if let Some(artifacts) = self.artifacts {
            view.artifacts = artifacts;
        }
    }
}

impl SettingsPatch {
    /// What changed, `None` when nothing did.
    pub fn between(old: Option<&SettingsView>, new: &SettingsView) -> Option<Self> {
        if old == Some(new) {
            return None;
        }
        fn frame(view: &SettingsView) -> SettingsView {
            let mut frame = view.clone();
            frame.projects.clear();
            frame.scheduled_thread_choices.clear();
            frame
        }
        let framed = frame(new);
        Some(SettingsPatch {
            projects: old
                .is_none_or(|old| old.projects != new.projects)
                .then(|| new.projects.clone()),
            scheduled_thread_choices: old
                .is_none_or(|old| old.scheduled_thread_choices != new.scheduled_thread_choices)
                .then(|| new.scheduled_thread_choices.clone()),
            frame: old.is_none_or(|old| frame(old) != framed).then_some(framed),
        })
    }

    /// Applies the patch to the settings it was made against.
    pub fn apply(self, view: &mut SettingsView) {
        let projects = std::mem::take(&mut view.projects);
        let choices = std::mem::take(&mut view.scheduled_thread_choices);
        if let Some(frame) = self.frame {
            *view = frame;
        }
        view.projects = self.projects.unwrap_or(projects);
        view.scheduled_thread_choices = self.scheduled_thread_choices.unwrap_or(choices);
    }
}

impl ThreadPatch {
    /// Applies the patch to the page it was made against (a new page: a default one).
    pub fn apply(self, page: &mut ThreadPageView) {
        let mut items = std::mem::take(&mut page.items);
        if let Some(header) = self.header {
            *page = header;
        }
        apply_thread_rows(&mut items, self.order, self.rows);
        page.items = items;
    }
}

/// Applies transcript replacements to shells that store the header separately.
pub fn apply_thread_rows(
    items: &mut Vec<Arc<ItemView>>,
    order: Option<Vec<String>>,
    rows: Vec<Arc<ItemView>>,
) {
    if order.is_none() && rows.is_empty() {
        return;
    }
    let mut changed: HashMap<String, Arc<ItemView>> =
        rows.into_iter().map(|r| (r.id.clone(), r)).collect();
    if let Some(order) = order {
        let mut kept: HashMap<String, Arc<ItemView>> = std::mem::take(items)
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect();
        *items = order
            .into_iter()
            .filter_map(|id| changed.remove(&id).or_else(|| kept.remove(&id)))
            .collect();
    } else {
        for row in items {
            if let Some(new) = changed.remove(&row.id) {
                *row = new;
            }
        }
    }
}

fn thread_change(
    old: Option<&Option<ThreadPageView>>,
    new: &Option<ThreadPageView>,
) -> Option<ThreadChange> {
    let old = old.map(Option::as_ref);
    match (old, new) {
        (Some(None), None) => None,
        (_, None) => Some(ThreadChange::Closed),
        (Some(Some(old)), Some(new)) if old.id == new.id => {
            let patch = thread_patch(Some(old), new);
            (patch.header.is_some() || patch.order.is_some() || !patch.rows.is_empty())
                .then(|| ThreadChange::Page(Box::new(patch)))
        }
        // Nothing sent yet, nothing open before, or another thread: whole.
        (_, Some(new)) => Some(ThreadChange::Page(Box::new(thread_patch(None, new)))),
    }
}

/// The page apart from its rows.
fn header(page: &ThreadPageView) -> ThreadPageView {
    page.clone_without_items()
}

fn same_row(a: &Arc<ItemView>, b: &Arc<ItemView>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

impl SideChatPatch {
    /// Applies the patch to the side chat it was made against (a new one: a default one).
    pub fn apply(self, page: &mut SideChatView) {
        let mut items = std::mem::take(&mut page.items);
        if let Some(header) = self.header {
            *page = header;
        }
        apply_thread_rows(&mut items, self.order, self.rows);
        page.items = items;
    }
}

fn diff_rows(
    old: &[Arc<ItemView>],
    new: &[Arc<ItemView>],
) -> (Option<Vec<String>>, Vec<Arc<ItemView>>) {
    let same_order = old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.id == b.id);
    let rows = if same_order {
        new.iter()
            .zip(old)
            .filter(|(n, o)| !same_row(n, o))
            .map(|(n, _)| n.clone())
            .collect()
    } else {
        let before: HashMap<&str, &Arc<ItemView>> =
            old.iter().map(|r| (r.id.as_str(), r)).collect();
        new.iter()
            .filter(|r| {
                before
                    .get(r.id.as_str())
                    .is_none_or(|old| !same_row(r, old))
            })
            .cloned()
            .collect()
    };
    let order = (!same_order).then(|| new.iter().map(|r| r.id.clone()).collect());
    (order, rows)
}

fn side_chat_key(view: &SideChatView) -> (&str, Option<&str>) {
    (view.parent_thread_id.as_str(), view.thread_id.as_deref())
}

fn side_chat_change(
    old: Option<&Option<SideChatView>>,
    new: &Option<SideChatView>,
) -> Option<SideChatChange> {
    let old = old.map(Option::as_ref);
    match (old, new) {
        (Some(None), None) => None,
        (_, None) => Some(SideChatChange::Closed),
        (Some(Some(old)), Some(new)) if side_chat_key(old) == side_chat_key(new) => {
            let patch = side_chat_patch(Some(old), new);
            (patch.header.is_some() || patch.order.is_some() || !patch.rows.is_empty())
                .then(|| SideChatChange::Page(Box::new(patch)))
        }
        (_, Some(new)) => Some(SideChatChange::Page(Box::new(side_chat_patch(None, new)))),
    }
}

fn side_chat_patch(old: Option<&SideChatView>, new: &SideChatView) -> SideChatPatch {
    let Some(old) = old else {
        return SideChatPatch {
            header: Some(new.clone_without_items()),
            order: Some(new.items.iter().map(|r| r.id.clone()).collect()),
            rows: new.items.clone(),
        };
    };
    let same_header = old.eq_without_items(new);
    let (order, rows) = diff_rows(&old.items, &new.items);
    SideChatPatch {
        header: (!same_header).then(|| new.clone_without_items()),
        order,
        rows,
    }
}

fn thread_patch(old: Option<&ThreadPageView>, new: &ThreadPageView) -> ThreadPatch {
    let Some(old) = old else {
        return ThreadPatch {
            header: Some(header(new)),
            order: Some(new.items.iter().map(|r| r.id.clone()).collect()),
            rows: new.items.clone(),
        };
    };
    let same_header = old.eq_without_items(new);
    let (order, rows) = diff_rows(&old.items, &new.items);
    ThreadPatch {
        header: (!same_header).then(|| header(new)),
        order,
        rows,
    }
}

/// Every `ThreadPageView` field but `items`, listed once for the copy and
/// the comparison below (a field added to the page and missed here fails
/// to compile in `header`, whose struct literal names every field).
macro_rules! page_header {
    ($m:ident) => {
        $m!(
            id,
            bot,
            from_bot,
            title,
            project_id,
            project_title,
            branch,
            worktree_path,
            worktree_label,
            detected_workspace,
            cwd,
            model_label,
            provider_instance_id,
            model_instance_id,
            model,
            runtime_mode,
            interaction_mode,
            status,
            working,
            loading,
            has_earlier,
            loading_earlier,
            pinned,
            settled,
            archived,
            pending_requests,
            pending_sends,
            working_since_ms,
            working_activity,
            checkpoints,
            find,
            parent,
            delegates,
            can_merge_back,
            can_fork,
            can_continue_in_claude_code,
            context,
            usage,
            queued,
            queue_held,
            background,
            background_tasks,
            dismissed_tasks_count,
            limit_resets,
            limit_plan,
            subscription_choice,
            untrusted_folder,
            plan,
            tasks,
            shows_work,
            waiting_children,
            artifact_count,
            artifact_presence,
            secret_requests,
            links,
            scheduled_tasks,
            can_create_pull_request,
            pull_request_sheet,
            pull_request_status,
            can_ask_side_chat,
            side_chats,
            is_read_only_subagent,
            subagent_meta,
            has_native_child_work,
            agents,
            native_child_work,
            native_child_work_loading,
            bubbled_requests,
            machine_handoff,
            thread_move,
            tools
        )
    };
}

/// Every `SideChatView` field but `items`, listed once for the copy and
/// comparison below (a field added and missed here fails to compile).
macro_rules! side_chat_header {
    ($m:ident) => {
        $m!(
            thread_id,
            parent_thread_id,
            parent_title,
            title,
            status,
            working,
            loading,
            has_earlier,
            loading_earlier,
            working_since_ms,
            working_activity,
            pending_requests,
            pending_sends,
            quote,
            draft,
            draft_revision,
            focus_revision,
            can_send,
            can_stop,
            can_add_to_chat,
            can_delete,
            interaction_mode,
            interaction_modes,
            model_label,
            others
        )
    };
}

impl SideChatView {
    /// A copy with no rows, without copying them.
    fn clone_without_items(&self) -> SideChatView {
        macro_rules! copy {
            ($($f:ident),*) => { SideChatView { items: Vec::new(), $($f: self.$f.clone()),* } };
        }
        side_chat_header!(copy)
    }

    /// Whether everything but the rows is the same.
    fn eq_without_items(&self, other: &SideChatView) -> bool {
        macro_rules! eq {
            ($($f:ident),*) => { true $(&& self.$f == other.$f)* };
        }
        side_chat_header!(eq)
    }
}

impl ThreadPageView {
    /// A copy with no rows, without copying them.
    fn clone_without_items(&self) -> ThreadPageView {
        macro_rules! copy {
            ($($f:ident),*) => { ThreadPageView { items: Vec::new(), $($f: self.$f.clone()),* } };
        }
        page_header!(copy)
    }

    /// Whether everything but the rows is the same.
    fn eq_without_items(&self, other: &ThreadPageView) -> bool {
        macro_rules! eq {
            ($($f:ident),*) => { true $(&& self.$f == other.$f)* };
        }
        page_header!(eq)
    }
}

/// The app the shells' core runs: `DomovoiApp`, with its view sent as a
/// `ViewDelta` against the view it sent before.
#[derive(Default)]
pub struct FfiApp {
    /// The view the last delta brought the shell to.
    sent: Mutex<Option<Sent>>,
    /// Every view made from the rows that changed is compared with one
    /// built from nothing (tests).
    checked: bool,
    /// How many views were made from the parts that changed.
    from_rows: std::sync::atomic::AtomicU64,
}

/// The view model the shell holds, and where the model's changes stood
/// when it was built.
struct Sent {
    view: ViewModel,
    mark: Mark,
}

impl FfiApp {
    /// An app that checks each view it makes from the rows that changed
    /// against the view built whole, with nothing cached, and panics on a
    /// difference. Costs a whole render per view: for tests.
    #[must_use]
    pub fn checked() -> Self {
        FfiApp {
            checked: true,
            ..FfiApp::default()
        }
    }

    /// How many views so far were the last one with rows built again,
    /// not the whole view built and compared.
    pub fn views_from_rows(&self) -> u64 {
        self.from_rows.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Sent {
    /// The delta when only parts of the view that the changes name can differ
    /// from this one: those built again, with the view brought up to date.
    /// `None` when more may have changed (the view is then built whole).
    fn grown(&mut self, model: &Model) -> Option<ViewDelta> {
        let changes = &model.changes;
        let (seen, now) = (self.mark, changes.mark());
        let ids = changes.rows_since(seen)?;
        let others = changes.others_since(seen)?;
        let mut delta = ViewDelta::default();
        let page = now.thread != seen.thread || others.iter().any(|id| self.page_tells(id));
        // Rows first: when one cannot be built alone, nothing was changed yet.
        let rows = if page {
            vec![]
        } else {
            self.grown_rows(model, &ids)?
        };
        self.mark = now;
        if page {
            let (thread, panel) = present::thread_and_panel(model);
            delta.thread = self.take_page(thread);
            delta.panel = PanelPatch::between(Some(&self.view.panel), &panel);
            self.view.panel = panel;
        } else {
            if let Some(page) = self.view.thread.as_mut().filter(|_| !rows.is_empty()) {
                for (at, row) in &rows {
                    page.items[*at] = row.clone();
                }
                delta.thread = Some(ThreadChange::Page(Box::new(ThreadPatch {
                    header: None,
                    order: None,
                    rows: rows.into_iter().map(|(_, row)| row).collect(),
                })));
            }
            if now.terminal != seen.terminal {
                let terminal = present::terminal_panel(model);
                if terminal != self.view.panel.terminal {
                    self.view.panel.terminal = terminal.clone();
                    delta.panel = Some(PanelPatch {
                        terminal: Some(terminal),
                        ..Default::default()
                    });
                }
            }
        }
        if !others.is_empty() {
            let sidebar = crate::sidebar::sidebar(model);
            let connection = present::connection(model, sidebar.threads_needing_attention);
            delta.connection = replace(&mut self.view.connection, connection);
            delta.sidebar = SidebarPatch::between(Some(&self.view.sidebar), &sidebar);
            self.view.sidebar = sidebar;
            delta.settings = self.settings_of_threads(model);
        }
        if page || now.composer != seen.composer {
            delta.composer = self.take_composer(model);
        }
        if page || !others.is_empty() || now.side_chat != seen.side_chat {
            delta.side_chat = self.take_side_chat(present::side_chat(model));
        }
        if page || !others.is_empty() || now.task_inspector != seen.task_inspector {
            delta.task_inspector = replace(
                &mut self.view.task_inspector,
                crate::task_inspector::view(model),
            )
            .map(|task_inspector| TaskInspectorChange { task_inspector });
        }
        if page || !others.is_empty() {
            delta.palette = replace(&mut self.view.palette, present::palette(model))
                .map(|palette| PaletteChange { palette });
            delta.toast = replace(&mut self.view.toast, present::toast(model))
                .map(|toast| ToastChange { toast });
        }
        Some(delta)
    }

    /// The rows named, built again, with their places; those that came out the
    /// same left out. `None` when one has to be built with its page.
    fn grown_rows(&self, model: &Model, ids: &[&str]) -> Option<Vec<(usize, Arc<ItemView>)>> {
        let mut rows = Vec::with_capacity(ids.len());
        if ids.is_empty() {
            return Some(rows);
        }
        let page = self.view.thread.as_ref()?;
        for id in ids {
            // A row that streams is at the thread's end.
            let at = page.items.iter().rposition(|r| r.id == *id)?;
            let row = present::regrown_row(model, id, &page.items[at])?;
            if !same_row(&row, &page.items[at]) {
                rows.push((at, row));
            }
        }
        Some(rows)
    }

    /// What the settings tell about threads, built again.
    fn settings_of_threads(&mut self, model: &Model) -> Option<SettingsPatch> {
        let held = &mut self.view.settings;
        let patch = SettingsPatch {
            frame: None,
            projects: replace(&mut held.projects, present::project_settings(model)),
            scheduled_thread_choices: if model.pages.scheduled_choices_loaded {
                let choices = present::scheduled_thread_choices(model);
                replace(&mut held.scheduled_thread_choices, choices)
            } else {
                None
            },
        };
        (patch != SettingsPatch::default()).then_some(patch)
    }

    /// The composer built again. The models it offers follow the providers
    /// and the settings, whose changes are wide, and what the picker is asked
    /// for: they are kept unless that changed.
    fn take_composer(&mut self, model: &Model) -> Option<ComposerPatch> {
        let held = &mut self.view.composer;
        let selected = crate::update::current_model(model);
        let offered = (selected != held.selected_model
            || model.composer.model_query != held.model_query
            || model.composer.show_hidden_models != held.show_hidden_models)
            .then(|| present::model_picker(model, selected.as_ref()));
        let mut models = OfferedModels {
            groups: std::mem::take(&mut held.model_groups),
            favorites: std::mem::take(&mut held.favorite_models),
        };
        let mut frame = present::composer_frame(model, selected);
        frame.model_count = held.model_count;
        let changed = offered.and_then(|(favorites, groups, count)| {
            frame.model_count = count;
            replace(&mut models, OfferedModels { groups, favorites })
        });
        let patch = (changed.is_some() || frame != *held).then(|| ComposerPatch {
            frame: frame.clone(),
            models: changed,
        });
        *held = frame;
        held.model_groups = models.groups;
        held.favorite_models = models.favorites;
        patch
    }

    /// Whether the open page tells how this other thread is doing.
    fn page_tells(&self, thread_id: &str) -> bool {
        self.view.thread.as_ref().is_some_and(|page| {
            page.items.iter().any(|r| r.child_thread_id == thread_id)
                || page.delegates.iter().any(|d| d.thread_id == thread_id)
        })
    }

    /// Takes the page built now, and gives what changed. Rows that came out
    /// the same keep their allocations, as in-process shells tell them by these.
    fn take_page(&mut self, mut new: Option<ThreadPageView>) -> Option<ThreadChange> {
        let change = thread_change(Some(&self.view.thread), &new);
        keep_rows(self.view.thread.as_mut(), new.as_mut(), change.as_ref());
        self.view.thread = new;
        change
    }
    /// Takes the side chat built now, and gives what changed. Unchanged rows
    /// keep their allocations.
    fn take_side_chat(&mut self, mut new: Option<SideChatView>) -> Option<SideChatChange> {
        let change = side_chat_change(Some(&self.view.side_chat), &new);
        keep_side_chat_rows(self.view.side_chat.as_mut(), new.as_mut(), change.as_ref());
        self.view.side_chat = new;
        change
    }
}

/// Puts a part built again in place of the last one: a copy when it differs.
fn replace<T: PartialEq + Clone>(held: &mut T, new: T) -> Option<T> {
    if *held == new {
        return None;
    }
    *held = new.clone();
    Some(new)
}

/// Gives `new` the rows of `old`, brought up to date with what changed
/// between them, so unchanged rows stay the same allocations.
fn keep_side_chat_rows(
    old: Option<&mut SideChatView>,
    new: Option<&mut SideChatView>,
    change: Option<&SideChatChange>,
) {
    let (Some(old), Some(new)) = (old, new) else {
        return;
    };
    if side_chat_key(old) != side_chat_key(new) {
        return;
    }
    if let Some(SideChatChange::Page(patch)) = change {
        apply_thread_rows(&mut old.items, patch.order.clone(), patch.rows.clone());
    }
    std::mem::swap(&mut new.items, &mut old.items);
}

/// Gives `new` the rows of `old`, brought up to date with what changed
/// between them, so unchanged rows stay the same allocations.
fn keep_rows(
    old: Option<&mut ThreadPageView>,
    new: Option<&mut ThreadPageView>,
    change: Option<&ThreadChange>,
) {
    let (Some(old), Some(new)) = (old, new) else {
        return;
    };
    if old.id != new.id {
        return;
    }
    if let Some(ThreadChange::Page(patch)) = change {
        apply_thread_rows(&mut old.items, patch.order.clone(), patch.rows.clone());
    }
    std::mem::swap(&mut new.items, &mut old.items);
}

/// The view built whole from the model alone: no row or markdown kept from
/// an earlier render.
fn built_from_nothing(model: &Model) -> ViewModel {
    model
        .transcript_cache
        .item_cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    model
        .transcript_cache
        .markdown_prefixes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    model
        .transcript_cache
        .approval_diffs
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    DomovoiApp.view(model)
}

/// Tests only: the next event the core takes panics inside the app, with
/// crux's locks held, as a bug in `update` would.
#[cfg(feature = "test-hooks")]
pub static PANIC_IN_NEXT_UPDATE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl App for FfiApp {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewDelta;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        #[cfg(feature = "test-hooks")]
        if PANIC_IN_NEXT_UPDATE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            panic!("a bug in update (test)");
        }
        DomovoiApp.update(event, model)
    }

    /// The shell applies every view it reads, in order: each delta is
    /// against the one before.
    ///
    /// A reply streaming into a thread changes one row's text a few times a
    /// second, and other agents at work change the thread list: that view is
    /// the last one with those parts built again. Anything whose reach is not
    /// known builds the whole view and compares it with the last.
    fn view(&self, model: &Model) -> ViewDelta {
        let mut sent = self
            .sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(last) = sent.as_mut()
            && let Some(delta) = last.grown(model)
        {
            if self.checked {
                let whole = built_from_nothing(model);
                let missed = ViewDelta::between(Some(&last.view), &whole);
                assert!(
                    last.view == whole,
                    "the view made from the parts that changed is not the view built whole, \
                     which also has: {missed:?}"
                );
            }
            self.from_rows
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return delta;
        }
        let mut new = DomovoiApp.view(model);
        let delta = ViewDelta::between(sent.as_ref().map(|s| &s.view), &new);
        // Keep the same allocations as in-process shells for unchanged rows,
        // including rows that had to be decorated again during the full view.
        keep_rows(
            sent.as_mut().and_then(|last| last.view.thread.as_mut()),
            new.thread.as_mut(),
            delta.thread.as_ref(),
        );
        keep_side_chat_rows(
            sent.as_mut().and_then(|last| last.view.side_chat.as_mut()),
            new.side_chat.as_mut(),
            delta.side_chat.as_ref(),
        );
        *sent = Some(Sent {
            view: new,
            mark: model.changes.mark(),
        });
        delta
    }
}
