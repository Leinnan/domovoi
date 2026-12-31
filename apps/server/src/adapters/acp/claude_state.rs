//! What a session keeps about Claude between and during turns.

use super::*;

/// What a Claude session keeps beyond a generic one ([`crate::claude_acp`]).
pub(super) struct Claude {
    /// What the adapter was started with. A turn that needs another launch
    /// (other settings, or work no one attends, which runs guarded) gets
    /// another process, which resumes the session.
    pub(super) launch: crate::claude_acp::Launch,
    /// The model service this process uses rather than Anthropic, by name:
    /// its failures are reported as that service's.
    pub(super) service: Option<String>,
    /// The model service this process runs on, whose account balance is
    /// read again after work and after a refusal for balance or quota.
    pub(super) service_id: Option<String>,
    /// The credential generation the process was started with. A replaced
    /// or removed key must never keep serving through an idle process.
    pub(super) credential_generation: u64,
    /// Full access was allowed when the session opened: only then can it be
    /// switched to later.
    pub(super) bypass: bool,
    /// The session was opened without its folder's own settings, which are a
    /// fork's: said once, in the next turn.
    pub(super) untrusted_folder: bool,
    pub(super) untrusted_told: AtomicBool,
    /// Keeps Domovoi's install of the adapter while it runs.
    pub(super) _lease: Option<crate::claude_acp::install::Lease>,
    /// What the thread's "Allow for Thread" answers allowed (earlier
    /// sessions' and this one's): requests these cover are allowed without asking.
    pub(super) granted: std::sync::Mutex<Vec<String>>,
    /// Where Claude Code writes its plans.
    pub(super) plans_directory: std::path::PathBuf,
    /// Claude Code no longer had the thread's session and a new one was
    /// opened: said once, in the next turn.
    pub(super) lost: AtomicBool,
    /// The model last written to the session.
    pub(super) model: std::sync::Mutex<Option<String>>,
    /// Whether the session was opened with thinking on or off, when the turn
    /// chose (a model's `thinking` option): it holds for the process.
    pub(super) thinking: Option<bool>,
    /// What the session could not be given (an option, the Auto mode): told
    /// in the next turn, each once.
    pub(super) notes: std::sync::Mutex<ClaudeNotes>,
    /// The thread it works for.
    pub(super) thread_id: String,
    /// A person was behind the last run: so is the report of what it left running.
    pub(super) attended: AtomicBool,
    /// Nobody was, but it may use the plan.
    pub(super) plan_allowed: AtomicBool,
    pub(super) between: std::sync::Mutex<BetweenTurns>,
}

#[derive(Default)]
pub(super) struct ClaudeNotes {
    pub(super) said: HashSet<String>,
    pub(super) waiting: Vec<String>,
}

impl ClaudeNotes {
    pub(super) fn say(&mut self, message: String) {
        if self.said.insert(message.clone()) {
            self.waiting.push(message);
        }
    }
}

/// Claude's own Auto mode, and the mode that takes its place where Claude
/// Code has no Auto: one that asks, never one that allows more by itself.
pub(super) const CLAUDE_AUTO: &str = "auto";
pub(super) const CLAUDE_ASKS: &str = "default";
pub(super) const MODE_OPTION: &str = "mode";
pub(super) const AUTO_UNAVAILABLE: &str = "Claude Code does not offer Auto mode here (your Claude settings or the model rule it out), so it asks before it acts.";
/// The title of the adapter's own notice of the same, which names a mode Domovoi does not use then.
pub(super) const ADAPTER_AUTO_NOTICE: &str = "Auto mode unavailable";

