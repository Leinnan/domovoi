//! Server replies: stream chunks and call results routed into the model.
//!
//! This is where what the server sends becomes records: each reply is read
//! once, as the record its RPC answers with, and one that does not fit is
//! left out and counted (`Model::left_out`), never kept as it came. What a
//! server answers over HTTP is read the same way, in [`http`].

#![expect(
    clippy::disallowed_types,
    reason = "some RPC and HTTP responses use open-ended JSON"
)]

use crate::commit_draft::{self, Ended};
use crate::model::{Connection, Model, Preview};
use crate::notify::NotifyOperation;
use crate::rpc::{Reply, Route, RpcClient, failure_message};
use crate::update::{self, Cmd, send};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    AgentSessionImportResult, AgentSessionScanResult, Applied, ArchivedShellSnapshot,
    AssetCreateUrlResult, AuthAccessSnapshot, AuthAccessStreamEvent, DatabaseStorageItem,
    EventBody, FilesystemBrowseResult, FindInThreadResult, ForwardList, GitActionProgressEvent,
    GitCommitStepStatus, GitPreparePullRequestThreadResult, HostResourcesSnapshot, HostTerminal,
    MessageRole, NoticeAbout, NoticeCategory, NoticeUrgency, Project, ProjectCreateNewResult,
    ProjectEnsureScratchResult, ProjectEntriesResult, ProjectReadFileResult, ProjectShell,
    PullRequestListResult, RecordRef, ReviewDiffPreviewResult, RuntimeRequestKind,
    ScheduledTaskList, SearchThreadsResult, ServerAuthSessionMethod, ServerConfigStreamEvent,
    ServerLifecycleStreamEvent, ServerProcessDiagnosticsResult, ServerSettings,
    ServerUpsertKeybindingResult, ShellStatus, ShellStreamItem, ShellThreadLocation,
    StorageCleanupReportItem, TerminalAttachEvent, TerminalMetadataEvent, TerminalSessionSnapshot,
    Thread, ThreadChange, ThreadShell, ThreadStreamItem, ThreadTurnDiff, TurnItem, UsageSummary,
    VcsListRefsResult, VcsPullResult, VcsPullStatus, VcsStatusStreamEvent, rich_notice,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
#[cfg(test)]
use serde_json::json;
use serde_json::{Value, value::RawValue};

/// The sidebar status of a thread shell.
pub use domovoi_model::typed::shell_status;

/// What the server sent, read as the record `T`; one that does not fit is
/// left out, counted as `what`.
fn read<T: DeserializeOwned>(model: &mut Model, what: &'static str, sent: Value) -> Option<T> {
    match serde_json::from_value(sent) {
        Ok(record) => Some(record),
        Err(why) => {
            model.left_out(what, &why);
            None
        }
    }
}

/// The elements of a list the server may put newer kinds of element in:
/// the ones this build cannot read are counted as `what`. (A `null` is the
/// server's own mark for an element it left out.)
fn listed<T>(model: &mut Model, what: &'static str, list: ForwardList<T>) -> Vec<T> {
    let (items, unread) = list.into_parts();
    for _ in unread.iter().filter(|sent| !sent.is_null()) {
        model.left_out(what, &"an element of a kind this version does not know");
    }
    items
}

/// A notification when a thread starts needing the user, unless they are looking at it.
fn notify_transition(model: &mut Model, shell: &ThreadShell) -> Option<Cmd> {
    let id = shell.id.as_str().to_owned();
    let status = shell_status(shell);
    let previous = model.notified.insert(id.clone(), status);
    if previous == Some(status) || previous.is_none() {
        return None;
    }
    if previous == Some(ShellStatus::Working) && crate::sidebar::is_live_thread(shell) {
        let beat = match status {
            ShellStatus::Completed | ShellStatus::Idle => "finished",
            ShellStatus::Failed => "failed",
            _ => "",
        };
        if !beat.is_empty() {
            model.companion_beat = (beat.into(), model.companion_beat.1 + 1);
        }
    }
    let side_pane = model.panel.open
        && model.panel.tab == crate::side_chat::PANEL_TAB
        && crate::side_chat::is_open(model, id.as_str());
    let watching =
        model.focused && (model.selected_thread.as_deref() == Some(id.as_str()) || side_pane);
    let spec = rich_notice(previous, shell)?;
    if watching {
        return None;
    }
    let level = wanted(model, shell, spec.category)?;
    // A side chat is named by the thread it is beside.
    let title = match crate::side_chat::parent_of(model, id.as_str())
        .and_then(|parent| model.thread_shell(&parent))
    {
        Some(parent) => format!("{} · {}", parent.title, shell.title),
        None => shell.title.clone(),
    };
    // An approval (not a question, which needs the app) can be answered from the notification.
    let request_id = shell
        .pending_runtime_request
        .as_ref()
        .filter(|pending| {
            status == ShellStatus::Approval && pending.kind != RuntimeRequestKind::UserInput
        })
        .map(|pending| pending.id.as_str().to_owned());
    // The server's own id (what its pushes carry and `RespondFromNotification` checks).
    let environment_id = model
        .environment
        .as_ref()
        .map(|environment| environment.environment_id.as_str().to_owned())
        .or_else(|| model.active_environment().map(|e| e.server_id.clone()))
        .unwrap_or_default();
    Some(
        Command::request_from_shell(NotifyOperation {
            title,
            body: spec.body.into(),
            thread_id: id,
            environment_id,
            request_id,
            level: level.as_apns_level().into(),
        })
        .then_send(|_| crate::Event::Notified),
    )
}

/// How loudly this device wants to hear of `category` in this thread, or
/// `None` when it does not.
fn wanted(model: &Model, shell: &ThreadShell, category: NoticeCategory) -> Option<NoticeUrgency> {
    let at = |time: &Option<Option<domovoi_model::typed::Timestamp>>| {
        let time = time.as_ref()?.as_ref()?;
        Some(crate::app::millis_from_iso(time.as_str()))
    };
    let turn_secs = match (
        at(&shell.latest_run_started_at),
        at(&shell.latest_run_completed_at),
    ) {
        (Some(start), Some(end)) => u32::try_from((end - start) / 1000).unwrap_or(0),
        _ => 0,
    };
    let about = NoticeAbout {
        category,
        thread_id: shell.id.as_str(),
        project_id: shell.project_id.as_str(),
        turn_secs,
    };
    model.notification_prefs.decide(&about, model.now_ms)
}

fn notify_pull_request(model: &Model, next: &ThreadShell) -> Vec<Cmd> {
    use domovoi_model::typed::{pull_request_notices, pull_requests_seen};
    let id = next.id.as_str();
    if model.focused && model.selected_thread.as_deref() == Some(id) {
        return vec![];
    }
    let Some(previous) = model.thread_shell(id) else {
        return vec![];
    };
    let Some(level) = wanted(model, next, NoticeCategory::PullRequest) else {
        return vec![];
    };
    let environment_id = model
        .environment
        .as_ref()
        .map(|environment| environment.environment_id.as_str().to_owned())
        .or_else(|| {
            model
                .active_environment()
                .map(|environment| environment.server_id.clone())
        })
        .unwrap_or_default();
    pull_request_notices(&pull_requests_seen(previous), &pull_requests_seen(next))
        .into_iter()
        .map(|body| {
            Command::request_from_shell(NotifyOperation {
                title: next.title.clone(),
                body,
                thread_id: id.to_owned(),
                environment_id: environment_id.clone(),
                request_id: None,
                level: level.as_apns_level().into(),
            })
            .then_send(|_| crate::Event::Notified)
        })
        .collect()
}

fn upsert_project(list: &mut Vec<ProjectShell>, project: ProjectShell) {
    match list.iter_mut().find(|held| held.id == project.id) {
        Some(held) => *held = project,
        None => list.push(project),
    }
}

fn upsert_thread(list: &mut Vec<ThreadShell>, thread: ThreadShell) {
    match list.iter_mut().find(|held| held.id == thread.id) {
        Some(held) => *held = thread,
        None => list.push(thread),
    }
}

fn shell_chunk(model: &mut Model, item: Value) -> Vec<Cmd> {
    let mut cmds = vec![];
    let mut check_agents = true;
    // Where the item is in the server's log, whether or not it can be read.
    if let Some(seq) = item["sequence"]
        .as_u64()
        .or_else(|| item["snapshot"]["snapshotSequence"].as_u64())
    {
        model.shell_sequence = Some(model.shell_sequence.map_or(seq, |s| s.max(seq)));
    }
    let item = match ShellStreamItem::from_value(item) {
        Ok(item) => item,
        Err(why) => {
            model.left_out("part of the thread list", &why);
            return cmds;
        }
    };
    match item {
        // Identity-roots snapshots only refresh project identities.
        ShellStreamItem::Snapshot {
            snapshot,
            resolved_repository_identity_roots: Some(_),
        } => {
            check_agents = false;
            for mut project in snapshot.projects {
                crate::project_icons::shell_project(&mut model.project_icons, &mut project);
                upsert_project(&mut model.projects, project);
            }
        }
        ShellStreamItem::Snapshot {
            snapshot,
            resolved_repository_identity_roots: None,
        } => {
            model.from_cache = false;
            model.cache_dirty = true;
            model.cache_flush_at_ms = model.now_ms + crate::offline::CACHE_DEBOUNCE_MS;
            model.projects = snapshot.projects;
            for project in &mut model.projects {
                crate::project_icons::shell_project(&mut model.project_icons, project);
            }
            crate::project_icons::prune(model);
            cmds.push(crate::project_icons::load_batch(model));
            model.threads = snapshot.threads;
            cmds.push(crate::issues::load_trackers(model));
            // Where each thread stands now, so only a change from here notifies.
            model.notified.clear();
            for thread in &model.threads {
                model
                    .notified
                    .insert(thread.id.as_str().to_owned(), shell_status(thread));
            }
            if model.selected_project.is_none() {
                model.selected_project = model.projects.first().map(|p| p.id.as_str().to_owned());
            }
            if model.route == crate::client::ScreenRoute::Empty {
                model.route = crate::client::ScreenRoute::NewThread;
                cmds.push(update::refresh_context(model));
            }
        }
        ShellStreamItem::ProjectUpdated { mut project, .. } => {
            model.cache_dirty = true;
            crate::project_icons::shell_project(&mut model.project_icons, &mut project);
            upsert_project(&mut model.projects, *project);
        }
        ShellStreamItem::ProjectRemoved { project_id, .. } => {
            model.projects.retain(|p| p.id != project_id);
            crate::project_icons::prune(model);
        }
        ShellStreamItem::ThreadUpdated {
            location, thread, ..
        } => {
            check_agents = model.selected_thread.as_deref() == Some(thread.id.as_str());
            model.cache_dirty = true;
            if location == ShellThreadLocation::Archive {
                model.threads.retain(|held| held.id != thread.id);
                model.notified.remove(thread.id.as_str());
                cmds.push(crate::side_chat::thread_gone(model, thread.id.as_str()));
                upsert_thread(&mut model.archived, *thread);
            } else {
                model.archived.retain(|held| held.id != thread.id);
                cmds.extend(notify_pull_request(model, &thread));
                if let Some(c) = notify_transition(model, &thread) {
                    cmds.push(c);
                }
                let open = model.open_when_created.as_deref() == Some(thread.id.as_str());
                upsert_thread(&mut model.threads, *thread);
                if open && let Some(id) = model.open_when_created.take() {
                    cmds.push(update::select_thread(model, id));
                }
            }
        }
        ShellStreamItem::ThreadRemoved { thread_id, .. } => {
            check_agents = false;
            cmds.push(crate::side_chat::thread_gone(model, thread_id.as_str()));
            model.threads.retain(|held| held.id != thread_id);
            model.archived.retain(|held| held.id != thread_id);
            model.notified.remove(thread_id.as_str());
            model
                .transcript_cache
                .recent_threads
                .retain(|held| held.id != thread_id.as_str());
        }
        ShellStreamItem::Synchronized
        | ShellStreamItem::SnapshotRequired
        | ShellStreamItem::Other(_) => {
            check_agents = false;
        }
    }
    if check_agents {
        cmds.push(crate::opencode::load_agents(model));
    }
    cmds
}

/// What a thread event changed on screen.
enum Reach {
    /// Nothing that is shown.
    Nothing,
    /// The text of one row, by turn item id.
    Row(String),
    /// More than that, or it cannot be told.
    Everything,
}

/// A reply streaming into the thread is the same records again with more
/// text: the event then reaches its row and nothing else. Any other event,
/// and any other difference (a status, a new record, an order), may change
/// which rows show, how they group and what the page says around them.
///
/// `applied` is what the event did to `thread`, which already holds its record.
fn reach(thread: &Thread, applied: &Applied) -> Reach {
    match applied {
        // Execution nodes are not shown.
        Applied::Added {
            record: RecordRef::Node(_),
            ..
        }
        | Applied::Replaced {
            record: RecordRef::Node(_),
            ..
        } => Reach::Nothing,
        Applied::Replaced {
            record: RecordRef::Message(id),
            only_text_grew: true,
            ..
        } if thread
            .messages
            .get(id)
            .is_some_and(|message| message.role == MessageRole::Assistant) =>
        {
            match thread.turn_item_of_message(id) {
                Some(item) => Reach::Row(item.id().as_str().to_owned()),
                None => Reach::Everything,
            }
        }
        Applied::Replaced {
            record: RecordRef::TurnItem(id),
            only_text_grew: true,
            ..
        } if matches!(
            thread.turn_items.get(id),
            Some(
                TurnItem::AssistantMessage(_)
                    | TurnItem::Reasoning(_)
                    | TurnItem::CommandExecution(_)
            )
        ) =>
        {
            Reach::Row(id.as_str().to_owned())
        }
        _ => Reach::Everything,
    }
}

