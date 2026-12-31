//! Unified subagent and delegated-task state, presentation, grouping,
//! swimlane timeline math, approval bubbling, and on-demand loaders
//! (`getThreadFamily`, `getNativeChildWork`).

#![expect(
    clippy::disallowed_types,
    reason = "replies of the orchestration.getNativeChildWork route arrive as open JSON"
)]

use crate::app::millis_from_iso;
use crate::client::TranscriptRowKind;
use crate::model::{Connection, Model};
use crate::replies::shell_status;
use crate::rpc::Route;
use crate::sidebar::relation;
use crate::update::Cmd;
use crate::view::{
    AgentRowView, AgentsView, BubbledRequestView, ItemView, NativeChildStepView,
    NativeChildWorkView, ThreadLinkView,
};
use crux_core::Command;
use domovoi_model::ProviderDriver;
use domovoi_model::typed::{
    CreationSource, RuntimeRequestKind, ShellStatus, SubagentStatus, Thread, ThreadShell, Timestamp,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Device-store key for where desktop clients open subagents and side chats
/// (`"panel"` default, or `"main"`).
pub const KEY_SIDE_THREAD_OPEN_TARGET: &str = "sideThreadOpenTarget";

/// Device-store key for per-thread dismissed finished background task watermarks (JSON map).
pub const KEY_DISMISSED_TASKS: &str = "dismissedTasksBefore";

/// Prefix for folded consecutive subagent groups (`ItemView.group`).
pub const SUBAGENT_GROUP_PREFIX: &str = "subagents:";

#[derive(Default)]
pub struct State {
    /// Threads returned by `orchestration.getThreadFamily`, keyed by requested thread id.
    pub family: HashMap<String, Vec<ThreadShell>>,
    pub family_loading: HashSet<String>,
    /// Antigravity child work returned by `orchestration.getNativeChildWork`, keyed by child thread id.
    pub native_work: HashMap<String, Vec<NativeChildWorkView>>,
    pub native_work_loading: HashSet<String>,
    /// `"panel"` (default) or `"main"`.
    pub side_thread_open_target: String,
    /// Per-thread dismiss watermark (epoch ms) for finished background tasks.
    pub dismissed_before: HashMap<String, i64>,
    /// Item ids / native item ids observed in `pending_background_tasks`, kept so
    /// completed background commands stay inspectable under **Finished**.
    pub seen_background_items: HashMap<String, HashSet<String>>,
}

impl State {
    pub fn open_target(&self) -> &str {
        if self.side_thread_open_target == "main" {
            "main"
        } else {
            "panel"
        }
    }

    pub fn reset_connection(&mut self) {
        self.family.clear();
        self.family_loading.clear();
        self.native_work.clear();
        self.native_work_loading.clear();
        self.seen_background_items.clear();
    }
}

/// Records item/native ids currently listed in `pending_background_tasks` so
/// finished background commands remain visible in the **Tasks** panel.
pub fn remember_background_tasks(model: &mut Model, tid: &str, thread: &Thread) {
    let mut ids = Vec::new();
    for provider in &thread.provider_threads {
        for task in provider.pending_background_tasks.iter().flatten() {
            if let Some(item_id) = task.item_id.as_ref() {
                ids.push(item_id.as_str().to_owned());
            }
            if let Some(native) = task.native_item_id.as_deref() {
                ids.push(native.to_owned());
            }
        }
    }
    if !ids.is_empty() {
        let entry = model
            .subagents
            .seen_background_items
            .entry(tid.to_owned())
            .or_default();
        for id in ids {
            entry.insert(id);
        }
    }
}

/// Whether `tid` has any subagents, delegated tasks, background commands,
/// monitors, schedules, or native child work (drives `PanelView.tasks_tab`).
pub fn has_any_tasks(model: &Model, tid: &str) -> bool {
    if model
        .task_inspector
        .as_ref()
        .is_some_and(|i| i.parent_id == tid)
    {
        return true;
    }
    if model
        .subagents
        .native_work
        .get(tid)
        .is_some_and(|items| !items.is_empty())
    {
        return true;
    }
    if model.threads.iter().any(|shell| {
        shell
            .delegated_from
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|from| from.thread_id.as_str() == tid)
    }) {
        return true;
    }
    if model.subagents.family.get(tid).is_some_and(|family| {
        family.iter().any(|s| {
            s.id.as_str() != tid && (relation(s) == "subagent" || s.delegated_from.is_some())
        })
    }) {
        return true;
    }
    if let Some(thread) = model.held_thread(tid) {
        if !thread.subagents.is_empty() {
            return true;
        }
        if thread.provider_threads.iter().any(|p| {
            p.pending_background_tasks
                .as_ref()
                .is_some_and(|t| !t.is_empty())
        }) {
            return true;
        }
        let seen = model.subagents.seen_background_items.get(tid);
        if thread.turn_items.iter().any(|item| match item {
            domovoi_model::typed::TurnItem::CommandExecution(cmd) => {
                cmd.monitor == Some(true)
                    || seen.is_some_and(|set| {
                        set.contains(cmd.id.as_str())
                            || cmd
                                .native_item_ref
                                .as_ref()
                                .and_then(|r| r.native_id.as_deref())
                                .is_some_and(|nid| set.contains(nid))
                    })
            }
            _ => false,
        }) {
            return true;
        }
    }
    false
}

