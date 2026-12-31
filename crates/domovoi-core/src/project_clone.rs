//! Cloning a repository into a new project: the sheet that asks what and
//! where, and the clones under way, as every client shows them.
//!
//! The folder is picked with the same server folder browser that adds a
//! project (`BrowseFolders`); the server creates the project and clones
//! into it, and says how far it is on `subscribeProjectClones`.

#![expect(
    clippy::disallowed_types,
    reason = "replies of the projectClone.* routes arrive as JSON"
)]

use crate::app::Event;
use crate::model::Model;
use crate::requests;
use crate::rpc::Route;
use crate::update::{Cmd, call, subscribe, uuid};
use crate::view::{ProjectCloneRowView, ProjectCloneSheetView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    CloneRepositoryInput, CloneStage, ProjectClonePhase, ProjectCloneSnapshot,
    ProjectCloneStartInput, ProjectCloneStartResult, ProjectId,
};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct State {
    /// The clones the server tracks.
    clones: Vec<ProjectCloneSnapshot>,
    /// The `sequence` of each failed or cancelled one that was put away.
    dismissed: BTreeMap<ProjectId, u64>,
    sheet: Option<Sheet>,
    attempt: u64,
}

struct Sheet {
    attempt: u64,
    source: String,
    starting: bool,
    error: String,
}

/// Whether the server creates a project and clones into it.
pub fn supported(model: &Model) -> bool {
    model
        .environment
        .as_ref()
        .is_some_and(|env| env.capabilities.project_clone_tracking == Some(true))
}

pub fn subscription(model: &mut Model) -> Cmd {
    if !supported(model) {
        return Command::done();
    }
    let request = requests::subscribe_project_clones();
    subscribe(model, request, Route::ProjectClones)
}

/// What a repository is to be called, from how it was named; `None` for text
/// that names none.
fn folder_name(source: &str) -> Option<&str> {
    let source = source.trim().trim_end_matches(['/', '\\']);
    let source = source.strip_suffix(".git").unwrap_or(source);
    let name = source.rsplit(['/', '\\', ':']).next()?;
    let fits =
        !name.is_empty() && name != "." && name != ".." && !name.contains(char::is_whitespace);
    fits.then_some(name)
}

/// The repository `source` names: `owner/name` is GitHub's, anything else an
/// address or a path git takes.
fn repository(source: &str, destination: String) -> CloneRepositoryInput {
    let source = source.trim();
    let by_name = !source.contains([':', '\\', ' '])
        && !source.starts_with(['/', '.', '~'])
        && source.split('/').count() == 2
        && source.split('/').all(|part| !part.is_empty());
    CloneRepositoryInput {
        provider: by_name.then(|| "github".to_owned()),
        repository: by_name.then(|| source.to_owned()),
        remote_url: (!by_name).then(|| source.to_owned()),
        destination_path: destination,
        protocol: None,
    }
}

fn joined(folder: &str, name: &str) -> String {
    let folder = folder.trim();
    let separator = if crate::tools::is_windows_path(folder) {
        '\\'
    } else {
        '/'
    };
    format!(
        "{}{separator}{name}",
        folder.trim_end_matches(crate::tools::SEPARATORS)
    )
}

/// An action of the clone sheet or of a clone's row: `open`, `close`,
/// `source` (`value`: what was typed), `start` (`value`: the folder to clone
/// into), and `cancel`, `retry` and `remove` (`value`: the project).
pub fn act(model: &mut Model, action: &str, value: String) -> Cmd {
    let state = &mut model.project_clone;
    match action {
        "open" => {
            state.attempt += 1;
            state.sheet = Some(Sheet {
                attempt: state.attempt,
                source: String::new(),
                starting: false,
                error: String::new(),
            });
        }
        "close" => state.sheet = None,
        "source" => {
            let Some(sheet) = &mut state.sheet else {
                return Command::done();
            };
            sheet.source = value;
            sheet.error.clear();
        }
        "start" => return start(model, &value),
        "cancel" => {
            let request = requests::project_clone_cancel(&value.as_str().into());
            return call(model, request, Route::Command("Cancel the clone".into()));
        }
        "retry" => {
            state.dismissed.remove(&ProjectId::from(value.as_str()));
            let request = requests::project_clone_retry(&value.as_str().into());
            return call(model, request, Route::Command("Retry the clone".into()));
        }
        "remove" => return remove(model, value),
        _ => return Command::done(),
    }
    render()
}