/// The stream item header identifies a snapshot without allocating its projection.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadStreamHeader<'a> {
    #[serde(borrow)]
    kind: Option<&'a RawValue>,
    #[serde(borrow)]
    sequence: Option<&'a RawValue>,
    #[serde(borrow)]
    snapshot_sequence: Option<&'a RawValue>,
    #[serde(borrow)]
    history_before: Option<&'a RawValue>,
    #[serde(borrow)]
    projection: Option<&'a RawValue>,
}

impl ThreadStreamHeader<'_> {
    fn sequence(&self) -> Option<u64> {
        self.sequence
            .and_then(|number| serde_json::from_str(number.get()).ok())
            .or_else(|| {
                self.snapshot_sequence
                    .and_then(|number| serde_json::from_str(number.get()).ok())
            })
    }

    fn decode(&self, raw: &RawValue) -> serde_json::Result<ThreadStreamItem> {
        if self
            .kind
            .and_then(|kind| serde_json::from_str::<String>(kind.get()).ok())
            .as_deref()
            != Some("snapshot")
        {
            return serde_json::from_str(raw.get());
        }
        use serde::de::Error;
        let sequence = self
            .snapshot_sequence
            .ok_or_else(|| serde_json::Error::missing_field("snapshotSequence"))?;
        let projection = self
            .projection
            .ok_or_else(|| serde_json::Error::missing_field("projection"))?;
        Ok(ThreadStreamItem::Snapshot(Box::new(
            domovoi_model::typed::ThreadSnapshot {
                snapshot_sequence: serde_json::from_str(sequence.get())?,
                projection: serde_json::from_str(projection.get())?,
                history_before: self
                    .history_before
                    .and_then(|cursor| serde_json::from_str(cursor.get()).ok()),
            },
        )))
    }
}

/// An item of the open thread's stream that this app cannot read (a record
/// that does not fit the schema this build knows) is left out: the thread
/// stays as it was, the stream goes on from after the item, and the user is
/// told, once for a thread, that what is shown may be incomplete.
fn left_out(model: &mut Model, sequence: Option<u64>, why: &serde_json::Error) {
    model.changes.frame_is_wide();
    if let Some(sequence) = sequence {
        model.thread_sequence = model.thread_sequence.max(sequence);
    }
    model.thread_gaps += 1;
    if model.thread_gaps == 1 {
        let what = if model.thread.is_some() {
            "part of this thread, so what it shows may be incomplete"
        } else {
            "this thread"
        };
        model.toast("error", format!("This app can't read {what} ({why})."));
    }
}

/// Something for one thread that named another was left out: counted, and
/// noted on the device's log (it means a bug, here or in the server).
fn note_misrouted(model: &mut Model, tid: &str, what: &str) {
    model.misrouted += 1;
    eprintln!("domovoi core: left out {what} on the stream of thread {tid}");
}

/// Starts `tid`'s stream over from a snapshot, nothing held kept.
fn reload_thread(model: &mut Model, tid: &str, why: &str) -> Vec<Cmd> {
    note_misrouted(model, tid, why);
    let stop = update::unsubscribe(model, &Route::Thread(tid.into()));
    model.thread = None;
    model.thread_sequence = 0;
    model.thread_gaps = 0;
    model.changes.frame_is_wide();
    vec![stop, update::subscribe_thread(model, tid)]
}

fn thread_chunk(model: &mut Model, tid: &str, raw: &RawValue) -> Vec<Cmd> {
    let side_chat = crate::side_chat::is_open(model, tid);
    if !side_chat && model.selected_thread.as_deref() != Some(tid) {
        return vec![];
    }
    let mut sequence = None;
    let mut item =
        match serde_json::from_str::<ThreadStreamHeader<'_>>(raw.get()).and_then(|header| {
            sequence = header.sequence();
            header.decode(raw)
        }) {
            Ok(item) => item,
            Err(why) => {
                if side_chat {
                    eprintln!("domovoi core: left out an unreadable item of side chat {tid}");
                } else {
                    left_out(model, sequence, &why);
                }
                return vec![];
            }
        };
    match &mut item {
        ThreadStreamItem::Snapshot(snapshot) => snapshot.projection.strip_inline_images(),
        ThreadStreamItem::Event { event, .. } => {
            if let EventBody::TurnItemUpdated(item) = &mut event.body {
                item.strip_inline_images();
            }
        }
        _ => {}
    }
    if side_chat {
        return crate::side_chat::chunk(model, tid, item);
    }
    // What `tid`'s stream sends goes only into `tid`'s own records. Held
    // records of another thread are not resumed into: the stream starts over
    // from a snapshot of this one.
    if model
        .thread
        .as_ref()
        .is_some_and(|held| held.record.id.as_str() != tid)
    {
        return reload_thread(model, tid, "the thread held was another one");
    }
    match item {
        // A snapshot replaces the thread.
        ThreadStreamItem::Snapshot(snapshot) => {
            let sequence = snapshot.snapshot_sequence;
            let before = snapshot.history_before.clone();
            let thread = Thread::from_snapshot(*snapshot);
            if thread.record.id.as_str() != tid {
                note_misrouted(model, tid, "a snapshot of another thread");
                return vec![];
            }
            model.changes.frame_is_wide();
            model.cache_dirty = true;
            model.invalidate_history_requests();
            model.history_before = before;
            model.thread_sequence = sequence;
            model.thread = Some(thread);
            model.thread_gaps = 0;
            model.thread_loading = false;
            // The server's copy of a thread being started is in: it shows itself now.
            model.starting_thread.take_if(|l| l.id == tid);
            // Rows are kept by the records they were built from, and every
            // record is a new one: none of them, or of what was worked out
            // for them, is of use again.
            model.transcript_cache.clear_rendered();
            let urls = update::request_asset_urls(model);
            if update::showing_changes(model)
                || (model.panel.open && model.panel.tab == "artifacts")
            {
                return vec![urls, update::load_panel_tab(model)];
            }
            vec![urls]
        }
        ThreadStreamItem::Synchronized => {
            if model.thread_windowed
                && let Some(sequence) = sequence
            {
                model.thread_sequence = model.thread_sequence.max(sequence);
            }
            model.changes.frame_is_wide();
            model.thread_loading = false;
            vec![update::request_asset_urls(model)]
        }
        ThreadStreamItem::Event { sequence, event } => {
            if event.thread_id.as_str() != tid {
                note_misrouted(model, tid, "an event of another thread");
                return vec![];
            }
            // What the event asks for besides its record, read before the
            // record goes into the thread.
            let attachments = match &event.body {
                EventBody::MessageUpdated(message) => !message.attachments.is_empty(),
                // A step that looked at an image (asked for once it is done).
                EventBody::TurnItemUpdated(item) => {
                    *item.status() != domovoi_model::typed::TurnItemStatus::Running
                        && !crate::tools::image_sources(item, "").is_empty()
                }
                _ => false,
            };
            let checkpoint = matches!(event.body, EventBody::CheckpointCaptured(_));
            let moved = matches!(
                event.body,
                EventBody::Thread {
                    change: ThreadChange::MetadataUpdated,
                    ..
                }
            );
            let compacted = matches!(&event.body, EventBody::TurnItemUpdated(item)
                if matches!(item, TurnItem::Compaction(_))
                    && *item.status() == domovoi_model::typed::TurnItemStatus::Completed);
            // Only an event's reach is judged.
            if let Some(thread) = model.thread.as_mut() {
                let applied = thread.apply(*event);
                match reach(thread, &applied) {
                    Reach::Nothing => {}
                    Reach::Row(item) => model.changes.row(&item),
                    Reach::Everything => model.changes.frame_is_wide(),
                }
            }
            model.thread_sequence = model.thread_sequence.max(sequence);
            if attachments {
                return vec![update::request_asset_urls(model)];
            }
            if checkpoint && update::showing_changes(model) {
                return vec![update::load_diff(model)];
            }
            // The thread moved to a worktree or another project.
            if moved {
                return vec![update::refresh_context(model)];
            }
            if compacted {
                return vec![crate::opencode::refresh_inspector(model)];
            }
            vec![]
        }
        // A reply as it streams: the text added since the item's last version.
        ThreadStreamItem::Append {
            sequence,
            thread_id,
            item_id,
            at,
            text,
            updated_at,
        } => {
            if thread_id.as_str() != tid {
                note_misrouted(model, tid, "text added to an item of another thread");
                return vec![];
            }
            let Some(thread) = model.thread.as_mut() else {
                return vec![];
            };
            if model.thread_windowed && !thread.turn_items.contains(&item_id) {
                model.thread_sequence = model.thread_sequence.max(sequence);
                return vec![];
            }
            match thread.append(&item_id, at, &text, &updated_at) {
                Some(applied) => match reach(thread, &applied) {
                    Reach::Nothing => {}
                    Reach::Row(item) => model.changes.row(&item),
                    // Text the thread already held changes nothing.
                    Reach::Everything if matches!(applied, Applied::Nothing) => {}
                    Reach::Everything => model.changes.frame_is_wide(),
                },
                // The thread does not hold what this text follows: it is read again.
                None => {
                    return reload_thread(
                        model,
                        tid,
                        "text that does not follow what the thread holds",
                    );
                }
            }
            model.thread_sequence = model.thread_sequence.max(sequence);
            vec![]
        }
    }
}

/// What a git action's progress says, as a line for its log.
fn git_progress_line(event: &GitActionProgressEvent) -> Option<String> {
    Some(match event {
        GitActionProgressEvent::PhaseStarted(phase) => format!("{}…", phase.label),
        GitActionProgressEvent::HookStarted(hook) => format!("Running hook {}", hook.hook_name),
        GitActionProgressEvent::HookOutput(output) => output.text.trim_end().to_owned(),
        GitActionProgressEvent::ActionFailed(failed) => format!("Failed: {}", failed.message),
        GitActionProgressEvent::ActionFinished(_) => "Done".into(),
        GitActionProgressEvent::ActionStarted(_)
        | GitActionProgressEvent::HookFinished(_)
        | GitActionProgressEvent::Other(_) => return None,
    })
}

/// One change to who is signed in (`subscribeAuthAccess`).
fn access_changed(model: &mut Model, event: AuthAccessStreamEvent) {
    fn lists(model: &mut Model) -> &mut AuthAccessSnapshot {
        model
            .pages
            .access
            .get_or_insert_with(|| AuthAccessSnapshot {
                pairing_links: vec![],
                client_sessions: vec![],
            })
    }
    match event {
        AuthAccessStreamEvent::Snapshot(snapshot) => model.pages.access = Some(snapshot.payload),
        AuthAccessStreamEvent::PairingLinkUpserted(link) => {
            let links = &mut lists(model).pairing_links;
            links.retain(|held| held.id != link.payload.id);
            links.push(link.payload);
        }
        AuthAccessStreamEvent::PairingLinkRemoved(removed) => lists(model)
            .pairing_links
            .retain(|held| held.id != removed.payload.id),
        AuthAccessStreamEvent::ClientUpserted(client) => {
            let client = client.payload;
            // A device just paired over iroh: the code on screen is spent.
            let new_device = !lists(model)
                .client_sessions
                .iter()
                .any(|held| held.session_id == client.session_id);
            if new_device
                && model.pages.remote_link.is_some()
                && client.method == ServerAuthSessionMethod::BearerAccessToken
            {
                model.pages.remote_link = None;
                let label = client
                    .client
                    .label
                    .as_deref()
                    .unwrap_or("A device")
                    .to_owned();
                model.toast("success", format!("{label} paired."));
            }
            let sessions = &mut lists(model).client_sessions;
            sessions.retain(|held| held.session_id != client.session_id);
            sessions.push(client);
        }
        AuthAccessStreamEvent::ClientRemoved(removed) => lists(model)
            .client_sessions
            .retain(|held| held.session_id != removed.payload.session_id),
        AuthAccessStreamEvent::Other(_) => {}
    }
}

