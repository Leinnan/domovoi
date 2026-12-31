//! Event handling: user intents become RPCs, orchestration commands and
//! state changes. Server replies are handled in `replies.rs`.
//!
//! A command is the record the server decodes (`domovoi_model::typed::Command`),
//! built here field by field; every other request is made by a function of
//! `requests.rs` from what it is about. Nothing here writes JSON.

use crate::Effect;
use crate::app::{Event, iso_from_millis};
use crate::model::{
    Attachment, Connection, Launching, LinkedMachines, Mention, MentionPick, Model, ModelEditKey,
    ModelOptionEdit, Outgoing, Palette, UsedModelEdits, UsedProjectModel,
};
use crate::model_prefs::{self, Section};
use crate::requests::{
    self, DiffSource, EditedScheduledTask, FindStep, NewScheduledTask, ProjectChange, Request,
    SettingsPatch,
};
use crate::rpc::Route;
use crate::settings::{self, Typed};
use crate::socket::{SocketEvent, SocketOperation};
use crate::terminal::{self, Session};
use crate::view::ModelOption;
use crux_core::{Command, render::render};
use domovoi_model::typed::command::{
    ByUser, CheckpointRollback, MessageDispatch, QueueResume, QueuedMessagePromoteToSteer,
    QueuedRunCancel, QueuedRunEdit, QueuedRunReorder, RuntimeRequestRespond, SubagentStop,
    ThreadArchive, ThreadDelete, ThreadFork, ThreadInteractionModeSet, ThreadMarkUnread,
    ThreadMergeBack, ThreadMetadataUpdate, ThreadModelSelectionSet, ThreadPin,
    ThreadPullRequestLink, ThreadRuntimeModeSet, ThreadSettle, ThreadSnooze, ThreadStop,
    ThreadUnarchive, ThreadUnpin, ThreadUnsettle, ThreadUnsnooze, ThreadUserInputDismiss,
    ThreadVisit,
};
use domovoi_model::typed::{
    self, ActivityRunStatus, Actor, ChatAttachment, CommandId, CreationSource, DispatchMode,
    ForkSourcePoint, ImageAttachment, InitialMessage, InteractionMode, IntervalSchedule,
    LastUsedModelSelection, MessageRole, ModelSelection, OptionSelection, OptionValue, ProjectId,
    ProviderInstanceId, ProviderOptionDescriptor, PullRequestLinkSource, PullRequestListEntry,
    PullRequestMergeMethod, PullRequestMergeability, PullRequestState, RunId, RuntimeMode,
    RuntimeRequestKind, ScheduledTaskSchedule, ServerProviderModel, ServerProviderState,
    SourcePlanRef, ThreadId, ThreadLaunchInput, ThreadShell, Timestamp, TurnItem,
    WorkspaceStrategy,
};

mod panel_data;
pub use panel_data::*;
mod terminals;
pub use terminals::*;
mod model_choice;
pub use model_choice::*;
mod mentions;
pub use mentions::*;
mod sending;
pub use sending::*;
mod pr_review;
pub(crate) use pr_review::*;

mod composer;
mod connection;
mod navigation;
mod palette;
mod panel;
mod pull_requests;
mod search;
mod settings_page;
mod thread;

pub type Cmd = Command<Effect, Event>;

pub(crate) fn redraw() -> Cmd {
    render()
}

pub fn send(text: String) -> Cmd {
    Command::notify_shell(SocketOperation::Send { text }).into()
}

pub fn call(model: &mut Model, request: Request, route: Route) -> Cmd {
    if model.connection != Connection::Connected {
        // Something the user did: say it didn't go, rather than nothing.
        if let Route::Command(label) | Route::GitAction(label) = &route
            && label != "Terminal"
        {
            model.toast(
                "error",
                format!("{label}: not connected to the server. Try again once it's back."),
            );
            return render();
        }
        return Command::done();
    }
    let (_, frame) = model
        .rpc
        .request(request.method(), request.payload(), route);
    send(frame)
}

/// Opens a subscription unless one with the same route is open.
pub fn subscribe(model: &mut Model, request: Request, route: Route) -> Cmd {
    if model.rpc.has(&route) {
        return Command::done();
    }
    call(model, request, route)
}

pub fn unsubscribe(model: &mut Model, route: &Route) -> Cmd {
    match model.rpc.id_of(route) {
        Some(id) if model.connection == Connection::Connected => send(model.rpc.interrupt(&id)),
        Some(id) => {
            model.rpc.interrupt(&id);
            Command::done()
        }
        None => Command::done(),
    }
}