/// Puts away a clone that did not finish. The server made the project before
/// it cloned, so with no thread in it the project goes too.
fn remove(model: &mut Model, value: String) -> Cmd {
    let id = ProjectId::from(value.as_str());
    let state = &mut model.project_clone;
    let Some(clone) = state
        .clones
        .iter()
        .find(|clone| clone.project_id == id && clone.phase != ProjectClonePhase::Running)
    else {
        return Command::done();
    };
    state.dismissed.insert(id.clone(), clone.sequence);
    if model.threads.iter().any(|thread| thread.project_id == id) {
        return render();
    }
    let event = Event::RemoveProject { project_id: value };
    crate::update::update(event, model).and(render())
}

fn start(model: &mut Model, folder: &str) -> Cmd {
    let Some(sheet) = &mut model.project_clone.sheet else {
        return Command::done();
    };
    if sheet.starting {
        return Command::done();
    }
    let Some(name) = folder_name(&sheet.source) else {
        sheet.error = "Enter a repository's address, or its owner/name on GitHub.".into();
        return render();
    };
    if folder.trim().is_empty() {
        sheet.error = "Choose the folder to clone into.".into();
        return render();
    }
    let destination = joined(folder, name);
    // The server keeps the folder for it, and would call it "in progress".
    if model.project_clone.clones.iter().any(|clone| {
        clone.destination_path == destination
            && matches!(
                clone.phase,
                ProjectClonePhase::Failed | ProjectClonePhase::Cancelled
            )
    }) {
        sheet.error = "A clone into this folder did not finish. Retry or remove it first.".into();
        return render();
    }
    let input = ProjectCloneStartInput {
        project_id: ProjectId::from(uuid()),
        title: name.to_owned(),
        clone: repository(&sheet.source, destination),
    };
    sheet.starting = true;
    sheet.error.clear();
    let route = Route::ProjectCloneStarted(sheet.attempt);
    let request = requests::project_clone_start(&input);
    call(model, request, route).and(render())
}

/// The name a clone's row and messages go by.
fn name_of(clone: &ProjectCloneSnapshot) -> &str {
    folder_name(&clone.destination_path).unwrap_or(&clone.destination_path)
}

/// The list the server tracks, now.
pub fn listed(model: &mut Model, clones: Vec<ProjectCloneSnapshot>) {
    let finished: Vec<String> = clones
        .iter()
        .filter(|clone| clone.phase == ProjectClonePhase::Done)
        .filter(|clone| {
            model.project_clone.clones.iter().any(|before| {
                before.project_id == clone.project_id && before.phase == ProjectClonePhase::Running
            })
        })
        .map(|clone| name_of(clone).to_owned())
        .collect();
    model.project_clone.clones = clones;
    for name in finished {
        model.toast("success", format!("Cloned {name}."));
    }
}

pub fn answered(model: &mut Model, attempt: u64, value: Value) -> Vec<Cmd> {
    let state = &mut model.project_clone;
    if state
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.attempt == attempt)
    {
        state.sheet = None;
    }
    if serde_json::from_value::<ProjectCloneStartResult>(value).is_err() {
        model.toast("error", "Could not read the clone that started.");
    }
    vec![render()]
}

pub fn failed(model: &mut Model, attempt: u64, message: String) -> Vec<Cmd> {
    let message = explained(message);
    match &mut model.project_clone.sheet {
        Some(sheet) if sheet.attempt == attempt => {
            (sheet.starting, sheet.error) = (false, message);
        }
        _ => model.toast("error", message),
    }
    vec![render()]
}