fn chunk(model: &mut Model, route: &Route, v: Value) -> Vec<Cmd> {
    match route {
        Route::Config => {
            match read(model, "the server's settings", v) {
                Some(ServerConfigStreamEvent::Snapshot(snapshot)) => {
                    let config = snapshot.config;
                    let terminal_details = config.terminal_details == Some(true);
                    model.supports_thread_windows = config.thread_windows == Some(true);
                    model.supports_thread_handoffs = config.thread_handoffs == Some(true);
                    model.supports_thread_moves = config.thread_moves == Some(true);
                    model.supports_agent_tools = config.agent_tools == Some(true);
                    model.set_settings(Some(config.settings));
                    update::receive_last_used_model_selections(
                        model,
                        config.last_used_model_selections,
                    );
                    model.providers = listed(model, "a provider", config.providers);
                    model.keybindings = listed(model, "a keyboard shortcut", config.keybindings);
                    let services = crate::services::ensure_loaded(model);
                    if terminal_details {
                        return vec![
                            update::subscribe(
                                model,
                                crate::requests::subscribe_terminal_details(),
                                Route::TerminalDetails,
                            ),
                            crate::opencode::load_agents(model),
                            crate::prompt_suggestions::ensure(model),
                            services,
                        ];
                    }
                    return vec![
                        crate::opencode::load_agents(model),
                        crate::prompt_suggestions::ensure(model),
                        services,
                    ];
                }
                Some(ServerConfigStreamEvent::ProviderStatuses(event)) => {
                    model.providers = listed(model, "a provider", event.payload.providers);
                    // A service's availability or balance may have changed with them.
                    return vec![
                        crate::opencode::load_agents(model),
                        crate::services::providers_changed(model),
                    ];
                }
                Some(ServerConfigStreamEvent::SettingsUpdated(event)) => {
                    model.set_settings(Some(event.payload.settings))
                }
                Some(ServerConfigStreamEvent::HostPressureUpdated(event)) => {
                    model.host_pressure = event.payload;
                    return vec![];
                }
                Some(ServerConfigStreamEvent::LastUsedModelSelections(event)) => {
                    update::receive_last_used_model_selections(
                        model,
                        Some(event.payload.selections),
                    )
                }
                Some(ServerConfigStreamEvent::KeybindingsUpdated(event)) => {
                    model.keybindings =
                        listed(model, "a keyboard shortcut", event.payload.keybindings)
                }
                _ => {}
            }
            vec![
                crate::opencode::load_agents(model),
                crate::prompt_suggestions::ensure(model),
            ]
        }
        Route::PromptSuggestion(thread_id) => {
            if let Some(suggestion) = read(model, "a suggested prompt", v) {
                crate::prompt_suggestions::receive(model, thread_id.as_str(), suggestion);
            }
            vec![]
        }
        Route::Lifecycle => {
            if let Some(ServerLifecycleStreamEvent::Welcome(welcome)) =
                read(model, "the server's welcome", v)
            {
                model.environment = Some(welcome.payload.environment);
                return vec![
                    crate::environments::on_welcome(model),
                    crate::handoff::opened_environment(model),
                    crate::opencode::load_agents(model),
                ];
            }
            vec![]
        }
        Route::Shell => shell_chunk(model, v),
        Route::VcsStatus(cwd) => {
            if &model.panel.git.cwd == cwd {
                match read(model, "the checkout's git status", v) {
                    Some(VcsStatusStreamEvent::Snapshot(status)) => {
                        model.panel.git.local = Some(status.local);
                        model.panel.git.remote = status.remote;
                        return vec![
                            update::git_working_tree_changed(model),
                            update::settle_panel_tab(model),
                        ];
                    }
                    Some(VcsStatusStreamEvent::LocalUpdated(status)) => {
                        model.panel.git.local = Some(status.local);
                        return vec![
                            update::git_working_tree_changed(model),
                            update::settle_panel_tab(model),
                        ];
                    }
                    Some(VcsStatusStreamEvent::RemoteUpdated(status)) => {
                        model.panel.git.remote = status.remote
                    }
                    Some(VcsStatusStreamEvent::Other(_)) | None => {}
                }
            }
            vec![]
        }
        Route::Terminal {
            thread_id,
            terminal_id,
        } => {
            if model.panel.terminal_owner.as_deref() == Some(thread_id.as_str())
                && let Some(at) = model
                    .panel
                    .terminals
                    .iter()
                    .position(|t| &t.id == terminal_id)
            {
                match TerminalAttachEvent::from_value(v) {
                    Ok(event) => model.panel.terminals[at].apply(&event),
                    Err(why) => model.left_out("a terminal's output", &why),
                }
                // The terminal is up: a script it was opened for starts now.
                if let Some(input) = model.panel.terminals[at].pending_input.take() {
                    let request = crate::requests::terminal_write(
                        &thread_id.as_str().into(),
                        terminal_id,
                        &input,
                    );
                    return vec![update::call(
                        model,
                        request,
                        Route::Command("Run script".into()),
                    )];
                }
            }
            vec![]
        }
        Route::TerminalDetails => {
            if let Ok(details) = serde_json::from_value::<Vec<crate::view::TerminalDetailView>>(v) {
                if model.panel.terminal_details_available {
                    let attention = details.iter().find_map(|terminal| {
                        let agent = terminal.agent.as_ref()?;
                        let previous = model
                            .panel
                            .terminal_details
                            .iter()
                            .find(|old| old.instance_id == terminal.instance_id)
                            .and_then(|old| old.agent.as_ref())
                            .map(|old| old.revision);
                        let visible = model.focused
                            && model.panel.open
                            && model.panel.tab == "terminal"
                            && model.panel.terminal_owner.as_deref()
                                == Some(terminal.thread_id.as_str())
                            && model.panel.active_terminal.as_deref()
                                == Some(terminal.terminal_id.as_str());
                        if visible || previous == Some(agent.revision) {
                            return None;
                        }
                        let title = terminal.title.as_deref().unwrap_or(&terminal.label);
                        match agent.activity.as_str() {
                            "needsInput" => Some(format!("{title} needs input.")),
                            "finished" => Some(format!("{title} finished.")),
                            _ => None,
                        }
                    });
                    if let Some(message) = attention {
                        model.toast("info", message);
                    }
                }
                model.panel.terminal_seen.retain(|instance, _| {
                    details
                        .iter()
                        .any(|terminal| terminal.instance_id == *instance)
                });
                model.panel.terminal_details = details;
                model.panel.terminal_details_available = true;
            }
            if let Some((_, thread_id, terminal_id)) = model
                .pending_terminal_target
                .clone()
                .filter(|(environment, _, _)| model.active_env.as_ref() == Some(environment))
                && model.panel.terminal_details.iter().any(|terminal| {
                    terminal.thread_id == thread_id && terminal.terminal_id == terminal_id
                })
            {
                model.pending_terminal_target = None;
                return vec![update::update(
                    crate::app::Event::OpenTerminalAttention {
                        thread_id,
                        terminal_id,
                    },
                    model,
                )];
            }
            vec![]
        }
        Route::HostTerminalCatalog => {
            if let Ok(entries) = serde_json::from_value::<Vec<HostTerminal>>(v) {
                return crate::host_terminals::catalog_arrived(model, entries);
            }
            vec![]
        }
        Route::HostTerminal(id) => crate::host_terminals::stream_event(model, id, v),
        Route::TerminalMetadata => {
            let list = &mut model.panel.terminal_summaries;
            match TerminalMetadataEvent::from_value(v) {
                Ok(TerminalMetadataEvent::Snapshot { terminals }) => *list = terminals,
                Ok(TerminalMetadataEvent::Remove {
                    thread_id,
                    terminal_id,
                }) => list.retain(|t| !(t.thread_id == thread_id && t.terminal_id == terminal_id)),
                Ok(TerminalMetadataEvent::Upsert { terminal }) => {
                    list.retain(|t| {
                        !(t.thread_id == terminal.thread_id
                            && t.terminal_id == terminal.terminal_id)
                    });
                    list.push(*terminal);
                }
                Ok(TerminalMetadataEvent::Other(_)) => {}
                Err(why) => model.left_out("the list of terminals", &why),
            }
            vec![update::adopt_terminals(model)]
        }
        Route::ProviderAuth(id) => {
            if let Some(state) =
                read::<domovoi_model::typed::ProviderAuthState>(model, "a provider's sign-in", v)
            {
                model.pages.provider_auth.insert(id.clone(), state);
            }
            vec![]
        }
        Route::ProviderInstall(id) => {
            if let Some(state) = read::<domovoi_model::typed::ProviderInstallState>(
                model,
                "a provider's installation",
                v,
            ) {
                model.pages.provider_install.insert(id.clone(), state);
            }
            vec![]
        }
        Route::ScheduledTasks => {
            if let Some(list) = read::<ScheduledTaskList>(model, "the scheduled tasks", v) {
                model.pages.scheduled = listed(model, "a scheduled task", list.tasks);
                model.pages.scheduled_time_zone = list.time_zone.flatten().unwrap_or_default();
            }
            // A change to the list (a run started or ended): the runs as they are now.
            let mut cmds = vec![update::call(
                model,
                crate::requests::scheduled_tasks_list_runs(None, None),
                Route::ScheduledRuns(None),
            )];
            if let Some(open) = model
                .pages
                .scheduled_runs
                .as_ref()
                .map(|(id, _)| id.clone())
            {
                cmds.push(update::call(
                    model,
                    crate::requests::scheduled_tasks_list_runs(Some(&open), None),
                    Route::ScheduledRuns(Some(open)),
                ));
            }
            cmds
        }
        Route::AuthAccess => {
            if let Some(event) = read(model, "who is signed in", v) {
                access_changed(model, event);
            }
            vec![]
        }
        Route::DatabaseStorage => {
            if let Some(status) = read::<DatabaseStorageItem>(model, "the database's size", v) {
                model.pages.database = status;
            }
            vec![]
        }
        Route::CleanupReport => {
            if let Some(report) =
                read::<StorageCleanupReportItem>(model, "the storage cleanup report", v)
            {
                model.pages.cleanup = report;
            }
            vec![]
        }
        Route::GitAction(id) => {
            let Some(event) = read::<GitActionProgressEvent>(model, "a git action's progress", v)
            else {
                return vec![];
            };
            if let Some(line) = git_progress_line(&event)
                && !line.is_empty()
                && commit_draft::action_shows(model, id)
            {
                model.panel.git.progress.push(line);
            }
            match event {
                GitActionProgressEvent::ActionFinished(finished) => {
                    let ended = match finished.result.commit.status {
                        GitCommitStepStatus::Created => Ended::Committed,
                        _ => Ended::Uncommitted,
                    };
                    commit_draft::action_ended(model, id, ended, None);
                    crate::pull_request_sheet::finish(model, &finished.action_id, None);
                    model.toast("success", finished.result.toast.title);
                }
                GitActionProgressEvent::ActionFailed(failed) => {
                    crate::pull_request_sheet::finish(
                        model,
                        &failed.action_id,
                        Some(failed.message.clone()),
                    );
                    commit_draft::action_ended(
                        model,
                        id,
                        commit_draft::after_failure(failed.phase.as_ref()),
                        Some(&failed.message),
                    );
                }
                _ => {}
            }
            vec![]
        }
        Route::PrReviewStream(selected_key) => {
            if model.pages.pr_selected.as_deref() != Some(selected_key.as_str()) {
                return vec![];
            }
            let Some(ev) = read::<domovoi_model::typed::PrReviewProgressEvent>(
                model,
                "an AI review progress update",
                v,
            ) else {
                return vec![];
            };
            if !model.pages.pr_entry.as_ref().is_some_and(|entry| {
                domovoi_model::typed::pull_request_review_key(
                    &entry.host,
                    &entry.repository,
                    entry.number,
                ) == ev.pr_key
            }) {
                return vec![];
            }
            model.pages.pr_review_phase_message = ev.message.clone();
            if let Some(review) = ev.review {
                model.pages.pr_review_busy = matches!(ev.status.as_str(), "queued" | "running");
                model.pages.pr_review = Some(review);
            } else if let Some(existing) = model.pages.pr_review.as_mut()
                && let Some(run) = existing.run.as_mut()
                && run.id == ev.run_id
            {
                run.status = ev.status.clone();
                run.phase = ev.phase;
                model.pages.pr_review_busy = matches!(ev.status.as_str(), "queued" | "running");
            }
            vec![]
        }
        Route::PullRequestsRefreshStream => {
            if model.route == "pull-requests" && !model.pages.prs_loading {
                return vec![update::update(crate::app::Event::LoadPullRequests, model)];
            }
            vec![]
        }
        _ => vec![],
    }
}

/// The project a call that makes or finds one answered with (`projects.mutate`
/// answers with the project, `projects.createNew` and `projects.ensureScratch`
/// with its id).
fn project_made(model: &mut Model, sent: Value) -> Option<String> {
    if let Ok(made) = ProjectCreateNewResult::deserialize(&sent) {
        return Some(made.project_id.as_str().to_owned());
    }
    if let Ok(scratch) = ProjectEnsureScratchResult::deserialize(&sent) {
        return Some(scratch.project_id.as_str().to_owned());
    }
    read::<Project>(model, "the new project", sent).map(|project| project.id.as_str().to_owned())
}

/// Uploading a message's images did not end in attachments to send.
fn attachments_lost(model: &mut Model) {
    model.composer.sending = false;
    model.composer.pending_send = None;
    model.composer.upload_target = None;
    for a in model.composer.attachments.iter_mut() {
        a.uploading = false;
        a.upload_id = None;
    }
}

