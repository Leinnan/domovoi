//! What the next commit of each workspace says: its subject and description,
//! and the one request that may write them (`git.generateCommitMessage`).
//!
//! Drafts belong to a workspace rather than to a screen: they outlive
//! navigation and reconnects, wait with their server while another one is
//! active, and go only once the commit they were sent with exists.

use crate::{
    app::Event,
    model::{Connection, Model},
    requests::{self, SettingsPatch},
    rpc::Route,
    update::{self, Cmd, call, uuid},
    view::{ChoiceView, CommitDraftView, SettingFieldView},
};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    GitActionProgressPhase, GitGenerateCommitMessageResult, GitStackedAction, ModelSelection,
    ServerProvider, ServerProviderModel, ServerSettings, ThreadId,
};
use std::collections::HashMap;

pub const AGENT: &str = "commitMessageAgent";
pub const MODEL: &str = "commitMessageModel";

#[derive(Default)]
pub struct CommitDrafts {
    by_workspace: HashMap<String, CommitDraft>,
    /// Counts the texts put in place by the core, over all workspaces.
    revision: u32,
    /// The revision of a workspace nothing was written for.
    floor: u32,
}

#[derive(Default)]
pub struct CommitDraft {
    subject: String,
    description: String,
    /// Moves on when the core replaces the text, so that fields load it again.
    revision: u32,
    /// Asked whether a generated message may replace the text.
    confirming: bool,
    /// The generation under way: its request's id, and the model's name.
    generating: Option<(String, String)>,
    action: Option<Action>,
    error: Option<String>,
}

/// The git action under way in a workspace.
struct Action {
    id: String,
    /// It commits with the draft's text, not with one of its own.
    sends_draft: bool,
    /// There was something to commit when it started.
    had_changes: bool,
}

/// How a git action ended, for the draft.
pub enum Ended {
    /// There is a commit with the draft's text.
    Committed,
    /// A later step failed: there is a commit if there was something to hold.
    AfterCommit,
    /// There is none, or nothing says so: the text stays.
    Uncommitted,
}

impl CommitDraft {
    fn is_blank(&self) -> bool {
        self.subject.trim().is_empty() && self.description.trim().is_empty()
    }

    fn locked(&self) -> bool {
        self.generating.is_some() || self.action.is_some()
    }

    /// What was under way died with its connection.
    fn cut_off(&mut self) {
        self.confirming = false;
        if self.generating.take().is_some() {
            self.error = Some(
                "The connection dropped while the commit message was being written. Try again."
                    .into(),
            );
        }
        if self
            .action
            .take()
            .is_some_and(|action| action.sends_draft && action.had_changes)
        {
            self.error = Some(
                "The connection dropped during the commit. Check whether it was made before trying again.".into(),
            );
        }
    }
}

impl CommitDrafts {
    fn at(&mut self, workspace: &str) -> &mut CommitDraft {
        let floor = self.floor;
        self.by_workspace
            .entry(workspace.to_owned())
            .or_insert_with(|| CommitDraft {
                revision: floor,
                ..Default::default()
            })
    }

    fn replace(&mut self, workspace: &str, subject: String, description: String) {
        self.revision += 1;
        let revision = self.revision;
        let draft = self.at(workspace);
        draft.subject = subject;
        draft.description = description;
        draft.revision = revision;
    }

    fn workspace_of_action(&self, id: &str) -> Option<String> {
        self.by_workspace
            .iter()
            .find(|(_, draft)| draft.action.as_ref().is_some_and(|action| action.id == id))
            .map(|(workspace, _)| workspace.clone())
    }

    pub fn disconnected(&mut self) {
        for draft in self.by_workspace.values_mut() {
            draft.cut_off();
        }
    }

    /// The drafts with text, for while another server is active.
    pub fn park(&mut self) -> HashMap<String, CommitDraft> {
        self.disconnected();
        self.revision += 1;
        self.floor = self.revision;
        let mut parked = std::mem::take(&mut self.by_workspace);
        parked.retain(|_, draft| !draft.is_blank());
        parked
    }

    pub fn unpark(&mut self, parked: HashMap<String, CommitDraft>) {
        self.by_workspace = parked;
        for draft in self.by_workspace.values_mut() {
            draft.revision = self.floor;
        }
    }

    /// Another workspace shows: a question left open there is withdrawn.
    pub fn workspace_changed(&mut self) {
        for draft in self.by_workspace.values_mut() {
            draft.confirming = false;
        }
    }
}

