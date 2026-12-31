//! The agent MCP server:
//! the agents Domovoi runs reach this server back over Streamable HTTP at
//! `/mcp`, to read and message other threads of their project, delegate
//! tasks to child agents, schedule tasks, look up their project, ask the
//! user for a secret, link and watch pull requests, send attachments, show
//! HTML pages and messages in their thread, and use the server's browser.
//!
//! Each agent session gets a bearer token naming its thread (`session_for`);
//! a call acts as that thread, inside its project. Only connections from
//! this machine are served (never over iroh). `DOMOVOI_NO_AGENT_TOOLS=1` turns
//! the tools off for new sessions.
//!
//! MCP is JSON-RPC: the messages, the tool descriptions and what a tool
//! answers are JSON in MCP's shapes. The threads a tool reads are typed, and
//! so is the task a tool schedules.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the MCP wire: JSON-RPC messages, tool schemas, tool arguments and tool results; other tools' MCP config entries"
)]

use crate::orchestration::commands::{ACTIVE_RUN, Orchestrator};
use crate::state::AppState;
use domovoi_model::typed::command::MessageDispatch;
use domovoi_model::typed::{
    Actor, AppThread, ConversationMessage, CreationSource, MessageRole, Run, RunStatus,
    RuntimeRequestKind, RuntimeRequestStatus,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The MCP server's name as agents see it (Claude tools are `mcp__domovoi__*`).
pub const SERVER_NAME: &str = "domovoi";

/// The name the tool `name` has now. Until the server was `domovoi` it was
/// `t3`, and most of its tools `t3_…`: an agent resumed from then (or one
/// reading its own old transcript) still calls them so.
pub fn current_tool_name(name: &str) -> &str {
    let name = name
        .strip_prefix("mcp__t3__")
        .or_else(|| name.strip_prefix("mcp__domovoi__"))
        .unwrap_or(name);
    name.strip_prefix("t3_").unwrap_or(name)
}

/// `http://127.0.0.1:<port>/mcp`, once the server listens.
pub static ENDPOINT: OnceLock<String> = OnceLock::new();

fn tokens() -> &'static Mutex<HashMap<String, String>> {
    static T: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

pub fn enabled() -> bool {
    ENDPOINT.get().is_some()
        && std::env::var_os("DOMOVOI_NO_AGENT_TOOLS").is_none_or(|v| v.is_empty())
}

/// The endpoint and bearer token for an agent of `thread_id` (one token per
/// thread for the server's life), or `None` with the tools off.
pub fn session_for(thread_id: &str) -> Option<(String, String)> {
    if !enabled() {
        return None;
    }
    let mut t = tokens()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let token = match t.iter().find(|(_, tid)| *tid == thread_id) {
        Some((tok, _)) => tok.clone(),
        None => {
            let tok = format!("domovoi_mcp_{}", crate::util::new_uuid().replace('-', ""));
            t.insert(tok.clone(), thread_id.to_owned());
            tok
        }
    };
    Some((ENDPOINT.get()?.clone(), token))
}

fn thread_for(token: &str) -> Option<String> {
    tokens()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(token)
        .cloned()
}

/// Codex thread config entries (`config` on `thread/start` / `thread/resume`).
pub fn codex_config(thread_id: &str) -> Option<Value> {
    let (url, token) = session_for(thread_id)?;
    Some(
        json!({ format!("mcp_servers.{SERVER_NAME}"): { "url": url, "http_headers": { "Authorization": format!("Bearer {token}") }, "tool_timeout_sec": 3900 } }),
    )
}

mod artifacts;
mod attachments;
mod bots;
pub mod bridge;
mod environments;
pub mod forward;
mod html;
mod issues;
mod message;
mod preview;
mod pull_requests;
pub mod schema_filter;
mod schema_repair;
mod secrets;
pub(crate) mod tasks;
pub(crate) use tasks::{provider_rows, resolve_model, stop_task, task_report};
mod threads;
mod worktree;

/// A tool's description for `tools/list`: a strict schema, and whether it only reads.
pub(crate) fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    json!({
        "name": name, "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": !read_only },
    })
}

