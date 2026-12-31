//! The MCP servers and skill switches every agent gets: the Tools settings
//! with their editor and import, and a thread's own switches, shared by
//! every client.
//!
//! A sensitive value never enters the model: it travels only in the event
//! that saves it, and from there in that request.

#![expect(
    clippy::disallowed_types,
    reason = "replies of the tools.* routes arrive as JSON"
)]

use crate::model::{Connection, Model};
use crate::requests;
use crate::rpc::Route;
use crate::update::{Cmd, call, command_id};
use crate::view::{
    ChoiceView, ThreadToolRowView, ThreadToolsView, ToolEditorView, ToolImportRowView,
    ToolServerRowView, ToolSignInView, ToolSkillRowView, ToolVariableView, ToolsView,
};
use crate::{ToolServerDraft, ToolVariableDraft};
use crux_core::{Command, render::render};
use domovoi_model::typed::command::ThreadToolOverrideSet;
use domovoi_model::typed::{
    AgentMcpServer, AgentMcpServers, AgentToolKind, AgentToolRow, AgentToolSettings,
    AgentToolsList, AgentToolsListInput, McpAuthState, McpServerAuthInput, McpServerAuths,
    McpServerEntry, McpServerRef, McpServerRemoveInput, McpServerSaveInput, McpSignInAnswer,
    McpSignInStarted, McpTransport, McpVariable, ProjectId, SkillSwitchInput,
};
use serde_json::Value;
use std::collections::BTreeMap;

/// What clients are told about where the values go.
const VALUES_NOTE: &str = "Sensitive values stay on the server and go only to the agent's process. Write ${NAME} to take a value from the server's environment.";

#[derive(Default)]
pub struct State {
    settings: Option<AgentToolSettings>,
    /// The project whose settings are shown; `None` for all projects.
    scope: Option<ProjectId>,
    /// Servers and skills in `scope`.
    list: AgentToolsList,
    editor: Option<Editor>,
    /// What the agents' own files name, while the import is open.
    import: Option<Vec<AgentMcpServer>>,
    importing: bool,
    /// Which servers in `scope` ask for a sign-in.
    auth: BTreeMap<String, McpAuthState>,
    sign_in: Option<SignIn>,
    attempt: u64,
    thread: ThreadState,
}

/// One sign-in at a time: another replaces it.
struct SignIn {
    attempt: u64,
    name: String,
    url: String,
    error: String,
    /// Over, with `error` to read.
    ended: bool,
}

struct Editor {
    attempt: u64,
    /// The name it is saved under now.
    previous: Option<String>,
    name: String,
    enabled: bool,
    transport: McpTransport,
    oauth_client_id: String,
    notes: Vec<String>,
    saving: bool,
    error: String,
}

#[derive(Default)]
struct ThreadState {
    /// The thread the sheet is open for.
    id: Option<String>,
    list: Option<AgentToolsList>,
    error: String,
}

fn empty_stdio() -> McpTransport {
    McpTransport::Stdio {
        command: String::new(),
        args: vec![],
        env: vec![],
    }
}

impl State {
    /// The servers defined in the scope shown.
    fn entry(&self, name: &str) -> Option<&McpServerEntry> {
        let settings = self.settings.as_ref()?;
        match &self.scope {
            Some(project) => settings.projects.get(project)?.mcp_servers.get(name),
            None => settings.mcp_servers.get(name),
        }
    }

    fn edit(
        &mut self,
        previous: Option<String>,
        name: String,
        enabled: bool,
        transport: McpTransport,
        notes: Vec<String>,
    ) {
        self.attempt += 1;
        self.editor = Some(Editor {
            attempt: self.attempt,
            previous,
            name,
            enabled,
            transport,
            oauth_client_id: String::new(),
            notes,
            saving: false,
            error: String::new(),
        });
    }
}

fn list(model: &mut Model) -> Cmd {
    let scope = model.agent_tools.scope.clone();
    let input = AgentToolsListInput {
        thread_id: None,
        project_id: scope.clone(),
    };
    let shown = scope.as_ref().map(|id| id.as_str().to_owned());
    let listed = call(
        model,
        requests::tools_list(&input),
        Route::ToolsList(shown.clone()),
    );
    if !model.supports_mcp_sign_in {
        return listed;
    }
    let input = McpServerAuthInput { project_id: scope };
    let asked = call(
        model,
        requests::tools_server_auth(&input),
        Route::ToolsAuth(shown),
    );
    listed.and(asked)
}