/// Whether the server writes commit messages when asked, and has the setting.
pub fn supported(model: &Model) -> bool {
    model
        .environment
        .as_ref()
        .is_some_and(|env| env.capabilities.commit_message_generation == Some(true))
}

/// The workspace whose draft shows.
fn workspace(model: &Model) -> Option<String> {
    model
        .active_cwd()
        .or_else(|| Some(model.panel.git.cwd.clone()).filter(|cwd| !cwd.is_empty()))
}

fn draft<'a>(model: &'a Model, workspace: &str) -> Option<&'a CommitDraft> {
    model.commits.by_workspace.get(workspace)
}

/// A git action or a pull runs in `workspace`.
pub fn busy(model: &Model, workspace: &str) -> bool {
    (model.panel.git.busy && model.panel.git.cwd == workspace)
        || draft(model, workspace).is_some_and(|draft| draft.action.is_some())
}

/// A message is being written for `workspace`: nothing is committed there.
pub fn generating(model: &Model, workspace: &str) -> bool {
    draft(model, workspace).is_some_and(|draft| draft.generating.is_some())
}

/// The draft's subject (empty when there is none yet) and description.
pub fn message(model: &Model, workspace: &str) -> (String, String) {
    draft(model, workspace)
        .map(|draft| (draft.subject.trim().to_owned(), draft.description.clone()))
        .unwrap_or_default()
}

fn selection(model: &Model) -> Option<&ModelSelection> {
    model
        .settings
        .as_ref()?
        .commit_message_model_selection
        .as_ref()?
        .as_ref()
}

fn changed(model: &Model, workspace: &str) -> bool {
    let git = &model.panel.git;
    git.cwd == workspace
        && git
            .local
            .as_ref()
            .is_some_and(|local| !local.working_tree.files.is_empty())
}

/// Why Generate can't be pressed now, where a person can do something about it.
fn blocked(model: &Model, workspace: &str) -> Option<&'static str> {
    if selection(model).is_none() {
        Some("Choose a commit message model in Settings → Source control.")
    } else if !changed(model, workspace) {
        Some("There are no changes to write a commit message for.")
    } else if model.connection != Connection::Connected {
        Some("Not connected to the server.")
    } else {
        None
    }
}

fn can_generate(model: &Model, workspace: &str) -> bool {
    supported(model)
        && blocked(model, workspace).is_none()
        && !busy(model, workspace)
        && !generating(model, workspace)
}

pub fn update(model: &mut Model, event: Event) -> Cmd {
    let Some(at) = workspace(model) else {
        return Command::done();
    };
    match event {
        Event::SetCommitSubject { text } => {
            if draft(model, &at).is_some_and(|d| d.locked() || d.subject == text) {
                return Command::done();
            }
            // One line: a pasted message's breaks become spaces.
            let line = text.replace("\r\n", " ").replace(['\r', '\n'], " ");
            if line == text {
                model.commits.at(&at).subject = line;
            } else {
                let description = model.commits.at(&at).description.clone();
                model.commits.replace(&at, line, description);
            }
            model.commits.at(&at).error = None;
            render()
        }
        Event::SetCommitDescription { text } => {
            if draft(model, &at).is_some_and(|d| d.locked() || d.description == text) {
                return Command::done();
            }
            let draft = model.commits.at(&at);
            draft.description = text;
            draft.error = None;
            render()
        }
        Event::GenerateCommitMessage => {
            if !can_generate(model, &at) {
                return Command::done();
            }
            if draft(model, &at).is_some_and(|draft| !draft.is_blank()) {
                model.commits.at(&at).confirming = true;
                return render();
            }
            generate(model, &at)
        }
        Event::ConfirmCommitGeneration { replace } => {
            // A yes counts even after a no: some dialogs report being closed
            // before the button that closed them.
            model.commits.at(&at).confirming = false;
            if replace && can_generate(model, &at) {
                return generate(model, &at);
            }
            render()
        }
        Event::GitAction { action } => action_asked(model, &at, &action),
        _ => Command::done(),
    }
}

fn generate(model: &mut Model, workspace: &str) -> Cmd {
    let label = selection(model)
        .map(|chosen| model_label(model, chosen))
        .unwrap_or_default();
    let id = uuid();
    let draft = model.commits.at(workspace);
    draft.generating = Some((id.clone(), label));
    draft.confirming = false;
    draft.error = None;
    call(
        model,
        requests::git_generate_commit_message(workspace),
        Route::CommitMessage(id),
    )
    .and(render())
}