/// Truthful stop capability: only drivers whose adapter implements
/// `Control::StopSubagent` return `true` (Claude ACP and OpenCode).
pub fn can_stop_subagent(driver: &str, status: &SubagentStatus, has_native_id: bool) -> bool {
    let live = matches!(
        status,
        SubagentStatus::Running | SubagentStatus::Pending | SubagentStatus::Waiting
    );
    live && has_native_id
        && ProviderDriver::parse(driver).is_some_and(ProviderDriver::can_close_subagents)
}

/// Provider-native subagents are read-only; delegated (`app_owned`) child
/// threads keep an interactive composer.
pub fn is_read_only_subagent(shell: &ThreadShell) -> bool {
    relation(shell) == "subagent" && shell.creation_source == CreationSource::Provider
}

/// Command palette thread search excludes hidden subagent and side-chat threads.
pub fn is_listed_in_palette(shell: &ThreadShell) -> bool {
    shell.deleted_at.is_none() && !matches!(relation(shell), "subagent" | "side_chat")
}

fn child_waits(shell: &ThreadShell) -> bool {
    shell.deleted_at.is_none()
        && shell.archived_at.is_none()
        && (shell_status(shell) == ShellStatus::Approval || shell.pending_secret_request.is_some())
}

/// Parent thread ids for a waiting child (both `delegated_from` and
/// `lineage.parent_thread_id` for subagents/side chats, deduplicated).
fn parents_of<'a>(shell: &'a ThreadShell) -> Vec<&'a str> {
    let mut out = Vec::with_capacity(2);
    if let Some(from) = shell.delegated_from.as_ref().and_then(Option::as_ref) {
        out.push(from.thread_id.as_str());
    }
    if matches!(relation(shell), "subagent" | "side_chat" | "fork")
        && let Some(parent) = shell.lineage.parent_thread_id.as_ref()
        && !out.contains(&parent.as_str())
    {
        out.push(parent.as_str());
    }
    out
}

/// Waiting child counts by parent thread id (unified across `delegated_from`
/// and `lineage.parent_thread_id`, including pending secret requests).
pub fn waiting_child_counts<'a>(model: &'a Model) -> FxHashMap<&'a str, u32> {
    let mut counts: FxHashMap<&'a str, u32> = FxHashMap::default();
    for shell in &model.threads {
        if !child_waits(shell) {
            continue;
        }
        for parent in parents_of(shell) {
            *counts.entry(parent).or_insert(0) += 1;
        }
    }
    counts
}

/// Parents with at least one waiting child (for sidebar `"Input needed"`).
pub fn asked_below<'a>(model: &'a Model) -> FxHashSet<&'a str> {
    waiting_child_counts(model).into_keys().collect()
}

/// Children of `tid` currently waiting on the user (approval, question, or secret).
pub fn waiting_children(model: &Model, tid: &str) -> Vec<ThreadLinkView> {
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    for shell in &model.threads {
        if !child_waits(shell) {
            continue;
        }
        let is_child = shell
            .delegated_from
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|from| from.thread_id.as_str() == tid)
            || shell
                .lineage
                .parent_thread_id
                .as_ref()
                .is_some_and(|p| p.as_str() == tid);
        if is_child && seen.insert(shell.id.as_str()) {
            out.push(ThreadLinkView {
                thread_id: shell.id.as_str().to_owned(),
                title: if shell.title.trim().is_empty() {
                    "Subagent".into()
                } else {
                    shell.title.clone()
                },
                relation: if shell
                    .delegated_from
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_some()
                    && relation(shell).is_empty()
                {
                    "subagent".into()
                } else {
                    relation(shell).to_owned()
                },
            });
        }
    }
    out
}