/// Schema pieces the toolkits share.
pub(crate) fn s(d: &str) -> Value {
    json!({ "type": "string", "description": d })
}
pub(crate) fn n(d: &str) -> Value {
    json!({ "type": "integer", "description": d })
}
pub(crate) fn b(d: &str) -> Value {
    json!({ "type": "boolean", "description": d })
}
pub(crate) fn one_of(values: &[&str], d: &str) -> Value {
    json!({ "type": "string", "enum": values, "description": d })
}
pub(crate) fn object(d: &str) -> Value {
    json!({ "type": "object", "description": d })
}

pub fn tools() -> Vec<Value> {
    let mut all = threads::tools();
    all.extend(tasks::tools());
    all.extend(worktree::tools());
    all.extend(artifacts::tools());
    all.extend(secrets::tools());
    all.extend(pull_requests::tools());
    all.extend(attachments::tools());
    all.extend(html::tools());
    all.extend(message::tools());
    all.extend(issues::tools());
    all.extend(environments::tools());
    all.extend(preview::tools());
    all.extend(bots::tools());
    all
}

/// Tools that only read; Claude runs these without asking.
pub fn read_only_tools() -> Vec<String> {
    tools()
        .into_iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) struct Caller {
    pub thread_id: String,
    pub thread: AppThread,
    pub project_id: String,
    /// The bot whose thread it is.
    pub bot: Option<domovoi_model::typed::Bot>,
}

type OutputSchema = serde_json::Map<String, Value>;

/// What `outputSchema` is for, in the tools that take one.
pub(crate) const OUTPUT_SCHEMA: &str = "A JSON Schema for the result you want back as data (at most 32000 characters): its last turn must return a value that fits, and you get it as `result`.";

/// The schema a tool was given, or why it is none.
pub(crate) fn output_schema(args: &Value) -> Result<Option<OutputSchema>, String> {
    match &args["outputSchema"] {
        Value::Null => Ok(None),
        Value::Object(schema) => {
            crate::run_output::check_schema(schema)?;
            Ok(Some(schema.clone()))
        }
        _ => Err("outputSchema is a JSON Schema object.".into()),
    }
}

/// A tool call: who calls, with what.
pub(crate) struct Call<'a> {
    pub state: &'a Arc<AppState>,
    pub caller: &'a Caller,
    pub args: &'a Value,
}