fn server_ref(model: &Model, name: String) -> McpServerRef {
    McpServerRef {
        project_id: model.agent_tools.scope.clone(),
        name,
    }
}

/// The Tools settings were opened.
pub fn load(model: &mut Model) -> Cmd {
    if !model.supports_agent_tools {
        return Command::done();
    }
    let settings = call(model, requests::tools_settings(), Route::ToolsSettings);
    settings.and(list(model)).and(render())
}

fn save(model: &mut Model, name: String, server: McpServerEntry) -> Cmd {
    let input = McpServerSaveInput {
        project_id: model.agent_tools.scope.clone(),
        name,
        previous_name: None,
        server,
    };
    call(
        model,
        requests::tools_save_server(&input),
        Route::ToolsChanged,
    )
}

/// An action in the Tools settings, on the server or skill `name`:
/// `scope` (`value`: a project, or nothing for all), `add`, `edit`, `close`,
/// `switch` and `skill` (`value`: `on`, `off` or `default`), `remove`,
/// `import` (`name` empty: list what the agents' own files have), `signIn`,
/// `completeSignIn` (`value`: the address a browser ended on), `cancelSignIn`
/// and `signOut`.
pub fn act(model: &mut Model, action: &str, name: String, value: &str) -> Cmd {
    let tools = &mut model.agent_tools;
    match action {
        "scope" => {
            tools.scope = (!value.is_empty()).then(|| value.into());
            tools.list = AgentToolsList::default();
            tools.auth.clear();
            tools.sign_in = None;
            tools.editor = None;
            tools.import = None;
            return list(model).and(render());
        }
        "add" => tools.edit(None, String::new(), true, empty_stdio(), vec![]),
        "edit" => {
            let Some(entry) = tools.entry(&name).cloned() else {
                return Command::done();
            };
            let Some(transport) = entry.transport else {
                return Command::done();
            };
            tools.edit(Some(name.clone()), name, entry.enabled, transport, vec![]);
            if let Some(editor) = &mut tools.editor {
                editor.oauth_client_id = entry.oauth_client_id.unwrap_or_default();
            }
        }
        "close" => {
            if tools.editor.take().is_none() {
                tools.import = None;
            }
        }
        "switch" => {
            if value == "default" {
                // Only a project follows something else.
                return if tools.scope.is_some()
                    && tools
                        .entry(&name)
                        .is_some_and(|entry| entry.transport.is_none())
                {
                    remove(model, name)
                } else {
                    Command::done()
                };
            }
            let held = tools.entry(&name);
            let entry = McpServerEntry {
                enabled: value == "on",
                transport: held.and_then(|entry| entry.transport.clone()),
                oauth_client_id: held.and_then(|entry| entry.oauth_client_id.clone()),
            };
            return save(model, name, entry);
        }
        "remove" => return remove(model, name),
        "signIn" => {
            tools.attempt += 1;
            let attempt = tools.attempt;
            tools.sign_in = Some(SignIn {
                attempt,
                name: name.clone(),
                url: String::new(),
                error: String::new(),
                ended: false,
            });
            let input = server_ref(model, name);
            let route = Route::ToolsSignIn(attempt);
            return call(model, requests::tools_sign_in(&input), route).and(render());
        }
        "completeSignIn" => {
            let Some(sign_in) = tools
                .sign_in
                .as_mut()
                .filter(|sign_in| sign_in.name == name && !sign_in.ended)
            else {
                return Command::done();
            };
            if value.trim().is_empty() {
                return Command::done();
            }
            sign_in.error.clear();
            let route = Route::ToolsSignInPaste(sign_in.attempt);
            let input = McpSignInAnswer {
                project_id: tools.scope.clone(),
                name,
                address: value.trim().to_owned(),
            };
            return call(model, requests::tools_complete_sign_in(&input), route).and(render());
        }
        "cancelSignIn" => {
            // A failed one is only put away.
            let Some(sign_in) = tools.sign_in.take_if(|sign_in| sign_in.name == name) else {
                return Command::done();
            };
            if sign_in.ended {
                return render();
            }
            let input = server_ref(model, name);
            let request = requests::tools_cancel_sign_in(&input);
            return call(model, request, Route::ToolsSignedOut).and(render());
        }
        "signOut" => {
            let input = server_ref(model, name);
            let request = requests::tools_sign_out(&input);
            return call(model, request, Route::ToolsSignedOut);
        }
        "skill" => {
            let input = SkillSwitchInput {
                project_id: tools.scope.clone(),
                name,
                enabled: choice(value),
            };
            return call(
                model,
                requests::tools_set_skill(&input),
                Route::ToolsChanged,
            );
        }
        "import" if name.is_empty() => {
            tools.importing = true;
            tools.import = Some(vec![]);
            return call(
                model,
                requests::tools_agent_mcp_servers(),
                Route::ToolsImport,
            )
            .and(render());
        }
        "import" => {
            let Some(found) = tools
                .import
                .as_ref()
                .and_then(|found| found.iter().find(|server| server.name == name))
                .cloned()
            else {
                return Command::done();
            };
            let Some(transport) = found.transport else {
                return Command::done();
            };
            let mut notes = vec![];
            if transport
                .variables()
                .iter()
                .any(|variable| variable.sensitive && variable.value.is_empty())
            {
                notes.push(
                    "Enter the sensitive values: they were not copied from the agent's file."
                        .to_owned(),
                );
            }
            if !found.dropped.is_empty() {
                notes.push(format!("Not carried over: {}.", found.dropped.join(", ")));
            }
            tools.edit(None, found.name, true, transport, notes);
        }
        _ => return Command::done(),
    }
    render()
}