/// The server answered the upload of a picked image: once every image of
/// the message being sent is uploaded, the message goes. An answer for an
/// upload no longer under way (the socket dropped, the image was removed) is
/// dropped.
pub fn attachment_uploaded(
    model: &mut Model,
    local_id: &str,
    attachment_id: String,
    res: http::HttpResult,
) -> Cmd {
    let Some(image) = model.composer.attachments.iter_mut().find(|a| {
        a.local_id == local_id
            && a.uploading
            && a.upload_id.as_deref() == Some(attachment_id.as_str())
    }) else {
        return Command::done();
    };
    match http::answer(res) {
        http::Answer::Ok(_) => {
            image.uploading = false;
            image.id = Some(attachment_id);
        }
        http::Answer::Rejected(code, body) => {
            let message = format!(
                "{} could not be uploaded: {}",
                image.name,
                http::rejection_message(code, &body)
            );
            attachments_lost(model);
            model.toast("error", message);
            return crux_core::render::render();
        }
        http::Answer::Unreachable(why) => {
            let message = format!("{} could not be uploaded: {why}", image.name);
            attachments_lost(model);
            model.toast("error", message);
            return crux_core::render::render();
        }
    }
    if model.composer.attachments.iter().any(|a| a.id.is_none())
        || model.composer.pending_send.is_none()
    {
        return crux_core::render::render();
    }
    let text = model.composer.pending_send.take().unwrap_or_default();
    let Some(target) = model.composer.upload_target.take() else {
        attachments_lost(model);
        return crux_core::render::render();
    };
    let attachments = model
        .composer
        .attachments
        .iter()
        .filter_map(|a| {
            Some(domovoi_model::typed::ChatAttachment::Image(
                domovoi_model::typed::ImageAttachment {
                    id: a.id.clone()?,
                    name: a.name.clone(),
                    mime_type: a.mime_type.clone(),
                    size_bytes: a.size_bytes,
                    source: None,
                },
            ))
        })
        .collect();
    update::finish_send(model, text, attachments, target)
}

