//! The view model, derived from the model on every render.

#![expect(
    clippy::disallowed_types,
    reason = "fields the schema leaves open: a tool call's input and output, an answer to a question, an item of a type this build does not know"
)]

use crate::app::age_label;
use crate::model::{Connection, Model};
use crate::replies::shell_status;
use crate::settings;
use crate::sidebar::{is_pinned, is_settled, relation, sidebar};
use crate::thread_session::BuiltRow;
use crate::update::{
    self, composer_interaction_mode, composer_runtime_mode, current_effort, current_model,
    effort_descriptor, steerable_run,
};
use crate::view::*;
use crate::{diff, markdown, tools};
use domovoi_model::artifacts::{dynamic_tool_artifact_meta, is_artifact_tool};
use domovoi_model::typed::TurnItemId;
use domovoi_model::typed::{
    AuthClientDeviceType, BackgroundTaskKind, ChatAttachment, CheckpointFileSummary, CheckpointId,
    CheckpointScopeKind, CheckpointStatus, ConversationMessage, FileChangeItem, KeybindingWhenNode,
    PendingBackgroundTask, PlanArtifact, PlanStatus, PlanStep, PlanStepStatus, ProjectEntry,
    ProjectEntryKind, ProviderThread, PullRequestListEntry, ResolvedKeybindingRule, Run, RunId,
    RunStatus, RuntimeRequestId, RuntimeRequestKind, RuntimeRequestStatus, ScheduledTaskRunStatus,
    ScheduledTaskSchedule, ServerAuthSessionMethod, ServerProviderUsageUnavailableReason,
    ServerProviderUsageWindowKind, ShellStatus, SubagentStatus, Thread, ThreadShell, Timestamp,
    TurnItem, TurnItemStatus, UsagePricingStatus, UsageSourceStatus, UserInputRequestItem,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

mod transcript_rows;
pub(crate) use transcript_rows::*;
mod conversation_marks;
use conversation_marks::*;
mod side_chat_rows;
pub use side_chat_rows::*;
mod thread_page;
use thread_page::*;
mod artifact_collection;
pub use artifact_collection::*;
mod progress_view;
pub use progress_view::*;
mod limits_view;
pub(crate) use limits_view::*;
mod composer_view;
pub(crate) use composer_view::*;
mod delegation_view;
pub(crate) use delegation_view::*;
mod panel_view;
pub(crate) use panel_view::*;
mod palette_view;
pub use palette_view::*;
mod settings_view;
pub use settings_view::*;
mod pull_request_view;
use pull_request_view::*;
mod usage_view;
use usage_view::*;

/// A count the server sends, as the views carry counts.
fn narrow(n: u64) -> u32 {
    n as u32
}

/// Short basename label for a worktree path and optional branch.
pub(crate) fn worktree_short_label(path: &str, branch: Option<&str>) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed);
    match branch.filter(|b| !b.is_empty()) {
        Some(branch) => format!("{name} · {branch}"),
        None => format!("{name} · detached"),
    }
}

/// Worktree label for thread headers and sidebar tooltips:
/// `<name> · <branch>`, `<name> · detached`, or `<name> · missing`.
pub(crate) fn worktree_label(
    model: &Model,
    worktree_path: Option<&str>,
    branch: Option<&str>,
) -> Option<String> {
    let wt = worktree_path.filter(|p| !p.is_empty())?;
    let trimmed = wt.trim_end_matches(['/', '\\']);
    let name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed);
    let entry = model
        .composer
        .worktree_entries
        .iter()
        .find(|e| e.path.trim_end_matches(['/', '\\']) == trimmed);
    if let Some(e) = entry {
        if e.prunable {
            return Some(format!("{name} · missing"));
        }
        if e.detached || branch.is_none_or(str::is_empty) {
            return Some(format!("{name} · detached"));
        }
    }
    match branch.filter(|b| !b.is_empty()) {
        Some(branch) => Some(format!("{name} · {branch}")),
        None => Some(format!("{name} · detached")),
    }
}

