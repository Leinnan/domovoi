//! Agents that speak the Agent Client Protocol (t3code `provider-acp` and
//! `effect-acp`): newline-delimited JSON-RPC 2.0 over the agent's stdio,
//! one process per thread.
//!
//! - `initialize` (protocol 1), then `session/new` in the thread's folder,
//!   or `session/load` / `session/resume` of the thread's ACP session. An
//!   agent that needs signing in is sent `authenticate` with the instance's
//!   method (or its first agent-side one) and asked again.
//! - What the client offers is t3code's per flavor: an `acpRegistry` agent
//!   gets URL sign-ins (`elicitation.url`: shown on the instance's entry as
//!   `auth.action` until `server.acceptAcpRegistryUrlAuth`, 10 minutes at
//!   most; [`url_auth`]) and, for Devin alone, the client's terminals
//!   ([`super::acp_terminals`]: opened only when the runtime mode runs
//!   commands or a command was approved in the turn or for the session);
//!   Antigravity reads files of the thread's folder; no agent is offered
//!   `fs/write_text_file` or elicitation forms (t3code offers writes to none).
//! - Domovoi's MCP tools go along: over HTTP when the agent takes HTTP MCP
//!   servers, else through `domovoi-server acp-mcp-bridge` (stdio).
//! - `session/prompt` runs a turn; `session/update` notifications are its
//!   messages, thoughts, tool calls (a `terminal` content shown as what the
//!   terminal printed), plan and context use; `session/cancel` stops it.
//!   `session/request_permission` asks as an approval unless t3code's policy
//!   decides it (`acpPermissionDisposition`: reads, searches and thoughts are
//!   allowed; Supervised asks; auto-accept-edits allows edits; Auto and full
//!   access allow), as each flavor adjusts it.
//! - The model is the session's model option or `session/set_model`; plan
//!   mode is a mode whose id ends in `plan` or `architect`.
//! - A message sent during a turn waits for its end (t3code restarts the
//!   turn instead), except for Grok and Kiro, which take it natively.
//! - The first prompt of a session carries the instructions about Domovoi's
//!   tools (ACP has no system prompt field).
//!
//! Grok, Kiro and fx ([`crate::acp_cli`]) are flavors of this: each CLI's
//! launch, `initialize` and session `_meta`, its model, option and mode
//! writes ([`AcpSession::apply_cli_selection`]), its approval choices and
//! policy, and its native steer (Grok `_x.ai/interject`, taken once queued;
//! Kiro `_session/steer`, text only, taken once Kiro reports it read, the
//! note its model adds left out). Grok's `ask_user_question` is a question
//! form, its `exit_plan_mode` a proposed plan, and a `prompt_complete`
//! notification ends a prompt it never answered; its `session/load` counts
//! as loaded a second after the replay goes quiet. Kiro's cloud-config tool
//! call is not the turn's.
//!
//! Google's Antigravity (`antigravity` driver) is a flavor of this, after
//! t3code's `AntigravityAdapterV2`: its agent starts in the instance's own
//! profile and signs in at every launch ([`crate::antigravity::launch`]);
//! sessions resume rather than load (no history replay); the model is the
//! account's (an older id of a listed family still taken) and its thinking
//! level a model option; the session mode stays `default`, with approvals
//! answered from the thread's runtime mode; native questions are question
//! forms; the agent may read files of the thread's folder; a stop waits a
//! while for the agent to finish before it is killed.
//!
//! Limits: no steering of Antigravity (t3code sends it another
//! `session/prompt`); no client terminals for agents other than Devin, and a
//! terminal's folder is not held to the workspace (t3code's isn't); requests
//! an agent sends between turns are not answered, except about terminals.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the Agent Client Protocol's JSON-RPC messages, read and written as ACP agents send them"
)]

use super::turn::{Plan, Turn, TurnEnd, WindowUse, Work};
use super::{Control, TurnInput};
use crate::antigravity::activity::Activity;
use crate::antigravity::launch::SignIn;
use crate::claude_acp::mcp_sign_in::{self, McpSignIn};
use crate::jsonrpc::{Incoming, RpcClient};
use domovoi_model::typed::{
    BackgroundTaskKind, FileChangeDetail, OptionValue, PendingBackgroundTask, PlanStep,
    PlanStepStatus, ProviderRequestKind, ProviderSessionStatus, ProviderThreadStatus, ThreadId,
    TurnItemStatus,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, mpsc};

/// How long a stopped Antigravity turn may take to end before its agent is
/// killed (`DOMOVOI_ANTIGRAVITY_CANCEL_GRACE_MS` shortens it for tests).
fn cancel_grace() -> std::time::Duration {
    let ms = std::env::var("DOMOVOI_ANTIGRAVITY_CANCEL_GRACE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15_000);
    std::time::Duration::from_millis(ms)
}
/// How often Antigravity command logs and background subagents are polled.
fn antigravity_poll_interval() -> std::time::Duration {
    let ms = std::env::var("DOMOVOI_ANTIGRAVITY_POLL_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_000);
    std::time::Duration::from_millis(ms.max(20))
}
/// How long to wait for Antigravity to wake itself after its last background subagent finishes.
fn wake_start_deadline() -> std::time::Duration {
    let ms = std::env::var("DOMOVOI_ANTIGRAVITY_WAKE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15_000);
    std::time::Duration::from_millis(ms.max(50))
}
/// How long of quiet after Antigravity's wake-up activity ends (when DB settlement wasn't seen yet).
fn wake_settle_deadline() -> std::time::Duration {
    let ms = std::env::var("DOMOVOI_ANTIGRAVITY_SETTLE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4_000);
    std::time::Duration::from_millis(ms.max(50))
}
const INACTIVITY_ERROR: &str =
    "Domovoi stopped the Antigravity turn after its inactivity deadline passed without progress.";

fn inactivity_failure(turn: &Turn, cancellation: &str) -> (TurnEnd, Option<String>) {
    tracing::info!(thread = %turn.thread_id, run = %turn.run.id, cancellation, "Antigravity inactivity cancellation finished");
    (TurnEnd::Failed, Some(INACTIVITY_ERROR.to_owned()))
}

/// What starts an agent: the program, its arguments and environment.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// An instance's agent: a local command (`source: "local"`), or the
/// registry agent it names, installed (`crate::acp_registry`).
pub fn spawn_for(instance_id: &str) -> Result<Spawn, String> {
    let config = crate::providers::instance(instance_id)
        .ok_or_else(|| format!("No ACP instance {instance_id}."))?;
    let c = config.config.clone().unwrap_or(Value::Null);
    let mut spawn = if c["source"] == "local" || c["agentId"].as_str().is_none_or(str::is_empty) {
        let program = c["commandPath"]
            .as_str()
            .filter(|p| !p.trim().is_empty())
            .ok_or("The ACP agent has no command (commandPath).")?
            .to_owned();
        let args = c["commandArgs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Spawn {
            program,
            args,
            env: vec![],
        }
    } else {
        crate::acp_registry::installed_spawn(
            c["agentId"].as_str().unwrap_or_default(),
            c["distribution"].as_str(),
        )?
    };
    for v in config.environment.unwrap_or_default() {
        if let Some(value) = v.value {
            spawn.env.push((v.name, value));
        }
    }
    Ok(spawn)
}

/// The instance's authentication method, when its settings name one.
fn auth_method(instance_id: &str) -> Option<String> {
    crate::providers::instance(instance_id)?.config?["authMethodId"]
        .as_str()
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
}

const PROTOCOL_VERSION: u64 = 1;
/// The config option an agent's model is chosen with.
const MODEL_OPTION: &str = "model";

/// The commands an `available_commands_update` lists, deduplicated with `input.hint`.
fn listed_commands_detailed(u: &Value) -> Vec<domovoi_model::typed::ServerProviderSlashCommand> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in u["availableCommands"].as_array().into_iter().flatten() {
        let Some(name) = c["name"].as_str().map(|n| n.trim_start_matches('/').to_owned()) else {
            continue;
        };
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        let hint = c["input"]["hint"]
            .as_str()
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(|h| domovoi_model::typed::ServerProviderSlashCommandInput { hint: h.to_owned() });
        out.push(domovoi_model::typed::ServerProviderSlashCommand {
            name,
            description: c["description"].as_str().map(str::to_owned),
            input: hint,
        });
    }
    out
}

/// The commands an `available_commands_update` lists: (name, description).
fn listed_commands(u: &Value) -> Vec<(String, Option<String>)> {
    listed_commands_detailed(u)
        .into_iter()
        .map(|c| (c.name, c.description))
        .collect()
}

/// The client side of `initialize`: no file system or terminal of the
/// client's (a flavor adds what it serves, [`registry_initialize_params`]).
pub fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "domovoi", "title": "Domovoi", "version": crate::wire::environment::SERVER_VERSION },
    })
}

/// What an `acpRegistry` instance's agent is offered (t3code
/// `makeAcpRegistryAdapterV2`): URL sign-ins (`elicitation.url`), and
/// terminals for Devin, which runs its commands in the client's.
pub fn registry_initialize_params(devin: bool) -> Value {
    let mut params = initialize_params();
    params["clientCapabilities"]["elicitation"] = json!({ "url": {} });
    if devin {
        params["clientCapabilities"]["terminal"] = json!(true);
        params["clientCapabilities"]["_meta"] =
            json!({ "cognition.ai/subagentSupport": true, "cognition.ai/messageGrouping": true });
    }
    params
}

/// Whether an `acpRegistry` instance runs Devin (registry agent `devin`).
fn is_devin(instance_id: &str) -> bool {
    crate::providers::instance(instance_id)
        .and_then(|c| c.config)
        .is_some_and(|c| c["source"] != "local" && c["agentId"] == "devin")
}

/// Whether an error answer is ACP's "authentication required" (-32000).
fn auth_required(e: &crate::jsonrpc::RpcError) -> bool {
    match e {
        crate::jsonrpc::RpcError::Remote(v) => {
            v["code"] == -32000
                || v["message"]
                    .as_str()
                    .is_some_and(|m| m.to_lowercase().contains("auth"))
        }
        _ => false,
    }
}

/// The method `authenticate` is sent: the instance's, else the agent's first
/// that it carries out itself (`type` `agent`, or none).
fn pick_auth(methods: &Value, configured: Option<&str>) -> Option<String> {
    let methods = methods.as_array()?;
    if let Some(id) = configured {
        return methods
            .iter()
            .find(|m| m["id"] == id)
            .map(|_| id.to_owned());
    }
    methods
        .iter()
        .find(|m| m["type"].is_null() || m["type"] == "agent")
        .and_then(|m| m["id"].as_str().map(str::to_owned))
}

/// Domovoi's MCP tools and the user's servers as ACP `mcpServers`, and what
/// the agent cannot be given.
fn mcp_servers_for(input: &TurnInput, caps: &Value, unadvertised_http: bool) -> (Value, Vec<String>) {
    let http = unadvertised_http || caps["mcpCapabilities"]["http"] == true;
    let (servers, problems) = crate::agent_tools::agents::acp(&input.tools, http);
    let mut all = own_server(&input.thread_id, http);
    all.extend(servers);
    (Value::Array(all), problems)
}

fn mcp_servers(input: &TurnInput, caps: &Value) -> (Value, Vec<String>) {
    mcp_servers_for(input, caps, false)
}

/// Only Claude, of the agents on ACP, can be told to leave a skill out.
fn skills_stay(input: &TurnInput) -> Option<String> {
    let off = &input.tools.disabled_skills;
    (!off.is_empty()).then(|| {
        format!(
            "This agent has no switch for skills, so it still has: {}.",
            off.join(", ")
        )
    })
}

fn own_server(thread_id: &str, http: bool) -> Vec<Value> {
    let Some((url, token)) = crate::mcp::session_for(thread_id) else {
        return vec![];
    };
    if http {
        return vec![
            json!({ "type": "http", "name": crate::mcp::SERVER_NAME, "url": url, "headers": [{ "name": "Authorization", "value": format!("Bearer {token}") }] }),
        ];
    }
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "domovoi-server".into());
    vec![
        json!({ "name": crate::mcp::SERVER_NAME, "command": exe, "args": ["acp-mcp-bridge"],
        "env": [{ "name": "DOMOVOI_MCP_URL", "value": url }, { "name": "DOMOVOI_MCP_TOKEN", "value": token }] }),
    ]
}

/// An agent process and its session, for one thread.
pub struct AcpSession {
    /// What of the user's tools it could not be given, until the thread says so.
    problems: std::sync::Mutex<Vec<String>>,
    rpc: Arc<RpcClient>,
    events: Arc<Mutex<mpsc::UnboundedReceiver<Incoming>>>,
    pub session_id: String,
    pub cwd: String,
    pub runtime_mode: String,
    instance: String,
    /// The driver (agent kind) this session was started for: antigravity,
    /// claudeAgent, kiro, grok, fx, acpRegistry. A cached session must never
    /// serve a turn of another instance or driver.
    driver: String,
    /// What `session/new` (or load) said: `models`, `modes`, `configOptions`.
    session: std::sync::Mutex<Value>,
    prompt_caps: Value,
    appends_system_prompt: bool,
    broken: AtomicBool,
    /// The instructions about Domovoi's tools went with a prompt already.
    instructed: AtomicBool,
    /// The mode plan mode replaced, to go back to.
    mode_before_plan: std::sync::Mutex<Option<String>>,
    /// Antigravity's part, for an `antigravity` instance.
    antigravity: Option<Antigravity>,
    /// The CLI, for a `grok`, `kiro` or `fx` instance ([`crate::acp_cli`]).
    cli: Option<crate::acp_cli::Kind>,
    /// What `initialize` answered.
    init: Value,
    /// The terminals the agent runs, when it was offered them.
    terminals: Option<Arc<super::acp_terminals::Terminals>>,
    /// Commands approved, which also let the agent open terminals.
    grants: std::sync::Mutex<ExecGrants>,
    /// URL sign-ins are answered (an `acpRegistry` instance).
    url_auth: bool,
    /// fx: the session's mode is written at the next turn even if it is the one fx reports.
    mode_unwritten: AtomicBool,
    /// Kiro: what its session updates need across turns.
    kiro: std::sync::Mutex<KiroState>,
    /// The CLI's settings it was started with: other settings need another process.
    cli_config: Option<crate::acp_cli::Config>,
    /// Claude's part, for Claude Code run through `claude-agent-acp`.
    claude: Option<Claude>,
}

/// What a Claude session keeps beyond a generic one ([`crate::claude_acp`]).
struct Claude {
    /// What the adapter was started with. A turn that needs another launch
    /// (other settings, or work no one attends, which runs guarded) gets
    /// another process, which resumes the session.
    launch: crate::claude_acp::Launch,
    /// The model service this process uses rather than Anthropic, by name:
    /// its failures are reported as that service's.
    service: Option<String>,
    /// The model service this process runs on, whose account balance is
    /// read again after work and after a refusal for balance or quota.
    service_id: Option<String>,
    /// The credential generation the process was started with. A replaced
    /// or removed key must never keep serving through an idle process.
    credential_generation: u64,
    /// Full access was allowed when the session opened: only then can it be
    /// switched to later.
    bypass: bool,
    /// Keeps Domovoi's install of the adapter while it runs.
    _lease: Option<crate::claude_acp::install::Lease>,
    /// What the thread's "Allow for Thread" answers allowed (earlier
    /// sessions' and this one's): requests these cover are allowed without asking.
    granted: std::sync::Mutex<Vec<String>>,
    /// Where Claude Code writes its plans.
    plans_directory: std::path::PathBuf,
    /// Claude Code no longer had the thread's session and a new one was
    /// opened: said once, in the next turn.
    lost: AtomicBool,
    /// The model last written to the session.
    model: std::sync::Mutex<Option<String>>,
    /// Whether the session was opened with thinking on or off, when the turn
    /// chose (a model's `thinking` option): it holds for the process.
    thinking: Option<bool>,
    /// What the session could not be given (an option, the Auto mode): told
    /// in the next turn, each once.
    notes: std::sync::Mutex<ClaudeNotes>,
    /// The thread it works for.
    thread_id: String,
    /// A person was behind the last run: so is the report of what it left running.
    attended: AtomicBool,
    between: std::sync::Mutex<BetweenTurns>,
    /// Reads the adapter between turns ([`AcpSession::start_idle_drain`]): its stop signal.
    idle: std::sync::Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::task::JoinHandle<()>,
        )>,
    >,
}

#[derive(Default)]
struct ClaudeNotes {
    said: HashSet<String>,
    waiting: Vec<String>,
}

impl ClaudeNotes {
    fn say(&mut self, message: String) {
        if self.said.insert(message.clone()) {
            self.waiting.push(message);
        }
    }
}

/// Claude's own Auto mode, and the mode that takes its place where Claude
/// Code has no Auto: one that asks, never one that allows more by itself.
const CLAUDE_AUTO: &str = "auto";
const CLAUDE_ASKS: &str = "default";
const MODE_OPTION: &str = "mode";
const AUTO_UNAVAILABLE: &str = "Claude Code does not offer Auto mode here (your Claude settings or the model rule it out), so it asks before it acts.";
/// How the adapter begins its own notice of the same, which names a mode Domovoi does not use then.
const ADAPTER_AUTO_NOTICE: &str = "**Auto mode unavailable:**";