/// The answer to a generation, for the workspace that asked: another one may
/// be showing by now.
pub fn generated(
    model: &mut Model,
    request: &str,
    result: Result<GitGenerateCommitMessageResult, String>,
) {
    let Some(workspace) = model
        .commits
        .by_workspace
        .iter()
        .find(|(_, draft)| {
            draft
                .generating
                .as_ref()
                .is_some_and(|(id, _)| id == request)
        })
        .map(|(workspace, _)| workspace.clone())
    else {
        return;
    };
    model.commits.at(&workspace).generating = None;
    match result {
        Ok(written) => model
            .commits
            .replace(&workspace, written.subject, written.description),
        Err(why) => model.commits.at(&workspace).error = Some(why),
    }
}

/// An action runs in `workspace`; `sends_draft`: what it commits has the
/// draft's text.
pub fn action_started(
    model: &mut Model,
    workspace: &str,
    id: &str,
    sends_draft: bool,
    had_changes: bool,
) {
    let draft = model.commits.at(workspace);
    draft.action = Some(Action {
        id: id.to_owned(),
        sends_draft,
        had_changes,
    });
    draft.confirming = false;
    draft.error = None;
    if model.panel.git.cwd == workspace {
        model.panel.git.error = None;
        model.panel.git.progress.clear();
    }
}

/// Whether the action `id` runs in the workspace that shows.
pub fn action_shows(model: &Model, id: &str) -> bool {
    model
        .commits
        .workspace_of_action(id)
        .is_some_and(|workspace| workspace == model.panel.git.cwd)
}

pub fn action_ended(model: &mut Model, id: &str, ended: Ended, error: Option<&str>) {
    let Some(workspace) = model.commits.workspace_of_action(id) else {
        return;
    };
    let shows = model.panel.git.cwd == workspace;
    let draft = model.commits.at(&workspace);
    let sent = draft.action.take().is_some_and(|action| {
        action.sends_draft
            && match ended {
                Ended::Committed => true,
                Ended::AfterCommit => action.had_changes,
                Ended::Uncommitted => false,
            }
    });
    if sent {
        model
            .commits
            .replace(&workspace, String::new(), String::new());
    }
    if let Some(error) = error {
        if shows {
            model.panel.git.error = Some(error.to_owned());
        } else {
            model.commits.at(&workspace).error = Some(error.to_owned());
        }
    }
}

/// Where a failed action was says whether its commit exists.
pub fn after_failure(phase: Option<&GitActionProgressPhase>) -> Ended {
    match phase {
        Some(GitActionProgressPhase::Push | GitActionProgressPhase::Pr) => Ended::AfterCommit,
        _ => Ended::Uncommitted,
    }
}

fn action_asked(model: &mut Model, at: &str, action: &str) -> Cmd {
    let commits = action.starts_with("commit");
    // The text and the changes belong to the message being written.
    if busy(model, at) || (commits && generating(model, at)) {
        return Command::done();
    }
    if matches!(action, "create_pr" | "commit_push_pr") && model.selected_thread.is_some() {
        return crate::pull_request_sheet::open_from_git(model);
    }
    if model.connection != Connection::Connected {
        model.toast(
            "error",
            "Not connected to the server. Try again once it's back.",
        );
        return render();
    }
    let message = commits.then(|| message(model, at));
    if message
        .as_ref()
        .is_some_and(|(subject, _)| subject.is_empty())
    {
        model.commits.at(at).error = Some("A commit needs a subject.".into());
        return render();
    }
    let id = uuid();
    let had_changes = changed(model, at);
    action_started(model, at, &id, commits, had_changes);
    let thread = model.selected_thread.as_deref().map(ThreadId::from);
    let request = requests::git_run_stacked_action(
        &id,
        at,
        &GitStackedAction::from(action),
        message
            .as_ref()
            .map(|(subject, description)| (subject.as_str(), description.as_str())),
        thread.as_ref(),
    );
    call(model, request, Route::GitAction(id)).and(render())
}