impl Call<'_> {
    pub fn str(&self, k: &str) -> Option<String> {
        self.args[k]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }
    pub fn output_schema(&self) -> Result<Option<OutputSchema>, String> {
        output_schema(self.args)
    }
    /// The title asked for: its first line, as titles are one.
    pub fn title(&self) -> Option<String> {
        self.str("title")
            .map(|title| crate::util::first_line(&title).to_owned())
    }
    pub fn required(&self, k: &str) -> Result<String, String> {
        self.str(k).ok_or_else(|| format!("{k} is required."))
    }
    pub fn flag(&self, k: &str) -> bool {
        self.args[k] == true
    }
    pub fn limit(&self, default: u64, max: u64) -> usize {
        self.args["limit"].as_u64().unwrap_or(default).clamp(1, max) as usize
    }
    pub fn store(&self) -> &crate::store::Store {
        &self.state.store
    }
    pub fn orch(&self) -> &Arc<Orchestrator> {
        &self.state.orchestrator
    }
    /// The thread `threadId` names, the caller's own when it names none.
    pub fn thread(&self) -> Result<(String, AppThread), String> {
        match self.str("threadId") {
            None => Ok((self.caller.thread_id.clone(), self.caller.thread.clone())),
            Some(id) if id == self.caller.thread_id => Ok((id, self.caller.thread.clone())),
            Some(id) => self.caller.peer(self.store(), &id).map(|t| (id, t)),
        }
    }
    /// A command id: from `clientRequestId`, so a retried call is one change; else new.
    pub fn command_id(&self, kind: &str) -> String {
        match self.str("clientRequestId") {
            Some(key) => format!("mcp-{kind}:{}:{key}", self.caller.thread_id),
            None => format!("mcp-{kind}:{}", crate::util::new_uuid()),
        }
    }
    /// Whether a person is behind the caller's work: its thread's run at
    /// work now is one they sent, or one an agent started for theirs
    /// (`Run::attended`). What the agent starts in turn is attended alike.
    pub fn attended(&self) -> bool {
        let runs = self
            .store()
            .records::<Run>(&self.caller.thread_id)
            .unwrap_or_default();
        let at_work = runs
            .iter()
            .filter(|run| {
                matches!(
                    run.status,
                    RunStatus::Preparing
                        | RunStatus::Starting
                        | RunStatus::Running
                        | RunStatus::Waiting
                )
            })
            .max_by_key(|run| run.ordinal);
        at_work.is_some_and(|run| run.attended == Some(true))
    }
    /// Dispatches an orchestration command given as its wire JSON. A message
    /// it sends is attended as the caller's own run is.
    pub async fn dispatch(&self, mut command: Value) -> Result<Value, String> {
        if command["type"] == "message.dispatch"
            && let Some(fields) = command.as_object_mut()
        {
            for of_the_server in ["attended", "planAllowed", "runOn"] {
                fields.remove(of_the_server);
            }
            if self.attended() {
                fields.insert("attended".into(), Value::Bool(true));
            }
        }
        let done = crate::rpc::shell::dispatch_command(self.orch(), command)
            .await
            .map_err(|e| e.to_string())?;
        Ok(serde_json::to_value(done).unwrap_or(Value::Null))
    }
    pub fn project_folder(&self) -> Option<String> {
        self.store()
            .get_project(&self.caller.project_id)
            .ok()
            .flatten()
            .map(|p| p.workspace_root)
    }
}

/// A tool answers `{ FULL_RESULT: <CallToolResult> }` when its result is not
/// only JSON text (a screenshot is image content).
pub(crate) const FULL_RESULT: &str = "_mcpCallToolResult";

/// The `tools/call` result for what a tool answered.
fn finished(v: Value) -> Value {
    match v {
        Value::Object(mut m) if m.contains_key(FULL_RESULT) => {
            m.remove(FULL_RESULT).unwrap_or(Value::Null)
        }
        v => text_result(v),
    }
}

pub(crate) fn text_result(v: Value) -> Value {
    json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }], "structuredContent": v })
}

pub(crate) fn tool_error(message: impl Into<String>) -> Value {
    json!({ "content": [{ "type": "text", "text": message.into() }], "isError": true })
}

/// The thread's messages in the order they were written.
pub(crate) fn by_time(messages: &[Arc<ConversationMessage>]) -> Vec<&ConversationMessage> {
    let mut messages: Vec<&ConversationMessage> =
        messages.iter().map(|message| &**message).collect();
    messages.sort_by(|a, b| a.created_at.as_str().cmp(b.created_at.as_str()));
    messages
}

pub(crate) fn latest_reply(messages: &[Arc<ConversationMessage>]) -> Option<String> {
    by_time(messages)
        .into_iter()
        .rfind(|m| m.role == MessageRole::Assistant && !m.text.trim().is_empty())
        .map(|m| m.text.clone())
}

/// `working` while a run is active or queued; else the latest run's outcome.
pub(crate) fn work_status(runs: &[Arc<Run>]) -> &'static str {
    if runs
        .iter()
        .any(|run| run.status == RunStatus::Queued || ACTIVE_RUN.contains(&run.status.as_str()))
    {
        return "working";
    }
    match runs
        .iter()
        .max_by_key(|run| run.ordinal)
        .map(|run| &run.status)
    {
        Some(RunStatus::Failed) => "failed",
        Some(RunStatus::Interrupted | RunStatus::Cancelled) => "stopped",
        Some(_) => "result_available",
        None => "idle",
    }
}