pub(crate) fn worktree_views(model: &Model, current_cwd: &str) -> Vec<WorktreeView> {
    let threads_in = |path: &str| -> Vec<String> {
        model
            .threads
            .iter()
            .filter(|t| {
                t.deleted_at.is_none()
                    && !is_side_chat(t)
                    && t.worktree_path.as_deref() == Some(path)
            })
            .map(|t| t.title.clone())
            .collect()
    };
    if !model.composer.worktree_entries.is_empty() {
        return model
            .composer
            .worktree_entries
            .iter()
            .filter(|e| !e.main && model.projects.iter().all(|p| p.workspace_root != e.path))
            .map(|e| WorktreeView {
                path: e.path.clone(),
                branch: e.branch.clone().unwrap_or_default(),
                current: e.path == current_cwd,
                detached: e.detached,
                missing: e.prunable,
                threads: threads_in(&e.path),
            })
            .collect();
    }
    model
        .composer
        .worktrees
        .iter()
        .filter(|(_, path)| model.projects.iter().all(|p| p.workspace_root != *path))
        .map(|(branch, path)| WorktreeView {
            path: path.clone(),
            branch: branch.clone(),
            current: *path == current_cwd,
            detached: branch.is_empty(),
            missing: false,
            threads: threads_in(path),
        })
        .collect()
}

pub const PROJECT_COLORS: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];

pub fn project_identity(title: &str) -> (String, &'static str) {
    thread_local! {
        static CACHE: std::cell::RefCell<FxHashMap<String, (String, &'static str)>> =
            std::cell::RefCell::new(FxHashMap::default());
    }
    if let Some(hit) = CACHE.with(|cache| cache.borrow().get(title).cloned()) {
        return hit;
    }
    use unicode_normalization::UnicodeNormalization;
    let normalized: String = title.nfkc().collect();
    let name = normalized.trim();
    static WORDS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let words: Vec<&str> = WORDS
        .get_or_init(|| regex::Regex::new(r"[\p{L}\p{N}]+").expect("project word pattern"))
        .find_iter(name)
        .map(|m| m.as_str())
        .collect();
    let text = if let Some(word) = words.first() {
        let first = word
            .chars()
            .next()
            .expect("the project word pattern matches at least one character");
        let second = word
            .chars()
            .skip(1)
            .find(|c| c.is_numeric())
            .or_else(|| {
                if words.len() > 1 {
                    words.last()?.chars().next()
                } else {
                    word.chars().last()
                }
            })
            .unwrap_or(first);
        format!("{first}{second}")
            .to_uppercase()
            .chars()
            .take(2)
            .collect()
    } else {
        "PR".into()
    };
    let seed = if name.is_empty() {
        "project".into()
    } else {
        name.to_lowercase()
    };
    let index = seed.chars().fold(0, |index, c| {
        (index * 31 + c as usize) % PROJECT_COLORS.len()
    });
    let result = (text, PROJECT_COLORS[index]);
    CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() >= 1024 {
            map.clear();
        }
        map.insert(title.to_owned(), result.clone());
    });
    result
}

pub fn monogram(title: &str) -> String {
    project_identity(title).0
}

/// A Git LFS file's card: its object, whether the server has it, and what
/// that means for the preview.
fn lfs_view(
    preview: &crate::model::Preview,
    lfs: &domovoi_model::typed::ProjectFileLfs,
) -> crate::view::LfsView {
    use domovoi_model::typed::LfsObjectState as State;
    let (state_label, message) = match &lfs.state {
        State::Cached if preview.image_url.is_none() && preview.text.is_empty() => {
            ("Stored locally", Some("Binary file stored in Git LFS."))
        }
        State::Cached => ("Stored locally", None),
        State::Missing => (
            "Not downloaded",
            Some("This file is kept in Git LFS, and its object isn't on the server yet."),
        ),
        State::TooLarge => (
            "Too large to preview",
            Some("Its Git LFS object is over the 20 MB preview limit."),
        ),
        State::Mismatch => (
            "Doesn't match its pointer",
            Some("The server's copy of this Git LFS object differs from its pointer."),
        ),
        State::Unsupported => (
            "Uses Git LFS extensions",
            Some("The object is stored transformed by Git LFS extensions, so it can't be shown."),
        ),
        State::Other(state) => (state.as_ref(), None),
    };
    crate::view::LfsView {
        oid: lfs.oid.clone(),
        oid_short: lfs.oid.chars().take(10).collect(),
        size_label: bytes_label(lfs.size as f64),
        state: lfs.state.as_str().to_owned(),
        state_label: state_label.to_owned(),
        message: preview.fetch_error.clone().or(message.map(str::to_owned)),
        can_fetch: lfs.state == State::Missing,
        fetching: preview.fetching,
    }
}