pub fn view(model: &Model) -> CommitDraftView {
    let Some(at) = workspace(model) else {
        return CommitDraftView::default();
    };
    let shown = draft(model, &at);
    let busy = busy(model, &at);
    let label = shown
        .and_then(|draft| draft.generating.as_ref())
        .map(|(_, label)| label.clone());
    let offered = supported(model);
    CommitDraftView {
        commit_subject: shown.map(|d| d.subject.clone()).unwrap_or_default(),
        commit_description: shown.map(|d| d.description.clone()).unwrap_or_default(),
        commit_revision: shown.map_or(model.commits.floor, |d| d.revision),
        commit_locked: busy || label.is_some(),
        can_commit: model.connection == Connection::Connected
            && !busy
            && label.is_none()
            && changed(model, &at)
            && shown.is_some_and(|d| !d.subject.trim().is_empty()),
        commit_generate_offered: offered,
        can_generate_commit: can_generate(model, &at),
        commit_generate_hint: offered
            .then(|| blocked(model, &at))
            .flatten()
            .map(str::to_owned),
        commit_generating: label,
        commit_confirming: shown.is_some_and(|d| d.confirming),
        commit_error: shown.and_then(|d| d.error.clone()),
        commit_workspace: at,
    }
}

// ---- the server's setting ----

fn agent_name(provider: &ServerProvider) -> String {
    provider
        .display_name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| provider.instance_id.as_str().to_owned())
}

/// The models of `provider` that can write a message. A service's entry says
/// it can't generate text because most settings have no field for a service;
/// this one has.
fn writers(provider: &ServerProvider) -> Vec<&ServerProviderModel> {
    if !provider.enabled || provider.supports_text_generation == Some(false) {
        return vec![];
    }
    provider
        .models
        .iter()
        .filter(|m| m.model_service.is_some() || m.supports_text_generation != Some(false))
        .collect()
}

fn model_name(model: &ServerProviderModel) -> String {
    match model
        .model_service
        .as_ref()
        .and(model.sub_provider.as_deref())
        .filter(|service| !service.is_empty())
    {
        Some(service) => format!("{service} · {}", model.name),
        None => model.name.clone(),
    }
}

/// Names a model among one agent's, with the service it is on.
fn value_of(slug: &str, service: Option<&domovoi_model::typed::ModelServiceRef>) -> String {
    match service.filter(|service| !service.is_native()) {
        Some(service) => format!("{}@{}:{slug}", service.id, service.revision),
        None => slug.to_owned(),
    }
}

fn chosen_writer<'a>(
    model: &'a Model,
    chosen: &ModelSelection,
) -> (Option<&'a ServerProvider>, Option<&'a ServerProviderModel>) {
    let provider = model
        .providers
        .iter()
        .find(|p| p.instance_id == chosen.instance_id);
    let service = chosen.model_service.as_ref().filter(|s| !s.is_native());
    let writer = provider.and_then(|provider| {
        writers(provider)
            .into_iter()
            .find(|m| m.model_service.as_ref() == service && m.answers_to(&chosen.model))
    });
    (provider, writer)
}

fn model_label(model: &Model, chosen: &ModelSelection) -> String {
    let (provider, writer) = chosen_writer(model, chosen);
    format!(
        "{} · {}",
        provider.map_or_else(|| chosen.instance_id.as_str().to_owned(), agent_name),
        writer.map_or_else(|| chosen.model.clone(), model_name)
    )
}

/// The rows of the server's settings: the agent, then the model once there is
/// an agent.
pub fn setting_fields(model: &Model) -> Vec<SettingFieldView> {
    if !supported(model) {
        return vec![];
    }
    let choice = |value: &str, label: String| ChoiceView {
        value: value.to_owned(),
        label,
    };
    let field = |key: &str, label: &str, help: &str, value: String, choices| SettingFieldView {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        kind: "choice".into(),
        text_value: value,
        choices,
        ..Default::default()
    };
    let chosen = selection(model);
    let mut agents = vec![choice("", "None".into())];
    agents.extend(
        model
            .providers
            .iter()
            .filter(|p| !writers(p).is_empty())
            .map(|p| choice(p.instance_id.as_str(), agent_name(p))),
    );
    let agent = chosen.map_or("", |chosen| chosen.instance_id.as_str());
    let (provider, writer) = chosen.map_or((None, None), |chosen| chosen_writer(model, chosen));
    if !agents.iter().any(|entry| entry.value == agent) {
        let name = provider.map_or_else(|| agent.to_owned(), agent_name);
        agents.push(choice(agent, format!("{name} (unavailable)")));
    }
    let mut fields = vec![field(
        AGENT,
        "Commit message agent",
        "Writes a commit's subject and description when you press Generate, for every project on this server. Nothing is generated otherwise.",
        agent.to_owned(),
        agents,
    )];
    if let Some(chosen) = chosen {
        let mut models: Vec<_> = provider
            .map(writers)
            .unwrap_or_default()
            .into_iter()
            .map(|m| choice(&value_of(&m.slug, m.model_service.as_ref()), model_name(m)))
            .collect();
        let value = match writer {
            Some(writer) => value_of(&writer.slug, writer.model_service.as_ref()),
            None => {
                let value = value_of(&chosen.model, chosen.model_service.as_ref());
                models.push(choice(&value, format!("{} (unavailable)", chosen.model)));
                value
            }
        };
        fields.push(field(
            MODEL,
            "Commit message model",
            "The only model asked: no other stands in when it can't be used.",
            value,
            models,
        ));
    }
    fields
}