/// What a thread waits on a person for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    pub question: bool,
    pub approval: bool,
}

/// Told to an agent beside what a thread waits on.
pub(crate) const ANSWER_IT: &str =
    "It waits on a request: answer it with pending_request, or tell the user.";

pub(crate) fn waits_on(store: &crate::store::Store, id: &str) -> Result<Asked, String> {
    let mut asked = Asked::default();
    for request in store
        .records::<domovoi_model::typed::RuntimeRequest>(id)
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|request| request.status == RuntimeRequestStatus::Pending)
    {
        if request.kind == RuntimeRequestKind::UserInput {
            asked.question = true;
        } else {
            asked.approval = true;
        }
    }
    Ok(asked)
}

/// The thread's run in progress, if one is.
pub(crate) fn active_run(runs: &[Arc<Run>]) -> Option<&Run> {
    runs.iter()
        .filter(|run| ACTIVE_RUN.contains(&run.status.as_str()))
        .max_by_key(|run| run.ordinal)
        .map(|run| &**run)
}

impl Caller {
    /// The project the caller works on: a bot's is the one it is linked to,
    /// for its own folder holds no repository.
    pub(crate) fn work_project(&self) -> &str {
        self.bot
            .as_ref()
            .and_then(|bot| bot.project_id.as_ref())
            .map_or(self.project_id.as_str(), |linked| linked.as_str())
    }

    /// Its own project, and the one it works on when that is another.
    pub(crate) fn projects(&self) -> Vec<String> {
        let mut projects = vec![self.project_id.clone()];
        if self.work_project() != self.project_id {
            projects.push(self.work_project().to_owned());
        }
        projects
    }

    /// Whether the caller may see and act on `t`: a thread of its project, and
    /// for a bot those of its linked project and the work it handed over.
    pub(crate) fn reaches(&self, store: &crate::store::Store, t: &AppThread) -> bool {
        if t.project_id.as_str() == self.project_id {
            return true;
        }
        let Some(bot) = &self.bot else {
            return false;
        };
        t.project_id.as_str() == self.work_project()
            || t.delegated_from
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|from| {
                    crate::bots::workspace::of_thread(store, from.thread_id.as_str())
                        .is_ok_and(|by| by.is_some_and(|by| by.id == bot.id))
                })
    }

    /// A thread the caller may act on, not deleted.
    pub(crate) fn peer(&self, store: &crate::store::Store, id: &str) -> Result<AppThread, String> {
        let t = store
            .app_thread(id)
            .ok()
            .flatten()
            .filter(|t| t.deleted_at.is_none())
            .ok_or_else(|| format!("No thread {id}."))?;
        if !self.reaches(store, &t) {
            return Err(format!("Thread {id} is not in this project."));
        }
        Ok(t)
    }
}

/// Whether the session's agent is one whose turns wait for the commands it left running.
fn waits_for_commands(state: &AppState, token: &str) -> bool {
    thread_for(token)
        .and_then(|id| state.store.app_thread(&id).ok().flatten())
        .is_some_and(|thread| {
            let instance = thread.model_selection.instance_id;
            crate::adapters::waits_for_commands(
                &crate::orchestration::commands::driver_for_instance(instance.as_str()),
            )
        })
}