/// `on`, `off`, or anything else for what the settings say.
fn choice(value: &str) -> Option<bool> {
    match value {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn remove(model: &mut Model, name: String) -> Cmd {
    let input = McpServerRemoveInput {
        project_id: model.agent_tools.scope.clone(),
        name,
    };
    call(
        model,
        requests::tools_remove_server(&input),
        Route::ToolsChanged,
    )
}

fn variable(draft: &ToolVariableDraft) -> McpVariable {
    McpVariable {
        name: draft.name.trim().to_owned(),
        value: draft.value.clone(),
        sensitive: draft.sensitive,
        saved: draft.saved && draft.value.is_empty(),
    }
}

/// The editor's fields are sent to the server, which checks them.
pub fn save_draft(model: &mut Model, draft: ToolServerDraft) -> Cmd {
    let scope = model.agent_tools.scope.clone();
    let Some(editor) = &mut model.agent_tools.editor else {
        return Command::done();
    };
    if editor.saving {
        return Command::done();
    }
    // An empty row is one the user did not fill in.
    let variables: Vec<McpVariable> = draft
        .variables
        .iter()
        .filter(|row| !(row.name.trim().is_empty() && row.value.is_empty()))
        .map(variable)
        .collect();
    let transport = if draft.kind == "http" {
        McpTransport::Http {
            url: draft.url.trim().to_owned(),
            headers: variables,
        }
    } else {
        McpTransport::Stdio {
            command: draft.command.trim().to_owned(),
            args: draft
                .args
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned)
                .collect(),
            env: variables,
        }
    };
    // What was typed stays in the editor if the server refuses it, its
    // sensitive values aside: the client keeps those in its fields.
    let mut shown = transport.clone();
    for variable in shown.variables_mut() {
        if variable.sensitive {
            variable.value.clear();
        }
    }
    // Only an address signs in.
    let client_id = Some(draft.oauth_client_id.trim().to_owned())
        .filter(|id| !id.is_empty() && draft.kind == "http");
    editor.oauth_client_id = client_id.clone().unwrap_or_default();
    editor.name = draft.name.trim().to_owned();
    editor.transport = shown;
    editor.saving = true;
    editor.error.clear();
    let input = McpServerSaveInput {
        project_id: scope,
        name: editor.name.clone(),
        previous_name: editor.previous.clone(),
        server: McpServerEntry {
            enabled: editor.enabled,
            transport: Some(transport),
            oauth_client_id: client_id,
        },
    };
    let route = Route::ToolsSaved(editor.attempt);
    call(model, requests::tools_save_server(&input), route).and(render())
}

/// An action in a thread's Tools sheet: `open`, `close`, `server` or
/// `skill` (`value`: `on`, `off` or `default`).
pub fn act_in_thread(model: &mut Model, action: &str, name: String, value: &str) -> Cmd {
    let Some(thread) = model.selected_thread.clone() else {
        return Command::done();
    };
    let kind = match action {
        "open" => {
            model.agent_tools.thread = ThreadState {
                id: Some(thread.clone()),
                ..ThreadState::default()
            };
            return list_thread(model, thread).and(render());
        }
        "close" => {
            model.agent_tools.thread = ThreadState::default();
            return render();
        }
        "server" => AgentToolKind::McpServer,
        "skill" => AgentToolKind::Skill,
        _ => return Command::done(),
    };
    // Shown at once; the list that follows corrects it.
    let enabled = choice(value);
    let list = model.agent_tools.thread.list.as_mut();
    let rows = list.map(|list| match kind {
        AgentToolKind::McpServer => &mut list.mcp_servers,
        AgentToolKind::Skill => &mut list.skills,
    });
    if let Some(row) = rows.and_then(|rows| rows.iter_mut().find(|row| row.name == name)) {
        row.switched = enabled;
        row.enabled = enabled.unwrap_or(row.settings_enabled);
    }
    let switch = ThreadToolOverrideSet {
        command_id: command_id(),
        thread_id: thread.as_str().into(),
        kind,
        name,
        enabled,
    };
    let request = requests::orchestration_dispatch_command(switch.into());
    call(model, request, Route::ThreadToolSwitched(thread)).and(render())
}

fn list_thread(model: &mut Model, thread: String) -> Cmd {
    let input = AgentToolsListInput {
        thread_id: Some(thread.as_str().into()),
        project_id: None,
    };
    call(
        model,
        requests::tools_list(&input),
        Route::ThreadTools(thread),
    )
}

/// Nothing will answer what was asked: it can be asked again.
pub fn disconnected(model: &mut Model) {
    let tools = &mut model.agent_tools;
    if let Some(editor) = tools.editor.as_mut().filter(|editor| editor.saving) {
        editor.saving = false;
        editor.error = "The connection dropped. Save again.".to_owned();
    }
    if std::mem::take(&mut tools.importing) {
        tools.import = None;
    }
    tools.sign_in = None;
}

/// Whether `route` is one of this module's.
pub fn owns(route: &Route) -> bool {
    matches!(
        route,
        Route::ToolsSettings
            | Route::ToolsList(_)
            | Route::ToolsChanged
            | Route::ToolsSaved(_)
            | Route::ToolsImport
            | Route::ToolsAuth(_)
            | Route::ToolsSignIn(_)
            | Route::ToolsSignInWait(_)
            | Route::ToolsSignInPaste(_)
            | Route::ToolsSignedOut
            | Route::ThreadTools(_)
            | Route::ThreadToolSwitched(_)
    )
}

fn read<T: serde::de::DeserializeOwned>(model: &mut Model, value: Value) -> Option<T> {
    match serde_json::from_value(value) {
        Ok(read) => Some(read),
        Err(e) => {
            model.toast("error", format!("Could not read the tools: {e}"));
            None
        }
    }
}

pub fn answered(model: &mut Model, route: &Route, value: Value) -> Vec<Cmd> {
    match route {
        Route::ToolsSettings => {
            if let Some(settings) = read(model, value) {
                model.agent_tools.settings = Some(settings);
            }
        }
        Route::ToolsList(scope) => {
            let shown = model.agent_tools.scope.as_ref().map(ProjectId::as_str);
            if shown == scope.as_deref()
                && let Some(list) = read(model, value)
            {
                model.agent_tools.list = list;
            }
        }
        Route::ToolsChanged | Route::ToolsSaved(_) => {
            if let Some(settings) = read(model, value) {
                model.agent_tools.settings = Some(settings);
            }
            if let Route::ToolsSaved(attempt) = route
                && let Some(editor) = model
                    .agent_tools
                    .editor
                    .take_if(|editor| editor.attempt == *attempt)
            {
                if let Some(found) = &mut model.agent_tools.import {
                    found.retain(|server| server.name != editor.name);
                }
                model.toast(
                    "success",
                    format!("{} saved. Agents get it at their next turn.", editor.name),
                );
            }
            return vec![list(model), render()];
        }
        Route::ToolsAuth(scope) => {
            let shown = model.agent_tools.scope.as_ref().map(ProjectId::as_str);
            if shown == scope.as_deref()
                && let Some(auths) = read::<McpServerAuths>(model, value)
            {
                model.agent_tools.auth = auths.servers;
            }
        }
        Route::ToolsSignIn(attempt) => {
            let Some(started) = read::<McpSignInStarted>(model, value) else {
                return vec![render()];
            };
            let Some(sign_in) = current(model, *attempt) else {
                return vec![];
            };
            sign_in.url = started.url;
            let name = sign_in.name.clone();
            let input = server_ref(model, name);
            let request = requests::tools_await_sign_in(&input);
            let waits = call(model, request, Route::ToolsSignInWait(*attempt));
            return vec![waits, render()];
        }
        Route::ToolsSignInWait(attempt) => {
            if let Some(sign_in) = model
                .agent_tools
                .sign_in
                .take_if(|sign_in| sign_in.attempt == *attempt)
            {
                model.toast(
                    "success",
                    format!(
                        "Signed in to {}. Agents get it at their next turn.",
                        sign_in.name
                    ),
                );
                return vec![list(model), render()];
            }
            return vec![];
        }
        // The wait that follows says how it went.
        Route::ToolsSignInPaste(_) => {}
        Route::ToolsSignedOut => return vec![list(model), render()],
        Route::ToolsImport => {
            model.agent_tools.importing = false;
            if let Some(found) = read::<AgentMcpServers>(model, value)
                && model.agent_tools.import.is_some()
            {
                model.agent_tools.import = Some(found.servers);
            }
        }
        Route::ThreadTools(thread) => {
            if model.agent_tools.thread.id.as_ref() == Some(thread)
                && let Some(list) = read(model, value)
            {
                model.agent_tools.thread.list = Some(list);
                model.agent_tools.thread.error.clear();
            }
        }
        Route::ThreadToolSwitched(thread) => {
            if model.agent_tools.thread.id.as_ref() == Some(thread) {
                return vec![list_thread(model, thread.clone())];
            }
        }
        _ => {}
    }
    vec![render()]
}

/// The sign-in `attempt`, unless another has replaced it.
fn current(model: &mut Model, attempt: u64) -> Option<&mut SignIn> {
    let sign_in = model.agent_tools.sign_in.as_mut();
    sign_in.filter(|sign_in| sign_in.attempt == attempt)
}

pub fn failed(model: &mut Model, route: &Route, message: String) -> Vec<Cmd> {
    match route {
        // The rows say nothing about a sign-in then.
        Route::ToolsAuth(_) => return vec![],
        Route::ToolsSignIn(attempt) | Route::ToolsSignInWait(attempt) => {
            let Some(sign_in) = current(model, *attempt) else {
                return vec![];
            };
            (sign_in.url, sign_in.ended) = (String::new(), true);
            // A pasted address that failed it has said why already.
            if sign_in.error.is_empty() {
                sign_in.error = message;
            }
            return vec![render()];
        }
        Route::ToolsSignInPaste(attempt) => {
            let Some(sign_in) = current(model, *attempt) else {
                return vec![];
            };
            sign_in.error = message;
            return vec![render()];
        }
        _ => {}
    }
    let tools = &mut model.agent_tools;
    match route {
        Route::ToolsSaved(attempt) => {
            if let Some(editor) = tools.editor.as_mut().filter(|e| e.attempt == *attempt) {
                editor.saving = false;
                editor.error = message;
                return vec![render()];
            }
        }
        Route::ToolsImport => {
            tools.importing = false;
            tools.import = None;
        }
        Route::ThreadTools(thread) if tools.thread.id.as_ref() == Some(thread) => {
            tools.thread.error = message;
            return vec![render()];
        }
        Route::ThreadToolSwitched(thread) if tools.thread.id.as_ref() == Some(thread) => {
            // Back to what it is.
            let thread = thread.clone();
            model.toast("error", message);
            return vec![list_thread(model, thread), render()];
        }
        _ => {}
    }
    model.toast("error", message);
    vec![render()]
}

fn editor_view(editor: &Editor) -> ToolEditorView {
    let (kind, command, args, url) = match &editor.transport {
        McpTransport::Stdio { command, args, .. } => {
            ("stdio", command.clone(), args.join("\n"), String::new())
        }
        McpTransport::Http { url, .. } => ("http", String::new(), String::new(), url.clone()),
    };
    ToolEditorView {
        id: editor.attempt.to_string(),
        title: match &editor.previous {
            Some(name) => format!("Edit {name}"),
            None => "Add MCP Server".to_owned(),
        },
        name: editor.name.clone(),
        kind: kind.to_owned(),
        command,
        args,
        url,
        oauth_client_id: editor.oauth_client_id.clone(),
        variables: editor
            .transport
            .variables()
            .iter()
            .map(|v| ToolVariableView {
                name: v.name.clone(),
                value: v.value.clone(),
                sensitive: v.sensitive,
                saved: v.saved,
            })
            .collect(),
        notes: editor.notes.clone(),
        values_note: VALUES_NOTE.to_owned(),
        saving: editor.saving,
        error: editor.error.clone(),
    }
}

fn import_row(server: &AgentMcpServer) -> ToolImportRowView {
    let from = server
        .sources
        .iter()
        .map(|source| {
            let place = match &source.project {
                Some(project) => format!("{} ({project})", source.agent),
                None => source.agent.clone(),
            };
            if source.disabled {
                format!("{place}, off there")
            } else {
                place
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    ToolImportRowView {
        name: server.name.clone(),
        detail: server
            .transport
            .as_ref()
            .map(McpTransport::summary)
            .unwrap_or_default(),
        from,
        unsupported: server.unsupported.clone().unwrap_or_default(),
    }
}

pub fn view(model: &Model) -> ToolsView {
    let tools = &model.agent_tools;
    let mut scopes = vec![ChoiceView {
        value: String::new(),
        label: "All projects".to_owned(),
    }];
    scopes.extend(
        crate::sidebar::listed_projects(model)
            .filter(|project| project.archived_at.is_none())
            .map(|project| ChoiceView {
                value: project.id.as_str().to_owned(),
                label: project.title.clone(),
            }),
    );
    let own_skills = tools.scope.as_ref().and_then(|project| {
        let projects = &tools.settings.as_ref()?.projects;
        Some(&projects.get(project)?.skills)
    });
    let servers = tools
        .list
        .mcp_servers
        .iter()
        .map(|row| {
            let here = tools.entry(&row.name);
            let defined = here.is_some_and(|entry| entry.transport.is_some());
            let (auth, auth_label) = match tools.auth.get(&row.name) {
                Some(McpAuthState::Required) => ("required", "Sign-in needed"),
                Some(McpAuthState::SignedIn) => ("signedIn", "Signed in"),
                Some(McpAuthState::Expired) => ("expired", "Sign-in expired"),
                Some(McpAuthState::None) | None => ("", ""),
            };
            let sign_in = tools
                .sign_in
                .as_ref()
                .filter(|sign_in| sign_in.name == row.name)
                .map(|sign_in| ToolSignInView {
                    url: sign_in.url.clone(),
                    waiting: !sign_in.url.is_empty(),
                    error: sign_in.error.clone(),
                });
            ToolServerRowView {
                auth: auth.to_owned(),
                auth_label: auth_label.to_owned(),
                sign_in,
                name: row.name.clone(),
                detail: row.detail.clone(),
                enabled: row.settings_enabled,
                editable: defined,
                switched_here: here.is_some() && !defined,
                inherited: tools.scope.is_some() && !defined,
            }
        })
        .collect();
    let skills = tools
        .list
        .skills
        .iter()
        .map(|row| ToolSkillRowView {
            name: row.name.clone(),
            detail: row.detail.clone(),
            enabled: row.settings_enabled,
            switched_here: own_skills
                .is_some_and(|own| own.keys().any(|name| name.eq_ignore_ascii_case(&row.name))),
        })
        .collect();
    ToolsView {
        supported: model.supports_agent_tools,
        loaded: tools.settings.is_some(),
        scopes,
        scope: tools
            .scope
            .as_ref()
            .map(|id| id.as_str().to_owned())
            .unwrap_or_default(),
        servers,
        skills,
        editor: tools.editor.as_ref().map(editor_view),
        import_open: tools.import.is_some(),
        importing: tools.importing,
        imports: tools.import.iter().flatten().map(import_row).collect(),
    }
}

/// The thread's menu has Tools, and the sheet when it is open.
pub fn thread_view(model: &Model, thread_id: &str) -> Option<ThreadToolsView> {
    let thread = model.thread_shell(thread_id)?;
    if !model.supports_agent_tools
        || model.connection != Connection::Connected
        || thread.archived_at.is_some()
    {
        return None;
    }
    let state = &model.agent_tools.thread;
    if state.id.as_deref() != Some(thread_id) {
        return Some(ThreadToolsView::default());
    }
    let row = |row: &AgentToolRow| ThreadToolRowView {
        name: row.name.clone(),
        detail: row.detail.clone(),
        choice: match row.switched {
            Some(true) => "on",
            Some(false) => "off",
            None => "default",
        }
        .to_owned(),
        default_label: if row.settings_enabled {
            "Default (on)"
        } else {
            "Default (off)"
        }
        .to_owned(),
    };
    let list = state.list.as_ref();
    Some(ThreadToolsView {
        open: true,
        loaded: list.is_some(),
        servers: list.iter().flat_map(|l| &l.mcp_servers).map(row).collect(),
        skills: list.iter().flat_map(|l| &l.skills).map(row).collect(),
        error: state.error.clone(),
    })
}