/// Saves the agent (with the first model it would use) or the model.
pub fn choose(model: &mut Model, key: &str, value: &str) -> Cmd {
    let current = selection(model);
    let select = |provider: &ServerProvider, writer: &ServerProviderModel| ModelSelection {
        instance_id: provider.instance_id.clone(),
        model: writer.slug.clone(),
        options: None,
        model_service: writer.model_service.clone(),
    };
    let next = if key == AGENT {
        if value == current.map_or("", |chosen| chosen.instance_id.as_str()) {
            return Command::done();
        }
        if value.is_empty() {
            None
        } else {
            let Some(provider) = model
                .providers
                .iter()
                .find(|p| p.instance_id.as_str() == value)
            else {
                return Command::done();
            };
            let offered = writers(provider);
            let own = || offered.iter().filter(|m| m.model_service.is_none());
            let Some(writer) = own()
                .find(|m| m.is_default == Some(true))
                .or_else(|| own().next())
                .or(offered.first())
            else {
                return Command::done();
            };
            Some(select(provider, writer))
        }
    } else {
        let picked = current.and_then(|chosen| {
            let provider = model
                .providers
                .iter()
                .find(|p| p.instance_id == chosen.instance_id)?;
            let writer = writers(provider)
                .into_iter()
                .find(|m| value_of(&m.slug, m.model_service.as_ref()) == value)?;
            Some(select(provider, writer))
        });
        if picked.is_none() || picked.as_ref() == current {
            return Command::done();
        }
        picked
    };
    let patch = ServerSettings {
        commit_message_model_selection: Some(next.clone()),
        ..Default::default()
    };
    update::settings_change(
        model,
        requests::server_update_settings(SettingsPatch::Settings(&patch)),
        |model| {
            if let Some(settings) = &mut model.settings {
                settings.commit_message_model_selection = Some(next);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replies;
    use crate::rpc::Reply;
    use serde_json::{Value, json};

    fn model() -> Model {
        let mut model = Model::default();
        model.connection = Connection::Connected;
        model.active_env = Some("one".into());
        let environment = include_str!("../../../apps/server/defaults/capabilities.json");
        model.environment = Some(
            serde_json::from_value(json!({
                "environmentId": "one", "label": "One", "serverVersion": "1.0.0",
                "platform": { "os": "darwin", "arch": "arm64" },
                "capabilities": serde_json::from_str::<Value>(environment).unwrap(),
            }))
            .unwrap(),
        );
        let provider = |id: &str, name: &str, can_write: bool, models: Value| -> ServerProvider {
            serde_json::from_value(json!({
                "instanceId": id, "driver": id, "displayName": name, "enabled": true, "installed": true,
                "status": "ready", "auth": { "status": "authenticated" }, "supportsTextGeneration": can_write,
                "checkedAt": "2026-01-01T00:00:00.000Z", "slashCommands": [], "skills": [], "models": models,
            }))
            .unwrap()
        };
        model.providers = vec![
            provider(
                "claudeAgent",
                "Claude",
                true,
                json!([
                    { "slug": "opus", "name": "Opus", "isCustom": false, "capabilities": null },
                    { "slug": "haiku", "name": "Haiku", "aliases": ["small"], "isCustom": false, "isDefault": true, "capabilities": null },
                    { "slug": "mute", "name": "Mute", "isCustom": false, "supportsTextGeneration": false, "capabilities": null },
                    { "slug": "chat", "name": "Chat", "subProvider": "DeepSeek", "isCustom": true, "supportsTextGeneration": false,
                      "modelService": { "id": "deepseek", "revision": 2 }, "capabilities": null },
                ]),
            ),
            provider(
                "grok",
                "Grok",
                false,
                json!([{ "slug": "g", "name": "G", "isCustom": false, "capabilities": null }]),
            ),
        ];
        model.settings = Some(ServerSettings::default());
        set_model(
            &mut model,
            json!({ "instanceId": "claudeAgent", "model": "haiku" }),
        );
        open(&mut model, "/a");
        model
    }

    fn set_model(model: &mut Model, chosen: Value) {
        model
            .settings
            .as_mut()
            .unwrap()
            .commit_message_model_selection = Some(serde_json::from_value(chosen).unwrap());
    }

    /// Shows `cwd`, with one changed file.
    fn open(model: &mut Model, cwd: &str) {
        model.panel.git = Default::default();
        model.panel.git.cwd = cwd.into();
        model.commits.workspace_changed();
        model.panel.git.local = Some(
            serde_json::from_value(json!({
                "isRepo": true, "hasPrimaryRemote": true, "isDefaultRef": true, "refName": "main",
                "hasWorkingTreeChanges": true,
                "workingTree": { "files": [{ "path": "a", "insertions": 1, "deletions": 0 }], "insertions": 1, "deletions": 0 }
            }))
            .unwrap(),
        );
    }

    fn go(model: &mut Model, event: Event) {
        let _ = crate::update::update(event, model);
    }

    fn write(model: &mut Model, subject: &str, description: &str) {
        go(
            model,
            Event::SetCommitSubject {
                text: subject.into(),
            },
        );
        go(
            model,
            Event::SetCommitDescription {
                text: description.into(),
            },
        );
    }

    fn act(model: &mut Model, action: &str) {
        go(
            model,
            Event::GitAction {
                action: action.into(),
            },
        );
    }

    fn pending(model: &Model, generation: bool) -> Option<Route> {
        model.rpc.routes().into_iter().find(|route| match route {
            Route::CommitMessage(_) => generation,
            Route::GitAction(_) => !generation,
            _ => false,
        })
    }

    fn exit(model: &mut Model, route: &Route, ok: bool, value: Value) {
        if let Some(id) = model.rpc.id_of(route) {
            model.rpc.forget(&id);
        }
        let route = route.clone();
        let _ = replies::handle(model, Reply::Exit { route, ok, value });
    }

    fn fail(model: &mut Model, route: &Route, detail: &str) {
        let error = json!({ "_tag": "TextGenerationError", "operation": "x", "detail": detail });
        exit(
            model,
            route,
            false,
            json!([{ "_tag": "Fail", "error": error }]),
        );
    }

    fn chunk(model: &mut Model, route: &Route, event: Value) {
        let _ = replies::handle(
            model,
            Reply::Chunk {
                id: "1".into(),
                route: route.clone(),
                values: vec![event],
            },
        );
    }

    fn failed_in(phase: Value) -> Value {
        json!({ "kind": "action_failed", "actionId": "x", "cwd": "/a", "action": "commit_push", "phase": phase, "message": "No." })
    }

    fn finished(commit: &str) -> Value {
        json!({ "kind": "action_finished", "actionId": "x", "cwd": "/a", "action": "commit", "result": {
            "action": "commit", "branch": { "status": "skipped_not_requested" }, "commit": { "status": commit },
            "push": { "status": "skipped_not_requested" }, "pr": { "status": "skipped_not_requested" },
            "toast": { "title": "Done", "cta": { "kind": "none" } } } })
    }

    fn texts(model: &Model) -> (String, String) {
        let view = view(model);
        (view.commit_subject, view.commit_description)
    }

    fn pair(subject: &str, description: &str) -> (String, String) {
        (subject.into(), description.into())
    }

    #[test]
    fn a_draft_stays_with_its_workspace_and_its_server() {
        let mut model = model();
        write(&mut model, "One\r\ntwo", "- a\n\n# b");
        assert_eq!(texts(&model), pair("One two", "- a\n\n# b"));
        open(&mut model, "/b");
        assert_eq!(texts(&model), pair("", ""));
        write(&mut model, "Other", "");
        open(&mut model, "/a");
        assert_eq!(texts(&model), pair("One two", "- a\n\n# b"));

        let before = view(&model).commit_revision;
        model.clear_server_state();
        model.active_env = Some("two".into());
        model.unpark();
        model.panel.git.cwd = "/a".into();
        assert_eq!(texts(&model), pair("", ""));
        assert_ne!(
            view(&model).commit_revision,
            before,
            "the fields load again"
        );
        let other = view(&model).commit_revision;
        model.clear_server_state();
        model.active_env = Some("one".into());
        model.unpark();
        model.panel.git.cwd = "/a".into();
        assert_eq!(texts(&model), pair("One two", "- a\n\n# b"));
        assert_ne!(view(&model).commit_revision, other);
    }

    #[test]
    fn generating_asks_before_it_replaces_and_locks_the_draft() {
        let mut model = model();
        write(&mut model, "Mine", "Text");
        go(&mut model, Event::GenerateCommitMessage);
        assert!(view(&model).commit_confirming && pending(&model, true).is_none());
        go(
            &mut model,
            Event::ConfirmCommitGeneration { replace: false },
        );
        assert!(!view(&model).commit_confirming && pending(&model, true).is_none());
        go(&mut model, Event::GenerateCommitMessage);
        go(&mut model, Event::ConfirmCommitGeneration { replace: true });

        let route = pending(&model, true).expect("a request");
        let shown = view(&model);
        assert_eq!(shown.commit_generating.as_deref(), Some("Claude · Haiku"));
        assert!(shown.commit_locked && !shown.can_commit && !shown.can_generate_commit);
        write(&mut model, "Typed", "Typed");
        for action in ["commit", "commit_push", "commit_push_pr"] {
            act(&mut model, action);
        }
        go(&mut model, Event::GenerateCommitMessage);
        assert_eq!(texts(&model), pair("Mine", "Text"));
        assert_eq!(model.rpc.routes().len(), 1);

        // The answer is the workspace's that asked, whichever one shows.
        let revision = shown.commit_revision;
        open(&mut model, "/b");
        assert!(view(&model).commit_generating.is_none());
        exit(
            &mut model,
            &route,
            true,
            json!({ "subject": "Written", "description": "" }),
        );
        assert_eq!(texts(&model), pair("", ""));
        open(&mut model, "/a");
        assert_eq!(texts(&model), pair("Written", ""));
        let shown = view(&model);
        assert!(shown.can_commit && shown.commit_revision > revision);
        exit(
            &mut model,
            &route,
            true,
            json!({ "subject": "Late", "description": "" }),
        );
        assert_eq!(texts(&model), pair("Written", ""), "an answer counts once");
    }

    #[test]
    fn a_failed_generation_keeps_the_text_and_can_be_tried_again() {
        let mut model = model();
        go(&mut model, Event::GenerateCommitMessage);
        let route = pending(&model, true).expect("nothing to lose: asked at once");
        fail(&mut model, &route, "Codex is busy.");
        let shown = view(&model);
        assert_eq!(shown.commit_error.as_deref(), Some("Codex is busy."));
        assert!(shown.can_generate_commit && model.toast.is_none());
        go(&mut model, Event::GenerateCommitMessage);
        assert_eq!(view(&model).commit_error, None);
        model.socket_lost_flags();
        let shown = view(&model);
        assert!(shown.commit_generating.is_none() && !shown.commit_locked);
        assert!(shown.commit_error.unwrap().contains("connection dropped"));
    }

    #[test]
    fn generate_says_what_it_lacks() {
        let mut model = model();
        model.panel.git.local = None;
        assert!(
            view(&model)
                .commit_generate_hint
                .unwrap()
                .contains("no changes")
        );
        set_model(&mut model, Value::Null);
        let shown = view(&model);
        assert!(shown.commit_generate_offered && !shown.can_generate_commit);
        assert!(shown.commit_generate_hint.unwrap().contains("Settings"));
        let env = model.environment.as_mut().unwrap();
        env.capabilities.commit_message_generation = None;
        let shown = view(&model);
        assert!(!shown.commit_generate_offered && shown.commit_generate_hint.is_none());
        assert!(setting_fields(&model).is_empty());
    }

    #[test]
    fn a_draft_goes_once_its_commit_exists() {
        let mut model = model();
        act(&mut model, "commit");
        assert!(pending(&model, false).is_none());
        assert_eq!(
            view(&model).commit_error.as_deref(),
            Some("A commit needs a subject.")
        );

        for (event, kept) in [
            (failed_in(Value::Null), true),
            (failed_in(json!("commit")), true),
            (finished("skipped_no_changes"), true),
            (failed_in(json!("push")), false),
            (failed_in(json!("pr")), false),
            (finished("created"), false),
        ] {
            write(&mut model, "Fix", "Why");
            act(&mut model, "commit_push");
            let route = pending(&model, false).expect("an action");
            write(&mut model, "Typed", "");
            assert!(view(&model).commit_locked);
            chunk(&mut model, &route, event.clone());
            let left = if kept {
                pair("Fix", "Why")
            } else {
                pair("", "")
            };
            assert_eq!(texts(&model), left, "{event}");
            assert!(!view(&model).commit_locked);
            exit(&mut model, &route, true, Value::Null);
            assert_eq!(texts(&model), left, "{event}");
        }

        // A push commits nothing.
        write(&mut model, "Fix", "Why");
        act(&mut model, "push");
        let route = pending(&model, false).expect("a push");
        chunk(&mut model, &route, failed_in(json!("push")));
        exit(&mut model, &route, true, Value::Null);
        assert_eq!(texts(&model), pair("Fix", "Why"));
    }

    #[test]
    fn an_action_settles_its_own_workspace() {
        let mut model = model();
        write(&mut model, "Fix", "");
        act(&mut model, "commit");
        let route = pending(&model, false).unwrap();
        open(&mut model, "/b");
        write(&mut model, "Other", "");
        assert!(view(&model).can_commit);
        chunk(&mut model, &route, failed_in(json!("commit")));
        assert_eq!(model.panel.git.error, None);
        assert!(model.panel.git.progress.is_empty());
        open(&mut model, "/a");
        assert_eq!(view(&model).commit_error.as_deref(), Some("No."));
        assert_eq!(texts(&model), pair("Fix", ""));

        act(&mut model, "commit");
        model.socket_lost_flags();
        assert_eq!(texts(&model), pair("Fix", ""));
        assert!(
            view(&model)
                .commit_error
                .unwrap()
                .contains("Check whether it was made")
        );
    }

    fn rows(model: &Model) -> Vec<(String, Vec<(String, String)>)> {
        setting_fields(model)
            .into_iter()
            .map(|f| {
                (
                    f.text_value,
                    f.choices.into_iter().map(|c| (c.value, c.label)).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn the_setting_names_an_agent_and_one_of_its_models() {
        let mut model = model();
        let of = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|(v, l)| ((*v).to_owned(), (*l).to_owned()))
                .collect()
        };
        let agents = [("", "None"), ("claudeAgent", "Claude")];
        let models = [
            ("opus", "Opus"),
            ("haiku", "Haiku"),
            ("deepseek@2:chat", "DeepSeek · Chat"),
        ];
        set_model(&mut model, Value::Null);
        assert_eq!(rows(&model), [(String::new(), of(&agents))]);

        let choose = |model: &mut Model, key: &str, value: &str| {
            go(
                model,
                Event::SetSettingText {
                    key: key.into(),
                    value: value.into(),
                },
            );
            serde_json::to_value(selection(model)).unwrap()
        };
        let picked = choose(&mut model, AGENT, "claudeAgent");
        assert_eq!(
            picked,
            json!({ "instanceId": "claudeAgent", "model": "haiku" })
        );
        assert_eq!(
            rows(&model),
            [
                ("claudeAgent".into(), of(&agents)),
                ("haiku".into(), of(&models))
            ]
        );
        let picked = choose(&mut model, MODEL, "deepseek@2:chat");
        assert_eq!(
            picked["modelService"],
            json!({ "id": "deepseek", "revision": 2 })
        );
        assert_eq!(
            choose(&mut model, AGENT, "claudeAgent"),
            picked,
            "the same agent"
        );
        assert_eq!(choose(&mut model, AGENT, ""), Value::Null);

        set_model(
            &mut model,
            json!({ "instanceId": "claudeAgent", "model": "small" }),
        );
        assert_eq!(rows(&model)[1].0, "haiku", "by an alias");
        set_model(
            &mut model,
            json!({ "instanceId": "claudeAgent", "model": "chat", "modelService": { "id": "deepseek", "revision": 1 } }),
        );
        let (value, choices) = rows(&model).remove(1);
        assert_eq!(value, "deepseek@1:chat");
        assert_eq!(choices.last().unwrap().1, "chat (unavailable)");
        set_model(&mut model, json!({ "instanceId": "gone", "model": "x" }));
        let shown = rows(&model);
        assert_eq!(shown[0].1.last().unwrap().1, "gone (unavailable)");
        assert_eq!(shown[1].1, of(&[("x", "x (unavailable)")]));
    }
}