/// Asks for the URLs of images in the open thread.
pub fn request_asset_urls(model: &mut Model) -> Cmd {
    if model.connection != Connection::Connected {
        return Command::done();
    }
    let Some(thread) = model.thread.as_ref() else {
        return Command::done();
    };
    let shown_messages: std::collections::HashSet<_> = if model.thread_windowed {
        thread
            .turn_items
            .iter()
            .filter_map(domovoi_model::typed::TurnItem::message_id)
            .collect()
    } else {
        Default::default()
    };
    let images: Vec<&ImageAttachment> = thread
        .messages
        .iter()
        .filter(|message| !model.thread_windowed || shown_messages.contains(&message.id))
        .flat_map(|m| &m.attachments)
        .filter_map(|a| match a {
            ChatAttachment::Image(image) => Some(image),
            _ => None,
        })
        .collect();
    // Images the agent's steps looked at or made.
    let thread_id = thread.record.id.as_str().to_owned();
    let cwd = model.thread_cwd(&thread_id).unwrap_or_default();
    let mut wanted: std::collections::HashSet<String> =
        images.iter().map(|image| image.id.clone()).collect();
    let mut shown = vec![];
    for item in thread.visible_turn_item_refs() {
        if *item.status() == domovoi_model::typed::TurnItemStatus::Running {
            continue;
        }
        for source in crate::tools::image_sources(item, &cwd) {
            let key = source.key(item.id().as_str());
            if wanted.insert(key.clone()) && !model.asset_urls.contains_key(&key) {
                shown.push((key, source, item.id().as_str().to_owned()));
            }
        }
    }
    model.asset_urls.retain(|key, _| wanted.contains(key));
    model
        .asset_url_expiries
        .retain(|key, _| wanted.contains(key));
    model.asset_details.retain(|key, _| wanted.contains(key));
    model.rpc.retain_asset_requests(|key| wanted.contains(key));
    let images: Vec<_> = images
        .into_iter()
        .filter(|image| !model.asset_urls.contains_key(&image.id))
        .cloned()
        .collect();
    let mut cmds = vec![];
    for image in images {
        model.asset_urls.insert(image.id.clone(), String::new());
        cmds.push(call(
            model,
            requests::assets_create_url(&image),
            Route::AssetUrl(image.id),
        ));
    }
    for (key, source, item_id) in shown {
        model.asset_urls.insert(key.clone(), String::new());
        cmds.push(call(
            model,
            requests::assets_create_url_for(&source, &thread_id, &item_id),
            Route::AssetUrl(key),
        ));
    }
    Command::all(cmds)
}

/// Adds `text` to the end of the draft kept under `key`, on its own paragraph.
pub fn append_to_draft(model: &mut Model, key: &str, text: String) {
    let draft = model.composer.drafts.entry(key.to_owned()).or_default();
    let trimmed = draft.trim_end().to_owned();
    *draft = if trimmed.is_empty() {
        text
    } else {
        format!("{trimmed}\n\n{text}")
    };
    model.composer.draft_revision += 1;
    model.drafts_dirty = true;
}

pub fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn now_iso(model: &Model) -> String {
    iso_from_millis(model.now_ms)
}

/// The id of a command made now.
pub(crate) fn command_id() -> CommandId {
    CommandId::from(uuid())
}

/// Now, as commands carry it.
pub(crate) fn now(model: &Model) -> Timestamp {
    Timestamp::from(now_iso(model))
}

/// An orchestration command. It waits in the outbox until the server
/// answers, and goes again after a dropped connection (the server answers a
/// repeated command id from its receipt, so nothing happens twice).
pub(crate) fn dispatch(model: &mut Model, command: impl Into<typed::Command>, label: &str) -> Cmd {
    let command = command.into();
    // Marking a thread visited isn't worth queueing.
    if label == "Open thread" {
        let request = requests::orchestration_dispatch_command(command);
        return if model.connection == Connection::Connected {
            call(model, request, Route::Command(label.into()))
        } else {
            Command::done()
        };
    }
    let out = Outgoing {
        route: Route::Send(command.command_id().as_str().to_owned()),
        model_edits: match &command {
            typed::Command::MessageDispatch(c)
                if model.selected_thread.as_deref() == Some(c.thread_id.as_str()) =>
            {
                c.model_selection.as_ref().and_then(|selection| {
                    used_model_edits(model, selection.instance_id.as_str(), &selection.model)
                })
            }
            _ => None,
        },
        request: requests::orchestration_dispatch_command(command),
        message_id: None,
        label: label.into(),
        draft_key: String::new(),
        text: String::new(),
        sent_ms: model.now_ms,
        project_model: None,
    };
    send_outgoing(model, out)
}

/// The user's answer to what an agent asked: a decision on an approval, or
/// with `answers` what was chosen or typed for each question, by its id.
fn respond(
    thread_id: &str,
    request_id: &str,
    decision: &str,
    answers: Option<Vec<(String, Vec<String>)>>,
) -> RuntimeRequestRespond {
    RuntimeRequestRespond {
        command_id: command_id(),
        thread_id: thread_id.into(),
        request_id: request_id.into(),
        decision: Some(decision.into()),
        feedback: None,
        answers: answers.map(requests::answers),
        attachments_by_question_id: None,
    }
}

/// The socket is gone with every open request: nothing answers them now,
/// so whatever waits on one stops waiting (sends in the outbox go again).
pub fn requests_lost(model: &mut Model) {
    model.invalidate_history_requests();
    model.rpc.reset();
    model.asset_urls.retain(|_, url| !url.is_empty());
    model.socket_lost_flags();
    crate::gallery::disconnected(model);
}

/// The socket's URL. `pack` asks for large frames deflated
/// (`domovoi_rpc::packed`), and `ack=window` negotiates windowed stream acks.
fn ws_url(server_url: &str, ticket: &str, pack: bool) -> String {
    let base = server_url.trim_end_matches('/');
    let ws = base
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    let pack = if pack { "&pack=1" } else { "" };
    format!(
        "{ws}/ws?protocol={}{pack}&wsTicket={ticket}&ack=window",
        domovoi_model::PROTOCOL_VERSION
    )
}

