//! In-panel task inspector: streams a subagent or delegated task's child
//! thread right inside the **Tasks** side panel (keeping the parent thread
//! mounted and visible), with an embedded composer for writable delegated
//! threads and a truthful read-only footer for provider-native subagents.

use crate::model::{Connection, Model};
use crate::replies::shell_status;
use crate::requests;
use crate::rpc::Route;
use crate::subagents::{format_duration, is_read_only_subagent};
use crate::update::{self, Cmd, command_id, dispatch, uuid};
use crate::view::TaskInspectorView;
use crux_core::{Command, render::render};
use domovoi_model::typed::command::MessageDispatch;
use domovoi_model::typed::{
    Actor, CreationSource, DispatchMode, ShellStatus, Thread, ThreadStreamItem,
};

/// State held on `Model` for the currently inspected child thread inside Tasks.
#[derive(Default)]
pub struct TaskInspector {
    /// The parent thread currently open when inspection began.
    pub parent_id: String,
    /// The `BackgroundTaskView.id` (or subagent id) selected in the Tasks list.
    pub task_id: String,
    /// The child thread being streamed.
    pub thread_id: String,
    /// Display title fallback before the child shell/thread arrives.
    pub title: String,
    /// Its streamed records (kept apart from the open parent thread).
    pub thread: Option<Thread>,
    /// Last applied stream sequence, for resuming after reconnect.
    pub sequence: u64,
    pub loading: bool,
    pub draft: String,
    pub draft_revision: u32,
}

/// Whether `thread_id` is the child thread currently inspected inside Tasks.
pub fn is_open(model: &Model, thread_id: &str) -> bool {
    model
        .task_inspector
        .as_ref()
        .is_some_and(|i| i.thread_id == thread_id)
}

/// Subscribes to the inspected child thread's stream (unless it is the same
/// thread already opened as the main thread or the open side chat).
pub fn subscribe(model: &mut Model) -> Cmd {
    let Some(id) = model.task_inspector.as_ref().map(|i| i.thread_id.clone()) else {
        return Command::done();
    };
    if model.connection != Connection::Connected {
        return Command::done();
    }
    if model.selected_thread.as_deref() == Some(id.as_str())
        || crate::side_chat::is_open(model, &id)
    {
        return Command::done();
    }
    let Some(inspector) = model.task_inspector.as_mut() else {
        return Command::done();
    };
    let held = inspector
        .thread
        .as_ref()
        .is_some_and(|t| t.record.id.as_str() == id)
        && inspector.sequence > 0;
    if !held {
        inspector.thread = None;
        inspector.sequence = 0;
        inspector.loading = true;
    }
    let after = held.then_some(inspector.sequence);
    update::subscribe(
        model,
        requests::orchestration_subscribe_thread(&id.as_str().into(), after),
        Route::Thread(id.into()),
    )
}

fn close_slot(model: &mut Model) -> Cmd {
    let Some(inspector) = model.task_inspector.take() else {
        return Command::done();
    };
    let still_needed = model.selected_thread.as_deref() == Some(inspector.thread_id.as_str())
        || crate::side_chat::is_open(model, &inspector.thread_id);
    if still_needed {
        Command::done()
    } else {
        update::unsubscribe(model, &Route::Thread(inspector.thread_id.into()))
    }
}

/// Opens `thread_id` inside the Tasks panel for drill-down inspection.
pub fn open(model: &mut Model, task_id: String, thread_id: String) -> Cmd {
    let Some(parent_id) = model.selected_thread.clone() else {
        return Command::done();
    };
    let title = model
        .held_thread(&parent_id)
        .and_then(|thread| {
            thread
                .subagents
                .iter()
                .find(|s| {
                    s.child_thread_id.as_ref().map(|c| c.as_str()) == Some(thread_id.as_str())
                        || s.id.as_str() == task_id
                })
                .and_then(|s| s.title.clone())
        })
        .or_else(|| model.thread_shell(&thread_id).map(|s| s.title.clone()))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Task".to_owned());
    let already_same = model
        .task_inspector
        .as_ref()
        .is_some_and(|i| i.thread_id == thread_id && i.parent_id == parent_id);
    model.panel.open = true;
    model.panel.tab = crate::client::PanelTab::Agents;
    if already_same {
        if let Some(i) = model.task_inspector.as_mut() {
            i.task_id = task_id;
        }
        return render();
    }
    let close = close_slot(model);
    model.task_inspector = Some(TaskInspector {
        parent_id,
        task_id,
        thread_id,
        title,
        loading: true,
        ..Default::default()
    });
    let stream = subscribe(model);
    Command::all([close, stream, render()])
}