async fn call_tool(
    state: &Arc<AppState>,
    caller: &Caller,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    if caller
        .thread
        .machine_handoff
        .as_ref()
        .is_some_and(|handoff| handoff.locked())
        && !read_only_tools().iter().any(|tool| tool == name)
    {
        return Err("This thread is read-only while moving or after it has moved.".into());
    }
    let args = &with_mentioned_thread(state, args);
    let call = Call {
        state,
        caller,
        args,
    };
    // A call naming a linked environment goes there (`PeerForwarding`).
    if let Some(answer) = environments::forwarded(&call, name).await {
        return answer;
    }
    if let Some(answer) = threads::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = tasks::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = worktree::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = artifacts::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = bots::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = secrets::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = pull_requests::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = attachments::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = html::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = message::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = issues::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = environments::call(&call, name).await {
        return answer;
    }
    if let Some(answer) = preview::call(&call, name).await {
        return answer;
    }
    Err(format!("Unknown tool {name}."))
}

/// `args` with a `threadId` copied from a `thread:` mention
/// (`domovoi_model::mentions`) made the id of the thread it names: the
/// token is the id with `thread:` put before it unless it starts with that.
fn with_mentioned_thread(state: &AppState, args: &Value) -> Value {
    let mut args = args.clone();
    let Some(id) = args["threadId"].as_str() else {
        return args;
    };
    let here = |id: &str| state.store.app_thread(id).ok().flatten().is_some();
    if here(id)
        || args["environmentId"]
            .as_str()
            .is_some_and(|e| e != state.environment.environment_id)
    {
        return args;
    }
    let candidates = match id.strip_prefix("thread:") {
        Some(reference) => domovoi_model::mentions::thread_ids(reference).to_vec(),
        None => vec![domovoi_model::mentions::format_thread_mention(id)],
    };
    if let Some(found) = candidates.into_iter().find(|c| c != id && here(c)) {
        args["threadId"] = json!(found);
    }
    args
}

/// One JSON-RPC message from an agent; `None` for a notification (no reply).
pub async fn handle(state: &Arc<AppState>, token: &str, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg["method"].as_str().unwrap_or_default();
    let ok = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    let err = |code: i64, m: &str| {
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }))
    };
    match method {
        "initialize" => ok(json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "domovoi-server", "title": "Domovoi", "version": crate::wire::environment::SERVER_VERSION },
            "instructions": crate::agent_instructions::MCP_SUMMARY,
        })),
        "ping" => ok(json!({})),
        "tools/list" => {
            let mut tools = tools();
            if !waits_for_commands(state, token) {
                tools.retain(|tool| tool["name"] != tasks::BACKGROUND_WAIT);
            }
            ok(json!({ "tools": tools }))
        }
        "tools/call" => {
            let Some(thread_id) = thread_for(token) else {
                return err(-32001, "Unknown session.");
            };
            let Some(thread) = state
                .store
                .app_thread(&thread_id)
                .ok()
                .flatten()
                .filter(|t| t.deleted_at.is_none())
            else {
                return err(-32001, "This thread is gone.");
            };
            let caller = Caller {
                project_id: thread.project_id.as_str().to_owned(),
                bot: crate::bots::workspace::of_thread(&state.store, &thread_id)
                    .ok()
                    .flatten(),
                thread_id,
                thread,
            };
            let name = current_tool_name(msg["params"]["name"].as_str().unwrap_or_default());
            let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
            ok(match call_tool(state, &caller, name, &args).await {
                Ok(v) => finished(v),
                Err(m) => tool_error(m),
            })
        }
        _ => err(-32601, &format!("Method {method} not found.")),
    }
}

/// Whether a bearer token is one this server issued.
pub fn known_token(token: &str) -> bool {
    thread_for(token).is_some()
}

/// The message a delegating thread gets when its task settles.
pub fn completion_message(
    task_title: &str,
    task_id: &str,
    status: &str,
    reply: Option<&str>,
    result: Option<&Run>,
) -> String {
    let outcome = match status {
        "result_available" => "finished",
        "failed" => "failed",
        _ => "stopped",
    };
    let mut m = format!("Delegated task \"{task_title}\" ({task_id}) {outcome}.");
    if let Some(r) = reply.map(str::trim).filter(|r| !r.is_empty()) {
        m.push_str("\n\nIts last reply:\n");
        m.push_str(&r.chars().take(20_000).collect::<String>());
    }
    if let Some(run) = result.filter(|run| run.output_schema.is_some()) {
        match &run.output {
            Some(output) => m.push_str(&format!("\n\nIts result:\n```json\n{}\n```", output.value)),
            None => m.push_str("\n\nIt returned no result that fits your `outputSchema`."),
        }
    }
    m
}