fn exit_ok(model: &mut Model, route: Route, value: Value) -> Vec<Cmd> {
    if crate::services::owns(&route) {
        return crate::services::answered(model, &route, value);
    }
    if crate::agent_tools::owns(&route) {
        return crate::agent_tools::answered(model, &route, value);
    }
    match route {
        Route::ThreadMoved(thread) => {
            vec![crate::thread_move::answered(model, &thread, Ok(()))]
        }
        Route::HandoffOptions { .. }
        | Route::HandoffCloned { .. }
        | Route::HandoffStarted(_)
        | Route::HandoffEnabled(_)
        | Route::HandoffLinked(_) => {
            use crate::handoff::Answer;
            let response = match &route {
                Route::HandoffOptions { .. } => serde_json::from_value(value).map(Answer::Options),
                Route::HandoffCloned { .. } => serde_json::from_value(value).map(Answer::Cloned),
                Route::HandoffLinked(_) => serde_json::from_value(value).map(Answer::Linked),
                Route::HandoffEnabled(_) => Ok(Answer::Enabled),
                _ => Ok(Answer::Started),
            };
            vec![crate::handoff::answered(
                model,
                &route,
                response.map_err(|_| "The server returned an unreadable handoff response.".into()),
            )]
        }
        Route::ClaudeCodeOpened(thread) => {
            let Some(id) = value["terminalId"].as_str() else {
                model.panel.opening_claude_code = false;
                return vec![];
            };
            return vec![update::claude_code_opened(model, &thread, id)];
        }
        Route::HostTerminalCreated | Route::HostTerminalReopened => {
            match serde_json::from_value::<TerminalSessionSnapshot>(value) {
                Ok(snapshot) => return crate::host_terminals::created(model, snapshot),
                Err(why) => {
                    model.left_out("a new terminal's details", &why);
                    return vec![];
                }
            }
        }
        Route::Launch(tid) => {
            let out = update::outbox_done(model, &Route::Launch(tid.clone()));
            update::model_send_accepted(model, out, value["sequence"].as_u64());
            model.composer.sending = false; // Shown since it was sent: now there is a stream to open.
            vec![update::opened_launched(model, &tid)]
        }
        Route::Send(ref id) => {
            let out = update::outbox_done(model, &route);
            update::model_send_accepted(model, out, value["sequence"].as_u64());
            // A side chat made: its first message goes.
            crate::side_chat::fork_made(model, &id)
                .into_iter()
                .collect()
        }
        Route::ProjectIconChanged(id) => {
            crate::project_icons::finish_save(model, &id, Ok(Project::deserialize(value).ok()));
            vec![]
        }
        Route::ProjectIconAsset { .. } | Route::ProjectIconThumbnail { .. } => {
            crate::project_icons::image_reply(
                model,
                &route,
                AssetCreateUrlResult::deserialize(value).ok(),
            );
            vec![]
        }
        Route::ProjectIconsBatch(request) => {
            crate::project_icons::batch_reply(model, &request, Some(value));
            vec![]
        }
        Route::ProjectIconFiles(request) => {
            crate::project_icons::files_reply(
                model,
                &request,
                ProjectEntriesResult::deserialize(value)
                    .map_err(|_| "Could not read project images.".into()),
            );
            vec![]
        }
        Route::Diagram { key, request } => {
            crate::diagrams::reply(
                model,
                &key,
                &request,
                AssetCreateUrlResult::deserialize(value).ok(),
            );
            vec![]
        }
        Route::ProjectCreated => {
            let id = project_made(model, value);
            vec![update::update(
                crate::Event::NewThread { project_id: id },
                model,
            )]
        }
        Route::AgentScan => {
            model.sessions.scanning = false;
            model.sessions.scanned = true;
            model.sessions.candidates =
                read::<AgentSessionScanResult>(model, "the sessions found", value)
                    .map(|scan| scan.candidates)
                    .unwrap_or_default();
            vec![]
        }
        Route::OpenCodeAgents(workspace) => {
            let choices = read(model, "OpenCode agents", value).unwrap_or_default();
            crate::opencode::agents_answered(model, &workspace, choices);
            vec![]
        }
        Route::OpenCodeContext { thread_id, request } => {
            let context = serde_json::from_value(value).map_err(|error| error.to_string());
            crate::opencode::context_answered(model, &thread_id, request, context);
            vec![]
        }
        Route::ThreadFamily(thread_id) => {
            let threads = value["threads"]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter_map(|v| serde_json::from_value(v.clone()).ok())
                        .collect()
                })
                .unwrap_or_default();
            crate::subagents::family_answered(model, &thread_id, threads);
            vec![]
        }
        Route::NativeChildWork(thread_id) => {
            crate::subagents::native_child_work_answered(model, &thread_id, value);
            vec![]
        }
        Route::ImportProject { path, project_id } => {
            model.sessions.new_projects += 1;
            vec![update::import_sessions(model, &path, &project_id)]
        }
        Route::ImportSessions(_) => {
            model.sessions.imported_sessions +=
                read::<AgentSessionImportResult>(model, "an import's result", value)
                    .map_or(0, |imported| imported.imported_count);
            vec![import_step_done(model)]
        }
        Route::ImportedCounted(instance) => {
            let counted = read::<domovoi_model::typed::AgentSessionRemoveImportedResult>(
                model,
                "the imported sessions' count",
                value,
            );
            let imported = model.pages.provider_imported.entry(instance).or_default();
            imported.busy = false;
            imported.counted = counted.map(|c| (c.removed_count, c.kept_continued_count));
            vec![]
        }
        Route::ImportedRemoved(instance) => {
            let removed = read::<domovoi_model::typed::AgentSessionRemoveImportedResult>(
                model,
                "the removal's result",
                value,
            );
            let imported = model.pages.provider_imported.entry(instance).or_default();
            imported.busy = false;
            imported.counted = None;
            if let Some(r) = removed {
                let sessions = |n: u64| {
                    if n == 1 {
                        "1 imported session".to_owned()
                    } else {
                        format!("{n} imported sessions")
                    }
                };
                imported.notice = match (r.removed_count, r.kept_continued_count) {
                    (0, 0) => "There were no imported sessions to remove.".into(),
                    (removed, 0) => format!("Removed {}.", sessions(removed)),
                    (removed, kept) => format!(
                        "Removed {}; kept {kept} that you continued here.",
                        sessions(removed)
                    ),
                };
            }
            vec![]
        }
        Route::Browse(rev) if rev == model.browser.revision => {
            let listing = read::<FilesystemBrowseResult>(model, "a folder's contents", value);
            let b = &mut model.browser;
            b.loading = false;
            let (folder, entries) = listing
                .map(|listing| (listing.parent_path, listing.entries))
                .unwrap_or_default();
            b.entries = entries;
            // The folder listed (`~` comes back expanded), and the one above it.
            if !folder.is_empty() {
                b.path = folder;
            }
            b.parent = crate::tools::parent_dir(&b.path);
            vec![]
        }
        Route::SearchThreads(rev) if rev == model.search.revision => {
            model.search.results = read::<SearchThreadsResult>(model, "the search results", value)
                .map(|found| found.matches)
                .unwrap_or_default();
            model.search.searching = false;
            vec![]
        }
        Route::FindInThread(rev) if rev == model.find.revision => {
            model.find.result =
                read::<FindInThreadResult>(model, "what was found in the thread", value);
            if let Some(found) = model
                .find
                .result
                .as_ref()
                .and_then(|r| r.active_match.as_ref())
                && model.thread.as_ref().is_some_and(|thread| {
                    !thread.turn_items.contains(found.entry_id.as_str())
                        && thread
                            .turn_item_of_message(&found.entry_id.as_str().into())
                            .is_none()
                })
            {
                let id = found.entry_id.clone();
                return vec![update::reveal_history_match(model, &id)];
            }
            vec![]
        }
        Route::ThreadItemDetail {
            thread_id,
            item_id,
            generation,
        } if model.selected_thread.as_deref() == Some(thread_id.as_str())
            && model.history_generation == generation =>
        {
            #[derive(serde::Deserialize)]
            struct Detail {
                item: Option<TurnItem>,
            }
            if let Some(mut item) =
                read::<Detail>(model, "the command's output", value).and_then(|detail| detail.item)
                && item.id().as_str() == item_id.as_str()
                && let Some(thread) = model.thread.as_mut()
            {
                item.strip_inline_images();
                thread.hydrate_item(item);
            }
            vec![]
        }
        Route::ThreadHistory {
            thread_id,
            generation,
            purpose,
        } if model.selected_thread.as_deref() == Some(thread_id.as_str())
            && model.history_generation == generation
            && purpose.applies(model) =>
        {
            if matches!(purpose, crate::rpc::HistoryPurpose::Earlier) {
                model.history_loading = false;
            }
            if let Some(mut page) =
                read::<domovoi_model::typed::ThreadHistory>(model, "earlier messages", value)
                && let Some(thread) = model.thread.as_mut()
                && page.snapshot_sequence >= thread.snapshot_sequence
            {
                if matches!(purpose, crate::rpc::HistoryPurpose::Earlier) {
                    model.history_before.clone_from(&page.history_before);
                }
                page.strip_inline_images();
                thread.extend_history(page);
                return vec![update::request_asset_urls(model)];
            }
            vec![]
        }
        Route::Mention(rev) => {
            if model
                .composer
                .mention
                .as_ref()
                .is_some_and(|m| m.revision == rev)
            {
                let entries = read::<ProjectEntriesResult>(model, "the files found", value)
                    .map(|found| found.entries)
                    .unwrap_or_default();
                if let Some(m) = model.composer.mention.as_mut() {
                    m.results = entries;
                    m.highlighted = m.highlighted.min(m.len().saturating_sub(1));
                }
            }
            vec![]
        }
        Route::LinkedMachines(env) => {
            #[derive(serde::Deserialize)]
            struct Links {
                links: Vec<Link>,
            }
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Link {
                environment_id: String,
                label: String,
                status: String,
            }
            let found = read::<Links>(model, "the linked machines", value);
            if let (Some(found), Some(linked)) = (found, model.composer.linked_machines.as_mut())
                && linked.environment == env
            {
                linked.machines = found
                    .links
                    .into_iter()
                    .filter(|l| l.status != "expired")
                    .map(|l| (l.environment_id, l.label, l.status))
                    .collect();
                // Picks made before the list came can now name machines.
                let query = model.composer.mention.as_ref().map(|m| m.query.clone());
                if let Some(query) = query {
                    let picks = update::mention_picks(model, &query);
                    if let Some(m) = model.composer.mention.as_mut() {
                        m.picks = picks;
                        m.highlighted = m.highlighted.min(m.len().saturating_sub(1));
                    }
                }
            }
            vec![]
        }
        Route::PaletteSearch(rev) => {
            let Some(mode) = model
                .palette
                .as_ref()
                .filter(|p| p.revision == rev)
                .map(|p| p.mode.clone())
            else {
                return vec![];
            };
            let results: Vec<crate::view::PaletteItemView> = if mode == "files" {
                read::<ProjectEntriesResult>(model, "the files found", value)
                    .map(|found| found.entries)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| e.kind.as_str() == "file")
                    .map(|e| {
                        let (dir, name) = e.path.rsplit_once('/').unwrap_or(("", e.path.as_str()));
                        crate::view::PaletteItemView {
                            id: format!("file:{}", e.path),
                            kind: "file".into(),
                            title: name.to_owned(),
                            subtitle: dir.to_owned(),
                            shortcut: String::new(),
                        }
                    })
                    .collect()
            } else {
                read::<domovoi_model::typed::ProjectSearchContentsResult>(
                    model,
                    "the lines found",
                    value,
                )
                .map(|found| found.matches)
                .unwrap_or_default()
                .into_iter()
                .map(|m| crate::view::PaletteItemView {
                    id: format!("match:{}:{}", m.path, m.line_number),
                    kind: "match".into(),
                    title: m.line_content.trim().chars().take(120).collect(),
                    subtitle: format!("{}:{}", m.path, m.line_number),
                    shortcut: String::new(),
                })
                .collect()
            };
            if let Some(p) = model.palette.as_mut() {
                p.results = results;
                p.searching = false;
                p.highlighted = 0;
            }
            vec![]
        }
        Route::FileSearch(rev) if rev == model.panel.files.revision => {
            model.panel.files.results =
                read::<ProjectEntriesResult>(model, "the files found", value)
                    .map(|found| found.entries)
                    .unwrap_or_default();
            vec![]
        }
        Route::ListEntries(dir) => {
            model.panel.files.loading.remove(&dir);
            let entries = read::<ProjectEntriesResult>(model, "a folder's files", value)
                .map(|listed| listed.entries)
                .unwrap_or_default();
            model.panel.files.children.insert(dir, entries);
            vec![]
        }
        Route::AssetUrl(id) => {
            match read::<AssetCreateUrlResult>(model, "an attachment's address", value) {
                Some(asset) => {
                    if let Some(expires) = asset
                        .expires_at
                        .as_i64()
                        .filter(|expires| *expires > model.now_ms)
                    {
                        model.asset_url_expiries.insert(id.clone(), expires);
                    }
                    let (width, height) = asset
                        .image_dimensions
                        .as_ref()
                        .map_or((0, 0), |size| (size.width as u32, size.height as u32));
                    let detail = crate::model::AssetDetail {
                        url: asset.relative_url.clone(),
                        thumbnail_url: asset.thumbnail_url.unwrap_or_default(),
                        cache_key: asset.file_revision.unwrap_or_default(),
                        width,
                        height,
                    };
                    model.asset_details.insert(id.clone(), detail);
                    model.asset_urls.insert(id, asset.relative_url);
                    vec![render()]
                }
                None => {
                    model.asset_urls.remove(&id);
                    model.asset_details.remove(&id);
                    vec![]
                }
            }
        }
        Route::ReadArtifactFile(request) => {
            if model
                .panel
                .files
                .artifact_preview
                .as_ref()
                .is_some_and(|read| read.request == request && read.current(model))
            {
                let file = read::<ProjectReadFileResult>(model, "an HTML artifact", value);
                if let Some(read) = model.panel.files.artifact_preview.as_mut() {
                    let preview = &mut read.preview;
                    preview.loading = false;
                    match file {
                        Some(file) if file.exists != Some(false) => {
                            preview.text = file.contents;
                            preview.truncated = file.truncated;
                        }
                        Some(_) => preview.error = Some("The file does not exist.".into()),
                        None => preview.error = Some("Could not read the HTML artifact.".into()),
                    }
                }
            }
            vec![]
        }
        Route::ReadPanelArtifactFile(request) => {
            let mut extra = vec![];
            if model
                .panel
                .artifacts
                .file_read
                .as_ref()
                .is_some_and(|read| read.request == request && read.current(model))
            {
                let file = read::<ProjectReadFileResult>(model, "an artifact file", value);
                let mut loaded_source: Option<(String, String)> = None;
                if let Some(read) = model.panel.artifacts.file_read.as_mut() {
                    let preview = &mut read.preview;
                    preview.loading = false;
                    match file {
                        Some(file) if file.exists != Some(false) => {
                            let lang = crate::highlight::language_for_path(&preview.path);
                            preview.spans = crate::highlight::highlight(&file.contents, &lang);
                            if !file.truncated && !file.contents.trim().is_empty() {
                                loaded_source = Some((preview.path.clone(), file.contents.clone()));
                            }
                            preview.text = file.contents;
                            preview.truncated = file.truncated;
                        }
                        Some(_) => preview.error = Some("The file does not exist.".into()),
                        None => preview.error = Some("Could not read the artifact file.".into()),
                    }
                }
                if let Some((path, contents)) = loaded_source
                    && let Some(kind) = crate::artifacts::artifact_kind_for_path(&path)
                    && matches!(kind, "react" | "mermaid")
                    && let Some(tid) = model.selected_thread.clone()
                    && let Some(active_id) = model.panel.artifacts.active_id.clone()
                {
                    let dark = model.panel.artifacts.dark;
                    let version = model.panel.artifacts.active_version.unwrap_or(1);
                    let req = if kind == "react" {
                        crate::requests::artifact_react_preview(&contents, dark)
                    } else {
                        crate::requests::mermaid_diagram_svg(&contents, dark)
                    };
                    let url_req_id = update::uuid();
                    model.panel.artifacts.preview_url = Some(crate::model::ArtifactPreviewUrl {
                        request: url_req_id.clone(),
                        thread: tid,
                        artifact_id: active_id,
                        version,
                        dark,
                        url: None,
                        expires_at: None,
                        loading: true,
                        error: None,
                    });
                    extra.push(update::call(
                        model,
                        req,
                        Route::ArtifactPreviewUrl(url_req_id),
                    ));
                }
            }
            extra
        }
        Route::ArtifactPresence {
            thread_id,
            generation,
        } => {
            if let Some(result) = read::<domovoi_model::artifacts::GalleryPresence>(
                model,
                "whether the session has artifacts",
                value,
            ) {
                let was_artifacts = model.panel.tab == "artifacts";
                crate::gallery::presence_arrived(
                    model,
                    thread_id.as_str(),
                    generation,
                    result.present,
                );
                if was_artifacts && model.panel.tab == "files" {
                    vec![update::load_files_mode(model)]
                } else {
                    vec![]
                }
            } else {
                crate::gallery::presence_failed(model, thread_id.as_str(), generation);
                vec![]
            }
        }
        Route::ArtifactGallery {
            thread_id,
            generation,
            cursor,
        } => {
            if let Some(page) = read::<domovoi_model::artifacts::GalleryPage>(
                model,
                "an artifact gallery page",
                value,
            ) {
                if crate::gallery::page_arrived(
                    model,
                    &thread_id,
                    generation,
                    cursor.as_deref(),
                    page,
                ) {
                    let mut cmds = vec![
                        update::refresh_gallery_version(model),
                        update::load_active_artifact(model),
                    ];
                    if update::showing_changes(model) {
                        cmds.push(update::load_files_mode(model));
                    }
                    cmds
                } else {
                    vec![]
                }
            } else {
                vec![crate::gallery::page_failed(
                    model,
                    &thread_id,
                    generation,
                    "The server returned an invalid artifact page.".into(),
                )]
            }
        }
        Route::ArtifactGalleryVersion {
            thread_id,
            generation,
            artifact_id,
            version,
        } => {
            if let Some(detail) =
                read::<domovoi_model::artifacts::GalleryDetail>(model, "an artifact version", value)
            {
                vec![crate::gallery::version_arrived(
                    model,
                    &thread_id,
                    generation,
                    &artifact_id,
                    version,
                    detail,
                )]
            } else {
                crate::gallery::version_failed(
                    model,
                    &thread_id,
                    generation,
                    &artifact_id,
                    version,
                    "The server returned an invalid artifact version.".into(),
                );
                vec![]
            }
        }
        Route::ArtifactPreviewUrl(request) => {
            if model
                .panel
                .artifacts
                .preview_url
                .as_ref()
                .is_some_and(|p| p.request == request)
            {
                let asset = read::<AssetCreateUrlResult>(model, "an artifact preview", value);
                if let Some(p) = model.panel.artifacts.preview_url.as_mut() {
                    p.loading = false;
                    match asset {
                        Some(asset) if !asset.relative_url.contains("missing") => {
                            p.expires_at = asset
                                .relative_url
                                .starts_with("/api/assets/diagram-svg/")
                                .then(|| asset.expires_at.as_i64())
                                .flatten();
                            p.url = Some(asset.relative_url);
                            p.error = None;
                        }
                        _ => {
                            p.url = None;
                        }
                    }
                }
            }
            vec![]
        }
        Route::ReadFile { path, request } => {
            if model
                .panel
                .files
                .preview
                .as_ref()
                .is_some_and(|p| p.request == request)
            {
                model.panel.files.preview = Some(
                    match read::<ProjectReadFileResult>(model, "a file", value) {
                        Some(file) => Preview {
                            spans: if file.image_url.is_some() {
                                vec![]
                            } else {
                                crate::highlight::highlight(
                                    &file.contents,
                                    &crate::highlight::language_for_path(&path),
                                )
                            },
                            path,
                            request,
                            text: file.contents,
                            image_url: file.image_url,
                            truncated: file.truncated,
                            error: (file.exists == Some(false))
                                .then(|| "The file does not exist.".into()),
                            loading: false,
                            byte_length: file.byte_length,
                            lfs: file.lfs,
                            fetching: false,
                            fetch_error: None,
                        },
                        None => Preview {
                            path,
                            request,
                            error: Some("This app can't read the server's answer.".into()),
                            ..Default::default()
                        },
                    },
                );
            }
            vec![]
        }
        Route::GitFileDiff { cwd, path, request } => {
            if *cwd != model.panel.git.cwd {
                return vec![];
            }
            let source = read::<ReviewDiffPreviewResult>(model, "a file's diff", value)
                .and_then(|preview| preview.sources.into_iter().next());
            let (file, truncated, error) = match source {
                Some(source) => {
                    let file = crate::diff::parse_unified(&source.diff)
                        .into_iter()
                        .find(|file| file.path == *path);
                    let error = (file.is_none() && !source.truncated)
                        .then(|| "No change is available for this file.".to_owned());
                    (file, source.truncated, error)
                }
                None => (
                    None,
                    false,
                    Some("The server did not send this file's change.".to_owned()),
                ),
            };
            vec![update::git_file_diff_replied(
                model, &cwd, &path, &request, file, truncated, error,
            )]
        }
        // The object is on the server now (or its state changed): read the file again.
        Route::FetchLfs { path, request } => {
            if model
                .panel
                .files
                .preview
                .as_ref()
                .is_some_and(|p| p.request == request && p.path == path)
            {
                return vec![update::update(crate::app::Event::OpenFile { path }, model)];
            }
            vec![]
        }
        Route::Diff { source, of }
            if source == model.panel.diff.source && of == update::diff_owner(model, &source) =>
        {
            // A thread's own diffs are one patch; a checkout's come by source.
            let (patch, truncated) = if source == "thread" || source.starts_with("turn:") {
                (
                    read::<ThreadTurnDiff>(model, "a diff", value)
                        .map(|diff| diff.diff)
                        .unwrap_or_default(),
                    false,
                )
            } else {
                let first = read::<ReviewDiffPreviewResult>(model, "a diff", value)
                    .and_then(|preview| preview.sources.into_iter().next());
                first
                    .map(|source| (source.diff, source.truncated))
                    .unwrap_or_default()
            };
            let d = &mut model.panel.diff;
            d.loading = false;
            d.loaded = true;
            d.set_patch(&patch);
            d.truncated = truncated;
            vec![]
        }
        Route::ListRefs(cwd) => {
            if model.composer.branches_cwd == cwd {
                let refs = read::<VcsListRefsResult>(model, "the branches", value)
                    .map(|listed| listed.refs)
                    .unwrap_or_default();
                model.composer.worktrees = refs
                    .iter()
                    .filter(|r| r.is_remote != Some(true))
                    .filter_map(|r| Some((r.name.clone(), r.worktree_path.clone()?)))
                    .collect();
                model.composer.branches = refs
                    .into_iter()
                    .filter(|r| r.is_remote != Some(true))
                    .map(|r| r.name)
                    .collect();
            }
            vec![]
        }
        Route::UploadUrl(local_id) => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct UploadUrl {
                attachment_id: String,
                relative_url: String,
            }
            let Some(upload) = read::<UploadUrl>(model, "where to upload an image", value) else {
                attachments_lost(model);
                return vec![];
            };
            let server_url = model.server_url.clone();
            let token = model.token.clone();
            let Some(image) = model
                .composer
                .attachments
                .iter_mut()
                .find(|a| a.local_id == local_id && a.uploading)
            else {
                return vec![];
            };
            image.upload_id = Some(upload.attachment_id.clone());
            let mut request =
                crux_http::command::Http::post(format!("{server_url}{}", upload.relative_url))
                    .header("Content-Type", image.mime_type.as_str())
                    .body_bytes(&image.bytes);
            if let Some(token) = token {
                request = request.header("Authorization", format!("Bearer {token}").as_str());
            }
            let attachment_id = upload.attachment_id;
            vec![
                request
                    .build()
                    .then_send(move |res| crate::app::Event::AttachmentUploaded {
                        local_id,
                        attachment_id,
                        res,
                    }),
            ]
        }
        Route::Settings => {
            model.settings_before = None;
            // The settings as they are now; an answer without them leaves what is shown.
            if value.is_object()
                && let Some(settings) =
                    read::<ServerSettings>(model, "the server's settings", value)
            {
                model.set_settings(Some(settings));
            }
            vec![]
        }
        Route::Keybindings => {
            let result =
                read::<ServerUpsertKeybindingResult>(model, "the keyboard shortcuts", value);
            model.keybindings = result
                .map(|result| listed(model, "a keyboard shortcut", result.keybindings))
                .unwrap_or_default();
            vec![]
        }
        Route::Diagnostics => {
            model.pages.diagnostics =
                read::<ServerProcessDiagnosticsResult>(model, "the server's processes", value);
            vec![]
        }
        Route::HostResources => {
            model.pages.host =
                read::<HostResourcesSnapshot>(model, "the server's resources", value);
            vec![]
        }
        Route::IssueTrackers => {
            if let Some(trackers) = read(model, "issue tracker connections", value) {
                model.pages.issue_trackers = trackers;
            }
            vec![]
        }
        Route::IssueTrackerMutation => vec![crate::issues::load_trackers(model)],
        Route::PreparePullRequest(id, generate) => {
            let prepared = serde_json::from_value(value).map_err(|err| err.to_string());
            crate::pull_request_sheet::reply(model, &id, generate, prepared)
        }
        Route::Issues(..)
        | Route::IssueDetail(_)
        | Route::IssueBrowserResolve(_)
        | Route::OlderIssueComments(_)
        | Route::IssuePickerList(..)
        | Route::IssueResolve(_) => {
            let answer = issue_answer(&route, value);
            crate::issues::reply(model, route, answer)
        }
        Route::PullRequests(revision) if revision == model.pages.prs_revision => {
            let list = serde_json::from_value::<PullRequestListResult>(value);
            let p = &mut model.pages;
            p.prs_loading = false;
            match list {
                Ok(list) => {
                    p.prs = list.entries;
                    p.prs_truncated = list.truncated;
                    p.prs_project_errors = list
                        .errors
                        .into_iter()
                        .map(|e| format!("{} · {}", e.project_title, e.message))
                        .collect();
                    p.prs_viewers = list
                        .viewers
                        .into_iter()
                        .map(|(host, login)| format!("{host} · @{login}"))
                        .collect();
                    p.prs_notice = if list.providers.is_empty() {
                        Some("No repositories supported by this view. Check the project remote in Integrations.".into())
                    } else {
                        list.providers
                            .into_iter()
                            .filter(|provider| !provider.configured)
                            .find_map(|provider| provider.detail)
                    };
                    let need_stats: Vec<_> = p
                        .prs
                        .iter()
                        .filter(|e| e.additions == 0 && e.deletions == 0)
                        .take(30)
                        .cloned()
                        .collect();
                    if !need_stats.is_empty() {
                        return vec![update::call(
                            model,
                            crate::requests::pull_requests_list_stats(&need_stats),
                            Route::PullRequestListStats(revision),
                        )];
                    }
                }
                Err(error) => p.prs_error = Some(error.to_string()),
            }
            vec![]
        }
        Route::PullRequestListStats(revision) if revision == model.pages.prs_revision => {
            if let Ok(stats) =
                serde_json::from_value::<domovoi_model::typed::PullRequestListStats>(value)
            {
                for stat in stats.stats {
                    if let Some(entry) = model.pages.prs.iter_mut().find(|e| {
                        e.project_id == stat.project_id
                            && e.repository == stat.repository
                            && e.number == stat.number
                    }) {
                        entry.additions = stat.additions;
                        entry.deletions = stat.deletions;
                    }
                }
            }
            vec![]
        }
        Route::PullRequestDetail(key, revision) if current_pr(model, &key, revision) => {
            match serde_json::from_value(value) {
                Ok(detail) => {
                    model.pages.pr_detail = Some(detail);
                    model.pages.pr_summary = None;
                }
                Err(error) => model.pages.pr_detail_error = Some(error.to_string()),
            }
            vec![]
        }
        Route::PullRequestConversation(key, revision) if current_pr(model, &key, revision) => {
            match serde_json::from_value(value) {
                Ok(activity) => model.pages.pr_conversation = Some(activity),
                Err(error) => model.pages.pr_conversation_error = Some(error.to_string()),
            }
            vec![]
        }
        Route::PullRequestLinkedThreads(key, revision) if current_pr(model, &key, revision) => {
            model.pages.pr_linked_threads =
                serde_json::from_value::<domovoi_model::typed::PullRequestLinkedThreads>(value)
                    .map(|result| result.threads)
                    .unwrap_or_default();
            vec![]
        }
        Route::PullRequestFiles(key, revision) if current_pr(model, &key, revision) => {
            model.pages.pr_files_loading = false;
            match serde_json::from_value::<ChangedPullRequestFiles>(value) {
                Ok(result) => {
                    let files = result
                        .files
                        .into_iter()
                        .map(|file| {
                            let mut diff = file
                                .patch
                                .filter(|patch| patch.lines().any(|line| line.starts_with("@@ ")))
                                .and_then(|patch| {
                                    crate::diff::parse_unified(&format!(
                                        "--- a/file\n+++ b/file\n{patch}"
                                    ))
                                    .into_iter()
                                    .next()
                                })
                                .unwrap_or_default();
                            diff.path = file.path;
                            diff.old_path = file.old_path;
                            diff.change = file.change.as_str().into();
                            diff
                        })
                        .collect();
                    model.pages.pr_files = Some((files, result.truncated));
                }
                Err(error) => model.pages.pr_files_error = Some(error.to_string()),
            }
            vec![]
        }
        Route::PullRequestFilesViewed(key, revision) if current_pr(model, &key, revision) => {
            if let Ok(viewed) =
                serde_json::from_value::<domovoi_model::typed::PullRequestFilesViewed>(value)
            {
                model.pages.pr_files_viewed = viewed
                    .files
                    .into_iter()
                    .filter(|f| f.state.eq_ignore_ascii_case("viewed"))
                    .map(|f| f.path)
                    .collect();
            }
            vec![]
        }
        Route::PullRequestBreakdown(key, revision) if current_pr(model, &key, revision) => {
            if let Ok(breakdown) = serde_json::from_value::<
                Option<domovoi_model::typed::PullRequestChangeBreakdown>,
            >(value)
            {
                model.pages.pr_breakdown = breakdown;
            }
            vec![]
        }
        Route::PullRequestGuide(key, revision) if current_pr(model, &key, revision) => {
            model.pages.pr_guide_loading = false;
            match serde_json::from_value::<domovoi_model::typed::PullRequestReviewGuideResult>(
                value,
            ) {
                Ok(guide) => {
                    model.pages.pr_guide_error = None;
                    model.pages.pr_guide = Some(guide);
                }
                Err(error) => model.pages.pr_guide_error = Some(error.to_string()),
            }
            vec![]
        }
        Route::PullRequestResolveLink(thread_id) => {
            let resolved = serde_json::from_value(value).map_err(|err| err.to_string());
            vec![crate::pull_request_sheet::resolve_link_reply(
                model, &thread_id, resolved,
            )]
        }
        Route::ProjectIntegration(project_id, revision)
            if revision == model.pages.integration_revision =>
        {
            let status: crate::view::ProjectIntegrationView = serde_json::from_value(value)
                .unwrap_or_else(|error| crate::view::ProjectIntegrationView {
                    project_id,
                    status: "failed".into(),
                    message: error.to_string(),
                    ..Default::default()
                });
            let refresh_prs = status.status == "connected"
                && model
                    .pages
                    .prs_project
                    .as_ref()
                    .is_some_and(|project| project.is_empty() || project == &status.project_id);
            model.pages.integration = Some(status);
            if refresh_prs {
                vec![update::update(crate::app::Event::LoadPullRequests, model)]
            } else {
                vec![]
            }
        }
        Route::PullRequestAction { key, done } => {
            model.pages.pr_busy = None;
            model.pages.pr_submission = Some((key.clone(), None));
            if model.pages.pr_selected.as_ref() == Some(&key) {
                model.pages.pr_summary = serde_json::from_value(value).ok();
            }
            model.toast("info", done);
            let list = update::update(crate::app::Event::LoadPullRequests, model);
            let detail = if model.pages.pr_selected.as_ref() == Some(&key) {
                update::update(crate::app::Event::SelectPullRequest { key }, model)
            } else {
                Command::done()
            };
            vec![list, detail]
        }
        Route::PullRequestThread(key) => {
            model.pages.pr_busy = None;
            let entry = update::resolve_pr_entry(model, &key);
            let project = entry
                .as_ref()
                .map(|entry| entry.project_id.as_str().to_owned());
            let number = entry
                .as_ref()
                .map_or_else(|| "null".to_owned(), |entry| entry.number.to_string());
            let pending_link = entry.map(|entry| crate::model::PendingPrLink {
                host: entry.host,
                repository: entry.repository,
                number: entry.number,
                url: entry.url,
            });
            let cmd = update::start_new_thread(model, project);
            if let Some(prepared) = read::<GitPreparePullRequestThreadResult>(
                model,
                "the pull request's worktree",
                value,
            ) && let Some(path) = prepared.worktree_path.filter(|path| !path.is_empty())
            {
                let label = format!("PR #{number} · {}", prepared.branch);
                model.composer.existing_worktree = Some((path, prepared.branch, label));
                model.composer.pending_pr_link = pending_link;
            }
            vec![cmd]
        }
        Route::PrReview(key) if model.pages.pr_selected.as_deref() == Some(key.as_str()) => {
            let res =
                read::<domovoi_model::typed::PrReviewResult>(model, "an AI code review", value);
            if let Some(res) = res {
                model.pages.pr_review_busy = res
                    .run
                    .as_ref()
                    .is_some_and(|r| matches!(r.status.as_str(), "queued" | "running"));
                model.pages.pr_review = Some(res);
            }
            vec![]
        }
        Route::PrReviewAction { key, done } => {
            if model.pages.pr_selected.as_ref() == Some(&key) {
                model.pages.pr_review_busy = false;
            }
            if !done.is_empty() {
                model.toast("info", done);
            }
            if model.pages.pr_selected.as_deref() == Some(key.as_str())
                && let Some(e) = model.pages.pr_entry.clone()
            {
                return vec![update::reload_pr_review(model, &e, key)];
            }
            vec![]
        }
        Route::FailoverStatus => {
            model.pages.failover_status =
                read::<domovoi_model::typed::FailoverStatusResult>(model, "failover status", value);
            vec![]
        }
        Route::ProjectIndex(pid) => {
            if let Some(status) = read::<domovoi_model::typed::ProjectIndexStatus>(
                model,
                "a project codebase index",
                value,
            ) {
                model.pages.project_indexes.insert(pid, status);
            }
            vec![]
        }
        Route::ScheduledRuns(task) => {
            let runs = read::<ScheduledRuns>(model, "a scheduled task's runs", value)
                .map(|list| list.runs)
                .unwrap_or_default();
            match task {
                None => model.pages.scheduled_latest_runs = runs,
                Some(task)
                    if model
                        .pages
                        .scheduled_runs
                        .as_ref()
                        .is_some_and(|(id, _)| *id == task) =>
                {
                    model.pages.scheduled_runs = Some((task, runs))
                }
                Some(_) => {}
            }
            vec![]
        }
        Route::ThreadPermissionsForgotten => {
            #[derive(serde::Deserialize)]
            struct Forgotten {
                forgotten: usize,
            }
            let n =
                read::<Forgotten>(model, "the forgotten tools", value).map_or(0, |f| f.forgotten);
            model.toast(
                "success",
                match n {
                    0 => "This thread had no allowed tools to forget.".to_owned(),
                    1 => "Forgot 1 allowed tool: its agent asks again from its next start."
                        .to_owned(),
                    n => format!(
                        "Forgot {n} allowed tools: its agent asks again from its next start."
                    ),
                },
            );
            vec![]
        }
        // The card goes once the item says how it ended.
        Route::SecretAnswer { item_id, saved } => {
            model.secrets_answering.remove(&item_id);
            if saved {
                model.toast("success", "Secret saved. The agent can use it now.");
            }
            vec![]
        }
        Route::ScheduledRunNow(task) => vec![update::call(
            model,
            crate::requests::scheduled_tasks_list_runs(Some(&task), Some(1)),
            Route::ScheduledRunStarted(task),
        )],
        Route::ScheduledRunStarted(task) => {
            let run = read::<ScheduledRuns>(model, "a scheduled task's run", value)
                .and_then(|list| list.runs.into_iter().next());
            let title = model
                .pages
                .scheduled
                .iter()
                .find(|t| t.id.as_str() == task)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            match run {
                Some(run) if run.error.is_some() => model.toast(
                    "error",
                    format!("{title}: {}", run.error.unwrap_or_default()),
                ),
                Some(crate::model::ScheduledRun {
                    thread_id: Some(thread),
                    ..
                }) => {
                    model.toast_with_action(
                        "success",
                        format!("Started “{title}”."),
                        "Open Thread",
                        &format!("open:{thread}"),
                    );
                }
                // A server without run history: no thread to offer.
                _ => model.toast("success", format!("Started “{title}”.")),
            }
            vec![]
        }
        Route::WebhookDeliveries(task) => {
            #[derive(serde::Deserialize)]
            struct Listed {
                deliveries: Vec<crate::model::WebhookDelivery>,
            }
            if let Some(list) = read::<Listed>(model, "the webhook deliveries", value)
                && model
                    .pages
                    .webhook_deliveries
                    .as_ref()
                    .is_some_and(|(id, _)| *id == task)
            {
                model.pages.webhook_deliveries = Some((task, list.deliveries));
            }
            vec![]
        }
        Route::Usage => {
            model.pages.usage_loading = false;
            model.pages.usage_error = None;
            let usage = read::<UsageSummary>(model, "the usage summary", value);
            // Rows of a kind this build does not know are not in the totals.
            for _ in usage
                .iter()
                .flat_map(|usage| usage.buckets.left_out())
                .filter(|sent| !sent.is_null())
            {
                model.left_out(
                    "a row of the usage summary",
                    &"an element of a kind this version does not know",
                );
            }
            model.pages.usage = usage;
            vec![]
        }
        Route::UsageLimits => {
            model.pages.usage_limits_refreshing = false;
            vec![]
        }
        Route::GitAction(id) => {
            commit_draft::action_ended(model, &id, Ended::Uncommitted, None);
            vec![]
        }
        Route::CommitMessage(id) => {
            let written = read(model, "the written commit message", value)
                .ok_or_else(|| "This app can't read the server's answer.".to_owned());
            commit_draft::generated(model, &id, written);
            vec![]
        }
        Route::Archived => {
            model.archived = read::<ArchivedShellSnapshot>(model, "the archived threads", value)
                .map(|snapshot| snapshot.threads)
                .unwrap_or_default();
            vec![]
        }
        Route::Command(label) => {
            match label.as_str() {
                "Storage cleanup" | "Reclaim space" => {
                    model.pages.storage_busy = false;
                    model.toast("success", format!("{label} finished."));
                }
                "Pull" => {
                    model.panel.git.busy = false;
                    let up_to_date = read::<VcsPullResult>(model, "the pull's result", value)
                        .is_some_and(|pulled| pulled.status == VcsPullStatus::SkippedUpToDate);
                    model.toast(
                        "success",
                        if up_to_date {
                            "Already up to date."
                        } else {
                            "Pulled."
                        },
                    );
                }
                "Make project" => model.toast("success", "The thread's folder is now a project."),
                "Create task" => model.toast("success", "Scheduled task created."),
                "Create worktree" | "Remove worktree" => {
                    model.toast(
                        "success",
                        if label == "Create worktree" {
                            "Worktree created."
                        } else {
                            "Worktree removed."
                        },
                    );
                    let cwd = model.panel.git.cwd.clone();
                    if !cwd.is_empty() {
                        return vec![update::call(
                            model,
                            crate::requests::vcs_list_refs(&cwd),
                            Route::ListRefs(cwd),
                        )];
                    }
                }
                "Save file" => model.toast("success", "Saved."),
                "Save plan" => {
                    let path = value
                        .get("relativePath")
                        .and_then(Value::as_str)
                        .unwrap_or("the workspace")
                        .to_owned();
                    model.toast("success", format!("Plan saved to {path}."));
                }
                _ => {}
            }
            vec![]
        }
        _ => vec![],
    }
}