/// Returns from drill-down transcript view back to the Tasks overview list.
pub fn close(model: &mut Model) -> Cmd {
    close_slot(model).and(render())
}

/// Closes the inspector when leaving its parent thread.
pub fn leave_for(model: &mut Model, thread_id: Option<&str>) -> Cmd {
    if model
        .task_inspector
        .as_ref()
        .is_some_and(|i| Some(i.parent_id.as_str()) != thread_id)
    {
        return close_slot(model);
    }
    Command::done()
}

/// Closes the inspector if either the parent or inspected child disappears.
pub fn thread_gone(model: &mut Model, thread_id: &str) -> Cmd {
    if model
        .task_inspector
        .as_ref()
        .is_some_and(|i| i.parent_id == thread_id || i.thread_id == thread_id)
    {
        return close_slot(model);
    }
    Command::done()
}

/// Stream failure: close inspector and surface a concise toast.
pub fn stream_failed(model: &mut Model, message: &str) -> Cmd {
    model.toast("error", format!("Task transcript: {message}"));
    close_slot(model)
}

/// Applies one stream frame for the inspected child thread.
pub fn chunk(model: &mut Model, tid: &str, item: ThreadStreamItem) -> Vec<Cmd> {
    if !is_open(model, tid) {
        return vec![];
    }
    let Some(inspector) = model.task_inspector.as_mut() else {
        return vec![];
    };
    let mut start_over = false;
    match item {
        ThreadStreamItem::Snapshot(snapshot) => {
            let sequence = snapshot.snapshot_sequence;
            let thread = Thread::from_snapshot(*snapshot);
            if thread.record.id.as_str() == tid {
                inspector.thread = Some(thread);
                inspector.sequence = sequence;
                inspector.loading = false;
            }
        }
        ThreadStreamItem::Synchronized => inspector.loading = false,
        ThreadStreamItem::Event { sequence, event } => {
            if event.thread_id.as_str() == tid
                && let Some(thread) = inspector.thread.as_mut()
            {
                thread.apply(*event);
                inspector.sequence = inspector.sequence.max(sequence);
            }
        }
        ThreadStreamItem::Append {
            sequence,
            thread_id,
            item_id,
            at,
            text,
            updated_at,
        } => {
            if thread_id.as_str() == tid
                && let Some(thread) = inspector.thread.as_mut()
            {
                match thread.append(&item_id, at, &text, &updated_at) {
                    Some(_) => inspector.sequence = inspector.sequence.max(sequence),
                    None => start_over = true,
                }
            }
        }
    }
    model.changes.task_inspector();
    if start_over {
        let stop = update::unsubscribe(model, &Route::Thread(tid.into()));
        if let Some(inspector) = model.task_inspector.as_mut() {
            inspector.thread = None;
            inspector.sequence = 0;
        }
        return vec![stop, subscribe(model)];
    }
    vec![]
}

pub fn set_draft(model: &mut Model, text: String) -> Cmd {
    let Some(inspector) = model.task_inspector.as_mut() else {
        return Command::done();
    };
    inspector.draft = text;
    model.changes.task_inspector();
    render()
}

/// Sends a message directly to an inspected writable delegated child thread.
pub fn send(model: &mut Model) -> Cmd {
    let Some((thread_id, text)) = model
        .task_inspector
        .as_ref()
        .map(|i| (i.thread_id.clone(), i.draft.trim().to_owned()))
    else {
        return Command::done();
    };
    if text.is_empty() || model.connection != Connection::Connected {
        return Command::done();
    }
    let Some(shell) = model.thread_shell(&thread_id) else {
        return Command::done();
    };
    if is_read_only_subagent(shell) {
        return Command::done();
    }
    let mode = match (shell_status(shell), shell.active_run_id.as_ref()) {
        (ShellStatus::Working, Some(run_id)) => DispatchMode::SteerActive {
            target_run_id: run_id.clone(),
        },
        _ => DispatchMode::QueueAfterActive,
    };
    let model_selection = shell.model_selection.clone();
    let msg = MessageDispatch {
        dispatch_mode: mode,
        model_selection: Some(model_selection),
        ..MessageDispatch::new(
            command_id(),
            thread_id.as_str(),
            uuid(),
            text,
            Actor::User,
            CreationSource::Web,
        )
    };
    if let Some(inspector) = model.task_inspector.as_mut() {
        inspector.draft.clear();
        inspector.draft_revision += 1;
    }
    model.changes.task_inspector();
    dispatch(model, msg, "Message task").and(render())
}