/// Opens the RPC socket with a one-time ticket.
pub fn open_socket(model: &mut Model, ticket: &str) -> Cmd {
    model.rpc.reset();
    // A server on this machine is read from memory: packing would cost both
    // ends time and save nothing. Every other is across a network.
    let across_a_network = model
        .active_environment()
        .is_some_and(crate::model::Environment::is_remote)
        || crate::environments::loopback_port(&model.server_url).is_none();
    let url = ws_url(&model.server_url, ticket, across_a_network);
    let attempt = model.attempt;
    Command::stream_from_shell(SocketOperation::Open { url })
        .then_send(move |event| Event::Socket { attempt, event })
}

pub fn subscribe_thread(model: &mut Model, thread_id: &str) -> Cmd {
    let route = Route::Thread(thread_id.into());
    if model.rpc.has(&route) {
        return crate::prompt_suggestions::ensure(model);
    }
    // Already showing it (a reconnect, or opened again from the recent ones):
    // only what happened since, with what is shown left on screen meanwhile.
    // The cursor is resumed only into the thread it is the cursor of.
    let showing = model.held_thread(thread_id).is_some() && model.thread_sequence > 0;
    model.thread_loading = !showing;
    if !showing {
        let needs_full_history = model.surface != "mobile"
            && model.panel.open
            && model.panel.tab == "artifacts"
            && model.panel.artifacts.gallery.unsupported
            && !model.defer_artifact_history;
        model.thread_windowed =
            model.supports_thread_windows && !model.thread_force_full && !needs_full_history;
    }
    let after = showing.then_some(model.thread_sequence);
    let request = if model.thread_windowed {
        requests::orchestration_subscribe_thread_window(&thread_id.into(), after)
    } else {
        requests::orchestration_subscribe_thread(&thread_id.into(), after)
    };
    let cmd = call(model, request, route);
    if model.selected_thread.as_deref() == Some(thread_id) {
        let cmd = if model.defer_artifact_presence {
            cmd
        } else {
            cmd.and(crate::gallery::ensure_presence(model))
        };
        cmd.and(crate::prompt_suggestions::ensure(model))
    } else {
        cmd
    }
}

pub fn load_earlier(model: &mut Model) -> Cmd {
    if model.history_loading || model.connection != Connection::Connected {
        return Command::done();
    }
    let (Some(thread), Some(before)) = (
        model.selected_thread.clone(),
        model.history_before.as_deref(),
    ) else {
        return Command::done();
    };
    let request = requests::orchestration_get_thread_history(&thread.as_str().into(), before);
    model.history_loading = true;
    call(
        model,
        request,
        Route::ThreadHistory {
            thread_id: thread.into(),
            generation: model.history_generation,
            purpose: crate::rpc::HistoryPurpose::Earlier,
        },
    )
    .and(render())
}

/// Temporarily restores the full projection for actions that need rows across the whole transcript.
pub fn load_full_transcript(model: &mut Model) -> Cmd {
    if model.connection != Connection::Connected || model.surface == "mobile" {
        return Command::done();
    }
    let Some(tid) = model
        .selected_thread
        .clone()
        .filter(|_| model.history_before.is_some())
    else {
        return Command::done();
    };
    let route = Route::Thread(tid.clone().into());
    let stop = unsubscribe(model, &route);
    model.invalidate_history_requests();
    model.thread_windowed = false;
    model.thread_force_full = true;
    model.thread_sequence = 0;
    model.history_before = None;
    stop.and(call(
        model,
        requests::orchestration_subscribe_thread(&tid.as_str().into(), None),
        route,
    ))
}

pub fn reveal_history_match(model: &mut Model, entry_id: &str) -> Cmd {
    load_history_around(
        model,
        entry_id,
        crate::rpc::HistoryPurpose::Find(model.find.revision),
    )
}

fn load_history_around(
    model: &mut Model,
    entry_id: &str,
    purpose: crate::rpc::HistoryPurpose,
) -> Cmd {
    let Some(thread) = model
        .selected_thread
        .as_ref()
        .filter(|_| model.history_before.is_some())
    else {
        return Command::done();
    };
    let thread_id = ThreadId::from(thread.as_str());
    let request = requests::orchestration_get_thread_history_around(&thread_id, entry_id);
    let deduplicate = matches!(purpose, crate::rpc::HistoryPurpose::Reveal(_));
    let route = Route::ThreadHistory {
        thread_id,
        generation: model.history_generation,
        purpose,
    };
    if deduplicate && model.rpc.has(&route) {
        Command::done()
    } else {
        call(model, request, route)
    }
}

fn unsubscribe_threads(model: &mut Model, keep: Option<&str>) -> Cmd {
    let side = model.side_chat.as_ref().and_then(|s| s.thread_id.clone());
    let inspected = model.task_inspector.as_ref().map(|i| i.thread_id.clone());
    let open: Vec<Route> = model
        .rpc_routes()
        .into_iter()
        .filter(|route| match route {
            // The side chat's and task inspector's streams are their own.
            Route::Thread(thread)
                if side.as_deref() == Some(thread.as_str())
                    || inspected.as_deref() == Some(thread.as_str()) =>
            {
                false
            }
            Route::Thread(thread)
            | Route::ThreadHistory {
                thread_id: thread, ..
            }
            | Route::ThreadItemDetail {
                thread_id: thread, ..
            } => Some(thread.as_str()) != keep,
            Route::FindInThread(_) => model.thread_windowed,
            _ => false,
        })
        .collect();
    Command::all(
        open.iter()
            .map(|r| unsubscribe(model, r))
            .collect::<Vec<_>>(),
    )
}