/// What a `SecretRequestError` (which has no message) says, by its reason.
fn secret_failure(cause: &Value) -> Option<&'static str> {
    let error = &cause.as_array()?.first()?["error"];
    if error["_tag"] != "SecretRequestError" {
        return None;
    }
    Some(match error["reason"].as_str()? {
        "not_found" => "the request is gone.",
        "already_answered" => "it was already answered.",
        "agent_stopped" => "the agent stopped waiting for it.",
        "store_failed" | "record_failed" => "the server could not store it. Try again.",
        _ => "the server could not take the answer.",
    })
}

/// One folder of an import finished (or failed): the next one, or the summary.
fn import_step_done(model: &mut Model) -> Cmd {
    model.sessions.done += 1;
    if !model.sessions.importing() {
        let s = &model.sessions;
        let sessions = s.imported_sessions;
        let folders = s.total;
        let failures = s.failures.clone();
        let summary = match (sessions, folders) {
            (0, _) => "No sessions to import.".to_owned(),
            (1, 1) => "Imported 1 session.".to_owned(),
            (n, 1) => format!("Imported {n} sessions."),
            (n, f) => format!("Imported {n} sessions from {f} folders."),
        };
        if failures.is_empty() {
            model.toast("success", summary);
        } else {
            model.toast(
                "error",
                format!("{summary} Not imported: {}", failures.join("; ")),
            );
        }
        // The picker shows what is imported now.
        model.sessions.scanning = true;
        return update::call(
            model,
            crate::requests::agent_sessions_scan(),
            Route::AgentScan,
        );
    }
    update::import_next(model)
}