/// Builds `TaskInspectorView` for the shell.
pub(crate) fn view(model: &Model) -> Option<TaskInspectorView> {
    let inspector = model.task_inspector.as_ref()?;
    let shell = model.thread_shell(&inspector.thread_id);
    let parent_thread = model.held_thread(&inspector.parent_id);
    let sub = parent_thread.and_then(|thread| {
        thread.subagents.iter().find(|s| {
            s.child_thread_id.as_ref().map(|c| c.as_str()) == Some(inspector.thread_id.as_str())
                || s.id.as_str() == inspector.task_id
        })
    });
    let status = if let Some(sub) = sub {
        sub.status.as_str().to_owned()
    } else if let Some(shell) = shell {
        match shell_status(shell) {
            ShellStatus::Working => "running",
            ShellStatus::Approval => "waiting",
            ShellStatus::Failed => "failed",
            ShellStatus::Interrupted => "interrupted",
            _ => "completed",
        }
        .to_owned()
    } else {
        "completed".to_owned()
    };
    let live = matches!(status.as_str(), "running" | "pending" | "waiting");
    let started_ms = sub
        .and_then(|s| s.started_at.as_ref())
        .or_else(|| shell.map(|s| &s.created_at))
        .map_or(0, |t| crate::app::millis_from_iso(t.as_str()));
    let ended_ms = if live {
        model.page_ms.max(
            sub.map_or(0, |s| crate::app::millis_from_iso(s.updated_at.as_str()))
                .max(shell.map_or(0, |s| crate::app::millis_from_iso(s.updated_at.as_str()))),
        )
    } else {
        sub.and_then(|s| s.completed_at.as_ref())
            .or_else(|| sub.map(|s| &s.updated_at))
            .or_else(|| shell.map(|s| &s.updated_at))
            .map_or(0, |t| crate::app::millis_from_iso(t.as_str()))
    };
    let duration_ms = if started_ms > 0 && ended_ms > started_ms {
        ended_ms - started_ms
    } else {
        0
    };
    let origin = if let Some(sub) = sub {
        if sub.remote_child.is_some() {
            "remote"
        } else if sub.origin == domovoi_model::typed::SubagentOrigin::AppOwned {
            "delegated"
        } else {
            "native"
        }
    } else if shell.is_some_and(is_read_only_subagent) {
        "native"
    } else {
        "delegated"
    };
    let can_message = origin == "delegated" && shell.is_some_and(|s| !is_read_only_subagent(s));
    let can_stop = if let Some(sub) = sub {
        let has_native_id = sub
            .native_task_ref
            .as_ref()
            .is_some_and(|r| r.native_id.is_some());
        crate::subagents::can_stop_subagent(sub.driver.as_str(), &sub.status, has_native_id)
            || (origin == "delegated" && live)
    } else {
        origin == "delegated" && live
    };
    let title = sub
        .and_then(|s| s.title.as_deref())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .or_else(|| shell.map(|s| s.title.trim()).filter(|t| !t.is_empty()))
        .unwrap_or(&inspector.title)
        .to_owned();
    let mut items = Vec::new();
    if let Some(thread) = inspector.thread.as_ref() {
        let cwd = model.thread_cwd(&inspector.parent_id).unwrap_or_default();
        let mut prefixes = rustc_hash::FxHashMap::default();
        let shown = crate::present::shown_rows(thread);
        items = shown
            .iter()
            .map(|item| {
                let message = item.message_id().and_then(|m| thread.messages.get(m));
                let mut row = crate::present::item_view(
                    item,
                    message,
                    model.expanded.contains(item.id().as_str()),
                    &cwd,
                    &mut prefixes,
                );
                if let (domovoi_model::typed::TurnItem::UserMessage(_), Some(message)) =
                    (&***item, message)
                {
                    row.images = crate::present::images(model, message);
                }
                std::sync::Arc::new(row)
            })
            .collect();
        crate::present::group_steps(&mut items);
        crate::subagents::group_subagents(&mut items);
        crate::present::mark_turns(thread, &shown, &mut items, &[]);
    }
    let connected = model.connection == Connection::Connected;
    Some(TaskInspectorView {
        task_id: inspector.task_id.clone(),
        thread_id: inspector.thread_id.clone(),
        title,
        status,
        origin: origin.into(),
        started_ms,
        duration_label: format_duration(duration_ms),
        loading: inspector.loading && inspector.thread.is_none(),
        items,
        can_stop,
        can_message,
        draft: inspector.draft.clone(),
        draft_revision: inspector.draft_revision,
        can_send: can_message && connected && !inspector.draft.trim().is_empty(),
    })
}
