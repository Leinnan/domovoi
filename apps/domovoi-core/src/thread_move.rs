//! Moving a thread to another project or folder of its machine: the sheet's
//! state, its view, and the one event that drives it.
use crate::model::{Connection, Model};
use crate::requests;
use crate::rpc::Route;
use crate::update::{Cmd, call};
use crate::view::{ChoiceView, ThreadMoveView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{ThreadMoveWorkspaceInput, ThreadWorkspaceDestination};

#[derive(Default)]
pub struct State {
    /// The thread the sheet is open for.
    thread_id: Option<String>,
    project: String,
    path: String,
    error: Option<String>,
    moving: bool,
}

impl State {
    fn target(&self) -> Option<ThreadWorkspaceDestination> {
        let path = self.path.trim();
        if !path.is_empty() {
            return Some(ThreadWorkspaceDestination::Directory {
                path: path.to_owned(),
            });
        }
        (!self.project.is_empty()).then(|| ThreadWorkspaceDestination::Project {
            project_id: self.project.as_str().into(),
        })
    }
}

/// An action in the sheet: `open`, `project` or `path` (one clears the
/// other), `confirm`, `close`.
pub fn act(model: &mut Model, action: &str, value: String) -> Cmd {
    let Some(thread_id) = model.selected_thread.clone() else {
        return Command::done();
    };
    let state = &mut model.thread_move;
    if action == "open" {
        *state = State {
            thread_id: Some(thread_id),
            ..State::default()
        };
        return render();
    }
    if state.thread_id.as_ref() != Some(&thread_id) || (state.moving && action != "close") {
        return Command::done();
    }
    match action {
        "close" => *state = State::default(),
        "project" => {
            state.project = value;
            state.path.clear();
        }
        "path" => {
            if !value.trim().is_empty() {
                state.project.clear();
            }
            state.path = value;
        }
        "confirm" => {
            let Some(target) = state.target() else {
                return Command::done();
            };
            state.moving = true;
            state.error = None;
            let input = ThreadMoveWorkspaceInput {
                thread_id: thread_id.as_str().into(),
                target,
            };
            return call(
                model,
                requests::thread_move_workspace(&input),
                Route::ThreadMoved(thread_id),
            )
            .and(render());
        }
        _ => return Command::done(),
    }
    render()
}

/// The server moved the thread, or said why it cannot.
pub fn answered(model: &mut Model, thread_id: &str, result: Result<(), String>) -> Cmd {
    let open = model.thread_move.thread_id.as_deref() == Some(thread_id);
    match result {
        Ok(()) => {
            if open {
                model.thread_move = State::default();
            }
            model.toast("success", "Moved. The next turn works in the new folder.");
        }
        Err(message) if open => {
            model.thread_move.moving = false;
            model.thread_move.error = Some(message);
        }
        Err(message) => model.toast("error", format!("The thread was not moved: {message}")),
    }
    render()
}

pub fn view(model: &Model, thread_id: &str) -> Option<ThreadMoveView> {
    let thread = model.thread_shell(thread_id)?;
    if !model.supports_thread_moves
        || model.connection != Connection::Connected
        || thread.archived_at.is_some()
        || crate::handoff::locked(model, thread_id)
    {
        return None;
    }
    let state = &model.thread_move;
    let picker = state.thread_id.as_deref() == Some(thread_id);
    if !picker {
        return Some(ThreadMoveView::default());
    }
    let projects = model
        .projects
        .iter()
        .filter(|project| {
            project.archived_at.is_none()
                && (project.id != thread.project_id || thread.worktree_path.is_some())
        })
        .map(|project| ChoiceView {
            value: project.id.as_str().to_owned(),
            label: project.title.clone(),
        })
        .collect();
    Some(ThreadMoveView {
        picker,
        projects,
        project: state.project.clone(),
        path: state.path.clone(),
        // A turn can start or end while the sheet is open.
        error: state.error.clone().or_else(|| {
            thread
                .active_run_id
                .is_some()
                .then(|| "The thread is working. It can move once its turn ends.".to_owned())
        }),
        moving: state.moving,
        can_confirm: !state.moving && thread.active_run_id.is_none() && state.target().is_some(),
    })
}
