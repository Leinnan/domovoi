//! OpenCode adapter over `opencode serve` (the v2 HTTP API, t3code
//! `provider-opencode` v2). One server, started on loopback with a
//! generated password, serves every thread; its `/api/event` stream is
//! routed by session (a session's child sessions go to its turn too). A
//! thread is an OpenCode session in the thread's folder; a turn is a prompt
//! (whose message id Domovoi picks, `msg_domovoi_turn_…`, so it marks where a fork
//! or rollback cuts), ended by `session.execution.*`.
//!
//! Plan mode switches the session's OpenCode agent to `plan` (and back to
//! `build` in default mode), denies workspace edits while retaining the `plan`
//! agent's own path allow rules (e.g. `~/.opencode/plan/*`), and captures
//! proposed plans via explicit `<proposed_plan>` blocks, plan-directory `.md`
//! files, or clean final plan replies. `todowrite` tool completions project
//! into `Plan::Todo`.
//!
//! Permissions follow the runtime mode and interaction mode; asked permissions
//! become approvals (with `save`-aware `acceptForSession` options whose grants
//! are preserved across subsequent rule updates; declined with a note so the
//! agent continues; cancel stops it). Forms (the `question` tool) become
//! `user_input` requests; dismissing one cancels the form, and a form Domovoi
//! can't show is cancelled with a note to ask in chat. Models are
//! `providerID/modelID` slugs with optional `variant` selection and cached
//! context window limits.
//!
//! Domovoi's MCP tools: each thread's MCP server (`domovoi-<thread>`, the
//! session's bearer token) is added to OpenCode's location for the thread's
//! folder, and the session's rules allow only that thread's server; the
//! `agent_instructions` sections are the session's `domovoi` instruction
//! entry. Background subagents and background shells both keep the turn open
//! (with `PendingBackgroundTask` reporting and incremental shell output
//! polling) until their reports arrive or the turn is stopped.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "OpenCode's HTTP bodies and SSE events"
)]

mod workspace;
pub(crate) use workspace::{NativeSession, message_text};