fn exit_failed(model: &mut Model, route: Route, cause: &Value) -> Vec<Cmd> {
    let message = failure_message(cause);
    if crate::services::owns(&route) {
        crate::services::failed(model, &route, message);
        return vec![];
    }
    if crate::agent_tools::owns(&route) {
        return crate::agent_tools::failed(model, &route, message);
    }
    match &route {
        Route::HostTerminalCatalog => {
            return vec![crate::host_terminals::catalog_failed(model, message)];
        }
        Route::HostTerminal(id) => {
            return vec![crate::host_terminals::stream_failed(model, id)];
        }
        Route::Terminal {
            thread_id,
            terminal_id,
        } => {
            // A reconnect's existing-only attach on an older server (the
            // method is newer than it is): attach the way clients always did.
            if message.contains("domovoi.terminals.attach") && message.contains("Unknown") {
                return vec![update::reattach_terminal_legacy(
                    model,
                    thread_id.as_str(),
                    terminal_id,
                )];
            }
            // The terminal is gone, or its thread is read-only: the tab
            // stays, showing its last screen as ended.
            update::session_ended(model, thread_id.as_str(), terminal_id);
            return vec![];
        }
        Route::HostTerminalResize {
            terminal_id,
            rows,
            cols,
        } => {
            return vec![crate::host_terminals::resize_done(
                model,
                terminal_id,
                *rows,
                *cols,
                false,
            )];
        }
        Route::ClaudeCodeOpened(_) => {
            model.panel.opening_claude_code = false;
            model.toast("error", message);
            return vec![];
        }
        Route::HostTerminalCreated | Route::HostTerminalReopened => {
            model.toast("error", format!("Terminal: {message}"));
            return vec![];
        }
        Route::ThreadMoved(thread) => {
            let thread = thread.clone();
            return vec![crate::thread_move::answered(model, &thread, Err(message))];
        }
        Route::HandoffOptions { .. }
        | Route::HandoffCloned { .. }
        | Route::HandoffStarted(_)
        | Route::HandoffEnabled(_)
        | Route::HandoffLinked(_) => {
            return vec![crate::handoff::answered(model, &route, Err(message))];
        }
        Route::SecretAnswer { item_id, .. } => {
            model.secrets_answering.remove(item_id);
            model.toast(
                "error",
                format!("Secret: {}", secret_failure(cause).unwrap_or(&message)),
            );
            return vec![];
        }
        Route::AgentScan => {
            model.sessions.scanning = false;
            model.sessions.error = Some(message);
            return vec![];
        }
        Route::PromptSuggestion(thread_id) => {
            if model.composer.prompt_suggestion_thread.as_deref() == Some(thread_id.as_str()) {
                model.composer.prompt_suggestion = None;
            }
            return vec![];
        }
        Route::OpenCodeAgents(_) => return vec![],
        Route::OpenCodeContext { thread_id, request } => {
            crate::opencode::context_answered(model, thread_id, *request, Err(message));
            return vec![];
        }
        Route::ThreadFamily(thread_id) => {
            crate::subagents::family_failed(model, thread_id);
            return vec![];
        }
        Route::NativeChildWork(thread_id) => {
            crate::subagents::native_child_work_failed(model, thread_id);
            return vec![];
        }
        Route::ImportedCounted(instance) | Route::ImportedRemoved(instance) => {
            let imported = model
                .pages
                .provider_imported
                .entry(instance.clone())
                .or_default();
            imported.busy = false;
            imported.notice = message;
            return vec![];
        }
        Route::ImportProject { path, .. } | Route::ImportSessions(path) => {
            let name = crate::tools::file_name(path).to_owned();
            model.sessions.failures.push(format!("{name} ({message})"));
            return vec![import_step_done(model)];
        }
        Route::Browse(rev) => {
            if *rev == model.browser.revision {
                model.browser.loading = false;
                model.browser.error = Some(message);
            }
            return vec![];
        }
        Route::Launch(tid) => {
            let out = update::outbox_done(model, &route);
            model.composer.sending = false;
            // Sent again after a dropped connection, and the first one had
            // got as far as creating it: it is there to open.
            if message.contains("already exists") {
                return vec![update::opened_launched(model, tid)];
            }
            if let Some(out) = out {
                update::give_back(model, &out);
            }
            // Back to a new thread's page, where the text is given back.
            let back = update::launch_failed(model, tid);
            model.toast("error", format!("Start thread: {message}"));
            return vec![back];
        }
        Route::Send(id) => {
            if let Some(failed) = crate::side_chat::fork_failed(model, id, &message, true) {
                update::outbox_done(model, &route);
                return vec![failed];
            }
            if let Some(out) = update::outbox_done(model, &route) {
                update::give_back(model, &out);
                model.toast("error", format!("{}: {message}", out.label));
                return vec![];
            }
        }
        Route::Settings => {
            if let Some(before) = model.settings_before.take() {
                model.set_settings(before);
            }
        }
        Route::UploadUrl(_) => attachments_lost(model),
        Route::GitFileDiff { cwd, path, request } => {
            return vec![update::git_file_diff_replied(
                model,
                cwd,
                path,
                request,
                None,
                false,
                Some(message.clone()),
            )];
        }
        Route::ArtifactPresence {
            thread_id,
            generation,
        } => {
            crate::gallery::presence_failed(model, thread_id.as_str(), *generation);
            return vec![];
        }
        Route::Diff { source, of } => {
            if *source != model.panel.diff.source || *of != update::diff_owner(model, source) {
                return vec![];
            }
            model.panel.diff.loading = false;
            model.panel.diff.set_patch("");
            model.panel.diff.error = Some(message);
            return vec![];
        }
        Route::ReadArtifactFile(request) => {
            if model
                .panel
                .files
                .artifact_preview
                .as_ref()
                .is_some_and(|read| read.request == *request && read.current(model))
                && let Some(read) = model.panel.files.artifact_preview.as_mut()
            {
                read.preview.loading = false;
                read.preview.error = Some(message);
            }
            return vec![];
        }
        Route::ArtifactGallery {
            thread_id,
            generation,
            ..
        } => {
            return vec![crate::gallery::page_failed(
                model,
                thread_id,
                *generation,
                message,
            )];
        }
        Route::ArtifactGalleryVersion {
            thread_id,
            generation,
            artifact_id,
            version,
        } => {
            crate::gallery::version_failed(
                model,
                thread_id,
                *generation,
                artifact_id,
                *version,
                message,
            );
            return vec![];
        }
        Route::ReadPanelArtifactFile(request) => {
            if model
                .panel
                .artifacts
                .file_read
                .as_ref()
                .is_some_and(|read| read.request == *request && read.current(model))
                && let Some(read) = model.panel.artifacts.file_read.as_mut()
            {
                read.preview.loading = false;
                read.preview.error = Some(message);
            }
            return vec![];
        }
        Route::ArtifactPreviewUrl(request) => {
            if let Some(p) = model
                .panel
                .artifacts
                .preview_url
                .as_mut()
                .filter(|p| p.request == *request)
            {
                p.loading = false;
                p.error = Some(message);
            }
            return vec![];
        }
        Route::ReadFile { request, .. } => {
            if let Some(p) = model
                .panel
                .files
                .preview
                .as_mut()
                .filter(|p| &p.request == request)
            {
                p.loading = false;
                p.error = Some(message);
            }
            return vec![];
        }
        Route::FetchLfs { request, .. } => {
            if let Some(p) = model
                .panel
                .files
                .preview
                .as_mut()
                .filter(|p| &p.request == request)
            {
                p.fetching = false;
                p.fetch_error = Some(message);
            }
            return vec![];
        }
        Route::ListEntries(dir) => {
            model.panel.files.loading.remove(dir);
        }
        Route::PreparePullRequest(id, generate) => {
            return crate::pull_request_sheet::reply(model, id, *generate, Err(message));
        }
        Route::Issues(..)
        | Route::IssueDetail(_)
        | Route::IssueBrowserResolve(_)
        | Route::OlderIssueComments(_)
        | Route::IssuePickerList(..)
        | Route::IssueResolve(_) => {
            return crate::issues::reply(model, route, Err(message));
        }
        Route::PullRequests(revision) => {
            if *revision == model.pages.prs_revision {
                model.pages.prs_loading = false;
                model.pages.prs_error = Some(message);
            }
            return vec![];
        }
        Route::PullRequestDetail(key, revision) => {
            if current_pr(model, key, *revision) {
                model.pages.pr_detail_error = Some(message);
            }
            return vec![];
        }
        Route::PullRequestConversation(key, revision) => {
            if current_pr(model, key, *revision) {
                model.pages.pr_conversation_error = Some(message);
            }
            return vec![];
        }
        Route::PullRequestFiles(key, revision) => {
            if current_pr(model, key, *revision) {
                model.pages.pr_files_loading = false;
                model.pages.pr_files_error = Some(message);
            }
            return vec![];
        }
        Route::PullRequestGuide(key, revision) => {
            if current_pr(model, key, *revision) {
                model.pages.pr_guide_loading = false;
                model.pages.pr_guide_error = Some(message);
            }
            return vec![];
        }
        Route::PullRequestResolveLink(thread_id) => {
            return vec![crate::pull_request_sheet::resolve_link_reply(
                model,
                thread_id,
                Err(message),
            )];
        }
        Route::PullRequestListStats(_)
        | Route::PullRequestFilesViewed(..)
        | Route::PullRequestBreakdown(..)
        | Route::PullRequestsRefreshStream => {
            return vec![];
        }
        Route::PullRequestLinkedThreads(..) => return vec![],
        Route::ProjectIntegration(project_id, revision) => {
            if *revision == model.pages.integration_revision {
                model.pages.integration = Some(crate::view::ProjectIntegrationView {
                    project_id: project_id.clone(),
                    status: "failed".into(),
                    message,
                    ..Default::default()
                });
            }
            return vec![];
        }
        Route::ProjectIconChanged(id) => crate::project_icons::finish_save(model, id, Err(())),
        Route::ProjectIconAsset { .. } | Route::ProjectIconThumbnail { .. } => {
            crate::project_icons::image_reply(model, &route, None);
            return vec![];
        }
        Route::ProjectIconsBatch(request) => {
            crate::project_icons::batch_reply(model, &request, None);
            return vec![];
        }
        Route::ProjectIconFiles(request) => {
            crate::project_icons::files_reply(model, request, Err(message));
            return vec![];
        }
        Route::Diagram { key, request } => {
            crate::diagrams::reply(model, key, request, None);
            return vec![];
        }
        Route::Usage => {
            model.pages.usage_loading = false;
            model.pages.usage_error = Some(message);
            return vec![];
        }
        Route::UsageLimits => model.pages.usage_limits_refreshing = false,
        Route::Command(l) if l == "Pull" => model.panel.git.busy = false,
        Route::PaletteSearch(_) => {
            if let Some(p) = model.palette.as_mut() {
                p.searching = false;
            }
        }
        Route::Command(l) if l == "Storage cleanup" || l == "Reclaim space" => {
            model.pages.storage_busy = false
        }
        Route::GitAction(id) => {
            commit_draft::action_ended(model, id, Ended::Uncommitted, None);
            crate::pull_request_sheet::finish(model, id, Some(message.clone()));
        }
        Route::CommitMessage(id) => {
            // These errors say why in `detail`.
            let why = cause[0]["error"]["detail"].as_str().map(str::to_owned);
            commit_draft::generated(model, id, Err(why.unwrap_or(message)));
            return vec![];
        }
        Route::PullRequestAction { key, .. } => {
            model.pages.pr_busy = None;
            model.pages.pr_submission = Some((key.clone(), Some(message.clone())));
        }
        Route::PullRequestThread(_) => model.pages.pr_busy = None,
        Route::PrReviewAction { .. } => model.pages.pr_review_busy = false,
        Route::PrReview(_)
        | Route::PrReviewStream(_)
        | Route::FailoverStatus
        | Route::ProjectIndex(_) => return vec![],
        Route::SearchThreads(_) => model.search.searching = false,
        // Errors on these are already visible where they happen, or harmless.
        // A later snapshot or message asks again.
        Route::AssetUrl(id) => {
            model.asset_urls.remove(id);
            return vec![];
        }
        // Runs are Domovoi's own: a server without them answers nothing to show.
        Route::Mention(_)
        | Route::LinkedMachines(_)
        | Route::FileSearch(_)
        | Route::FindInThread(_)
        | Route::ListRefs(_)
        | Route::Archived
        | Route::ScheduledRuns(_) => return vec![],
        Route::ScheduledRunStarted(task) => {
            let title = model
                .pages
                .scheduled
                .iter()
                .find(|t| t.id.as_str() == task)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            model.toast("success", format!("Started “{title}”."));
            return vec![];
        }
        Route::Thread(tid)
            if model.thread_windowed
                && message == "Unknown request tag: orchestration.subscribeThreadWindow" =>
        {
            model.supports_thread_windows = false;
            model.supports_thread_handoffs = false;
            model.thread_windowed = false;
            model.thread_sequence = 0;
            model.history_before = None;
            model.invalidate_history_requests();
            return vec![update::subscribe_thread(model, tid.as_str())];
        }
        Route::Thread(tid) if crate::side_chat::is_open(model, tid.as_str()) => {
            return vec![crate::side_chat::stream_failed(model, &message)];
        }
        Route::Thread(_) => model.thread_loading = false,
        Route::ThreadItemDetail {
            thread_id,
            generation,
            ..
        } if model.selected_thread.as_deref() != Some(thread_id.as_str())
            || model.history_generation != *generation =>
        {
            return vec![];
        }
        Route::ThreadHistory {
            thread_id,
            generation,
            purpose,
        } => {
            if model.selected_thread.as_deref() != Some(thread_id.as_str())
                || model.history_generation != *generation
                || !purpose.applies(model)
            {
                return vec![];
            }
            if matches!(purpose, crate::rpc::HistoryPurpose::Earlier) {
                model.history_loading = false;
            }
        }
        _ => {}
    }
    let label = match &route {
        Route::Command(l) => l.clone(),
        Route::Launch(_) => "Start thread".into(),
        Route::Send(_) => "Send message".into(),
        Route::ProjectCreated => "Add project".into(),
        Route::ProjectIconChanged(_) => "Change project icon".into(),
        Route::UploadUrl(_) => "Attach images".into(),
        Route::PullRequestAction { .. } => "Pull request".into(),
        Route::PullRequestThread(_) => "Check out the pull request".into(),
        Route::Settings => "Save setting".into(),
        Route::ProviderAuth(_) => "Sign in".into(),
        Route::ProviderInstall(_) => "Install".into(),
        Route::ScheduledRunNow(_) => "Run task".into(),
        Route::ThreadPermissionsForgotten => "Forget allowed tools".into(),
        _ => "Request".into(),
    };
    model.toast("error", format!("{label}: {message}"));
    vec![]
}