impl Model {
    pub fn rpc_routes(&self) -> Vec<Route> {
        self.rpc.routes()
    }
}

pub fn start_new_thread(model: &mut Model, project_id: Option<String>) -> Cmd {
    start_new_thread_with_probe(model, project_id, true)
}

pub(crate) fn start_new_thread_with_probe(
    model: &mut Model,
    project_id: Option<String>,
    probe_issues: bool,
) -> Cmd {
    model.composer.existing_worktree = None;
    model.composer.issue_picker = None;
    let mut cmds = vec![
        crate::side_chat::leave_for(model, None),
        crate::task_inspector::leave_for(model, None),
        unsubscribe_threads(model, None),
        detach_terminals(model),
    ];
    if let Some(p) = project_id {
        model.selected_project = Some(p);
    }
    if model.selected_project.is_none() {
        model.selected_project = crate::sidebar::first_project(model);
    }
    model.route = "new-thread".into();
    model.open_thread(None);
    model.composer.attachments.clear();
    model.composer.draft_revision += 1;
    cmds.push(refresh_context(model));
    cmds.push(settle_panel_tab(model));
    cmds.push(crate::prompt_suggestions::ensure(model));
    if probe_issues {
        cmds.push(crate::issues::ensure_availability_probe(model));
    }
    Command::all(cmds).and(render())
}

/// Sends a settings patch after making its change to the local copy with
/// `apply` (shown at once, confirmed by the server's answer, undone if it
/// refuses).
pub(crate) fn settings_change(
    model: &mut Model,
    patch: Request,
    apply: impl FnOnce(&mut Model),
) -> Cmd {
    if model.connection != Connection::Connected {
        model.toast(
            "error",
            "Not connected to the server, so the setting wasn't changed.",
        );
        return render();
    }
    if model.settings_before.is_none() {
        model.settings_before = Some(model.settings.clone());
    }
    apply(model);
    call(model, patch, Route::Settings).and(render())
}