/// Actionable pending approvals, questions, and secret requests from children
/// of `tid`, derived directly from `ThreadShell` (no extra subscription needed).
pub fn bubbled_requests(model: &Model, tid: &str) -> Vec<BubbledRequestView> {
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    for shell in &model.threads {
        if !child_waits(shell) {
            continue;
        }
        let is_child = shell
            .delegated_from
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|from| from.thread_id.as_str() == tid)
            || shell
                .lineage
                .parent_thread_id
                .as_ref()
                .is_some_and(|p| p.as_str() == tid);
        if !is_child || !seen.insert(shell.id.as_str()) {
            continue;
        }
        let thread_title = if shell.title.trim().is_empty() {
            "Subagent".into()
        } else {
            shell.title.clone()
        };
        let rel = if relation(shell).is_empty() {
            "subagent".into()
        } else {
            relation(shell).to_owned()
        };
        if let Some(pending) = &shell.pending_runtime_request {
            let (kind, title, detail) = match pending.kind {
                RuntimeRequestKind::UserInput => (
                    "question",
                    "Question waiting",
                    "Open the thread to answer this question.",
                ),
                RuntimeRequestKind::Command => (
                    "approval",
                    "Command approval needed",
                    "Approve or decline directly, or open for full details.",
                ),
                RuntimeRequestKind::FileChange => (
                    "approval",
                    "File edit approval needed",
                    "Approve or decline directly, or open for full details.",
                ),
                RuntimeRequestKind::FileRead => (
                    "approval",
                    "File read approval needed",
                    "Approve or decline directly, or open for full details.",
                ),
                _ => (
                    "approval",
                    "Approval needed",
                    "Approve or decline directly, or open for full details.",
                ),
            };
            out.push(BubbledRequestView {
                thread_id: shell.id.as_str().to_owned(),
                thread_title: thread_title.clone(),
                relation: rel.clone(),
                request_id: pending.id.as_str().to_owned(),
                kind: kind.into(),
                title: title.into(),
                detail: detail.into(),
            });
        } else if let Some(label) = &shell.pending_secret_request {
            out.push(BubbledRequestView {
                thread_id: shell.id.as_str().to_owned(),
                thread_title,
                relation: rel,
                request_id: String::new(),
                kind: "secret".into(),
                title: format!("Secret needed: {label}"),
                detail: "Open the child thread to provide this secret securely.".into(),
            });
        }
    }
    out
}

/// Compact human duration (`12s`, `1m 04s`, `2h 15m`).
pub fn format_duration(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let total_secs = (ms / 1000).max(1);
    if total_secs < 60 {
        return format!("{total_secs}s");
    }
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    if mins < 60 {
        return if secs == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m {secs:02}s")
        };
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if rem_mins == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rem_mins:02}m")
    }
}

/// Concise metadata line shown on subagent cards and read-only bars.
pub fn subagent_meta_line(
    model_label: &str,
    executed_model: Option<&str>,
    duration_ms: i64,
    tool_calls: u32,
    tokens: u64,
    cost_usd: Option<f64>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(exec) = executed_model.filter(|m| !m.is_empty() && Some(*m) != Some(model_label)) {
        if !model_label.is_empty() {
            parts.push(format!("{exec} (asked {model_label})"));
        } else {
            parts.push(exec.to_owned());
        }
    } else if !model_label.is_empty() {
        parts.push(model_label.to_owned());
    }
    let dur = format_duration(duration_ms);
    if !dur.is_empty() {
        parts.push(dur);
    }
    if tool_calls > 0 {
        parts.push(if tool_calls == 1 {
            "1 tool".into()
        } else {
            format!("{tool_calls} tools")
        });
    }
    if tokens > 0 {
        parts.push(format_tokens(tokens));
    }
    if let Some(cost) = cost_usd.filter(|c| *c > 0.0 && c.is_finite()) {
        parts.push(format_cost(cost));
    }
    parts.join(" · ")
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M tok", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k tok", tokens as f64 / 1_000.0)
    } else {
        format!("{tokens} tok")
    }
}

fn format_cost(usd: f64) -> String {
    if usd < 0.01 {
        format!("${usd:.4}")
    } else {
        format!("${usd:.2}")
    }
}