/// How long Claude's run stays open, once its reply ended, for commands it
/// left running in the background to report (a build, a test run). One may
/// run for good (a server), and the thread is not left working for it.
const CLAUDE_COMMAND_WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How long Claude gets to begin its report once its last background command ended.
const CLAUDE_REPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(2 * 60);
/// The same, once the user stopped it: Claude may have nothing to say.
const CLAUDE_STOPPED_REPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a stopped turn that Claude began itself gets to say it ended.
const CLAUDE_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// [`CLAUDE_COMMAND_WAIT`], which tests shorten.
fn claude_command_wait() -> std::time::Duration {
    std::env::var("DOMOVOI_CLAUDE_COMMAND_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(CLAUDE_COMMAND_WAIT, std::time::Duration::from_millis)
}

/// What Claude does between the thread's runs.
#[derive(Default)]
struct BetweenTurns {
    /// The commands and jobs it left in the background, by tool call id.
    background: BTreeMap<String, ClaudeBackground>,
    /// What came of a turn it began itself, for the run that shows it.
    begun: Vec<Incoming>,
    /// When a background command last ended: Claude's report is due.
    ended: Option<std::time::Instant>,
    /// The subagents it has had, by their session: one can be sent on again.
    children: HashMap<String, ClaudeChild>,
    /// MCP servers' sign-ins nobody answered yet: the next turn asks (again).
    sign_ins: Vec<McpSignIn>,
}

impl BetweenTurns {
    /// Whether a command ended a moment ago, and Claude is to report it.
    fn due(&self) -> bool {
        self.ended
            .is_some_and(|at| at.elapsed() < CLAUDE_REPORT_WAIT)
    }
}

/// The adapter's word that a page it asked to open did its work.
const SIGNED_IN: &str = "elicitation/complete";

/// Whether `ev` begins a turn: words, thoughts, a tool, a subagent sent off,
/// or a question of the session's (`root`) own. A subagent's belong to the
/// turn it works for.
fn begins_a_turn(ev: &Incoming, root: &str) -> bool {
    let own = |params: &Value| params["sessionId"].as_str().is_none_or(|s| s == root);
    match ev {
        Incoming::Request { method, params, .. } => {
            own(params)
                && !mcp_sign_in::is_one(method, params)
                && matches!(
                    method.as_str(),
                    "session/request_permission" | "elicitation/create"
                )
        }
        Incoming::Notification { method, params } if method == "session/update" && own(params) => {
            let u = &params["update"];
            let meta = &u["_meta"]["claudeCode"];
            match u["sessionUpdate"].as_str() {
                Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call") => {}
                Some("subagent_update") => return u["state"]["state"] == "running",
                Some("session_message") => return u["senderSessionId"] == root,
                _ => return false,
            }
            meta["parentToolUseId"].is_null()
                // A note of the adapter's own (it carries no message's id).
                && (u["sessionUpdate"] == "tool_call" || u["messageId"].is_string())
                && meta["kind"] != "informational"
        }
        _ => false,
    }
}
/// How long a stopped Claude turn may take to end before its agent is closed
/// (the adapter itself forces a wedged turn after 30 s).
const CLAUDE_CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(45);

/// Commands approved: an approved `execute` request lets the agent open
/// terminals for the turn, or for the session when allowed for it (ACP
/// can't tie a command to its terminal; t3code `makeAcpClientPolicyGrants`).
#[derive(Default)]
struct ExecGrants {
    session: bool,
    turn: Option<String>,
}

#[derive(Default)]
struct KiroState {
    notes: crate::acp_cli::kiro::SteeringNotes,
    cloud_config: crate::acp_cli::kiro::CloudConfigCalls,
}

/// Steers sent and not yet read by the agent (Kiro's `steering_injected`),
/// by its message id; and those read before their send was answered.
#[derive(Default)]
struct SteerWaits {
    waiting: HashMap<String, tokio::sync::oneshot::Sender<Result<(), String>>>,
    injected: HashSet<String>,
}

impl SteerWaits {
    fn queued(&mut self, id: String, reply: tokio::sync::oneshot::Sender<Result<(), String>>) {
        if self.injected.remove(&id) {
            let _ = reply.send(Ok(()));
        } else {
            self.waiting.insert(id, reply);
        }
    }

    fn injected(&mut self, id: &str) {
        match self.waiting.remove(id) {
            Some(reply) => {
                let _ = reply.send(Ok(()));
            }
            None => {
                self.injected.insert(id.to_owned());
            }
        }
    }

    fn fail_all(&mut self) {
        for (_, reply) in self.waiting.drain() {
            let _ = reply.send(Err(
                "The turn ended before the agent read the message.".into()
            ));
        }
        self.injected.clear();
    }
}

/// What an Antigravity session keeps beyond a generic one.
struct Antigravity {
    method: crate::antigravity::AuthMethod,
    /// The settings it was started with: other settings need another process.
    launch_key: String,
    /// Where the agent may read files: the thread's folder, the attachments.
    roots: Vec<std::path::PathBuf>,
    /// The launch's temp folder, removed with the session.
    _temp: crate::antigravity::launch::TempDir,
    /// `GEMINI_HOME`, where the agent keeps its session logs.
    profile_home: std::path::PathBuf,
    /// Keeps Domovoi's install of the agent while it runs.
    _lease: Option<crate::antigravity::install::Lease>,
    auth_url: Arc<crate::antigravity::launch::AuthUrl>,
    /// Brain plan artifacts seen in this session, so later edits stay captured.
    plan_files: std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>,
    /// When the agent process started (used to wait for profile MCP servers on turn 1).
    spawned_at: std::time::SystemTime,
    mcp_waited: AtomicBool,
}

impl AcpSession {
    /// `head`: where the thread's conversation was cut back to since its
    /// last turn (a rollback), for an agent that can open its session there.
    pub async fn start(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        head: Option<String>,
        log_dir: std::path::PathBuf,
        attachments: &std::path::Path,
    ) -> Result<Arc<Self>, String> {
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if crate::antigravity::is_instance(&instance) {
            return Self::start_antigravity(input, driver, native_session, log_dir, attachments)
                .await;
        }
        if crate::claude_acp::runs(&instance) {
            return Self::start_claude(input, driver, native_session, head, log_dir).await;
        }
        let cli = crate::acp_cli::kind_of(&instance);
        let devin = cli.is_none() && is_devin(&instance);
        let (mut spawn, init_params, configured, instance_env) = match cli {
            Some(kind) => {
                let config = crate::acp_cli::config(&instance);
                let exe = crate::acp_cli::resolve(kind, &config)?;
                (
                    kind.spawn(&exe, &config, Some(&input.runtime_mode)),
                    kind.initialize_params("domovoi"),
                    kind.auth_method(&config),
                    config.env,
                )
            }
            None => {
                let spawn = spawn_for(&instance)?;
                let env = spawn.env.clone();
                (
                    spawn,
                    registry_initialize_params(devin),
                    auth_method(&instance),
                    env,
                )
            }
        };
        spawn
            .env
            .extend(crate::terminal::thread_env(&input.thread_id));
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "acp-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let args: Vec<&str> = spawn.args.iter().map(String::as_str).collect();
        let (rpc, mut events) = RpcClient::spawn_with(
            &spawn.program,
            &args,
            Some(&input.cwd),
            &spawn.env,
            true,
            log,
        )
        .map_err(|e| format!("could not start the ACP agent: {e}"))?;
        let init = rpc
            .request("initialize", init_params)
            .await
            .map_err(|e| format!("The ACP agent did not initialize: {e}"))?;
        let caps = init["agentCapabilities"].clone();
        let (servers, mut problems) = mcp_servers(input, &caps);
        problems.extend(skills_stay(input));
        let meta = cli.and_then(crate::acp_cli::Kind::session_meta);
        let with_meta = |mut params: Value| {
            if let Some(m) = &meta {
                params["_meta"] = m.clone();
            }
            params
        };
        let open = |method: &'static str, params: Value| {
            let rpc = rpc.clone();
            async move { rpc.request(method, params).await }
        };
        let (session_id, session) = 'open: {
            if let Some(id) = native_session.filter(|id| !id.starts_with("pending:")) {
                let params =
                    with_meta(json!({ "sessionId": id, "cwd": input.cwd, "mcpServers": servers }));
                let method = if caps["loadSession"] == true {
                    Some("session/load")
                } else if !caps["sessionCapabilities"]["resume"].is_null() {
                    Some("session/resume")
                } else {
                    None
                };
                if let Some(method) = method {
                    let answer =
                        if cli == Some(crate::acp_cli::Kind::Grok) && method == "session/load" {
                            replay_settled(open(method, params), &mut events).await
                        } else {
                            open(method, params).await
                        };
                    if let Ok(answer) = answer {
                        break 'open (id, answer);
                    }
                }
            }
            let params = with_meta(json!({ "cwd": input.cwd, "mcpServers": servers }));
            let answer = match open("session/new", params.clone()).await {
                Ok(a) => a,
                Err(e) if auth_required(&e) => {
                    // A CLI's own method goes even when the agent doesn't list it.
                    let method = pick_auth(&init["authMethods"], configured.as_deref())
                        .or_else(|| configured.clone().filter(|_| cli.is_some()))
                        .ok_or("The ACP agent needs signing in, and offers no way Domovoi can do it here.")?;
                    rpc.request("authenticate", json!({ "methodId": method }))
                        .await
                        .map_err(|e| format!("The ACP agent did not sign in: {e}"))?;
                    open("session/new", params)
                        .await
                        .map_err(|e| format!("The ACP agent started no session: {e}"))?
                }
                Err(e) => return Err(format!("The ACP agent started no session: {e}")),
            };
            let id = answer["sessionId"]
                .as_str()
                .ok_or("The ACP agent's session has no id.")?
                .to_owned();
            (id, answer)
        };
        // A loaded session replays its history first: not the next turn's.
        while events.try_recv().is_ok() {}
        let terminals = devin.then(|| {
            super::acp_terminals::Terminals::new(
                std::path::Path::new(&input.cwd),
                instance_env,
                true,
            )
        });
        let cli_config = cli.map(|_| crate::acp_cli::config(&instance));
        Ok(Arc::new(AcpSession {
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: input.cwd.clone(),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps: caps["promptCapabilities"].clone(),
            appends_system_prompt: false,
            broken: AtomicBool::new(false),
            instructed: AtomicBool::new(false),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: None,
            cli,
            init,
            terminals,
            grants: Default::default(),
            url_auth: cli.is_none(),
            mode_unwritten: AtomicBool::new(true),
            kiro: Default::default(),
            cli_config,
            claude: None,
        }))
    }

    /// Claude Code through its adapter: started with the launch the turn's
    /// work is allowed ([`crate::claude_acp::launch`]), then the thread's
    /// session resumed (never loaded: that replays it), a copy of it up to
    /// where the conversation was cut back to (`head`), a copy of another
    /// conversation (a fork), or a new one. Claude Code's own system prompt
    /// stays, with Domovoi's instructions added to it.
    async fn start_claude(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        head: Option<String>,
        log_dir: std::path::PathBuf,
    ) -> Result<Arc<Self>, String> {
        use crate::claude_acp as ca;
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if ca::install::executable().is_err() {
            return Err(ca::install::start_for_turn());
        }
        let launch = ca::launch_for(
            &input.model_backend,
            &instance,
            ca::guarded(input.attended),
            input.claude_artifacts,
        )?;
        let lease = ca::install::acquire(std::path::Path::new(&launch.program));
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "acp-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let mut options = launch.options();
        options
            .env
            .extend(crate::terminal::thread_env(&input.thread_id));
        let args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
        let (rpc, mut events) =
            RpcClient::spawn_opts(&launch.program, &args, Some(&input.cwd), options, log)
                .map_err(|e| format!("Claude's runtime did not start: {e}"))?;
        // A session that did not open leaves no process: closed, as one that ran is.
        let failed = |rpc: Arc<RpcClient>, message: String| async move {
            rpc.close(ca::CLOSE_GRACE).await;
            Err::<Arc<Self>, String>(message)
        };
        let service = crate::model_services::claude::direct_api_label(&input.model_backend);
        let refused = |e: &crate::jsonrpc::RpcError| {
            let (refusal, said) = ca::classify_for(service.as_deref(), e);
            if matches!(
                refusal,
                Some(ca::Refusal::Subscription | ca::Refusal::SignedOut)
            ) {
                // The provider list asks again who is signed in.
                ca::account::forget(&instance);
            }
            said
        };
        let init = match rpc.request("initialize", ca::initialize_params()).await {
            Ok(init) => init,
            Err(e) => {
                return failed(rpc, format!("Claude's runtime did not initialize: {e}")).await;
            }
        };
        let caps = init["agentCapabilities"].clone();
        // What "Allow for Thread" allowed in this thread's earlier sessions:
        // tools, which Claude is told of, and commands, which Domovoi matches
        // itself, word for word.
        let kept = |kind: &str| {
            crate::thread_permissions::store()
                .map(|store| crate::thread_permissions::rules(store, &input.thread_id, kind))
                .unwrap_or_default()
        };
        let mut granted = kept(crate::thread_permissions::CLAUDE);
        let tools = crate::mcp::session_for(&input.thread_id).is_some();
        let mut allowed: Vec<String> = if tools {
            crate::mcp::read_only_tools()
                .iter()
                .map(|t| format!("mcp__{}__{t}", crate::mcp::SERVER_NAME))
                .collect()
        } else {
            vec![]
        };
        allowed.extend(granted.iter().cloned());
        granted.extend(kept(crate::thread_permissions::CLAUDE_COMMANDS));
        let bypass = input.runtime_mode == "full-access";
        let (servers, problems) = mcp_servers(input, &caps);
        let mut params = json!({
            "cwd": input.cwd,
            "mcpServers": servers,
            "_meta": { "claudeCode": { "options": { "allowedTools": allowed, "allowDangerouslySkipPermissions": bypass, "perTaskStopAffordance": false } } },
        });
        let thinking = super::claude::thinking(&input.model_selection);
        let mut settings =
            crate::agent_tools::agents::claude_settings(&input.tools).unwrap_or_else(|| json!({}));
        if let Some(on) = thinking {
            settings["alwaysThinkingEnabled"] = json!(on);
        }
        // The adapter would compact a large conversation left alone for an
        // hour, at the user's expense and with nobody there.
        settings["idleCompaction"] = json!(false);
        params["_meta"]["claudeCode"]["options"]["settings"] = settings;
        if launch.unscheduled {
            params["_meta"]["claudeCode"]["options"]["disallowedTools"] =
                json!(ca::SCHEDULING_TOOLS);
        }
        if tools {
            params["systemPrompt"] = json!({ "mode": "append", "content": [{ "type": "text", "text": crate::agent_instructions::system_prompt() }] });
        }
        let with_session = |id: &str| {
            let mut params = params.clone();
            params["sessionId"] = json!(id);
            params
        };
        let existing = native_session.filter(|id| !id.starts_with("pending:"));
        // A copy of a session: all of it, or what came before the message `cursor` names.
        let copy_of = |source: &str, cursor: Option<&str>| {
            let mut params = with_session(source);
            if let Some(cursor) = cursor {
                params["cursorId"] = json!(cursor);
            }
            rpc.request("session/fork", params)
        };
        let mut lost = false;
        // A new session or a copy, which has no title of its own yet.
        let mut untitled = false;
        let mut opened: Option<(String, Value)> = None;
        // The conversation was cut back: the thread goes on in a copy of its
        // session that ends there (the session itself keeps what was undone).
        let cut = head.as_deref().filter(|head| ca::is_cursor(head));
        let copied = match (&existing, cut, &input.fork) {
            (Some(id), Some(cursor), _) => {
                let mut copied = copy_of(id, Some(cursor)).await;
                if matches!(&copied, Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32602)
                {
                    // The adapter cuts only at a point it has named since it
                    // started. Loading the session names them all (its history
                    // is replayed, and dropped here); the loaded one is closed
                    // again once it is copied.
                    if rpc.request("session/load", with_session(id)).await.is_ok() {
                        while events.try_recv().is_ok() {}
                        copied = copy_of(id, Some(cursor)).await;
                        let _ = rpc
                            .request("session/close", json!({ "sessionId": id }))
                            .await;
                    }
                }
                Some(copied)
            }
            (Some(_), None, _) => None,
            // The run's first turn in a fork of another conversation: up to
            // the message after the point it was forked at, or all of it.
            (None, _, Some((source, _))) => Some(
                copy_of(
                    source,
                    input
                        .fork_before
                        .as_deref()
                        .filter(|cursor| ca::is_cursor(cursor)),
                )
                .await,
            ),
            (None, _, None) => None,
        };
        match (copied, &existing) {
            (Some(Ok(answer)), _) => match answer["sessionId"].as_str() {
                Some(id) => {
                    untitled = true;
                    opened = Some((id.to_owned(), answer));
                }
                None => {
                    return failed(
                        rpc,
                        "Claude Code's copy of the conversation has no id.".into(),
                    )
                    .await;
                }
            },
            // No such session, or no such point in it: a new one, and the thread says so.
            (Some(Err(crate::jsonrpc::RpcError::Remote(e))), _)
                if e["code"] == -32002 || e["code"] == -32602 =>
            {
                lost = true
            }
            (Some(Err(e)), _) => return failed(rpc, refused(&e)).await,
            (None, Some(id)) => match rpc.request("session/resume", with_session(id)).await {
                Ok(answer) => opened = Some((id.clone(), answer)),
                // Claude Code has no such session (its transcript is gone): a new one, and the thread says so.
                Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32002 => lost = true,
                Err(e) => return failed(rpc, refused(&e)).await,
            },
            (None, None) => {}
        }
        let (session_id, session) = match opened {
            Some(opened) => opened,
            None => match rpc.request("session/new", params.clone()).await {
                Ok(answer) => match answer["sessionId"].as_str() {
                    Some(id) => {
                        untitled = true;
                        (id.to_owned(), answer)
                    }
                    None => return failed(rpc, "Claude Code's session has no id.".into()).await,
                },
                Err(e) => return failed(rpc, refused(&e)).await,
            },
        };
        // A session with no title of its own (a copy's is its source's) has the
        // adapter ask a model for one, on the user's account, at its first
        // prompt. The thread has a title, and its own way to a better one:
        // given that, the adapter asks for none.
        if untitled
            && let Some(title) = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
        {
            let named = rpc
                .request(
                    "session/set_title",
                    json!({ "sessionId": session_id, "title": title }),
                )
                .await;
            if let Err(e) = named {
                tracing::info!(thread = %input.thread_id, "Claude's session took no title: {e}");
            }
        }
        // A session's history is replayed as it is loaded, which is not the
        // next turn's. The commands it lists as it opens are kept.
        while let Ok(ev) = events.try_recv() {
            if let Incoming::Notification { params, .. } = ev
                && params["sessionId"] == session_id.as_str()
                && params["update"]["sessionUpdate"] == "available_commands_update"
            {
                crate::providers::remember_claude_commands_listed(
                    &instance,
                    &input.cwd,
                    listed_commands(&params["update"]),
                );
            }
        }
        Ok(Arc::new(AcpSession {
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: input.cwd.clone(),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps: caps["promptCapabilities"].clone(),
            appends_system_prompt: true,
            broken: AtomicBool::new(false),
            // Domovoi's instructions are in the system prompt: no prompt carries them.
            instructed: AtomicBool::new(true),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: None,
            cli: None,
            init,
            terminals: None,
            grants: Default::default(),
            url_auth: false,
            mode_unwritten: AtomicBool::new(false),
            kiro: Default::default(),
            cli_config: None,
            claude: Some(Claude {
                launch,
                service: service.clone(),
                service_id: crate::model_services::claude::service_of(&input.model_backend)
                    .map(|(id, _)| id.to_owned()),
                credential_generation: input.credential_generation,
                bypass,
                _lease: lease,
                granted: std::sync::Mutex::new(granted),
                plans_directory: super::claude::plans_directory(
                    &ca::config_dir(input.model_selection.instance_id.as_str()),
                    std::path::Path::new(&input.cwd),
                )
                .await,
                lost: AtomicBool::new(lost),
                model: std::sync::Mutex::new(None),
                thinking,
                notes: Default::default(),
                thread_id: input.thread_id.clone(),
                attended: AtomicBool::new(input.attended),
                between: Default::default(),
                idle: Default::default(),
            }),
        }))
    }

    /// An Antigravity instance's agent: launched in its profile and signed
    /// in, then the thread's session resumed (never loaded: that replays
    /// it), else a new one.
    async fn start_antigravity(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        log_dir: std::path::PathBuf,
        attachments: &std::path::Path,
    ) -> Result<Arc<Self>, String> {
        use crate::antigravity as ag;
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if ag::auth::is_active(&instance) {
            return Err("Antigravity sign-in is in progress. Finish or cancel sign-in first.".into());
        }
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "antigravity-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let launch = ag::launch::start(
            &instance,
            &input.cwd,
            crate::terminal::thread_env(&input.thread_id).to_vec(),
            log,
        )
        .await?;
        let failed = |launch: ag::launch::Launch, message: String| async move {
            launch.kill().await;
            Err::<Arc<Self>, String>(message)
        };
        match launch.authenticate().await {
            Ok(answer) => ag::authenticated(&instance, &answer),
            Err(SignIn::Required) => {
                ag::signed_out(&instance, launch.method());
                return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
            }
            Err(e) => return failed(launch, e.message()).await,
        }
        let caps = launch.init["agentCapabilities"].clone();
        // Antigravity 1.5.22+ accepts HTTP MCP even when mcpCapabilities.http is not advertised.
        let (servers, mut problems) = mcp_servers_for(input, &caps, true);
        problems.extend(skills_stay(input));
        // Domovoi's tool instructions go in the system prompt where the agent takes an addition.
        let mut instructions = crate::agent_instructions::question_guidance("ask_question", None);
        if crate::mcp::session_for(&input.thread_id).is_some() {
            instructions.push_str("\n\n");
            instructions.push_str(&crate::agent_instructions::system_prompt());
        }
        let meta = ag::acp::session_meta(&launch.init, Some(&instructions));
        let instructed = meta.is_some();
        let params = launch.session_params(&input.cwd, servers, attachments, meta);
        let mut opened = None;
        if let Some(id) = native_session.filter(|id| !id.starts_with("pending:"))
            && !caps["sessionCapabilities"]["resume"].is_null()
        {
            let mut resume = params.clone();
            resume["sessionId"] = json!(id);
            match launch.rpc.request("session/resume", resume).await {
                Ok(answer) => opened = Some((id, answer)),
                Err(e) if ag::launch::sign_in_required(&e) => {
                    ag::signed_out(&instance, launch.method());
                    return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
                }
                Err(e) => {
                    tracing::warn!(thread = %input.thread_id, "Antigravity did not resume its session, starting a new one: {e}")
                }
            }
        }
        let (session_id, session) = match opened {
            Some(o) => o,
            None => match launch.rpc.request("session/new", params).await {
                Ok(answer) => match answer["sessionId"].as_str() {
                    Some(id) => (id.to_owned(), answer),
                    None => return failed(launch, "Antigravity's session has no id.".into()).await,
                },
                Err(e) if ag::launch::sign_in_required(&e) || launch.auth_url.get().is_some() => {
                    ag::signed_out(&instance, launch.method());
                    return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
                }
                Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32603 => {
                    let message = "Antigravity authenticated, but could not initialize a session. Check the account's access, then refresh provider status.".to_owned();
                    ag::update_account(&instance, |a| a.message = Some(message.clone()));
                    return failed(launch, message).await;
                }
                Err(e) => {
                    return failed(
                        launch,
                        format!(
                            "Antigravity started no session: {}",
                            ag::launch::explain(&e)
                        ),
                    )
                    .await;
                }
            },
        };
        ag::session_started(
            &instance,
            launch.method(),
            launch.exe.version.as_deref(),
            &session,
            Some(&input.cwd),
        );
        let ag::launch::Launch {
            rpc,
            mut events,
            init,
            config,
            temp,
            auth_url,
            profile,
            spawned_at,
            lease,
            ..
        } = launch;
        while events.try_recv().is_ok() {}
        let (prompt_caps, appends_system_prompt) = (
            init["agentCapabilities"]["promptCapabilities"].clone(),
            ag::acp::appends_system_prompt(&init),
        );
        Ok(Arc::new(AcpSession {
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: input.cwd.clone(),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps,
            appends_system_prompt,
            broken: AtomicBool::new(false),
            instructed: AtomicBool::new(instructed),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: Some(Antigravity {
                method: config.auth_method,
                launch_key: config.launch_key(),
                roots: vec![
                    std::path::PathBuf::from(&input.cwd),
                    attachments.to_path_buf(),
                ],
                _temp: temp,
                profile_home: profile.home,
                _lease: lease,
                auth_url,
                plan_files: Default::default(),
                spawned_at,
                mcp_waited: AtomicBool::new(false),
            }),
            cli: None,
            init,
            terminals: None,
            grants: Default::default(),
            url_auth: false,
            mode_unwritten: AtomicBool::new(false),
            kiro: Default::default(),
            cli_config: None,
            claude: None,
        }))
    }

    /// Whether a running session still fits the instance's settings (an
    /// Antigravity sign-in method or credential changed: it does not).
    pub fn current(&self) -> bool {
        self.antigravity
            .as_ref()
            .is_none_or(|a| crate::antigravity::config(&self.instance).launch_key() == a.launch_key)
            && self
                .cli_config
                .as_ref()
                .is_none_or(|c| *c == crate::acp_cli::config(&self.instance))
    }

    /// The provider instance whose agent this is.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut *crate::util::locked(&self.problems))
    }

    pub fn can_resume(&self) -> bool {
        let caps = &self.init["agentCapabilities"];
        self.claude.is_some()
            || caps["loadSession"] == true
            || !caps["sessionCapabilities"]["resume"].is_null()
    }

    pub fn instance(&self) -> &str {
        &self.instance
    }

    pub fn usable(&self) -> bool {
        !self.broken.load(Ordering::SeqCst)
    }

    pub async fn kill(&self) {
        if let Some(t) = &self.terminals {
            t.dispose_all();
        }
        if let Some(c) = &self.claude {
            // Its input closed, the adapter ends itself and its Claude Code: a
            // kill could cut a sign-in it is renewing.
            if let Some((_, task)) = crate::util::locked(&c.idle).take() {
                task.abort();
            }
            self.background_gone(c);
            self.rpc.close(crate::claude_acp::CLOSE_GRACE).await;
            return;
        }
        self.rpc.kill().await;
        if let Some(a) = &self.antigravity {
            a._temp.remove();
        }
    }

    /// Whether this is Claude Code (through its adapter).
    pub fn is_claude(&self) -> bool {
        self.claude.is_some()
    }

    /// Whether the session was started for `driver` and the provider instance
    /// `input` selects. A session of another instance or agent (an Antigravity
    /// process picked up for a Claude Code turn, or the reverse) is never this
    /// turn's, however alike their mode, folder and settings are.
    pub fn serves(&self, driver: &str, input: &TurnInput) -> bool {
        self.driver == driver && self.instance == input.model_selection.instance_id.as_str()
    }

    /// Whether the session can run `input`'s turn as it is. Claude's cannot
    /// when the turn needs another launch (the instance's environment or what
    /// may pay changed, or the turn is attended and the last was not), or full
    /// access in a session opened without it.
    pub fn fits(&self, driver: &str, input: &TurnInput) -> bool {
        if !self.serves(driver, input) {
            return false;
        }
        let Some(c) = &self.claude else { return true };
        let wanted = crate::claude_acp::launch_for(
            &input.model_backend,
            &self.instance,
            crate::claude_acp::guarded(input.attended),
            input.claude_artifacts,
        );
        (!crate::model_services::claude::is_direct_api(&input.model_backend)
            || c.credential_generation == input.credential_generation)
            && wanted.is_ok_and(|launch| c.launch.covers(&launch))
            // Thinking is chosen when a session opens. A model without the option leaves it.
            && super::claude::thinking(&input.model_selection)
                .is_none_or(|on| c.thinking.unwrap_or(true) == on)
            && (c.bypass || input.runtime_mode != "full-access")
    }

    /// Whether this is the session the thread's provider thread names.
    pub fn holds(&self, native: Option<&str>) -> bool {
        native == Some(self.session_id.as_str())
    }

    /// Claude began a turn by itself, or is due to: its process is needed.
    pub fn waking(&self) -> bool {
        self.claude.as_ref().is_some_and(|c| {
            let between = crate::util::locked(&c.between);
            !between.begun.is_empty() || between.due()
        })
    }

    /// Between turns Claude can still work: a command it left in the
    /// background ends, and it reports in a turn it begins itself. That turn
    /// gets a run of the thread's, which is given what came of it so far.
    /// The next `run_turn` stops this.
    pub fn start_idle_drain(self: &Arc<Self>) {
        let Some(c) = &self.claude else { return };
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let weak = Arc::downgrade(self);
        let receiver = self.events.clone();
        let task = tokio::spawn(async move {
            let mut events = receiver.lock().await;
            loop {
                tokio::select! {
                    _ = &mut stopped => break,
                    ev = events.recv() => {
                        let Some(me) = weak.upgrade() else { break };
                        match ev {
                            None | Some(Incoming::Closed) => {
                                me.broken.store(true, Ordering::SeqCst);
                                if let Some(c) = &me.claude {
                                    me.background_gone(c);
                                }
                                break;
                            }
                            Some(ev) => me.idle_event(ev).await,
                        }
                    },
                }
            }
        });
        *crate::util::locked(&c.idle) = Some((stop, task));
    }

    /// One message of Claude's between turns.
    async fn idle_event(self: &Arc<Self>, ev: Incoming) {
        let Some(c) = &self.claude else { return };
        let begins = {
            let between = crate::util::locked(&c.between);
            !between.begun.is_empty() || begins_a_turn(&ev, &self.session_id)
        };
        if !begins {
            match ev {
                Incoming::Request { id, method, params } => {
                    self.decline_idle(id, &method, &params).await
                }
                Incoming::Notification { method, params } if method == "session/update" => {
                    self.idle_update(&params)
                }
                Incoming::Notification { method, params } if method == SIGNED_IN => {
                    crate::util::locked(&c.between)
                        .sign_ins
                        .retain(|sign_in| params["elicitationId"] != sign_in.id.as_str());
                }
                _ => {}
            }
            return;
        }
        let (first, attended) = {
            let mut between = crate::util::locked(&c.between);
            let first = between.begun.is_empty();
            between.begun.push(ev);
            // A turn that no background work accounts for is one it had
            // scheduled: nobody is there for that.
            let reports = between.due()
                || between
                    .background
                    .values()
                    .any(|task| task.schedule.is_none());
            if first && !between.due() {
                between
                    .background
                    .retain(|_, task| task.schedule != Some(Schedule::Once));
            }
            (first, reports && c.attended.load(Ordering::SeqCst))
        };
        if first {
            let weak = Arc::downgrade(self);
            tokio::spawn(async move { Self::show_begun(weak, attended).await });
        }
    }

    /// Has a run opened for the turn Claude began. While the thread still
    /// closes the last one it waits; a run the user started meanwhile shows
    /// the turn instead.
    async fn show_begun(weak: std::sync::Weak<Self>, attended: bool) {
        loop {
            let (Some(me), Some(host)) = (weak.upgrade(), super::HOST.get()) else {
                return;
            };
            let Some(c) = &me.claude else { return };
            let text = {
                let between = crate::util::locked(&c.between);
                if between.begun.is_empty() || !me.usable() {
                    return;
                }
                if between.due() {
                    "Background work finished."
                } else {
                    "Claude continued by itself."
                }
            };
            match host
                .agent_began(&c.thread_id, &me.instance, text.to_owned(), attended)
                .await
            {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => {
                    tracing::info!(thread = %c.thread_id, "a turn Claude began is not shown: {e}");
                    let begun = std::mem::take(&mut crate::util::locked(&c.between).begun);
                    for ev in begun {
                        if let Incoming::Request { id, method, params } = ev {
                            me.decline_idle(id, &method, &params).await;
                        }
                    }
                    return;
                }
            }
            drop(me);
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    /// The process ends, and what it ran in the background with it.
    fn background_gone(&self, c: &Claude) {
        let had = {
            let mut between = crate::util::locked(&c.between);
            between.ended = None;
            !std::mem::take(&mut between.background).is_empty()
        };
        if had && let Some(host) = super::HOST.get() {
            host.background_between_turns(&c.thread_id, &self.session_id, vec![]);
        }
    }

    async fn stop_idle_drain(&self) {
        let Some(c) = &self.claude else { return };
        let running = crate::util::locked(&c.idle).take();
        if let Some((stop, task)) = running {
            let _ = stop.send(());
            task.abort();
            let _ = task.await;
        }
    }

    /// A request Claude made that no run can show: answered as cancelled, in the shape its kind takes.
    async fn decline_idle(&self, id: Value, method: &str, params: &Value) {
        if mcp_sign_in::is_one(method, params)
            && let Some(c) = &self.claude
            && let Some(sign_in) = McpSignIn::read(id.clone(), params)
        {
            crate::util::locked(&c.between).sign_ins.push(sign_in);
            return;
        }
        tracing::info!(session = %self.session_id, %method, "declined a request Claude made outside a turn");
        let sent = match method {
            "session/request_permission" => {
                self.rpc
                    .respond(id, json!({ "outcome": { "outcome": "cancelled" } }))
                    .await
            }
            "elicitation/create" => self.rpc.respond(id, json!({ "action": "cancel" })).await,
            other => {
                self.rpc
                    .respond_error(
                        id,
                        -32601,
                        &format!("domovoi-server does not offer {other}"),
                    )
                    .await
            }
        };
        if sent.is_err() {
            self.broken.store(true, Ordering::SeqCst);
        }
    }

    /// What Claude says between turns that is kept: its commands, its mode
    /// and options, and the end of a command it had left running.
    fn idle_update(&self, params: &Value) {
        // A subagent's last words, after the turn it worked for.
        if params["sessionId"] != self.session_id.as_str() {
            return;
        }
        let u = &params["update"];
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "available_commands_update" => crate::providers::remember_claude_commands_listed(
                &self.instance,
                &self.cwd,
                listed_commands(u),
            ),
            // Something it left running ended: it reports next.
            "tool_call_update"
                if u["_meta"]["terminal_exit"].is_object()
                    || matches!(u["status"].as_str(), Some("completed" | "failed")) =>
            {
                let (Some(c), Some(id)) = (&self.claude, u["toolCallId"].as_str()) else {
                    return;
                };
                let left = {
                    let mut between = crate::util::locked(&c.between);
                    if between.background.remove(id).is_none() {
                        return;
                    }
                    between.ended = Some(std::time::Instant::now());
                    background_tasks(&between.background)
                };
                if let Some(host) = super::HOST.get() {
                    host.background_between_turns(&c.thread_id, &self.session_id, left);
                }
            }
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
                }
            }
            "config_option_update" => {
                if let Some(options) = u["configOptions"].as_array() {
                    crate::util::locked(&self.session)["configOptions"] =
                        Value::Array(options.clone());
                }
            }
            _ => {}
        }
    }

    /// The thread's runtime or interaction mode changed (even mid-run): its
    /// Claude takes the mode both make now. If it refuses, the next turn
    /// starts a fresh process in it.
    pub async fn set_thread_mode(&self, interaction_mode: &str, runtime_mode: &str) {
        if self.claude.is_some()
            && self
                .set_claude_mode(super::claude::thread_mode(interaction_mode, runtime_mode))
                .await
                .is_err()
        {
            self.broken.store(true, Ordering::SeqCst);
        }
    }

    /// Puts Claude's session in `mode` (one of its permission modes).
    async fn set_claude_mode(&self, mode: &str) -> Result<(), String> {
        if self.claude_mode() == mode {
            return Ok(());
        }
        if mode == CLAUDE_AUTO {
            return self.set_claude_auto().await;
        }
        self.rpc
            .request(
                "session/set_mode",
                json!({ "sessionId": self.session_id, "modeId": mode }),
            )
            .await
            .map_err(|e| {
                format!(
                    "Claude Code did not take the mode {mode}: {}",
                    crate::claude_acp::classify(&e).1
                )
            })?;
        self.claude_in_mode(mode);
        Ok(())
    }

    /// The mode Claude's session is in, as last reported or set.
    fn claude_mode(&self) -> String {
        crate::util::locked(&self.session)["modes"]["currentModeId"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn claude_in_mode(&self, mode: &str) {
        crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
    }

    /// Claude's own Auto mode, where the session has it. Settings can turn it
    /// off and some models lack it; the adapter then takes another mode by
    /// itself, so what it is in is read back (as a config option, the mode's
    /// answer says so). A session without it asks, and the turn says why.
    async fn set_claude_auto(&self) -> Result<(), String> {
        let offered = crate::util::locked(&self.session)["modes"]["availableModes"]
            .as_array()
            .is_some_and(|modes| modes.iter().any(|m| m["id"] == CLAUDE_AUTO));
        if offered {
            match self.set_option(MODE_OPTION, CLAUDE_AUTO).await {
                Ok(()) => {
                    let now = self
                        .config_option(MODE_OPTION)
                        .and_then(|o| o["currentValue"].as_str().map(str::to_owned));
                    if let Some(now) = now {
                        self.claude_in_mode(&now);
                    }
                }
                Err(e) => tracing::info!("Claude Code did not take Auto mode: {e}"),
            }
        }
        if self.claude_mode() == CLAUDE_AUTO {
            return Ok(());
        }
        if let Some(c) = &self.claude {
            crate::util::locked(&c.notes).say(AUTO_UNAVAILABLE.to_owned());
        }
        Box::pin(self.set_claude_mode(CLAUDE_ASKS)).await
    }

    /// A Claude turn's mode, model and options, set on the session before
    /// its prompt: a session opens in Claude Code's own default mode, not the thread's.
    async fn apply_claude_selection(&self, c: &Claude, input: &TurnInput) -> Result<(), String> {
        let selection = &input.model_selection;
        let mode = super::claude::mode_for(input);
        let model = selection.model.trim();
        let wanted = super::claude::model_id(selection);
        let switches = !model.is_empty()
            && model != "default"
            && crate::util::locked(&c.model).as_deref() != Some(wanted.as_str());
        // Whether there is an Auto mode is the model's to say, so that one is
        // set after it (and not left on under a model that may lack it).
        if mode != CLAUDE_AUTO {
            self.set_claude_mode(mode).await?;
        } else if switches && self.claude_mode() == CLAUDE_AUTO {
            self.set_claude_mode(CLAUDE_ASKS).await?;
        }
        if switches {
            // Claude Code takes a model's full id, and names it by its alias when it has one.
            let mut set = self.set_option(MODEL_OPTION, &wanted).await;
            if set.is_err() && wanted != model {
                // Not every account may use the larger context window.
                set = self.set_option(MODEL_OPTION, model).await;
                if set.is_ok() {
                    crate::util::locked(&c.notes).say(format!(
                        "Claude Code did not take {model} with a 1M context window, so it runs with its usual one."
                    ));
                }
            }
            set.map_err(|e| format!("Claude Code did not take the model \"{model}\": {e}"))?;
            *crate::util::locked(&c.model) = Some(wanted);
        }
        if mode == CLAUDE_AUTO {
            self.set_claude_mode(CLAUDE_AUTO).await?;
        }
        // The model's options, where the session offers them for this model.
        for option in selection.options.iter().flatten() {
            let (id, value) = match (option.id.as_str(), &option.value) {
                // Ultrathink is asked for in the message (`prompt`), at the model's own effort.
                ("effort" | "reasoningEffort", OptionValue::Choice(level))
                    if level == super::claude::ULTRATHINK =>
                {
                    ("effort", "default".to_owned())
                }
                ("effort" | "reasoningEffort", OptionValue::Choice(level)) => {
                    ("effort", level.clone())
                }
                ("fastMode", OptionValue::Switch(on)) => {
                    ("fast", if *on { "on" } else { "off" }.to_owned())
                }
                ("ultracode", OptionValue::Switch(on)) => {
                    ("ultracode", if *on { "on" } else { "off" }.to_owned())
                }
                _ => continue,
            };
            let refused = match self.write_option(id, &value, true).await {
                Ok(_) => self
                    .config_option(id)
                    .is_none_or(|o| o["currentValue"] != value.as_str()),
                Err(e) => {
                    tracing::warn!(option = %option.id, "Claude Code did not take a model option: {e}");
                    true
                }
            };
            // Said for what the picker offers for this model: a choice kept
            // from another model is only passed over.
            if refused
                && !matches!(value.as_str(), "off" | "default")
                && let Some(label) = super::claude::offered_option(model, &option.id)
            {
                crate::util::locked(&c.notes).say(format!(
                    "Claude Code does not offer \"{label}: {value}\" for {model} here, so this session runs without it."
                ));
            }
        }
        Ok(())
    }

    /// The model, its options and the mode an Antigravity turn wants (t3code
    /// `applyAntigravityAcpModelSelection`, the ACP adapter's option
    /// selections and `antigravityCliSessionMode`).
    async fn apply_antigravity_selection(&self, input: &TurnInput) -> Result<(), String> {
        use crate::antigravity::acp::{self as aga, ModelChoice};
        let options = || crate::util::locked(&self.session)["configOptions"].clone();
        let current = options();
        let model_id = aga::model_option(&current)
            .and_then(|o| o["id"].as_str())
            .map(str::to_owned);
        match aga::choose_model(
            &current,
            input.model_selection.model.as_str(),
            Some(crate::antigravity::DEFAULT_CHAT_MODEL),
        ) {
            ModelChoice::Keep => {}
            ModelChoice::Set(model) | ModelChoice::SetUnlisted(model) => match &model_id {
                Some(id) => self
                    .set_option(id, &model)
                    .await
                    .map_err(|e| format!("The agent did not accept the model \"{model}\": {e}"))?,
                None => {
                    self.rpc
                        .request(
                            "session/set_model",
                            json!({ "sessionId": self.session_id, "modelId": model }),
                        )
                        .await
                        .map_err(|e| {
                            format!(
                                "The agent did not accept the model \"{model}\": {}",
                                crate::antigravity::launch::explain(&e)
                            )
                        })?;
                }
            },
            ModelChoice::Unavailable(message) => return Err(message),
        }
        for selection in input.model_selection.options.iter().flatten() {
            let OptionValue::Choice(value) = &selection.value else {
                continue;
            };
            let now = options();
            let is_mode = now.as_array().is_some_and(|o| {
                o.iter()
                    .any(|o| o["id"] == selection.id.as_str() && o["category"] == "mode")
            });
            if is_mode {
                continue;
            }
            if let Some(value) = aga::option_value(&now, &selection.id, value).map(str::to_owned)
                && let Err(e) = self.set_option(&selection.id, &value).await
            {
                tracing::warn!(option = %selection.id, "Antigravity did not take a model option: {e}");
            }
        }
        let now = options();
        let mode_option = now
            .as_array()
            .and_then(|o| {
                o.iter()
                    .find(|o| o["category"] == "mode" && o["type"] == "select")
            })
            .cloned();
        if let Some(mode) = mode_option {
            let want = aga::resolved_mode_for_option_with(
                &mode,
                &input.runtime_mode,
                &input.interaction_mode,
            );
            if mode["currentValue"] != want
                && let Some(id) = mode["id"].as_str()
            {
                self.set_option(id, want)
                    .await
                    .map_err(|e| format!("Antigravity did not take its session mode: {e}"))?;
            }
        } else {
            let session = crate::util::locked(&self.session).clone();
            let want = aga::resolved_mode_for_session_with(
                &session,
                &input.runtime_mode,
                &input.interaction_mode,
            );
            let offered = session["modes"]["availableModes"]
                .as_array()
                .is_some_and(|m| m.iter().any(|m| m["id"] == want));
            if offered
                && session["modes"]["currentModeId"] != want
                && self
                    .rpc
                    .request(
                        "session/set_mode",
                        json!({ "sessionId": self.session_id, "modeId": want }),
                    )
                    .await
                    .is_ok()
            {
                crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(want);
            }
        }
        Ok(())
    }

    /// `session/set_config_option`; the session's options as the agent answers them.
    async fn set_option(&self, id: &str, value: &str) -> Result<(), String> {
        let answer = self
            .rpc
            .request(
                "session/set_config_option",
                json!({ "sessionId": self.session_id, "configId": id, "value": value }),
            )
            .await
            .map_err(|e| crate::antigravity::launch::explain(&e))?;
        let options = {
            let mut session = crate::util::locked(&self.session);
            if let Some(o) = answer["configOptions"].as_array() {
                session["configOptions"] = Value::Array(o.clone());
            } else if let Some(list) = session["configOptions"].as_array_mut()
                && let Some(option) = list.iter_mut().find(|o| o["id"] == id)
            {
                option["currentValue"] = json!(value);
            }
            session["configOptions"].clone()
        };
        if self.antigravity.is_some() {
            crate::antigravity::config_options_changed(&self.instance, &options);
        }
        Ok(())
    }

    /// The model and mode the turn wants, set on the session.
    async fn apply_selection(&self, input: &TurnInput) -> Result<(), String> {
        if self.antigravity.is_some() {
            return self.apply_antigravity_selection(input).await;
        }
        if let Some(claude) = &self.claude {
            return self.apply_claude_selection(claude, input).await;
        }
        if let Some(kind) = self.cli {
            return self.apply_cli_selection(kind, input).await;
        }
        let session = crate::util::locked(&self.session).clone();
        let model = input.model_selection.model.as_str();
        if !model.is_empty() && model != "default" {
            let option = session["configOptions"].as_array().and_then(|o| {
                o.iter()
                    .find(|o| o["category"] == "model" && o["type"] == "select")
                    .cloned()
            });
            if let Some(option) = option {
                if option["currentValue"] != model {
                    let _ = self.rpc.request("session/set_config_option", json!({ "sessionId": self.session_id, "configId": option["id"], "value": model })).await;
                }
            } else if session["models"]["currentModelId"] != model {
                let _ = self
                    .rpc
                    .request(
                        "session/set_model",
                        json!({ "sessionId": self.session_id, "modelId": model }),
                    )
                    .await;
            }
        }
        let modes = session["modes"]["availableModes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let current = session["modes"]["currentModeId"]
            .as_str()
            .map(str::to_owned);
        if input.interaction_mode == "plan" {
            let plan = modes
                .iter()
                .filter_map(|m| m["id"].as_str())
                .find(|id| id.ends_with("plan") || id.ends_with("architect"))
                .map(str::to_owned);
            if let Some(plan) = plan.filter(|p| Some(p) != current.as_ref()) {
                if self
                    .rpc
                    .request(
                        "session/set_mode",
                        json!({ "sessionId": self.session_id, "modeId": plan }),
                    )
                    .await
                    .is_ok()
                {
                    *crate::util::locked(&self.mode_before_plan) = current;
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(plan);
                }
            }
        } else {
            let before = crate::util::locked(&self.mode_before_plan).take();
            let Some(before) = before else { return Ok(()) };
            if self
                .rpc
                .request(
                    "session/set_mode",
                    json!({ "sessionId": self.session_id, "modeId": before }),
                )
                .await
                .is_ok()
            {
                crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(before);
            }
        }
        Ok(())
    }

    /// A select config option of the session, by id.
    fn config_option(&self, id: &str) -> Option<Value> {
        crate::util::locked(&self.session)["configOptions"]
            .as_array()?
            .iter()
            .find(|o| o["id"] == id && o["type"] == "select")
            .cloned()
    }

    /// Writes a select config option unless it holds `value` already; one
    /// the session doesn't list is skipped (with `listed_only`).
    async fn write_option(&self, id: &str, value: &str, listed_only: bool) -> Result<bool, String> {
        let option = self.config_option(id);
        if option.as_ref().is_some_and(|o| o["currentValue"] == value) {
            return Ok(false);
        }
        if listed_only
            && !option
                .as_ref()
                .is_some_and(|o| select_values(o).iter().any(|v| v == value))
        {
            return Ok(false);
        }
        self.set_option(id, value).await.map(|()| true)
    }

    /// A Grok, Kiro or fx turn's model, its options and the session's mode
    /// (each flavor's `applyModelSelection`, then the options it leaves to
    /// the shared loop).
    async fn apply_cli_selection(
        &self,
        kind: crate::acp_cli::Kind,
        input: &TurnInput,
    ) -> Result<(), String> {
        use crate::acp_cli::{Kind, fx, grok, kiro};
        let model = input.model_selection.model.as_str();
        let owned: &[&str] = match kind {
            Kind::Grok => &["reasoningEffort"],
            Kind::Kiro => &["reasoningEffort", kiro::AGENT],
            Kind::Fx => &[fx::MODE],
        };
        match kind {
            Kind::Grok => {
                let effort = choice(input, "reasoningEffort");
                let session = crate::util::locked(&self.session).clone();
                if self.init["protocolVersion"]
                    .as_u64()
                    .unwrap_or(PROTOCOL_VERSION)
                    <= 1
                {
                    // Protocol 1: the level goes as `session/set_model` metadata.
                    let mut sent = grok::set_model_params(
                        &self.session_id,
                        &session,
                        model,
                        effort.as_deref(),
                    );
                    if let Some(params) = sent.clone()
                        && let Err(e) = self.rpc.request("session/set_model", params.clone()).await
                    {
                        if params.get("_meta").is_none() {
                            return Err(format!("Grok did not accept the model: {e}"));
                        }
                        tracing::warn!("Grok skipped the requested reasoning effort: {e}");
                        sent = grok::set_model_params(&self.session_id, &session, model, None);
                        if let Some(params) = &sent {
                            self.rpc
                                .request("session/set_model", params.clone())
                                .await
                                .map_err(|e| format!("Grok did not accept the model: {e}"))?;
                        }
                    }
                    if let Some(params) = sent {
                        let mut session = crate::util::locked(&self.session);
                        session["models"]["currentModelId"] = params["modelId"].clone();
                        if let Some(e) = params["_meta"]["reasoningEffort"].as_str()
                            && let Some(m) = session["models"]["availableModels"]
                                .as_array_mut()
                                .and_then(|a| {
                                    a.iter_mut().find(|m| m["modelId"] == params["modelId"])
                                })
                        {
                            m["_meta"]["reasoningEffort"] = json!(e);
                        }
                    }
                } else {
                    let wanted = Some(grok::model_id(model)).filter(|m| *m != grok::DEFAULT_MODEL);
                    let current = crate::util::locked(&self.session)["configOptions"]
                        .as_array()
                        .and_then(|o| o.iter().find(|o| o["category"] == "model").cloned());
                    if let Some(m) =
                        wanted.filter(|m| current.as_ref().is_none_or(|c| c["currentValue"] != *m))
                    {
                        self.rpc
                            .request(
                                "session/set_model",
                                json!({ "sessionId": self.session_id, "modelId": m }),
                            )
                            .await
                            .map_err(|e| format!("Grok did not accept the model: {e}"))?;
                    }
                    let level = crate::util::locked(&self.session)["configOptions"]
                        .as_array()
                        .and_then(|o| {
                            o.iter()
                                .find(|o| o["category"] == "thought_level" && o["type"] == "select")
                                .cloned()
                        });
                    if let (Some(e), Some(level)) = (effort, level)
                        && let Some(id) = level["id"].as_str()
                        && let Err(e) = self.write_option(id, &e, true).await
                    {
                        tracing::warn!("Grok skipped the requested reasoning effort: {e}");
                    }
                }
            }
            Kind::Kiro => {
                // The agent first: switching applies the agent's own model.
                let mut switched = false;
                if let Some(agent) = choice(input, kiro::AGENT)
                    && let Some(option) = self.config_option(kiro::AGENT)
                    && option["currentValue"] != agent.as_str()
                {
                    if select_values(&option).contains(&agent) {
                        self.set_option(kiro::AGENT, &agent).await.map_err(|e| {
                            format!("Kiro did not switch to the agent \"{agent}\": {e}")
                        })?;
                        switched = true;
                    } else {
                        tracing::warn!("Kiro does not list the thread's agent");
                    }
                }
                let option = crate::util::locked(&self.session)["configOptions"]
                    .as_array()
                    .and_then(|o| {
                        o.iter()
                            .find(|o| o["id"] == kiro::MODEL || o["category"] == "model")
                            .cloned()
                    });
                let is_select = option.as_ref().is_some_and(|o| o["type"] == "select");
                let current = option
                    .as_ref()
                    .filter(|_| is_select)
                    .and_then(|o| o["currentValue"].as_str())
                    .map(str::to_owned);
                let selected = model.trim();
                let is_default = selected.is_empty() || selected == kiro::DEFAULT_MODEL;
                // A new session runs Kiro's default already, unless an agent switch moved it.
                if !(is_default && !is_select && !switched) {
                    let requested = if is_default {
                        kiro::default_model_id(&self.instance)
                    } else {
                        selected.to_owned()
                    };
                    if Some(&requested) != current.as_ref() {
                        let id = option
                            .as_ref()
                            .and_then(|o| o["id"].as_str())
                            .unwrap_or(kiro::MODEL)
                            .to_owned();
                        self.set_option(&id, &requested).await.map_err(|e| {
                            format!("Kiro did not accept the model \"{requested}\": {e}")
                        })?;
                    }
                }
                if let Some(effort) = choice(input, "reasoningEffort")
                    && let Err(e) = self.write_option(kiro::EFFORT, &effort, true).await
                {
                    tracing::warn!("Kiro rejected the reasoning effort {effort}: {e}");
                }
                self.write_option(
                    kiro::AUTOPILOT,
                    kiro::autopilot_value(&input.runtime_mode),
                    true,
                )
                .await
                .map_err(|e| format!("Kiro did not take its autopilot setting: {e}"))?;
            }
            Kind::Fx => {
                self.apply_fx_mode(&input.runtime_mode).await?;
                self.apply_fx_model(input).await?;
                if choice(input, fx::EFFORT).is_none() {
                    // A thread without an effort starts at medium.
                    self.write_option(fx::EFFORT, fx::DEFAULT_EFFORT, true)
                        .await
                        .map_err(|e| format!("fx did not take its effort: {e}"))?;
                }
            }
        }
        // The thread's other options, where the session has an option of that id.
        for selection in input.model_selection.options.iter().flatten() {
            let OptionValue::Choice(value) = &selection.value else {
                continue;
            };
            if owned.contains(&selection.id.as_str()) {
                continue;
            }
            if let Err(e) = self.write_option(&selection.id, value, true).await {
                tracing::warn!(option = %selection.id, "the agent did not take a model option: {e}");
            }
        }
        Ok(())
    }

    /// fx's session mode for the runtime mode:
    /// the first write after a session opens always goes out.
    async fn apply_fx_mode(&self, runtime_mode: &str) -> Result<(), String> {
        use crate::acp_cli::fx;
        let (advertised, current) = {
            let session = crate::util::locked(&self.session);
            let ids: Vec<String> = session["modes"]["availableModes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect();
            (
                ids,
                session["modes"]["currentModeId"]
                    .as_str()
                    .map(str::to_owned),
            )
        };
        let requested = fx::session_mode(runtime_mode);
        let listed: Vec<&str> = advertised.iter().map(String::as_str).collect();
        let Some(target) = fx::mode_id(requested, &listed) else {
            let shown = if listed.is_empty() {
                "no modes".to_owned()
            } else {
                listed.join(", ")
            };
            return Err(format!(
                "fx cannot run in mode \"{requested}\"; it advertises {shown}."
            ));
        };
        let unwritten = self.mode_unwritten.load(Ordering::SeqCst);
        if current.as_deref() != Some(target) {
            self.rpc
                .request(
                    "session/set_mode",
                    json!({ "sessionId": self.session_id, "modeId": target }),
                )
                .await
                .map_err(|e| format!("fx did not take its mode: {e}"))?;
            crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(target);
        } else if unwritten {
            self.rpc
                .request(
                    "session/set_config_option",
                    json!({ "sessionId": self.session_id, "configId": fx::MODE, "value": target }),
                )
                .await
                .map_err(|e| format!("fx did not take its mode: {e}"))?;
        }
        self.mode_unwritten.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// fx's backend and model: the backend
    /// first, as its models change with it; put back if the model fails.
    async fn apply_fx_model(&self, input: &TurnInput) -> Result<(), String> {
        use crate::acp_cli::fx;
        let backend = self.config_option(fx::PROVIDER);
        let backends = backend.as_ref().map(select_values).unwrap_or_default();
        let original_backend = backend
            .as_ref()
            .and_then(|b| b["currentValue"].as_str())
            .map(str::to_owned);
        let original_model = self
            .config_option(fx::MODEL)
            .and_then(|m| m["currentValue"].as_str().map(str::to_owned));
        let requested = input.model_selection.model.trim();
        let is_default = requested.is_empty() || requested == fx::DEFAULT_MODEL;
        let target: Option<(Option<String>, String)> = if is_default {
            let config = crate::acp_cli::config(&self.instance);
            match crate::acp_cli::resolve(crate::acp_cli::Kind::Fx, &config) {
                Ok(exe) => fx::default_choice(&exe, &config, std::path::Path::new(&self.cwd))
                    .await
                    .map(|(b, m)| (Some(b), m)),
                Err(_) => None,
            }
        } else {
            let listed: Vec<&str> = backends.iter().map(String::as_str).collect();
            let (b, m) = fx::parse_slug(requested, &listed);
            Some((b.map(str::to_owned), m.to_owned()))
        };
        let Some((target_backend, target_model)) = target else {
            return Ok(());
        };
        let can_select = target_backend.as_ref().is_none_or(|b| {
            backend.is_some() && (original_backend.as_ref() == Some(b) || backends.contains(b))
        });
        let changing = can_select
            && backend.is_some()
            && target_backend
                .as_ref()
                .is_some_and(|b| original_backend.as_ref() != Some(b));
        let result = async {
            if changing && let Some(b) = &target_backend {
                self.set_option(fx::PROVIDER, b).await?;
            }
            let model_option = self.config_option(fx::MODEL);
            let current = model_option
                .as_ref()
                .and_then(|m| m["currentValue"].as_str())
                .map(str::to_owned);
            if current.as_ref() == Some(&target_model) || (is_default && !can_select) {
                return Ok(());
            }
            if is_default
                && !model_option
                    .as_ref()
                    .is_some_and(|m| select_values(m).contains(&target_model))
            {
                return Err(
                    "The default fx model is unavailable on its configured backend.".to_owned(),
                );
            }
            self.set_option(fx::MODEL, &target_model).await
        }
        .await;
        if result.is_err()
            && changing
            && let Some(b) = &original_backend
        {
            let _ = self.set_option(fx::PROVIDER, b).await;
            if let Some(m) = &original_model
                && self
                    .config_option(fx::MODEL)
                    .is_some_and(|o| o["currentValue"] != m.as_str())
            {
                let _ = self.set_option(fx::MODEL, m).await;
            }
        }
        result.map_err(|e| format!("fx did not take the model \"{requested}\": {e}"))
    }

    /// The prompt's content blocks: images the agent takes, then the text
    /// (with the instructions about Domovoi's tools on the session's first).
    fn prompt(&self, input: &TurnInput) -> Vec<Value> {
        use base64::Engine as _;
        let mut blocks = vec![];
        if self.antigravity.is_some() {
            blocks = crate::antigravity::protocol::attachment_blocks(
                &input.images,
                &input.files,
                &self.prompt_caps,
            );
        } else if self.prompt_caps["image"] == true || self.cli == Some(crate::acp_cli::Kind::Grok)
        {
            // Grok takes images though it says it doesn't.
            for (mime, path) in &input.images {
                if let Ok(bytes) = std::fs::read(path) {
                    blocks.push(json!({ "type": "image", "mimeType": mime, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
                }
            }
        }
        if self.claude.is_some() {
            // A `$skill` mention: Claude expands `/skill` at the start of the last text block.
            let mut texts =
                crate::skills::claude_dispatch(&input.text, &crate::skills::claude(&self.instance))
                    .unwrap_or_else(|| vec![input.text.clone()]);
            super::claude::ask_ultrathink(&input.model_selection, &mut texts);
            blocks.extend(
                texts
                    .into_iter()
                    .map(|text| json!({ "type": "text", "text": text })),
            );
            return blocks;
        }
        let leading_command = input.text.trim_start().starts_with('/');
        let mut instructions = Vec::new();
        let legacy_antigravity = self.antigravity.is_some() && !self.appends_system_prompt;
        if legacy_antigravity && !leading_command {
            instructions.push(crate::agent_instructions::question_guidance(
                "ask_question",
                Some(&input.interaction_mode),
            ));
        }
        if crate::mcp::session_for(&input.thread_id).is_some()
            && !leading_command
            && !self.instructed.swap(true, Ordering::SeqCst)
        {
            instructions.push(crate::agent_instructions::system_prompt());
        }
        let text = if instructions.is_empty() {
            input.text.clone()
        } else {
            format!(
                "<domovoi_instructions>\n{}\n</domovoi_instructions>\n\n<user_request>\n{}\n</user_request>",
                instructions.join("\n\n"),
                input.text
            )
        };
        blocks.push(json!({ "type": "text", "text": text }));
        blocks
    }

    /// Runs one turn. Returns the turn and whether the agent is still usable.
    pub async fn run_turn(
        &self,
        mut turn: Turn,
        input: TurnInput,
        mut controls: mpsc::UnboundedReceiver<Control>,
    ) -> (Turn, bool) {
        turn.session(
            ProviderSessionStatus::Ready,
            &input.cwd,
            &input.model_selection.model,
            None,
        );
        turn.thread_status(ProviderThreadStatus::Active, Some(&self.session_id));
        self.stop_idle_drain().await;
        // The run shows a turn Claude began itself: it is at work already.
        let begun = turn.run.started_by_agent == Some(true);
        // What came of such a turn so far. A run the user started meanwhile shows it too.
        let mut replay = std::collections::VecDeque::new();
        let mut background = BTreeMap::new();
        let mut children = HashMap::new();
        if let Some(c) = &self.claude {
            let mut between = crate::util::locked(&c.between);
            replay.extend(std::mem::take(&mut between.begun));
            background = std::mem::take(&mut between.background);
            children = std::mem::take(&mut between.children);
            between.ended = None;
            c.attended.store(input.attended, Ordering::SeqCst);
        }
        let mut events = self.events.lock().await;
        while let Ok(ev) = events.try_recv() {
            match ev {
                ev if !matches!(ev, Incoming::Closed)
                    && (!replay.is_empty()
                        || (self.claude.is_some() && begins_a_turn(&ev, &self.session_id))) =>
                {
                    replay.push_back(ev)
                }
                Incoming::Closed => {
                    self.broken.store(true, Ordering::SeqCst);
                    turn.complete(
                        TurnEnd::Failed,
                        Some(if self.claude.is_some() {
                            "Claude Code exited."
                        } else {
                            "The ACP agent exited."
                        }),
                    );
                    return (turn, false);
                }
                // What Claude asked since the last turn was never shown: declined, not left waiting.
                Incoming::Request { id, method, params } if self.claude.is_some() => {
                    self.decline_idle(id, &method, &params).await
                }
                Incoming::Notification { method, params }
                    if self.claude.is_some() && method == "session/update" =>
                {
                    self.idle_update(&params)
                }
                // A terminal asked about between turns is answered still.
                Incoming::Request { id, method, params }
                    if method.starts_with("terminal/") && self.terminals.is_some() =>
                {
                    self.terminal_request(
                        id,
                        &method,
                        params,
                        turn.run.id.as_str(),
                        &input.runtime_mode,
                    )
                    .await;
                }
                _ => {}
            }
        }
        // `/logout` alone: Domovoi signs no account out (the Google one is the
        // machine's shared agy sign-in); the turn says where to do it.
        if self.antigravity.is_some()
            && crate::antigravity::auth::is_logout_prompt(&input.text, !input.images.is_empty())
        {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.item(
                "logout",
                Work::Notice {
                    message: crate::antigravity::auth::sign_out_answer(&self.instance),
                },
                TurnItemStatus::Completed,
            );
            turn.complete(TurnEnd::Completed, None);
            return (turn, self.usable());
        }
        if self.antigravity.is_some()
            && let Some(refused) = crate::antigravity::protocol::goal_control(
                &input.text,
                !input.images.is_empty() || !input.files.is_empty(),
            )
        {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(refused));
            return (turn, self.usable());
        }
        if self.antigravity.is_some() {
            let trimmed = input.text.trim_start();
            let is_goal = trimmed.strip_prefix("/goal").is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(char::is_whitespace)
            });
            if is_goal {
                let acct = crate::antigravity::account(&self.instance);
                let has_catalog = acct.commands_by_cwd.contains_key(&self.cwd)
                    || !acct.slash_commands.is_empty();
                if has_catalog
                    && !crate::antigravity::supports_native_goals(&self.instance, Some(&self.cwd))
                {
                    turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
                    turn.complete(
                        TurnEnd::Failed,
                        Some("This Antigravity runtime does not advertise native /goal support."),
                    );
                    return (turn, self.usable());
                }
            }
        }
        if !begun && let Err(e) = self.apply_selection(&input).await {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(&e));
            return (turn, self.usable());
        }
        turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
        if self
            .claude
            .as_ref()
            .is_some_and(|c| c.lost.swap(false, Ordering::SeqCst))
        {
            let message = "Claude Code no longer has this conversation's session, so it started a new one: it does not remember the earlier turns.".to_owned();
            turn.item(
                "claude-session-lost",
                Work::Notice { message },
                TurnItemStatus::Completed,
            );
        }
        if let Some(c) = &self.claude {
            let notes = std::mem::take(&mut crate::util::locked(&c.notes).waiting);
            turn.notices("claude-session", notes);
        }
        let prompt = self.prompt(&input);
        // Where the agent's session log stands, to read what this prompt adds to it.
        let log_snapshot = self.antigravity.as_ref().and_then(|a| {
            crate::antigravity::protocol::log_snapshot(&a.profile_home, &self.session_id)
        });
        let log_mark = log_snapshot.map(|m| m.idx);
        if !begun
            && let Some(ag) = &self.antigravity
            && !ag.mcp_waited.swap(true, Ordering::SeqCst)
        {
            crate::antigravity::launch::wait_for_profile_mcp_servers(
                &ag.profile_home,
                ag.spawned_at,
            )
            .await;
        }
        let rpc = self.rpc.clone();
        let session_id = self.session_id.clone();
        let (done_tx, mut done) = tokio::sync::oneshot::channel();
        if !begun {
            tokio::spawn(async move {
                let _ = done_tx.send(
                    rpc.request(
                        "session/prompt",
                        json!({ "sessionId": session_id, "prompt": prompt }),
                    )
                    .await,
                );
            });
        }
        let antigravity = self.antigravity.is_some();
        let claude = self.claude.is_some();
        let mut state = TurnState {
            antigravity,
            interaction_mode: input.interaction_mode.clone(),
            plan_key: if claude {
                format!("claude-plan:{}", turn.run.id)
            } else {
                format!("antigravity-plan:{}", turn.run.id)
            },
            ..TurnState::default()
        };
        state.claude.background = background;
        state.claude.children = children;
        state.claude.waiting = begun;
        if claude {
            state.publish_claude_background(&mut turn);
        }
        if let Some(c) = &self.claude {
            let waiting = std::mem::take(&mut crate::util::locked(&c.between).sign_ins);
            for sign_in in waiting.into_iter().filter(McpSignIn::still_open) {
                self.ask_to_sign_in(&mut state, &mut turn, sign_in, None);
            }
        }
        let steers: Arc<std::sync::Mutex<SteerWaits>> = Arc::default();
        let mut interrupted = false;
        let mut prompt_done = begun;
        let mut message_questions_ready = false;
        let mut ag_usage_limit_hit = false;
        let mut awaiting_background = begun;
        // Claude is in a turn it began itself, which its result ends.
        let mut own_turn = begun;
        let mut wake_activity_seen = false;
        let mut parent_step_before_wake: Option<i64> = None;
        let mut wake_deadline: Option<tokio::time::Instant> =
            begun.then(|| tokio::time::Instant::now() + claude_command_wait());
        let mut settle_deadline: Option<tokio::time::Instant> = None;
        let mut poll = tokio::time::interval(antigravity_poll_interval());
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let inactivity_limit = crate::antigravity::activity::inactivity_limit();
        let mut timed_out = false;
        let mut queued_at_deadline: Option<usize> = None;
        let grace = tokio::time::sleep(std::time::Duration::MAX / 4);
        tokio::pin!(grace);
        let sign_in = async {
            match &self.antigravity {
                Some(a) => a.auth_url.wait().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(sign_in);
        let (end, error) = loop {
            let watch_quiet = antigravity
                && !interrupted
                && !timed_out
                && state.asked.is_empty()
                && state.questions.is_empty();
            let quiet_deadline = state.activity.deadline(inactivity_limit);
            if watch_quiet && tokio::time::Instant::now() >= quiet_deadline {
                if queued_at_deadline.is_none() {
                    if let Some(ag) = &self.antigravity {
                        state.poll_antigravity_activity(&mut turn, ag, &self.session_id, log_mark);
                    }
                    if tokio::time::Instant::now() < state.activity.deadline(inactivity_limit) {
                        continue;
                    }
                    // Process the ACP updates already queued. New traffic
                    // must show progress to postpone the deadline.
                    queued_at_deadline = Some(events.len());
                }
                if queued_at_deadline == Some(0)
                    && !events.is_closed()
                    && controls.is_empty()
                    && (prompt_done || done.is_empty())
                {
                    let now = tokio::time::Instant::now();
                    tracing::warn!(thread = %turn.thread_id, run = %turn.run.id, session = %self.session_id,
                        last_progress = state.activity.source, quiet_ms = now.duration_since(state.activity.last_progress).as_millis() as u64,
                        running_commands = state.activity.running_commands(), "Antigravity turn reached the inactivity limit");
                    self.broken.store(true, Ordering::SeqCst);
                    timed_out = true;
                    let deadline = now + cancel_grace();
                    let cancel = self.rpc.notify(
                        "session/cancel",
                        Some(json!({ "sessionId": self.session_id })),
                    );
                    if !matches!(tokio::time::timeout_at(deadline, cancel).await, Ok(Ok(()))) {
                        break inactivity_failure(&turn, "send_failed");
                    }
                    grace.as_mut().reset(deadline);
                    continue;
                }
            } else {
                queued_at_deadline = None;
            }
            tokio::select! {
                answer = &mut done, if !prompt_done => {
                    // The reader passed on what came before the answer first: take it in.
                    while let Ok(ev) = events.try_recv() {
                        if claude && matches!(ev, Incoming::Request { .. }) {
                            // A subagent that goes on asks already: answered in its turn.
                            replay.push_back(ev);
                            break;
                        }
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    if let Ok(Ok(r)) = &answer
                        && antigravity
                        && let Some((input_tokens, cached, output, reasoning)) = crate::antigravity::acp::prompt_usage(&r["usage"])
                    {
                        let window = state.window.clone();
                        turn.token_usage(WindowUse {
                            used_tokens: window.as_ref().map_or(input_tokens, |w| w.0),
                            max_tokens: window.and_then(|w| w.1),
                            input_tokens,
                            cached_input_tokens: cached,
                            output_tokens: output,
                            reasoning_output_tokens: reasoning,
                        });
                    }
                    if timed_out {
                        break inactivity_failure(&turn, match &answer {
                            Ok(Ok(r)) if r["stopReason"] == "cancelled" => "acknowledged",
                            Ok(Ok(_)) => "prompt_finished",
                            _ => "prompt_failed",
                        });
                    }
                    if let (Ok(Ok(r)), Some(a)) = (&answer, &self.antigravity)
                        && !interrupted
                        && r["stopReason"] != "cancelled"
                        && let Some(failure) = crate::antigravity::protocol::outcome_for_mark(
                            &a.profile_home,
                            &self.session_id,
                            log_snapshot,
                            r["stopReason"].as_str(),
                            false,
                        )
                    {
                        if failure.broken_session {
                            self.broken.store(true, Ordering::SeqCst);
                        }
                        if failure.usage_limit {
                            let reset = failure
                                .reset_at
                                .map(domovoi_model::typed::Timestamp::from)
                                .or_else(|| {
                                    crate::usage_limits::exhausted_reset_at_for_model(
                                        &self.instance,
                                        Some(&input.model_selection.model),
                                    )
                                });
                            turn.usage_limited(reset);
                            ag_usage_limit_hit = true;
                        }
                        break (TurnEnd::Failed, Some(failure.message));
                    }
                    message_questions_ready = matches!(&answer, Ok(Ok(r)) if r["stopReason"] == "end_turn");
                    if let (Ok(Ok(r)), true) = (&answer, claude) {
                        // What the turn's model calls took, against the window last reported.
                        let n = |key: &str| r["usage"][key].as_u64().unwrap_or(0);
                        let input_tokens = n("inputTokens") + n("cachedReadTokens") + n("cachedWriteTokens");
                        if input_tokens > 0 {
                            let window = state.window.clone();
                            turn.token_usage(WindowUse {
                                used_tokens: window.as_ref().map_or(input_tokens + n("outputTokens"), |w| w.0),
                                max_tokens: window.and_then(|w| w.1),
                                input_tokens,
                                cached_input_tokens: n("cachedReadTokens"),
                                output_tokens: n("outputTokens"),
                                reasoning_output_tokens: 0,
                            });
                        }
                    }
                    let outcome = match answer {
                        // Claude's plan was taken and it was told to keep planning,
                        // which ends its turn as a stop: the plan is the turn's result.
                        Ok(Ok(r)) if claude && state.claude.plan_captured && !interrupted && r["stopReason"] == "cancelled" => (TurnEnd::Completed, None),
                        Ok(Ok(r)) => match r["stopReason"].as_str() {
                            Some("cancelled") => (TurnEnd::Interrupted, None),
                            Some("refusal") => (TurnEnd::Failed, Some("The agent refused to go on.".to_owned())),
                            _ if interrupted => (TurnEnd::Interrupted, None),
                            _ => (TurnEnd::Completed, None),
                        },
                        Ok(Err(_)) if interrupted => (TurnEnd::Interrupted, None),
                        Ok(Err(e)) if antigravity && crate::antigravity::launch::sign_in_required(&e) => {
                            self.signed_out();
                            (TurnEnd::Failed, Some(crate::antigravity::SIGN_IN_REQUIRED.to_owned()))
                        }
                        Ok(Err(e)) if antigravity => {
                            let explained = crate::antigravity::launch::explain(&e);
                            if let Some(parsed_reset) = crate::failover::classify_usage_limit_error(&explained) {
                                let reset = parsed_reset
                                    .map(domovoi_model::typed::Timestamp::from)
                                    .or_else(|| {
                                        crate::usage_limits::exhausted_reset_at_for_model(
                                            &self.instance,
                                            Some(&input.model_selection.model),
                                        )
                                    });
                                turn.usage_limited(reset);
                                ag_usage_limit_hit = true;
                            }
                            (TurnEnd::Failed, Some(format!("Antigravity failed the turn: {explained}")))
                        }
                        Ok(Err(e)) if claude => {
                            use crate::claude_acp::Refusal;
                            let claude = self.claude.as_ref();
                            if crate::model_services::failures::suggests_balance(
                                crate::claude_acp::classify(&e).0.as_ref(),
                            ) {
                                if let Some(id) = claude.and_then(|c| c.service_id.as_deref())
                                    && let Some(state) = crate::state::STATE.get()
                                {
                                    crate::model_services::balance::note_usage(
                                        &state.paths.userdata,
                                        id,
                                        true,
                                    );
                                }
                            }
                            let (refusal, said) = crate::claude_acp::classify_for(
                                claude.and_then(|claude| claude.service.as_deref()),
                                &e,
                            );
                            match refusal {
                                // The latest reset: resuming then finds every limit open again.
                                Some(Refusal::UsageLimit(reset)) => turn.usage_limited(state.claude.limit_reset().or(reset)),
                                Some(Refusal::Subscription | Refusal::SignedOut) => crate::claude_acp::account::forget(&self.instance),
                                _ if !state.claude.rejected_limits.is_empty() => turn.usage_limited(state.claude.limit_reset()),
                                _ => {}
                            }
                            (TurnEnd::Failed, Some(said))
                        }
                        // Grok's and Kiro's prompt errors carry a message meant for the user.
                        Ok(Err(crate::jsonrpc::RpcError::Remote(e))) if self.cli.is_some() && e["message"].as_str().is_some_and(|m| !m.trim().is_empty()) => {
                            if self.cli == Some(crate::acp_cli::Kind::Grok) && e["code"] == crate::acp_cli::grok::RATE_LIMITED {
                                turn.usage_limited(None);
                            }
                            (TurnEnd::Failed, Some(bounded(e["message"].as_str().unwrap_or_default().trim(), 2000)))
                        }
                        Ok(Err(e)) => (TurnEnd::Failed, Some(format!("The ACP agent failed the turn: {e}"))),
                        Err(_) => (TurnEnd::Failed, Some("The ACP agent stopped answering.".to_owned())),
                    };
                    // Claude replied but commands it left in the background go on:
                    // the run waits for its report (a turn Claude starts by
                    // itself, whose result ends it), a while and not forever.
                    if outcome.0 == TurnEnd::Completed && !interrupted && claude && state.claude.awaited() > 0 {
                        prompt_done = true;
                        awaiting_background = true;
                        state.claude_waits(&mut turn);
                        wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                        continue;
                    }
                    if outcome.0 == TurnEnd::Completed
                        && !interrupted
                        && let Some(ag) = &self.antigravity
                    {
                        let _ = state.poll_antigravity_subagents(&mut turn, ag, &self.session_id);
                        if state.has_awaitable_background(ag, &self.session_id) {
                            prompt_done = true;
                            awaiting_background = true;
                            parent_step_before_wake = crate::antigravity::child_work::latest_step_idx(&ag.profile_home, &self.session_id);
                            state.activity.progress("background work started");
                            continue;
                        }
                    }
                    break outcome;
                }
                _ = poll.tick(), if antigravity && !timed_out && (!state.bg_subagents.is_empty() || awaiting_background || state.activity.running_commands() > 0) => {
                    if let Some(ag) = &self.antigravity {
                        state.poll_antigravity_activity(&mut turn, ag, &self.session_id, log_mark);
                        if awaiting_background {
                            if !state.bg_subagents.is_empty() {
                                wake_deadline = None;
                                settle_deadline = None;
                            } else if !wake_activity_seen {
                                wake_deadline.get_or_insert_with(|| tokio::time::Instant::now() + wake_start_deadline());
                            } else if state.active_tools.is_empty() && state.asked.is_empty() && state.questions.is_empty() {
                                if crate::antigravity::child_work::parent_turn_settled(&ag.profile_home, &self.session_id, parent_step_before_wake) {
                                    while let Ok(ev) = events.try_recv() {
                                        if let Incoming::Notification { method, params } = ev
                                            && method == "session/update" && self.current_turn_event(&params)
                                        {
                                            self.update(&mut state, &mut turn, &params, &steers);
                                        }
                                    }
                                    break (TurnEnd::Completed, None);
                                }
                                settle_deadline.get_or_insert_with(|| tokio::time::Instant::now() + wake_settle_deadline());
                            } else {
                                settle_deadline = None;
                            }
                        }
                    }
                }
                _ = tokio::time::sleep_until(wake_deadline.unwrap_or_else(tokio::time::Instant::now)), if wake_deadline.is_some() && !timed_out && (!claude || interrupted || (state.asked.is_empty() && state.claude.forms.is_empty() && state.claude.children_at_work().next().is_none())) => {
                    // What came as the wait ran out is taken in first: it may go on.
                    if claude && !interrupted && !events.is_empty() {
                        wake_deadline = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(1));
                        continue;
                    }
                    while let Ok(ev) = events.try_recv() {
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    break (if interrupted { TurnEnd::Interrupted } else { TurnEnd::Completed }, None);
                }
                _ = tokio::time::sleep_until(settle_deadline.unwrap_or_else(tokio::time::Instant::now)), if settle_deadline.is_some() && !timed_out => {
                    while let Ok(ev) = events.try_recv() {
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    break (TurnEnd::Completed, None);
                }
                Some(c) = controls.recv() => match c {
                    Control::Respond { request_id, decision, answers } => {
                        let pending = state.asked.len() + state.questions.len();
                        if let Some((rpc_id, params)) = state.questions.remove(&request_id) {
                            let reply = crate::antigravity::acp::question_answer(&params, answers.as_ref()).filter(|_| decision != "cancel" && decision != "decline");
                            let _ = self.rpc.respond(rpc_id, reply.unwrap_or_else(|| json!({ "outcome": { "outcome": "cancelled" } }))).await;
                            turn.resolve_request(&request_id, &decision, answers.as_ref());
                        } else if let Some((rpc_id, params)) = state.xai_questions.remove(&request_id) {
                            let given = answers.as_ref().filter(|_| decision != "cancel" && decision != "decline");
                            let _ = self.rpc.respond(rpc_id, crate::acp_cli::grok::question_answer(&params, given)).await;
                            turn.resolve_request(&request_id, &decision, answers.as_ref());
                        } else if let Some(sign_in) = state.claude.sign_ins.remove(&request_id) {
                            let given = answers.as_ref()
                                .filter(|_| super::turn::decision_allows(&decision))
                                .and_then(|a| a.get(mcp_sign_in::QUESTION))
                                .and_then(Value::as_str);
                            // The address holds a code: what is kept is that it was answered.
                            turn.resolve_request(&request_id, &decision, None);
                            match sign_in.answered(given).await {
                                mcp_sign_in::Answer::Opened => {
                                    let _ = self.rpc.respond(sign_in.request, json!({ "action": "accept" })).await;
                                }
                                mcp_sign_in::Answer::Declined => {
                                    let _ = self.rpc.respond(sign_in.request, json!({ "action": "decline" })).await;
                                }
                                mcp_sign_in::Answer::Again(problem) => self.ask_to_sign_in(&mut state, &mut turn, sign_in, Some(problem)),
                            }
                        } else if let Some((rpc_id, params)) = state.antigravity_forms.remove(&request_id) {
                            let given = answers.as_ref().filter(|a| !a.is_empty()).filter(|_| super::turn::decision_allows(&decision));
                            let reply = given.map_or_else(|| json!({ "action": "decline" }), |a| crate::antigravity::acp::elicitation_answer(&params, a));
                            let _ = self.rpc.respond(rpc_id, reply).await;
                        } else if let Some((rpc_id, params)) = state.claude.forms.remove(&request_id) {
                            let given = answers.as_ref().filter(|a| !a.is_empty()).filter(|_| super::turn::decision_allows(&decision));
                            let reply = given.map_or_else(|| json!({ "action": "decline" }), |a| crate::claude_acp::forms::answer(&params, a));
                            let _ = self.rpc.respond(rpc_id, reply).await;
                            turn.resolve_request(&request_id, &decision, given);
                        } else if let Some((rpc_id, options)) = state.asked.remove(&request_id) {
                            let (kind, session_offered, item) = state.asked_kinds.remove(&request_id).unwrap_or_default();
                            // A card that never offered "this session" is not answered with it.
                            let decision = if decision == "acceptForSession" && !session_offered { "accept".to_owned() } else { decision };
                            // Claude's "always" writes rules of its own choosing, some into
                            // the user's settings files. Allowed for the thread is kept by
                            // Domovoi instead, and Claude is answered for this once.
                            let mut answered = decision.as_str();
                            if let (Some(c), Some((tool, tool_input))) = (&self.claude, state.claude.asked.remove(&request_id))
                                && matches!(decision.as_str(), "acceptForSession" | "acceptAlways")
                            {
                                c.allow_for_thread(&input.thread_id, &tool, &tool_input);
                                answered = "accept";
                            }
                            if kind == "execute" && matches!(decision.as_str(), "accept" | "acceptForSession") {
                                let mut grants = crate::util::locked(&self.grants);
                                if decision == "acceptForSession" {
                                    grants.session = true;
                                } else {
                                    grants.turn = Some(turn.run.id.as_str().to_owned());
                                }
                            }
                            let outcome = permission_outcome(&options, answered);
                            if antigravity {
                                state.activity.permission_answered(&item, super::turn::decision_allows(answered) && outcome["outcome"]["outcome"] == "selected");
                            }
                            let _ = self.rpc.respond(rpc_id, outcome).await;
                            turn.resolve_request(&request_id, &decision, None);
                        }
                        if claude && awaiting_background {
                            wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                        }
                        if antigravity && pending > state.asked.len() + state.questions.len() {
                            state.activity.progress("user response");
                        }
                    }
                    Control::Interrupt => {
                        if timed_out {
                            continue;
                        }
                        interrupted = true;
                        let mut cancel = json!({ "sessionId": self.session_id });
                        if let Some(meta) = self.cli.and_then(crate::acp_cli::Kind::cancel_meta) {
                            cancel["_meta"] = meta;
                        }
                        let _ = self.rpc.notify("session/cancel", Some(cancel)).await;
                        // A cancelled turn answers what it asked as cancelled (ACP).
                        state.cancel_requests(&self.rpc, &mut turn).await;
                        if own_turn {
                            // Its last words are this run's, not the start of another.
                            wake_deadline = Some(tokio::time::Instant::now() + CLAUDE_STOP_WAIT);
                            continue;
                        }
                        if awaiting_background {
                            break (TurnEnd::Interrupted, None);
                        }
                        if antigravity {
                            grace.as_mut().reset(tokio::time::Instant::now() + cancel_grace());
                        } else if claude {
                            grace.as_mut().reset(tokio::time::Instant::now() + CLAUDE_CANCEL_GRACE);
                        }
                    }
                    // Claude replied and only waits: it is told in a prompt of its own, which goes on with this run.
                    Control::Steer { text, images, reply } if claude && awaiting_background && !own_turn && !interrupted => {
                        let (done_tx, next) = tokio::sync::oneshot::channel();
                        done = next;
                        prompt_done = false;
                        awaiting_background = false;
                        wake_deadline = None;
                        state.claude.waiting = false;
                        state.claude.command_ended = None;
                        state.publish_claude_background(&mut turn);
                        let params = json!({ "sessionId": self.session_id, "prompt": message_blocks(&text, &images) });
                        let rpc = self.rpc.clone();
                        tokio::spawn(async move {
                            let _ = done_tx.send(rpc.request("session/prompt", params).await);
                        });
                        let _ = reply.send(Ok(()));
                    }
                    Control::Steer { text, images, reply } => self.steer(text, images, reply, &steers),
                    Control::AwaitBackground { task_ids, waiting, reply } => {
                        let _ = reply.send(state.claude.await_commands(task_ids, waiting));
                        if claude {
                            state.publish_claude_background(&mut turn);
                            // It had replied, and only that kept the run open.
                            if awaiting_background && !own_turn && state.claude.awaited() == 0 {
                                break (TurnEnd::Completed, None);
                            }
                        }
                    }
                    // Claude's works in a session of its own, which is cancelled alone.
                    Control::StopSubagent { native_id, reply } if claude => {
                        let session = state.claude.children.iter()
                            .find(|(_, child)| child.running && child.native.as_deref() == Some(native_id.as_str()))
                            .map(|(session, _)| session.clone());
                        let stopped = match session {
                            Some(session) => {
                                state.cancel_child_requests(&self.rpc, &mut turn, &session).await;
                                state.claude.stopped_one = awaiting_background;
                                self.rpc.notify("session/cancel", Some(json!({ "sessionId": session }))).await
                                    .map_err(|e| format!("Claude Code did not take the stop: {e}"))
                            }
                            None => Err("This subagent is not running any more.".to_owned()),
                        };
                        let _ = reply.send(stopped);
                    }
                    Control::StopSubagent { reply, .. } => {
                        let _ = reply.send(Err("ACP agents' subagents can't be stopped one by one.".into()));
                    }
                },
                ev = async {
                    match replay.pop_front() {
                        Some(ev) => Some(ev),
                        None => events.recv().await,
                    }
                } => {
                    if let Some(queued) = &mut queued_at_deadline {
                        *queued = queued.saturating_sub(1);
                    }
                    if let Some(Incoming::Notification { params, .. }) = &ev
                        && !self.current_turn_event(params)
                    {
                        continue;
                    }
                    // Claude's wait for its background commands ends at their
                    // report, or when it has been quiet for long enough.
                    if awaiting_background && claude && !interrupted {
                        own_turn |= ev.as_ref().is_some_and(|ev| begins_a_turn(ev, &self.session_id));
                        wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                    }
                    if awaiting_background && !claude {
                        wake_activity_seen = true;
                        wake_deadline = None;
                        settle_deadline = None;
                    }
                    match ev {
                        None | Some(Incoming::Closed) => {
                            self.broken.store(true, Ordering::SeqCst);
                            if timed_out {
                                break inactivity_failure(&turn, "agent_exited");
                            }
                            let exited = if claude { "Claude Code exited." } else { "The ACP agent exited." };
                            break if interrupted { (TurnEnd::Interrupted, None) } else { (TurnEnd::Failed, Some(exited.to_owned())) };
                        }
                        Some(Incoming::Notification { method, params }) if method == "session/update" => {
                            let running = state.claude.awaited();
                            self.update(&mut state, &mut turn, &params, &steers);
                            if claude && awaiting_background {
                                let left = state.claude.awaited();
                                // The turn Claude began for a report ended: with
                                // others still running, it goes on waiting.
                                if std::mem::take(&mut state.claude.result_seen) {
                                    own_turn = false;
                                    state.claude.command_ended = None;
                                    if interrupted {
                                        break (TurnEnd::Interrupted, None);
                                    }
                                    if left == 0 {
                                        break (TurnEnd::Completed, None);
                                    }
                                    state.claude_waits(&mut turn);
                                } else if left == 0 && running > 0 && !own_turn {
                                    let wait = if std::mem::take(&mut state.claude.stopped_one) { CLAUDE_STOPPED_REPORT_WAIT } else { CLAUDE_REPORT_WAIT };
                                    wake_deadline = Some(tokio::time::Instant::now() + wait);
                                }
                            }
                        }
                        Some(Incoming::Notification { method, params })
                            if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_prompt_complete(&method) && params["sessionId"] == self.session_id.as_str() && !prompt_done =>
                        {
                            // Grok can say a prompt is done without answering it.
                            break match params["stopReason"].as_str() {
                                Some("cancelled") => (TurnEnd::Interrupted, None),
                                Some("refusal") => (TurnEnd::Failed, Some("The agent refused to go on.".to_owned())),
                                _ if interrupted => (TurnEnd::Interrupted, None),
                                _ => (TurnEnd::Completed, None),
                            };
                        }
                        Some(Incoming::Notification { method, params }) if claude && method == SIGNED_IN => {
                            let done: Vec<String> = state.claude.sign_ins.iter()
                                .filter(|(_, sign_in)| params["elicitationId"] == sign_in.id.as_str())
                                .map(|(rid, _)| rid.clone())
                                .collect();
                            for rid in done {
                                state.claude.sign_ins.remove(&rid);
                                turn.resolve_request(&rid, "accept", None);
                            }
                        }
                        Some(Incoming::Notification { .. }) => {}
                        Some(Incoming::Request { .. }) if timed_out => {}
                        Some(Incoming::Request { id, method, params }) if method == "session/request_permission" => {
                            if antigravity && self.current_turn_event(&params) {
                                state.activity.progress("ACP permission request");
                            }
                            self.ask(&mut turn, &mut state, id, &params, &input).await;
                        }
                        Some(Incoming::Request { id, method, params }) if method == "fs/read_text_file" && antigravity => {
                            if self.current_turn_event(&params) {
                                state.activity.progress("ACP file read");
                            }
                            let roots = self.antigravity.as_ref().map(|a| a.roots.clone()).unwrap_or_default();
                            let read = crate::antigravity::acp::read_text_file(
                                &params,
                                &roots,
                                Some(std::path::Path::new(&self.cwd)),
                            );
                            let served = state.repair.attempted(params["path"].as_str().unwrap_or_default(), read.is_ok());
                            let _ = match read {
                                Ok(content) => self.rpc.respond(id, content).await,
                                Err((code, message)) => self.rpc.respond_error(id, code, &message).await,
                            };
                            // The agent never completes a read it had the client serve: Domovoi does.
                            if let Some(call) = served {
                                state.update(
                                    &mut turn,
                                    &json!({ "sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed" }),
                                    self.antigravity.as_ref().map(|a| (a, self.session_id.as_str())),
                                    None,
                                );
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if method.starts_with("terminal/") && self.terminals.is_some() => {
                            self.terminal_request(id, &method, params, turn.run.id.as_str(), &input.runtime_mode).await;
                        }
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && self.url_auth => {
                            self.url_elicitation(id, &params);
                        }
                        // An MCP server's sign-in: Claude goes on meanwhile.
                        Some(Incoming::Request { id, method, params }) if claude && mcp_sign_in::is_one(&method, &params) => {
                            match McpSignIn::read(id.clone(), &params) {
                                Some(sign_in) => self.ask_to_sign_in(&mut state, &mut turn, sign_in, None),
                                None => {
                                    let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                                }
                            }
                        }
                        // Antigravity's `ask_question` elicitation form (`qN` / `qN_other`).
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && antigravity => {
                            let questions = crate::antigravity::acp::elicitation_questions(&params);
                            if questions.is_empty() {
                                let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                            } else {
                                let item = params["toolCallId"].as_str().map_or_else(crate::util::new_uuid, str::to_owned);
                                let native = format!("{}:question:{item}", self.session_id);
                                let rid = turn.open_user_input(&native, &item, questions);
                                state.antigravity_forms.insert(rid, (id, params));
                            }
                        }
                        // Claude's questions: a form the user answers (anything else asked as a form is declined).
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && claude => {
                            let questions = if params["mode"] == "form" { crate::claude_acp::forms::questions(&params) } else { vec![] };
                            if questions.is_empty() {
                                let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                            } else {
                                let item = params["toolCallId"].as_str().map_or_else(crate::util::new_uuid, str::to_owned);
                                let native = format!("{}:question:{item}", self.session_id);
                                let rid = turn.open_user_input(&native, &item, questions);
                                if let Some(child) = params["sessionId"].as_str().filter(|s| state.claude.children.contains_key(*s)) {
                                    state.claude.child_requests.insert(rid.clone(), child.to_owned());
                                }
                                state.claude.forms.insert(rid, (id, params));
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_question(&method) => {
                            match crate::acp_cli::grok::questions(&params) {
                                Some((call, questions)) => {
                                    let native = format!("{}:xai-question:{call}", self.session_id);
                                    let rid = turn.open_user_input(&native, &native, questions);
                                    state.xai_questions.insert(rid, (id, params));
                                }
                                None => {
                                    let _ = self.rpc.respond(id, json!({ "outcome": "cancelled" })).await;
                                }
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_plan_exit(&method) => {
                            state.finish(&mut turn);
                            let markdown = crate::acp_cli::grok::plan_markdown(&params, None);
                            turn.plan(&format!("grok-plan:{}", turn.run.id), Plan::Proposed { markdown }, true);
                            let _ = self.rpc.respond(id, crate::acp_cli::grok::plan_captured()).await;
                        }
                        Some(Incoming::Request { id, method, .. }) => {
                            let _ = self.rpc.respond_error(id, -32601, &format!("domovoi-server does not offer {method}")).await;
                        }
                    }
                }
                _ = tokio::time::sleep_until(quiet_deadline), if watch_quiet && queued_at_deadline.is_none() => {}
                () = &mut grace, if interrupted || timed_out => {
                    if timed_out {
                        break inactivity_failure(&turn, "grace_expired");
                    }
                    // It did not end the stopped turn: the process goes, so the next turn starts clean.
                    self.broken.store(true, Ordering::SeqCst);
                    break (TurnEnd::Interrupted, Some("The ACP agent did not finish cancellation".to_owned()));
                }
                _ = &mut sign_in, if !interrupted && !timed_out => {
                    self.signed_out();
                    self.broken.store(true, Ordering::SeqCst);
                    break (TurnEnd::Failed, Some(crate::antigravity::SIGN_IN_REQUIRED.to_owned()));
                }
            }
        };
        drop(events);
        // A sign-in outlives the turn: the next one asks again.
        let mut sign_ins = vec![];
        for (rid, sign_in) in std::mem::take(&mut state.claude.sign_ins) {
            turn.resolve_request(&rid, "cancel", None);
            sign_ins.push(sign_in);
        }
        if let Some(c) = &self.claude {
            crate::util::locked(&c.between).sign_ins.extend(sign_ins);
        }
        state.cancel_requests(&self.rpc, &mut turn).await;
        crate::util::locked(&steers).fail_all();
        state.finish(&mut turn);
        if end == TurnEnd::Completed
            && let Some(ag) = &self.antigravity
        {
            let _ = state.poll_antigravity_subagents(&mut turn, ag, &self.session_id);
            state.finalize_antigravity_plan(&mut turn, ag, &self.session_id);
        }
        state.bg_subagents.clear();
        state.bg_commands.clear();
        // Commands go on without the run, as long as their process does; subagents end with it.
        let mut left = std::mem::take(&mut state.claude.background);
        left.retain(|_, _| self.usable());
        left.values_mut().for_each(|task| task.awaited = false);
        turn.background_tasks(background_tasks(&left));
        let mut children = std::mem::take(&mut state.claude.children);
        for child in children.values_mut() {
            *child = ClaudeChild {
                parent: std::mem::take(&mut child.parent),
                title: std::mem::take(&mut child.title),
                ..ClaudeChild::default()
            };
        }
        if let Some(c) = &self.claude {
            let mut between = crate::util::locked(&c.between);
            between.ended = std::mem::take(&mut state.claude.command_ended);
            between.background = left;
            between.children = children;
        }
        // Subagents still open end with the turn.
        state.subagents.end(&turn, end == TurnEnd::Completed);
        let commands = std::mem::take(&mut state.commands);
        let detailed_commands = std::mem::take(&mut state.detailed_commands);
        if antigravity {
            if let Some(list) = detailed_commands {
                crate::antigravity::commands_listed(&self.instance, &self.cwd, list);
            }
        } else if claude {
            if let Some(list) = commands {
                crate::providers::remember_claude_commands_listed(&self.instance, &self.cwd, list);
            }
        } else if self.cli.is_none() {
            crate::providers::remember_acp_commands(&self.instance, commands);
        }
        if end == TurnEnd::Completed && message_questions_ready {
            for (id, questions) in std::mem::take(&mut state.message_questions) {
                turn.open_message_question(&id, questions);
            }
        }
        turn.complete(end, error.as_deref());
        if end == TurnEnd::Completed
            && let Some(id) = self.claude.as_ref().and_then(|c| c.service_id.as_deref())
            && let Some(state) = crate::state::STATE.get()
        {
            crate::model_services::balance::note_usage(&state.paths.userdata, id, false);
        }
        let usable = self.usable();
        if antigravity {
            if usable {
                // What the turn used of the account's quota (the agent is still running to say).
                let wait = if ag_usage_limit_hit {
                    std::time::Duration::ZERO
                } else {
                    crate::antigravity::limits::AFTER_TURN
                };
                crate::antigravity::limits::refresh(&self.instance, wait);
            } else {
                // Read before killing the process so the final reading is not lost.
                let _ = crate::antigravity::limits::refresh_now(
                    &self.instance,
                    std::time::Duration::ZERO,
                    std::time::Duration::from_secs(4),
                )
                .await;
            }
        }
        if !usable {
            self.kill().await;
        }
        (turn, usable)
    }

    /// More input for the running turn: Grok's `_x.ai/interject` (taken once
    /// queued), Kiro's `_session/steer` (text only, taken once Kiro reports
    /// it read). Other ACP agents have no way to take it: the message waits
    /// for the turn's end.
    fn steer(
        &self,
        text: String,
        images: Vec<(String, std::path::PathBuf)>,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
        steers: &Arc<std::sync::Mutex<SteerWaits>>,
    ) {
        use crate::acp_cli::{Kind, grok, kiro};
        let rpc = self.rpc.clone();
        let session_id = self.session_id.clone();
        match self.cli {
            Some(Kind::Grok) => {
                use base64::Engine as _;
                let content: Vec<Value> = images
                    .iter()
                    .filter_map(|(mime, path)| Some(json!({ "type": "image", "mimeType": mime, "data": base64::engine::general_purpose::STANDARD.encode(std::fs::read(path).ok()?) })))
                    .collect();
                let mut params = json!({ "sessionId": session_id, "text": text });
                if !content.is_empty() {
                    params["content"] = json!(content);
                }
                tokio::spawn(async move {
                    let taken = match rpc.request(grok::INTERJECT, params).await {
                        Ok(answer) if answer["status"] == "queued" => Ok(()),
                        Ok(_) => Err("Grok did not queue the interjection.".to_owned()),
                        Err(e) => Err(format!("Grok did not take the message: {e}")),
                    };
                    let _ = reply.send(taken);
                });
            }
            Some(Kind::Kiro) if images.is_empty() => {
                let steers = steers.clone();
                tokio::spawn(async move {
                    match rpc
                        .request(
                            kiro::STEER,
                            json!({ "sessionId": session_id, "message": text }),
                        )
                        .await
                    {
                        Ok(answer) => match kiro::steer_queued(&answer) {
                            Some(id) => crate::util::locked(&steers).queued(id, reply),
                            None => {
                                let _ = reply
                                    .send(Err("Kiro did not queue the steering message.".into()));
                            }
                        },
                        Err(e) => {
                            let _ = reply.send(Err(format!("Kiro did not take the message: {e}")));
                        }
                    }
                });
            }
            Some(Kind::Kiro) => {
                let _ = reply.send(Err(
                    "Kiro takes a message during a turn as text only.".into()
                ));
            }
            // Claude takes it into the turn it is working on (the adapter's
            // `_session/steering`); with no turn running it says so, and the
            // message waits its turn instead.
            _ if self.claude.is_some() => {
                let prompt = message_blocks(&text, &images);
                let params = json!({ "sessionId": session_id, "prompt": prompt, "_meta": { "steering": { "idleBehavior": "promptRequired" } } });
                tokio::spawn(async move {
                    let taken = match rpc.request("_session/steering", params).await {
                        Ok(answer) if answer["outcome"] == "injected" => Ok(()),
                        Ok(_) => {
                            Err("Claude Code had no turn running to take the message.".to_owned())
                        }
                        Err(e) => Err(format!(
                            "Claude Code did not take the message: {}",
                            crate::claude_acp::classify(&e).1
                        )),
                    };
                    let _ = reply.send(taken);
                });
            }
            _ => {
                let _ = reply.send(Err("ACP agents take more input once the turn ends.".into()));
            }
        }
    }

    /// A `terminal/*` request. Opening one needs the runtime mode's leave
    /// to run commands, or a command approved in the turn (or for the
    /// session); waiting and releasing are answered when the command ends.
    async fn terminal_request(
        &self,
        id: Value,
        method: &str,
        params: Value,
        run_id: &str,
        runtime_mode: &str,
    ) {
        let Some(terminals) = self.terminals.clone() else {
            return;
        };
        let answer = match method {
            "terminal/create" => {
                let allowed = crate::acp_cli::disposition(runtime_mode, "execute")
                    == crate::acp_cli::Disposition::Allow
                    || {
                        let grants = crate::util::locked(&self.grants);
                        grants.session || grants.turn.as_deref() == Some(run_id)
                    };
                if allowed {
                    terminals.create(&params)
                } else {
                    Err(super::acp_terminals::Refused(
                        "The active Domovoi runtime policy requires approval for terminal/create. Request permission with session/request_permission before retrying.".into(),
                    ))
                }
            }
            "terminal/output" => terminals.output(&params),
            "terminal/kill" => terminals.kill(&params),
            "terminal/wait_for_exit" | "terminal/release" => {
                let (rpc, method) = (self.rpc.clone(), method.to_owned());
                tokio::spawn(async move {
                    let answer = if method == "terminal/release" {
                        terminals.release(&params).await
                    } else {
                        terminals.wait_for_exit(&params).await
                    };
                    let _ = match answer {
                        Ok(v) => rpc.respond(id, v).await,
                        Err(e) => rpc.respond_error(id, -32603, &e.0).await,
                    };
                });
                return;
            }
            other => Err(super::acp_terminals::Refused(format!(
                "domovoi-server does not offer {other}"
            ))),
        };
        let _ = match answer {
            Ok(v) => self.rpc.respond(id, v).await,
            Err(e) => self.rpc.respond_error(id, -32603, &e.0).await,
        };
    }

    /// Asks the user to sign in to an MCP server, in the thread.
    fn ask_to_sign_in(
        &self,
        state: &mut TurnState,
        turn: &mut Turn,
        sign_in: McpSignIn,
        problem: Option<&str>,
    ) {
        let native = format!("{}:sign-in:{}", self.session_id, crate::util::new_uuid());
        let rid = turn.open_user_input(&native, &native, vec![sign_in.question(problem)]);
        state.claude.sign_ins.insert(rid, sign_in);
    }

    /// `elicitation/create`: a URL sign-in is shown on the instance's entry
    /// until the user opens it (`server.acceptAcpRegistryUrlAuth`) or it
    /// expires; anything else is declined (Domovoi has no elicitation forms).
    fn url_elicitation(&self, id: Value, params: &Value) {
        let rpc = self.rpc.clone();
        let url = (params["mode"] == "url")
            .then(|| params["url"].as_str().and_then(web_url))
            .flatten();
        let elicitation = params["elicitationId"]
            .as_str()
            .map(str::trim)
            .filter(|e| !e.is_empty());
        let (Some(url), Some(elicitation)) = (url, elicitation) else {
            tokio::spawn(async move {
                let _ = rpc.respond(id, json!({ "action": "decline" })).await;
            });
            return;
        };
        let consent = url_auth::request(
            &self.instance,
            bounded(elicitation, 256),
            url,
            bounded(params["message"].as_str().unwrap_or_default().trim(), 1024),
        );
        tokio::spawn(async move {
            let accepted = matches!(
                tokio::time::timeout(url_auth::TTL, consent).await,
                Ok(Ok(true))
            );
            let _ = rpc
                .respond(
                    id,
                    json!({ "action": if accepted { "accept" } else { "decline" } }),
                )
                .await;
        });
    }

    /// The account needs signing in again.
    fn signed_out(&self) {
        if let Some(a) = &self.antigravity {
            crate::antigravity::signed_out(&self.instance, a.method);
        }
    }

    fn current_turn_event(&self, params: &Value) -> bool {
        self.antigravity.is_none()
            || params["sessionId"]
                .as_str()
                .is_none_or(|session| session == self.session_id)
    }

    /// One `session/update`, recorded; Antigravity's config options kept.
    fn update(
        &self,
        state: &mut TurnState,
        turn: &mut Turn,
        params: &Value,
        steers: &std::sync::Mutex<SteerWaits>,
    ) {
        let u = &params["update"];
        if self.claude.is_some() && self.claude_child_update(state, turn, params) {
            return;
        }
        if self.antigravity.is_some()
            && !matches!(
                u["sessionUpdate"].as_str(),
                Some("tool_call" | "tool_call_update")
            )
        {
            state.activity.progress("ACP session update");
        }
        if u["sessionUpdate"] == "available_commands_update" && self.antigravity.is_some() {
            let list = listed_commands_detailed(u);
            crate::antigravity::commands_listed(&self.instance, &self.cwd, list.clone());
            state.detailed_commands = Some(list);
            return;
        }
        if u["sessionUpdate"] == "config_option_update"
            && let Some(options) = u["configOptions"].as_array()
        {
            let options = Value::Array(options.clone());
            crate::util::locked(&self.session)["configOptions"] = options.clone();
            if self.antigravity.is_some() {
                crate::antigravity::config_options_changed(&self.instance, &options);
            }
            return;
        }
        if self.claude.is_some() && self.claude_update(state, turn, u) {
            return;
        }
        if self.cli.is_some() || self.terminals.is_some() {
            let mut u = u.clone();
            if self.cli == Some(crate::acp_cli::Kind::Kiro) {
                let mut kiro = crate::util::locked(&self.kiro);
                if kiro.cloud_config.ignore(&u) {
                    return;
                }
                if let Some(("steering_injected", Some(id))) =
                    crate::acp_cli::kiro::steering_info(&u)
                {
                    crate::util::locked(steers).injected(id);
                }
                kiro.notes.filter(&mut u);
            }
            if let Some(t) = &self.terminals {
                t.embed(&self.session_id, &mut u);
            }
            state.update(turn, &u, None, None);
            return;
        }
        if let Some(ag) = &self.antigravity {
            let signal = crate::antigravity::plan::extract_signal(u);
            let mut u = u.clone();
            crate::antigravity::protocol::normalize_update(&mut u);
            state.repair.repair(&mut u);
            state.update(turn, &u, Some((ag, &self.session_id)), signal);
            return;
        }
        state.update(turn, u, None, None);
    }

    /// What an update says of Claude's subagents; `true` when it is of one.
    /// Each works in a session of its own, which its parent's `subagent_update`
    /// names. What it is sent off with (a `session_message`, under the id of
    /// the call that did) begins a subagent of the turn, whose thread gets all
    /// that its session says; sent on again, it begins another.
    fn claude_child_update(&self, state: &mut TurnState, turn: &mut Turn, params: &Value) -> bool {
        let u = &params["update"];
        let session = params["sessionId"].as_str().unwrap_or(&self.session_id);
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "subagent_update" => {
                if let Some(child) = u["sessionId"].as_str() {
                    state.claude_child_state(turn, session, child, u);
                }
                return true;
            }
            "session_message" => {
                state.claude_child_message(turn, u);
                return true;
            }
            _ if session == self.session_id => return false,
            _ => {}
        }
        let Some(owner) = state.claude_child_native(turn, session) else {
            return true;
        };
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                let message = u["messageId"].as_str().unwrap_or("message").to_owned();
                let text = state
                    .claude
                    .child_text
                    .entry((owner.clone(), message.clone()))
                    .or_default();
                text.push_str(&text_of(&u["content"]));
                let text = text.clone();
                state
                    .subagents
                    .text(turn, &owner, &format!("{message}:text"), &text);
                if let Some(child) = state.claude.children.get_mut(session) {
                    child.said = text;
                }
            }
            "tool_call" | "tool_call_update" => state.claude_tool(turn, u, Some(&owner)),
            "config_option_update" => {
                let model = u["configOptions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|option| option["id"] == "model")
                    .and_then(|option| option["currentValue"].as_str());
                if let Some(model) = model {
                    state.subagents.model(turn, &owner, model);
                }
            }
            // Its thinking is not kept.
            _ => {}
        }
        true
    }

    /// What an update of Claude's means beyond a generic agent's; `true`
    /// when that is all of it. Its tool calls are shown as Claude Code names
    /// them (the adapter says which tool, and gives its structured result), and
    /// each rate limit event (they come only with a turn) is the account's
    /// limits as now known.
    fn claude_update(&self, state: &mut TurnState, turn: &mut Turn, u: &Value) -> bool {
        let meta = &u["_meta"]["claudeCode"];
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "usage_update" => {
                let info = &u["_meta"]["_claude/rateLimit"];
                let native = self.claude.as_ref().is_none_or(|c| c.service_id.is_none());
                if info.is_object() && native {
                    crate::usage_limits::merge(
                        &self.instance,
                        crate::usage_limits::claude_windows(info),
                    );
                    let kind = info["rateLimitType"]
                        .as_str()
                        .unwrap_or("unknown")
                        .to_owned();
                    if crate::usage_limits::claude_blocked(info) {
                        state
                            .claude
                            .rejected_limits
                            .insert(kind, crate::usage_limits::claude_reset_at(info));
                    } else {
                        state.claude.rejected_limits.remove(&kind);
                    }
                }
                // A result closes with what it cost.
                if !u["cost"].is_null() {
                    state.claude.result_seen = true;
                }
                false
            }
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
                }
                true
            }
            // Claude Code's own title for the session: the thread has Domovoi's.
            "session_info_update" => true,
            // The point before a message of the user's. The turn keeps the one
            // before its own (a steer's comes later): the conversation can be
            // cut there.
            "cursor_update" => {
                if let Some(cursor) = u["cursorId"]
                    .as_str()
                    .filter(|cursor| crate::claude_acp::is_cursor(cursor))
                    && !std::mem::replace(&mut state.claude.cursor_kept, true)
                {
                    turn.set_turn_cursor(cursor);
                }
                true
            }
            // The adapter took another mode than Auto: Domovoi chose one itself, and said so.
            "agent_message_chunk"
                if u["messageId"].is_null()
                    && text_of(&u["content"])
                        .trim()
                        .trim_start_matches('>')
                        .trim()
                        .starts_with(ADAPTER_AUTO_NOTICE) =>
            {
                true
            }
            // Something Claude Code tells the user itself (a warning, a hook's notice).
            "agent_message_chunk" if meta["kind"] == "informational" => {
                state.finish(turn);
                let said = text_of(&u["content"]);
                let message = said.trim().trim_start_matches('>').trim().to_owned();
                if !message.is_empty() {
                    state.messages += 1;
                    turn.item(
                        &format!("notice-{}", state.messages),
                        Work::ProviderNotice {
                            message,
                            source: "Claude Code".to_owned(),
                        },
                        TurnItemStatus::Completed,
                    );
                }
                true
            }
            "tool_call" | "tool_call_update" => {
                state.claude_tool(turn, u, None);
                true
            }
            _ => false,
        }
    }

    /// A permission request: decided by the runtime mode, or asked. An
    /// Antigravity question is a question form (always the user's).
    async fn ask(
        &self,
        turn: &mut Turn,
        state: &mut TurnState,
        rpc_id: Value,
        params: &Value,
        input: &TurnInput,
    ) {
        let call = &params["toolCall"];
        let item = call["toolCallId"].as_str().unwrap_or_default().to_owned();
        if let Some(c) = &self.claude {
            // Claude's mode decides what it asks about: whatever it asks is the
            // user's to answer, but for what the thread already allowed.
            let tool = call["_meta"]["claudeCode"]["toolName"]
                .as_str()
                .or(call["name"].as_str())
                .unwrap_or("tool")
                .to_owned();
            let options = params["options"].clone();
            if tool == "ExitPlanMode" {
                // Leaving plan mode: the plan becomes a proposal the user can
                // have implemented. Claude is told to keep planning, which ends
                // its turn here with the session still in plan mode.
                let tool_input = &call["rawInput"];
                let mut markdown = tool_input["plan"]
                    .as_str()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned);
                if markdown.is_none() {
                    markdown =
                        Some(text_of(&call["content"]).trim().to_owned()).filter(|p| !p.is_empty());
                }
                if markdown.is_none()
                    && let Some(path) = tool_input["planFilePath"].as_str()
                {
                    markdown = super::claude::plan_snapshot(
                        &c.plans_directory,
                        std::path::Path::new(path),
                    )
                    .await
                    .map(|(_, markdown)| markdown);
                }
                state.finish(turn);
                match markdown {
                    Some(markdown) => turn.plan(&state.plan_key, Plan::Proposed { markdown }, true),
                    None => {
                        let message =
                            "Claude tried to submit a plan, but its text could not be captured."
                                .to_owned();
                        turn.item(
                            &format!("plan-handoff:{item}"),
                            Work::Notice { message },
                            TurnItemStatus::Completed,
                        );
                    }
                }
                state.claude.plan_captured = true;
                let _ = self
                    .rpc
                    .respond(rpc_id, permission_outcome(&options, "decline"))
                    .await;
                return;
            }
            let granted = crate::thread_permissions::allows(
                &crate::util::locked(&c.granted),
                &json!({ "tool_name": tool, "input": call["rawInput"] }),
            );
            if granted {
                tracing::info!(session = %self.session_id, %tool, "allowed by the thread's kept rules");
                let _ = self
                    .rpc
                    .respond(rpc_id, permission_outcome(&options, "accept"))
                    .await;
                return;
            }
            let prompt = call["title"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned)
                .or_else(|| call["rawInput"]["command"].as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("Use {tool}"));
            let native = format!("permission:{item}:{}", crate::util::new_uuid());
            let child = params["sessionId"]
                .as_str()
                .filter(|session| state.claude.children.contains_key(*session));
            let reason = child.map(|child| match state.claude.children[child].title.as_str() {
                "" => "A subagent asks this.".to_owned(),
                title => format!("The subagent \u{201c}{title}\u{201d} asks this."),
            });
            let rid = turn.open_request_because(
                &native,
                &item,
                super::claude::request_kind(&tool),
                &prompt,
                reason,
            );
            if let Some(child) = child {
                state
                    .claude
                    .child_requests
                    .insert(rid.clone(), child.to_owned());
            }
            state.asked_kinds.insert(
                rid.clone(),
                (
                    tool_kind(call["kind"].as_str().unwrap_or("other")).to_owned(),
                    true,
                    item,
                ),
            );
            state
                .claude
                .asked
                .insert(rid.clone(), (tool, call["rawInput"].clone()));
            state.asked.insert(rid, (rpc_id, options));
            return;
        }
        if self.antigravity.is_some() && crate::antigravity::acp::is_question(params) {
            match crate::antigravity::acp::question(params) {
                Some(q) => {
                    let native = format!("question:{item}:{}", crate::util::new_uuid());
                    let rid = turn.open_user_input(&native, &item, vec![q]);
                    state.questions.insert(rid, (rpc_id, params.clone()));
                }
                None => {
                    let _ = self
                        .rpc
                        .respond(rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
                        .await;
                }
            }
            return;
        }
        if self.antigravity.is_some() {
            state.activity.permission_requested(&item, call);
        }
        let options = params["options"].clone();
        let kind = tool_kind(
            state
                .kinds
                .get(call["toolCallId"].as_str().unwrap_or_default())
                .map_or(call["kind"].as_str().unwrap_or("other"), String::as_str),
        );
        let decided = if self.antigravity.is_some() {
            let own_mcp = call["_meta"]["is_mcp_tool_call"] == true
                && call["name"]
                    .as_str()
                    .is_some_and(|n| n.starts_with(&format!("mcp__{}__", crate::mcp::SERVER_NAME)));
            match (input.runtime_mode.as_str(), kind) {
                (_, "read" | "search" | "fetch") => Some("accept"),
                ("full-access", _) => Some("accept"),
                ("auto" | "auto-accept-edits", _) if own_mcp => Some("accept"),
                ("auto-accept-edits", "edit" | "delete" | "move") => Some("accept"),
                _ => None,
            }
        } else {
            // t3code's ACP policy (`acpPermissionDisposition`), as each flavor adjusts it.
            (crate::acp_cli::flavor_disposition(self.cli, &input.runtime_mode, kind, &options)
                == crate::acp_cli::Disposition::Allow)
                .then_some("accept")
        };
        if let Some(decision) = decided {
            let outcome = permission_outcome(&options, decision);
            if self.antigravity.is_some() {
                state
                    .activity
                    .permission_answered(&item, outcome["outcome"]["outcome"] == "selected");
            }
            let _ = self.rpc.respond(rpc_id, outcome).await;
            return;
        }
        let request_kind = match kind {
            "execute" => ProviderRequestKind::Command,
            "edit" | "delete" | "move" => ProviderRequestKind::FileChange,
            "read" | "search" | "fetch" => ProviderRequestKind::FileRead,
            _ => ProviderRequestKind::Permission,
        };
        let prompt = call["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map_or_else(|| "Allow this?".to_owned(), str::to_owned);
        let native = format!("permission:{item}:{}", crate::util::new_uuid());
        let offered = match self.cli {
            _ if self.antigravity.is_some() => {
                Some(crate::antigravity::acp::approval_options(params))
            }
            Some(crate::acp_cli::Kind::Grok) => {
                Some(crate::acp_cli::grok::approval_options(params))
            }
            Some(crate::acp_cli::Kind::Kiro) => {
                Some(crate::acp_cli::kiro::approval_options(params))
            }
            _ => None,
        };
        let session_offered = offered.as_ref().is_none_or(|o| {
            o.iter()
                .any(|o| o.decision == domovoi_model::typed::ApprovalDecision::AcceptForSession)
        });
        let rid = turn.open_request_with(&native, &item, request_kind, &prompt, offered);
        state
            .asked_kinds
            .insert(rid.clone(), (kind.to_owned(), session_offered, item));
        state.asked.insert(rid, (rpc_id, options));
    }
}

impl Claude {
    /// "Allow for Thread": requests like this one are allowed without asking
    /// from now on. A command is allowed word for word, any other tool by its
    /// name; an edit tool for this session only, as Claude's own "all edits
    /// this session" is.
    fn allow_for_thread(&self, thread_id: &str, tool: &str, input: &Value) {
        let Some((kind, rule)) = crate::thread_permissions::rule_for(tool, input) else {
            return;
        };
        let lasting = !matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit");
        if lasting && let Some(store) = crate::thread_permissions::store() {
            crate::thread_permissions::remember(
                store,
                thread_id,
                kind,
                std::slice::from_ref(&rule),
            );
        }
        let mut granted = crate::util::locked(&self.granted);
        if !granted.contains(&rule) {
            granted.push(rule);
        }
    }
}

/// What a turn of Claude's keeps beyond a generic one.
#[derive(Default)]
struct ClaudeTurn {
    /// Claude's proposed plan was taken (and it was told to keep planning): its turn then ends as a stop.
    plan_captured: bool,
    /// The limits that turned this turn away, by type, and when each resets.
    rejected_limits: HashMap<String, Option<domovoi_model::typed::Timestamp>>,
    /// A result closed (a `usage_update` with its cost).
    result_seen: bool,
    /// The cursor before the turn's own message was kept.
    cursor_kept: bool,
    /// Question forms asked, by Domovoi request id: the JSON-RPC id and the form.
    forms: HashMap<String, (Value, Value)>,
    /// Permissions asked, by Domovoi request id: the tool and its input.
    asked: HashMap<String, (String, Value)>,
    /// What Claude runs in the background, by tool call id.
    background: BTreeMap<String, ClaudeBackground>,
    /// Its subagents, by their session.
    children: HashMap<String, ClaudeChild>,
    /// Which subagent asked, by Domovoi request id.
    child_requests: HashMap<String, String>,
    /// Claude replied, and the run waits for what goes on in the background.
    waiting: bool,
    /// The user stopped the last thing it waited for: a report may not come.
    stopped_one: bool,
    /// Subagents' replies as they stream: (subagent, message) and its text so far.
    child_text: HashMap<(String, String), String>,
    /// A background command ended, and Claude did not report it yet.
    command_ended: Option<std::time::Instant>,
    /// MCP servers' sign-ins asked about, by Domovoi request id.
    sign_ins: HashMap<String, McpSignIn>,
    /// Commands' terminals, by tool call id.
    terminals: HashMap<String, ClaudeTerminal>,
}

/// The most of a command's output that is kept while it runs: its end.
const LIVE_OUTPUT_MAX: usize = 256 * 1024;

/// What a command wrote, as the adapter reports it beside the tool call
/// (`terminal_output`, `terminal_output_delta`, `terminal_exit`).
#[derive(Default)]
struct ClaudeTerminal {
    /// Its output, once it has any.
    output: Option<String>,
    /// It ended, with this code when Claude Code knows one.
    exit: Option<Option<i64>>,
}

impl ClaudeTerminal {
    /// Takes what an update's `_meta` says of the terminal. Whether it said something.
    fn take(&mut self, meta: &Value) -> bool {
        let data = |key: &str| meta[key]["data"].as_str();
        let mut said = false;
        if let Some(whole) = data("terminal_output") {
            self.output = Some(whole.to_owned());
            said = true;
        }
        if let Some(more) = data("terminal_output_delta") {
            self.output.get_or_insert_default().push_str(more);
            said = true;
        }
        if let Some(output) = &mut self.output
            && output.len() > LIVE_OUTPUT_MAX
        {
            let cut = output.ceil_char_boundary(output.len() - LIVE_OUTPUT_MAX);
            output.drain(..cut);
        }
        if meta["terminal_exit"].is_object() {
            self.exit = Some(meta["terminal_exit"]["exit_code"].as_i64());
            said = true;
        }
        said
    }
}

/// A subagent of Claude's, which works in a session of its own.
#[derive(Clone, Default)]
struct ClaudeChild {
    /// The session that sent it off: Claude's, or another subagent's.
    parent: String,
    title: String,
    /// The subagent of the turn that shows what it does now: the call that
    /// sent it off. It can be sent off again, which is another one.
    native: Option<String>,
    running: bool,
    /// What it handed to its parent, whose turn need not wait for it then.
    report: Option<String>,
    /// The last it said.
    said: String,
}

/// Something Claude runs in the background.
struct ClaudeBackground {
    description: String,
    kind: BackgroundTaskKind,
    /// The id Claude knows a command by (`backgroundTaskId`).
    shell: Option<String>,
    /// The run stays open for its report.
    awaited: bool,
    /// Not running yet: Claude set itself to work later.
    schedule: Option<Schedule>,
}

/// How often what Claude scheduled comes up.
#[derive(Clone, Copy, PartialEq)]
enum Schedule {
    Once,
    Again,
}

/// `background` as a provider thread keeps it.
fn background_tasks(background: &BTreeMap<String, ClaudeBackground>) -> Vec<PendingBackgroundTask> {
    background
        .iter()
        .map(|(tool, task)| {
            background_task(
                tool,
                &task.description,
                task.kind.clone(),
                task.awaited,
                None,
            )
        })
        .collect()
}

fn background_task(
    tool: &str,
    description: &str,
    kind: BackgroundTaskKind,
    awaited: bool,
    child_thread_id: Option<ThreadId>,
) -> PendingBackgroundTask {
    PendingBackgroundTask {
        command: None,
        item_id: None,
        source_thread_id: None,
        task_id: tool.to_owned(),
        description: Some(description.trim().to_owned()).filter(|d| !d.is_empty()),
        parent_task_id: None,
        native_item_id: Some(tool.to_owned()),
        awaited: Some(awaited),
        kind: Some(kind),
        provider_instance_id: None,
        child_thread_id,
    }
}

impl ClaudeTurn {
    /// Waits for the commands `ids` (or no longer): the ones Claude runs.
    fn await_commands(&mut self, ids: Vec<String>, waiting: bool) -> Vec<String> {
        ids.into_iter()
            .filter(|id| {
                let task = self.background.iter_mut().find(|(tool, task)| {
                    task.kind == BackgroundTaskKind::Command
                        && (*tool == id || task.shell.as_ref() == Some(id))
                });
                task.map(|(_, task)| task.awaited = waiting).is_some()
            })
            .collect()
    }

    /// The latest reset among the limits that turned the turn away.
    fn limit_reset(&self) -> Option<domovoi_model::typed::Timestamp> {
        self.rejected_limits
            .values()
            .flatten()
            .max_by(|a, b| a.as_str().cmp(b.as_str()))
            .cloned()
    }

    /// The commands and subagents the run stays open for.
    fn awaited(&self) -> usize {
        self.background
            .values()
            .filter(|task| task.kind == BackgroundTaskKind::Command && task.awaited)
            .count()
            + self.children_at_work().count()
    }

    /// The subagents that work and have not reported, by the call that sent them off.
    fn children_at_work(&self) -> impl Iterator<Item = (&String, &ClaudeChild)> {
        self.children
            .values()
            .filter(|child| child.running && child.report.is_none())
            .filter_map(|child| child.native.as_ref().map(|native| (native, child)))
    }
}

/// A message to a running turn as prompt blocks: its images, then its text.
fn message_blocks(text: &str, images: &[(String, std::path::PathBuf)]) -> Vec<Value> {
    use base64::Engine as _;
    let mut blocks: Vec<Value> = images
        .iter()
        .filter_map(|(mime, path)| {
            let data = base64::engine::general_purpose::STANDARD.encode(std::fs::read(path).ok()?);
            Some(json!({ "type": "image", "mimeType": mime, "data": data }))
        })
        .collect();
    blocks.push(json!({ "type": "text", "text": text }));
    blocks
}

/// The text of a message's content blocks.
fn blocks_text(content: &Value) -> String {
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
    texts.join("\n")
}

/// A tool result as its tool gave it (`rawOutput`): its text, or the text of its blocks.
fn raw_text(output: &Value) -> Option<String> {
    match output {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => Some(
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

/// Grok's `session/load`, which can stay unanswered once its replay ends:
/// loaded when it answers, or a
/// second after the replay's last update; given up after a minute.
async fn replay_settled(
    load: impl std::future::Future<Output = Result<Value, crate::jsonrpc::RpcError>>,
    events: &mut mpsc::UnboundedReceiver<Incoming>,
) -> Result<Value, crate::jsonrpc::RpcError> {
    tokio::pin!(load);
    let give_up = tokio::time::sleep(std::time::Duration::from_secs(60));
    tokio::pin!(give_up);
    let idle = tokio::time::sleep(std::time::Duration::MAX / 4);
    tokio::pin!(idle);
    let mut replayed = false;
    loop {
        tokio::select! {
            answer = &mut load => return answer,
            ev = events.recv() => match ev {
                None | Some(Incoming::Closed) => return Err(crate::jsonrpc::RpcError::Closed),
                Some(_) => {
                    replayed = true;
                    idle.as_mut().reset(tokio::time::Instant::now() + std::time::Duration::from_secs(1));
                }
            },
            () = &mut idle, if replayed => return Ok(json!({})),
            () = &mut give_up => return Err(crate::jsonrpc::RpcError::Closed),
        }
    }
}

/// `text` cut to `max` characters.
fn bounded(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// An `http(s)` URL with a host, as the agent wrote it.
pub fn web_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    (matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|h| !h.is_empty())
        && url.len() <= 2048)
        .then(|| parsed.to_string())
}

/// URL sign-ins ACP agents asked for (t3code `AcpRegistryRuntimeCoordinator`
/// `requestUrlAuthentication`): one per instance at a time, shown as its
/// entry's `auth.action` for 10 minutes, a newer one replacing it.
pub mod url_auth {
    use domovoi_model::typed::AcpRegistryUrlAuthAction;
    use std::collections::BTreeMap;

    pub const TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

    struct Pending {
        action: AcpRegistryUrlAuthAction,
        consent: tokio::sync::oneshot::Sender<bool>,
        expires: std::time::Instant,
    }

    static PENDING: std::sync::Mutex<BTreeMap<String, Pending>> =
        std::sync::Mutex::new(BTreeMap::new());

    /// Shows the sign-in; the answer is whether the user opened it.
    pub fn request(
        instance: &str,
        elicitation_id: String,
        url: String,
        message: String,
    ) -> tokio::sync::oneshot::Receiver<bool> {
        let (consent, answer) = tokio::sync::oneshot::channel();
        let now = crate::time_fmt::now_millis();
        let ttl = i64::try_from(TTL.as_millis()).unwrap_or(i64::MAX);
        let action = AcpRegistryUrlAuthAction {
            elicitation_id,
            url,
            message,
            created_at: Some(crate::time_fmt::iso_from_millis(now)),
            expires_at: Some(crate::time_fmt::iso_from_millis(now.saturating_add(ttl))),
        };
        let previous = crate::util::locked(&PENDING).insert(
            instance.to_owned(),
            Pending {
                action,
                consent,
                expires: std::time::Instant::now() + TTL,
            },
        );
        if let Some(p) = previous {
            let _ = p.consent.send(false);
        }
        crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
        answer
    }

    /// The sign-in shown for `instance`, if one is.
    pub fn action(instance: &str) -> Option<AcpRegistryUrlAuthAction> {
        let mut pending = crate::util::locked(&PENDING);
        if pending
            .get(instance)
            .is_some_and(|p| p.expires <= std::time::Instant::now() || p.consent.is_closed())
        {
            pending.remove(instance);
        }
        pending.get(instance).map(|p| p.action.clone())
    }

    /// The user opened the sign-in: `false` for another or an expired one.
    pub fn accept(instance: &str, elicitation_id: &str) -> bool {
        let taken = {
            let mut pending = crate::util::locked(&PENDING);
            match pending.get(instance) {
                Some(p) if p.action.elicitation_id == elicitation_id => pending.remove(instance),
                _ => None,
            }
        };
        let Some(p) = taken else { return false };
        crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
        p.expires > std::time::Instant::now() && p.consent.send(true).is_ok()
    }
}

/// The option a decision picks among the agent's (ACP `PermissionOption`):
/// accept is `allow_once`, accept for the session `allow_always`, decline
/// `reject_once`; anything else, or no such option, cancels.
pub fn permission_outcome(options: &Value, decision: &str) -> Value {
    let wanted: &[&str] = match decision {
        "accept" => &["allow_once", "allow_always"],
        "acceptForSession" | "acceptAlways" => &["allow_always", "allow_once"],
        "decline" => &["reject_once", "reject_always"],
        _ => &[],
    };
    let chosen = wanted.iter().find_map(|kind| {
        options
            .as_array()?
            .iter()
            .find(|o| o["kind"] == *kind)
            .and_then(|o| o["optionId"].as_str())
    });
    match chosen {
        Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

/// A choice option of the thread's model selection.
fn choice(input: &TurnInput, id: &str) -> Option<String> {
    input
        .model_selection
        .options
        .iter()
        .flatten()
        .find(|o| o.id.as_str() == id)
        .and_then(|o| match &o.value {
            OptionValue::Choice(v) => Some(v.clone()),
            _ => None,
        })
}

/// The values a select config option offers, its groups' too.
fn select_values(option: &Value) -> Vec<String> {
    option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|o| match o["value"].as_str() {
            Some(v) => vec![v.to_owned()],
            None => o["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["value"].as_str().map(str::to_owned))
                .collect(),
        })
        .collect()
}

fn tool_kind(kind: &str) -> &str {
    match kind {
        "execute" | "edit" | "delete" | "move" | "read" | "search" | "fetch" | "think" => kind,
        _ => "other",
    }
}

/// An Antigravity subagent currently tracked in the background during a turn.
struct BgSubagent {
    title: String,
    prompt: String,
    conversation_id: Option<String>,
    log_uri: Option<String>,
    /// Whether this call launched an async subagent (`agy` 1.5.x single `invoke_subagent`).
    is_async: bool,
    /// Last seen signature `(status, text_len, tool_calls_len)` per transcript step index.
    synced_steps: HashMap<u64, (Option<String>, usize, usize)>,
    /// Child tool call ids already emitted to the child thread.
    started_tools: HashSet<String>,
    /// Child tool calls started and waiting on their `GENERIC` result step: `(id, name, input)`.
    open_tools: std::collections::VecDeque<(String, String, Value)>,
    /// When its transcript first said it was done while its message to the
    /// parent was not in the session DB yet (see [`REPLY_GRACE`]).
    done_unreplied: Option<std::time::Instant>,
}

/// How long a child whose transcript is done is waited on for its message to
/// the parent, its result: the two are written separately, and the
/// transcript can come first.
const REPLY_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Short human-readable progress label for a tool a child subagent is running.
fn tool_progress_label(name: &str, input: &Value) -> String {
    fn short_path(p: &str) -> &str {
        std::path::Path::new(p)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(p)
    }
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| input[*k].as_str().map(str::trim).filter(|s| !s.is_empty()))
    };
    match name {
        "read_file" | "view_file" => match pick(&["Path", "AbsolutePath", "path"]) {
            Some(p) => format!("Reading {}", short_path(p)),
            None => "Reading file".into(),
        },
        "write_file" | "edit_file" | "write_to_file" | "replace_file_content" => {
            match pick(&["Path", "TargetFile", "path"]) {
                Some(p) => format!("Editing {}", short_path(p)),
                None => "Editing file".into(),
            }
        }
        "run_command" | "Bash" => match pick(&["toolSummary", "CommandLine", "command"]) {
            Some(s) => {
                let first = s.lines().next().unwrap_or(s).trim();
                if first.chars().count() <= 48 {
                    format!("Running {first}")
                } else {
                    format!("Running {}…", first.chars().take(47).collect::<String>())
                }
            }
            None => "Running command".into(),
        },
        "generate_image" => match pick(&["ImageName"]) {
            Some(n) => format!("Generating {n}"),
            None => "Generating image".into(),
        },
        "search_web" => "Searching the web".into(),
        "send_message" => "Sending result".into(),
        other => format!("Running {other}"),
    }
}

/// What one turn has received.
#[derive(Default)]
struct TurnState {
    /// The assistant message being written, and its text.
    message: Option<(String, String)>,
    messages: u32,
    /// The thought being written, and its text.
    thought: Option<(String, String)>,
    /// Tool calls by id: what is known of each so far.
    tools: HashMap<String, Value>,
    kinds: HashMap<String, String>,
    /// Non-subagent tool calls currently running in this turn.
    active_tools: HashSet<String>,
    /// `update_steps` call ids whose follow-up status-only updates should be dropped.
    update_steps_ids: HashSet<String>,
    /// Detailed slash commands (preserving `input.hint`) for Antigravity.
    detailed_commands: Option<Vec<domovoi_model::typed::ServerProviderSlashCommand>>,
    /// Permissions asked, by Domovoi request id: the JSON-RPC id and the options.
    asked: HashMap<String, (Value, Value)>,
    /// Antigravity's questions asked, by Domovoi request id: the JSON-RPC id and the request.
    questions: HashMap<String, (Value, Value)>,
    /// Antigravity's `elicitation/create` forms, by Domovoi request id.
    antigravity_forms: HashMap<String, (Value, Value)>,
    /// Grok's questions (`ask_user_question`), the same way.
    xai_questions: HashMap<String, (Value, Value)>,
    /// What each permission asked is for: its tool kind, session allowance, and tool-call id.
    asked_kinds: HashMap<String, (String, bool, String)>,
    message_questions:
        std::collections::BTreeMap<String, Vec<domovoi_model::typed::UserInputQuestion>>,
    /// The context window as the agent last reported it (used, size).
    window: Option<(u64, Option<u64>)>,
    /// Antigravity's turn: its tool calls read its way.
    antigravity: bool,
    activity: Activity,
    /// Antigravity's reads the client served, reported done.
    repair: crate::antigravity::protocol::ReadRepair,
    /// Antigravity's edits, placed when first seen (before they change the file).
    patches: HashMap<String, Option<crate::antigravity::protocol::EditPatch>>,
    /// Antigravity's subagents, each a subagent of the turn.
    subagents: super::subagents::Subagents,
    /// Antigravity's currently active background/in-flight subagents, by tool call id.
    bg_subagents: BTreeMap<String, BgSubagent>,
    /// Antigravity background shell commands still running while the turn moved on (`tool_call_id -> command`).
    bg_commands: BTreeMap<String, String>,
    /// The agent's slash commands, when it said.
    commands: Option<Vec<(String, Option<String>)>>,
    /// The thread's interaction mode for this turn (`default` or `plan`).
    interaction_mode: String,
    /// Native item key for an Antigravity proposed plan in this run.
    plan_key: String,
    /// Un-truncated plan signals seen per tool call id (merged across updates).
    plan_signals: HashMap<String, crate::antigravity::plan::PlanSignal>,
    /// The latest Antigravity plan artifact captured in this turn: (path, markdown).
    plan: Option<(Option<std::path::PathBuf>, String)>,
    /// Completed assistant messages in this turn, scanned for brain plan links on finish.
    assistant_texts: Vec<String>,
    /// Claude's turn: what it keeps beyond this.
    claude: ClaudeTurn,
    /// Message ids already used for an item: a message that goes on after a
    /// tool call is another item, under an id of its own.
    message_ids: HashSet<String>,
}

/// The text of a content block or a list of them.
fn text_of(content: &Value) -> String {
    match content {
        Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(""),
        Value::Object(_) if content["type"] == "content" => text_of(&content["content"]),
        Value::Object(_) if content["type"] == "text" => {
            content["text"].as_str().unwrap_or_default().to_owned()
        }
        _ => String::new(),
    }
}

impl TurnState {
    /// Answers what the agent asked and no one answered as cancelled.
    async fn cancel_requests(&mut self, rpc: &RpcClient, turn: &mut Turn) {
        for (id, (rpc_id, _)) in std::mem::take(&mut self.asked)
            .into_iter()
            .chain(std::mem::take(&mut self.questions))
        {
            let _ = rpc
                .respond(rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
                .await;
            turn.resolve_request(&id, "cancel", None);
        }
        for (id, (rpc_id, _)) in std::mem::take(&mut self.xai_questions) {
            let _ = rpc.respond(rpc_id, json!({ "outcome": "cancelled" })).await;
            turn.resolve_request(&id, "cancel", None);
        }
        for (id, (rpc_id, _)) in std::mem::take(&mut self.antigravity_forms)
            .into_iter()
            .chain(std::mem::take(&mut self.claude.forms))
        {
            let _ = rpc.respond(rpc_id, json!({ "action": "cancel" })).await;
            turn.resolve_request(&id, "cancel", None);
        }
        self.claude.asked.clear();
        self.asked_kinds.clear();
    }

    /// What the subagent `session` of Claude's asked is answered as cancelled: it stops.
    async fn cancel_child_requests(&mut self, rpc: &RpcClient, turn: &mut Turn, session: &str) {
        let asked: Vec<String> = self
            .claude
            .child_requests
            .iter()
            .filter(|(_, child)| *child == session)
            .map(|(id, _)| id.clone())
            .collect();
        for id in asked {
            self.claude.child_requests.remove(&id);
            self.claude.asked.remove(&id);
            self.asked_kinds.remove(&id);
            let (rpc_id, answer) = if let Some((rpc_id, _)) = self.asked.remove(&id) {
                (rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
            } else if let Some((rpc_id, _)) = self.claude.forms.remove(&id) {
                (rpc_id, json!({ "action": "cancel" }))
            } else {
                continue;
            };
            let _ = rpc.respond(rpc_id, answer).await;
            turn.resolve_request(&id, "cancel", None);
        }
    }

    fn close_message(&mut self, turn: &mut Turn) {
        if let Some((id, text)) = self.message.take() {
            if !text.trim().is_empty() {
                self.assistant_texts.push(text.clone());
            }
            turn.assistant(&id, &text, false, None);
        }
    }

    fn close_thought(&mut self, turn: &mut Turn) {
        if let Some((id, text)) = self.thought.take() {
            turn.item(
                &id,
                Work::Reasoning {
                    text,
                    streaming: false,
                },
                TurnItemStatus::Completed,
            );
        }
    }

    fn capture_antigravity_plan(
        &mut self,
        turn: &mut Turn,
        id: &str,
        status: &TurnItemStatus,
        ag: &Antigravity,
        session_id: &str,
        signal: Option<crate::antigravity::plan::PlanSignal>,
    ) -> bool {
        use crate::antigravity::plan;
        if let Some(sig) = signal {
            self.plan_signals
                .entry(id.to_owned())
                .and_modify(|e| e.merge(sig.clone()))
                .or_insert(sig);
        }
        let Some(sig) = self.plan_signals.get(id).cloned() else {
            return false;
        };
        if !sig.is_edit_tool {
            return false;
        }
        let Some(raw_path) = sig.path.as_deref() else {
            return false;
        };
        let Some(scoped) = plan::in_brain_scope(&ag.profile_home, session_id, raw_path) else {
            return false;
        };
        let canonical = std::fs::canonicalize(&scoped).ok();
        let tracked = {
            let files = crate::util::locked(&ag.plan_files);
            files.contains(&scoped) || canonical.as_ref().is_some_and(|c| files.contains(c))
        };
        if !plan::should_capture(&scoped, Some(&sig), &self.interaction_mode, tracked) {
            return false;
        }
        if *status == TurnItemStatus::Failed {
            return false;
        }
        match status {
            TurnItemStatus::Completed => {
                let captured = plan::read_brain_markdown(&ag.profile_home, session_id, raw_path)
                    .map(|(path, md)| (Some(path), md))
                    .or_else(|| {
                        sig.inline_markdown
                            .clone()
                            .map(|md| (Some(scoped.clone()), md))
                    });
                if let Some((path, markdown)) = captured {
                    if let Some(p) = &path {
                        crate::util::locked(&ag.plan_files).insert(p.clone());
                    }
                    self.plan = Some((path, markdown.clone()));
                    turn.plan(&self.plan_key, Plan::Proposed { markdown }, false);
                }
            }
            TurnItemStatus::Running => {
                if let Some(markdown) = sig.inline_markdown.clone() {
                    self.plan = Some((Some(scoped), markdown.clone()));
                    turn.plan(&self.plan_key, Plan::Proposed { markdown }, false);
                }
            }
            _ => {}
        }
        true
    }

    fn finalize_antigravity_plan(&mut self, turn: &mut Turn, ag: &Antigravity, session_id: &str) {
        use crate::antigravity::plan;
        if self.plan.is_none() {
            'scan: for text in self.assistant_texts.iter().rev() {
                for linked in plan::markdown_file_links(text) {
                    let Some((canonical, markdown)) = plan::read_brain_markdown(
                        &ag.profile_home,
                        session_id,
                        &linked.to_string_lossy(),
                    ) else {
                        continue;
                    };
                    let tracked = crate::util::locked(&ag.plan_files).contains(&canonical);
                    if plan::should_capture(&canonical, None, &self.interaction_mode, tracked) {
                        crate::util::locked(&ag.plan_files).insert(canonical.clone());
                        self.plan = Some((Some(canonical), markdown));
                        break 'scan;
                    }
                }
            }
        }
        if let Some((path, fallback)) = self.plan.take() {
            let markdown = path
                .as_deref()
                .and_then(|p| {
                    plan::read_brain_markdown(&ag.profile_home, session_id, &p.to_string_lossy())
                })
                .map_or(fallback, |(_, md)| md);
            if !markdown.trim().is_empty() {
                turn.plan(&self.plan_key, Plan::Proposed { markdown }, true);
            }
        }
    }

    fn publish_background_tasks(&self, turn: &mut Turn) {
        let mut tasks: Vec<PendingBackgroundTask> = self
            .bg_subagents
            .iter()
            .map(|(tool_id, bg)| PendingBackgroundTask {
                command: None,
                item_id: None,
                source_thread_id: None,
                task_id: bg
                    .conversation_id
                    .clone()
                    .unwrap_or_else(|| tool_id.clone()),
                description: Some(bg.title.trim().to_owned()).filter(|d| !d.is_empty()),
                parent_task_id: None,
                native_item_id: Some(tool_id.clone()),
                awaited: Some(bg.is_async),
                kind: Some(BackgroundTaskKind::Subagent),
                provider_instance_id: None,
                child_thread_id: self.subagents.child_of(tool_id).map(ThreadId::from),
            })
            .collect();
        for (tool_id, command) in &self.bg_commands {
            tasks.push(PendingBackgroundTask {
                command: Some(command.clone()),
                item_id: None,
                source_thread_id: None,
                task_id: tool_id.clone(),
                description: Some(command.clone()),
                parent_task_id: None,
                native_item_id: Some(tool_id.clone()),
                awaited: Some(false),
                kind: Some(BackgroundTaskKind::Command),
                provider_instance_id: None,
                child_thread_id: None,
            });
        }
        turn.background_tasks(tasks);
    }

    fn has_awaitable_background(&self, ag: &Antigravity, session_id: &str) -> bool {
        let has_db =
            crate::antigravity::child_work::session_db_exists(&ag.profile_home, session_id);
        self.bg_subagents
            .values()
            .any(|bg| bg.is_async && (bg.conversation_id.is_some() || has_db))
    }

    fn poll_antigravity_activity(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
        log_mark: Option<i64>,
    ) {
        self.activity
            .poll_commands(&ag.profile_home, session_id, log_mark);
        if self.poll_antigravity_subagents(turn, ag, session_id) {
            self.activity.progress("native subagent progress");
        }
    }

    /// Reads Antigravity's session DB and child `transcript.jsonl` files for
    /// active background subagents, mirroring their tool calls and messages
    /// into their child threads and completing any that finished.
    fn poll_antigravity_subagents(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
    ) -> bool {
        use crate::antigravity::child_work::{self, ChildState};
        if self.bg_subagents.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut finished: Vec<(String, &'static str, Option<String>)> = vec![];
        let mut tasks_dirty = false;
        let ids: Vec<String> = self.bg_subagents.keys().cloned().collect();
        for tool_id in ids {
            let Some(bg) = self.bg_subagents.get_mut(&tool_id) else {
                continue;
            };
            if bg.conversation_id.is_none()
                && let Some(found) =
                    child_work::lookup_spawned_child(&ag.profile_home, session_id, &tool_id)
            {
                bg.conversation_id = Some(found.conversation_id);
                bg.log_uri = Some(found.log_uri);
                tasks_dirty = true;
                changed = true;
            }
            let (Some(conv_id), Some(log_uri)) = (bg.conversation_id.clone(), bg.log_uri.clone())
            else {
                continue;
            };
            let Some(snapshot) = child_work::inspect_child(
                &ag.profile_home,
                session_id,
                &conv_id,
                &log_uri,
                &bg.prompt,
            ) else {
                continue;
            };
            if snapshot.status == ChildState::Completed && !snapshot.replied {
                let since = *bg
                    .done_unreplied
                    .get_or_insert_with(std::time::Instant::now);
                if since.elapsed() < REPLY_GRACE {
                    continue;
                }
            }

            let terminal_result = snapshot.result.as_deref().map(str::trim);
            for step in &snapshot.steps {
                let sig = (
                    step.status.clone(),
                    step.text_len,
                    step.tool_calls.len(),
                );
                if bg.synced_steps.get(&step.index) == Some(&sig) {
                    continue;
                }
                bg.synced_steps.insert(step.index, sig);
                changed = true;
                match step.kind.as_str() {
                    "PLANNER_RESPONSE" => {
                        // A new planner turn closes any unpaired prior tool calls rather than mis-pairing later results.
                        while let Some((tid, tname, tinput)) = bg.open_tools.pop_front() {
                            self.subagents
                                .tool(turn, &tool_id, &tid, &tname, &tinput, None, "completed");
                        }
                        for (ti, tc) in step.tool_calls.iter().enumerate() {
                            let tid = format!("{tool_id}:s{}:t{ti}", step.index);
                            if bg.started_tools.insert(tid.clone()) {
                                self.subagents.tool(
                                    turn, &tool_id, &tid, &tc.name, &tc.input, None, "running",
                                );
                                bg.open_tools
                                    .push_back((tid, tc.name.clone(), tc.input.clone()));
                                self.subagents.progress(
                                    turn,
                                    &tool_id,
                                    &tool_progress_label(&tc.name, &tc.input),
                                );
                            }
                        }
                        if let Some(text) = step
                            .text
                            .as_deref()
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                        {
                            let is_final_dup =
                                snapshot.status.is_terminal() && terminal_result == Some(text);
                            if !is_final_dup {
                                self.subagents.text(
                                    turn,
                                    &tool_id,
                                    &format!("{tool_id}:s{}", step.index),
                                    text,
                                );
                            }
                        }
                    }
                    "GENERIC" => {
                        if let Some((tid, tname, tinput)) = bg.open_tools.pop_front() {
                            let tstatus =
                                if matches!(step.status.as_deref(), Some("ERROR" | "FAILED")) {
                                    "failed"
                                } else {
                                    "completed"
                                };
                            self.subagents.tool(
                                turn,
                                &tool_id,
                                &tid,
                                &tname,
                                &tinput,
                                step.text.as_deref(),
                                tstatus,
                            );
                        }
                    }
                    "USER_INPUT" | "ERROR_MESSAGE" | "SYSTEM_MESSAGE" | "CHECKPOINT" => {
                        let close_status = if step.kind == "ERROR_MESSAGE" {
                            "failed"
                        } else {
                            "completed"
                        };
                        while let Some((tid, tname, tinput)) = bg.open_tools.pop_front() {
                            self.subagents.tool(
                                turn,
                                &tool_id,
                                &tid,
                                &tname,
                                &tinput,
                                if step.kind == "ERROR_MESSAGE" {
                                    step.text.as_deref()
                                } else {
                                    None
                                },
                                close_status,
                            );
                        }
                    }
                    _ => {}
                }
            }

            if snapshot.status.is_terminal() {
                let close_status = if snapshot.status == ChildState::Failed {
                    "failed"
                } else {
                    "completed"
                };
                while let Some((tid, tname, tinput)) = bg.open_tools.pop_front() {
                    self.subagents
                        .tool(turn, &tool_id, &tid, &tname, &tinput, None, close_status);
                }
                finished.push((tool_id, snapshot.status.as_str(), snapshot.result));
            }
        }
        for (tool_id, status, result) in finished {
            self.bg_subagents.remove(&tool_id);
            self.subagents
                .finish(turn, &tool_id, status, result.as_deref());
            tasks_dirty = true;
            changed = true;
        }
        if tasks_dirty {
            self.publish_background_tasks(turn);
        }
        changed
    }

    fn update(
        &mut self,
        turn: &mut Turn,
        u: &Value,
        ag: Option<(&Antigravity, &str)>,
        signal: Option<crate::antigravity::plan::PlanSignal>,
    ) {
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                self.close_thought(turn);
                let delta = text_of(&u["content"]);
                let named = u["messageId"].as_str().map(str::to_owned);
                if named.is_some() && self.message.as_ref().map(|(id, _)| id) != named.as_ref() {
                    self.close_message(turn);
                }
                if self.message.is_none() {
                    self.messages += 1;
                    let id = match named {
                        Some(id) if self.message_ids.insert(id.clone()) => id,
                        Some(id) => format!("{id}:{}", self.messages),
                        None => format!("message-{}", self.messages),
                    };
                    self.message = Some((id, String::new()));
                }
                if let Some((id, text)) = self.message.as_mut() {
                    turn.assistant_delta(id, text, &delta);
                }
            }
            "agent_thought_chunk" => {
                self.close_message(turn);
                let delta = text_of(&u["content"]);
                if self.thought.is_none() {
                    self.messages += 1;
                    self.thought = Some((format!("thought-{}", self.messages), String::new()));
                }
                if let Some((id, text)) = self.thought.as_mut() {
                    text.push_str(&delta);
                    let len = text.len();
                    turn.item_streaming(
                        id,
                        Work::Reasoning {
                            text: text.clone(),
                            streaming: true,
                        },
                        len,
                    );
                }
            }
            "tool_call" | "tool_call_update" => {
                self.close_message(turn);
                self.close_thought(turn);
                let Some(id) = u["toolCallId"].as_str().map(str::to_owned) else {
                    return;
                };
                let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
                let mut changed = false;
                if let (Some(known), Some(fields)) = (known.as_object_mut(), u.as_object()) {
                    for (k, v) in fields {
                        if !v.is_null() {
                            changed |= k != "sessionUpdate" && known.get(k) != Some(v);
                            known.insert(k.clone(), v.clone());
                        }
                    }
                }
                if self.antigravity {
                    self.activity.tool_update(&id, known, changed);
                }
                let known = known.clone();
                if self.antigravity && known["name"] == "ask_question" {
                    if let Some(questions) = crate::antigravity::acp::message_questions(&known) {
                        self.message_questions.insert(id.clone(), questions);
                    } else if matches!(known["status"].as_str(), Some("completed" | "failed")) {
                        self.message_questions.remove(&id);
                    }
                }
                if let Some(k) = known["kind"].as_str() {
                    self.kinds.insert(id.clone(), k.to_owned());
                }
                let status = match known["status"].as_str() {
                    Some("completed") => TurnItemStatus::Completed,
                    Some("failed") => TurnItemStatus::Failed,
                    _ => TurnItemStatus::Running,
                };
                if let Some((ag, session_id)) = ag
                    && self.capture_antigravity_plan(turn, &id, &status, ag, session_id, signal)
                {
                    return;
                }
                if self.antigravity && crate::antigravity::child_work::is_subagent_call(&known) {
                    use crate::antigravity::child_work;
                    let (title, prompt) = child_work::batch(&known);
                    let model = child_work::model_of(&known);
                    let is_async = !child_work::is_batch_call(&known);
                    self.subagents
                        .start(turn, &id, &prompt, Some(&title), model.as_deref());
                    if status == TurnItemStatus::Failed {
                        self.bg_subagents.remove(&id);
                        self.subagents.finish(
                            turn,
                            &id,
                            "failed",
                            child_work::failure_output(&known).as_deref(),
                        );
                        self.publish_background_tasks(turn);
                        return;
                    }
                    if is_async {
                        let newly_added = !self.bg_subagents.contains_key(&id);
                        if newly_added {
                            self.bg_subagents.insert(
                                id.clone(),
                                BgSubagent {
                                    title: title.clone(),
                                    prompt: prompt.clone(),
                                    conversation_id: None,
                                    log_uri: None,
                                    is_async: true,
                                    synced_steps: HashMap::new(),
                                    started_tools: HashSet::new(),
                                    open_tools: std::collections::VecDeque::new(),
                                    done_unreplied: None,
                                },
                            );
                        }
                        if status == TurnItemStatus::Completed {
                            self.subagents
                                .progress(turn, &id, "Running in the background");
                            self.publish_background_tasks(turn);
                            if let Some((ag, session_id)) = ag {
                                let _ = self.poll_antigravity_subagents(turn, ag, session_id);
                            }
                        } else if newly_added {
                            self.publish_background_tasks(turn);
                        }
                    } else if status == TurnItemStatus::Completed {
                        self.bg_subagents.remove(&id);
                        self.subagents.finish(turn, &id, "completed", None);
                        self.publish_background_tasks(turn);
                    } else if !self.bg_subagents.contains_key(&id) {
                        self.bg_subagents.insert(
                            id.clone(),
                            BgSubagent {
                                title,
                                prompt,
                                conversation_id: None,
                                log_uri: None,
                                is_async: false,
                                synced_steps: HashMap::new(),
                                started_tools: HashSet::new(),
                                open_tools: std::collections::VecDeque::new(),
                                done_unreplied: None,
                            },
                        );
                        self.publish_background_tasks(turn);
                    }
                    return;
                }
                if status == TurnItemStatus::Running {
                    self.active_tools.insert(id.clone());
                } else {
                    self.active_tools.remove(&id);
                    if self.bg_commands.remove(&id).is_some() {
                        self.publish_background_tasks(turn);
                    }
                }
                // When Antigravity calls `manage_task`, any other `run_command` still in progress is running in the background.
                if self.antigravity && known["name"].as_str() == Some("manage_task") {
                    let mut promoted = false;
                    for active_id in &self.active_tools {
                        if active_id == &id || self.bg_commands.contains_key(active_id) {
                            continue;
                        }
                        if let Some(tool) = self.tools.get(active_id)
                            && (tool["name"].as_str() == Some("run_command")
                                || tool["kind"].as_str() == Some("execute"))
                        {
                            let cmd = tool["rawInput"]["CommandLine"]
                                .as_str()
                                .or_else(|| tool["args"]["CommandLine"].as_str())
                                .or_else(|| tool["title"].as_str())
                                .unwrap_or("Background command")
                                .to_owned();
                            self.bg_commands.insert(active_id.clone(), cmd);
                            promoted = true;
                        }
                    }
                    if promoted {
                        self.publish_background_tasks(turn);
                    }
                }
                if let Some(steps) = steps_from_update_steps(&known) {
                    self.update_steps_ids.insert(id.clone());
                    turn.plan(
                        "acp-plan",
                        Plan::Todo {
                            steps,
                            explanation: None,
                        },
                        false,
                    );
                    return;
                }
                if self.update_steps_ids.contains(&id) {
                    return;
                }
                let work = if self.antigravity {
                    let has_diff = known["content"]
                        .as_array()
                        .is_some_and(|c| c.iter().any(|b| b["type"] == "diff"));
                    if has_diff && !self.patches.contains_key(&id) {
                        self.patches
                            .insert(id.clone(), crate::antigravity::protocol::patch_for(&known));
                    }
                    crate::antigravity::protocol::tool_work(
                        &known,
                        self.patches.get(&id).and_then(Option::as_ref),
                    )
                } else {
                    tool_work(&known)
                };
                let status = if self.antigravity {
                    crate::antigravity::protocol::work_status(&work, status)
                } else {
                    status
                };
                turn.item(&id, work, status);
            }
            "plan" => {
                let steps = u["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, e)| PlanStep {
                        id: format!("step-{}", i + 1),
                        text: e["content"].as_str().unwrap_or_default().to_owned(),
                        status: match e["status"].as_str() {
                            Some("completed") => PlanStepStatus::Completed,
                            Some("in_progress") => PlanStepStatus::Running,
                            _ => PlanStepStatus::Pending,
                        },
                        duration_anchor_at: None,
                        duration_ms: None,
                    })
                    .collect();
                turn.plan(
                    "acp-plan",
                    Plan::Todo {
                        steps,
                        explanation: None,
                    },
                    false,
                );
            }
            "usage_update" => {
                if let Some(used) = u["used"].as_u64() {
                    self.window = Some((used, u["size"].as_u64()));
                    turn.token_usage(WindowUse {
                        used_tokens: used,
                        max_tokens: u["size"].as_u64(),
                        input_tokens: 0,
                        cached_input_tokens: 0,
                        output_tokens: 0,
                        reasoning_output_tokens: 0,
                    });
                }
            }
            "available_commands_update" => self.commands = Some(listed_commands(u)),
            _ => {}
        }
    }

    fn finish(&mut self, turn: &mut Turn) {
        self.close_message(turn);
        self.close_thought(turn);
    }

    /// Work a tool of Claude's leaves behind other than a command: a monitor
    /// or workflow, whose call stays open until it ends, and what it
    /// scheduled for itself. Its process is kept for these.
    fn claude_standing_work(
        &mut self,
        turn: &mut Turn,
        id: &str,
        name: &str,
        done: bool,
        failed: bool,
    ) {
        let known = &self.tools[id];
        let input = &known["rawInput"];
        let said = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
        let (kind, description, schedule) = match name {
            "Monitor" => (BackgroundTaskKind::Monitor, said("description"), None),
            "Workflow" => (BackgroundTaskKind::BackgroundTask, said("name"), None),
            "ScheduleWakeup" => (
                BackgroundTaskKind::BackgroundTask,
                format!("Wake-up: {}", said("reason")),
                Some(Schedule::Once),
            ),
            "CronCreate" => (
                BackgroundTaskKind::BackgroundTask,
                format!("Scheduled ({})", said("cron")),
                Some(if input["recurring"] == false {
                    Schedule::Once
                } else {
                    Schedule::Again
                }),
            ),
            "CronDelete" if done && !failed => {
                let job = said("id");
                let had = self.claude.background.len();
                self.claude
                    .background
                    .retain(|_, task| task.schedule.is_none() || task.shell.as_ref() != Some(&job));
                if self.claude.background.len() != had {
                    self.publish_claude_background(turn);
                }
                return;
            }
            _ => return,
        };
        // A schedule stands once made; the others while their call is open.
        let stands = if schedule.is_some() {
            done && !failed
        } else {
            !done
        };
        if !stands {
            if schedule.is_none() && self.claude.background.remove(id).is_some() {
                self.claude.command_ended = Some(std::time::Instant::now());
                self.publish_claude_background(turn);
            }
            return;
        }
        if self.claude.background.contains_key(id) {
            return;
        }
        let shell = known["_meta"]["claudeCode"]["toolResponse"]["id"]
            .as_str()
            .map(str::to_owned);
        self.claude.background.insert(
            id.to_owned(),
            ClaudeBackground {
                description,
                kind,
                shell,
                awaited: false,
                schedule,
            },
        );
        self.publish_claude_background(turn);
    }

    /// What Claude runs in the background, as the run shows it.
    fn publish_claude_background(&self, turn: &mut Turn) {
        let mut tasks = background_tasks(&self.claude.background);
        // A subagent is in the background once Claude replied without it.
        if self.claude.waiting {
            tasks.extend(self.claude.children_at_work().map(|(native, child)| {
                background_task(
                    native,
                    &child.title,
                    BackgroundTaskKind::Subagent,
                    true,
                    self.subagents.child_of(native).map(ThreadId::from),
                )
            }));
        }
        turn.background_tasks(tasks);
    }

    /// Claude replied: the run waits for the commands and subagents that go on.
    fn claude_waits(&mut self, turn: &mut Turn) {
        self.claude.waiting = true;
        self.claude.result_seen = false;
        self.close_message(turn);
        self.close_thought(turn);
        let working: Vec<String> = self
            .claude
            .children_at_work()
            .map(|(native, _)| native.clone())
            .collect();
        for native in working {
            self.subagents
                .progress(turn, &native, "Running in the background");
        }
        self.publish_claude_background(turn);
    }

    /// `parent` said what became of its subagent `child`.
    fn claude_child_state(&mut self, turn: &mut Turn, parent: &str, child: &str, u: &Value) {
        let known = self.claude.children.entry(child.to_owned()).or_default();
        known.parent = parent.to_owned();
        if let Some(title) = u["title"].as_str() {
            known.title = title.to_owned();
        }
        let state = &u["state"];
        match state["state"].as_str() {
            Some("running" | "requires_action") => {
                known.running = true;
                return;
            }
            Some("idle" | "unknown") => {}
            _ => return,
        }
        let ran = std::mem::take(&mut known.running);
        let awaited = ran && known.report.is_none();
        let (native, report, said) = (
            known.native.clone(),
            known.report.clone(),
            known.said.clone(),
        );
        let (Some(native), true) = (native, ran) else {
            return;
        };
        let error = state["error"]["message"].as_str().map(str::to_owned);
        let status = match state["stopReason"].as_str() {
            Some("cancelled") => "cancelled",
            Some("error" | "refusal") => "failed",
            Some(_) => "completed",
            // Its process ended, or it is lost sight of.
            None => "interrupted",
        };
        let result = error.or(report).unwrap_or(said);
        self.subagents.finish(turn, &native, status, Some(&result));
        if self.claude.waiting && awaited {
            self.claude.command_ended = Some(std::time::Instant::now());
            self.publish_claude_background(turn);
        }
    }

    /// A message between Claude and its subagents, or among those: what one is
    /// sent off with, or what it reports to the session that did.
    fn claude_child_message(&mut self, turn: &mut Turn, u: &Value) {
        let text = blocks_text(&u["content"]);
        let (sender, recipient) = (
            u["senderSessionId"].as_str().unwrap_or_default(),
            u["recipientSessionId"].as_str().unwrap_or_default(),
        );
        if let Some(child) = self.claude.children.get_mut(sender)
            && child.parent == recipient
        {
            child.report = Some(text);
            return;
        }
        let Some(id) = u["messageId"].as_str() else {
            return;
        };
        self.send_claude_child(turn, recipient, id, &text);
    }

    /// The subagent `session` begins the work the call `native` gave it. Both
    /// ends of that message say so: the second changes nothing.
    fn send_claude_child(&mut self, turn: &mut Turn, session: &str, native: &str, prompt: &str) {
        let Some(child) = self.claude.children.get_mut(session) else {
            return;
        };
        if child.native.as_deref() == Some(native) {
            return;
        }
        let before = child.native.replace(native.to_owned());
        child.report = None;
        let said = std::mem::take(&mut child.said);
        let title = Some(child.title.clone()).filter(|title| !title.is_empty());
        if let Some(before) = before {
            self.subagents
                .finish(turn, &before, "completed", Some(&said));
        }
        self.close_message(turn);
        self.close_thought(turn);
        self.subagents
            .start(turn, native, prompt, title.as_deref(), None);
        if self.claude.waiting {
            self.publish_claude_background(turn);
        }
    }

    /// The subagent of the turn that `session` works as. One that works
    /// without a word of what on is shown by its title.
    fn claude_child_native(&mut self, turn: &mut Turn, session: &str) -> Option<String> {
        let child = self.claude.children.get(session)?;
        if child.native.is_none() && child.running {
            let title = child.title.clone();
            self.send_claude_child(turn, session, session, &title);
        }
        self.claude.children.get(session)?.native.clone()
    }

    /// A tool call of Claude's (or more of one): the adapter sends what
    /// changed, under the tool use's id, with the tool's name and (once it
    /// ran) its structured result beside ACP's own fields. It is recorded as
    /// Claude Code's tool call is ([`super::claude::tool_work`]); a
    /// subagent's (`owner`) goes to its thread.
    fn claude_tool(&mut self, turn: &mut Turn, u: &Value, owner: Option<&str>) {
        if owner.is_none() {
            self.close_message(turn);
            self.close_thought(turn);
        }
        let Some(id) = u["toolCallId"].as_str().map(str::to_owned) else {
            return;
        };
        if self
            .claude
            .terminals
            .entry(id.clone())
            .or_default()
            .take(&u["_meta"])
            && self.claude.terminals[&id].exit.is_some()
            && self.claude.background.remove(&id).is_some()
        {
            // The end of a command it had left running: its call is long done.
            self.claude.command_ended = Some(std::time::Instant::now());
            self.publish_claude_background(turn);
            return;
        }
        let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
        if let (Some(known), Some(fields)) = (known.as_object_mut(), u.as_object()) {
            for (key, value) in fields {
                if key == "_meta" {
                    // Each update names what it knows of the tool: together they say all of it.
                    let kept = known.entry("_meta").or_insert_with(|| json!({}));
                    if !kept["claudeCode"].is_object() {
                        kept["claudeCode"] = json!({});
                    }
                    if let (Some(kept), Some(sent)) = (
                        kept["claudeCode"].as_object_mut(),
                        value["claudeCode"].as_object(),
                    ) {
                        kept.extend(sent.iter().map(|(k, v)| (k.clone(), v.clone())));
                    }
                } else if !value.is_null() {
                    known.insert(key.clone(), value.clone());
                }
            }
        }
        let known = known.clone();
        let meta = &known["_meta"]["claudeCode"];
        let name = meta["toolName"]
            .as_str()
            .or(known["name"].as_str())
            .unwrap_or("tool")
            .to_owned();
        if let Some(kind) = known["kind"].as_str() {
            self.kinds.insert(id.clone(), kind.to_owned());
        }
        let (input, response) = (&known["rawInput"], &meta["toolResponse"]);
        let done = matches!(known["status"].as_str(), Some("completed" | "failed"));
        let terminal = &self.claude.terminals[&id];
        let (written, exit) = (terminal.output.clone(), terminal.exit);
        let output = done.then(|| {
            written
                .clone()
                .or_else(|| raw_text(&known["rawOutput"]))
                .unwrap_or_else(|| text_of(&known["content"]))
        });
        // `grep` finding nothing exits 1 and is no failure.
        let no_matches = name == "Bash"
            && response["returnCodeInterpretation"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("no matches found"));
        let failed = known["status"] == "failed" && !no_matches;
        let stopped = response["interrupted"] == true
            || matches!(
                meta["nonExecutionKind"].as_str(),
                Some("interrupted" | "cancelled")
            );
        let status = match (done, stopped, failed) {
            (false, _, _) => TurnItemStatus::Running,
            (true, true, _) => TurnItemStatus::Interrupted,
            (true, false, true) => TurnItemStatus::Failed,
            (true, false, false) => TurnItemStatus::Completed,
        };
        // Compaction is told as a tool call of the adapter's own.
        if name == "compact" {
            if done && owner.is_none() {
                turn.item(
                    &format!("compact:{id}"),
                    Work::Compaction {
                        before_token_count: known["rawOutput"]["preTokens"].as_u64(),
                    },
                    TurnItemStatus::Completed,
                );
            }
            return;
        }
        // The plan it leaves plan mode with is taken when Claude asks to leave.
        if name == "ExitPlanMode" {
            return;
        }
        // Sending a subagent off is shown as the subagent. The call itself
        // comes only when it was asked about, or sent none off.
        if owner.is_none() && matches!(name.as_str(), "Task" | "Agent") {
            if let Some(prompt) = input["prompt"].as_str() {
                self.subagents.start(
                    turn,
                    &id,
                    prompt,
                    input["description"].as_str(),
                    input["model"].as_str(),
                );
            }
            if !self.subagents.knows(&id) {
                return;
            }
            // Started in the background: its result is only a receipt.
            let launched = response["status"] == "async_launched"
                || response["isAsync"] == true
                || output
                    .as_deref()
                    .is_some_and(super::claude::is_background_launch);
            if done && !launched {
                // Its report: what the agent said (the tool's own result wraps
                // that in a note to the model, which is not the user's to read).
                let said = response["content"].as_array().map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| block["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                let report = said
                    .filter(|report| !report.trim().is_empty())
                    .or_else(|| {
                        Some(text_of(&known["content"])).filter(|report| !report.trim().is_empty())
                    })
                    .or(output);
                self.subagents.finish(
                    turn,
                    &id,
                    if failed { "failed" } else { "completed" },
                    report.as_deref(),
                );
                for child in self.claude.children.values_mut() {
                    if child.native.as_ref() == Some(&id) {
                        child.report = Some(report.clone().unwrap_or_default());
                    }
                }
            }
            return;
        }
        // Nothing of the call is known yet but that it started.
        if !done && input.as_object().is_none_or(serde_json::Map::is_empty) {
            return;
        }
        let mut work = super::claude::tool_work(
            &name,
            input,
            output.as_deref().map(|text| (text, failed)),
            response,
        );
        // What it has written so far, or how it ended.
        let mut live = None;
        if let Work::Command {
            output, exit_code, ..
        } = &mut work
        {
            if done {
                if let Some(code) = exit.flatten() {
                    *exit_code = Some(code);
                }
            } else if let Some(written) = written {
                live = Some(written.len());
                *output = Some(written);
            }
        }
        if let Some(owner) = owner {
            if live.is_none_or(|len| turn.may_flush(&id, len)) {
                self.subagents.record_work(turn, owner, &id, work, status);
            }
            return;
        }
        if let Some(len) = live {
            self.active_tools.insert(id.clone());
            turn.item_streaming(&id, work, len);
            return;
        }
        self.claude_standing_work(turn, &id, &name, done, failed);
        if status == TurnItemStatus::Running {
            self.active_tools.insert(id.clone());
        } else {
            self.active_tools.remove(&id);
        }
        if done && !failed {
            if name == "Artifact" {
                super::claude::capture_claude_artifact(
                    turn.thread_id.as_str(),
                    &id,
                    input,
                    output.as_deref().unwrap_or_default(),
                );
            }
            // A command Claude left running: the run waits a while for its report.
            let backgrounded = name == "Bash"
                && exit.is_none()
                && (!response["backgroundTaskId"].is_null() || input["run_in_background"] == true);
            if backgrounded && !self.claude.background.contains_key(&id) {
                let description = input["description"]
                    .as_str()
                    .or(input["command"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                self.claude.background.insert(
                    id.clone(),
                    ClaudeBackground {
                        description,
                        kind: BackgroundTaskKind::Command,
                        shell: response["backgroundTaskId"].as_str().map(str::to_owned),
                        awaited: true,
                        schedule: None,
                    },
                );
                self.publish_claude_background(turn);
            }
        }
        turn.item(&id, work, status);
    }
}

/// The file a `read` tool call reads: its location, or a path in its arguments.
fn read_path(call: &Value) -> Option<&str> {
    let raw = &call["rawInput"];
    [
        &call["locations"][0]["path"],
        &raw["path"],
        &raw["Path"],
        &raw["AbsolutePath"],
        &raw["file_path"],
    ]
    .into_iter()
    .find_map(Value::as_str)
    .filter(|p| !p.trim().is_empty())
}

fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".heic", ".tif", ".tiff",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

/// A tool call as a turn item, by its ACP kind.
pub fn tool_work(call: &Value) -> Work {
    let title = call["title"].as_str().unwrap_or("Tool").to_owned();
    let output = text_of(&call["content"]);
    let raw_output = call.get("rawOutput").filter(|v| !v.is_null()).cloned();
    match call["kind"].as_str().unwrap_or("other") {
        "execute" => {
            let input = call["rawInput"]["command"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or(title);
            let text = if output.is_empty() {
                raw_output
                    .as_ref()
                    .and_then(|o| o["output"].as_str().or(o.as_str()).map(str::to_owned))
                    .unwrap_or_default()
            } else {
                output
            };
            Work::Command {
                input,
                output: (!text.is_empty()).then_some(text),
                exit_code: raw_output.as_ref().and_then(|o| o["exitCode"].as_i64()),
            }
        }
        kind @ ("edit" | "delete" | "move") => {
            let diff = call["content"]
                .as_array()
                .and_then(|c| c.iter().find(|b| b["type"] == "diff").cloned());
            let path = diff
                .as_ref()
                .and_then(|d| d["path"].as_str())
                .or(call["locations"][0]["path"].as_str())
                .unwrap_or("file")
                .to_owned();
            let file_name = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            let operation = match kind {
                "delete" => "delete",
                _ if diff.as_ref().is_some_and(|d| d["oldText"].is_null()) => "add",
                _ => "update",
            };
            let changes = vec![FileChangeDetail {
                operation: operation.into(),
                path: path.clone(),
                old_path: None,
                file_type: None,
                mime_type: None,
            }];
            let texts = diff.as_ref().map(|d| {
                (
                    d["oldText"].as_str().unwrap_or_default().to_owned(),
                    d["newText"].as_str().unwrap_or_default().to_owned(),
                )
            });
            Work::FileChange {
                file_name,
                changes,
                texts,
                patch: None,
                error: None,
            }
        }
        "search" | "fetch" if call["rawInput"]["query"].is_string() => Work::WebSearch {
            patterns: vec![
                call["rawInput"]["query"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ],
            results: None,
        },
        // A file read is named for what it is, not by its title ("File src/a.rs").
        "read" if read_path(call).is_some() => {
            let path = read_path(call).unwrap_or_default().to_owned();
            let mut input = match &call["rawInput"] {
                Value::Object(map) => map.clone(),
                _ => serde_json::Map::new(),
            };
            input.insert("file_path".into(), Value::String(path.clone()));
            let viewed_image_path = is_image_path(&path).then(|| path.clone());
            Work::Tool {
                name: "Read".into(),
                input: Value::Object(input),
                output: if output.is_empty() {
                    raw_output
                        .filter(|o| !o.is_object() || o.as_object().is_some_and(|m| !m.is_empty()))
                } else {
                    Some(Value::String(output))
                },
                viewed_image_path,
            }
        }
        _ => Work::Tool {
            name: title,
            input: call["rawInput"].clone(),
            output: if output.is_empty() {
                raw_output
            } else {
                Some(Value::String(output))
            },
            viewed_image_path: None,
        },
    }
}

/// Parses an `update_steps` ACP tool call's `steps` array into `PlanStep`s.
fn steps_from_update_steps(call: &Value) -> Option<Vec<PlanStep>> {
    let is_steps = |s: &str| {
        let bare = s.rsplit("__").next().unwrap_or(s);
        matches!(bare, "update_steps" | "Run update_steps")
    };
    let matches_name =
        call["name"].as_str().is_some_and(is_steps) || call["title"].as_str().is_some_and(is_steps);
    if !matches_name {
        return None;
    }
    let steps = call["rawInput"]["steps"]
        .as_array()
        .or_else(|| call["args"]["steps"].as_array())?;
    Some(
        steps
            .iter()
            .enumerate()
            .map(|(i, e)| PlanStep {
                id: format!("step-{}", i + 1),
                text: e["title"]
                    .as_str()
                    .or_else(|| e["content"].as_str())
                    .or_else(|| e["text"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                status: match e["status"].as_str() {
                    Some("done" | "completed") => PlanStepStatus::Completed,
                    Some("in_progress" | "running") => PlanStepStatus::Running,
                    Some(other @ ("skipped" | "failed")) => PlanStepStatus::Other(other.into()),
                    _ => PlanStepStatus::Pending,
                },
                duration_anchor_at: None,
                duration_ms: None,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_sign_ins_are_shown_until_opened_or_replaced() {
        assert_eq!(
            web_url(" https://example.com/login?x=1 ").as_deref(),
            Some("https://example.com/login?x=1")
        );
        assert_eq!(web_url("javascript:alert(1)"), None);
        assert_eq!(web_url("file:///etc/passwd"), None);
        let first = url_auth::request(
            "i-url",
            "e1".into(),
            "https://a.example/1".into(),
            "Sign in".into(),
        );
        assert_eq!(
            url_auth::action("i-url").map(|a| a.elicitation_id),
            Some("e1".into())
        );
        let mut second = url_auth::request(
            "i-url",
            "e2".into(),
            "https://a.example/2".into(),
            "Sign in".into(),
        );
        assert_eq!(
            first.blocking_recv(),
            Ok(false),
            "a newer sign-in declines the older one"
        );
        assert!(!url_auth::accept("i-url", "e1"), "not the one shown");
        assert!(url_auth::accept("i-url", "e2"));
        assert_eq!(second.try_recv(), Ok(true));
        assert!(url_auth::action("i-url").is_none(), "gone once opened");
        assert!(!url_auth::accept("i-url", "e2"), "only once");
    }

    #[test]
    fn steers_wait_for_the_agent_to_read_them() {
        let mut waits = SteerWaits::default();
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        waits.queued("m1".into(), tx);
        assert!(rx.try_recv().is_err(), "queued, not read yet");
        waits.injected("m1");
        assert_eq!(rx.try_recv(), Ok(Ok(())));
        // Read before its send was answered.
        waits.injected("m2");
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        waits.queued("m2".into(), tx);
        assert_eq!(rx.try_recv(), Ok(Ok(())));
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        waits.queued("m3".into(), tx);
        waits.fail_all();
        assert!(matches!(rx.try_recv(), Ok(Err(_))), "the turn ended first");
    }

    #[test]
    fn registry_agents_are_offered_url_sign_ins_and_devin_terminals() {
        let plain = registry_initialize_params(false);
        assert_eq!(
            plain["clientCapabilities"]["elicitation"],
            json!({ "url": {} })
        );
        assert_eq!(plain["clientCapabilities"]["terminal"], false);
        assert_eq!(
            plain["clientCapabilities"]["fs"],
            json!({ "readTextFile": false, "writeTextFile": false })
        );
        assert_eq!(
            registry_initialize_params(true)["clientCapabilities"]["terminal"],
            true
        );
        assert_eq!(
            select_values(
                &json!({ "options": [{ "value": "a" }, { "group": "g", "options": [{ "value": "b" }] }] })
            ),
            ["a", "b"]
        );
    }

    #[test]
    fn decisions_pick_the_agents_options() {
        let options = json!([{ "optionId": "a1", "kind": "allow_once" }, { "optionId": "a2", "kind": "allow_always" }, { "optionId": "r1", "kind": "reject_once" }]);
        assert_eq!(
            permission_outcome(&options, "accept"),
            json!({ "outcome": { "outcome": "selected", "optionId": "a1" } })
        );
        assert_eq!(
            permission_outcome(&options, "acceptForSession"),
            json!({ "outcome": { "outcome": "selected", "optionId": "a2" } })
        );
        assert_eq!(
            permission_outcome(&options, "decline"),
            json!({ "outcome": { "outcome": "selected", "optionId": "r1" } })
        );
        assert_eq!(
            permission_outcome(&options, "cancel"),
            json!({ "outcome": { "outcome": "cancelled" } })
        );
        assert_eq!(
            permission_outcome(
                &json!([{ "optionId": "x", "kind": "allow_always" }]),
                "accept"
            )["outcome"]["optionId"],
            "x"
        );
    }

    #[test]
    fn tool_calls_become_items_by_kind() {
        let cmd = tool_work(
            &json!({ "kind": "execute", "title": "Run ls", "rawInput": { "command": "ls" }, "content": [{ "type": "content", "content": { "type": "text", "text": "a.txt" } }] }),
        );
        assert!(
            matches!(cmd, Work::Command { ref input, output: Some(ref out), .. } if input == "ls" && out == "a.txt")
        );
        let edit = tool_work(
            &json!({ "kind": "edit", "title": "Edit", "content": [{ "type": "diff", "path": "/w/a.txt", "oldText": "a", "newText": "b" }] }),
        );
        assert!(
            matches!(edit, Work::FileChange { ref file_name, texts: Some((ref o, ref n)), .. } if file_name == "a.txt" && o == "a" && n == "b")
        );
        assert!(
            matches!(tool_work(&json!({ "kind": "other", "title": "Ask" })), Work::Tool { ref name, .. } if name == "Ask")
        );
        assert_eq!(
            pick_auth(
                &json!([{ "id": "env", "type": "env_var" }, { "id": "login" }]),
                None
            )
            .as_deref(),
            Some("login")
        );
        assert_eq!(pick_auth(&json!([{ "id": "login" }]), Some("other")), None);
    }

    #[test]
    fn update_steps_tool_calls_become_plan_steps() {
        let call = json!({
            "title": "Run update_steps",
            "rawInput": {
                "steps": [
                    { "status": "done", "title": "Update core" },
                    { "status": "in_progress", "title": "Add tests" },
                    { "status": "pending", "title": "Ship" },
                    { "status": "skipped", "title": "Optional" },
                ]
            }
        });
        let steps = steps_from_update_steps(&call).expect("update_steps should parse");
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].text, "Update core");
        assert_eq!(steps[0].status, PlanStepStatus::Completed);
        assert_eq!(steps[1].text, "Add tests");
        assert_eq!(steps[1].status, PlanStepStatus::Running);
        assert_eq!(steps[2].status, PlanStepStatus::Pending);
        assert_eq!(steps[3].status, PlanStepStatus::Other("skipped".into()));
        assert!(
            steps_from_update_steps(&json!({ "title": "Read file", "rawInput": { "steps": [] } }))
                .is_none()
        );
    }
}