use super::subagents::Subagents;
use super::turn::{Plan, Turn, TurnEnd, WindowUse, Work, approval_kind};
use super::{Control, TurnInput};
use domovoi_model::typed::{
    ApprovalDecision, ApprovalOption, BackgroundTaskKind, FileChangeDetail, ModelCapabilities,
    ModelSelection, OptionValue, PendingBackgroundTask, PlanStep, PlanStepStatus,
    ProviderInstanceId, ProviderSessionStatus, ProviderThreadStatus, QuestionOption,
    ServerProviderExternalUsage, ServerProviderModel, ServerProviderSkill,
    ServerProviderSlashCommand, ServerProviderUsageLimits, ServerProviderUsageUnavailable,
    ServerProviderUsageUnavailableReason, ServerProviderUsageWindow, ServerProviderUsageWindowKind,
    ThreadId, Timestamp, TurnItemStatus, UserInputQuestion, WebSearchResult,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{Mutex, mpsc};

pub const OPENCODE_TOOL: crate::providers::Tool = crate::providers::Tool {
    program: "opencode",
    label: "OpenCode",
    env: "DOMOVOI_OPENCODE_BINARY",
};

/// A permission declined with this message lets the agent go on; without
/// one OpenCode stops the execution (Cancel).
const DECLINED: &str = "The user declined this request.";
/// A dismissed subagent question: without a message OpenCode aborts the
/// step, and a background subagent never reports.
const DISMISSED: &str = "The user dismissed this question. Continue without an answer.";
/// The session's instruction entry Domovoi writes.
const INSTRUCTIONS_KEY: &str = "domovoi";
/// The key the entry had while the tools were a server `t3`'s: a session
/// from then still holds it, with the tools' old names.
const OLD_INSTRUCTIONS_KEY: &str = "t3-code";
/// Extra guidance added on `plan` turns so OpenCode produces a structured proposal.
const PLAN_INSTRUCTIONS: &str = "You are in Plan mode. Explore and analyze without editing workspace files. When your implementation plan is ready for review (and you are not asking clarifying questions), wrap the complete markdown plan in <proposed_plan>...</proposed_plan>.";
/// OpenCode before 2.2.6 loads a new MCP server's tools 100 ms after it
/// connects: a prompt sent sooner lacks them.
const MCP_TOOL_SETTLE: Duration = Duration::from_millis(250);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Provider names are optional decoration when listing models.
const PROVIDER_LIST_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a turn whose background work all reported waits for OpenCode to
/// wake the session with its reports.
const WAKE_GRACE: Duration = Duration::from_secs(15);
/// Interval for polling running background shell output.
const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// OpenCode sends SSE heartbeats every 10–15s; longer silence indicates a wedged stream.
const SSE_SILENT_TIMEOUT: Duration = Duration::from_secs(45);
/// Events of a child session kept until its subagent call names it.
const STRAY_EVENTS_MAX: usize = 256;
/// Largest plan markdown file read into a `ProposedPlan` (512 KiB).
const MAX_PLAN_BYTES: u64 = 512 * 1024;
/// Maximum preview characters kept for search tool results on the timeline.
const MAX_SEARCH_PREVIEW: usize = 8 * 1024;
/// Rolling stderr lines retained for startup/crash diagnostics.
const MAX_STDERR_LINES: usize = 32;

type ProtocolLog = Arc<dyn Fn(&str, &Value) + Send + Sync>;

pub struct OpenCodeServer {
    base: String,
    auth: String,
    http: reqwest::Client,
    routes: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Value>>>>,
    child: Mutex<tokio::process::Child>,
    /// Windows: `opencode serve` (a `.cmd` shim's `node`) ends with this server
    /// however it ends, as the Unix watchdog makes sure.
    tree: crate::process::Tree,
    /// Whether Ctrl+Break can ask it to stop (Windows: [`crate::process::interruptible`]).
    interruptible: bool,
    /// Rotating protocol log (`opencode-server.ndjson`).
    log: ProtocolLog,
    /// Recent stderr lines from `opencode serve`.
    stderr_tail: Arc<std::sync::Mutex<VecDeque<String>>>,
    /// The folder each thread's MCP server was added for, by thread.
    mcp: Mutex<HashMap<String, String>>,
    /// The user's servers and skill switches each thread has now, by thread.
    given: Mutex<HashMap<String, Given>>,
    /// The instruction entry each session holds, by session.
    instructed: Mutex<HashMap<String, String>>,
    /// Tracked active agent (`"plan"` | `"build"`) per OpenCode session.
    agents: Mutex<HashMap<String, String>>,
    /// Session-level approved permission rules (`acceptForSession`), by session.
    grants: Mutex<HashMap<String, Vec<Value>>>,
    /// Per-directory agent path allow rules from `/api/agent` (`dir -> agent_id -> rules`).
    agent_rules: Mutex<HashMap<String, HashMap<String, Vec<Value>>>>,
    /// Per-directory `edit` allow patterns on the `plan` agent (e.g. `~/.opencode/plan/*`).
    plan_edit_patterns: Mutex<HashMap<String, Vec<String>>>,
    /// Cached model context window sizes (`provider/model -> context_tokens`).
    model_windows: Mutex<HashMap<String, u64>>,
    /// Cached listed variant ids per model (`provider/model -> set of variant ids`).
    model_variants: Mutex<HashMap<String, HashSet<String>>>,
}

/// What a thread has of the user's tools.
#[derive(Clone, Debug, Default)]
pub struct Given {
    /// The folder its servers were added for.
    directory: String,
    /// Their names in OpenCode.
    servers: Vec<String>,
    disabled_skills: Vec<String>,
}

/// The session's permission rules for a runtime mode and interaction mode;
/// with `mcp` (the thread's MCP server), every thread's Domovoi tools denied
/// except its own (the last rule that matches wins).
pub fn rules(
    runtime_mode: &str,
    interaction_mode: &str,
    agent_paths: &[Value],
    grants: &[Value],
    mcp: Option<&str>,
    given: &Given,
) -> Value {
    let mut rules = if runtime_mode == "full-access" {
        vec![json!({ "action": "*", "resource": "*", "effect": "allow" })]
    } else {
        let edit = if matches!(runtime_mode, "auto-accept-edits" | "auto") {
            "allow"
        } else {
            "ask"
        };
        vec![
            json!({ "action": "shell", "resource": "*", "effect": "ask" }),
            json!({ "action": "edit", "resource": "*", "effect": edit }),
            json!({ "action": "external_directory", "resource": "*", "effect": "ask" }),
        ]
    };
    // Another thread's servers are in the same place; this one's ask as any
    // tool does, until "Allow for Thread" (a grant, after them) says otherwise.
    rules.push(json!({ "action": crate::agent_tools::agents::OPENCODE_SERVERS, "resource": "*", "effect": "deny" }));
    let effect = if runtime_mode == "full-access" {
        "allow"
    } else {
        "ask"
    };
    for name in &given.servers {
        rules.push(json!({ "action": format!("{name}_*"), "resource": "*", "effect": effect }));
    }
    rules.extend(grants.iter().cloned());
    if interaction_mode == "plan" {
        // Deny workspace edits even under full-access; agent path allows follow below.
        rules.push(json!({ "action": "edit", "resource": "*", "effect": "deny" }));
    }
    rules.extend(agent_paths.iter().cloned());
    if let Some(name) = mcp {
        // Every thread's MCP server but this one's, under the name it has now and the one it had.
        rules.push(json!({ "action": "domovoi-*", "resource": "*", "effect": "deny" }));
        rules.push(json!({ "action": "t3-code-*", "resource": "*", "effect": "deny" }));
        rules.push(json!({ "action": format!("{name}_*"), "resource": "*", "effect": "allow" }));
    }
    for name in &given.disabled_skills {
        rules.push(json!({ "action": "skill", "resource": name, "effect": "deny" }));
    }
    Value::Array(rules)
}

/// Agent-owned path allow rules (`edit` / `external_directory` on non-wildcard resources).
fn extract_agent_paths(permissions: &[Value]) -> Vec<Value> {
    permissions
        .iter()
        .filter(|entry| {
            entry["effect"] == "allow"
                && entry["resource"]
                    .as_str()
                    .is_some_and(|r| !r.is_empty() && r != "*")
                && matches!(
                    entry["action"].as_str(),
                    Some("edit" | "external_directory")
                )
        })
        .cloned()
        .collect()
}

/// `edit` allow patterns on the `plan` agent (e.g. `~/.opencode/plan/*`).
fn extract_plan_edit_patterns(permissions: &[Value]) -> Vec<String> {
    permissions
        .iter()
        .filter(|entry| entry["effect"] == "allow" && entry["action"] == "edit")
        .filter_map(|entry| {
            entry["resource"]
                .as_str()
                .filter(|r| !r.is_empty() && *r != "*")
                .map(str::to_owned)
        })
        .collect()
}

/// The longest name OpenCode offers a tool under: its server's, `_` and its own.
const MAX_TOOL_NAME: usize = 64;
/// The longest name of one of Domovoi's tools.
const LONGEST_TOOL: usize = "publish_pull_request_review".len();

/// The thread's MCP server name. OpenCode hides
/// tools whose names pass 64 characters, so long thread ids are hashed.
pub fn mcp_server_name(thread_id: &str) -> String {
    let safe: String = thread_id
        .encode_utf16()
        .map(|unit| match char::from_u32(u32::from(unit)) {
            Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-' => c,
            _ => '_',
        })
        .collect();
    let name = format!("domovoi-{safe}");
    if name.len() + 1 + LONGEST_TOOL <= MAX_TOOL_NAME {
        return name;
    }
    use sha2::Digest as _;
    let digest = hex::encode(sha2::Sha256::digest(thread_id.as_bytes()));
    format!("domovoi-{}", &digest[..16])
}

/// Selected variant option on `ModelSelection` (`variant`, falling back to
/// `reasoningEffort` / `effort` carried over from a provider switch).
pub fn selected_variant(selection: &ModelSelection) -> Option<String> {
    let options = selection.options.as_deref()?;
    let selected = ["variant", "reasoningEffort", "effort"]
        .into_iter()
        .find_map(|key| {
            let option = options.iter().find(|option| option.id == key)?;
            match &option.value {
                OptionValue::Choice(value) => Some(value.trim()),
                OptionValue::Switch(_) => None,
            }
        })?;
    (!selected.is_empty() && selected != "default").then(|| selected.to_owned())
}

/// `providerID/modelID` (+ validated `variant`) as OpenCode's `Model.Ref`.
pub fn model_ref(
    selection: &ModelSelection,
    listed_variants: Option<&HashSet<String>>,
) -> Option<Value> {
    let (provider, model) = selection.model.split_once('/')?;
    if provider.is_empty() || model.is_empty() {
        return None;
    }
    let variant = selected_variant(selection)
        .filter(|v| listed_variants.is_none_or(|listed| listed.contains(v)));
    let mut obj = json!({ "providerID": provider, "id": model });
    if let Some(variant) = variant {
        obj["variant"] = Value::String(variant);
    }
    Some(obj)
}

fn variant_label(id: &str) -> String {
    match id {
        "none" => "None".into(),
        "minimal" => "Minimal".into(),
        "low" => "Low".into(),
        "medium" => "Medium".into(),
        "high" => "High".into(),
        "xhigh" => "Extra High".into(),
        "max" => "Max".into(),
        "thinking" => "Thinking".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

/// Whether `grants` (allow rules of a session) allow every resource asked for.
fn covered(grants: &[Value], action: &str, resources: &[String]) -> bool {
    !resources.is_empty()
        && resources.iter().all(|resource| {
            grants.iter().any(|rule| {
                rule["action"] == action
                    && rule["resource"]
                        .as_str()
                        .is_some_and(|pattern| matches_pattern(pattern, resource))
            })
        })
}

/// OpenCode's permission patterns: `*` is any text, `?` any one character,
/// and a pattern ending in ` *` also matches without its arguments.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    if pattern
        .strip_suffix(" *")
        .is_some_and(|bare| matches_pattern(bare, text))
    {
        return true;
    }
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    let (mut p, mut t) = (0, 0);
    // Where the last `*` was, and how much of the text it has taken.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((at, taken)) = star else {
                    return false;
                };
                star = Some((at, taken + 1));
                p = at + 1;
                t = taken + 1;
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The approval kind of an asked permission.
pub fn request_kind(action: &str, tool_name: Option<&str>) -> &'static str {
    match action {
        "shell" | "bash" => "command",
        "edit" | "write" | "patch" | "apply_patch" => "file-change",
        "read" | "external_directory" => "file-read",
        _ => match tool_name.map(str::to_ascii_lowercase).as_deref() {
            Some("shell" | "bash") => "command",
            Some("edit" | "write" | "patch" | "apply_patch") => "file-change",
            Some("read") => "file-read",
            _ => "permission",
        },
    }
}

/// User-facing approval options for an OpenCode `permission.asked` request.
pub fn approval_options(action: &str, save: &[String]) -> Vec<ApprovalOption> {
    let mut options = vec![
        ApprovalOption {
            decision: ApprovalDecision::Cancel,
            label: "Cancel".into(),
            warning: None,
        },
        ApprovalOption {
            decision: ApprovalDecision::Decline,
            label: "Decline".into(),
            warning: None,
        },
    ];
    if !save.is_empty() {
        let label = if save.iter().all(|p| p == "*") {
            format!("Allow every {action} request this session")
        } else {
            format!("Allow {} this session", save.join(", "))
        };
        options.push(ApprovalOption {
            decision: ApprovalDecision::AcceptForSession,
            label,
            warning: None,
        });
    }
    options.push(ApprovalOption {
        decision: ApprovalDecision::Accept,
        label: "Approve".into(),
        warning: None,
    });
    options
}

/// Proxied Claude plan limit text OpenCode surfaces as `provider.unknown`.
pub fn claude_usage_limit_reset(message: &str) -> Option<Option<Timestamp>> {
    if !message.starts_with("You've hit your ") || !message.contains("limit") {
        return None;
    }
    let reset = message
        .rsplit_once("Resets at ")
        .map(|(_, rest)| rest.trim().trim_end_matches('.'))
        .filter(|ts| ts.ends_with('Z') && ts.contains('T') && ts.len() >= 20)
        .map(Timestamp::from);
    Some(reset)
}

/// Whether an execution's error is a usage or rate limit (t3code `isUsageLimit`;
/// a 402 quota is a billing problem, not a limit that resets).
pub fn is_usage_limit(error: &Value) -> bool {
    if (error["type"] == "provider.quota" && error["status"].as_u64() != Some(402))
        || error["type"] == "provider.rate-limit"
    {
        return true;
    }
    let msg = error["message"]
        .as_str()
        .or(error["data"]["message"].as_str())
        .unwrap_or_default();
    claude_usage_limit_reset(msg).is_some()
}

/// Human-readable error text from an OpenCode `session.execution.failed` payload.
fn readable_error(error: &Value) -> String {
    let msg = error["message"]
        .as_str()
        .or(error["data"]["message"].as_str())
        .or(error.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let body = error["response"]["body"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match (msg, error["status"].as_u64(), body) {
        (Some(m), _, _) => m.to_owned(),
        (None, Some(status), Some(b)) => format!(
            "OpenCode provider error (HTTP {status}): {}",
            b.chars().take(300).collect::<String>()
        ),
        (None, Some(status), None) => format!("OpenCode provider error (HTTP {status})."),
        (None, None, Some(b)) => b.chars().take(300).collect(),
        (None, None, None) => "OpenCode failed.".to_owned(),
    }
}

/// A subagent's answer without the `<subagent …>` envelope it comes in.
pub fn subagent_output(text: &str) -> String {
    let t = text.trim();
    let inner = t
        .strip_prefix("<subagent")
        .filter(|rest| rest.starts_with(|c: char| c == '>' || c.is_whitespace()))
        .and_then(|rest| {
            let open = rest.find('>')?;
            rest[open + 1..].strip_suffix("</subagent>")
        });
    match inner {
        Some(inner) => {
            let inner = inner.strip_prefix('\n').unwrap_or(inner);
            inner.strip_suffix('\n').unwrap_or(inner).to_owned()
        }
        None => text.to_owned(),
    }
}

/// Strips OpenCode's native `read` XML envelope (`<path>…</path><type>…</type><content>…</content>`).
pub fn native_read_output(output: &str) -> String {
    let Some(rest) = output.strip_prefix("<path>") else {
        return output.to_owned();
    };
    let Some((_, after_path)) = rest
        .split_once("</path>\n")
        .or_else(|| rest.split_once("</path>\r\n"))
    else {
        return output.to_owned();
    };
    let (kind, body) = if let Some(b) = after_path
        .strip_prefix("<type>directory</type>\n")
        .or_else(|| after_path.strip_prefix("<type>directory</type>\r\n"))
    {
        ("directory", b)
    } else if let Some(b) = after_path
        .strip_prefix("<type>file</type>\n")
        .or_else(|| after_path.strip_prefix("<type>file</type>\r\n"))
    {
        ("file", b)
    } else {
        return output.to_owned();
    };
    let (open, close) = if kind == "directory" {
        ("<entries>", "</entries>")
    } else {
        ("<content>", "</content>")
    };
    let Some(after_open) = body.strip_prefix(open) else {
        return output.to_owned();
    };
    let after_open = after_open
        .strip_prefix("\r\n")
        .or_else(|| after_open.strip_prefix('\n'))
        .unwrap_or(after_open);
    let close_needle = format!("\n{close}");
    if let Some(pos) = after_open.find(&close_needle) {
        let inner = after_open[..pos].trim_end_matches('\r');
        let suffix = &after_open[pos + close_needle.len()..];
        format!("{inner}{suffix}")
    } else {
        output.to_owned()
    }
}

fn is_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Whether the markdown path lies within the agent's configured plan paths.
pub fn matches_plan_pattern(path: &Path, pattern: &str) -> bool {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return false;
    }
    let pattern = pattern.trim();
    if let Some(base) = pattern
        .strip_suffix("/**")
        .or_else(|| pattern.strip_suffix("/*"))
    {
        return !base.is_empty()
            && path.starts_with(base)
            && !path
                .components()
                .any(|component| component == std::path::Component::ParentDir);
    }
    path == Path::new(pattern)
}

/// Resolves aliases before reading, so a link in the plan directory cannot expose another file.
async fn read_plan_file(path: &Path, patterns: &[String]) -> Option<String> {
    use tokio::io::AsyncReadExt as _;

    if !patterns
        .iter()
        .any(|pattern| matches_plan_pattern(path, pattern))
    {
        return None;
    }
    let resolved = tokio::fs::canonicalize(path).await.ok()?;
    if resolved != path
        && !patterns
            .iter()
            .any(|pattern| matches_plan_pattern(&resolved, pattern))
    {
        return None;
    }
    if !tokio::fs::metadata(&resolved).await.ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    tokio::fs::File::open(resolved)
        .await
        .ok()?
        .take(MAX_PLAN_BYTES + 1)
        .read_to_string(&mut text)
        .await
        .ok()?;
    let trimmed = text.trim();
    (text.len() as u64 <= MAX_PLAN_BYTES && !trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Extracts `<proposed_plan>...</proposed_plan>` from assistant text, returning
/// `(plan_markdown, surrounding_prose)`.
pub fn extract_proposed_plan(text: &str) -> Option<(String, String)> {
    const OPEN: &str = "<proposed_plan>";
    const CLOSE: &str = "</proposed_plan>";
    let start = text.find(OPEN)?;
    let after = &text[start + OPEN.len()..];
    let end_rel = after.find(CLOSE)?;
    let markdown = after[..end_rel].trim().to_owned();
    if markdown.is_empty() {
        return None;
    }
    let before = text[..start].trim();
    let tail = after[end_rel + CLOSE.len()..].trim();
    let prose = match (before.is_empty(), tail.is_empty()) {
        (true, true) => String::new(),
        (false, true) => before.to_owned(),
        (true, false) => tail.to_owned(),
        (false, false) => format!("{before}\n\n{tail}"),
    };
    Some((markdown, prose))
}

/// Fallback heuristic for Tier 3 plan capture: whether a clean final `plan`-mode
/// reply is a substantive plan rather than a short status note or clarifying question.
pub fn looks_like_plan(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let has_heading = trimmed.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("# ") || l.starts_with("## ") || l.starts_with("### ")
    });
    let list_lines = trimmed
        .lines()
        .filter(|l| {
            let l = l.trim_start();
            l.starts_with("- ")
                || l.starts_with("* ")
                || l.starts_with("1. ")
                || l.starts_with("2. ")
                || l.starts_with("3. ")
        })
        .count();
    let ends_with_question = trimmed.ends_with('?');
    if ends_with_question {
        return false;
    }
    has_heading || list_lines >= 3 || trimmed.len() >= 200
}

/// Parses a leading `/command [args]` invocation.
pub fn parse_slash_command(text: &str) -> Option<(&str, &str)> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix('/')?;
    let mut parts = rest.splitn(2, char::is_whitespace);
    let name = parts.next()?.trim();
    if name.is_empty() {
        return None;
    }
    let args = parts.next().map(str::trim).unwrap_or("");
    Some((name, args))
}

/// Extracts unique `$skill` mentions matching known OpenCode skill ids.
pub fn extract_skill_mentions(text: &str, known: &HashSet<String>) -> Vec<String> {
    if known.is_empty() {
        return vec![];
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$'
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'(' | b'[' | b'"' | b'\''))
        {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'-' | b'_' | b':' | b'.'))
            {
                end += 1;
            }
            let name = &text[start..end];
            if !name.is_empty() && known.contains(name) && seen.insert(name.to_owned()) {
                found.push(name.to_owned());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

/// Converts OpenCode `todowrite` metadata entries into Domovoi `PlanStep`s.
pub fn todo_steps(todos: &[Value], id_prefix: &str) -> Vec<PlanStep> {
    todos
        .iter()
        .enumerate()
        .filter_map(|(index, todo)| {
            let status_str = todo["status"].as_str().unwrap_or("pending");
            if status_str == "cancelled" {
                return None;
            }
            let status = match status_str {
                "completed" => PlanStepStatus::Completed,
                "in_progress" => PlanStepStatus::Running,
                _ => PlanStepStatus::Pending,
            };
            let content = todo["content"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let text = content.map_or_else(|| format!("Todo {}", index + 1), str::to_owned);
            Some(PlanStep {
                id: format!("{id_prefix}:{}", index + 1),
                text,
                status,
                duration_anchor_at: None,
                duration_ms: None,
            })
        })
        .collect()
}

/// `opencode serve` under a small watchdog shell (Unix): it stops the
/// server when Domovoi is gone however Domovoi ended (`opencode serve` doesn't watch
/// its stdin), and when stopped itself (SIGTERM). On Windows the server's
/// job object does that (`OpenCodeServer::tree`).
fn serve_command(exe: &std::path::Path, port: u16) -> tokio::process::Command {
    if cfg!(unix) {
        let mut c = crate::process::command("/bin/sh");
        c.args(["-c", WATCHDOG, "opencode-watchdog"])
            .arg(exe)
            .arg(port.to_string())
            .arg(std::process::id().to_string());
        c
    } else {
        let mut c = crate::process::command(exe);
        c.args([
            "serve",
            "--hostname",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ]);
        c
    }
}

/// $1 opencode, $2 port, $3 Domovoi's pid.
const WATCHDOG: &str = r#""$1" serve --hostname 127.0.0.1 --port "$2" & c=$!
trap 'kill $c 2>/dev/null; exit 0' TERM INT HUP
while kill -0 "$3" 2>/dev/null && kill -0 $c 2>/dev/null; do sleep 1; done
kill $c 2>/dev/null
wait $c"#;

fn basic(password: &str) -> String {
    use base64::Engine as _;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"))
    )
}

/// Complete SSE `data:` payloads in `buf` (consumed), as JSON.
pub fn take_events(buf: &mut String) -> Vec<Value> {
    let mut out = vec![];
    while let Some(end) = buf.find("\n\n") {
        let frame: String = buf.drain(..end + 2).collect();
        let data: String = frame
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(v) = serde_json::from_str::<Value>(&data) {
            out.push(v);
        }
    }
    out
}

/// A form OpenCode asks, as questions; `session` asked it (a subagent's
/// child session, or the turn's own).
struct Form {
    id: String,
    session: String,
    questions: Vec<UserInputQuestion>,
}

impl Form {
    fn read(id: &str, session: &str, data: &Value) -> Option<Self> {
        let fields = data["fields"]
            .as_array()
            .filter(|fields| !fields.is_empty())?;
        let mut keys = HashSet::new();
        let questions = fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let kind = field["type"].as_str()?;
                let key = field["key"].as_str().filter(|key| !key.trim().is_empty())?;
                if !matches!(kind, "string" | "multiselect")
                    || !keys.insert(key)
                    || field["hidden"] == true
                    || field["when"]
                        .as_array()
                        .is_some_and(|conditions| !conditions.is_empty())
                {
                    return None;
                }
                let header = field["title"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
                    .map_or_else(|| format!("Question {}", index + 1), str::to_owned);
                let options = field["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|option| {
                        let value = option["value"]
                            .as_str()
                            .filter(|value| !value.trim().is_empty())?;
                        let label = option["label"]
                            .as_str()
                            .filter(|label| !label.trim().is_empty())
                            .unwrap_or(value);
                        Some(QuestionOption {
                            label: label.into(),
                            description: option["description"]
                                .as_str()
                                .filter(|description| !description.trim().is_empty())
                                .unwrap_or(label)
                                .into(),
                            value: Some(value.into()),
                            preview: None,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(UserInputQuestion {
                    id: key.into(),
                    question: field["description"]
                        .as_str()
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(&header)
                        .into(),
                    header,
                    multi_select: Some(kind == "multiselect"),
                    allow_custom_answer: Some(field["custom"] == true || options.is_empty()),
                    options,
                    initial_answer: None,
                    required: Some(field["required"] == true),
                    url: None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            id: id.into(),
            session: session.into(),
            questions,
        })
    }

    /// The answer as OpenCode takes it: a multiselect's
    /// values, any other field's joined; blank values and fields left out.
    fn reply(&self, answers: &super::Answers) -> Value {
        let answer = self
            .questions
            .iter()
            .filter_map(|question| {
                let raw = answers.get(&question.id)?;
                let values: Vec<&str> = match raw {
                    Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
                    other => other.as_str().into_iter().collect(),
                };
                let values: Vec<&str> = values
                    .into_iter()
                    .filter(|value| !value.trim().is_empty())
                    .collect();
                if values.is_empty() {
                    return None;
                }
                let value = if question.multi_select == Some(true) {
                    json!(values)
                } else {
                    Value::String(values.join(", "))
                };
                Some((question.id.clone(), value))
            })
            .collect::<super::Answers>();
        json!({ "answer": answer })
    }
}

fn session_of_event(event: &Value) -> Option<&str> {
    if event["type"] == "form.created" {
        return event["data"]["form"]["sessionID"]
            .as_str()
            .or_else(|| event["data"]["sessionID"].as_str());
    }
    event["data"]["sessionID"].as_str()
}

/// The prompt message id of a turn: OpenCode takes it as given, so it is
/// known before the prompt is. Kept to characters a
/// URL path takes as they are.
fn prompt_id(session: &str, attempt: &str) -> String {
    let attempt: String = attempt
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("msg_domovoi_turn_{session}:{attempt}")
}

/// Whether a recorded native turn is a prompt's message id, which a fork
/// or a rollback can cut before (OpenCode message ids start `msg_`).
pub fn is_prompt_id(native_turn: &str) -> bool {
    native_turn.starts_with("msg_")
}

/// `location[directory]=…`, the location an endpoint acts in.
fn located(directory: &str) -> [(&'static str, &str); 1] {
    [("location[directory]", directory)]
}

fn prompt_files(images: &[(String, PathBuf)]) -> Vec<Value> {
    images
        .iter()
        .filter_map(|(_, path)| {
            let uri = url::Url::from_file_path(path).ok()?;
            let name = path.file_name()?.to_string_lossy();
            Some(json!({ "uri": uri.as_str(), "name": name }))
        })
        .collect()
}

fn clamp_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

fn percent(value: f64) -> serde_json::Number {
    serde_json::Number::from_f64(clamp_percent(value))
        .unwrap_or_else(|| serde_json::Number::from(0))
}

fn reset_time(ms: &Value) -> Option<Timestamp> {
    let ms = ms.as_f64().filter(|ms| ms.is_finite())?;
    Some(Timestamp::from(crate::time_fmt::iso_from_millis(ms as i64)))
}

fn unavailable(
    checked_at: &Timestamp,
    reason: ServerProviderUsageUnavailableReason,
    message: Option<&str>,
) -> ServerProviderUsageLimits {
    ServerProviderUsageLimits {
        checked_at: checked_at.clone(),
        windows: Default::default(),
        credential_fingerprint: None,
        reset_credits: None,
        external_usage: None,
        unavailable: Some(ServerProviderUsageUnavailable {
            reason,
            message: message.map(str::to_owned),
        }),
    }
}

/// Whether a usage limits answer has a spend limit on all of a set's spend,
/// which applies to the Console's providers (read from `/api/provider`).
fn needs_console_providers(body: &Value) -> bool {
    body["data"]["budgets"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|budget| budget["coverage"] == "all" && budget["per"] == "set")
}

/// A workspace's usage limits as `/api/experimental/usage/limits` answers:
/// Go's rolling, weekly and monthly meters
/// and each spend limit. `console_providers`: the providers an all-spend
/// limit covers. `None` for an answer of another shape.
pub fn usage_limits_from(
    body: &Value,
    console_providers: &[String],
    checked_at: Timestamp,
) -> Option<ServerProviderUsageLimits> {
    let data = body.get("data")?;
    if data.is_null() {
        return Some(unavailable(
            &checked_at,
            ServerProviderUsageUnavailableReason::Unsupported,
            Some("No OpenCode Console workspace is signed in."),
        ));
    }
    let workspace = &data["workspace"];
    let workspace_id = workspace["id"].as_str()?;
    let budgets = data["budgets"].as_array()?;
    let external_usage = workspace["usageURL"]
        .as_str()
        .and_then(|url| reqwest::Url::parse(url).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(|url| {
            let label = workspace["name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(workspace_id);
            ServerProviderExternalUsage {
                label: label.to_owned(),
                url: url.to_string(),
            }
        });
    let go = data["go"].as_object();
    // A Zen-only workspace has neither a Go subscription nor spend limits.
    if go.is_none() && budgets.is_empty() {
        let mut limits = unavailable(
            &checked_at,
            ServerProviderUsageUnavailableReason::Unsupported,
            None,
        );
        limits.external_usage = external_usage;
        return Some(limits);
    }
    let window =
        |id: String, kind, label: String, used: f64, resets_at: &Value, mins: Option<u64>| {
            ServerProviderUsageWindow {
                id,
                kind,
                label,
                model_ids: None,
                provider_ids: None,
                used_percent: percent(used),
                resets_at: reset_time(resets_at),
                window_duration_mins: mins,
            }
        };
    let mut windows = vec![];
    if let Some(go) = go {
        for (key, kind, label, mins) in [
            (
                "rolling",
                ServerProviderUsageWindowKind::Session,
                "Session",
                Some(300),
            ),
            (
                "weekly",
                ServerProviderUsageWindowKind::Weekly,
                "Weekly",
                Some(10080),
            ),
            (
                "monthly",
                ServerProviderUsageWindowKind::Monthly,
                "Monthly",
                None,
            ),
        ] {
            let meter = go.get(key)?;
            let used = if meter["limited"] == true {
                100.0
            } else {
                meter["percent"].as_f64()?
            };
            windows.push(window(
                format!("go_{key}"),
                kind,
                format!("Go \u{b7} {label}"),
                used,
                &meter["resetsAt"],
                mins,
            ));
        }
    }
    let spent_share = |spent: f64, limit: f64| {
        if limit <= 0.0 {
            100.0
        } else {
            clamp_percent(spent / limit * 100.0)
        }
    };
    for budget in budgets {
        let id = budget["id"].as_str()?;
        let (limit, spent) = (budget["limit"].as_f64()?, budget["spent"].as_f64()?);
        let scope = if budget["shared"] == true || budget["scope"] == "combined" {
            "Shared"
        } else {
            "Individual"
        };
        let models = budget["models"].as_array().cloned().unwrap_or_default();
        let model_id = |model: &Value| {
            format!(
                "{}/{}",
                model["providerID"].as_str().unwrap_or_default(),
                model["modelID"].as_str().unwrap_or_default()
            )
        };
        let per_model = budget["per"] == "model";
        if per_model
            && budget["coverage"] == "models"
            && !models.is_empty()
            && models.iter().all(|model| model["spent"].is_number())
        {
            for model in &models {
                let name = model["name"].as_str().unwrap_or_default();
                let mut w = window(
                    format!(
                        "budget_{id}_{}_{}",
                        model["providerID"].as_str().unwrap_or_default(),
                        model["modelID"].as_str().unwrap_or_default()
                    ),
                    ServerProviderUsageWindowKind::Unnamed,
                    format!("Console \u{b7} {scope} \u{b7} {name}"),
                    spent_share(model["spent"].as_f64().unwrap_or(spent), limit),
                    &budget["resetsAt"],
                    None,
                );
                w.model_ids = Some(vec![model_id(model)]);
                windows.push(w);
            }
            continue;
        }
        let covered = if budget["coverage"] == "all" {
            "All spend".to_owned()
        } else {
            Some(
                models
                    .iter()
                    .filter_map(|model| model["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .filter(|names| !names.is_empty())
            .unwrap_or_else(|| "Models".to_owned())
        };
        let most_used = if per_model {
            " \u{b7} Most used model"
        } else {
            ""
        };
        let mut w = window(
            format!("budget_{id}"),
            ServerProviderUsageWindowKind::Unnamed,
            format!("Console \u{b7} {scope} \u{b7} {covered}{most_used}"),
            spent_share(spent, limit),
            &budget["resetsAt"],
            None,
        );
        // Aggregate per-model spend cannot name the exhausted model.
        if per_model {
            w.model_ids = Some(vec![]);
        } else if budget["coverage"] == "models" {
            w.model_ids = Some(models.iter().map(model_id).collect());
        } else {
            w.provider_ids = Some(console_providers.to_vec());
        }
        windows.push(w);
    }
    Some(ServerProviderUsageLimits {
        checked_at,
        windows: windows.into(),
        credential_fingerprint: None,
        reset_credits: None,
        external_usage,
        unavailable: None,
    })
}

impl OpenCodeServer {
    pub async fn start(log_dir: PathBuf) -> Result<Arc<Self>, String> {
        let exe = crate::providers::executable(OPENCODE_TOOL)?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        let password = crate::util::new_uuid().replace('-', "");
        let mut command = serve_command(&exe, port);
        command
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        let interruptible = crate::process::interruptible(&mut command);
        #[cfg(not(windows))]
        let interruptible = false;
        let mut child = crate::process::spawn_agent(&mut command)
            .map_err(|e| format!("could not start opencode serve: {e}"))?;
        // At once: if it never comes up, what it started ends with it.
        let tree = crate::process::Tree::of(child.id());
        let stderr_tail: Arc<std::sync::Mutex<VecDeque<String>>> = Arc::default();
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    tracing::debug!(target: "opencode.stderr", "{trimmed}");
                    let mut buf = crate::util::locked(&tail);
                    if buf.len() >= MAX_STDERR_LINES {
                        buf.pop_front();
                    }
                    buf.push_back(trimmed.to_owned());
                }
            });
        }
        let log: ProtocolLog = Arc::new(crate::logging::protocol_log(
            log_dir.join("opencode-server.ndjson"),
        ));
        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?;
        let auth = basic(&password);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let format_tail = || {
            let buf = crate::util::locked(&stderr_tail);
            if buf.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    buf.iter()
                        .rev()
                        .take(4)
                        .rev()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            }
        };
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!(
                    "opencode serve exited ({status}).{}",
                    format_tail()
                ));
            }
            if http
                .get(format!("{base}/global/health"))
                .header("authorization", &auth)
                .timeout(Duration::from_secs(2))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                break;
            }
            if tokio::time::Instant::now() > deadline {
                return Err(format!("opencode serve did not come up.{}", format_tail()));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let routes: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Value>>>> = Arc::default();
        let server = Arc::new(OpenCodeServer {
            base,
            auth,
            http,
            routes,
            child: Mutex::new(child),
            tree,
            interruptible,
            log,
            stderr_tail,
            mcp: Mutex::default(),
            given: Default::default(),
            instructed: Mutex::default(),
            agents: Mutex::default(),
            grants: Mutex::default(),
            agent_rules: Mutex::default(),
            plan_edit_patterns: Mutex::default(),
            model_windows: Mutex::default(),
            model_variants: Mutex::default(),
        });
        let s = server.clone();
        tokio::spawn(async move { s.pump_events().await });
        Ok(server)
    }

    /// Reads `/api/event` for good (reconnecting), sending each session's
    /// events to its turn (a child session's to its parent's); a lost
    /// server tells every turn.
    async fn pump_events(self: Arc<Self>) {
        let mut connected_once = false;
        loop {
            let request = self
                .http
                .get(format!("{}/api/event", self.base))
                .header("authorization", &self.auth)
                .header("accept", "text/event-stream");
            match tokio::time::timeout(REQUEST_TIMEOUT, request.send()).await {
                Ok(Ok(mut res)) if res.status().is_success() => {
                    if connected_once {
                        for tx in self.routes.lock().await.values() {
                            let _ = tx.send(json!({ "type": "domovoi.stream.reconnected" }));
                        }
                    }
                    connected_once = true;
                    let mut buf = String::new();
                    loop {
                        let next = tokio::time::timeout(SSE_SILENT_TIMEOUT, res.chunk()).await;
                        match next {
                            Ok(Ok(Some(chunk))) => {
                                buf.push_str(&String::from_utf8_lossy(&chunk));
                                for ev in take_events(&mut buf) {
                                    if ev["type"] != "server.heartbeat" {
                                        (self.log)("sse", &ev);
                                    }
                                    let sid = session_of_event(&ev).map(str::to_owned);
                                    let Some(sid) = sid else { continue };
                                    let tx = {
                                        let mut routes = self.routes.lock().await;
                                        // A subagent's session: its events go to the turn that started it.
                                        if ev["type"] == "session.created"
                                            && let Some(parent) = ev["data"]["parentID"]
                                                .as_str()
                                                .and_then(|parent| routes.get(parent))
                                                .cloned()
                                        {
                                            routes.entry(sid.clone()).or_insert(parent);
                                        }
                                        routes.get(&sid).cloned()
                                    };
                                    if let Some(tx) = tx {
                                        let _ = tx.send(ev);
                                    }
                                }
                            }
                            Ok(Ok(None)) => break,
                            Ok(Err(e)) => {
                                tracing::debug!("OpenCode SSE stream read error: {e}");
                                break;
                            }
                            Err(_) => {
                                // Only reconnect on silence when turns are actively listening.
                                if !self.routes.lock().await.is_empty() {
                                    tracing::warn!(
                                        "OpenCode SSE stream silent for {}s; reconnecting",
                                        SSE_SILENT_TIMEOUT.as_secs()
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            if self.child.lock().await.try_wait().ok().flatten().is_some() {
                let tail = {
                    let buf = crate::util::locked(&self.stderr_tail);
                    buf.iter().cloned().collect::<Vec<_>>().join("\n")
                };
                (self.log)("server", &json!({ "event": "exited", "stderr": tail }));
                for tx in self.routes.lock().await.values() {
                    let _ = tx.send(json!({ "type": "domovoi.server.exited" }));
                }
                return;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    pub async fn alive(&self) -> bool {
        self.child.lock().await.try_wait().ok().flatten().is_none()
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        self.call_at(method, path, &[], body).await
    }

    /// A request with query parameters, bounded by [`REQUEST_TIMEOUT`].
    async fn call_at(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, String> {
        let mut url =
            reqwest::Url::parse(&format!("{}{path}", self.base)).map_err(|e| e.to_string())?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        (self.log)(
            "http.req",
            &json!({ "method": method.as_str(), "path": path, "hasBody": body.is_some() }),
        );
        let mut req = self
            .http
            .request(method.clone(), url)
            .header("authorization", &self.auth)
            .timeout(REQUEST_TIMEOUT);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            (self.log)(
                "http.err",
                &json!({ "method": method.as_str(), "path": path, "status": status.as_u16(), "body": text.chars().take(300).collect::<String>() }),
            );
            let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| {
                v["message"]
                    .as_str()
                    .or(v["error"]["message"].as_str())
                    .map(str::to_owned)
            });
            return Err(format!(
                "OpenCode answered {status}: {}",
                msg.unwrap_or_else(|| text.chars().take(300).collect::<String>())
            ));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Form routes return no content. HTTP conflicts and missing forms mean
    /// the live request can already have settled in a different client.
    async fn deliver_form(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        message: Option<&str>,
    ) -> Result<bool, String> {
        let mut url =
            reqwest::Url::parse(&format!("{}{path}", self.base)).map_err(|e| e.to_string())?;
        if let Some(message) = message {
            url.query_pairs_mut().append_pair("message", message);
        }
        let mut req = self
            .http
            .request(method, url)
            .header("authorization", &self.auth)
            .timeout(REQUEST_TIMEOUT);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let status = req.send().await.map_err(|e| e.to_string())?.status();
        match status.as_u16() {
            404 | 409 => Ok(false),
            _ if status.is_success() => Ok(true),
            _ => Err(format!("OpenCode answered {status}.")),
        }
    }

    /// The models OpenCode can run now (its enabled, connected models) as
    /// provider models, and its default slug. Also caches model context limits
    /// and variant lists for turn execution.
    pub async fn models(&self) -> Result<(Vec<ServerProviderModel>, Option<String>), String> {
        let list = self.call(reqwest::Method::GET, "/api/model", None).await?;
        let default = self
            .call(reqwest::Method::GET, "/api/model/default", None)
            .await
            .ok()
            .and_then(|d| {
                Some(format!(
                    "{}/{}",
                    d["data"]["providerID"].as_str()?,
                    d["data"]["id"].as_str()?
                ))
            });
        // Provider names are optional decoration; bound their read so models never stall.
        let provider_names: HashMap<String, String> = tokio::time::timeout(
            PROVIDER_LIST_TIMEOUT,
            self.call(reqwest::Method::GET, "/api/provider", None),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .map(|page| {
            page["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    Some((p["id"].as_str()?.to_owned(), p["name"].as_str()?.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();

        let mut windows = HashMap::new();
        let mut variants_by_slug = HashMap::new();
        let models =
            list["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["enabled"] != false)
                .filter_map(|m| {
                    let provider_id = m["providerID"].as_str()?;
                    let model_id = m["id"].as_str()?;
                    let slug = format!("{provider_id}/{model_id}");
                    if let Some(ctx) = m["limit"]["context"].as_u64().filter(|c| *c > 0) {
                        windows.insert(slug.clone(), ctx);
                    }
                    let variant_ids: Vec<String> = m["variants"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| {
                            v["id"]
                                .as_str()
                                .map(str::trim)
                                .filter(|id| !id.is_empty())
                                .map(str::to_owned)
                        })
                        .collect();
                    let mut descriptors = Vec::new();
                    variants_by_slug.insert(slug.clone(), variant_ids.iter().cloned().collect());
                    if !variant_ids.is_empty() {
                        let mut choices =
                            vec![crate::providers::choice("default", "Default", None, true)];
                        choices.extend(variant_ids.iter().map(|id| {
                            crate::providers::choice(id, &variant_label(id), None, false)
                        }));
                        descriptors.push(crate::providers::select(
                            "variant",
                            "Effort",
                            choices,
                            Some("default".into()),
                        ));
                    }
                    let sub_provider = provider_names
                        .get(provider_id)
                        .cloned()
                        .or_else(|| Some(provider_id.to_owned()));
                    Some(ServerProviderModel {
                        name: m["name"].as_str().unwrap_or(&slug).to_owned(),
                        short_name: None,
                        sub_provider,
                        aliases: None,
                        badge: None,
                        is_custom: false,
                        is_default: (default.as_deref() == Some(slug.as_str())).then_some(true),
                        is_legacy: (m["status"] == "deprecated").then_some(true),
                        supports_text_generation: None,
                        capabilities: Some(ModelCapabilities {
                            option_descriptors: Some(descriptors),
                        }),
                        model_service: None,
                        slug,
                    })
                })
                .collect();

        *self.model_windows.lock().await = windows;
        *self.model_variants.lock().await = variants_by_slug;
        Ok((models, default))
    }

    async fn context_window_for(&self, slug: &str) -> Option<u64> {
        let cached = self.model_windows.lock().await.get(slug).copied();
        if cached.is_some() {
            return cached;
        }
        if self.model_windows.lock().await.is_empty() {
            let _ = self.models().await;
            return self.model_windows.lock().await.get(slug).copied();
        }
        None
    }

    async fn listed_variants_for(&self, slug: &str) -> Option<HashSet<String>> {
        let cached = self.model_variants.lock().await.get(slug).cloned();
        if cached.is_some() {
            return cached;
        }
        if self.model_variants.lock().await.is_empty() {
            let _ = self.models().await;
            return self.model_variants.lock().await.get(slug).cloned();
        }
        None
    }

    /// Slash commands registered on OpenCode for `directory` (`GET /api/command`).
    pub async fn commands(&self, directory: &str) -> Vec<ServerProviderSlashCommand> {
        let Ok(body) = self
            .call_at(
                reqwest::Method::GET,
                "/api/command",
                &located(directory),
                None,
            )
            .await
        else {
            return vec![];
        };
        body["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let name = c["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())?;
                Some(ServerProviderSlashCommand {
                    name: name.to_owned(),
                    description: c["description"]
                        .as_str()
                        .map(str::trim)
                        .filter(|d| !d.is_empty())
                        .map(str::to_owned),
                    input: None,
                })
            })
            .collect()
    }

    /// Skills registered on OpenCode for `directory` (`GET /api/skill`).
    pub async fn skills(&self, directory: &str) -> Vec<ServerProviderSkill> {
        let Ok(body) = self
            .call_at(
                reqwest::Method::GET,
                "/api/skill",
                &located(directory),
                None,
            )
            .await
        else {
            return vec![];
        };
        body["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let id = s["id"]
                    .as_str()
                    .or(s["name"].as_str())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())?;
                let display_name = s["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && *n != id)
                    .map(str::to_owned);
                let description = s["description"]
                    .as_str()
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .map(str::to_owned);
                let path = s["path"].as_str().unwrap_or_default().to_owned();
                Some(ServerProviderSkill {
                    name: id.to_owned(),
                    description,
                    path,
                    scope: Some("opencode".into()),
                    enabled: true,
                    display_name,
                    short_description: None,
                    user_invocation_only: None,
                    user_invocable: None,
                })
            })
            .collect()
    }

    /// Loads and caches agent path allow rules & plan edit globs for `directory`.
    async fn load_agents(&self, directory: &str) {
        if self.agent_rules.lock().await.contains_key(directory) {
            return;
        }
        let Ok(agents) = self.registered_agents(directory).await else {
            return;
        };
        if agents.is_empty() {
            return;
        }
        let mut by_agent = HashMap::new();
        let mut plan_globs = Vec::new();
        for agent in agents {
            let Some(id) = agent["id"].as_str() else {
                continue;
            };
            let perms = agent["permissions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            by_agent.insert(id.to_owned(), extract_agent_paths(perms));
            if id == "plan" {
                plan_globs = extract_plan_edit_patterns(perms);
            }
        }
        self.agent_rules
            .lock()
            .await
            .insert(directory.to_owned(), by_agent);
        if !plan_globs.is_empty() {
            self.plan_edit_patterns
                .lock()
                .await
                .insert(directory.to_owned(), plan_globs);
        }
    }

    async fn agent_paths_for(
        &self,
        directory: &str,
        runtime_mode: &str,
        interaction_mode: &str,
        agent: &str,
    ) -> Vec<Value> {
        if runtime_mode == "full-access" && interaction_mode != "plan" {
            return vec![];
        }
        self.load_agents(directory).await;
        let cache = self.agent_rules.lock().await;
        let Some(by_agent) = cache.get(directory) else {
            return vec![];
        };
        let mut out = Vec::new();
        // A custom primary agent cannot relax Domovoi's workspace approval policy.
        if matches!(agent, "build" | "plan")
            && let Some(r) = by_agent.get(agent)
        {
            out.extend(r.iter().cloned());
        }
        if interaction_mode == "plan"
            && agent != "plan"
            && let Some(r) = by_agent.get("plan")
        {
            out.extend(r.iter().cloned());
        }
        out
    }

    async fn plan_patterns_for(&self, directory: &str) -> Vec<String> {
        self.load_agents(directory).await;
        self.plan_edit_patterns
            .lock()
            .await
            .get(directory)
            .cloned()
            .unwrap_or_default()
    }

    /// Reads the workspace's usage limits for `instance` (in the location of
    /// `directory`). An OpenCode without the endpoint leaves them as they were.
    pub async fn read_usage_limits(&self, instance: &str, directory: &str) {
        let checked_at = Timestamp::from(crate::time_fmt::iso_now());
        let read = async {
            let mut url =
                reqwest::Url::parse(&format!("{}/api/experimental/usage/limits", self.base))
                    .map_err(|e| e.to_string())?;
            url.query_pairs_mut().extend_pairs(located(directory));
            let res = self
                .http
                .get(url)
                .header("authorization", &self.auth)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let html = res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .is_some_and(|v| v.trim() == "text/html");
            let status = res.status().as_u16();
            if matches!(status, 404 | 405) || (status == 200 && html) {
                return Ok(None);
            }
            if !res.status().is_success() {
                return Err(format!("OpenCode answered {status}"));
            }
            let body: Value = res.json().await.map_err(|e| e.to_string())?;
            let providers: Vec<String> = if needs_console_providers(&body) {
                self.call_at(
                    reqwest::Method::GET,
                    "/api/provider",
                    &located(directory),
                    None,
                )
                .await
                .ok()
                .map(|page| {
                    page["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|p| p["integrationID"] == "opencode" && p["id"] != "opencode-go")
                        .filter_map(|p| p["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
            } else {
                vec![]
            };
            usage_limits_from(&body, &providers, checked_at.clone())
                .map(Some)
                .ok_or_else(|| "an answer of another shape".to_owned())
        };
        match tokio::time::timeout(Duration::from_secs(5), read).await {
            Ok(Ok(Some(limits))) => crate::usage_limits::set(instance, limits),
            Ok(Ok(None)) => {}
            failed => {
                tracing::info!(?failed, "could not read OpenCode's usage limits");
                crate::usage_limits::set(
                    instance,
                    unavailable(
                        &checked_at,
                        ServerProviderUsageUnavailableReason::ProbeFailed,
                        Some("OpenCode could not read workspace usage."),
                    ),
                );
            }
        }
    }

    /// Stops the server: SIGTERM lets the watchdog stop `opencode serve`.
    pub async fn kill(&self) {
        let mut child = self.child.lock().await;
        #[cfg(unix)]
        if let Some(pid) = child.id() {
            // SAFETY: signalling a child process this server started.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            if tokio::time::timeout(Duration::from_secs(3), child.wait())
                .await
                .is_ok()
            {
                return;
            }
        }
        #[cfg(windows)]
        if self.interruptible
            && let Some(pid) = child.id()
            && crate::process::interrupt(pid)
            && tokio::time::timeout(Duration::from_secs(3), child.wait())
                .await
                .is_ok()
        {
            self.tree.kill();
            return;
        }
        let _ = self.interruptible;
        self.tree.kill();
        let _ = child.kill().await;
    }

    /// Updates a live OpenCode session's agent and permission rules when the
    /// thread's interaction or runtime mode changes (`Host::runtime_mode_changed`).
    pub async fn set_session_mode(
        &self,
        session: &str,
        cwd: &str,
        thread_id: &str,
        interaction_mode: &str,
        runtime_mode: &str,
        selection: &ModelSelection,
    ) {
        let desired_agent = match self.desired_agent(cwd, interaction_mode, selection).await {
            Ok(agent) => agent,
            Err(error) => {
                tracing::warn!(%session, "could not select OpenCode agent: {error}");
                return;
            }
        };
        if let Err(error) = self.switch_agent(session, desired_agent).await {
            tracing::warn!(%session, agent = desired_agent, "could not switch OpenCode session agent: {error}");
            return;
        }
        let paths = self
            .agent_paths_for(cwd, runtime_mode, interaction_mode, desired_agent)
            .await;
        let grants = self
            .grants
            .lock()
            .await
            .get(session)
            .cloned()
            .unwrap_or_default();
        let mcp = self
            .mcp
            .lock()
            .await
            .contains_key(thread_id)
            .then(|| mcp_server_name(thread_id));
        let perms = rules(
            runtime_mode,
            interaction_mode,
            &paths,
            &grants,
            mcp.as_deref(),
            &self.given_to(thread_id).await,
        );
        if let Err(e) = self
            .call(
                reqwest::Method::PATCH,
                &format!("/api/session/{session}"),
                Some(json!({ "permissions": perms })),
            )
            .await
        {
            tracing::warn!(%session, "could not update OpenCode session permissions: {e}");
        }
    }

    /// Adds the thread's MCP server to the location of `directory` (again
    /// each turn: OpenCode drops runtime servers of a location it evicts, and
    /// keeps the connection of an unchanged one). Its name, once OpenCode took
    /// it; `None` with the tools off or refused.
    async fn add_mcp(&self, thread_id: &str, directory: &str) -> Option<String> {
        let (url, token) = crate::mcp::session_for(thread_id)?;
        let name = mcp_server_name(thread_id);
        let path = format!("/api/experimental/mcp/{name}");
        let before = self.mcp.lock().await.get(thread_id).cloned();
        if let Some(old) = before.as_deref().filter(|old| *old != directory) {
            if let Err(e) = self
                .call_at(reqwest::Method::DELETE, &path, &located(old), None)
                .await
            {
                tracing::info!(%thread_id, "could not take the MCP server out of OpenCode's old location: {e}");
            }
            self.mcp.lock().await.remove(thread_id);
        }
        let config = json!({ "config": { "type": "remote", "url": url, "headers": { "Authorization": format!("Bearer {token}") }, "oauth": false } });
        match self
            .call_at(
                reqwest::Method::PUT,
                &path,
                &located(directory),
                Some(config),
            )
            .await
        {
            Ok(_) => {
                let fresh = self
                    .mcp
                    .lock()
                    .await
                    .insert(thread_id.to_owned(), directory.to_owned())
                    .is_none();
                if fresh {
                    tokio::time::sleep(MCP_TOOL_SETTLE).await;
                }
                Some(name)
            }
            Err(e) => {
                tracing::warn!(%thread_id, "could not add Domovoi's MCP server to OpenCode: {e}");
                self.mcp.lock().await.remove(thread_id);
                None
            }
        }
    }

    async fn given_to(&self, thread_id: &str) -> Given {
        self.given
            .lock()
            .await
            .get(thread_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Adds the user's servers to the location of the thread's folder (again
    /// each turn, as [`Self::add_mcp`]) and takes out those no thread has
    /// there any more. What OpenCode refused.
    async fn give_tools(&self, input: &TurnInput) -> Vec<String> {
        let before = self.given_to(&input.thread_id).await;
        let mut given = Given {
            directory: input.cwd.clone(),
            servers: vec![],
            disabled_skills: input.tools.disabled_skills.clone(),
        };
        let mut problems = vec![];
        for server in &input.tools.servers {
            let (name, config) = crate::agent_tools::agents::opencode(server);
            let path = format!("/api/experimental/mcp/{name}");
            let body = json!({ "config": config });
            match self
                .call_at(
                    reqwest::Method::PUT,
                    &path,
                    &located(&input.cwd),
                    Some(body),
                )
                .await
            {
                Ok(_) => given.servers.push(name),
                Err(e) => {
                    tracing::warn!(server = %server.name, "OpenCode refused an MCP server: {}", crate::agent_tools::masked(e));
                    problems.push(format!(
                        "The MCP server {} was left out: OpenCode refused it.",
                        server.name
                    ));
                }
            }
        }
        let moved = before.directory != given.directory;
        let fresh = given
            .servers
            .iter()
            .any(|name| moved || !before.servers.contains(name));
        let gone: Vec<String> = {
            let mut all = self.given.lock().await;
            all.insert(input.thread_id.clone(), given);
            before
                .servers
                .into_iter()
                .filter(|name| {
                    !all.values().any(|other| {
                        other.directory == before.directory && other.servers.contains(name)
                    })
                })
                .collect()
        };
        for name in gone {
            let path = format!("/api/experimental/mcp/{name}");
            if let Err(e) = self
                .call_at(
                    reqwest::Method::DELETE,
                    &path,
                    &located(&before.directory),
                    None,
                )
                .await
            {
                tracing::info!(%name, "could not take an MCP server out of OpenCode: {e}");
            }
        }
        if fresh {
            tokio::time::sleep(MCP_TOOL_SETTLE).await;
        }
        problems
    }

    /// The session's `domovoi` instruction entry: `text`, or none.
    async fn instruct(&self, session: &str, text: Option<String>) {
        let held = self.instructed.lock().await.get(session).cloned();
        if held == text {
            return;
        }
        if held.is_none() {
            // The first word to this session: an entry under the old key goes.
            let old = format!(
                "/api/experimental/session/{session}/instructions/entries/{OLD_INSTRUCTIONS_KEY}"
            );
            let _ = self.call(reqwest::Method::DELETE, &old, None).await;
        }
        let path =
            format!("/api/experimental/session/{session}/instructions/entries/{INSTRUCTIONS_KEY}");
        let sent = match &text {
            Some(text) => {
                self.call(reqwest::Method::PUT, &path, Some(json!({ "value": text })))
                    .await
            }
            None => self.call(reqwest::Method::DELETE, &path, None).await,
        };
        match sent {
            Ok(_) => {
                let mut instructed = self.instructed.lock().await;
                match text {
                    Some(text) => instructed.insert(session.to_owned(), text),
                    None => instructed.remove(session),
                };
            }
            Err(e) => {
                tracing::warn!(%session, "could not set the OpenCode session's instructions: {e}")
            }
        }
    }

    /// Switches `session` to `desired_agent` when it differs from the tracked agent.
    async fn switch_agent(&self, session: &str, desired_agent: &str) -> Result<(), String> {
        if self
            .agents
            .lock()
            .await
            .get(session)
            .is_some_and(|agent| agent == desired_agent)
        {
            return Ok(());
        }
        self.call(
            reqwest::Method::POST,
            &format!("/api/session/{session}/agent"),
            Some(json!({ "agent": desired_agent })),
        )
        .await?;
        self.agents
            .lock()
            .await
            .insert(session.to_owned(), desired_agent.to_owned());
        Ok(())
    }

    /// The session a turn runs in: the thread's, a fork of the source's for a
    /// forked thread's first turn, or a new one.
    async fn open_session(
        &self,
        turn: &Turn,
        input: &TurnInput,
        mcp: Option<&str>,
    ) -> Result<String, String> {
        let desired_agent = self
            .desired_agent(&input.cwd, &input.interaction_mode, &input.model_selection)
            .await?;
        let listed = self.listed_variants_for(&input.model_selection.model).await;
        let model = model_ref(&input.model_selection, listed.as_ref());
        let model = model.as_ref();
        let agent_paths = self
            .agent_paths_for(
                &input.cwd,
                &input.runtime_mode,
                &input.interaction_mode,
                desired_agent,
            )
            .await;

        let configure_existing = |id: String, perms: Value| async move {
            // Switch agent BEFORE writing permissions so plan path rules align.
            self.switch_agent(&id, desired_agent).await?;
            let mut patch = json!({ "permissions": perms });
            if let Some(title) = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                patch["title"] = Value::String(title.to_owned());
            }
            let patched = self
                .call(
                    reqwest::Method::PATCH,
                    &format!("/api/session/{id}"),
                    Some(patch),
                )
                .await?;
            if let Some(dir) = patched["data"]["location"]["directory"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            {
                crate::workspace_identity::observe_in_background(
                    &input.thread_id,
                    dir,
                    crate::workspace_identity::Signal::ProviderSessionDir,
                    false,
                );
            }
            if let Some(m) = model
                && let Err(e) = self
                    .call(
                        reqwest::Method::POST,
                        &format!("/api/session/{id}/model"),
                        Some(json!({ "model": m })),
                    )
                    .await
            {
                tracing::warn!(session = %id, "could not switch OpenCode model: {e}");
            }
            Ok::<_, String>(id)
        };

        let given = self.given_to(&input.thread_id).await;
        if let Some(id) = turn.native_thread_id() {
            let grants = self
                .grants
                .lock()
                .await
                .get(&id)
                .cloned()
                .unwrap_or_default();
            let perms = rules(
                &input.runtime_mode,
                &input.interaction_mode,
                &agent_paths,
                &grants,
                mcp,
                &given,
            );
            match configure_existing(id, perms).await {
                Err(error)
                    if !input.imported_opencode && error.starts_with("OpenCode answered 404 ") => {}
                result => return result,
            }
        }
        if input.imported_opencode {
            return Err("The original OpenCode session is unavailable.".to_owned());
        }
        let perms = rules(
            &input.runtime_mode,
            &input.interaction_mode,
            &agent_paths,
            &[],
            mcp,
            &given,
        );
        if let Some((source, _)) = &input.fork {
            // A copy of the source's history before its next turn after the fork point.
            let body = match &input.fork_before {
                Some(before) => json!({ "before": before }),
                None => json!({}),
            };
            let forked = self
                .call(
                    reqwest::Method::POST,
                    &format!("/api/session/{source}/fork"),
                    Some(body),
                )
                .await
                .map_err(|e| format!("Could not fork the OpenCode session: {e}"))?;
            let id = forked["data"]["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("Could not fork the OpenCode session: it named no session.")?
                .to_owned();
            // A fork stays in its source's folder: move it to this thread's.
            if forked["data"]["location"]["directory"].as_str() != Some(input.cwd.as_str()) {
                self.call(
                    reqwest::Method::POST,
                    &format!("/api/session/{id}/move"),
                    Some(json!({ "directory": input.cwd })),
                )
                .await
                .map_err(|e| format!("Could not move the forked session: {e}"))?;
            }
            self.switch_agent(&id, desired_agent).await?;
            self.call(
                reqwest::Method::PATCH,
                &format!("/api/session/{id}"),
                Some(json!({ "permissions": perms })),
            )
            .await
            .map_err(|e| format!("Could not set the forked session's permissions: {e}"))?;
            if let Some(m) = model
                && let Err(e) = self
                    .call(
                        reqwest::Method::POST,
                        &format!("/api/session/{id}/model"),
                        Some(json!({ "model": m })),
                    )
                    .await
            {
                tracing::warn!(session = %id, "could not switch forked OpenCode model: {e}");
            }
            return Ok(id);
        }
        let mut body = json!({ "location": { "directory": input.cwd }, "permissions": perms, "agent": desired_agent });
        if let Some(m) = model {
            body["model"] = m.clone();
        }
        if let Some(title) = input
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            body["title"] = Value::String(title.to_owned());
        }
        let r = self
            .call(reqwest::Method::POST, "/api/session", Some(body))
            .await
            .map_err(|e| format!("Could not start an OpenCode session: {e}"))?;
        let id = r["data"]["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                "Could not start an OpenCode session: it named no session.".to_owned()
            })?;
        self.agents
            .lock()
            .await
            .insert(id.clone(), desired_agent.to_owned());
        Ok(id)
    }

    /// Rolls the session back to before message `before` (t3code
    /// `rollBackTo`): history only, files are the checkpoint's. A revert that
    /// fails half way is cleared, or the next prompt would commit it.
    pub async fn rollback(&self, session: &str, before: &str) -> Result<(), String> {
        let staged = self
            .call(
                reqwest::Method::POST,
                &format!("/api/session/{session}/revert/stage"),
                Some(json!({ "messageID": before, "files": false })),
            )
            .await;
        let committed = match staged {
            Ok(_) => {
                self.call(
                    reqwest::Method::POST,
                    &format!("/api/session/{session}/revert/commit"),
                    None,
                )
                .await
            }
            Err(e) => Err(e),
        };
        if let Err(e) = committed {
            let _ = self
                .call(
                    reqwest::Method::DELETE,
                    &format!("/api/session/{session}/revert"),
                    None,
                )
                .await;
            return Err(format!("Could not roll back the OpenCode session: {e}"));
        }
        Ok(())
    }

    /// One-shot text generation over a temporary OpenCode session (used by `text_gen.rs`).
    /// Avoids spawning a cold `opencode run` subprocess and honors model variants.
    pub async fn generate_text(
        &self,
        cwd: &str,
        model: &ModelSelection,
        prompt: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let listed = self.listed_variants_for(&model.model).await;
        let model_val = model_ref(model, listed.as_ref()).ok_or_else(|| {
            format!(
                "OpenCode model '{}' must use 'provider/model' format.",
                model.model
            )
        })?;
        let permissions = json!([{ "action": "*", "resource": "*", "effect": "deny" }]);
        let created = self
            .call(reqwest::Method::POST, "/api/session", Some(json!({ "title": "Domovoi text generation", "location": { "directory": cwd }, "model": model_val, "permissions": permissions })))
            .await
            .map_err(|e| format!("Could not start OpenCode text generation session: {e}"))?;
        let session = created["data"]["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("OpenCode created no session for text generation.")?
            .to_owned();
        #[expect(
            clippy::disallowed_methods,
            reason = "bounded temporary session event stream"
        )]
        let (tx, mut events) = mpsc::unbounded_channel();
        let mine = tx.clone();
        self.routes.lock().await.insert(session.clone(), tx);

        let result = tokio::time::timeout(timeout, async {
            self.call(reqwest::Method::POST, &format!("/api/session/{session}/prompt"), Some(json!({ "text": prompt }))).await?;
            let mut texts: Vec<(String, String)> = Vec::new();
            while let Some(ev) = events.recv().await {
                let ty = ev["type"].as_str().unwrap_or_default();
                let d = &ev["data"];
                match ty {
                    "domovoi.server.exited" => return Err("The OpenCode server exited.".to_owned()),
                    "permission.asked" => {
                        if let Some(pid) = d["id"].as_str() {
                            let _ = self.call(reqwest::Method::POST, &format!("/api/session/{session}/permission/{pid}/reply"), Some(json!({ "decision": "reject", "message": "Tools are not available while generating text." }))).await;
                        }
                    }
                    "session.text.ended" => {
                        let key = format!("{}:{}", d["assistantMessageID"].as_str().unwrap_or(""), d["ordinal"].as_u64().unwrap_or(0));
                        let text = d["text"].as_str().unwrap_or_default().to_owned();
                        if let Some(slot) = texts.iter_mut().find(|(k, _)| *k == key) {
                            slot.1 = text;
                        } else {
                            texts.push((key, text));
                        }
                    }
                    "session.execution.succeeded" => {
                        let combined = texts.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join("\n").trim().to_owned();
                        return if combined.is_empty() { Err("OpenCode returned empty output.".to_owned()) } else { Ok(combined) };
                    }
                    "session.execution.interrupted" => return Err("OpenCode stopped the generation.".to_owned()),
                    "session.execution.failed" => return Err(readable_error(&d["error"])),
                    _ => {}
                }
            }
            Err("The OpenCode event stream was lost.".to_owned())
        })
        .await;

        self.routes
            .lock()
            .await
            .retain(|_, tx| !tx.same_channel(&mine));
        if result.is_err() {
            let _ = self
                .call(
                    reqwest::Method::POST,
                    &format!("/api/session/{session}/interrupt"),
                    None,
                )
                .await;
        }
        let _ = self
            .call(
                reqwest::Method::DELETE,
                &format!("/api/session/{session}"),
                None,
            )
            .await;
        match result {
            Ok(inner) => inner,
            Err(_) => Err(format!(
                "OpenCode did not finish generating within {} seconds.",
                timeout.as_secs()
            )),
        }
    }

    /// Runs one turn to completion, recording it on `turn`.
    pub async fn run_turn(
        &self,
        mut turn: Turn,
        input: TurnInput,
        mut controls: mpsc::UnboundedReceiver<Control>,
    ) -> Turn {
        if input.text.trim() == "/compact" {
            if input.images.is_empty() && input.files.is_empty() {
                return self.compact_turn(turn, &input, controls).await;
            }
            turn.complete(TurnEnd::Failed, Some("Send /compact without attachments."));
            return turn;
        }
        let slug = input.model_selection.model.clone();
        if input.imported_opencode {
            let checked = match turn.native_thread_id() {
                Some(id) => self.check_session(&id, &input.cwd, false).await.map(|_| ()),
                None => Err("The original OpenCode session is unavailable.".into()),
            };
            if let Err(error) = checked {
                turn.complete(TurnEnd::Failed, Some(&error));
                return turn;
            }
        }
        turn.session(ProviderSessionStatus::Ready, &input.cwd, &slug, None);
        let mcp = self.add_mcp(&input.thread_id, &input.cwd).await;
        let refused = self.give_tools(&input).await;
        turn.notices("agent-servers", refused);
        let session = match self.open_session(&turn, &input, mcp.as_deref()).await {
            Ok(session) => session,
            Err(e) => {
                turn.complete(TurnEnd::Failed, Some(&e));
                return turn;
            }
        };
        // What Domovoi's tools are for, while the session has them.
        self.instruct(
            &session,
            crate::agent_instructions::for_thread(&input.thread_id, mcp.is_some()),
        )
        .await;
        #[expect(
            clippy::disallowed_methods,
            reason = "filled by the event pump every session shares: one slow turn must not hold up the others"
        )]
        let (tx, mut events) = mpsc::unbounded_channel();
        let mine = tx.clone();
        self.routes.lock().await.insert(session.clone(), tx);
        turn.thread_status(ProviderThreadStatus::Active, Some(&session));

        let files = prompt_files(&input.images);
        let mut skills = Vec::new();
        if input.text.contains('$') {
            let known: HashSet<_> = self
                .skills(&input.cwd)
                .await
                .into_iter()
                .map(|skill| skill.name)
                .collect();
            skills = extract_skill_mentions(&input.text, &known)
                .into_iter()
                .map(|id| json!({ "id": id }))
                .collect();
        }
        let attempt = turn.run.active_attempt_id.as_ref().map_or_else(
            || turn.run.id.as_str().to_owned(),
            |a| a.as_str().to_owned(),
        );
        let submitted_prompt_id = prompt_id(&session, &attempt);

        // Route registered OpenCode slash commands through `/api/session/{id}/command`.
        let slash = parse_slash_command(&input.text);
        let used_command = if let Some((cmd_name, cmd_args)) = slash {
            let known_cmds = self.commands(&input.cwd).await;
            if known_cmds.iter().any(|c| c.name == cmd_name) {
                let mut body = json!({ "name": cmd_name, "text": cmd_args });
                if !files.is_empty() {
                    body["files"] = Value::Array(files.clone());
                }
                if !skills.is_empty() {
                    body["skills"] = Value::Array(skills.clone());
                }
                if let Err(e) = self
                    .call(
                        reqwest::Method::POST,
                        &format!("/api/session/{session}/command"),
                        Some(body),
                    )
                    .await
                {
                    self.routes
                        .lock()
                        .await
                        .retain(|_, tx| !tx.same_channel(&mine));
                    turn.complete(
                        TurnEnd::Failed,
                        Some(&format!("OpenCode refused the command: {e}")),
                    );
                    return turn;
                }
                true
            } else {
                false
            }
        } else {
            false
        };

        if !used_command {
            let text = if input.text.trim_start().starts_with('/') {
                input.text.clone()
            } else {
                let mut instructions = crate::agent_instructions::question_guidance(
                    "question",
                    Some(&input.interaction_mode),
                );
                if input.interaction_mode == "plan" {
                    instructions.push('\n');
                    instructions.push_str(PLAN_INSTRUCTIONS);
                }
                format!(
                    "<domovoi_instructions>\n{instructions}\n</domovoi_instructions>\n\n<user_request>\n{}\n</user_request>",
                    input.text
                )
            };
            let mut prompt = json!({ "id": submitted_prompt_id, "text": text });
            if !files.is_empty() {
                prompt["files"] = Value::Array(files);
            }
            if !skills.is_empty() {
                prompt["skills"] = Value::Array(skills);
            }
            if let Err(e) = self
                .call(
                    reqwest::Method::POST,
                    &format!("/api/session/{session}/prompt"),
                    Some(prompt),
                )
                .await
            {
                self.routes
                    .lock()
                    .await
                    .retain(|_, tx| !tx.same_channel(&mine));
                let msg = if !input.imported_opencode && e.starts_with("OpenCode answered 404 ") {
                    turn.clear_native_thread();
                    "The OpenCode session no longer exists. Send the message again to continue in a new session.".to_owned()
                } else {
                    format!("OpenCode refused the message: {e}")
                };
                turn.complete(TurnEnd::Failed, Some(&msg));
                return turn;
            }
        }
        turn.turn_started(&submitted_prompt_id);

        let plan_patterns = if input.interaction_mode == "plan" {
            self.plan_patterns_for(&input.cwd).await
        } else {
            vec![]
        };
        let mut live = Live::new(
            self,
            session,
            submitted_prompt_id,
            input.interaction_mode.clone(),
            input.cwd.clone(),
            slug,
            plan_patterns,
        );
        live.native_command = used_command;
        live.preserve_native = input.imported_opencode;
        let mut shell_tick = tokio::time::interval(SHELL_POLL_INTERVAL);
        shell_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let end = loop {
            let wake = live.wake_by;
            let has_shells = !live.shells.is_empty();
            tokio::select! {
                Some(c) = controls.recv() => {
                    if let Some(end) = live.control(&mut turn, c).await {
                        break end;
                    }
                }
                Some(ev) = events.recv() => {
                    if let Some(end) = live.event(&mut turn, ev).await {
                        break end;
                    }
                }
                _ = shell_tick.tick(), if has_shells => {
                    if let Some(end) = live.poll_shells(&mut turn).await {
                        break end;
                    }
                }
                // Background work all reported, and OpenCode did not wake the session with it.
                () = async { if let Some(at) = wake { tokio::time::sleep_until(at).await } }, if wake.is_some() => break (TurnEnd::Completed, None),
                else => break (TurnEnd::Failed, Some("The OpenCode turn lost its events.".to_owned())),
            }
        };
        self.routes
            .lock()
            .await
            .retain(|_, tx| !tx.same_channel(&mine));
        let (end, error) = end;
        if end == TurnEnd::Completed {
            live.finalize_plan(&mut turn).await;
        }
        live.subs.end(&turn, end == TurnEnd::Completed);
        turn.background_tasks(vec![]);
        for request in live.forms.keys() {
            turn.cancel_request(request);
        }
        if live.limited {
            self.read_usage_limits(&turn.instance, &input.cwd).await;
            let reset = live
                .usage_reset_at
                .or_else(|| crate::usage_limits::exhausted_reset_at(&turn.instance));
            turn.usage_limited(reset);
        }
        turn.complete(end, error.as_deref());
        turn
    }
}

/// An asked permission: who asked, what for, and saveable patterns.
struct Asked {
    session: String,
    id: String,
    action: String,
    resources: Vec<String>,
    save: Vec<String>,
}

/// A `subagent` tool call of the turn's session.
#[derive(Default)]
struct Call {
    /// Its subagent's native id, once the call says what it asks.
    native: Option<String>,
    description: Option<String>,
}

/// A background shell command launched by OpenCode (`metadata.shellID` without exit).
struct BgShell {
    tool_id: String,
    command: String,
    output: String,
    cursor: u64,
    /// The turn stays open for it.
    awaited: bool,
}

/// A running turn's state.
struct Live<'a> {
    server: &'a OpenCodeServer,
    session: String,
    prompt_id: String,
    native_command: bool,
    preserve_native: bool,
    interaction_mode: String,
    cwd: String,
    active_model: String,
    plan_patterns: Vec<String>,
    plan_key: String,
    plan_captured: bool,
    plan_file: Option<PathBuf>,
    last_assistant_text: Option<String>,
    asked_user_input: bool,
    texts: HashMap<String, String>,
    tools: HashMap<String, (String, Value)>,
    /// Tool calls that are not items (the `question` tool: its form is the request).
    hidden: HashSet<String>,
    /// Domovoi request id -> the OpenCode permission.
    asked: HashMap<String, Asked>,
    forms: HashMap<String, Form>,
    seen_forms: HashSet<String>,
    subs: Subagents,
    /// `subagent` tool calls by tool id.
    calls: HashMap<String, Call>,
    /// Child sessions (and theirs) by session: the subagent they work for.
    children: HashMap<String, String>,
    /// Every session's parent, as OpenCode announced them.
    parents: HashMap<String, String>,
    /// Child session events from before their subagent call named them.
    strays: HashMap<String, Vec<Value>>,
    /// Subagents in the background: the turn waits for their reports.
    background: HashSet<String>,
    /// Background subagent descriptions for `PendingBackgroundTask`.
    background_desc: HashMap<String, String>,
    /// Background shells launched during the turn (`shellID -> BgShell`).
    shells: HashMap<String, BgShell>,
    /// Subagents the user stopped.
    stopped: HashSet<String>,
    /// The session's execution ended with background subagents or shells owed.
    idle: bool,
    wake_by: Option<tokio::time::Instant>,
    /// Last reported total context tokens (for compaction `before_token_count`).
    last_used_tokens: Option<u64>,
    compaction_id: Option<String>,
    compaction_seq: u64,
    /// A usage limit stopped the turn.
    limited: bool,
    usage_reset_at: Option<Timestamp>,
}

type End = (TurnEnd, Option<String>);

impl<'a> Live<'a> {
    fn new(
        server: &'a OpenCodeServer,
        session: String,
        prompt_id: String,
        interaction_mode: String,
        cwd: String,
        active_model: String,
        plan_patterns: Vec<String>,
    ) -> Self {
        let plan_key = format!("opencode-plan:{prompt_id}");
        Live {
            server,
            session,
            prompt_id,
            native_command: false,
            preserve_native: false,
            interaction_mode,
            cwd,
            active_model,
            plan_patterns,
            plan_key,
            plan_captured: false,
            plan_file: None,
            last_assistant_text: None,
            asked_user_input: false,
            texts: HashMap::new(),
            tools: HashMap::new(),
            hidden: HashSet::new(),
            asked: HashMap::new(),
            forms: HashMap::new(),
            seen_forms: HashSet::new(),
            subs: Subagents::default(),
            calls: HashMap::new(),
            children: HashMap::new(),
            parents: HashMap::new(),
            strays: HashMap::new(),
            background: HashSet::new(),
            background_desc: HashMap::new(),
            shells: HashMap::new(),
            stopped: HashSet::new(),
            idle: false,
            wake_by: None,
            last_used_tokens: None,
            compaction_id: None,
            compaction_seq: 0,
            limited: false,
            usage_reset_at: None,
        }
    }

    async fn post(&self, path: &str, body: Option<Value>) -> Result<Value, String> {
        self.server.call(reqwest::Method::POST, path, body).await
    }

    fn publish_background_tasks(&self, turn: &mut Turn) {
        let mut tasks = Vec::new();
        for native in &self.background {
            tasks.push(PendingBackgroundTask {
                command: None,
                item_id: None,
                source_thread_id: None,
                task_id: native.clone(),
                description: self.background_desc.get(native).cloned(),
                parent_task_id: None,
                native_item_id: Some(native.clone()),
                awaited: Some(true),
                kind: Some(BackgroundTaskKind::Subagent),
                provider_instance_id: Some(ProviderInstanceId::from(turn.instance.as_str())),
                child_thread_id: self.subs.child_of(native).map(ThreadId::from),
            });
        }
        for (shell_id, shell) in &self.shells {
            tasks.push(PendingBackgroundTask {
                command: Some(shell.command.clone()),
                item_id: None,
                source_thread_id: None,
                task_id: shell_id.clone(),
                description: Some(shell.command.clone()),
                parent_task_id: None,
                native_item_id: Some(shell.tool_id.clone()),
                awaited: Some(shell.awaited),
                kind: Some(BackgroundTaskKind::Command),
                provider_instance_id: None,
                child_thread_id: None,
            });
        }
        turn.background_tasks(tasks);
    }

    fn has_background(&self) -> bool {
        !self.background.is_empty() || self.shells.values().any(|shell| shell.awaited)
    }

    fn arm_wake_if_ready(&mut self) {
        if self.idle && !self.has_background() {
            self.wake_by = Some(tokio::time::Instant::now() + WAKE_GRACE);
        }
    }

    /// Polls running background shells for incremental output and detects shells
    /// that exited without delivering an inbox event.
    async fn poll_shells(&mut self, turn: &mut Turn) -> Option<End> {
        let ids: Vec<String> = self.shells.keys().cloned().collect();
        let mut finished = Vec::new();
        for shell_id in ids {
            let (cursor, tool_id, command) = match self.shells.get(&shell_id) {
                Some(s) => (s.cursor, s.tool_id.clone(), s.command.clone()),
                None => continue,
            };
            let cursor_str = cursor.to_string();
            let query = [
                ("location[directory]", self.cwd.as_str()),
                ("cursor", cursor_str.as_str()),
                ("limit", "65536"),
            ];
            if let Ok(resp) = self
                .server
                .call_at(
                    reqwest::Method::GET,
                    &format!("/api/shell/{shell_id}/output"),
                    &query,
                    None,
                )
                .await
            {
                let data = &resp["data"];
                let chunk = data["output"]
                    .as_str()
                    .or(resp["output"].as_str())
                    .unwrap_or_default();
                let next_cursor = data["cursor"]
                    .as_u64()
                    .or(resp["cursor"].as_u64())
                    .unwrap_or(cursor);
                if let Some(shell) = self.shells.get_mut(&shell_id) {
                    if !chunk.is_empty() {
                        shell.output.push_str(chunk);
                        if shell.output.len() > 64 * 1024 {
                            let trim = shell.output.len() - 64 * 1024;
                            let cut = shell.output.ceil_char_boundary(trim);
                            shell.output.drain(..cut);
                        }
                        let len = shell.output.len();
                        let work = Work::Command {
                            input: command.clone(),
                            output: Some(shell.output.clone()),
                            exit_code: None,
                        };
                        turn.item_streaming(&tool_id, work, len);
                    }
                    if next_cursor > shell.cursor {
                        shell.cursor = next_cursor;
                    }
                }
            }
            if self.idle
                && let Ok(info) = self
                    .server
                    .call_at(
                        reqwest::Method::GET,
                        &format!("/api/shell/{shell_id}"),
                        &located(&self.cwd),
                        None,
                    )
                    .await
            {
                let status = info["data"]["status"].as_str().or(info["status"].as_str());
                if matches!(status, Some("exited" | "timeout" | "killed")) {
                    let exit = info["data"]["exit"].as_i64().or(info["exit"].as_i64());
                    finished.push((shell_id, status.unwrap_or("exited").to_owned(), exit));
                }
            }
        }
        for (shell_id, status, exit) in finished {
            self.finish_shell(turn, &shell_id, &status, exit, None);
        }
        None
    }

    fn finish_shell(
        &mut self,
        turn: &mut Turn,
        shell_id: &str,
        state: &str,
        exit: Option<i64>,
        fallback_output: Option<&str>,
    ) {
        let Some(shell) = self.shells.remove(shell_id) else {
            return;
        };
        let output = if !shell.output.is_empty() {
            shell.output
        } else {
            fallback_output.unwrap_or_default().to_owned()
        };
        let status = match state {
            "killed" | "cancelled" => TurnItemStatus::Interrupted,
            "error" | "timeout" => TurnItemStatus::Failed,
            _ if exit.is_some_and(|c| c != 0) => TurnItemStatus::Failed,
            _ => TurnItemStatus::Completed,
        };
        let failed = matches!(status, TurnItemStatus::Failed);
        let code = exit.unwrap_or(i64::from(failed));
        turn.item(
            &shell.tool_id,
            Work::Command {
                input: shell.command,
                output: Some(output),
                exit_code: Some(code),
            },
            status,
        );
        self.publish_background_tasks(turn);
        self.arm_wake_if_ready();
    }

    /// Reconciles turn state after an SSE stream reconnect.
    async fn reconcile_after_reconnect(&mut self, turn: &mut Turn) -> Option<End> {
        let Ok(active) = self
            .server
            .call(reqwest::Method::GET, "/api/session/active", None)
            .await
        else {
            return None;
        };
        let still_running = active.get(&self.session).is_some()
            || active["data"].get(&self.session).is_some()
            || active["data"].as_array().is_some_and(|arr| {
                arr.iter()
                    .any(|s| s["id"] == self.session || s["sessionID"] == self.session)
            });
        if still_running {
            return None;
        }
        if self.has_background() {
            self.idle = true;
            return None;
        }
        let page = self
            .server
            .call_at(
                reqwest::Method::GET,
                &format!("/api/session/{}/message", self.session),
                &[("order", "desc"), ("limit", "50")],
                None,
            )
            .await;
        let page = match page {
            Ok(page) => page,
            Err(error) if error.starts_with("OpenCode answered 404 ") => {
                if !self.preserve_native {
                    turn.clear_native_thread();
                }
                return Some((
                    TurnEnd::Failed,
                    Some("The OpenCode session was removed during the turn.".into()),
                ));
            }
            Err(_) => return None,
        };
        let messages = page["data"].as_array()?;
        let start = messages
            .iter()
            .position(|message| message["id"] == self.prompt_id)?;
        let recent = &messages[..start];
        let last = recent.iter().find(|message| message["type"] == "assistant");
        if let Some(message) = last
            && message["error"].is_object()
            && message["finish"] == "error"
        {
            self.limited = is_usage_limit(&message["error"]);
            return Some((TurnEnd::Failed, Some(readable_error(&message["error"]))));
        }
        for message in recent
            .iter()
            .rev()
            .filter(|message| message["type"] == "assistant")
        {
            if let (Some(id), Some(parts)) = (message["id"].as_str(), message["content"].as_array())
            {
                for (ordinal, part) in parts.iter().enumerate() {
                    if part["type"] == "text"
                        && let Some(text) = part["text"].as_str().filter(|text| !text.is_empty())
                    {
                        self.handle_text_ended(turn, &format!("{id}:text:{ordinal}"), text);
                    }
                }
            }
        }
        Some((TurnEnd::Completed, None))
    }

    /// Finalizes any captured plan-file or Tier 3 fallback plan before completing the turn.
    async fn finalize_plan(&mut self, turn: &mut Turn) {
        if self.interaction_mode != "plan" || self.plan_captured {
            return;
        }
        if let Some(path) = self.plan_file.clone()
            && let Some(markdown) = read_plan_file(&path, &self.plan_patterns).await
        {
            turn.plan(&self.plan_key, Plan::Proposed { markdown }, true);
            self.plan_captured = true;
            return;
        }
        if !self.asked_user_input
            && let Some(text) = self.last_assistant_text.as_deref()
            && looks_like_plan(text)
        {
            turn.plan(
                &self.plan_key,
                Plan::Proposed {
                    markdown: text.trim().to_owned(),
                },
                true,
            );
            self.plan_captured = true;
        }
    }

    fn handle_text_ended(&mut self, turn: &mut Turn, id: &str, text: &str) {
        if self.interaction_mode == "plan"
            && let Some((markdown, prose)) = extract_proposed_plan(text)
        {
            turn.plan(&self.plan_key, Plan::Proposed { markdown }, true);
            self.plan_captured = true;
            turn.assistant(id, &prose, false, None);
            return;
        }
        if !text.trim().is_empty() {
            self.last_assistant_text = Some(text.to_owned());
        }
        turn.assistant(id, text, false, None);
    }

    async fn control(&mut self, turn: &mut Turn, control: Control) -> Option<End> {
        match control {
            Control::Respond {
                request_id,
                decision,
                answers,
            } => {
                if let Some(form) = self.forms.get(&request_id) {
                    let path = format!("/api/session/{}/form/{}", form.session, form.id);
                    let answer = answers
                        .as_ref()
                        .filter(|_| !matches!(decision.as_str(), "cancel" | "decline" | "stop"));
                    // A subagent's question needs a message, or its step aborts.
                    let dismissed = (form.session != self.session).then_some(DISMISSED);
                    let result = match answer {
                        Some(answer) => {
                            self.server
                                .deliver_form(
                                    reqwest::Method::POST,
                                    &format!("{path}/reply"),
                                    Some(form.reply(answer)),
                                    None,
                                )
                                .await
                        }
                        None => {
                            self.server
                                .deliver_form(reqwest::Method::DELETE, &path, None, dismissed)
                                .await
                        }
                    };
                    match result {
                        Ok(delivered) => {
                            self.forms.remove(&request_id);
                            if delivered && answer.is_some() {
                                turn.resolve_request(&request_id, &decision, answer);
                            } else {
                                turn.cancel_request(&request_id);
                            }
                        }
                        Err(error) => {
                            turn.item(
                                &format!("question-error:{request_id}"),
                                Work::Notice {
                                    message: format!(
                                        "Could not send the question response. Try again. {error}"
                                    ),
                                },
                                TurnItemStatus::Completed,
                            );
                        }
                    }
                } else if let Some(asked) = self.asked.get(&request_id) {
                    let (asked_session, asked_id, asked_action, asked_resources, asked_save) = (
                        asked.session.clone(),
                        asked.id.clone(),
                        asked.action.clone(),
                        asked.resources.clone(),
                        asked.save.clone(),
                    );
                    let reply = match decision.as_str() {
                        // OpenCode keeps `always` for every session of the project; what was
                        // allowed for this session is kept in `grants` and answered from there.
                        "acceptAlways" => json!({ "decision": "always" }),
                        d if super::turn::decision_allows(d) => json!({ "decision": "once" }),
                        // Declined, the agent hears why and goes on; cancelled, it stops.
                        "decline" => {
                            let on = if asked_resources.is_empty() {
                                String::new()
                            } else {
                                format!(" ({})", asked_resources.join(", "))
                            };
                            let note = format!(
                                "The user declined the {asked_action} request{on}. Do not retry it; continue without it or ask the user how to proceed."
                            );
                            let _ = self.post(&format!("/api/session/{asked_session}/synthetic"), Some(json!({ "text": note, "delivery": "steer", "resume": false }))).await;
                            json!({ "decision": "reject", "message": DECLINED })
                        }
                        _ => json!({ "decision": "reject" }),
                    };
                    match self
                        .post(
                            &format!("/api/session/{asked_session}/permission/{asked_id}/reply"),
                            Some(reply),
                        )
                        .await
                    {
                        Ok(_) => {
                            self.asked.remove(&request_id);
                            if matches!(decision.as_str(), "acceptForSession" | "acceptAlways") {
                                let patterns = if asked_save.is_empty() {
                                    asked_resources
                                } else {
                                    asked_save
                                };
                                let mut grants = self.server.grants.lock().await;
                                let entry = grants.entry(asked_session).or_default();
                                for resource in patterns {
                                    let rule = json!({ "action": asked_action, "resource": resource, "effect": "allow" });
                                    if !entry.contains(&rule) {
                                        entry.push(rule);
                                    }
                                }
                            }
                            turn.resolve_request(&request_id, &decision, None);
                        }
                        Err(error) => {
                            turn.item(
                                &format!("permission-error:{request_id}"),
                                Work::Notice {
                                    message: format!(
                                        "Could not send the permission response. Try again. {error}"
                                    ),
                                },
                                TurnItemStatus::Completed,
                            );
                        }
                    }
                }
            }
            Control::Interrupt => {
                // Stop any running background shells too.
                let shell_ids: Vec<String> = self.shells.keys().cloned().collect();
                for shell_id in shell_ids {
                    let _ = self
                        .server
                        .call_at(
                            reqwest::Method::DELETE,
                            &format!("/api/shell/{shell_id}"),
                            &located(&self.cwd),
                            None,
                        )
                        .await;
                    self.finish_shell(turn, &shell_id, "killed", None, None);
                }
                if self.idle {
                    // Only background subagents still work: stop them, and the turn with them.
                    for session in self.sessions_of(|native| self.background.contains(native)) {
                        let _ = self
                            .post(&format!("/api/session/{session}/interrupt"), None)
                            .await;
                    }
                    return Some((TurnEnd::Interrupted, None));
                }
                let _ = self
                    .post(&format!("/api/session/{}/interrupt", self.session), None)
                    .await;
                // Its subagents' sessions stop with it.
                for session in self.sessions_of(|_| true) {
                    let _ = self
                        .post(&format!("/api/session/{session}/interrupt"), None)
                        .await;
                }
            }
            Control::Steer {
                text,
                images,
                reply,
            } => {
                if text.trim() == "/compact" {
                    let _ = reply.send(Err(
                        "Wait for the OpenCode turn to finish before compacting context.".into(),
                    ));
                    return None;
                }
                // A prompt while it works is delivered into the running execution.
                let files = prompt_files(&images);
                let mut body = json!({ "text": text, "delivery": "steer" });
                if !files.is_empty() {
                    body["files"] = Value::Array(files);
                }
                let r = self
                    .post(&format!("/api/session/{}/prompt", self.session), Some(body))
                    .await;
                let _ = reply.send(r.map(|_| ()));
            }
            Control::AwaitBackground {
                task_ids,
                waiting,
                reply,
            } => {
                let mut matched = vec![];
                for id in task_ids {
                    if let Some(shell) = self.shells.get_mut(&id) {
                        shell.awaited = waiting;
                        matched.push(id);
                    }
                }
                let _ = reply.send(matched);
                self.publish_background_tasks(turn);
                self.arm_wake_if_ready();
            }
            Control::StopSubagent { native_id, reply } => {
                let sessions = self.sessions_of(|native| *native == native_id);
                if sessions.is_empty() {
                    let _ = reply.send(Err(
                        "OpenCode has not reported this subagent's session yet.".into(),
                    ));
                } else {
                    self.stopped.insert(native_id);
                    let mut result = Ok(());
                    for session in sessions {
                        if let Err(e) = self
                            .post(&format!("/api/session/{session}/interrupt"), None)
                            .await
                        {
                            result = Err(format!("Could not stop the OpenCode subagent: {e}"));
                        }
                    }
                    let _ = reply.send(result);
                }
            }
        }
        None
    }

    /// The child sessions of the subagents `which` picks.
    fn sessions_of(&self, which: impl Fn(&String) -> bool) -> Vec<String> {
        self.children
            .iter()
            .filter(|(_, native)| which(native))
            .map(|(session, _)| session.clone())
            .collect()
    }

    async fn event(&mut self, turn: &mut Turn, ev: Value) -> Option<End> {
        let ty = ev["type"].as_str().unwrap_or_default().to_owned();
        let sid = session_of_event(&ev).unwrap_or_default().to_owned();
        let d = &ev["data"];
        match ty.as_str() {
            "domovoi.server.exited" => {
                return Some((
                    TurnEnd::Failed,
                    Some("The OpenCode server exited.".to_owned()),
                ));
            }
            "domovoi.stream.reconnected" => return self.reconcile_after_reconnect(turn).await,
            // A subagent's questions and approvals are the turn's too.
            "permission.asked" => {
                let id = d["id"].as_str().unwrap_or_default().to_owned();
                let action = d["action"].as_str().unwrap_or("permission").to_owned();
                let resources: Vec<String> = d["resources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                let save: Vec<String> = d["save"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                let granted = self
                    .server
                    .grants
                    .lock()
                    .await
                    .get(&sid)
                    .is_some_and(|grants| covered(grants, &action, &resources));
                if granted {
                    let path = format!("/api/session/{sid}/permission/{id}/reply");
                    match self.post(&path, Some(json!({ "decision": "once" }))).await {
                        Ok(_) => return None,
                        Err(error) => {
                            tracing::warn!(session = %sid, "could not allow a granted OpenCode request: {error}")
                        }
                    }
                }
                let prompt = if resources.is_empty() {
                    format!("Allow {action}")
                } else {
                    resources.join("\n")
                };
                let item = if sid == self.session {
                    d["source"]["id"].as_str().unwrap_or(&id).to_owned()
                } else {
                    id.clone()
                };
                let tool_name = self.tools.get(&item).map(|(name, _)| name.as_str());
                let kind = approval_kind(request_kind(&action, tool_name));
                let options = (!save.is_empty()).then(|| approval_options(&action, &save));
                let rid = turn.open_request_with(&id, &item, kind, &prompt, options);
                self.asked.insert(
                    rid,
                    Asked {
                        session: sid,
                        id,
                        action,
                        resources,
                        save,
                    },
                );
                return None;
            }
            "form.created" => {
                if sid == self.session {
                    self.asked_user_input = true;
                }
                let form = &d["form"];
                let id = form["id"].as_str().or(d["id"].as_str())?;
                if !self.seen_forms.insert(id.to_owned()) {
                    return None;
                }
                if let Some(form) = Form::read(id, &sid, form) {
                    let request = turn.open_user_input(id, id, form.questions.clone());
                    self.forms.insert(request, form);
                } else {
                    let path = format!("/api/session/{sid}/form/{id}");
                    if let Err(error) = self
                        .server
                        .deliver_form(
                            reqwest::Method::DELETE,
                            &path,
                            None,
                            Some("This form cannot be displayed. Ask the user in chat instead."),
                        )
                        .await
                    {
                        let _ = self
                            .post(&format!("/api/session/{}/interrupt", self.session), None)
                            .await;
                        return Some((
                            TurnEnd::Failed,
                            Some(format!("Could not cancel the unsupported form: {error}")),
                        ));
                    }
                }
                return None;
            }
            "form.replied" | "form.cancelled" => {
                let id = d["id"].as_str()?;
                if let Some(request) = self
                    .forms
                    .iter()
                    .find(|(_, form)| form.id == id)
                    .map(|(request, _)| request.clone())
                {
                    self.forms.remove(&request);
                    if ty == "form.replied" {
                        turn.resolve_request(&request, "accept", d["answer"].as_object());
                    } else {
                        turn.cancel_request(&request);
                    }
                }
                return None;
            }
            _ => {}
        }
        if sid != self.session {
            self.child_event(turn, &sid, &ev);
            return None;
        }
        let native = |kind: &str| {
            format!(
                "{}:{kind}:{}",
                d["assistantMessageID"].as_str().unwrap_or(""),
                d["ordinal"].as_u64().unwrap_or(0)
            )
        };
        let tool_id = d["id"].as_str().unwrap_or_default().to_owned();
        match ty.as_str() {
            "session.text.started" => {
                self.texts.insert(native("text"), String::new());
            }
            "session.text.delta" => {
                let id = native("text");
                let t = self.texts.entry(id.clone()).or_default();
                t.push_str(d["delta"].as_str().unwrap_or_default());
                // Avoid streaming raw <proposed_plan> tags into the chat bubble.
                if self.interaction_mode == "plan" && t.contains("<proposed_plan>") {
                    if let Some((before, _)) = t.split_once("<proposed_plan>") {
                        let preview = before.trim();
                        if !preview.is_empty() {
                            turn.assistant(&id, preview, true, None);
                        }
                    }
                } else {
                    let t = t.clone();
                    turn.assistant(&id, &t, true, None);
                }
            }
            "session.text.ended" => {
                let id = native("text");
                let streamed = self.texts.remove(&id);
                let t = d["text"]
                    .as_str()
                    .map(str::to_owned)
                    .or(streamed)
                    .unwrap_or_default();
                self.handle_text_ended(turn, &id, &t);
            }
            "session.reasoning.delta" => {
                let id = native("reasoning");
                let t = self.texts.entry(id.clone()).or_default();
                t.push_str(d["delta"].as_str().unwrap_or_default());
                let t = t.clone();
                let len = t.len();
                turn.item_streaming(
                    &id,
                    Work::Reasoning {
                        text: t,
                        streaming: true,
                    },
                    len,
                );
            }
            "session.reasoning.ended" => {
                let id = native("reasoning");
                let streamed = self.texts.remove(&id);
                let t = d["text"]
                    .as_str()
                    .map(str::to_owned)
                    .or(streamed)
                    .unwrap_or_default();
                turn.item(
                    &id,
                    Work::Reasoning {
                        text: t,
                        streaming: false,
                    },
                    TurnItemStatus::Completed,
                );
            }
            "session.tool.input.started" => match d["name"].as_str().unwrap_or("tool") {
                "question" => {
                    self.hidden.insert(tool_id);
                }
                "subagent" => {
                    self.calls.entry(tool_id).or_default();
                }
                "todowrite" => {
                    self.tools
                        .insert(tool_id, ("todowrite".to_owned(), Value::Null));
                }
                name => {
                    self.tools
                        .insert(tool_id.clone(), (name.to_owned(), Value::Null));
                    turn.item(
                        &tool_id,
                        work_of(name, &Value::Null, None),
                        TurnItemStatus::Running,
                    );
                }
            },
            "session.tool.called" => {
                if self.hidden.contains(&tool_id) || d["name"] == "question" {
                    self.hidden.insert(tool_id);
                    return None;
                }
                if self.calls.contains_key(&tool_id) || d["name"] == "subagent" {
                    self.start_subagent(turn, &tool_id, &d["input"]);
                    return None;
                }
                let name = self
                    .tools
                    .get(&tool_id)
                    .map(|t| t.0.clone())
                    .or_else(|| d["name"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "tool".into());
                self.tools
                    .insert(tool_id.clone(), (name.clone(), d["input"].clone()));
                if name != "todowrite" {
                    turn.item(
                        &tool_id,
                        work_of(&name, &d["input"], None),
                        TurnItemStatus::Running,
                    );
                }
            }
            "session.tool.progress" => {
                if let (Some(native), Some(child)) = (
                    self.call_native(&tool_id),
                    d["metadata"]["sessionID"].as_str(),
                ) {
                    self.attach(turn, child, &native);
                }
            }
            "session.tool.success" | "session.tool.failed" => {
                if self.hidden.contains(&tool_id) {
                    return None;
                }
                if self.calls.contains_key(&tool_id) {
                    self.settle_call(turn, &tool_id, &ev);
                    return None;
                }
                let (name, input) = self
                    .tools
                    .get(&tool_id)
                    .cloned()
                    .unwrap_or_else(|| ("tool".into(), Value::Null));
                let meta = &d["metadata"];
                // Project `todowrite` tool completions into `Plan::Todo`.
                if name == "todowrite"
                    && ty == "session.tool.success"
                    && let Some(todos) = meta["todos"].as_array()
                {
                    let todo_id = format!("{}:todo:{}", self.session, self.prompt_id);
                    let steps = todo_steps(todos, &todo_id);
                    turn.plan(
                        &todo_id,
                        Plan::Todo {
                            steps,
                            explanation: None,
                        },
                        true,
                    );
                    return None;
                }
                // Backgrounded shell call: keep Running and track until its inbox report arrives.
                if ty == "session.tool.success"
                    && matches!(name.as_str(), "shell" | "bash")
                    && let Some(shell_id) = meta["shellID"].as_str().filter(|s| !s.is_empty())
                    && meta["exit"].is_null()
                    && meta["signal"].is_null()
                    && meta["timeout"] != true
                {
                    let command = input["command"].as_str().unwrap_or_default().to_owned();
                    self.shells.insert(
                        shell_id.to_owned(),
                        BgShell {
                            tool_id: tool_id.clone(),
                            command: command.clone(),
                            output: String::new(),
                            cursor: 0,
                            awaited: true,
                        },
                    );
                    turn.item(
                        &tool_id,
                        Work::Command {
                            input: command,
                            output: None,
                            exit_code: None,
                        },
                        TurnItemStatus::Running,
                    );
                    self.publish_background_tasks(turn);
                    return None;
                }
                let (output, exit, failed) = tool_result(&ty, d);
                let aborted = ty == "session.tool.failed" && d["error"]["type"] == "aborted";
                let status = if aborted {
                    TurnItemStatus::Interrupted
                } else if failed {
                    TurnItemStatus::Failed
                } else {
                    TurnItemStatus::Completed
                };
                let content = d["content"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                turn.item(
                    &tool_id,
                    work_of(&name, &input, Some((&output, exit, failed, meta, content))),
                    status,
                );
                if name == "execute" && !failed {
                    let html_tool = format!("{}.html_render", mcp_server_name(&turn.thread_id));
                    for (index, call) in meta["toolCalls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        if call["tool"] == html_tool
                            && call["status"] == "completed"
                            && call["input"].is_object()
                        {
                            turn.item(
                                &format!("{tool_id}:html:{index}"),
                                Work::Tool {
                                    name: html_tool.clone(),
                                    input: call["input"].clone(),
                                    output: None,
                                    viewed_image_path: None,
                                },
                                TurnItemStatus::Completed,
                            );
                        }
                    }
                }
                // Tier 2 plan capture: draft ProposedPlan when writing/editing a `.md` file in the plan agent's allowed dir.
                if self.interaction_mode == "plan"
                    && !self.plan_captured
                    && !failed
                    && matches!(name.as_str(), "write" | "edit" | "patch")
                    && let Some(raw_path) = input["filePath"].as_str().or(input["path"].as_str())
                {
                    let path = Path::new(&self.cwd).join(raw_path);
                    if let Some(markdown) = read_plan_file(&path, &self.plan_patterns).await {
                        self.plan_file = Some(path);
                        turn.plan(&self.plan_key, Plan::Proposed { markdown }, false);
                    }
                }
            }
            "session.inbox.enqueued" => {
                if self.native_command
                    && d["item"]["type"] == "user"
                    && let Some(id) = d["inboxID"].as_str().or(d["item"]["id"].as_str())
                {
                    self.native_command = false;
                    self.prompt_id = id.to_owned();
                    turn.set_turn_cursor(id);
                }
                self.report(turn, &d["item"]);
            }
            "session.step.started" => {
                if let (Some(p), Some(m)) =
                    (d["model"]["providerID"].as_str(), d["model"]["id"].as_str())
                {
                    self.active_model = format!("{p}/{m}");
                }
            }
            "session.step.ended" | "session.step.failed" => {
                let t = &d["tokens"];
                if let (Some(i), Some(o)) = (t["input"].as_u64(), t["output"].as_u64()) {
                    let cache_read = t["cache"]["read"].as_u64().unwrap_or(0);
                    let cache_write = t["cache"]["write"].as_u64().unwrap_or(0);
                    let reasoning = t["reasoning"].as_u64().unwrap_or(0);
                    let total_input = i + cache_read + cache_write;
                    let total_output = o + reasoning;
                    let used = total_input + total_output;
                    self.last_used_tokens = Some(used);
                    let max_tokens = self.server.context_window_for(&self.active_model).await;
                    turn.token_usage(WindowUse {
                        used_tokens: used,
                        max_tokens,
                        input_tokens: total_input,
                        cached_input_tokens: cache_read,
                        output_tokens: total_output,
                        reasoning_output_tokens: reasoning,
                    });
                }
            }
            "session.compaction.started" => {
                self.compaction_seq += 1;
                let id = format!("compaction:{}:{}", self.prompt_id, self.compaction_seq);
                self.compaction_id = Some(id.clone());
                turn.item(
                    &id,
                    Work::Compaction {
                        before_token_count: self.last_used_tokens,
                        after_token_count: None,
                        summary: None,
                    },
                    TurnItemStatus::Running,
                );
            }
            "session.compaction.ended" => {
                let id = self
                    .compaction_id
                    .take()
                    .unwrap_or_else(|| format!("compaction:{}", ev["id"].as_str().unwrap_or("")));
                turn.item(
                    &id,
                    Work::Compaction {
                        before_token_count: self.last_used_tokens,
                        after_token_count: None,
                        summary: None,
                    },
                    TurnItemStatus::Completed,
                );
            }
            "session.compaction.failed" => {
                let id = self
                    .compaction_id
                    .take()
                    .unwrap_or_else(|| format!("compaction:{}", ev["id"].as_str().unwrap_or("")));
                turn.item(
                    &id,
                    Work::Compaction {
                        before_token_count: self.last_used_tokens,
                        after_token_count: None,
                        summary: None,
                    },
                    TurnItemStatus::Failed,
                );
            }
            "session.retry.scheduled" => {
                let attempt = d["attempt"].as_u64().unwrap_or(1);
                let msg = d["message"]
                    .as_str()
                    .or(d["error"]["message"].as_str())
                    .unwrap_or("Transient provider error");
                let delay = d["at"].as_i64().map(|at| {
                    (at.saturating_sub(crate::time_fmt::now_millis()).max(0) + 500) / 1000
                });
                let notice = match delay {
                    Some(secs) if secs > 0 => {
                        format!("Retrying (attempt {attempt}) in {secs}s: {msg}")
                    }
                    _ => format!("Retrying (attempt {attempt}): {msg}"),
                };
                turn.item(
                    &format!("retry:{}:{attempt}", self.prompt_id),
                    Work::Notice { message: notice },
                    TurnItemStatus::Completed,
                );
            }
            "session.execution.started" => {
                // OpenCode woke the session with background reports.
                self.idle = false;
                self.wake_by = None;
            }
            "session.execution.succeeded" => {
                if self.has_background() {
                    self.idle = true;
                    self.publish_background_tasks(turn);
                    return None;
                }
                return Some((TurnEnd::Completed, None));
            }
            "session.execution.interrupted" => return Some((TurnEnd::Interrupted, None)),
            "session.execution.failed" => {
                let e = &d["error"];
                let msg = readable_error(e);
                self.limited = is_usage_limit(e);
                if let Some(reset) = claude_usage_limit_reset(&msg) {
                    self.usage_reset_at = reset;
                }
                return Some((TurnEnd::Failed, Some(msg)));
            }
            _ => {}
        }
        None
    }

    fn call_native(&self, tool_id: &str) -> Option<String> {
        self.calls.get(tool_id).and_then(|call| call.native.clone())
    }

    /// A `subagent` call says what it asks: its subagent starts.
    fn start_subagent(&mut self, turn: &mut Turn, tool_id: &str, input: &Value) {
        if self.call_native(tool_id).is_some() {
            return;
        }
        // Model-made tool ids can repeat across turns; the turn's prompt is unique.
        let native = format!("{}/{tool_id}", self.prompt_id);
        let prompt = input["prompt"].as_str().unwrap_or_default();
        let description = input["description"].as_str();
        self.subs
            .start(turn, &native, prompt, description, input["model"].as_str());
        let entry = self.calls.entry(tool_id.to_owned()).or_default();
        entry.native = Some(native);
        entry.description = description
            .map(str::to_owned)
            .or_else(|| (!prompt.is_empty()).then(|| prompt.chars().take(72).collect()));
    }

    /// The `subagent` call returned: the subagent's answer, or (background)
    /// that it runs on until its report.
    fn settle_call(&mut self, turn: &mut Turn, tool_id: &str, ev: &Value) {
        let d = &ev["data"];
        if self.call_native(tool_id).is_none() {
            self.start_subagent(turn, tool_id, &Value::Null);
        }
        let Some(native) = self.call_native(tool_id) else {
            return;
        };
        if let Some(child) = d["metadata"]["sessionID"].as_str() {
            self.attach(turn, child, &native);
        }
        if ev["type"] == "session.tool.failed" {
            let status = if d["error"]["type"] == "aborted" || self.stopped.contains(&native) {
                "interrupted"
            } else {
                "failed"
            };
            self.subs
                .finish(turn, &native, status, d["error"]["message"].as_str());
        } else if d["metadata"]["status"] == "running" {
            if let Some(desc) = self.calls.get(tool_id).and_then(|c| c.description.clone()) {
                self.background_desc.insert(native.clone(), desc);
            }
            self.background.insert(native);
            self.publish_background_tasks(turn);
        } else {
            let status = if self.stopped.contains(&native) {
                "interrupted"
            } else {
                "completed"
            };
            let text = d["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            self.subs
                .finish(turn, &native, status, Some(&subagent_output(&text)));
        }
    }

    /// A background subagent's or background shell's report, delivered to the session's inbox.
    fn report(&mut self, turn: &mut Turn, item: &Value) {
        if item["type"] != "synthetic" {
            return;
        }
        let metadata = &item["payload"]["metadata"];
        match metadata["source"].as_str() {
            Some("subagent") => {
                let Some(native) = metadata["childID"]
                    .as_str()
                    .and_then(|child| self.children.get(child))
                    .cloned()
                else {
                    return;
                };
                let status = if self.stopped.contains(&native) {
                    "interrupted"
                } else {
                    match metadata["state"].as_str() {
                        Some("error") => "failed",
                        Some("cancelled") => "cancelled",
                        _ => "completed",
                    }
                };
                let text = subagent_output(item["payload"]["text"].as_str().unwrap_or_default());
                self.subs.finish(turn, &native, status, Some(&text));
                self.background.remove(&native);
                self.background_desc.remove(&native);
                self.publish_background_tasks(turn);
                self.arm_wake_if_ready();
            }
            Some("shell") => {
                let Some(shell_id) = metadata["shellID"].as_str().or(metadata["jobID"].as_str())
                else {
                    return;
                };
                let state = metadata["state"].as_str().unwrap_or("completed");
                let exit = metadata["exit"].as_i64();
                let state = if metadata["signal"].is_string() {
                    "killed"
                } else {
                    state
                };
                let fallback = item["payload"]["text"].as_str();
                self.finish_shell(turn, shell_id, state, exit, fallback);
            }
            _ => {}
        }
    }

    /// `child` (and the sessions it started) work for subagent `native`;
    /// what they did so far goes to its thread.
    fn attach(&mut self, turn: &mut Turn, child: &str, native: &str) {
        let mut queue = vec![child.to_owned()];
        while let Some(session) = queue.pop() {
            if session == self.session || self.children.contains_key(&session) {
                continue;
            }
            self.children.insert(session.clone(), native.to_owned());
            for ev in self.strays.remove(&session).unwrap_or_default() {
                self.child_event(turn, &session, &ev);
            }
            queue.extend(
                self.parents
                    .iter()
                    .filter(|(_, parent)| **parent == session)
                    .map(|(child, _)| child.clone()),
            );
        }
    }

    /// An event of a subagent's session: its words and tools, in its thread.
    fn child_event(&mut self, turn: &mut Turn, sid: &str, ev: &Value) {
        let d = &ev["data"];
        let ty = ev["type"].as_str().unwrap_or_default();
        if ty == "session.created" {
            if let Some(parent) = d["parentID"].as_str() {
                self.parents.insert(sid.to_owned(), parent.to_owned());
                if let Some(native) = self.children.get(parent).cloned() {
                    self.attach(turn, sid, &native);
                }
            }
            return;
        }
        let Some(owner) = self.children.get(sid).cloned() else {
            let held = self.strays.entry(sid.to_owned()).or_default();
            if held.len() < STRAY_EVENTS_MAX {
                held.push(ev.clone());
            }
            return;
        };
        let part = format!(
            "{sid}:{}:{}",
            d["assistantMessageID"].as_str().unwrap_or(""),
            d["ordinal"].as_u64().unwrap_or(0)
        );
        let tool = format!("{sid}:{}", d["id"].as_str().unwrap_or_default());
        match ty {
            "session.text.delta" | "session.reasoning.delta" => {
                self.texts
                    .entry(format!("{ty}:{part}"))
                    .or_default()
                    .push_str(d["delta"].as_str().unwrap_or_default());
            }
            "session.text.ended" => {
                let held = self.texts.remove(&format!("session.text.delta:{part}"));
                let text = d["text"]
                    .as_str()
                    .map(str::to_owned)
                    .or(held)
                    .unwrap_or_default();
                self.subs.text(turn, &owner, &part, &text);
            }
            "session.reasoning.ended" => {
                let held = self
                    .texts
                    .remove(&format!("session.reasoning.delta:{part}"));
                let text = d["text"]
                    .as_str()
                    .map(str::to_owned)
                    .or(held)
                    .unwrap_or_default();
                self.subs.record_work(
                    turn,
                    &owner,
                    &format!("{part}:reasoning"),
                    Work::Reasoning {
                        text,
                        streaming: false,
                    },
                    TurnItemStatus::Completed,
                );
            }
            "session.tool.input.started" => {
                self.tools.insert(
                    tool,
                    (d["name"].as_str().unwrap_or("tool").to_owned(), Value::Null),
                );
            }
            "session.tool.called" => {
                let name = self
                    .tools
                    .get(&tool)
                    .map(|t| t.0.clone())
                    .or_else(|| d["name"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "tool".into());
                self.tools
                    .insert(tool.clone(), (name.clone(), d["input"].clone()));
                self.subs.record_work(
                    turn,
                    &owner,
                    &tool,
                    work_of(&name, &d["input"], None),
                    TurnItemStatus::Running,
                );
            }
            "session.tool.success" | "session.tool.failed" => {
                let (name, input) = self
                    .tools
                    .get(&tool)
                    .cloned()
                    .unwrap_or_else(|| ("tool".into(), Value::Null));
                let (output, exit, failed) = tool_result(ty, d);
                let aborted = ty == "session.tool.failed" && d["error"]["type"] == "aborted";
                let status = if aborted {
                    TurnItemStatus::Interrupted
                } else if failed {
                    TurnItemStatus::Failed
                } else {
                    TurnItemStatus::Completed
                };
                let content = d["content"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                self.subs.record_work(
                    turn,
                    &owner,
                    &tool,
                    work_of(
                        &name,
                        &input,
                        Some((&output, exit, failed, &d["metadata"], content)),
                    ),
                    status,
                );
            }
            _ => {}
        }
    }
}

/// A finished tool call's (output, exit code, failed).
fn tool_result(ty: &str, d: &Value) -> (String, Option<i64>, bool) {
    let output = if ty == "session.tool.failed" {
        d["error"]["message"]
            .as_str()
            .unwrap_or("The tool failed.")
            .to_owned()
    } else {
        d["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let exit = d["metadata"]["exit"]
        .as_i64()
        .or_else(|| d["metadata"]["exitCode"].as_i64());
    (
        output,
        exit,
        ty == "session.tool.failed" || exit.is_some_and(|c| c != 0),
    )
}

fn is_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__") || name.starts_with("domovoi-") || name.starts_with("t3-code-")
}

/// Output, exit code, failure flag, metadata and content parts.
type ToolResult<'a> = (&'a str, Option<i64>, bool, &'a Value, &'a [Value]);

/// The files an `apply_patch` call changes: as its result lists them, else as
/// the patch names them.
fn patched_files(input: &Value, metadata: Option<&Value>) -> Vec<FileChangeDetail> {
    let change = |operation: &str, path: &str, moved_to: Option<&str>| FileChangeDetail {
        operation: operation.into(),
        path: moved_to.unwrap_or(path).to_owned(),
        old_path: moved_to.map(|_| path.to_owned()),
        file_type: None,
        mime_type: None,
    };
    let listed: Vec<FileChangeDetail> = metadata
        .and_then(|meta| meta["files"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|file| {
            let moved_to = file["movePath"].as_str().filter(|path| !path.is_empty());
            let operation = file["type"].as_str()?;
            Some(change(operation, file["filePath"].as_str()?, moved_to))
        })
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    input["patchText"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (operation, path) = line.strip_prefix("*** ")?.split_once(" File: ")?;
            matches!(operation, "Add" | "Update" | "Delete")
                .then(|| change(&operation.to_ascii_lowercase(), path.trim(), None))
        })
        .collect()
}

/// An OpenCode tool call as work: shell commands, file edits, web search,
/// clean file reads (with image previews), or a generic tool.
fn work_of(name: &str, input: &Value, result: Option<ToolResult<'_>>) -> Work {
    let lower = name.to_ascii_lowercase();
    if !is_mcp_tool(name) {
        match lower.as_str() {
            "shell" | "bash" => {
                return Work::Command {
                    input: input["command"]
                        .as_str()
                        .or(input["cmd"].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                    output: result.map(|(out, _, _, _, _)| out.to_owned()),
                    exit_code: result
                        .map(|(_, code, failed, _, _)| code.unwrap_or(i64::from(failed))),
                };
            }
            "edit" | "write" | "patch" | "apply_patch" => {
                let patched = match lower.as_str() {
                    "apply_patch" => patched_files(input, result.map(|(_, _, _, meta, _)| meta)),
                    _ => vec![],
                };
                let path = input["filePath"]
                    .as_str()
                    .or(input["path"].as_str())
                    .or(input["file"].as_str())
                    .or(patched.first().map(|change| change.path.as_str()))
                    .unwrap_or("file");
                let file_name = Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_owned());
                let operation = if lower == "write" { "add" } else { "update" };
                let mut changes = vec![FileChangeDetail {
                    operation: operation.into(),
                    path: path.to_owned(),
                    old_path: None,
                    file_type: None,
                    mime_type: None,
                }];
                if !patched.is_empty() {
                    changes = patched;
                }
                let texts = input["oldString"]
                    .as_str()
                    .or(input["oldText"].as_str())
                    .zip(input["newString"].as_str().or(input["newText"].as_str()))
                    .map(|(old, new)| (old.to_owned(), new.to_owned()))
                    .or_else(|| {
                        (lower == "write")
                            .then(|| {
                                input["content"]
                                    .as_str()
                                    .map(|c| (String::new(), c.to_owned()))
                            })
                            .flatten()
                    });
                let patch = result.and_then(|(_, _, _, meta, _)| {
                    meta["diff"]
                        .as_str()
                        .or(meta["patch"].as_str())
                        .map(str::to_owned)
                });
                let error = result.and_then(|(out, _, failed, _, _)| {
                    (failed && !out.trim().is_empty()).then(|| out.to_owned())
                });
                return Work::FileChange {
                    file_name,
                    changes,
                    texts,
                    patch,
                    error,
                };
            }
            n if n == "websearch"
                || n == "webfetch"
                || n == "codesearch"
                || n == "code_search"
                || n.contains("web") =>
            {
                let pattern = input["query"]
                    .as_str()
                    .or(input["url"].as_str())
                    .or(input["pattern"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let patterns = pattern.map(|p| vec![p.to_owned()]).unwrap_or_default();
                let url = input["url"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let results = result.and_then(|(out, _, _, _, _)| {
                    let trimmed = out.trim();
                    (!trimmed.is_empty()).then(|| {
                        let snippet: String = trimmed.chars().take(MAX_SEARCH_PREVIEW).collect();
                        vec![WebSearchResult {
                            title: None,
                            url,
                            snippet: Some(snippet),
                        }]
                    })
                });
                return Work::WebSearch { patterns, results };
            }
            "read" => {
                let path = input["filePath"]
                    .as_str()
                    .or(input["path"].as_str())
                    .or(input["file"].as_str());
                let has_image_file = result.is_some_and(|(_, _, _, _, parts)| {
                    parts.iter().any(|p| {
                        p["type"] == "file"
                            && p["mime"].as_str().is_some_and(|m| m.starts_with("image/"))
                    })
                });
                let viewed_image_path = path
                    .filter(|p| is_image_path(p) || has_image_file)
                    .map(str::to_owned);
                let output = result.map(|(out, _, _, _, _)| Value::String(native_read_output(out)));
                return Work::Tool {
                    name: name.to_owned(),
                    input: input.clone(),
                    output,
                    viewed_image_path,
                };
            }
            _ => {}
        }
    }
    let viewed_image_path = result.and_then(|(_, _, _, meta, _)| {
        meta["path"]
            .as_str()
            .filter(|p| is_image_path(p))
            .map(str::to_owned)
    });
    Work::Tool {
        name: name.to_owned(),
        input: input.clone(),
        output: result.map(|(out, _, _, _, _)| Value::String(out.to_owned())),
        viewed_image_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::{OptionSelection, ProviderInstanceId};

    fn sel(model: &str, opts: Vec<(&str, &str)>) -> ModelSelection {
        ModelSelection {
            instance_id: ProviderInstanceId::from("opencode"),
            model: model.into(),
            options: (!opts.is_empty()).then(|| {
                opts.into_iter()
                    .map(|(k, v)| OptionSelection {
                        id: k.into(),
                        value: OptionValue::Choice(v.into()),
                    })
                    .collect()
            }),
            model_service: None,
        }
    }

    #[test]
    fn events_are_read_from_sse_frames_and_rules_follow_the_mode() {
        let mut buf =
            "data: {\"type\":\"a\",\"data\":{\"sessionID\":\"s\"}}\n\ndata: {\"type\":\"b\""
                .to_owned();
        let evs = take_events(&mut buf);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0]["type"], "a");
        buf.push_str("}\n\n");
        assert_eq!(take_events(&mut buf)[0]["type"], "b");
        assert_eq!(
            rules("full-access", "default", &[], &[], None, &Given::default()),
            json!([
                { "action": "*", "resource": "*", "effect": "allow" },
                { "action": "dv????-*", "resource": "*", "effect": "deny" },
            ])
        );
        assert_eq!(
            rules(
                "auto-accept-edits",
                "default",
                &[],
                &[],
                None,
                &Given::default()
            )[1]["effect"],
            "allow"
        );
        assert_eq!(
            rules(
                "approval-required",
                "default",
                &[],
                &[],
                None,
                &Given::default()
            )[1]["effect"],
            "ask"
        );
        assert_eq!(
            model_ref(&sel("ollama/qwen3.5:4b", vec![]), None),
            Some(json!({ "providerID": "ollama", "id": "qwen3.5:4b" }))
        );
        assert_eq!(model_ref(&sel("nope", vec![]), None), None);
        assert_eq!(request_kind("shell", None), "command");
        assert_eq!(request_kind("other", Some("edit")), "file-change");
    }

    #[test]
    fn every_tool_of_a_thread_fits_the_name_opencode_offers_it_under() {
        for tool in crate::mcp::tools() {
            let tool = tool["name"].as_str().unwrap();
            assert!(tool.len() <= LONGEST_TOOL, "{tool}");
        }
        let server = mcp_server_name("0b6f8f9e-8d3c-4e67-9f0e-2f4c1c1f7a55");
        assert!(server.len() + 1 + LONGEST_TOOL <= MAX_TOOL_NAME, "{server}");
    }

    #[test]
    fn a_patch_shows_the_files_it_changes() {
        let input = json!({ "patchText": "*** Begin Patch\n*** Update File: src/a.rs\n+x\n*** Add File: b.rs\n+y\n*** End Patch" });
        let paths = |meta: Option<Value>| {
            let empty: [Value; 0] = [];
            let result = meta.as_ref().map(|m| ("ok", None, false, m, &empty[..]));
            let Work::FileChange { changes, .. } = work_of("apply_patch", &input, result) else {
                panic!("a file change");
            };
            changes
                .into_iter()
                .map(|c| (c.operation.to_string(), c.path, c.old_path))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            paths(None),
            [
                ("update".into(), "src/a.rs".into(), None),
                ("add".into(), "b.rs".into(), None)
            ]
        );
        let meta = json!({ "files": [{ "type": "move", "filePath": "src/a.rs", "movePath": "src/c.rs" }], "diff": "d" });
        assert_eq!(
            paths(Some(meta)),
            [("move".into(), "src/c.rs".into(), Some("src/a.rs".into()))]
        );
    }

    #[test]
    fn a_grant_covers_only_what_its_pattern_matches() {
        let grants = [json!({ "action": "shell", "resource": "git status *", "effect": "allow" })];
        let asks = |action: &str, resources: &[&str]| {
            let resources: Vec<String> = resources.iter().map(|r| (*r).to_owned()).collect();
            covered(&grants, action, &resources)
        };
        assert!(asks("shell", &["git status -s", "git status"]));
        assert!(!asks("shell", &["git status", "rm -rf x"]), "every part");
        assert!(!asks("shell", &["git statusx"]));
        assert!(!asks("edit", &["git status"]));
        assert!(!asks("shell", &[]));
        assert!(matches_pattern("src/*.r?", "src/a/b.rs"));
        assert!(!matches_pattern("src/*.r?", "src/a.r"));
    }

    #[test]
    fn a_threads_own_servers_ask_and_its_skills_stay_off() {
        let given = Given {
            directory: "/w".into(),
            servers: vec!["dv12ab-files".into()],
            disabled_skills: vec!["deploy".into()],
        };
        let grants =
            vec![json!({ "action": "dv12ab-files_*", "resource": "*", "effect": "allow" })];
        let r = rules("approval-required", "default", &[], &grants, None, &given);
        let arr = r.as_array().unwrap();
        assert_eq!(
            arr[arr.len() - 4..],
            [
                json!({ "action": "dv????-*", "resource": "*", "effect": "deny" }),
                json!({ "action": "dv12ab-files_*", "resource": "*", "effect": "ask" }),
                grants[0].clone(),
                json!({ "action": "skill", "resource": "deploy", "effect": "deny" }),
            ],
            "the last rule that matches wins"
        );
        let r = rules("full-access", "default", &[], &[], None, &given);
        assert_eq!(r[2]["effect"], "allow");
    }

    #[test]
    fn plan_mode_denies_edits_and_preserves_agent_plan_paths_and_grants() {
        let agent_paths = vec![
            json!({ "action": "edit", "resource": "/home/u/.opencode/plan/*", "effect": "allow" }),
        ];
        let grants =
            vec![json!({ "action": "shell", "resource": "cargo test", "effect": "allow" })];
        let r = rules(
            "full-access",
            "plan",
            &agent_paths,
            &grants,
            Some("domovoi-t1"),
            &Given::default(),
        );
        let arr = r.as_array().unwrap();
        // Order: full-access allow -> others' servers -> grants -> plan edit deny -> agent plan path allow -> mcp rules (last 3).
        assert_eq!(
            arr[0],
            json!({ "action": "*", "resource": "*", "effect": "allow" })
        );
        assert_eq!(arr[1]["action"], "dv????-*");
        assert_eq!(arr[2], grants[0]);
        assert_eq!(
            arr[3],
            json!({ "action": "edit", "resource": "*", "effect": "deny" })
        );
        assert_eq!(arr[4], agent_paths[0]);
        assert_eq!(
            arr[arr.len() - 3..],
            [
                json!({ "action": "domovoi-*", "resource": "*", "effect": "deny" }),
                json!({ "action": "t3-code-*", "resource": "*", "effect": "deny" }),
                json!({ "action": "domovoi-t1_*", "resource": "*", "effect": "allow" }),
            ]
        );
    }

    #[test]
    fn model_variants_are_forwarded_and_clamped_against_catalog() {
        let listed: HashSet<String> = ["low", "high", "max"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            model_ref(
                &sel("opencode/glm-5.4", vec![("variant", "high")]),
                Some(&listed)
            ),
            Some(json!({ "providerID": "opencode", "id": "glm-5.4", "variant": "high" }))
        );
        // Unknown variant is dropped rather than sent so OpenCode does not reject the turn.
        assert_eq!(
            model_ref(
                &sel("opencode/glm-5.4", vec![("variant", "ultrathink")]),
                Some(&listed)
            ),
            Some(json!({ "providerID": "opencode", "id": "glm-5.4" }))
        );
        // Default sentinel omits variant.
        assert_eq!(
            model_ref(
                &sel("opencode/glm-5.4", vec![("variant", "default")]),
                Some(&listed)
            ),
            Some(json!({ "providerID": "opencode", "id": "glm-5.4" }))
        );
        // Falls back to reasoningEffort from a provider switch.
        assert_eq!(
            model_ref(
                &sel("opencode/glm-5.4", vec![("reasoningEffort", "low")]),
                Some(&listed)
            ),
            Some(json!({ "providerID": "opencode", "id": "glm-5.4", "variant": "low" }))
        );
    }

    #[test]
    fn proposed_plan_extraction_and_fallback_detection() {
        let tagged = "Here is the plan:\n<proposed_plan>\n# Plan\n1. Step one\n</proposed_plan>\nLet me know.";
        let (md, prose) = extract_proposed_plan(tagged).unwrap();
        assert_eq!(md, "# Plan\n1. Step one");
        assert_eq!(prose, "Here is the plan:\n\nLet me know.");

        let only_tag = "<proposed_plan>\n## Steps\n- Do A\n</proposed_plan>";
        let (md, prose) = extract_proposed_plan(only_tag).unwrap();
        assert_eq!(md, "## Steps\n- Do A");
        assert!(prose.is_empty());

        assert!(looks_like_plan("## Architecture Plan\n- Step 1\n- Step 2"));
        assert!(!looks_like_plan("Done."));
        assert!(!looks_like_plan("Which database would you prefer?"));
        assert!(matches_plan_pattern(
            Path::new("/home/u/.opencode/plan/my-plan.md"),
            "/home/u/.opencode/plan/*"
        ));
        assert!(!matches_plan_pattern(
            Path::new("/home/u/.opencode/plan/probe.rs"),
            "/home/u/.opencode/plan/*"
        ));
        assert!(!matches_plan_pattern(
            Path::new("/home/u/repo/README.md"),
            "/home/u/.opencode/plan/*"
        ));
    }

    #[test]
    fn rich_tool_mapping_and_read_envelope_and_todos() {
        let wrapped = "<path>/w/a.rs</path>\n<type>file</type>\n<content>\n1: fn main() {}\n</content>\n<note>tail</note>";
        assert_eq!(
            native_read_output(wrapped),
            "1: fn main() {}\n<note>tail</note>"
        );

        // Write tool populates texts as ("", content) and diff/error when present.
        let Work::FileChange {
            texts,
            patch,
            error,
            ..
        } = work_of(
            "write",
            &json!({ "path": "/w/a.rs", "content": "fn main() {}" }),
            Some(("disk full", None, true, &json!({ "diff": "@@ +1 @@" }), &[])),
        )
        else {
            panic!("expected FileChange");
        };
        assert_eq!(texts, Some((String::new(), "fn main() {}".into())));
        assert_eq!(patch.as_deref(), Some("@@ +1 @@"));
        assert_eq!(error.as_deref(), Some("disk full"));

        // WebSearch maps to Work::WebSearch.
        let Work::WebSearch { patterns, results } = work_of(
            "websearch",
            &json!({ "query": "rust async" }),
            Some(("Result snippet", None, false, &Value::Null, &[])),
        ) else {
            panic!("expected WebSearch");
        };
        assert_eq!(patterns, ["rust async"]);
        assert_eq!(
            results.unwrap()[0].snippet.as_deref(),
            Some("Result snippet")
        );

        // Read on an image sets viewed_image_path.
        let Work::Tool {
            viewed_image_path, ..
        } = work_of("read", &json!({ "filePath": "/w/shot.png" }), None)
        else {
            panic!("expected Tool");
        };
        assert_eq!(viewed_image_path.as_deref(), Some("/w/shot.png"));

        // Todos skip cancelled entries and map statuses.
        let steps = todo_steps(
            &[
                json!({ "content": "Audit", "status": "completed" }),
                json!({ "content": "Fix", "status": "in_progress" }),
                json!({ "content": "Skip", "status": "cancelled" }),
                json!({ "content": "Test", "status": "pending" }),
            ],
            "p",
        );
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].status, PlanStepStatus::Completed);
        assert_eq!(steps[1].status, PlanStepStatus::Running);
        assert_eq!(steps[2].status, PlanStepStatus::Pending);
    }

    #[test]
    fn slash_commands_skills_and_approval_options() {
        assert_eq!(
            parse_slash_command("/review HEAD~1"),
            Some(("review", "HEAD~1"))
        );
        assert_eq!(parse_slash_command("/init"), Some(("init", "")));
        assert_eq!(parse_slash_command("hello"), None);

        let known: HashSet<String> = ["opencode", "review"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            extract_skill_mentions("Use $opencode and $review, costs $5, skip a$review", &known),
            ["opencode", "review"]
        );

        let opts = approval_options("shell", &["cargo test".into()]);
        assert_eq!(opts.len(), 4);
        assert_eq!(opts[2].decision, ApprovalDecision::AcceptForSession);
        assert_eq!(opts[2].label, "Allow cargo test this session");
    }

    #[test]
    fn each_thread_allows_only_its_own_mcp_server() {
        assert_eq!(mcp_server_name("thread:1/é"), "domovoi-thread_1__");
        let long = mcp_server_name(&"x".repeat(80));
        assert_eq!(long.len(), "domovoi-".len() + 16);
        assert!(long.starts_with("domovoi-") && long[8..].chars().all(|c| c.is_ascii_hexdigit()));
        let r = rules(
            "full-access",
            "default",
            &[],
            &[],
            Some("domovoi-t1"),
            &Given::default(),
        );
        assert_eq!(
            r[2],
            json!({ "action": "domovoi-*", "resource": "*", "effect": "deny" })
        );
        assert_eq!(
            r[3],
            json!({ "action": "t3-code-*", "resource": "*", "effect": "deny" })
        );
        assert_eq!(
            r[4],
            json!({ "action": "domovoi-t1_*", "resource": "*", "effect": "allow" })
        );
    }

    #[test]
    fn forms_are_answered_as_opencode_takes_them() {
        let form = Form::read("f", "s", &json!({ "fields": [
            { "type": "string", "key": "scope", "options": [{ "value": "all" }] },
            { "type": "multiselect", "key": "tags", "options": [{ "value": "a" }, { "value": "b" }] },
            { "type": "string", "key": "notes", "custom": true },
        ] })).unwrap();
        let answers: super::super::Answers = serde_json::from_value(
            json!({ "scope": ["all"], "tags": ["a", " ", "b"], "notes": ["one", "two"] }),
        )
        .unwrap();
        assert_eq!(
            form.reply(&answers),
            json!({ "answer": { "scope": "all", "tags": ["a", "b"], "notes": "one, two" } })
        );
        let blank: super::super::Answers =
            serde_json::from_value(json!({ "notes": [""] })).unwrap();
        assert_eq!(form.reply(&blank), json!({ "answer": {} }));
        assert!(
            Form::read(
                "f",
                "s",
                &json!({ "fields": [{ "type": "external", "key": "url" }] })
            )
            .is_none()
        );
    }

    #[test]
    fn subagent_answers_lose_their_envelope_and_limits_are_classified() {
        assert_eq!(
            subagent_output("<subagent id=\"ses_2\">\nFound it.\n</subagent>"),
            "Found it."
        );
        assert_eq!(subagent_output("<subagent>x</subagent>"), "x");
        assert_eq!(
            subagent_output("<subagents>x</subagents>"),
            "<subagents>x</subagents>"
        );
        assert_eq!(subagent_output("plain"), "plain");
        assert!(is_usage_limit(
            &json!({ "type": "provider.rate-limit", "message": "slow down" })
        ));
        assert!(is_usage_limit(
            &json!({ "type": "provider.quota", "status": 429, "message": "" })
        ));
        assert!(!is_usage_limit(
            &json!({ "type": "provider.quota", "status": 402, "message": "pay" })
        ));
        assert!(!is_usage_limit(
            &json!({ "type": "provider.overloaded", "message": "" })
        ));
        let claude_limit = json!({ "type": "provider.unknown", "message": "You've hit your Claude limit. Resets at 2026-12-08T00:00:00.000Z." });
        assert!(is_usage_limit(&claude_limit));
        assert_eq!(
            claude_usage_limit_reset(claude_limit["message"].as_str().unwrap()),
            Some(Some(Timestamp::from("2026-12-08T00:00:00.000Z")))
        );
    }

    #[test]
    fn workspace_limits_become_windows() {
        let at = Timestamp::from("2026-11-24T00:00:00.000Z");
        let meter = |percent: f64, limited: bool| json!({ "percent": percent, "limited": limited, "resetsAt": 1_800_000_000_000_i64 });
        let body = json!({ "location": { "directory": "/w" }, "data": {
            "workspace": { "id": "wrk_1", "name": " Team ", "usageURL": "https://opencode.ai/workspace/wrk_1/usage" },
            "go": { "rolling": meter(12.5, false), "weekly": meter(40.0, true), "monthly": meter(140.0, false) },
            "budgets": [
                { "id": "b1", "limit": 100, "spent": 25, "scope": "each", "per": "set", "coverage": "all", "models": [], "shared": false, "resetsAt": 1_800_000_000_000_i64 },
                { "id": "b2", "limit": 10, "spent": 5, "scope": "combined", "per": "model", "coverage": "models", "shared": true, "resetsAt": 1_800_000_000_000_i64,
                  "models": [{ "providerID": "opencode", "modelID": "m1", "name": "M1", "spent": 9 }, { "providerID": "opencode", "modelID": "m2", "name": "M2", "spent": 1 }] },
                { "id": "b3", "limit": 0, "spent": 0, "scope": "each", "per": "set", "coverage": "models", "shared": false, "resetsAt": 1_800_000_000_000_i64,
                  "models": [{ "providerID": "opencode", "modelID": "m3", "name": "M3" }] },
            ],
        } });
        let limits = usage_limits_from(&body, &["opencode".to_owned()], at.clone()).unwrap();
        let windows: Vec<_> = limits
            .windows
            .iter()
            .map(|w| {
                (
                    w.id.as_str(),
                    w.label.as_str(),
                    w.used_percent.as_f64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            windows,
            [
                ("go_rolling", "Go \u{b7} Session", 12.5),
                ("go_weekly", "Go \u{b7} Weekly", 100.0),
                ("go_monthly", "Go \u{b7} Monthly", 100.0),
                (
                    "budget_b1",
                    "Console \u{b7} Individual \u{b7} All spend",
                    25.0
                ),
                (
                    "budget_b2_opencode_m1",
                    "Console \u{b7} Shared \u{b7} M1",
                    90.0
                ),
                (
                    "budget_b2_opencode_m2",
                    "Console \u{b7} Shared \u{b7} M2",
                    10.0
                ),
                ("budget_b3", "Console \u{b7} Individual \u{b7} M3", 100.0),
            ]
        );
        assert_eq!(
            limits.windows.iter().next().unwrap().window_duration_mins,
            Some(300)
        );
        assert_eq!(
            limits
                .windows
                .iter()
                .nth(3)
                .unwrap()
                .provider_ids
                .as_deref(),
            Some(&["opencode".to_owned()][..])
        );
        assert_eq!(
            limits.external_usage.as_ref().map(|u| u.label.as_str()),
            Some("Team")
        );
        let none = usage_limits_from(&json!({ "data": null }), &[], at.clone()).unwrap();
        assert_eq!(
            none.unavailable.unwrap().reason,
            ServerProviderUsageUnavailableReason::Unsupported
        );
        let zen = usage_limits_from(&json!({ "data": { "workspace": { "id": "w", "usageURL": "javascript:x" }, "budgets": [] } }), &[], at.clone()).unwrap();
        assert!(zen.unavailable.is_some() && zen.external_usage.is_none());
        assert!(usage_limits_from(&json!({ "nope": 1 }), &[], at).is_none());
    }
}