/// After a run of `thread_id` settles: a delegated task with nothing left
/// to do tells the thread that delegated it, once per run.
pub async fn deliver_completion(orch: &Orchestrator, thread_id: &str, run_id: &str) {
    let store = orch.store();
    let Ok(Some(t)) = store.app_thread(thread_id) else {
        return;
    };
    // A task a linked machine delegated reports there: that machine reads it.
    let Some(parent) = t
        .delegated_from
        .as_ref()
        .and_then(Option::as_ref)
        .map(|from| from.thread_id.as_str().to_owned())
        .filter(|parent| matches!(store.app_thread(parent), Ok(Some(_))))
    else {
        return;
    };
    let Ok(runs) = store.records::<Run>(thread_id) else {
        return;
    };
    let status = work_status(&runs);
    if status == "working" {
        return;
    }
    let Ok(messages) = store.records::<ConversationMessage>(thread_id) else {
        return;
    };
    let text = completion_message(
        &t.title,
        thread_id,
        status,
        latest_reply(&messages).as_deref(),
        runs.iter().max_by_key(|run| run.ordinal).map(|run| &**run),
    );
    // The task was delegated for someone's run or for nobody's: its report continues that.
    let attended = runs
        .iter()
        .find(|run| run.id.as_str() == run_id)
        .and_then(|run| run.attended);
    if let Err(err) = report_to_parent(orch, &parent, run_id, Some(thread_id), text, attended).await
    {
        tracing::info!(%thread_id, "delegated task completion not delivered: {err}");
    }
}

/// Posts a delegated task's outcome into the thread that delegated it, once
/// per `key` (the child's run here, the task on a linked machine), and
/// continues that thread's work.
pub async fn report_to_parent(
    orch: &Orchestrator,
    parent: &str,
    key: &str,
    sender: Option<&str>,
    text: String,
    attended: Option<bool>,
) -> Result<(), String> {
    let mid = format!(
        "message:delegated-completion:{}",
        crate::orchestration::events::enc(key)
    );
    let mut report = MessageDispatch::new(
        format!("delegated-completion:{key}"),
        parent,
        mid,
        text,
        Actor::System,
        CreationSource::Server,
    );
    report.sender_thread_id = sender.map(Into::into);
    report.attended = attended;
    crate::claude_acp::background::send(orch, report).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_have_strict_schemas_and_completions_read_well() {
        let tools = tools();
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"
            && t["inputSchema"]["additionalProperties"] == false));
        let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "each tool once");
        // Every property a tool lists as required is one it has.
        for t in &tools {
            for r in t["inputSchema"]["required"].as_array().unwrap() {
                assert!(
                    t["inputSchema"]["properties"]
                        .get(r.as_str().unwrap())
                        .is_some(),
                    "{}: {r}",
                    t["name"]
                );
            }
        }
        for name in [
            "thread_list",
            "thread_read",
            "thread_wait",
            "task_status",
            "project_info",
            "orchestrator_capabilities",
            "worktree_status",
            "list_scheduled_tasks",
        ] {
            assert!(read_only_tools().iter().any(|t| t == name), "{name}");
        }
        let m = completion_message(
            "Fix tests",
            "t9",
            "result_available",
            Some("All green."),
            None,
        );
        assert!(
            m.starts_with("Delegated task \"Fix tests\" (t9) finished.")
                && m.ends_with("All green.")
        );
        assert!(completion_message("x", "t", "failed", None, None).ends_with("failed."));
    }
}