/// Groups 2+ consecutive `subagent` rows under a shared collapsible swarm summary.
pub fn group_subagents(items: &mut [Arc<ItemView>]) {
    let mut i = 0;
    while i < items.len() {
        if items[i].kind != TranscriptRowKind::Subagent {
            i += 1;
            continue;
        }
        let start = i;
        while i < items.len() && items[i].kind == TranscriptRowKind::Subagent {
            i += 1;
        }
        if i - start < 2 {
            continue;
        }
        let summary = subagent_group_summary(&items[start..i]);
        let group = format!("{SUBAGENT_GROUP_PREFIX}{}", items[start].id);
        for row in &mut items[start..i] {
            Arc::make_mut(row).group.clone_from(&group);
        }
        Arc::make_mut(&mut items[start]).group_summary = summary.into();
    }
}

fn subagent_group_summary(rows: &[Arc<ItemView>]) -> String {
    let (mut working, mut waiting, mut done, mut failed, mut stopped) = (0usize, 0, 0, 0, 0);
    for row in rows {
        match row.status.as_str() {
            "running" | "pending" | "working" => working += 1,
            "waiting" | "approval" => waiting += 1,
            "failed" => failed += 1,
            "cancelled" | "interrupted" => stopped += 1,
            _ => done += 1,
        }
    }
    let mut parts = Vec::new();
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    if waiting > 0 {
        parts.push(format!("{waiting} waiting"));
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    if stopped > 0 {
        parts.push(format!("{stopped} stopped"));
    }
    if done > 0 {
        parts.push(format!("{done} done"));
    }
    let count = rows.len();
    if parts.is_empty() {
        format!("{count} subagents")
    } else {
        format!("{count} subagents · {}", parts.join(" · "))
    }
}

fn iso_ms(ts: Option<&Timestamp>) -> i64 {
    ts.map_or(0, |t| millis_from_iso(t.as_str()))
}

/// Builds `(is_read_only_subagent, subagent_meta, has_native_child_work)` for
/// the open thread's read-only `ProviderSubagentBar`.
pub fn subagent_bar_info(
    model: &Model,
    shell: &ThreadShell,
    _thread: &Thread,
) -> (bool, String, bool) {
    let read_only = is_read_only_subagent(shell);
    if !read_only {
        return (false, String::new(), false);
    }
    let model_label = crate::present::model_label_of(model, &shell.model_selection)
        .unwrap_or_else(|| shell.model_selection.model.clone());
    let has_native_child_work = model
        .providers
        .iter()
        .find(|p| p.instance_id == shell.provider_instance_id)
        .is_some_and(|p| p.driver.as_str() == "antigravity")
        || shell.provider_instance_id.as_str().contains("antigravity");
    let created = millis_from_iso(shell.created_at.as_str());
    let updated = millis_from_iso(shell.updated_at.as_str());
    let live = matches!(
        shell_status(shell),
        ShellStatus::Working | ShellStatus::Approval
    );
    let end = if live {
        model.page_ms.max(updated)
    } else {
        updated
    };
    let dur = if created > 0 && end > created {
        end - created
    } else {
        0
    };
    let mut parts = vec![];
    if !model_label.is_empty() {
        parts.push(model_label);
    }
    let dur_label = format_duration(dur);
    if !dur_label.is_empty() {
        parts.push(dur_label);
    }
    parts.push("Runs on its own".into());
    (true, parts.join(" · "), has_native_child_work)
}

/// Builds the full `AgentsView` (active + waiting + finished + loaded family,
/// with normalized `[lane_start, lane_width]` swimlane bars and rollup stats).
pub fn build_agents_view(model: &Model, tid: &str, thread: &Thread) -> Option<AgentsView> {
    let mut rows: Vec<(i64, i64, AgentRowView)> = Vec::new();
    let mut seen_children: FxHashSet<String> = FxHashSet::default();
    let mut total_tools: u32 = 0;
    let mut total_cost: f64 = 0.0;
    let mut total_tokens: u64 = 0;
    let mut compute_ms: i64 = 0;

    // 1. Native & tracked subagents on the open thread.
    for sub in &thread.subagents {
        let start = iso_ms(sub.started_at.as_ref());
        let live = matches!(
            sub.status,
            SubagentStatus::Running | SubagentStatus::Pending | SubagentStatus::Waiting
        );
        let end = if live {
            model.page_ms.max(iso_ms(Some(&sub.updated_at)))
        } else {
            iso_ms(sub.completed_at.as_ref()).max(iso_ms(Some(&sub.updated_at)))
        };
        let dur = if start > 0 && end > start {
            end - start
        } else {
            0
        };
        compute_ms += dur;
        let tools = sub.tool_call_count.unwrap_or(0);
        total_tools += tools;
        let tokens = sub.input_tokens.unwrap_or(0)
            + sub.output_tokens.unwrap_or(0)
            + sub.cached_tokens.unwrap_or(0);
        total_tokens += tokens;
        if let Some(cost) = sub.estimated_cost_usd.filter(|c| c.is_finite() && *c > 0.0) {
            total_cost += cost;
        }
        let child_id = sub
            .child_thread_id
            .as_ref()
            .map(|id| id.as_str().to_owned())
            .unwrap_or_default();
        if !child_id.is_empty() {
            seen_children.insert(child_id.clone());
        }
        let origin = if sub.remote_child.is_some() {
            "remote"
        } else if sub.origin == domovoi_model::typed::SubagentOrigin::AppOwned {
            "delegated"
        } else {
            "native"
        };
        let model_label = sub
            .executed_model
            .clone()
            .or_else(|| sub.model.clone())
            .unwrap_or_else(|| sub.driver.as_str().to_owned());
        let title = sub
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or("Subagent")
            .to_owned();
        let progress = if live {
            sub.progress
                .clone()
                .or_else(|| sub.last_tool_label.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let has_native_id = sub
            .native_task_ref
            .as_ref()
            .is_some_and(|r| r.native_id.is_some());
        let can_stop = can_stop_subagent(sub.driver.as_str(), &sub.status, has_native_id);
        let stats_label = subagent_meta_line(
            sub.model.as_deref().unwrap_or(""),
            sub.executed_model.as_deref(),
            0,
            tools,
            tokens,
            sub.estimated_cost_usd,
        );
        rows.push((
            start,
            end,
            AgentRowView {
                id: sub.id.as_str().to_owned(),
                child_thread_id: child_id,
                title,
                origin: origin.into(),
                model_label,
                status: sub.status.as_str().to_owned(),
                progress,
                duration_label: format_duration(dur),
                tool_calls: tools,
                stats_label,
                can_stop,
                lane_start: 0,
                lane_width: 0,
            },
        ));
    }

    // 2. Delegated child threads not already represented by a `Subagent` record.
    for shell in &model.threads {
        let is_delegate = shell
            .delegated_from
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|from| from.thread_id.as_str() == tid);
        if !is_delegate || !seen_children.insert(shell.id.as_str().to_owned()) {
            continue;
        }
        let status = shell_status(shell);
        let live = matches!(status, ShellStatus::Working | ShellStatus::Approval);
        let start = millis_from_iso(shell.created_at.as_str());
        let updated = millis_from_iso(shell.updated_at.as_str());
        let end = if live {
            model.page_ms.max(updated)
        } else {
            updated
        };
        let dur = if start > 0 && end > start {
            end - start
        } else {
            0
        };
        compute_ms += dur;
        let model_label =
            crate::present::model_label_of(model, &shell.model_selection).unwrap_or_default();
        rows.push((
            start,
            end,
            AgentRowView {
                id: shell.id.as_str().to_owned(),
                child_thread_id: shell.id.as_str().to_owned(),
                title: if shell.title.trim().is_empty() {
                    "Delegated task".into()
                } else {
                    shell.title.clone()
                },
                origin: "delegated".into(),
                model_label,
                status: match status {
                    ShellStatus::Working => "running",
                    ShellStatus::Approval => "waiting",
                    ShellStatus::Failed => "failed",
                    ShellStatus::Interrupted => "interrupted",
                    _ => "completed",
                }
                .into(),
                progress: if status == ShellStatus::Approval {
                    "Waiting for an answer".into()
                } else if live {
                    "Working".into()
                } else {
                    String::new()
                },
                duration_label: format_duration(dur),
                tool_calls: 0,
                stats_label: String::new(),
                can_stop: live,
                lane_start: 0,
                lane_width: 0,
            },
        ));
    }

    // 3. Additional family members returned by `orchestration.getThreadFamily`.
    if let Some(family) = model.subagents.family.get(tid) {
        for shell in family {
            if shell.id.as_str() == tid || !seen_children.insert(shell.id.as_str().to_owned()) {
                continue;
            }
            if relation(shell) != "subagent" && shell.delegated_from.is_none() {
                continue;
            }
            let status = shell_status(shell);
            let live = matches!(status, ShellStatus::Working | ShellStatus::Approval);
            let start = millis_from_iso(shell.created_at.as_str());
            let end = millis_from_iso(shell.updated_at.as_str());
            let dur = if start > 0 && end > start {
                end - start
            } else {
                0
            };
            let model_label =
                crate::present::model_label_of(model, &shell.model_selection).unwrap_or_default();
            let origin = if is_read_only_subagent(shell) {
                "native"
            } else {
                "delegated"
            };
            rows.push((
                start,
                end,
                AgentRowView {
                    id: shell.id.as_str().to_owned(),
                    child_thread_id: shell.id.as_str().to_owned(),
                    title: if shell.title.trim().is_empty() {
                        "Subagent".into()
                    } else {
                        shell.title.clone()
                    },
                    origin: origin.into(),
                    model_label,
                    status: match status {
                        ShellStatus::Working => "running",
                        ShellStatus::Approval => "waiting",
                        ShellStatus::Failed => "failed",
                        ShellStatus::Interrupted => "interrupted",
                        _ => "completed",
                    }
                    .into(),
                    progress: String::new(),
                    duration_label: format_duration(dur),
                    tool_calls: 0,
                    stats_label: String::new(),
                    can_stop: live && origin == "delegated",
                    lane_start: 0,
                    lane_width: 0,
                },
            ));
        }
    }

    let family_loaded = model.subagents.family.contains_key(tid);
    let family_loading = model.subagents.family_loading.contains(tid);
    if rows.is_empty() && !family_loaded && !family_loading {
        return None;
    }

    // Compute normalized wall-clock swimlanes (0..=1000 per-mille).
    let min_start = rows
        .iter()
        .map(|(s, _, _)| *s)
        .filter(|s| *s > 0)
        .min()
        .unwrap_or(0);
    let max_end = rows
        .iter()
        .map(|(_, e, _)| *e)
        .filter(|e| *e > 0)
        .max()
        .unwrap_or(0);
    let wall_ms = if min_start > 0 && max_end > min_start {
        max_end - min_start
    } else {
        0
    };
    for (s, e, row) in &mut rows {
        if wall_ms > 0 && *s > 0 && *e >= *s {
            let offset = ((*s - min_start) as f64 / wall_ms as f64 * 1000.0).round() as u32;
            let span = ((*e - *s) as f64 / wall_ms as f64 * 1000.0).round() as u32;
            row.lane_start = offset.min(960);
            row.lane_width = span.max(40).min(1000 - row.lane_start);
        } else {
            row.lane_start = 0;
            row.lane_width = 1000;
        }
    }

    // Sort active & waiting first, then newest start time.
    rows.sort_by(|(sa, _, a), (sb, _, b)| {
        let rank = |s: &str| match s {
            "waiting" => 0,
            "running" | "pending" => 1,
            "failed" => 2,
            _ => 3,
        };
        rank(&a.status).cmp(&rank(&b.status)).then(sb.cmp(sa))
    });

    let active_count = rows
        .iter()
        .filter(|(_, _, r)| matches!(r.status.as_str(), "running" | "pending"))
        .count() as u32;
    let waiting_count = rows
        .iter()
        .filter(|(_, _, r)| r.status == "waiting")
        .count() as u32;
    let mut summary_parts = Vec::new();
    if total_tools > 0 {
        summary_parts.push(if total_tools == 1 {
            "1 tool".into()
        } else {
            format!("{total_tools} tools")
        });
    }
    if total_tokens > 0 {
        summary_parts.push(format_tokens(total_tokens));
    }
    if total_cost > 0.0 {
        summary_parts.push(format_cost(total_cost));
    }

    Some(AgentsView {
        active_count,
        waiting_count,
        wall_label: format_duration(wall_ms),
        compute_label: format_duration(compute_ms),
        cost_summary: summary_parts.join(" · "),
        rows: rows.into_iter().map(|(_, _, r)| r).collect(),
        family_loaded,
        family_loading,
    })
}

/// Fetches the open thread's lineage family (`orchestration.getThreadFamily`).
pub fn load_family(model: &mut Model) -> Cmd {
    let Some(tid) = model.selected_thread.clone() else {
        return Command::done();
    };
    if model.connection != Connection::Connected || model.subagents.family_loading.contains(&tid) {
        return Command::done();
    }
    model.subagents.family_loading.insert(tid.clone());
    crate::update::call(
        model,
        crate::requests::thread_family(&tid),
        Route::ThreadFamily(tid),
    )
}

pub fn family_answered(model: &mut Model, thread_id: &str, threads: Vec<ThreadShell>) {
    model.subagents.family_loading.remove(thread_id);
    model.subagents.family.insert(thread_id.to_owned(), threads);
}

pub fn family_failed(model: &mut Model, thread_id: &str) {
    model.subagents.family_loading.remove(thread_id);
}

/// Fetches read-only Antigravity child work (`orchestration.getNativeChildWork`).
pub fn load_native_child_work(model: &mut Model) -> Cmd {
    let Some(tid) = model.selected_thread.clone() else {
        return Command::done();
    };
    if model.connection != Connection::Connected
        || model.subagents.native_work_loading.contains(&tid)
    {
        return Command::done();
    }
    model.subagents.native_work_loading.insert(tid.clone());
    crate::update::call(
        model,
        crate::requests::native_child_work(&tid),
        Route::NativeChildWork(tid),
    )
}

pub fn native_child_work_answered(model: &mut Model, thread_id: &str, value: Value) {
    model.subagents.native_work_loading.remove(thread_id);
    let children = value["children"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let steps = c["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    let tools = s["toolCalls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|tc| tc["name"].as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    NativeChildStepView {
                        index: s["index"].as_u64().unwrap_or(0),
                        kind: s["type"].as_str().unwrap_or_default().to_owned(),
                        status: s["status"].as_str().unwrap_or_default().to_owned(),
                        text: s["text"].as_str().unwrap_or_default().to_owned(),
                        tools,
                    }
                })
                .collect();
            NativeChildWorkView {
                conversation_id: c["conversationId"].as_str().unwrap_or_default().to_owned(),
                role: c["role"].as_str().unwrap_or("Subagent").to_owned(),
                prompt: c["prompt"].as_str().unwrap_or_default().to_owned(),
                steps,
                truncated: c["truncated"].as_bool().unwrap_or(false),
            }
        })
        .collect();
    model
        .subagents
        .native_work
        .insert(thread_id.to_owned(), children);
}