/// What a `notice` update tells the reader: its title, and the detail below
/// it. None for one Domovoi says itself.
pub(super) fn notice_text(u: &Value) -> Option<String> {
    let part = |key: &str| u[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let title = part("title").filter(|title| *title != ADAPTER_AUTO_NOTICE)?;
    let text = match part("description") {
        Some(detail) => format!("{title}\n\n{detail}"),
        None => title.to_owned(),
    };
    Some(bounded(&text, 4000))
}

/// The most notices kept for a thread's next turn.
pub(super) const NOTICES_KEPT: usize = 20;

/// How long Claude's run stays open, once its reply ended, for commands it
/// left running in the background to report (a build, a test run). One may
/// run for good (a server), and the thread is not left working for it.
pub(super) const CLAUDE_COMMAND_WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How long Claude gets to begin its report once its last background command ended.
pub(super) const CLAUDE_REPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(2 * 60);
/// The same, once the user stopped it: Claude may have nothing to say.
pub(super) const CLAUDE_STOPPED_REPORT_WAIT: std::time::Duration =
    std::time::Duration::from_secs(10);
/// How long a stopped turn that Claude began itself gets to say it ended.
pub(super) const CLAUDE_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// [`CLAUDE_COMMAND_WAIT`], which tests shorten.
pub(super) fn claude_command_wait() -> std::time::Duration {
    std::env::var("DOMOVOI_CLAUDE_COMMAND_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(CLAUDE_COMMAND_WAIT, std::time::Duration::from_millis)
}

/// What Claude does between the thread's runs.
#[derive(Default)]
pub(super) struct BetweenTurns {
    /// The commands and jobs it left in the background, by tool call id.
    pub(super) background: BTreeMap<String, ClaudeBackground>,
    /// What came of a turn it began itself, for the run that shows it.
    pub(super) begun: Vec<Incoming>,
    /// When a background command last ended: Claude's report is due.
    pub(super) ended: Option<std::time::Instant>,
    /// The subagents it has had, by their session: one can be sent on again.
    pub(super) children: HashMap<String, ClaudeChild>,
    /// MCP servers' sign-ins nobody answered yet: the next turn asks (again).
    pub(super) sign_ins: Vec<McpSignIn>,
    /// What Claude Code told the reader since the last turn (an MCP server
    /// that did not start, as the session opened): the next turn shows it.
    pub(super) notices: Vec<String>,
}

impl BetweenTurns {
    pub(super) fn keep_notice(&mut self, u: &Value) {
        if let Some(said) = notice_text(u)
            && self.notices.len() < NOTICES_KEPT
        {
            self.notices.push(said);
        }
    }

    /// Whether a command ended a moment ago, and Claude is to report it.
    pub(super) fn due(&self) -> bool {
        self.ended
            .is_some_and(|at| at.elapsed() < CLAUDE_REPORT_WAIT)
    }
}

/// The adapter's word that a page it asked to open did its work.
pub(super) const SIGNED_IN: &str = "elicitation/complete";

/// Whether `ev` begins a turn: words, thoughts, a tool, a subagent sent off,
/// or a question of the session's (`root`) own. A subagent's belong to the
/// turn it works for.
pub(super) fn begins_a_turn(ev: &Incoming, root: &str) -> bool {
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
pub(super) const CLAUDE_CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(45);

impl Claude {
    /// "Allow for Thread": requests like this one are allowed without asking
    /// from now on. A command is allowed word for word, any other tool by its
    /// name; an edit tool for this session only, as Claude's own "all edits
    /// this session" is.
    pub(super) fn allow_for_thread(&self, thread_id: &str, tool: &str, input: &Value) {
        let lasting = !matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit");
        crate::thread_permissions::CLAUDE_RULES.allow(
            &self.granted,
            thread_id,
            tool,
            input,
            lasting,
        );
    }
}

/// What a turn of Claude's keeps beyond a generic one.
#[derive(Default)]
pub(super) struct ClaudeTurn {
    /// Claude's proposed plan was taken (and it was told to keep planning): its turn then ends as a stop.
    pub(super) plan_captured: bool,
    /// The limits that turned this turn away, by type, and when each resets.
    pub(super) rejected_limits: HashMap<String, Option<domovoi_model::typed::Timestamp>>,
    /// A result closed (a `usage_update` with its cost).
    pub(super) result_seen: bool,
    /// The cursor before the turn's own message was kept.
    pub(super) cursor_kept: bool,
    /// Question forms asked, by Domovoi request id: the JSON-RPC id and the form.
    pub(super) forms: HashMap<String, (Value, Value)>,
    /// Permissions asked, by Domovoi request id: the tool and its input.
    pub(super) asked: HashMap<String, (String, Value)>,
    /// What Claude runs in the background, by tool call id.
    pub(super) background: BTreeMap<String, ClaudeBackground>,
    /// Its subagents, by their session.
    pub(super) children: HashMap<String, ClaudeChild>,
    /// Claude replied, and the run waits for what goes on in the background.
    pub(super) waiting: bool,
    /// The user stopped the last thing it waited for: a report may not come.
    pub(super) stopped_one: bool,
    /// Subagents' replies as they stream: (subagent, message) and its text so far.
    pub(super) child_text: HashMap<(String, String), String>,
    /// A background command ended, and Claude did not report it yet.
    pub(super) command_ended: Option<std::time::Instant>,
    /// MCP servers' sign-ins asked about, by Domovoi request id.
    pub(super) sign_ins: HashMap<String, McpSignIn>,
    /// Commands' terminals, by tool call id.
    pub(super) terminals: HashMap<String, ClaudeTerminal>,
}

/// The most of a command's output that is kept while it runs: its end.
pub(super) const LIVE_OUTPUT_MAX: usize = 256 * 1024;

/// What a command wrote, as the adapter reports it beside the tool call
/// (`terminal_output`, `terminal_output_delta`, `terminal_exit`).
#[derive(Clone, Default)]
pub(super) struct ClaudeTerminal {
    /// Its output, once it has any.
    pub(super) output: Option<String>,
    /// It ended, with this code when Claude Code knows one.
    pub(super) exit: Option<Option<i64>>,
}

impl ClaudeTerminal {
    /// Takes what an update's `_meta` says of the terminal. Whether it said something.
    pub(super) fn take(&mut self, meta: &Value) -> bool {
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
pub(super) struct ClaudeChild {
    /// The session that sent it off: Claude's, or another subagent's.
    pub(super) parent: String,
    pub(super) title: String,
    /// The subagent of the turn that shows what it does now: the call that
    /// sent it off. It can be sent off again, which is another one.
    pub(super) native: Option<String>,
    pub(super) running: bool,
    /// What it handed to its parent, whose turn need not wait for it then.
    pub(super) report: Option<String>,
    /// The last it said.
    pub(super) said: String,
}

/// Something Claude runs in the background.
pub(super) struct ClaudeBackground {
    pub(super) description: String,
    /// Raw shell command text when known (`Bash` / `Monitor`).
    pub(super) command: Option<String>,
    pub(super) kind: BackgroundTaskKind,
    /// The id Claude knows a command by (`backgroundTaskId`).
    pub(super) shell: Option<String>,
    /// The run stays open for its report.
    pub(super) awaited: bool,
    /// Not running yet: Claude set itself to work later.
    pub(super) schedule: Option<Schedule>,
    /// Terminal output & exit code accumulated while running between turns.
    pub(super) terminal: ClaudeTerminal,
}

/// How often what Claude scheduled comes up.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Schedule {
    Once,
    Again,
}

/// `background` as a provider thread keeps it.
pub(super) fn background_tasks(
    background: &BTreeMap<String, ClaudeBackground>,
) -> Vec<PendingBackgroundTask> {
    background
        .iter()
        .map(|(tool, task)| {
            background_task(
                tool,
                &task.description,
                task.command.as_deref(),
                task.kind.clone(),
                task.awaited,
                None,
            )
        })
        .collect()
}

pub(super) fn background_task(
    tool: &str,
    description: &str,
    command: Option<&str>,
    kind: BackgroundTaskKind,
    awaited: bool,
    child_thread_id: Option<ThreadId>,
) -> PendingBackgroundTask {
    PendingBackgroundTask {
        command: command
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_owned),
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
    pub(super) fn await_commands(&mut self, ids: Vec<String>, waiting: bool) -> Vec<String> {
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
    pub(super) fn limit_reset(&self) -> Option<domovoi_model::typed::Timestamp> {
        self.rejected_limits
            .values()
            .flatten()
            .max_by(|a, b| a.as_str().cmp(b.as_str()))
            .cloned()
    }

    /// The commands and subagents the run stays open for.
    pub(super) fn awaited(&self) -> usize {
        self.background
            .values()
            .filter(|task| task.kind == BackgroundTaskKind::Command && task.awaited)
            .count()
            + self.children_at_work().count()
    }

    /// The subagents that work and have not reported, by the call that sent them off.
    pub(super) fn children_at_work(&self) -> impl Iterator<Item = (&String, &ClaudeChild)> {
        self.children
            .values()
            .filter(|child| child.running && child.report.is_none())
            .filter_map(|child| child.native.as_ref().map(|native| (native, child)))
    }
}

/// A message to a running turn as prompt blocks: its images, then its text.
pub(super) fn message_blocks(text: &str, images: &[(String, std::path::PathBuf)]) -> Vec<Value> {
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
pub(super) fn blocks_text(content: &Value) -> String {
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
    texts.join("\n")
}

/// A tool result as its tool gave it (`rawOutput`): its text, or the text of its blocks.
pub(super) fn raw_text(output: &Value) -> Option<String> {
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
pub(super) async fn replay_settled(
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
