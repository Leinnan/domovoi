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
//! while for the agent to finish before it is killed; a steer is another
//! `session/prompt`, which the agent takes into the turn under way.
//!
//! Limits: no client terminals for agents other than Devin, and a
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

mod claude_state;
use claude_state::*;
mod turn_state;
use turn_state::*;

mod claude_turn_state;

mod agent_requests;

mod turn_loop;

mod selection;

mod idle;

mod spawn;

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
        let Some(name) = c["name"]
            .as_str()
            .map(|n| n.trim_start_matches('/').to_owned())
        else {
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

/// How long Claude's limits are waited for as a session opens (the adapter
/// gives its own read five seconds).
const QUOTA_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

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
fn mcp_servers_for(
    input: &TurnInput,
    caps: &Value,
    unadvertised_http: bool,
) -> (Value, Vec<String>) {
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
    cwd: std::sync::RwLock<String>,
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
    /// Reads the agent between turns ([`AcpSession::start_idle_drain`]): its stop signal.
    idle: std::sync::Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::task::JoinHandle<()>,
        )>,
    >,
}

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

/// The answer to a `session/prompt`, once it is in.
type PromptAnswer = tokio::sync::oneshot::Receiver<Result<Value, crate::jsonrpc::RpcError>>;

/// How long a message sent during a turn can still be refused, and wait its
/// turn instead. The thread's next message or stop may wait as long.
const STEER_REFUSAL_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// What an Antigravity session keeps beyond a generic one.
struct Antigravity {
    /// The thread it works for.
    thread_id: String,
    /// A person was behind the last run.
    attended: AtomicBool,
    between: std::sync::Mutex<AntigravityBetween>,
    /// The session is a new one, and was not told yet of what the thread's
    /// earlier turns said.
    untold: AtomicBool,
    /// agy no longer had the thread's session: said once, in the next turn.
    lost: AtomicBool,
    /// The names of the MCP servers its session was given.
    servers: Vec<String>,
    /// What the thread's "Allow for this thread" answers allowed (earlier
    /// sessions' and this one's): requests these cover are allowed without asking.
    granted: std::sync::Mutex<Vec<String>>,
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

/// Whether `agy`'s refusal to resume means its session is gone for good.
/// Another error may pass, and must not cost the thread its session.
fn session_gone(error: &Value) -> bool {
    let said = error.to_string();
    matches!(error["code"].as_i64(), Some(-32002 | -32602))
        || said.to_lowercase().contains("not found")
        || crate::antigravity::protocol::session_failure(&said).is_some_and(|f| f.poisoned)
}

/// What Antigravity does between the thread's runs.
#[derive(Default)]
struct AntigravityBetween {
    /// What came of a turn it began itself, for the run that shows it.
    begun: Vec<Incoming>,
    /// When the last run ended.
    ended: Option<std::time::Instant>,
    /// The last step of its session log then.
    step: Option<i64>,
}

/// What still comes this soon after a run belongs to it, and begins no turn.
const LATE_TRAFFIC: std::time::Duration = std::time::Duration::from_secs(2);

impl AcpSession {
    pub fn cwd(&self) -> String {
        self.cwd
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_cwd(&self, next: String) {
        *self
            .cwd
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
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
        if let Some((_, task)) = crate::util::locked(&self.idle).take() {
            task.abort();
        }
        if let Some(c) = &self.claude {
            // Its input closed, the adapter ends itself and its Claude Code: a
            // kill could cut a sign-in it is renewing.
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
            crate::claude_acp::guarded(input.on_plan()),
            input.claude_artifacts,
        );
        (!crate::model_services::claude::is_direct_api(&input.model_backend)
            || c.credential_generation == input.credential_generation)
            && wanted.is_ok_and(|launch| c.launch.covers(&launch))
            // Thinking is chosen when a session opens. A model without the option leaves it.
            && super::claude::thinking(&input.model_selection)
                .is_none_or(|on| c.thinking.unwrap_or(true) == on)
            && (c.bypass || input.runtime_mode != "full-access")
            && c.untrusted_folder == input.untrusted_folder
    }

    /// Whether this is the session the thread's provider thread names.
    pub fn holds(&self, native: Option<&str>) -> bool {
        native == Some(self.session_id.as_str())
    }

    /// The agent began a turn by itself, or is due to: its process is needed.
    pub fn waking(&self) -> bool {
        if let Some(a) = &self.antigravity {
            return !crate::util::locked(&a.between).begun.is_empty();
        }
        self.claude.as_ref().is_some_and(|c| {
            let between = crate::util::locked(&c.between);
            !between.begun.is_empty() || between.due()
        })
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

/// An Antigravity subagent by its conversation.
struct AntigravityChild {
    /// The call that sent it off, which its item and thread go by.
    tool_id: String,
    title: String,
    calls: crate::antigravity::child_calls::ChildCalls,
}

/// The most tool calls kept while their subagent is not known.
const UNCLAIMED_CALLS: usize = 500;

/// How long a child whose transcript is done is waited on for its message to
/// the parent, its result: the two are written separately, and the
/// transcript can come first.
const REPLY_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// A subagent's tool by the name and input it is recorded with: an MCP tool
/// by its own, not agy's way of calling it.
fn child_tool(name: &str, input: &Value, servers: &[String]) -> (String, Value) {
    let call = json!({ "name": name, "rawInput": input });
    match crate::antigravity::protocol::mcp_call(&call, servers) {
        Some(mcp) if name == "call_mcp_tool" => (mcp.name(), input["Arguments"].clone()),
        Some(mcp) => (mcp.name(), input.clone()),
        None => (name.to_owned(), input.clone()),
    }
}

/// Merges what a tool call's update says into what is `known` of it. Whether
/// that changed anything.
fn merge_call(known: &mut Value, update: &Value) -> bool {
    let mut changed = false;
    if let (Some(known), Some(fields)) = (known.as_object_mut(), update.as_object()) {
        for (k, v) in fields {
            if !v.is_null() {
                changed |= k != "sessionUpdate" && known.get(k) != Some(v);
                known.insert(k.clone(), v.clone());
            }
        }
    }
    changed
}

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
mod tests;