/// `plans/<slug>.md` from a plan's first heading or line.
pub fn plan_file_name(markdown: &str) -> String {
    let first = markdown
        .lines()
        .map(|l| l.trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("plan");
    let mut slug = String::new();
    for c in first.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    format!("plans/{}.md", if slug.is_empty() { "plan" } else { slug })
}

pub fn update(event: Event, model: &mut Model) -> Cmd {
    match event {
        // A link or a tap while saved servers load waits for them.
        Event::ConnectRemote { .. }
        | Event::OpenLink { .. }
        | Event::OpenNotification { .. }
        | Event::RespondFromNotification { .. }
        | Event::AnswerFromNotification { .. }
        | Event::RespondToThread { .. }
        | Event::StopThread { .. }
        | Event::BackgroundAction { .. }
            if model.launching =>
        {
            model.deferred.push(event);
            Command::done()
        }
        event @ (Event::Launch { .. }
        | Event::EnvironmentsLoaded { .. }
        | Event::ActiveEnvironmentLoaded { .. }
        | Event::DraftsLoaded { .. }
        | Event::CacheLoaded { .. }
        | Event::ThreadCacheLoaded { .. }
        | Event::FlushOfflineCache { .. }
        | Event::TokenLoaded { .. }
        | Event::Stored { .. }
        | Event::Connect { .. }
        | Event::ConnectRemote { .. }
        | Event::OpenLink { .. }
        | Event::AnswerLinkRequest { .. }
        | Event::ConnectLocalServer { .. }
        | Event::LocalAutoLoaded { .. }
        | Event::LocalServer { .. }
        | Event::LocalRequested { .. }
        | Event::LocalSignedIn { .. }
        | Event::ForgetTokenLoaded { .. }
        | Event::ForgottenSignedOut { .. }
        | Event::SelectEnvironment { .. }
        | Event::ForgetEnvironment { .. }
        | Event::SignedOut { .. }
        | Event::RenameEnvironment { .. }
        | Event::SetCompanion { .. }
        | Event::ResetCompanion { .. }
        | Event::MoveEnvironment { .. }
        | Event::TokenIssued { .. }
        | Event::FallbackTokenLoaded { .. }
        | Event::TicketIssued { .. }
        | Event::Tunnel { .. }
        | Event::Socket { .. }
        | Event::AppendToDraft { .. }
        | Event::EditMessage { .. }
        | Event::ReloadThread { .. }
        | Event::LoadEarlier { .. }
        | Event::CopyChangedLines { .. }
        | Event::LoadArtifactGallery { .. }
        | Event::LoadMoreArtifacts { .. }
        | Event::RevealItem { .. }
        | Event::Copied { .. }
        | Event::ExpandItem { .. }
        | Event::CancelSend { .. }
        | Event::Reconnect { .. }
        | Event::Resync { .. }
        | Event::RetryTimer { .. }
        | Event::NetworkStatus { .. }
        | Event::Suspend { .. }
        | Event::Resume { .. }
        | Event::NetworkChanged { .. }
        | Event::PushToken { .. }
        | Event::PushEndpoint { .. }
        | Event::ActivityToken { .. }
        | Event::ActivityStartToken { .. }
        | Event::SyncPushPreferences { .. }
        | Event::FleetActivityToken { .. }
        | Event::FleetStartToken { .. }
        | Event::BackgroundAction { .. }
        | Event::BackgroundActionTokenLoaded { .. }
        | Event::BackgroundActionReplied { .. }
        | Event::PushPrefsSynced { .. }
        | Event::ThreadHandoff { .. }
        | Event::ThreadMove { .. }
        | Event::AgentTools { .. }
        | Event::SaveToolServer { .. }
        | Event::ThreadTools { .. }
        | Event::OpenNotification { .. }
        | Event::RespondFromNotification { .. }
        | Event::RespondToThread { .. }
        | Event::StopThread { .. }
        | Event::AnswerFromNotification { .. }
        | Event::PushRegistered { .. }
        | Event::LoadRemoteAccess { .. }
        | Event::SetRemoteAccess { .. }
        | Event::CreatePairingLink { .. }
        | Event::RevokeClient { .. }
        | Event::RemoteAccessLoaded { .. }
        | Event::PairingLinkCreated { .. }
        | Event::ClientRevoked { .. }
        | Event::Disconnect { .. }
        | Event::Tick { .. }
        | Event::AppFocus { .. }
        | Event::DismissToast { .. }
        | Event::ShowNotice { .. }
        | Event::ToastAction { .. }
        | Event::Notified { .. }) => connection::handle(event, model),
        event @ (Event::SelectThread { .. }
        | Event::SelectThreadForPresentation { .. }
        | Event::ThreadTranscriptPresented { .. }
        | Event::NewThread { .. }
        | Event::ShowRoute { .. }
        | Event::ToggleProject { .. }
        | Event::SetSidebarGrouping { .. }
        | Event::ToggleSection { .. }
        | Event::ShowAllInSection { .. }
        | Event::SidebarLayoutLoaded { .. }
        | Event::SideThreadOpenTargetLoaded { .. }
        | Event::DismissedTasksLoaded { .. }
        | Event::SetNotificationPreference { .. }
        | Event::HideMachineWarning { .. }
        | Event::MuteThread { .. }
        | Event::NotificationPrefsLoaded { .. }
        | Event::ShowAllThreads { .. }
        | Event::RenameThread { .. }
        | Event::PlanForLimitReset { .. }
        | Event::CancelLimitPlan { .. }
        | Event::PinThread { .. }
        | Event::SettleThread { .. }
        | Event::SnoozeThread { .. }
        | Event::MarkThreadUnread { .. }
        | Event::SetUnreadOnly { .. }
        | Event::ArchiveThread { .. }
        | Event::DeleteThread { .. }
        | Event::AddProject { .. }
        | Event::CreateProject { .. }
        | Event::LoadProjectIcon { .. }
        | Event::LoadDiagram { .. }
        | Event::SearchProjectIconFiles { .. }
        | Event::LoadProjectIconThumbnail { .. }
        | Event::CloseProjectIconFiles { .. }
        | Event::SetProjectIconFile { .. }
        | Event::SetProjectIcon { .. }
        | Event::RenameProject { .. }
        | Event::RemoveProject { .. }
        | Event::SetProjectHidden { .. }
        | Event::SetProjectsHidden { .. }
        | Event::SetProjectPinned { .. }
        | Event::SetShowHiddenProjects { .. }
        | Event::OpenScratch { .. }
        | Event::PromoteScratchThread { .. }
        | Event::ScanAgentSessions { .. }
        | Event::ImportAgentSessions { .. }
        | Event::BrowseFolders { .. }
        | Event::ProjectClone { .. }) => navigation::handle(event, model),
        event @ (Event::SetSearch { .. }
        | Event::CommitSearch
        | Event::AcceptSearchSuggestion { .. }
        | Event::RemoveSearchChip { .. }
        | Event::ToggleSearchChipNegated { .. }
        | Event::ClearSearch
        | Event::SetSearchFocus { .. }
        | Event::RestoreSearchDefault
        | Event::ShowAllSearchResults
        | Event::RunRecentSearch { .. }
        | Event::SetSearchSort { .. }
        | Event::SaveSearch { .. }
        | Event::RunSavedSearch { .. }
        | Event::DeleteSavedSearch { .. }
        | Event::DeleteRecentSearch { .. }
        | Event::ClearRecentSearches
        | Event::SavedSearchesLoaded { .. }
        | Event::RecentsLoaded { .. }
        | Event::CreateTag { .. }
        | Event::UpdateTag { .. }
        | Event::DeleteTag { .. }
        | Event::MergeTags { .. }
        | Event::SetThreadTag { .. }
        | Event::SetProjectTag { .. }
        | Event::SetTagPalette { .. }
        | Event::SetDefaultThreadQuery { .. }) => search::handle(event, model),
        event @ (Event::Respond { .. }
        | Event::RespondUserInput { .. }
        | Event::DismissUserInput { .. }
        | Event::AnswerSecret { .. }
        | Event::DeclineSecret { .. }
        | Event::Interrupt { .. }
        | Event::Steer { .. }
        | Event::CancelQueued { .. }
        | Event::EditQueued { .. }
        | Event::SteerQueued { .. }
        | Event::MoveQueued { .. }
        | Event::ResumeQueue { .. }
        | Event::ContinueInClaudeCode { .. }
        | Event::ForkThread { .. }
        | Event::ForkFromItem { .. }
        | Event::AskInSideChat { .. }
        | Event::OpenSideChat { .. }
        | Event::CloseSideChat { .. }
        | Event::DeleteSideChat { .. }
        | Event::SetSideChatDraft { .. }
        | Event::ClearSideChatQuote { .. }
        | Event::SendSideChat { .. }
        | Event::StopSideChat { .. }
        | Event::SetSideChatInteractionMode { .. }
        | Event::AddSideChatToChat { .. }
        | Event::LoadEarlierSideChat { .. }
        | Event::MergeBack { .. }
        | Event::StopDelegate { .. }
        | Event::StopAllDelegates { .. }
        | Event::LoadThreadFamily { .. }
        | Event::LoadNativeChildWork { .. }
        | Event::QuoteSubagentResult { .. }
        | Event::SetSideThreadOpenTarget { .. }
        | Event::RespondChildRequest { .. }
        | Event::StopSubagent { .. }
        | Event::OpenTasksPanel
        | Event::InspectBackgroundTask { .. }
        | Event::CloseTaskInspector
        | Event::SetTaskInspectorDraft { .. }
        | Event::SendTaskInspectorMessage
        | Event::StopBackgroundTask { .. }
        | Event::ClearFinishedBackgroundTasks
        | Event::RestoreDismissedBackgroundTasks
        | Event::ImplementPlan { .. }
        | Event::SavePlan { .. }
        | Event::Compact { .. }
        | Event::InspectOpenCodeContext { .. }
        | Event::CloseOpenCodeContext { .. }
        | Event::RegenerateTitle { .. }
        | Event::Revert { .. }
        | Event::ForgetThreadPermissions { .. }
        | Event::SetThreadRuntimeMode { .. }
        | Event::SetRuntimeMode { .. }
        | Event::SetInteractionMode { .. }
        | Event::FindInThread { .. }
        | Event::FindNext { .. }
        | Event::CloseFind { .. }) => thread::handle(event, model),
        event @ (Event::SetDraft { .. }
        | Event::SelectModel { .. }
        | Event::SelectModelService { .. }
        | Event::SetModelQuery { .. }
        | Event::SetShowHiddenModels { .. }
        | Event::SetModelFavorite { .. }
        | Event::SetModelHidden { .. }
        | Event::SetModelGroupHidden { .. }
        | Event::MoveModel { .. }
        | Event::ResetModelOrder { .. }
        | Event::MoveModelGroup { .. }
        | Event::ResetModelGroupOrder { .. }
        | Event::MoveFavoriteModel { .. }
        | Event::SetModelsSettingsQuery { .. }
        | Event::SelectEffort { .. }
        | Event::SetModelOption { .. }
        | Event::SetWorkspaceMode { .. }
        | Event::SetBaseBranch { .. }
        | Event::SetExistingWorktree { .. }
        | Event::NewThreadInWorktree { .. }
        | Event::MoveThreadToWorktree { .. }
        | Event::SwitchToDetectedWorkspace { .. }
        | Event::DismissDetectedWorkspace { .. }
        | Event::AddAttachment { .. }
        | Event::AttachmentUploaded { .. }
        | Event::RemoveAttachment { .. }
        | Event::MoveMention { .. }
        | Event::PickSlashCommand { .. }
        | Event::PickSkill { .. }
        | Event::AcceptPromptSuggestion { .. }
        | Event::DismissPromptSuggestion { .. }
        | Event::RecallPrompt { .. }
        | Event::StashDraft { .. }
        | Event::RestoreStash { .. }
        | Event::DropStash { .. }
        | Event::ForceStop { .. }
        | Event::DismissMention { .. }
        | Event::PickMention { .. }
        | Event::Send { .. }
        | Event::Retry { .. }) => composer::handle(event, model),
        event @ (Event::TogglePanel { .. }
        | Event::ShowPanel { .. }
        | Event::SelectFilesMode { .. }
        | Event::ClosePanel { .. }
        | Event::SelectDiffSource { .. }
        | Event::RefreshDiff
        | Event::SetDiffFileExpanded { .. }
        | Event::SetAllDiffFilesExpanded { .. }
        | Event::ReloadDiffFile { .. }
        | Event::ToggleDiffIgnoreWhitespace
        | Event::SetDiffFilter { .. }
        | Event::ExpandDiffFileContext { .. }
        | Event::NewTerminal { .. }
        | Event::TerminalSplitsLoaded { .. }
        | Event::SetTerminalSplit { .. }
        | Event::ResizeTerminalSplit { .. }
        | Event::ReopenTerminal { .. }
        | Event::RenameTerminal { .. }
        | Event::OpenTerminalOnEnvironment { .. }
        | Event::OpenTerminalAttention { .. }
        | Event::SetTerminalWatch { .. }
        | Event::SelectTerminal { .. }
        | Event::CloseTerminal { .. }
        | Event::TerminalScroll { .. }
        | Event::TerminalKey { .. }
        | Event::ClearTerminal { .. }
        | Event::TerminalPaste { .. }
        | Event::TerminalResize { .. }
        | Event::TerminalPaneResize { .. }
        | Event::OpenHostTerminals { .. }
        | Event::CloseHostTerminals { .. }
        | Event::WorkspaceSelect { .. }
        | Event::WorkspaceTakeControl { .. }
        | Event::WorkspaceWatch { .. }
        | Event::WorkspaceDetach { .. }
        | Event::WorkspaceNewTerminal { .. }
        | Event::WorkspaceDraft { .. }
        | Event::WorkspaceStop { .. }
        | Event::WorkspaceRemove { .. }
        | Event::WorkspaceReopenFresh { .. }
        | Event::WorkspaceRename { .. }
        | Event::WorkspaceOpenThreadTerminal { .. }
        | Event::WorkspaceKey { .. }
        | Event::WorkspacePaste { .. }
        | Event::WorkspaceScroll { .. }
        | Event::WorkspaceResize { .. }
        | Event::ToggleDirectory { .. }
        | Event::OpenArtifactFile { .. }
        | Event::CloseArtifactFile { .. }
        | Event::OpenArtifact { .. }
        | Event::OpenArtifactWorkspacePath { .. }
        | Event::SelectArtifactVersion { .. }
        | Event::SetArtifactViewMode { .. }
        | Event::CloseArtifact { .. }
        | Event::RefreshArtifactPreview { .. }
        | Event::AskAboutArtifact { .. }
        | Event::SaveFile { .. }
        | Event::OpenFile { .. }
        | Event::FetchLfsObject { .. }
        | Event::SetFileQuery { .. }
        | Event::RefreshFiles
        | Event::CollapseAllDirectories
        | Event::SetShowIgnoredFiles { .. }
        | Event::CreateWorktree { .. }
        | Event::RemoveWorktree { .. }
        | Event::RunScript { .. }
        | Event::RefreshGit { .. }
        | Event::SetGitFileExpanded { .. }
        | Event::ReloadGitFileDiff { .. }
        | Event::GitAction { .. }
        | Event::SetCommitSubject { .. }
        | Event::SetCommitDescription { .. }
        | Event::GenerateCommitMessage { .. }
        | Event::ConfirmCommitGeneration { .. }
        | Event::GitPull { .. }
        | Event::SwitchBranch { .. }
        | Event::CreateBranch { .. }) => panel::handle(event, model),
        event @ (Event::OpenPalette { .. }
        | Event::ClosePalette { .. }
        | Event::SetPaletteQuery { .. }
        | Event::SetPaletteMode { .. }
        | Event::MovePalette { .. }
        | Event::RunPaletteItem { .. }) => palette::handle(event, model),
        event @ (Event::LoadSettings { .. }
        | Event::LoadModelServices { .. }
        | Event::DetectLocalModelServices
        | Event::StartDetectedServiceDraft { .. }
        | Event::StartServiceDraft { .. }
        | Event::EditServiceDraft { .. }
        | Event::SetServiceDraftModels { .. }
        | Event::AddDiscoveredServiceModels { .. }
        | Event::CancelServiceDraft { .. }
        | Event::SaveServiceDraft { .. }
        | Event::TestServiceDraft { .. }
        | Event::DiscoverServiceModels { .. }
        | Event::TestModelService { .. }
        | Event::SetDefaultModelService { .. }
        | Event::RefreshServiceBalance { .. }
        | Event::RefreshServiceUsage { .. }
        | Event::RemoveModelService { .. }
        | Event::SetSettingBool { .. }
        | Event::SetSettingText { .. }
        | Event::RefreshProviders { .. }
        | Event::StartProviderSignIn { .. }
        | Event::OpenProviderSignInTerminal { .. }
        | Event::SignOutProvider { .. }
        | Event::CompleteProviderSignIn { .. }
        | Event::CancelProviderSignIn { .. }
        | Event::InstallProvider { .. }
        | Event::CancelProviderInstall { .. }
        | Event::RemoveProviderInstall { .. }
        | Event::SaveProviderInstance { .. }
        | Event::RemoveProviderInstance { .. }
        | Event::SetProviderEnabled { .. }
        | Event::SetProviderSessionImport { .. }
        | Event::CountImportedSessions { .. }
        | Event::DismissImportedSessions { .. }
        | Event::RemoveImportedSessions { .. }
        | Event::RunStorageCleanup { .. }
        | Event::ReclaimDatabase { .. }
        | Event::SetScheduledEnabled { .. }
        | Event::RunScheduledNow { .. }
        | Event::DeleteScheduled { .. }
        | Event::CreateScheduled { .. }
        | Event::Bots { .. }
        | Event::SaveScheduled { .. }
        | Event::TrustFolder { .. }
        | Event::RotateWebhookToken { .. }
        | Event::LoadScheduledRuns { .. }
        | Event::LoadWebhookDeliveries { .. }
        | Event::LoadWebhookDelivery { .. }
        | Event::RemoveKeybinding { .. }) => settings_page::handle(event, model),
        event @ (Event::ConnectIssueTracker { .. }
        | Event::BindProjectIssueTracker { .. }
        | Event::LoadIssues { .. }
        | Event::SetIssueFilter { .. }
        | Event::LoadMoreIssues { .. }
        | Event::SelectIssue { .. }
        | Event::StartIssueThread { .. }
        | Event::OpenIssuePicker { .. }
        | Event::SearchIssues { .. }
        | Event::LoadOlderIssueComments { .. }
        | Event::NewIssue { .. }
        | Event::CreateIssue { .. }
        | Event::CommentOnIssue { .. }
        | Event::SetIssueState { .. }
        | Event::SetIssuePickerQuery { .. }
        | Event::SearchIssuePicker { .. }
        | Event::LoadMoreIssuePicker { .. }
        | Event::SelectIssuePickerResult { .. }
        | Event::ConfirmOutsideIssue { .. }
        | Event::CloseIssuePicker { .. }
        | Event::DetachIssue { .. }
        | Event::SetAssignIssueToMe { .. }
        | Event::PreparePullRequest { .. }
        | Event::GeneratePullRequestDraft { .. }
        | Event::SetPullRequestSheetField { .. }
        | Event::TogglePullRequestFile { .. }
        | Event::CreatePullRequest { .. }
        | Event::ClosePullRequestSheet { .. }
        | Event::HandReviewCommentsToAgent { .. }
        | Event::WatchPullRequest { .. }
        | Event::LinkPullRequest { .. }
        | Event::UnlinkPullRequest { .. }
        | Event::FilterPullRequests { .. }
        | Event::CheckProjectIntegration { .. }
        | Event::LoadPullRequests { .. }
        | Event::InspectPullRequest { .. }
        | Event::PullRequestAction { .. }
        | Event::ReviewPullRequest { .. }
        | Event::CommentOnPullRequest { .. }
        | Event::ReplyToPullRequestThread { .. }
        | Event::SetPullRequestThreadResolved { .. }
        | Event::SetPullRequestFileViewed { .. }
        | Event::GeneratePullRequestGuide { .. }
        | Event::StartPullRequestThread { .. }
        | Event::LoadPullRequestFiles { .. }
        | Event::SelectPullRequest { .. }
        | Event::StartPrReview { .. }
        | Event::CancelPrReview { .. }
        | Event::TogglePrFinding { .. }
        | Event::SetAllPrFindingsSelected { .. }
        | Event::PublishPrReview { .. }
        | Event::ReindexProject { .. }
        | Event::SaveFailoverPool { .. }
        | Event::LoadUsage { .. }
        | Event::FilterUsageProvider { .. }
        | Event::LoadLimits
        | Event::RefreshLimits
        | Event::SetTimeZone { .. }) => pull_requests::handle(event, model),
    }
}

#[cfg(test)]
mod tests;

/// The schedule an editor's fields describe; `None` when they say too little.
/// A webhook schedule from the editor, with what the stored task `id` has:
/// the editor shows none of a webhook's settings, so a save that sent them
/// empty would turn off its signature check and its delivery age.
pub fn kept_webhook(
    schedule: ScheduledTaskSchedule,
    id: &str,
    stored: &[domovoi_model::typed::ScheduledTask],
) -> ScheduledTaskSchedule {
    if !matches!(schedule, ScheduledTaskSchedule::Webhook(_)) || id.is_empty() {
        return schedule;
    }
    stored
        .iter()
        .find(|t| t.id.as_str() == id)
        .and_then(|t| match &t.schedule {
            ScheduledTaskSchedule::Webhook(kept) => {
                Some(ScheduledTaskSchedule::Webhook(kept.clone()))
            }
            _ => None,
        })
        .unwrap_or(schedule)
}

fn edited_zone(task: &crate::app::ScheduledTaskEdit) -> Option<String> {
    Some(task.time_zone.trim().to_owned()).filter(|z| !z.is_empty())
}

pub fn edited_schedule(task: &crate::app::ScheduledTaskEdit) -> Option<ScheduledTaskSchedule> {
    use domovoi_model::typed::{FixedTimeSchedule, OnceSchedule, WebhookSchedule};
    match task.schedule_kind.as_str() {
        "interval" | "" => Some(ScheduledTaskSchedule::Interval(IntervalSchedule {
            every_ms: u64::from(task.interval_minutes.max(1)) * 60_000,
        })),
        "fixed_time" => {
            let (h, m) = task.time_of_day.split_once(':')?;
            let ok = |s: &str, max: u8| {
                s.parse::<u8>().is_ok_and(|v| v <= max) && (1..=2).contains(&s.len())
            };
            if !ok(h, 23) || !ok(m, 59) || m.len() != 2 {
                return None;
            }
            let mut days: Vec<u64> = task
                .weekdays
                .iter()
                .filter(|d| **d <= 6)
                .map(|d| u64::from(*d))
                .collect();
            days.sort_unstable();
            days.dedup();
            Some(ScheduledTaskSchedule::FixedTime(FixedTimeSchedule {
                time_of_day: format!("{:0>2}:{m}", h),
                weekdays: (!days.is_empty() && days.len() < 7).then_some(days),
                time_zone: edited_zone(task),
            }))
        }
        "cron" => (task.cron_expression.split_whitespace().count() > 0).then(|| {
            ScheduledTaskSchedule::Cron(domovoi_model::typed::CronSchedule {
                expression: task.cron_expression.trim().into(),
                time_zone: edited_zone(task),
            })
        }),
        "once" => (!task.run_at.trim().is_empty()).then(|| {
            ScheduledTaskSchedule::Once(OnceSchedule {
                run_at: task.run_at.trim().into(),
            })
        }),
        "webhook" => Some(ScheduledTaskSchedule::Webhook(WebhookSchedule {
            signature: None,
            max_delivery_age_minutes: None,
            dedupe: None,
            filters: None,
        })),
        _ => None,
    }
}

#[cfg(test)]
mod git_file_diff_tests;

#[cfg(test)]
mod panel_tab_availability_tests;

#[cfg(test)]
mod kept_webhook_tests;