/// Builds an `LfsView` for a git diff image side.
pub(crate) fn diff_image_lfs_view(
    lfs: &domovoi_model::typed::ProjectFileLfs,
    fetch_error: Option<&str>,
    fetching: bool,
) -> crate::view::LfsView {
    use domovoi_model::typed::LfsObjectState as State;
    let (state_label, message) = match &lfs.state {
        State::Cached => ("Stored locally", None),
        State::Missing => (
            "Not downloaded",
            Some("This image is kept in Git LFS and isn't on the server yet."),
        ),
        State::TooLarge => (
            "Too large to preview",
            Some("Its Git LFS object exceeds the 20 MB preview limit."),
        ),
        State::Mismatch => (
            "Doesn't match its pointer",
            Some("The server's copy of this Git LFS object differs from its pointer."),
        ),
        State::Unsupported => (
            "Uses Git LFS extensions",
            Some("The object is stored transformed by Git LFS extensions."),
        ),
        State::Other(state) => (state.as_ref(), None),
    };
    crate::view::LfsView {
        oid: lfs.oid.clone(),
        oid_short: lfs.oid.chars().take(10).collect(),
        size_label: bytes_label(lfs.size as f64),
        state: lfs.state.as_str().to_owned(),
        state_label: state_label.to_owned(),
        message: fetch_error.map(str::to_owned).or(message.map(str::to_owned)),
        can_fetch: lfs.state == State::Missing,
        fetching,
    }
}

