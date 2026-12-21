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

use crate::view::{
    AgentSessionsView, ComposerView, ConnectionView, DiagramView, FolderBrowserView, IssuesView,
    ItemView, PaletteView, PanelView, PullRequestsView, SettingsView, SideChatView, SidebarView,
    ThreadPageView, ToastView, UsageView, ViewModel, WorkspaceTerminalsView,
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
    pub sidebar: Option<SidebarView>,
    pub route: Option<String>,
    pub thread: Option<ThreadChange>,
    pub composer: Option<ComposerView>,
    pub panel: Option<PanelView>,
    pub side_chat: Option<SideChatChange>,
    pub palette: Option<PaletteChange>,
    pub settings: Option<SettingsView>,
    pub pull_requests: Option<PullRequestsView>,
    pub issues: Option<IssuesView>,
    pub usage: Option<UsageView>,
    pub agent_sessions: Option<AgentSessionsView>,
    pub folder_browser: Option<FolderBrowserView>,
    pub diagrams: Option<Vec<DiagramView>>,
    pub workspace_terminals: Option<WorkspaceTerminalsView>,
}

/// The toast shown now (`None`: none).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastChange {
    pub toast: Option<ToastView>,
}

/// The side chat open now (`None`: none).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SideChatChange {
    pub side_chat: Option<SideChatView>,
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
            sidebar: changed(old.map(|v| &v.sidebar), &new.sidebar),
            route: changed(old.map(|v| &v.route), &new.route),
            thread: thread_change(old.map(|v| &v.thread), &new.thread),
            composer: changed(old.map(|v| &v.composer), &new.composer),
            panel: changed(old.map(|v| &v.panel), &new.panel),
            side_chat: changed(old.map(|v| &v.side_chat), &new.side_chat)
                .map(|side_chat| SideChatChange { side_chat }),
            palette: changed(old.map(|v| &v.palette), &new.palette)
                .map(|palette| PaletteChange { palette }),
            settings: changed(old.map(|v| &v.settings), &new.settings),
            pull_requests: changed(old.map(|v| &v.pull_requests), &new.pull_requests),
            issues: changed(old.map(|v| &v.issues), &new.issues),
            usage: changed(old.map(|v| &v.usage), &new.usage),
            agent_sessions: changed(old.map(|v| &v.agent_sessions), &new.agent_sessions),
            folder_browser: changed(old.map(|v| &v.folder_browser), &new.folder_browser),
            diagrams: changed(old.map(|v| &v.diagrams), &new.diagrams),
            workspace_terminals: changed(
                old.map(|v| &v.workspace_terminals),
                &new.workspace_terminals,
            ),
        }
    }

    /// Applies the delta to the view model it was made against.
    pub fn apply(self, view: &mut ViewModel) {
        macro_rules! set {
            ($($field:ident),*) => { $( if let Some(v) = self.$field { view.$field = v; } )* };
        }
        set!(
            connection,
            sidebar,
            route,
            composer,
            panel,
            settings,
            pull_requests,
            issues,
            usage,
            agent_sessions,
            folder_browser,
            diagrams,
            workspace_terminals
        );
        if let Some(c) = self.toast {
            view.toast = c.toast;
        }
        if let Some(c) = self.palette {
            view.palette = c.palette;
        }
        if let Some(c) = self.side_chat {
            view.side_chat = c.side_chat;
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

fn thread_patch(old: Option<&ThreadPageView>, new: &ThreadPageView) -> ThreadPatch {
    let Some(old) = old else {
        return ThreadPatch {
            header: Some(header(new)),
            order: Some(new.items.iter().map(|r| r.id.clone()).collect()),
            rows: new.items.clone(),
        };
    };
    let same_header = old.eq_without_items(new);
    let same_order = old.items.len() == new.items.len()
        && old.items.iter().zip(&new.items).all(|(a, b)| a.id == b.id);
    let rows = if same_order {
        new.items
            .iter()
            .zip(&old.items)
            .filter(|(n, o)| !same_row(n, o))
            .map(|(n, _)| n.clone())
            .collect()
    } else {
        let before: HashMap<&str, &Arc<ItemView>> =
            old.items.iter().map(|r| (r.id.as_str(), r)).collect();
        new.items
            .iter()
            .filter(|r| {
                before
                    .get(r.id.as_str())
                    .is_none_or(|old| !same_row(r, old))
            })
            .cloned()
            .collect()
    };
    ThreadPatch {
        header: (!same_header).then(|| header(new)),
        order: (!same_order).then(|| new.items.iter().map(|r| r.id.clone()).collect()),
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
            title,
            project_id,
            project_title,
            branch,
            worktree_path,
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
            limit_resets,
            limit_plan,
            plan,
            tasks,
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
    /// How many views were made from the rows that changed.
    from_rows: std::sync::atomic::AtomicU64,
}

/// The view model the shell holds, and where the model's changes stood
/// when it was built.
struct Sent {
    view: ViewModel,
    mark: (u64, u64),
    /// `Changes::composer_mark` when the composer was last built.
    composer: u64,
    /// `Changes::side_chat_mark` when the side chat was last built.
    side_chat: u64,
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
    /// The delta when rows' text grew, or the composer changed, and nothing
    /// else changed since this view: those built again, with the view brought
    /// up to date. `None` when more may have changed (the view is then built whole).
    fn grown(&mut self, model: &Model) -> Option<ViewDelta> {
        let ids = model.changes.rows_since(self.mark)?;
        let mut rows: Vec<(usize, Arc<ItemView>)> = Vec::with_capacity(ids.len());
        if !ids.is_empty() {
            let page = self.view.thread.as_ref()?;
            for id in ids {
                // A row that streams is at the thread's end.
                let at = page.items.iter().rposition(|r| r.id == id)?;
                let row = crate::present::regrown_row(model, id, &page.items[at])?;
                if !same_row(&row, &page.items[at]) {
                    rows.push((at, row));
                }
            }
        }
        if !rows.is_empty() && self.view.thread.is_none() {
            return None;
        }
        // Typed in the composer: only the composer is built again.
        let composer = (model.changes.composer_mark() != self.composer)
            .then(|| crate::present::composer(model))
            .filter(|c| *c != self.view.composer);
        // The side chat streamed or was typed in: only it is built again.
        let side_chat = (model.changes.side_chat_mark() != self.side_chat)
            .then(|| crate::present::side_chat(model))
            .filter(|c| *c != self.view.side_chat);
        // Nothing failed: the view takes the rows and the composer, and the shell gets them.
        self.mark = model.changes.mark();
        self.composer = model.changes.composer_mark();
        self.side_chat = model.changes.side_chat_mark();
        let mut delta = ViewDelta::default();
        if let Some(composer) = composer {
            self.view.composer = composer.clone();
            delta.composer = Some(composer);
        }
        if let Some(side_chat) = side_chat {
            self.view.side_chat = side_chat.clone();
            delta.side_chat = Some(SideChatChange { side_chat });
        }
        if let Some(page) = self.view.thread.as_mut().filter(|_| !rows.is_empty()) {
            for (at, row) in &rows {
                page.items[*at] = row.clone();
            }
            let patch = ThreadPatch {
                header: None,
                order: None,
                rows: rows.into_iter().map(|(_, row)| row).collect(),
            };
            delta.thread = Some(ThreadChange::Page(Box::new(patch)));
        }
        Some(delta)
    }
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

impl App for FfiApp {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewDelta;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        #[cfg(test)]
        if crate::ffi::PANIC_IN_NEXT_UPDATE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            panic!("a bug in update (test)");
        }
        DomovoiApp.update(event, model)
    }

    /// The shell applies every view it reads, in order: each delta is
    /// against the one before.
    ///
    /// A reply streaming into a thread changes one row's text a few times a
    /// second: that view is the last one with the row built again, whatever
    /// the thread's length. Anything else builds the whole view and compares
    /// it with the last.
    fn view(&self, model: &Model) -> ViewDelta {
        let mut sent = self
            .sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(last) = sent.as_mut()
            && let Some(delta) = last.grown(model)
        {
            if self.checked {
                assert_eq!(
                    last.view,
                    built_from_nothing(model),
                    "the view made from the rows that changed is the view built whole"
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
        if let Some(old_page) = sent.as_mut().and_then(|last| last.view.thread.as_mut())
            && let Some(page) = new.thread.as_mut().filter(|page| page.id == old_page.id)
        {
            if let Some(ThreadChange::Page(patch)) = &delta.thread {
                apply_thread_rows(&mut old_page.items, patch.order.clone(), patch.rows.clone());
            }
            std::mem::swap(&mut page.items, &mut old_page.items);
        }
        *sent = Some(Sent {
            view: new,
            mark: model.changes.mark(),
            composer: model.changes.composer_mark(),
            side_chat: model.changes.side_chat_mark(),
        });
        delta
    }
}