pub fn disconnected(model: &mut Model) {
    if let Some(sheet) = model.project_clone.sheet.as_mut().filter(|s| s.starting) {
        sheet.starting = false;
        sheet.error = "The connection dropped. Try again.".into();
    }
}

/// A host that refused: the server has no one to sign in as, so say what
/// does it.
fn explained(error: String) -> String {
    let refused = [
        "terminal prompts disabled",
        "Authentication failed",
        "Permission denied (publickey",
        "could not read Username",
        "Repository not found",
        "gh auth login",
    ];
    if refused.iter().any(|sign| error.contains(sign)) {
        format!(
            "{error}\n\nFor a private repository, sign in with the host's command-line tool on the server (`gh auth login`), or use an SSH address whose key the server has."
        )
    } else {
        error
    }
}

fn status(clone: &ProjectCloneSnapshot) -> String {
    match clone.phase {
        ProjectClonePhase::Done => "Cloned".into(),
        ProjectClonePhase::Failed => "Clone failed".into(),
        ProjectClonePhase::Cancelled => "Clone cancelled".into(),
        ProjectClonePhase::Running => {
            let stage = match clone.stage {
                CloneStage::Connecting => "Connecting",
                CloneStage::Counting => "Counting objects",
                CloneStage::Receiving => "Receiving objects",
                CloneStage::Resolving => "Resolving deltas",
                CloneStage::Checkout => "Checking out files",
            };
            match clone.percent {
                Some(percent) => format!("{stage} · {percent}%"),
                None => format!("{stage}…"),
            }
        }
    }
}

/// The clones still to be seen: finished ones are projects like any other.
pub fn rows(model: &Model) -> Vec<ProjectCloneRowView> {
    let state = &model.project_clone;
    state
        .clones
        .iter()
        .filter(|clone| clone.phase != ProjectClonePhase::Done)
        .filter(|clone| state.dismissed.get(&clone.project_id) != Some(&clone.sequence))
        .map(|clone| {
            let running = clone.phase == ProjectClonePhase::Running;
            let detail = if running && clone.stalled {
                "Nothing has arrived for a while.".to_owned()
            } else {
                clone.detail.clone().unwrap_or_default()
            };
            ProjectCloneRowView {
                project_id: clone.project_id.as_str().to_owned(),
                name: name_of(clone).to_owned(),
                status: status(clone),
                detail,
                error: clone.error.clone().map(explained).unwrap_or_default(),
                running,
            }
        })
        .collect()
}

pub fn sheet(model: &Model) -> ProjectCloneSheetView {
    let supported = supported(model);
    let Some(sheet) = &model.project_clone.sheet else {
        return ProjectCloneSheetView {
            supported,
            ..ProjectCloneSheetView::default()
        };
    };
    let folder = &model.browser.path;
    ProjectCloneSheetView {
        supported,
        open: true,
        // `~` is where browsing starts, before the server has said what it is.
        destination: folder_name(&sheet.source)
            .filter(|_| !folder.is_empty())
            .map(|name| joined(folder, name))
            .unwrap_or_default(),
        starting: sheet.starting,
        error: sheet.error.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_is_named_by_owner_and_name_or_by_its_address() {
        for (source, name, by_name) in [
            ("mev/domovoi", "domovoi", true),
            (" https://github.com/mev/domovoi.git ", "domovoi", false),
            ("git@github.com:mev/domovoi.git", "domovoi", false),
            ("/srv/git/tools.git/", "tools", false),
            ("C:\\repos\\tools", "tools", false),
        ] {
            assert_eq!(folder_name(source), Some(name), "{source}");
            let input = repository(source, String::new());
            assert_eq!(input.repository.is_some(), by_name, "{source}");
            assert_eq!(input.remote_url.is_some(), !by_name, "{source}");
        }
        for nothing in ["", "  ", "..", "two words"] {
            assert_eq!(folder_name(nothing), None, "{nothing}");
        }
        assert_eq!(joined("/home/me/", "x"), "/home/me/x");
        assert_eq!(joined("C:\\code", "x"), "C:\\code\\x");
    }
}