pub fn native_child_work_failed(model: &mut Model, thread_id: &str) {
    model.subagents.native_work_loading.remove(thread_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_capability_matches_adapters() {
        assert!(can_stop_subagent(
            "claudeAgent",
            &SubagentStatus::Running,
            true
        ));
        assert!(can_stop_subagent(
            "opencode",
            &SubagentStatus::Waiting,
            true
        ));
        assert!(!can_stop_subagent("codex", &SubagentStatus::Running, true));
        assert!(!can_stop_subagent("pi", &SubagentStatus::Running, true));
        assert!(!can_stop_subagent(
            "antigravity",
            &SubagentStatus::Running,
            true
        ));
        assert!(!can_stop_subagent(
            "claudeAgent",
            &SubagentStatus::Completed,
            true
        ));
        assert!(!can_stop_subagent(
            "claudeAgent",
            &SubagentStatus::Running,
            false
        ));
    }

    #[test]
    fn formats_compact_durations() {
        assert_eq!(format_duration(0), "");
        assert_eq!(format_duration(500), "1s");
        assert_eq!(format_duration(12_000), "12s");
        assert_eq!(format_duration(60_000), "1m");
        assert_eq!(format_duration(74_000), "1m 14s");
        assert_eq!(format_duration(3_600_000), "1h");
        assert_eq!(format_duration(7_500_000), "2h 05m");
    }

    #[test]
    fn formats_meta_line_with_model_fallback_and_stats() {
        assert_eq!(
            subagent_meta_line("sonnet", Some("haiku"), 14_000, 6, 12_400, Some(0.08)),
            "haiku (asked sonnet) · 14s · 6 tools · 12.4k tok · $0.08"
        );
        assert_eq!(
            subagent_meta_line("opus", Some("opus"), 0, 1, 0, None),
            "opus · 1 tool"
        );
    }

    #[test]
    fn groups_consecutive_subagent_items() {
        let mk = |id: &str, kind: TranscriptRowKind, status: &str| {
            Arc::new(ItemView {
                id: id.into(),
                kind,
                status: status.into(),
                ..ItemView::default()
            })
        };
        let mut items = vec![
            mk("1", TranscriptRowKind::Subagent, "running"),
            mk("2", TranscriptRowKind::Subagent, "completed"),
            mk("3", TranscriptRowKind::Subagent, "failed"),
            mk("4", TranscriptRowKind::Assistant, "completed"),
            mk("5", TranscriptRowKind::Subagent, "completed"),
        ];
        group_subagents(&mut items);
        assert_eq!(items[0].group, "subagents:1");
        assert_eq!(items[1].group, "subagents:1");
        assert_eq!(items[2].group, "subagents:1");
        assert_eq!(
            items[0].group_summary.as_ref(),
            "3 subagents · 1 working · 1 failed · 1 done"
        );
        assert!(items[4].group.is_empty());
    }

    #[test]
    fn tasks_tab_hidden_when_empty_and_present_with_background_command() {
        let mut model = Model::default();
        assert_eq!(
            model.tasks_tab_availability(),
            crate::client::TabAvailability::Absent
        );
        model.selected_thread = Some("t1".into());
        assert_eq!(
            model.tasks_tab_availability(),
            crate::client::TabAvailability::Absent
        );
        model.panel.tab = crate::client::PanelTab::Agents;
        let _ = crate::update::settle_panel_tab(&mut model);
        assert_eq!(model.panel.tab, crate::client::PanelTab::Files);

        // Once a background command item is observed for the thread, Tasks appears.
        model
            .subagents
            .seen_background_items
            .entry("t1".into())
            .or_default()
            .insert("cmd-1".into());
        let record: domovoi_model::typed::AppThread = serde_json::from_value(serde_json::json!({
            "createdBy": "user",
            "creationSource": "web",
            "id": "t1",
            "projectId": "p1",
            "title": "Thread",
            "providerInstanceId": "claudeAgent",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4" },
            "runtimeMode": "approval-required",
            "interactionMode": "default",
            "lineage": {
                "parentThreadId": null,
                "relationshipToParent": null,
                "rootThreadId": "t1",
            },
            "createdAt": "2026-12-22T12:00:00Z",
            "updatedAt": "2026-12-22T12:00:10Z",
        }))
        .expect("app thread");
        let cmd_item = domovoi_model::typed::TurnItem::CommandExecution(Box::new(
            domovoi_model::typed::CommandExecutionItem {
                deferred_work: None,
                tool_non_execution_kind: None,
                tool_surface: None,
                tool_icon: None,
                tool_source: None,
                id: "cmd-1".into(),
                thread_id: "t1".into(),
                run_id: None,
                node_id: None,
                provider_thread_id: None,
                provider_turn_id: None,
                native_item_ref: None,
                parent_item_id: None,
                ordinal: 1,
                status: domovoi_model::typed::TurnItemStatus::Completed,
                title: Some("Build check".into()),
                started_at: Some("2026-12-22T12:00:00Z".into()),
                completed_at: Some("2026-12-22T12:00:10Z".into()),
                updated_at: "2026-12-22T12:00:10Z".into(),
                input: "cargo test".into(),
                output: Some("test result: ok.".into()),
                output_omitted: None,
                output_indicates_failure: None,
                exit_code: Some(1),
                monitor: None,
                completion_wake: None,
            },
        ));
        let thread = Thread::from_records(
            record,
            [domovoi_model::typed::StoredRecord::TurnItem(Arc::new(
                cmd_item,
            ))],
        );
        model.thread = Some(thread);
        assert_eq!(
            model.tasks_tab_availability(),
            crate::client::TabAvailability::Present
        );

        let thread_ref = model.held_thread("t1").unwrap();
        let (tasks, dismissed) = crate::present::background_tasks(&model, "t1", thread_ref);
        assert_eq!(dismissed, 0);
        assert_eq!(tasks.len(), 1);
        assert!(!tasks[0].running);
        assert_eq!(tasks[0].status, "failed");
        assert_eq!(tasks[0].exit_code, Some(1));
        assert_eq!(tasks[0].output.as_deref(), Some("test result: ok."));
        assert_eq!(tasks[0].duration_label, "10s");

        // Dismissing finished tasks hides finished rows without losing count.
        model.subagents.dismissed_before.insert(
            "t1".into(),
            crate::app::millis_from_iso("2026-12-22T12:00:10Z"),
        );
        let thread_ref = model.held_thread("t1").unwrap();
        let (tasks_after, dismissed_after) =
            crate::present::background_tasks(&model, "t1", thread_ref);
        assert!(tasks_after.is_empty());
        assert_eq!(dismissed_after, 1);
    }

    #[test]
    fn task_inspector_closes_cleanly_and_blocks_readonly_send() {
        let mut model = Model::default();
        model.selected_thread = Some("parent".into());
        model.task_inspector = Some(crate::task_inspector::TaskInspector {
            parent_id: "parent".into(),
            task_id: "sub-1".into(),
            thread_id: "child-1".into(),
            title: "Phase B1".into(),
            draft: "hello".into(),
            ..Default::default()
        });
        assert!(crate::task_inspector::is_open(&model, "child-1"));
        assert_eq!(
            model.tasks_tab_availability(),
            crate::client::TabAvailability::Present
        );
        // No shell -> send is a no-op and does not panic or clear draft.
        let _ = crate::task_inspector::send(&mut model);
        assert_eq!(model.task_inspector.as_ref().unwrap().draft, "hello");
        let _ = crate::task_inspector::close(&mut model);
        assert!(model.task_inspector.is_none());
    }
}