/// Applies one reply. Renders nothing: the caller renders once for all the
/// replies a socket frame carried.
/// `scheduledTasks.listRuns`'s answer.
#[derive(serde::Deserialize)]
struct ScheduledRuns {
    runs: Vec<crate::model::ScheduledRun>,
}

pub fn handle(model: &mut Model, reply: Reply<'_>) -> Cmd {
    match reply {
        Reply::Chunk { id, route, values } => {
            model.changes.frame_is_wide();
            let cmds = values
                .into_iter()
                .flat_map(|v| chunk(model, &route, v))
                .collect();
            acknowledge(model, &id, cmds)
        }
        Reply::ThreadChunk {
            id,
            thread_id,
            values,
        } => {
            let cmds = values
                .into_iter()
                .flat_map(|v| thread_chunk(model, thread_id.as_str(), &v))
                .collect();
            acknowledge(model, &id, cmds)
        }
        Reply::Exit {
            route:
                Route::TerminalResize {
                    thread_id,
                    terminal_id,
                    rows,
                    cols,
                },
            ok,
            ..
        } => update::terminal_resize_finished(
            model,
            thread_id.to_string(),
            &terminal_id,
            (rows, cols),
            ok,
        ),
        Reply::Exit {
            route:
                Route::HostTerminalResize {
                    terminal_id,
                    rows,
                    cols,
                },
            ok,
            ..
        } => crate::host_terminals::resize_done(model, &terminal_id, rows, cols, ok),
        Reply::Exit { route, ok, value } => {
            model.changes.frame_is_wide();
            let cmds = if ok {
                exit_ok(model, route, value)
            } else {
                exit_failed(model, route, &value)
            };
            Command::all(cmds)
        }
        Reply::Defect(d) => {
            model.changes.frame_is_wide();
            model.toast("error", d.as_str().unwrap_or("Server error").to_owned());
            Command::done()
        }
    }
}

fn acknowledge(model: &Model, id: &str, mut cmds: Vec<Cmd>) -> Cmd {
    if model.connection == Connection::Connected {
        cmds.push(send(RpcClient::ack(id)));
    }
    Command::all(cmds)
}

/// What a server answers over HTTP, read where it arrives.
pub mod http {
    use crate::model::Model;
    use domovoi_model::typed::RequestRejection;
    use serde::Deserialize;
    use serde::de::{DeserializeOwned, IgnoredAny};
    use serde_json::Value;

    pub type HttpResult = crux_http::Result<crux_http::Response<Vec<u8>>>;

    /// The body of an answer: the JSON it is, or `null` when it is none.
    pub struct Body(Value);

    impl Body {
        fn of(bytes: Option<&[u8]>) -> Self {
            Self(
                bytes
                    .and_then(|bytes| serde_json::from_slice(bytes).ok())
                    .unwrap_or(Value::Null),
            )
        }

        /// The body as the record `T`, if it is one.
        pub fn read<T: DeserializeOwned>(&self) -> Option<T> {
            T::deserialize(&self.0).ok()
        }
    }

    /// An HTTP exchange's outcome: crux_http reports 4xx/5xx as errors.
    pub enum Answer {
        Ok(Body),
        Rejected(u16, Body),
        Unreachable(String),
    }

    pub fn answer(res: HttpResult) -> Answer {
        match res {
            Ok(r) if r.status().is_success() => Answer::Ok(Body::of(r.body().map(Vec::as_slice))),
            Ok(r) => Answer::Rejected(r.status().as_u16(), Body::of(r.body().map(Vec::as_slice))),
            Err(e) => match e.code() {
                Some(code) => Answer::Rejected(code, Body::of(e.body())),
                None => Answer::Unreachable(e.to_string()),
            },
        }
    }

    /// What the server says of a request it refused: its error's message or
    /// reason, or else the status it answered with.
    pub fn rejection_message(code: u16, body: &Body) -> String {
        /// An error body that is none of the API's tagged errors.
        #[derive(Deserialize)]
        struct Untagged {
            message: Option<String>,
            reason: Option<String>,
        }
        let said = match RequestRejection::deserialize(&body.0) {
            Ok(rejection) => rejection
                .message()
                .or(rejection.reason())
                .map(str::to_owned),
            Err(_) => Untagged::deserialize(&body.0)
                .ok()
                .and_then(|said| said.message.or(said.reason)),
        };
        said.unwrap_or_else(|| format!("The server answered {code}."))
    }

    /// What a server says when it was reached under a name it does not
    /// answer to, or from a page of another origin (`HostNotAllowedError`):
    /// its own advice on the flag to start it with.
    pub fn host_not_allowed(body: &Body) -> Option<String> {
        match RequestRejection::deserialize(&body.0) {
            Ok(RequestRejection::HostNotAllowed(rejection)) => Some(rejection.message),
            _ => None,
        }
    }

    /// The body of an answer, read as the record `T`; one that does not fit
    /// is left out, counted as `what`.
    pub fn read<T: DeserializeOwned>(
        model: &mut Model,
        what: &'static str,
        body: Body,
    ) -> Option<T> {
        super::read(model, what, body.0)
    }

    /// Whether a refusal's body is the server's own error (a tagged error of
    /// its API, or an OAuth error) and not a proxy's or a captive portal's.
    pub fn is_servers_own(body: &Body) -> bool {
        #[derive(Deserialize)]
        struct Tagged {
            #[serde(rename = "_tag")]
            _tag: IgnoredAny,
        }
        #[derive(Deserialize)]
        struct OAuthError {
            #[serde(rename = "error")]
            _error: String,
        }
        Tagged::deserialize(&body.0).is_ok() || OAuthError::deserialize(&body.0).is_ok()
    }
}

/// An issues call's answer, as the record its route asks for.
fn issue_answer(route: &Route, value: Value) -> Result<crate::issues::Answer, String> {
    use crate::issues::Answer;
    let read = match route {
        Route::Issues(..) | Route::IssuePickerList(..) => {
            serde_json::from_value(value).map(Answer::List)
        }
        Route::IssueBrowserResolve(_) | Route::IssueResolve(_) => {
            serde_json::from_value(value).map(|resolved| Answer::Resolve(Box::new(resolved)))
        }
        Route::OlderIssueComments(_) => serde_json::from_value(value).map(Answer::Comments),
        _ => serde_json::from_value(value).map(|detail| Answer::Detail(Box::new(detail))),
    };
    read.map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread shell as a server lists one (the first of the sample
    /// archived snapshot), with `given` over it.
    fn shell(given: Value) -> ThreadShell {
        let sample: Value = serde_json::from_str(include_str!("../../../crates/domovoi-model/tests/samples/orchestration.getArchivedShellSnapshot.json")).expect("the sample");
        let mut shell = sample["threads"][0].clone();
        for (key, value) in given.as_object().expect("fields").clone() {
            shell[key.as_str()] = value;
        }
        serde_json::from_value(shell).expect("the shell fits the schema")
    }

    #[test]
    fn shell_statuses() {
        let idle = json!({ "pendingRuntimeRequest": null, "activeRunId": null, "activityRunStatus": null });
        let with = |given: Value| {
            let mut fields = idle.clone();
            fields
                .as_object_mut()
                .expect("fields")
                .extend(given.as_object().expect("fields").clone());
            shell_status(&shell(fields)).as_str()
        };
        let pending =
            json!({ "id": "r", "kind": "command", "createdAt": "2026-01-01T00:00:00.000Z" });
        assert_eq!(
            with(json!({ "pendingRuntimeRequest": pending, "status": "running" })),
            "approval"
        );
        assert_eq!(
            with(json!({ "activeRunId": "r", "status": "running" })),
            "working"
        );
        assert_eq!(with(json!({ "status": "failed" })), "failed");
        assert_eq!(with(json!({ "status": "completed" })), "completed");
        assert_eq!(with(json!({ "status": "idle" })), "idle");
    }
}

fn current_pr(model: &Model, key: &str, revision: u32) -> bool {
    model.pages.pr_selected.as_deref() == Some(key) && model.pages.pr_detail_revision == revision
}

#[derive(serde::Deserialize)]
struct ChangedPullRequestFiles {
    files: Vec<ChangedPullRequestFile>,
    truncated: bool,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangedPullRequestFile {
    path: String,
    old_path: Option<String>,
    change: String,
    patch: Option<String>,
}