pub fn bytes_label(n: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn count_label(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// Captured checkpoints of the thread, oldest first.
pub fn checkpoints(thread: &Thread) -> Vec<CheckpointView> {
    // A checkpoint that lists no files takes them from its row in the timeline.
    let mut rows: Option<FxHashMap<&CheckpointId, &[CheckpointFileSummary]>> = None;
    // Where the thread works now: it has a scope for each folder it was in.
    let here = thread
        .checkpoint_scopes
        .iter()
        .filter(|scope| scope.kind == CheckpointScopeKind::RootRun)
        .max_by_key(|scope| scope.ordinal_within_parent)
        .map(|scope| &scope.id);
    let mut out: Vec<CheckpointView> = thread
        .checkpoints
        .iter()
        .filter(|c| {
            c.ordinal_within_scope > 0
                // A later folder's starting point is no turn's.
                && !(c.run_id.is_none() && c.scope_id.as_str().contains(":folder:"))
                && !matches!(c.status, CheckpointStatus::Stale | CheckpointStatus::Error)
        })
        .map(|c| {
            let files: &[CheckpointFileSummary] = if c.files.is_empty() {
                rows.get_or_insert_with(|| checkpoint_rows(thread))
                    .get(&c.id)
                    .copied()
                    .unwrap_or_default()
            } else {
                &c.files
            };
            let n = c.ordinal_within_scope as u32;
            CheckpointView {
                id: c.id.as_str().to_owned(),
                scope_id: c.scope_id.as_str().to_owned(),
                turn_count: n,
                label: format!("Turn {n}"),
                files_changed: files.len() as u32,
                additions: files
                    .iter()
                    .fold(0u32, |sum, f| sum.saturating_add(f.additions as u32)),
                deletions: files
                    .iter()
                    .fold(0u32, |sum, f| sum.saturating_add(f.deletions as u32)),
                can_revert: here.is_none_or(|here| *here == c.scope_id),
                files: files
                    .iter()
                    .map(|f| ChangedFileView {
                        path: f.path.clone(),
                        insertions: narrow(f.additions),
                        deletions: narrow(f.deletions),
                    })
                    .collect(),
                diff_source: format!("turn:{n}"),
            }
        })
        .collect();
    out.sort_by_key(|c| c.turn_count);
    out
}

/// The files each checkpoint's first row in the timeline lists.
fn checkpoint_rows(thread: &Thread) -> FxHashMap<&CheckpointId, &[CheckpointFileSummary]> {
    let mut rows = FxHashMap::default();
    for item in &thread.turn_items {
        if let TurnItem::Checkpoint(row) = item {
            rows.entry(&row.checkpoint_id)
                .or_insert(row.files.as_slice());
        }
    }
    rows
}

pub fn view(model: &Model) -> ViewModel {
    let sidebar = sidebar(model);
    let (thread, panel) = thread_and_panel(model);
    ViewModel {
        bots: crate::bots::view(model),
        connection: connection(model, sidebar.threads_needing_attention),
        toast: toast(model),
        sidebar,
        route: if model.selected_thread.is_some() && model.route == "thread" {
            "thread".to_owned()
        } else if model.route == crate::client::ScreenRoute::Empty {
            "empty".to_owned()
        } else {
            model.route.as_str().to_owned()
        },
        thread,
        composer: composer(model),
        panel,
        side_chat: side_chat(model),
        task_inspector: crate::task_inspector::view(model),
        palette: palette(model),
        settings: settings(model),
        pull_requests: pull_requests(model),
        issues: crate::issues::view(model),
        limits: limits(model),
        usage: usage(model),
        agent_sessions: agent_sessions(model),
        folder_browser: folder_browser(model),
        clone_sheet: crate::project_clone::sheet(model),
        clones: crate::project_clone::rows(model),
        diagrams: crate::diagrams::view(model),
        workspace_terminals: crate::host_terminals::view(model),
    }
}

/// The open thread's page, and the panel beside it, which lists the page's artifacts.
pub(crate) fn thread_and_panel(model: &Model) -> (Option<ThreadPageView>, PanelView) {
    let (thread, collected) = match thread_page(model) {
        Some((page, collected)) => (Some(page), collected),
        None => (None, Vec::new()),
    };
    let panel = panel(model, &collected);
    (thread, panel)
}

pub(crate) fn toast(model: &Model) -> Option<ToastView> {
    model.toast.as_ref().map(|t| ToastView {
        id: t.id,
        kind: t.kind.clone(),
        message: t.message.clone(),
        action_label: t.action_label.clone(),
        queued: model.toast_queue.len() as u32,
    })
}

pub(crate) fn palette(model: &Model) -> Option<PaletteView> {
    model.palette.as_ref().map(|p| PaletteView {
        query: p.query.clone(),
        items: palette_items(model),
        highlighted: p.highlighted as u32,
        mode: if p.mode.is_empty() {
            "commands".into()
        } else {
            p.mode.clone()
        },
        placeholder: match p.mode.as_str() {
            "files" => "Go to file…".into(),
            "content" => "Search in project…".into(),
            _ => "Type a command or search threads…".into(),
        },
        searching: p.searching,
    })
}

/// The connection, with how many threads work and how many wait on the user.
pub(crate) fn connection(model: &Model, attention: u32) -> ConnectionView {
    let env = model.environment.as_ref();
    let reconnect = if model.connection == Connection::Reconnecting && !model.in_flight {
        model.retry_in
    } else {
        0
    };
    let remote = model
        .active_environment()
        .is_some_and(crate::model::Environment::is_remote);
    ConnectionView {
        showing_saved: model.from_cache,
        state: match model.connection {
            Connection::Disconnected => "disconnected",
            Connection::Pairing => "pairing",
            Connection::Connecting => "connecting",
            Connection::Connected => "connected",
            Connection::Reconnecting => "reconnecting",
            Connection::Failed => "failed",
        }
        .into(),
        server_url: model.server_url.clone(),
        error: model.error.clone(),
        server_version: env
            .map(|env| env.server_version.clone())
            .unwrap_or_default(),
        environment_label: env.map(|env| env.label.clone()).unwrap_or_default(),
        platform: env
            .map(|env| {
                format!(
                    "{} {}",
                    env.platform.os.as_str(),
                    env.platform.arch.as_str()
                )
                .trim()
                .to_owned()
            })
            .unwrap_or_default(),
        reconnect_in_seconds: reconnect,
        environments: model
            .environments
            .iter()
            .map(|e| EnvironmentView {
                id: e.id.clone(),
                label: e.label.clone(),
                detail: if e.is_remote() {
                    let key = crate::environments::endpoint_key(&e.ticket);
                    format!("Remote · {}", crate::environments::prefix(&key, 10))
                } else {
                    e.url.clone()
                },
                remote: e.is_remote(),
                active: model.active_env.as_deref() == Some(e.id.as_str()),
                server_id: e.server_id.clone(),
                companion: crate::companion::resolve(Some(e)),
            })
            .collect(),
        active_environment_id: model.active_env.clone().unwrap_or_default(),
        remote: model
            .active_environment()
            .is_some_and(crate::model::Environment::is_remote),
        path: if model.tunnel.connected {
            model.tunnel.path.clone()
        } else {
            String::new()
        },
        rtt_ms: model.tunnel.rtt_ms,
        // Not while this machine's server is signing the app in: there is no code to ask for.
        needs_pairing: model.active_env.is_some()
            && (model.token.is_none() || model.server_changed)
            && !model.local_signing_in(),
        server_changed: model.server_changed,
        hint: if model.connection != Connection::Reconnecting || model.reconnect_attempts < 6 {
            String::new()
        } else if remote {
            "Still trying. If this server was reinstalled or its remote access reset, its link changed: pair again with a new link.".into()
        } else {
            "Still trying. Is this device on the same network as the server, and is the server running? Away from that network, pair with a remote link instead.".into()
        },
        retry_gen: model.retry_gen,
        offline: model.offline,
        attempting: model.in_flight,
        companion: crate::companion::resolve(model.active_environment()),
        same_device: crate::environments::is_same_device(model),
        activity: ActivityView {
            working: crate::sidebar::live_threads(model)
                .filter(|thread| shell_status(thread) == ShellStatus::Working)
                .count() as u32,
            attention,
            beat: model.companion_beat.0.clone(),
            beat_seq: model.companion_beat.1,
        },
        local_server: local_server(model),
        link_request: link_request(model),
        machine_warning: crate::machine_warning::view(model),
        action_result: model.last_background_action.clone(),
    }
}

fn sign_in_view(state: Option<&domovoi_model::typed::ProviderAuthState>) -> ProviderSignInView {
    let Some(a) = state else {
        return ProviderSignInView {
            phase: "idle".into(),
            ..Default::default()
        };
    };
    let interaction = a.interaction.as_ref().filter(|i| i.kind == "browser");
    ProviderSignInView {
        phase: a.phase.clone(),
        message: a.message.clone().unwrap_or_default(),
        url: interaction
            .and_then(|i| i.url.clone())
            .or_else(|| a.authorization_url.clone())
            .filter(|_| a.phase == "waiting")
            .unwrap_or_default(),
        takes_redirect: a.phase == "waiting"
            && interaction
                .and_then(|i| i.accepts_callback)
                .unwrap_or(false),
        busy: a.busy(),
        terminal_id: a.terminal_id.clone().unwrap_or_default(),
    }
}

fn install_view(state: Option<&domovoi_model::typed::ProviderInstallState>) -> ProviderInstallView {
    let Some(i) = state else {
        return ProviderInstallView {
            phase: "idle".into(),
            ..Default::default()
        };
    };
    let mb = |b: u64| format!("{:.0} MB", b as f64 / 1_048_576.0);
    let progress = i
        .total_bytes
        .filter(|t| *t > 0)
        .map_or(0, |t| (i.downloaded_bytes.min(t) * 1000 / t) as u32);
    let progress_label = match (i.phase.as_str(), i.total_bytes) {
        ("downloading", Some(t)) => format!("{} of {}", mb(i.downloaded_bytes), mb(t)),
        ("downloading", None) => mb(i.downloaded_bytes),
        _ => String::new(),
    };
    let (installed, offered) = (
        i.installed_version.clone().unwrap_or_default(),
        i.version.clone().unwrap_or_default(),
    );
    ProviderInstallView {
        phase: i.phase.clone(),
        message: i.message.clone().unwrap_or_default(),
        busy: i.busy(),
        progress,
        progress_label,
        update_available: !i.busy()
            && !installed.is_empty()
            && !offered.is_empty()
            && installed != offered,
        installed_version: installed,
        offered_version: offered,
        can_remove: i.can_remove,
    }
}

/// An instance's settings for its editor: Antigravity's, and those of a Claude
/// account that was added (the built-in one is the server user's own).
fn provider_config_view(
    model: &Model,
    p: &domovoi_model::typed::ServerProvider,
) -> ProviderConfigView {
    let id = p.instance_id.as_str();
    let claude = p.driver.as_str() == "claudeAgent" && id != "claudeAgent";
    if p.driver.as_str() != "antigravity" && !claude {
        return ProviderConfigView::default();
    }
    let configured = model
        .settings
        .as_ref()
        .and_then(|s| s.provider_instances.as_ref())
        .and_then(|i| i.get(&p.instance_id));
    if claude {
        return ProviderConfigView {
            editable: true,
            display_name: configured
                .and_then(|c| c.display_name.clone())
                .unwrap_or_default(),
            config_dir: configured
                .and_then(|c| c.environment.as_ref())
                .and_then(|env| env.iter().rfind(|v| v.name == "CLAUDE_CONFIG_DIR"))
                .and_then(|v| v.value.clone())
                .unwrap_or_default(),
            ..Default::default()
        };
    }
    let c = configured
        .and_then(|c| c.config.clone())
        .unwrap_or(Value::Null);
    let text = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
    let built_in = id == "antigravity";
    // The machine has one Google sign-in for agy: added instances use a key or Vertex.
    let methods: &[(&str, &str)] = if built_in {
        &[
            ("oauth-personal", "Google account"),
            ("oauth-business", "Gemini Enterprise"),
            ("gemini-api-key", "Gemini API key"),
            ("agent-platform", "Agent Platform (Vertex AI)"),
        ]
    } else {
        &[
            ("gemini-api-key", "Gemini API key"),
            ("agent-platform", "Agent Platform (Vertex AI)"),
        ]
    };
    let method = c["authMethod"].as_str().map_or_else(
        || {
            if built_in {
                "oauth-personal"
            } else {
                "gemini-api-key"
            }
            .to_owned()
        },
        str::to_owned,
    );
    ProviderConfigView {
        editable: true,
        built_in,
        display_name: configured
            .and_then(|c| c.display_name.clone())
            .unwrap_or_default(),
        auth_method: method,
        auth_methods: methods
            .iter()
            .map(|(v, l)| ChoiceView {
                value: (*v).into(),
                label: (*l).into(),
            })
            .collect(),
        has_api_key: c["apiKey"].as_str().is_some_and(|k| !k.is_empty()),
        gcp_project: text("gcpProject"),
        gcp_location: text("gcpLocation"),
        binary_path: text("binaryPath"),
        config_dir: String::new(),
    }
}

/// The agent a scan found sessions of, as named to the user. Sessions are
/// imported only from Claude Code, Codex and Pi, and a Claude instance can
/// have any id, so anything else unknown stays Claude Code.
pub fn source_label(source: &str) -> &'static str {
    match source {
        s if s.starts_with("codex") => "Codex",
        s if s.starts_with("pi") => "Pi",
        s if s.starts_with("antigravity") => "Antigravity",
        s if s.starts_with("opencode") => "OpenCode",
        _ => "Claude Code",
    }
}

fn agent_sessions(model: &Model) -> AgentSessionsView {
    let st = &model.sessions;
    let two_weeks_ago = crate::app::iso_from_millis(model.shown_ms - 14 * 24 * 60 * 60 * 1000);
    let candidates: Vec<AgentSessionCandidateView> = st
        .candidates
        .iter()
        .map(|c| {
            let sources: Vec<&str> = c.sources.iter().map(|x| source_label(x.as_str())).collect();
            let count = narrow(c.thread_count);
            let last = c.last_active_at.as_ref().map_or("", Timestamp::as_str);
            let sessions = match count {
                0 => "nothing from the last 30 days".to_owned(),
                1 => "1 session".to_owned(),
                n => format!("{n} sessions"),
            };
            AgentSessionCandidateView {
                path: c.path.clone(),
                title: c.title.clone(),
                sources: sources.join(" · "),
                thread_count: count,
                detail: match age_label(model.shown_ms, last).as_str() {
                    "now" => format!("{sessions} · active now"),
                    age => format!("{sessions} · {age} ago"),
                },
                already_imported: c.already_imported,
                recent: last >= two_weeks_ago.as_str() && count > 0,
            }
        })
        .collect();
    AgentSessionsView {
        scanned: st.scanned,
        scanning: st.scanning,
        importing: st.importing(),
        done: st.done,
        total: st.total,
        error: st.error.clone(),
        available: candidates
            .iter()
            .filter(|c| !c.already_imported && c.thread_count > 0)
            .count() as u32,
        candidates,
    }
}

fn folder_browser(model: &Model) -> FolderBrowserView {
    let b = &model.browser;
    FolderBrowserView {
        path: b.path.clone(),
        parent_path: b.parent.clone(),
        entries: b
            .entries
            .iter()
            .map(|e| FolderEntryView {
                name: e.name.clone(),
                full_path: e.full_path.clone(),
            })
            .collect(),
        loading: b.loading,
        error: b.error.clone(),
        is_project: model
            .projects
            .iter()
            .any(|p| crate::tools::same_path(&p.workspace_root, &b.path)),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod worktree_identity_tests {
    use super::*;
    use crate::model::KnownWorktree;

    #[test]
    fn formats_branch_detached_and_missing_worktree_labels() {
        let mut model = Model::default();
        model.composer.worktree_entries = vec![
            KnownWorktree {
                path: "/repo/.claude/worktrees/feat".into(),
                branch: Some("feat/x".into()),
                head: Some("abc".into()),
                main: false,
                detached: false,
                prunable: false,
            },
            KnownWorktree {
                path: "/repo/.claude/worktrees/det".into(),
                branch: None,
                head: Some("def".into()),
                main: false,
                detached: true,
                prunable: false,
            },
            KnownWorktree {
                path: "/repo/.claude/worktrees/gone".into(),
                branch: Some("feat/gone".into()),
                head: Some("ghi".into()),
                main: false,
                detached: false,
                prunable: true,
            },
        ];

        assert_eq!(
            worktree_label(&model, Some("/repo/.claude/worktrees/feat"), Some("feat/x")).as_deref(),
            Some("feat · feat/x")
        );
        assert_eq!(
            worktree_label(&model, Some("/repo/.claude/worktrees/det"), None).as_deref(),
            Some("det · detached")
        );
        assert_eq!(
            worktree_label(&model, Some("/repo/.claude/worktrees/gone"), Some("feat/gone"))
                .as_deref(),
            Some("gone · missing")
        );
        assert_eq!(worktree_label(&model, None, Some("main")), None);

        let views = worktree_views(&model, "/repo/.claude/worktrees/det");
        assert_eq!(views.len(), 3);
        assert!(views[1].current && views[1].detached && !views[1].missing);
        assert!(views[2].missing);
    }
}
