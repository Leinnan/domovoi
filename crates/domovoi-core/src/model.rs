//! The core's state. What the server sends is held as the records of
//! `domovoi_model::typed`, read once where a reply or a stream item arrives
//! (`replies.rs`): the open thread as a `Thread`, the lists, the settings
//! and the pages as the records their RPCs answer with. Everything the UI
//! needs is derived from them in `present.rs`.

use crate::client::{ClientSurface, PanelTab, ScreenRoute, TabAvailability};
use crate::rpc::RpcClient;
use crate::terminal::Session;
use crate::view::ModelOption;
use domovoi_model::typed::{
    AgentSessionProjectCandidate, AuthAccessSnapshot, DatabaseStorageStatus,
    ExecutionEnvironmentDescriptor, FilesystemBrowseEntry, FindInThreadResult,
    HostResourcesSnapshot, InteractionMode, LastUsedModelSelection, ProjectEntry, ProjectShell,
    PullRequestListEntry, PullRequestSummary, RemoteAccessStatus, RemotePairingLink,
    ResolvedKeybindingRule, RuntimeMode, ScheduledTask, ServerProcessDiagnosticsResult,
    ServerProvider, ServerSettings, ShellStatus, StorageCleanupReport, TerminalSummary, Thread,
    ThreadSearchMatch, ThreadShell, UsageSummary, VcsStatusLocal, VcsStatusRemote,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Disconnected,
    Pairing,
    Connecting,
    Connected,
    Reconnecting,
    Failed,
}

/// A server this device knows: local (an HTTP URL) or remote (an iroh
/// ticket). Saved by the shell; its bearer token is stored separately.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub ticket: String,
    /// The server's own environment id (from its welcome), which push
    /// notifications name.
    #[serde(default)]
    pub server_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<crate::companion::CompanionLook>,
}

/// A `domovoi://connect` link that reached the app from outside, held until
/// the user says whether to follow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRequest {
    pub id: u32,
    pub link: crate::environments::Link,
}

/// Retries back off 2, 4, 8, 16 then 30 s, each spread by up to ±25 % so
/// clients of a restarted server do not all come back at once.
pub fn retry_delay(attempts: u32, jitter: f64) -> u32 {
    let base = (1u32 << attempts.clamp(1, 5)).min(30) as f64;
    (base * (0.75 + 0.5 * jitter.clamp(0.0, 1.0)))
        .round()
        .max(1.0) as u32
}

impl Environment {
    pub fn is_remote(&self) -> bool {
        !self.ticket.is_empty()
    }
}

/// The shell's iroh bridge for the active remote environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TunnelState {
    pub port: Option<u16>,
    pub connected: bool,
    /// `direct` | `relay` | empty
    pub path: String,
    pub rtt_ms: u32,
    pub error: String,
}

/// An image's URLs and what else `assets.createUrl` said of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetDetail {
    /// Relative to the server, like `Model::asset_urls`.
    pub url: String,
    /// A smaller rendering for a tile (relative); empty for none.
    pub thumbnail_url: String,
    /// What the image's bytes may be cached under across URLs (its SHA-256);
    /// empty when the server gives none.
    pub cache_key: String,
    pub width: u32,
    pub height: u32,
}

/// A Live Activity's push token, and the server whose thread it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRegistration {
    /// The server's own id (empty: the one in use when it was registered).
    pub server_id: String,
    pub thread_id: String,
    pub token: String,
    /// The APNs host: `sandbox` or `production`.
    pub environment: String,
}

#[derive(Default)]
pub struct Model {
    pub now_ms: i64,
    /// The time the view's relative ages ("2 min ago") are told from: `now_ms`
    /// when the view was last built whole. A quiet tick moves `now_ms` only,
    /// so it changes nothing shown.
    pub shown_ms: i64,
    /// The time the open thread's running agents are timed to: `shown_ms`, or
    /// later when the thread's page alone was built again since.
    pub page_ms: i64,
    /// The device's IANA time zone (empty means UTC) and current UTC offset.
    pub time_zone: String,
    pub utc_offset_secs: i32,
    pub focused: bool,
    /// The kind of shell this core runs in.
    pub surface: ClientSurface,
    pub device_label: String,
    pub device_os: String,

    pub environments: Vec<Environment>,
    /// Environments in `environments` that are not saved yet: made for a
    /// sign-in that has not succeeded. One becomes saved when it signs in
    /// (`environments::signed_in`) and is dropped when another is picked, so
    /// a failed first pairing leaves nothing behind.
    pub unsaved: HashSet<String>,
    /// A newer ticket for a saved remote server (its id, the ticket), from a
    /// link: used for the attempt under way, and saved once the server has
    /// accepted this device through it.
    pub pending_ticket: Option<(String, String)>,
    /// The server running on this machine, as its descriptor says (desktop).
    pub local_server: Option<crate::local::LocalServer>,
    /// `localAuto` has been read from the store ...
    pub local_auto_known: bool,
    /// ... and this install has signed in to its machine's server by itself
    /// before (or a server was forgotten): it does not do so again.
    pub local_auto_done: bool,
    /// The server a silent sign-in was last tried for: none again until a
    /// connection succeeds or the descriptor changes, so a server that keeps
    /// refusing is not asked in a loop.
    pub local_tried: Option<crate::local::LocalServer>,
    /// A sign-in to this machine's server, under way.
    pub local_attempt: Option<crate::local::LocalAttempt>,
    /// A link from outside the app, waiting for the user's answer.
    pub link_request: Option<LinkRequest>,
    /// Numbers link requests: an answer to an earlier one is ignored.
    pub link_counter: u32,
    pub active_env: Option<String>,
    pub pending_terminal_target: Option<(String, String, String)>,
    /// The active environment's bearer token.
    pub token: Option<String>,
    /// A pairing code waiting for the tunnel to come up.
    pub pending_code: Option<String>,
    pub tunnel: TunnelState,
    /// In the background (mobile): no reconnects until `Resume`.
    pub suspended: bool,
    /// Numbers the current connection attempt. Replies (HTTP, socket) carry
    /// the attempt they belong to; one from an abandoned attempt (another
    /// server selected, suspended, retried) is ignored.
    pub attempt: u64,
    /// Numbers the current tunnel; its stream's outputs carry it.
    pub tunnel_gen: u64,
    /// An attempt is under way: `Reconnect` waits for it.
    pub in_flight: bool,
    /// `Launch` is restoring saved servers; links and notification taps
    /// arriving meanwhile wait in `deferred`.
    pub launching: bool,
    pub deferred: Vec<crate::app::Event>,
    /// Seconds until the next retry (with jitter), while reconnecting.
    pub retry_in: u32,
    /// Numbers each scheduled retry: the shell's timer carries it back, and
    /// a timer for an older one is ignored.
    pub retry_gen: u64,
    /// The device has no network: no retries until it is back.
    pub offline: bool,
    /// Consecutive 400/403/404 answers to the ticket request (a proxy or
    /// captive portal answers those too; only a repeat means it).
    pub refusals: u32,
    /// The last sequence the shell stream delivered, to resume from.
    pub shell_sequence: Option<u64>,
    /// Drafts and unsent messages of the other servers, by environment id.
    pub parked: HashMap<String, Parked>,
    /// What the next commit of each workspace says.
    pub commits: crate::commit_draft::CommitDrafts,
    /// Settings before a change the server has not confirmed yet.
    pub settings_before: Option<Option<ServerSettings>>,
    /// When the last tick rendered (ticks every few seconds; relative times
    /// only need a render now and then).
    pub tick_rendered_ms: i64,
    /// The server refuses this device for good (not found, forbidden): no
    /// retries; pair again or forget it.
    pub server_changed: bool,
    /// This device's APNs token and environment (`sandbox` | `production`).
    pub push_token: Option<(String, String)>,
    /// This device's UnifiedPush endpoint and Web Push keys (`p256dh`, `auth`).
    pub push_endpoint: Option<(String, String, String)>,
    /// The Live Activities under way, each registered with its own server.
    pub activity_tokens: Vec<ActivityRegistration>,
    /// This device's token that starts Live Activities, and its APNs host.
    pub activity_start_token: Option<(String, String)>,
    /// Serialized `DevicePushPrefs` JSON synced to connected servers.
    pub push_prefs_json: Option<String>,
    /// Device's base64url uncompressed P-256 public key for E2EE alert pushes.
    pub push_e2ee_public_key: Option<String>,
    /// Active Fleet ("Mission Control") Live Activity tokens `(server_id, token, environment)`.
    pub fleet_activity_tokens: Vec<(String, String, String)>,
    /// Device's Fleet push-to-start token `(token, environment)`.
    pub fleet_start_token: Option<(String, String)>,
    /// Last confirmed outcome of a headless `BackgroundAction`.
    pub last_background_action: Option<crate::view::BackgroundActionResultView>,
    /// Whether the server in use can push (it says so when a token is
    /// registered); `None` until it has.
    pub push_configured: Option<bool>,

    pub connection: Connection,
    /// The HTTP base of the active environment: its URL, or the tunnel's
    /// loopback address.
    pub server_url: String,
    pub error: Option<String>,
    pub reconnect_attempts: u32,
    /// The user asked to disconnect: no automatic reconnects.
    pub manual_disconnect: bool,
    pub rpc: RpcClient,

    pub toast: Option<Toast>,
    /// Toasts waiting for the one showing to go (a few at most).
    pub toast_queue: std::collections::VecDeque<Toast>,
    pub toast_counter: u32,
    /// Drafts changed since they were last saved.
    pub drafts_dirty: bool,
    /// The thread list or open thread changed since the offline copy was saved.
    pub cache_dirty: bool,
    pub cache_saved_ms: i64,
    /// When a debounced offline cache save should run (0 = none scheduled).
    pub cache_flush_at_ms: i64,
    /// What's shown came from the offline copy (the server hasn't answered yet).
    pub from_cache: bool,
    /// Launch loads `environments` and `activeEnvironment` in parallel.
    pub launch_envs_ready: bool,
    pub launch_active_ready: bool,
    pub launch_pending_active: Option<String>,
    /// LRU index of cached thread projections `(thread_id, byte_len)` for the active server.
    pub offline_thread_lru: Vec<(String, usize)>,

    // Server state
    /// The server's settings, once its config has come.
    pub settings: Option<ServerSettings>,
    pub last_used_model_selections: Option<Vec<LastUsedModelSelection>>,
    /// The model last picked or used in each (environment, project). Kept
    /// across server switches so returning to a project restores its model.
    pub project_models: HashMap<(String, String), ModelOption>,
    /// Values typed into settings that their records cannot hold (words
    /// where a number goes), shown until the server answers.
    pub setting_misfits: Vec<(String, crate::settings::Typed)>,
    pub providers: Vec<ServerProvider>,
    /// Configured model services on the active server, with credentials
    /// reduced to whether one is stored.
    pub model_services: Vec<domovoi_model::typed::ModelService>,
    pub open_code: crate::opencode::State,
    /// Model service presets, defaults and the service editor.
    pub services: crate::services::State,
    pub keybindings: Vec<ResolvedKeybindingRule>,
    /// The server's own description of itself (from its welcome).
    pub environment: Option<ExecutionEnvironmentDescriptor>,
    pub projects: Vec<ProjectShell>,
    pub threads: Vec<ThreadShell>,
    pub archived: Vec<ThreadShell>,
    /// What the server sent that this app could not read, and so left out,
    /// by what it was: the user is told at the first of each.
    pub unreadable: HashMap<&'static str, u32>,
    /// What a thread's stream sent for another thread (or into another
    /// thread's records), and so left out. Always 0 unless something is wrong.
    pub misrouted: u32,

    // Navigation
    pub route: ScreenRoute,
    pub selected_project: Option<String>,
    pub selected_thread: Option<String>,
    pub thread: Option<Thread>,
    /// Items of the open thread's stream this app could not read, and so left
    /// out, since the thread was loaded: the user is told at the first.
    pub thread_gaps: u32,
    /// What changed since a view was last built.
    pub changes: Changes,
    /// The last sequence applied to `thread`, to resume its stream from
    /// after a reconnect instead of loading it again.
    pub thread_sequence: u64,
    pub thread_loading: bool,
    pub supports_thread_windows: bool,
    pub supports_thread_handoffs: bool,
    /// The server can move a thread to another project or folder.
    pub supports_thread_moves: bool,
    /// How short the server's machine is of memory and disk.
    pub host_pressure: domovoi_model::typed::HostPressure,
    /// The shortages whose warning was hidden, by when each began.
    pub hidden_pressure: domovoi_model::typed::HostPressureSevereSince,
    pub handoff: crate::handoff::State,
    pub thread_move: crate::thread_move::State,
    /// The server keeps MCP servers and skill switches for every agent.
    pub supports_agent_tools: bool,
    pub supports_mcp_sign_in: bool,
    pub agent_tools: crate::agent_tools::State,
    pub project_clone: crate::project_clone::State,
    pub thread_windowed: bool,
    pub thread_force_full: bool,
    pub defer_artifact_history: bool,
    pub defer_artifact_presence: bool,
    pub pending_thread_visit: Option<String>,
    pub history_before: Option<String>,
    pub history_loading: bool,
    pub history_generation: u64,
    /// Signed URLs (relative to the server) of attachments, by id; ones
    /// asked for are in `asset_urls` as empty until the answer comes.
    pub asset_urls: HashMap<String, String>,
    pub asset_url_expiries: HashMap<String, i64>,
    /// What the last answer for each of `asset_urls` said about the image:
    /// kept while a URL is asked for again, so the image stays shown (a
    /// shell holds its bytes under `cache_key`).
    pub asset_details: HashMap<String, AssetDetail>,
    pub project_icons: crate::project_icons::State,
    /// Mermaid diagrams the server draws, by the shells' keys.
    pub diagrams: crate::diagrams::State,
    /// How this device lays out the thread list (saved on the device).
    pub sidebar_layout: crate::sidebar::SidebarLayout,
    /// Unconfirmed tag assignments, by thread id or `project:<id>`.
    pub pending_tags: HashMap<String, PendingTags>,
    /// The archived list came from the server on this connection.
    pub archived_loaded: bool,
    /// What this device is notified of (saved on the device).
    pub notification_prefs: crate::notification_prefs::NotificationPrefs,
    /// The thread list shows only unread threads (and ones waiting on you).
    pub unread_only: bool,
    /// Lists hidden projects and their threads in the sidebar.
    pub show_hidden_projects: bool,
    pub show_all_projects: HashSet<String>,
    /// Sections showing all their rows, past "show more".
    pub show_all_sections: HashSet<crate::sidebar::Section>,
    /// The open thread's section when it was opened, kept while it is open.
    pub held_section: Option<(String, crate::sidebar::Section)>,
    /// A thread asked for (a fork) that opens once the server lists it.
    pub open_when_created: Option<String>,
    /// The side chat open beside the selected thread (the panel's
    /// `side-chat` tab), with its own stream and records.
    pub side_chat: Option<SideChat>,
    /// A subagent or delegated task transcript drilled into inside Tasks.
    pub task_inspector: Option<crate::task_inspector::TaskInspector>,
    /// Cached subagent family, Antigravity native child work, and open-target pref.
    pub subagents: crate::subagents::State,
    /// Side chats being made, by their fork's command id: the first message
    /// goes once the server has made the thread (even if the pane closed).
    pub side_forks: HashMap<String, SideFork>,
    /// Bumped each time a side chat opens to be typed in: shells focus its composer.
    pub side_chat_focus: u32,

    pub search: Search,
    pub find: Find,
    pub composer: Composer,
    pub panel: Panel,
    /// The selected server's Terminals workspace.
    pub workspace: crate::host_terminals::Workspace,
    pub palette: Option<Palette>,
    pub pages: Pages,
    pub sessions: AgentSessions,
    pub browser: FolderBrowser,

    /// Parsed transcript views and the records kept across thread switches.
    pub transcript_cache: crate::thread_session::TranscriptCache,
    /// Rows whose long output is shown in full.
    pub expanded: HashSet<String>,
    /// Secret requests (`secret_request` item ids) answered and waiting for
    /// the server; never what was answered.
    pub secrets_answering: HashSet<String>,
    /// The thread being started: shown, open and listed, from the moment it is
    /// sent until the server has it (its shell and its first message).
    pub starting_thread: Option<Launching>,

    /// Last status notified per thread, so each transition notifies once.
    pub notified: HashMap<String, ShellStatus>,
    pub companion_beat: (String, u64),
}

/// A pull request prepared for a new thread, linked once the thread is created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingPrLink {
    pub host: String,
    pub repository: String,
    pub number: u64,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launching {
    pub issue: Option<crate::issues::IssueDraft>,
    pub pr_link: Option<PendingPrLink>,
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub message_id: String,
    pub text: String,
}

impl Model {
    /// The thread being started, while `id` is it and the server's copy is not
    /// shown yet: no shell, or no first message in the open thread.
    pub fn launching_shown(&self, id: &str) -> Option<&Launching> {
        self.starting_thread
            .as_ref()
            .filter(|l| l.id == id)
            .filter(|l| {
                !self
                    .thread
                    .as_ref()
                    .is_some_and(|t| t.messages.contains(l.message_id.as_str()))
            })
    }
}

/// What a server's composer keeps while another server is active.
#[derive(Default)]
pub struct Parked {
    pub drafts: HashMap<String, String>,
    pub outbox: Vec<Outgoing>,
    pub model_edits: HashMap<ModelEditKey, HashMap<String, ModelOptionEdit>>,
    pub accepted_model_edits: Vec<(u64, UsedModelEdits)>,
    pub commits: HashMap<String, crate::commit_draft::CommitDraft>,
}

/// The import picker: Claude Code, Codex and Pi sessions the server found.
#[derive(Default)]
pub struct AgentSessions {
    pub scanned: bool,
    pub scanning: bool,
    pub candidates: Vec<AgentSessionProjectCandidate>,
    pub error: Option<String>,
    /// Folders still to import: (path, existing project id).
    pub queue: Vec<(String, Option<String>)>,
    pub total: u32,
    pub done: u32,
    pub imported_sessions: u64,
    pub new_projects: u32,
    pub failures: Vec<String>,
}

impl AgentSessions {
    pub fn importing(&self) -> bool {
        self.total > 0 && self.done < self.total
    }
}

/// The server folder picker (`filesystem.browse`).
#[derive(Default)]
pub struct FolderBrowser {
    pub path: String,
    pub parent: String,
    pub entries: Vec<FilesystemBrowseEntry>,
    pub loading: bool,
    pub error: Option<String>,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u32,
    pub kind: String,
    pub message: String,
    /// A button on the toast ("Undo"); empty for none.
    pub action_label: String,
    /// What the button does, for `ToastAction` (`unarchive:<thread id>`).
    pub action: String,
}

/// One message search: what was asked, and of how many threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAsk {
    pub query: String,
    pub thread_ids: Vec<String>,
    pub include_archived: bool,
}

/// Tags set on a thread or project that the server has not yet confirmed.
#[derive(Clone, Debug)]
pub struct PendingTags {
    /// The command that carries them.
    pub request: String,
    pub tag_ids: Vec<String>,
    /// What was held before, restored if the server refuses.
    pub previous: Option<Vec<String>>,
}

/// A saved search: its name and its formatted query text (grammar-safe).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub query: String,
}

#[derive(Default)]
pub struct Search {
    /// Draft text in the search field (filters not yet extracted to chips).
    pub text: String,
    /// Committed chips (from auto-extraction, Enter, or a suggestion).
    pub chips: Vec<crate::query::Chip>,
    /// The committed `OR` flag for positive free text.
    pub any: bool,
    /// Default-query chips this search has taken off (their tokens).
    pub removed_defaults: Vec<String>,
    /// Bumped when the core rewrites `text`: the field takes it only then.
    pub text_revision: u32,
    /// The search field is in use: an empty one offers the quick switcher.
    pub focused: bool,
    /// Show every result, past the first [`crate::search::ROWS_SHOWN`].
    pub show_all: bool,
    /// Guards message-search replies.
    pub revision: u32,
    pub results: Vec<ThreadSearchMatch>,
    pub searching: bool,
    /// The message search under way: one at a time, the next sent on its reply.
    pub asking: Option<MessageAsk>,
    /// What `results` (or `failed`) answer.
    pub answered: Option<MessageAsk>,
    pub failed: Option<String>,
    /// Saved searches, loaded from the device store.
    pub saved: Vec<SavedSearch>,
    /// Recent searches, newest first, loaded from the device store.
    pub recents: Vec<String>,
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub query: String,
    pub revision: u32,
    /// The server's answer to the search, once it has come.
    pub result: Option<FindInThreadResult>,
}

#[derive(Default)]
pub struct Attachment {
    pub local_id: String,
    pub name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    /// The image as the shell prepared it, sent as it is.
    pub bytes: Vec<u8>,
    /// The server's id once uploaded.
    pub id: Option<String>,
    pub uploading: bool,
    /// The id the server gave the upload under way.
    pub upload_id: Option<String>,
}

/// A git worktree returned by `vcs.listWorktrees`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownWorktree {
    pub path: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub head: Option<String>,
    #[serde(default)]
    pub main: bool,
    #[serde(default)]
    pub detached: bool,
    #[serde(default)]
    pub prunable: bool,
}

#[derive(Default)]
pub struct Composer {
    pub issue_drafts: HashMap<String, crate::issues::IssueDraft>,
    pub issue_handoff: u32,
    pub issue_picker: Option<crate::issues::Picker>,
    pub issue_picker_revision: u64,
    pub issue_probes: HashMap<String, crate::issues::IssueProbe>,
    pub issue_probe_revision: u64,
    /// Drafts per thread id, or `new:<project id>` for a new thread.
    pub drafts: HashMap<String, String>,
    pub draft_revision: u32,
    pub attachments: Vec<Attachment>,
    pub model: Option<ModelOption>,
    /// The model picker's search.
    pub model_query: String,
    /// The model picker lists hidden models too.
    pub show_hidden_models: bool,
    pub model_edits: HashMap<ModelEditKey, HashMap<String, ModelOptionEdit>>,
    pub model_edit_revision: u64,
    /// Accepted sends whose selections are still on their way through the config stream.
    pub accepted_model_edits: Vec<(u64, UsedModelEdits)>,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    pub workspace_mode: String,
    /// A new thread goes into this checked-out worktree (a pull request's):
    /// path, branch, and how the composer names it.
    pub existing_worktree: Option<(String, String, String)>,
    /// The pull request to link to the new thread once it launches.
    pub pending_pr_link: Option<PendingPrLink>,
    pub base_branch: Option<String>,
    pub branches: Vec<String>,
    /// All known worktrees (including detached and prunable) from `vcs.listWorktrees`.
    pub worktree_entries: Vec<KnownWorktree>,
    pub branches_cwd: String,
    pub mention: Option<Mention>,
    pub linked_machines: Option<LinkedMachines>,
    /// Where the `@` of a mention the user dismissed (Escape) is: typing on
    /// after it doesn't open the list again until a new `@` starts.
    pub mention_dismissed_at: Option<usize>,
    pub sending: bool,
    /// A message waiting for its attachments to upload.
    pub pending_send: Option<String>,
    /// Where that message goes and which options it uses, fixed when it was sent.
    pub upload_target: Option<crate::update::SendTarget>,
    /// The message being sent goes into the turn under way (`Steer`).
    pub steer_next: bool,
    /// Messages and new threads sent but not yet answered. A dropped
    /// connection sends them again on reconnect (the server answers a
    /// repeated `commandId` from its receipt, so nothing runs twice).
    pub outbox: Vec<Outgoing>,
    /// Drafts put aside to send later, newest first (kept on the device).
    pub stash: Vec<String>,
    /// How far back `RecallPrompt` has gone in the open thread's own
    /// messages (1: the latest), and the draft from before it started.
    pub recall: Option<(usize, String)>,
    /// When Stop was asked of the turn under way (Unix ms; 0: not asked), to
    /// offer a force stop when it doesn't end.
    pub stop_asked_ms: i64,
    /// The run Stop was asked of (a later turn isn't offered a force stop).
    pub stop_asked_run: String,
    /// The workspace's worktrees, from its branches: (branch, path).
    pub worktrees: Vec<(String, String)>,
    /// Bumped by `/model` for the shell to open its model picker.
    pub model_picker_requested: u32,
    /// The provider's predicted next prompt, tied to one completed run.
    pub prompt_suggestion: Option<domovoi_model::typed::PromptSuggestion>,
    /// Runs whose suggestion the user dismissed in this app session.
    pub prompt_suggestion_dismissed: std::collections::HashSet<String>,
    /// The thread currently subscribed to provider predictions.
    pub prompt_suggestion_thread: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModelEditKey {
    pub draft: String,
    pub instance: String,
    pub model: String,
}

pub struct ModelOptionEdit {
    pub value: String,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub struct UsedModelEdits {
    pub key: ModelEditKey,
    pub revision: u64,
}

/// A send waiting for the server's answer.
#[derive(Debug, Clone)]
pub struct Outgoing {
    /// The request as it is sent, and sent again after a dropped connection:
    /// a command or a launch, as the record the server reads.
    pub request: crate::requests::Request,
    /// The message it adds to a thread, if it is one.
    pub message_id: Option<String>,
    pub route: crate::rpc::Route,
    /// Names it in an error ("Send message", "Stop").
    pub label: String,
    /// Where the text goes back if it never arrives.
    pub draft_key: String,
    pub text: String,
    /// When it was last sent.
    pub sent_ms: i64,
    pub model_edits: Option<UsedModelEdits>,
    /// The project model to remember once the server accepts this send.
    pub project_model: Option<UsedProjectModel>,
}

/// The model an accepted send used, for its project's remembered choice.
#[derive(Debug, Clone)]
pub struct UsedProjectModel {
    pub environment_id: String,
    pub project_id: String,
    pub model: ModelOption,
}

#[derive(Default)]
pub struct Mention {
    pub query: String,
    pub revision: u32,
    /// Threads, machines and models the query names, found when it changed.
    pub picks: Vec<MentionPick>,
    /// Files and folders the server found.
    pub results: Vec<ProjectEntry>,
    /// Into `picks` then `results`.
    pub highlighted: usize,
}

impl Mention {
    pub fn len(&self) -> usize {
        self.picks.len() + self.results.len()
    }
}

/// A thread, machine or model in the `@` list: what picking it writes
/// (`domovoi_model::mentions`) and how it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionPick {
    /// `bot` | `thread` | `machine` | `model`
    pub kind: &'static str,
    pub token: String,
    pub label: String,
    pub detail: String,
    /// A model's provider driver, for its icon.
    pub provider: String,
    /// A bot's picture.
    pub look: Option<crate::companion::CompanionLook>,
}

/// The machines the active server is linked to (`peerLinks.list`), for
/// `@` mentions and their chips.
#[derive(Clone, Debug, Default)]
pub struct LinkedMachines {
    pub environment: String,
    pub fetched_ms: i64,
    /// Environment id, label, and whether it answers (`reachable`…).
    pub machines: Vec<(String, String, String)>,
}

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    pub tab: PanelTab,
    /// The Files tab has two views; this is the one shown.
    pub files_mode: crate::client::FilesMode,
    pub diff: DiffState,
    pub terminals: Vec<Session>,
    pub terminal_owner: Option<String>,
    pub active_terminal: Option<String>,
    pub focus_terminal: Option<String>,
    /// Claude Code is being opened in a terminal: the panel opens no shell meanwhile.
    pub opening_claude_code: bool,
    pub terminal_counter: u32,
    pub terminal_splits: Vec<crate::terminal::SplitPreference>,
    pub interactive_terminals: std::collections::HashSet<(String, String, String)>,
    /// Every terminal the server runs (`subscribeTerminalMetadata`).
    pub terminal_summaries: Vec<TerminalSummary>,
    pub terminal_details: Vec<crate::view::TerminalDetailView>,
    pub terminal_details_available: bool,
    pub terminal_seen: HashMap<String, u64>,
    pub files: FilesState,
    pub git: GitState,
    pub artifacts: ArtifactsState,
}

#[derive(Default)]
pub struct ArtifactsState {
    pub thread_id: Option<String>,
    pub active_id: Option<String>,
    pub active_version: Option<u32>,
    /// `preview` | `code`
    pub mode: String,
    pub dark: bool,
    /// Workspace file content read for the active file-backed artifact.
    pub file_read: Option<ArtifactRead>,
    /// Signed server preview URL (`artifact-bundle`, `artifact-react`, `mermaid-diagram-svg`).
    pub preview_url: Option<ArtifactPreviewUrl>,
    /// The server's pages of this thread's artifact metadata.
    pub gallery: crate::gallery::State,
    /// Whether the open session has an artifact gallery to offer.
    pub presence: crate::gallery::PresenceState,
}

pub struct ArtifactPreviewUrl {
    pub request: String,
    pub thread: String,
    pub artifact_id: String,
    pub version: u32,
    pub dark: bool,
    pub url: Option<String>,
    pub expires_at: Option<i64>,
    pub loading: bool,
    pub error: Option<String>,
}

impl ArtifactPreviewUrl {
    pub fn matches(&self, thread_id: &str, artifact_id: &str, version: u32) -> bool {
        self.thread == thread_id && self.artifact_id == artifact_id && self.version == version
    }
}

#[derive(Default, Clone)]
pub struct DiffFileState {
    pub path: String,
    pub old_path: Option<String>,
    pub change: crate::client::DiffChangeKind,
    pub additions: u32,
    pub deletions: u32,
    pub expanded: bool,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub file: Option<crate::view::DiffFileView>,
    pub truncated: bool,
    pub request: Option<String>,
    pub expanded_context: bool,
    pub expanding_context: bool,
}

#[derive(Default, Clone)]
pub struct DiffState {
    /// A successful answer has been shown for the current context; switching
    /// views does not ask again.
    pub loaded: bool,
    pub source: String,
    pub loading: bool,
    /// Revalidating while stale file entries remain on screen.
    pub refreshing: bool,
    pub error: Option<String>,
    pub base_ref: Option<String>,
    pub head_ref: Option<String>,
    pub ignore_whitespace: bool,
    pub filter: String,
    /// Monotonic generation so stale responses for an earlier load are dropped.
    pub generation: u64,
    /// Ordered list of file entries (collapsed by default; patches load lazily).
    pub entries: Vec<DiffFileState>,
    pub truncated: bool,
    pub for_thread: Option<String>,
    pub owner: String,
}

impl DiffState {
    /// Populates entries from a full unified patch (fallback for older servers
    /// or tests that return full patches). All files start collapsed unless
    /// previously expanded.
    pub fn set_patch(&mut self, patch: &str) {
        let prev_expanded: HashSet<String> = self
            .entries
            .iter()
            .filter(|e| e.expanded)
            .map(|e| e.path.clone())
            .collect();
        let parsed = crate::diff::parse_unified(patch);
        self.entries = parsed
            .into_iter()
            .map(|mut file| {
                crate::diff::enrich_diff_file(&mut file);
                let expanded = prev_expanded.contains(&file.path);
                DiffFileState {
                    path: file.path.clone(),
                    old_path: file.old_path.clone(),
                    change: file.change,
                    additions: file.additions,
                    deletions: file.deletions,
                    expanded,
                    loading: false,
                    loaded: true,
                    error: None,
                    file: Some(file),
                    truncated: false,
                    request: None,
                    expanded_context: false,
                    expanding_context: false,
                }
            })
            .collect();
    }

    /// Populates entries from a listing without patches. A file that was open
    /// stays open, with its patch on screen until the new one is read; the
    /// caller asks for those.
    pub fn set_metadata(
        &mut self,
        stats: Vec<domovoi_model::typed::ReviewDiffFileStat>,
        base_ref: Option<String>,
        head_ref: Option<String>,
    ) {
        use crate::client::DiffChangeKind;
        use domovoi_model::typed::ReviewDiffFileChange;
        let mut previous: HashMap<String, DiffFileState> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(|e| (e.path.clone(), e))
            .collect();
        self.base_ref = base_ref;
        self.head_ref = head_ref;
        self.entries = stats
            .into_iter()
            .map(|s| {
                let change = match (&s.previous_path, s.change) {
                    (Some(_), _) => DiffChangeKind::Renamed,
                    (None, Some(ReviewDiffFileChange::Added)) => DiffChangeKind::Added,
                    (None, Some(ReviewDiffFileChange::Deleted)) => DiffChangeKind::Deleted,
                    (None, None) => DiffChangeKind::Modified,
                };
                let was = previous.remove(&s.path).unwrap_or_default();
                DiffFileState {
                    expanded: was.expanded,
                    truncated: was.expanded && was.truncated,
                    file: was.file.filter(|_| was.expanded),
                    expanded_context: was.expanded_context || was.expanding_context,
                    path: s.path,
                    old_path: s.previous_path,
                    change,
                    additions: s.additions.as_u64().unwrap_or(0) as u32,
                    deletions: s.deletions.as_u64().unwrap_or(0) as u32,
                    ..Default::default()
                }
            })
            .collect();
    }

    pub fn files(&self) -> &[DiffFileState] {
        &self.entries
    }

    pub fn clear_entries(&mut self) {
        self.entries.clear();
    }
}

#[derive(Default, Clone)]
pub struct CachedFilesTree {
    pub children: HashMap<String, Vec<ProjectEntry>>,
    pub expanded: HashSet<String>,
}

#[derive(Default)]
pub struct FilesState {
    pub root: String,
    /// Children per directory path ("" = root), pre-sorted on arrival.
    pub children: HashMap<String, Vec<ProjectEntry>>,
    pub expanded: HashSet<String>,
    pub loading: HashSet<String>,
    pub refreshing: bool,
    pub query: String,
    pub revision: u32,
    pub results: Vec<ProjectEntry>,
    pub preview: Option<Preview>,
    pub artifact_preview: Option<ArtifactRead>,
    /// Ignored files are listed (muted) unless this is set.
    pub hide_ignored: bool,
    pub next_preview_version: u64,
    /// The file whose last save was refused because it had changed on disk.
    pub save_conflict: Option<String>,
    /// LRU cache of recently opened workspaces' directory trees (max 8).
    pub tree_cache: Vec<(String, CachedFilesTree)>,
    /// LRU cache of recently previewed files `(cwd, path) -> Preview` (max 16, 8 MB).
    pub preview_cache: Vec<((String, String), Preview)>,
}

impl FilesState {
    pub const MAX_CACHED_TREES: usize = 8;
    pub const MAX_CACHED_PREVIEWS: usize = 16;
    pub const MAX_CACHED_PREVIEW_BYTES: usize = 8 * 1024 * 1024;

    pub fn park_tree(&mut self) {
        if self.root.is_empty() || self.children.is_empty() {
            return;
        }
        let root = self.root.clone();
        self.tree_cache.retain(|(r, _)| r != &root);
        self.tree_cache.push((
            root,
            CachedFilesTree {
                children: self.children.clone(),
                expanded: self.expanded.clone(),
            },
        ));
        if self.tree_cache.len() > Self::MAX_CACHED_TREES {
            self.tree_cache.remove(0);
        }
    }

    pub fn restore_tree(&mut self, root: &str) -> bool {
        if let Some(idx) = self.tree_cache.iter().position(|(r, _)| r == root) {
            let (_, cached) = self.tree_cache.remove(idx);
            self.children = cached.children;
            self.expanded = cached.expanded;
            return true;
        }
        false
    }

    pub fn cache_preview(&mut self, cwd: &str, mut preview: Preview) {
        if cwd.is_empty()
            || preview.loading
            || preview.error.is_some()
            || preview.image_url.is_some()
        {
            return;
        }
        let key = (cwd.to_owned(), preview.path.clone());
        preview.request.clear();
        preview.reading = false;
        preview.read_again = false;
        self.preview_cache.retain(|(k, _)| k != &key);
        self.preview_cache.push((key, preview));
        let mut total_bytes: usize = self.preview_cache.iter().map(|(_, p)| p.text.len()).sum();
        while self.preview_cache.len() > Self::MAX_CACHED_PREVIEWS
            || (total_bytes > Self::MAX_CACHED_PREVIEW_BYTES && !self.preview_cache.is_empty())
        {
            let (_, removed) = self.preview_cache.remove(0);
            total_bytes = total_bytes.saturating_sub(removed.text.len());
        }
    }

    pub fn take_cached_preview(&mut self, cwd: &str, path: &str) -> Option<Preview> {
        let idx = self
            .preview_cache
            .iter()
            .position(|((c, p), _)| c == cwd && p == path)?;
        let (key, preview) = self.preview_cache.remove(idx);
        self.preview_cache.push((key, preview.clone()));
        Some(preview)
    }

    pub fn invalidate_preview_cache(&mut self, cwd: &str, path: Option<&str>) {
        self.preview_cache
            .retain(|((c, p), _)| c != cwd || path.is_some_and(|target| p != target));
    }
}

pub struct ArtifactRead {
    pub request: String,
    pub thread: String,
    pub root: String,
    pub preview: Preview,
}

impl ArtifactRead {
    pub fn current(&self, model: &Model) -> bool {
        model.selected_thread.as_deref() == Some(self.thread.as_str())
            && model.active_cwd().as_deref() == Some(self.root.as_str())
    }
}

#[derive(Default, Clone)]
pub struct Preview {
    pub path: String,
    pub request: String,
    pub text: String,
    pub image_url: Option<String>,
    /// Its highlighting, worked out once when it arrives.
    pub spans: Vec<crate::view::CodeSpan>,
    pub truncated: bool,
    pub error: Option<String>,
    pub loading: bool,
    /// The file's size (a Git LFS file's: its object's).
    pub byte_length: u64,
    /// The file is kept in Git LFS: its object, and whether the server has it.
    pub lfs: Option<domovoi_model::typed::ProjectFileLfs>,
    /// `projects.fetchLfsObject` is under way for it.
    pub fetching: bool,
    /// Why fetching its Git LFS object failed.
    pub fetch_error: Option<String>,
    /// Monotonic version for client-side highlighted string caching.
    pub version: u64,
    /// A read is under way; what is shown may already be out of date.
    pub reading: bool,
    /// The file changed while it was being read: read it again.
    pub read_again: bool,
}

#[derive(Default)]
pub struct GitState {
    pub cwd: String,
    /// The checkout's own state, once the server has reported it.
    pub local: Option<VcsStatusLocal>,
    pub remote: Option<VcsStatusRemote>,
    pub busy: bool,
    pub progress: Vec<String>,
    pub error: Option<String>,
    /// Files whose changes can be opened in the Git view, by path.
    pub file_diffs: HashMap<String, GitFileDiffState>,
}

/// One file's change in the Git view. `wanted` moves on when the working tree
/// changes or the file is asked for again; `at` is the version the file or
/// error belongs to, so an answer for an old version is known to be stale.
#[derive(Default)]
pub struct GitFileDiffState {
    pub expanded: bool,
    pub error: Option<String>,
    pub file: Option<crate::view::DiffFileView>,
    pub truncated: bool,
    pub at: Option<u64>,
    pub wanted: u64,
    pub request: Option<GitFileDiffRequest>,
}

pub struct GitFileDiffRequest {
    pub id: String,
    pub wanted: u64,
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub highlighted: usize,
    /// `commands` (empty too), `files` (go to file) or `content` (search
    /// the project's files).
    pub mode: String,
    /// Names the search asked last; an older answer is dropped.
    pub revision: u32,
    pub searching: bool,
    /// What the last search found, as the palette lists it.
    pub results: Vec<crate::view::PaletteItemView>,
}

/// A webhook delivery as the task's log lists it (`ScheduledTaskWebhookDeliverySummary`).
#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookDelivery {
    pub id: String,
    pub received_at: String,
    pub method: String,
    pub outcome: String,
    pub signature_verified: bool,
    pub missing_fields: Vec<String>,
    pub error: Option<String>,
}

/// A delivery in full (`ScheduledTaskWebhookDelivery`).
#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookDeliveryDetail {
    pub query: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: String,
    pub body_truncated: bool,
    pub rendered_prompt: Option<String>,
}

impl WebhookDeliveryDetail {
    pub fn text(&self) -> String {
        let mut text = String::new();
        if !self.query.is_empty() {
            text.push_str(&format!("Query: {}\n\n", self.query));
        }
        for (name, value) in &self.headers {
            text.push_str(&format!("{name}: {value}\n"));
        }
        text.push('\n');
        text.push_str(&self.body);
        if self.body_truncated {
            text.push_str("\n… (the body was cut)");
        }
        if let Some(prompt) = &self.rendered_prompt {
            text.push_str(&format!("\n\nPrompt sent:\n{prompt}"));
        }
        text.trim().to_owned()
    }
}

/// A scheduled task's run as `scheduledTasks.listRuns` answers it.
#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduledRun {
    pub task_id: String,
    pub started_at: String,
    pub trigger: String,
    pub thread_id: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

/// The threads a provider instance's import made (`agentSessions.removeImported`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedSessions {
    /// A count or a removal is under way.
    pub busy: bool,
    /// As last counted: those a removal takes, and those work went on in here.
    pub counted: Option<(u64, u64)>,
    /// How the last removal went (or why it or the count failed).
    pub notice: String,
}

#[derive(Default)]
pub struct Pages {
    pub pull_request_sheet: Option<crate::pull_request_sheet::Sheet>,
    pub issues: crate::issues::Issues,
    pub issue_trackers: domovoi_model::typed::IssueTrackerConnectionList,
    pub issue_trackers_loaded: bool,
    /// Each provider instance's sign-in and managed install, as last reported.
    pub provider_auth: std::collections::BTreeMap<String, domovoi_model::typed::ProviderAuthState>,
    pub provider_install:
        std::collections::BTreeMap<String, domovoi_model::typed::ProviderInstallState>,
    /// Each provider instance's imported threads, as last counted or removed.
    pub provider_imported: std::collections::BTreeMap<String, ImportedSessions>,
    pub bots: crate::bots::Bots,
    pub scheduled: Vec<ScheduledTask>,
    pub scheduled_time_zone: String,
    /// Set once `LoadSettings("scheduled")` has been requested, gating the
    /// full-thread scan for `scheduled_thread_choices`.
    pub scheduled_choices_loaded: bool,
    /// Set once `LoadSettings("models")` has been requested: the Models page
    /// lists every model of every provider, so it is made only for those who open it.
    pub models_loaded: bool,
    /// The Models page's search.
    pub models_query: String,
    /// The deliveries of the webhook task last opened: its id and its log.
    pub webhook_deliveries: Option<(String, Vec<WebhookDelivery>)>,
    /// The delivery opened in full: its id, and its text once read.
    pub webhook_delivery: Option<(String, String)>,
    /// Every scheduled task's latest run (a server without run history sends none).
    pub scheduled_latest_runs: Vec<ScheduledRun>,
    /// The task whose runs are open, and its runs.
    pub scheduled_runs: Option<(String, Vec<ScheduledRun>)>,
    pub access: Option<AuthAccessSnapshot>,
    pub database: Option<DatabaseStorageStatus>,
    pub cleanup: Option<StorageCleanupReport>,
    pub storage_busy: bool,
    pub diagnostics: Option<ServerProcessDiagnosticsResult>,
    pub host: Option<HostResourcesSnapshot>,
    pub prs_loading: bool,
    pub prs: Vec<PullRequestListEntry>,
    pub prs_error: Option<String>,
    pub prs_notice: Option<String>,
    /// A pull request action or thread checkout under way (its key).
    pub pr_busy: Option<String>,
    pub pr_selected: Option<String>,
    pub pr_detail: Option<domovoi_model::typed::PullRequestDetail>,
    pub pr_summary: Option<PullRequestSummary>,
    pub pr_entry: Option<PullRequestListEntry>,
    pub pr_detail_error: Option<String>,
    pub pr_conversation: Option<domovoi_model::typed::PullRequestConversation>,
    pub pr_conversation_error: Option<String>,
    pub pr_linked_threads: Vec<domovoi_model::typed::PullRequestLinkedThread>,
    pub pr_detail_revision: u32,
    pub pr_files: Option<(Vec<crate::view::DiffFileView>, bool)>,
    pub pr_files_viewed: std::collections::BTreeSet<String>,
    pub pr_files_loading: bool,
    pub pr_files_error: Option<String>,
    pub pr_breakdown: Option<domovoi_model::typed::PullRequestChangeBreakdown>,
    pub pr_guide: Option<domovoi_model::typed::PullRequestReviewGuideResult>,
    pub pr_guide_loading: bool,
    pub pr_guide_error: Option<String>,
    pub prs_revision: u32,
    pub prs_project: Option<String>,
    pub prs_state: String,
    pub prs_query: String,
    pub prs_involvement: String,
    pub prs_checks: String,
    pub prs_review: String,
    pub prs_draft: String,
    pub prs_truncated: bool,
    pub prs_project_errors: Vec<String>,
    pub prs_viewers: Vec<String>,
    pub pr_submission: Option<(String, Option<String>)>,
    pub integration: Option<crate::view::ProjectIntegrationView>,
    pub integration_revision: u32,
    pub pr_review: Option<domovoi_model::typed::PrReviewResult>,
    pub pr_review_busy: bool,
    pub pr_review_phase_message: Option<String>,
    pub failover_status: Option<domovoi_model::typed::FailoverStatusResult>,
    pub project_indexes:
        std::collections::BTreeMap<String, domovoi_model::typed::ProjectIndexStatus>,
    pub usage_loading: bool,
    pub usage_error: Option<String>,
    pub usage: Option<UsageSummary>,
    pub usage_days: u32,
    /// Provider key (`"claude"`, `"codex"`, …) or empty for all providers.
    pub usage_provider_filter: String,
    pub usage_limits_refreshing: bool,
    /// `GET /api/domovoi/remote`; `None` on a server without remote access.
    pub remote: Option<RemoteAccessStatus>,
    /// The last minted pairing link.
    pub remote_link: Option<RemotePairingLink>,
    pub remote_busy: bool,
    pub remote_error: Option<String>,
}

/// How far an update's changes reach in the view. Nearly every update can
/// change anything. The frequent ones cannot: a streaming reply changes one
/// row's text, a step changes the open thread, another agent at work changes
/// its row in the thread list, a command changes its terminal. `FfiApp` builds
/// again only the parts named here when nothing wider happened since its last
/// view.
///
/// Every update goes through `DomovoiApp::update`, which counts it as wide unless
/// it was a socket frame that says otherwise, or an update that said how far
/// it reaches (`composer`, `nothing_shown`): a keystroke or a quiet tick must
/// not make the next streamed token build the whole view. Code that changes a
/// `Model` some other way (a test, a bench) calls `wide` itself.
#[derive(Debug, Default)]
pub struct Changes {
    /// Counts the updates that may have changed anything.
    wide: u64,
    /// Counts the rows ever named in `rows`.
    narrow: u64,
    /// The open thread's rows whose text grew, by turn item id, with their
    /// count: the newest `ROWS_KEPT` of them.
    rows: std::collections::VecDeque<(u64, String)>,
    /// A socket frame is being applied, and something in it reaches further
    /// than a row's text.
    frame_wide: bool,
    /// Counts the updates that changed the composer and nothing else.
    composer: u64,
    /// Counts the updates that changed the side chat and nothing else.
    side_chat: u64,
    /// Counts the updates that changed the task inspector and nothing else.
    task_inspector: u64,
    /// Counts the frames that changed the open thread's records.
    thread: u64,
    /// The frame being applied changes the open thread's records.
    frame_thread: bool,
    /// Counts the frames that changed a terminal's screen.
    terminal: u64,
    /// Counts the threads ever named in `others`.
    other: u64,
    /// The threads that are not open and got on with their work, with their
    /// count: the newest `ROWS_KEPT` of them.
    others: std::collections::VecDeque<(u64, String)>,
    /// The update being applied said how far it reaches.
    scoped: bool,
}

/// Where the changes stood when a view was built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    wide: u64,
    narrow: u64,
    other: u64,
    pub thread: u64,
    pub terminal: u64,
    pub composer: u64,
    pub side_chat: u64,
    pub task_inspector: u64,
}

/// A side chat beside the selected thread: a hidden fork that answers a
/// question about it while it keeps working.
#[derive(Default)]
pub struct SideChat {
    /// The thread it is beside.
    pub parent_id: String,
    /// `None` until its first message has it made.
    pub thread_id: Option<String>,
    /// Its records, once its stream sent them.
    pub thread: Option<Thread>,
    /// The last sequence applied to `thread`, to resume after a reconnect.
    pub sequence: u64,
    /// Whether the current subscription uses `orchestration.subscribeThreadWindow`.
    pub windowed: bool,
    /// Cursor for the next older page of side-chat history when windowed.
    pub history_before: Option<String>,
    /// Whether an older side-chat history request is in flight.
    pub history_loading: bool,
    /// Bumped whenever the stream resets so stale history replies are ignored.
    pub history_generation: u64,
    pub loading: bool,
    /// What was selected to ask about, until the first message takes it.
    pub quote: Option<SideQuote>,
    /// The interaction mode it is made with (`plan` unless changed first).
    pub interaction_mode: InteractionMode,
    /// Whether the panel was open, and its tab, before the side chat took it.
    pub pane_before: Option<(bool, PanelTab)>,
    /// Cached built rows and streaming markdown prefixes for this side chat.
    pub cache: crate::thread_session::TranscriptCache,
}

impl SideChat {
    /// Where its draft is kept: under its thread, or under its parent before it exists.
    pub fn draft_key(&self) -> String {
        self.thread_id
            .clone()
            .unwrap_or_else(|| format!("side:{}", self.parent_id))
    }
}

/// Text selected in a reply (or a whole reply) to ask about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideQuote {
    pub item_id: Option<String>,
    pub text: String,
}

/// A side chat being made: its first message waits for the fork.
#[derive(Clone, Debug)]
pub struct SideFork {
    pub parent_id: String,
    pub target: String,
    pub message_id: String,
    /// The message as sent: the quote, then the question.
    pub text: String,
    /// What was typed, given back with the quote if the fork fails.
    pub question: String,
    pub quote: Option<SideQuote>,
}

/// More rows than change between two views; a view further behind than
/// this is built whole.
const ROWS_KEPT: usize = 64;

impl Changes {
    /// Anything in the view may have changed.
    pub fn wide(&mut self) {
        self.wide += 1;
    }

    /// The text of this row of the open thread grew, and nothing else did.
    pub fn row(&mut self, item_id: &str) {
        self.narrow += 1;
        self.rows.push_back((self.narrow, item_id.to_owned()));
        if self.rows.len() > ROWS_KEPT {
            self.rows.pop_front();
        }
    }

    /// The frame being applied changes more than rows' text.
    pub fn frame_is_wide(&mut self) {
        self.frame_wide = true;
    }

    /// The frame being applied changes the open thread's records, and nothing
    /// the view tells about anything else.
    pub fn frame_is_threads(&mut self) {
        self.frame_thread = true;
    }

    /// The frame being applied changed what a terminal shows.
    pub fn terminal(&mut self) {
        self.terminal += 1;
    }

    /// This thread, which is not open, got on with its work: the thread list
    /// tells its state, and nothing it is known by elsewhere changed.
    pub fn other_thread(&mut self, thread_id: &str) {
        self.other += 1;
        self.others.push_back((self.other, thread_id.to_owned()));
        if self.others.len() > ROWS_KEPT {
            self.others.pop_front();
        }
    }

    /// Ends a socket frame, counted as the widest thing in it.
    pub fn end_frame(&mut self) -> Ended {
        self.scoped = false;
        let thread = std::mem::take(&mut self.frame_thread);
        if std::mem::take(&mut self.frame_wide) {
            self.wide();
            Ended::Wide
        } else if thread {
            self.thread += 1;
            Ended::Thread
        } else {
            Ended::Narrow
        }
    }

    /// The update being applied changes the composer and nothing else in the view.
    pub fn composer(&mut self) {
        self.composer += 1;
        self.scoped = true;
    }

    /// The update being applied (or the frame, if it reaches no further)
    /// changes the side chat and nothing else in the view.
    pub fn side_chat(&mut self) {
        self.side_chat += 1;
        self.scoped = true;
    }

    /// The update being applied (or the frame, if it reaches no further)
    /// changes the task inspector and nothing else in the view.
    pub fn task_inspector(&mut self) {
        self.task_inspector += 1;
        self.scoped = true;
    }

    /// The update being applied changes nothing the view shows.
    pub fn nothing_shown(&mut self) {
        self.scoped = true;
    }

    /// Ends an update that was no socket frame: wide unless it said how far
    /// it reaches.
    pub fn end_update(&mut self) -> Ended {
        if std::mem::take(&mut self.scoped) {
            Ended::Narrow
        } else {
            self.wide();
            Ended::Wide
        }
    }

    /// Where the changes stand: what a view remembers to ask about later.
    pub fn mark(&self) -> Mark {
        Mark {
            wide: self.wide,
            narrow: self.narrow,
            other: self.other,
            thread: self.thread,
            terminal: self.terminal,
            composer: self.composer,
            side_chat: self.side_chat,
            task_inspector: self.task_inspector,
        }
    }

    /// The rows whose text grew since `mark`, each once, when nothing wider
    /// changed and none has left the log; `None` otherwise.
    pub fn rows_since(&self, mark: Mark) -> Option<Vec<&str>> {
        if mark.wide != self.wide {
            return None;
        }
        named_since(&self.rows, self.narrow, mark.narrow)
    }

    /// The threads beside the open one that got on since `mark`, each once,
    /// under the same conditions.
    pub fn others_since(&self, mark: Mark) -> Option<Vec<&str>> {
        if mark.wide != self.wide {
            return None;
        }
        named_since(&self.others, self.other, mark.other)
    }
}

/// How wide an update was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Anything may have changed.
    Wide,
    /// The open thread's records changed.
    Thread,
    /// Less: a row's text, another thread's state, a terminal, or nothing.
    Narrow,
}

/// The names logged after `since`, each once; `None` when some left the log.
fn named_since(
    log: &std::collections::VecDeque<(u64, String)>,
    count: u64,
    since: u64,
) -> Option<Vec<&str>> {
    if since < count - log.len() as u64 {
        return None;
    }
    let mut ids: Vec<&str> = vec![];
    for (_, id) in log.iter().filter(|(n, _)| *n > since) {
        if !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    Some(ids)
}

impl Model {
    pub fn active_environment(&self) -> Option<&Environment> {
        let id = self.active_env.as_deref()?;
        self.environments.iter().find(|e| e.id == id)
    }

    /// A sign-in to this machine's server is under way for the current attempt.
    pub fn local_signing_in(&self) -> bool {
        self.local_attempt
            .as_ref()
            .is_some_and(|local| local.attempt == self.attempt)
    }

    /// Forgets everything learned from the server (switching environments).
    pub fn clear_server_state(&mut self) {
        // This server's unsent work waits for it to be active again.
        let mut parked = std::mem::take(&mut self.parked);
        let commits = self.commits.park();
        if let Some(id) = self.active_env.clone() {
            let drafts: HashMap<String, String> = std::mem::take(&mut self.composer.drafts)
                .into_iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .collect();
            let outbox = std::mem::take(&mut self.composer.outbox);
            let model_edits = std::mem::take(&mut self.composer.model_edits);
            let accepted_model_edits = std::mem::take(&mut self.composer.accepted_model_edits);
            if drafts.is_empty()
                && outbox.is_empty()
                && model_edits.is_empty()
                && accepted_model_edits.is_empty()
                && commits.is_empty()
            {
                parked.remove(&id);
            } else {
                parked.insert(
                    id,
                    Parked {
                        drafts,
                        outbox,
                        model_edits,
                        accepted_model_edits,
                        commits,
                    },
                );
            }
        }
        let keep = Model {
            parked,
            commits: std::mem::take(&mut self.commits),
            composer: Composer {
                model_edit_revision: self.composer.model_edit_revision,
                ..Default::default()
            },
            project_models: std::mem::take(&mut self.project_models),
            offline: self.offline,
            now_ms: self.now_ms,
            shown_ms: self.shown_ms,
            page_ms: self.page_ms,
            time_zone: self.time_zone.clone(),
            utc_offset_secs: self.utc_offset_secs,
            // Kept: a view's mark must never match a later model's by chance.
            changes: std::mem::take(&mut self.changes),
            focused: self.focused,
            surface: std::mem::take(&mut self.surface),
            device_label: std::mem::take(&mut self.device_label),
            device_os: std::mem::take(&mut self.device_os),
            environments: std::mem::take(&mut self.environments),
            unsaved: std::mem::take(&mut self.unsaved),
            pending_ticket: self.pending_ticket.take(),
            // This machine's server and a link waiting for an answer are not the active server's.
            local_server: self.local_server.take(),
            local_auto_known: self.local_auto_known,
            local_auto_done: self.local_auto_done,
            local_tried: self.local_tried.take(),
            link_request: self.link_request.take(),
            link_counter: self.link_counter,
            active_env: self.active_env.take(),
            pending_terminal_target: self.pending_terminal_target.take(),
            panel: Panel {
                terminal_splits: std::mem::take(&mut self.panel.terminal_splits),
                interactive_terminals: std::mem::take(&mut self.panel.interactive_terminals),
                ..Default::default()
            },
            token: self.token.take(),
            tunnel: std::mem::take(&mut self.tunnel),
            push_token: self.push_token.take(),
            push_endpoint: self.push_endpoint.take(),
            // Other servers' activities go on, and are theirs again on the way back.
            activity_tokens: std::mem::take(&mut self.activity_tokens),
            activity_start_token: self.activity_start_token.take(),
            push_prefs_json: self.push_prefs_json.take(),
            push_e2ee_public_key: self.push_e2ee_public_key.take(),
            fleet_activity_tokens: std::mem::take(&mut self.fleet_activity_tokens),
            fleet_start_token: self.fleet_start_token.take(),
            toast_counter: self.toast_counter,
            companion_beat: (String::new(), self.companion_beat.1),
            // Counters keep counting, so no stale reply can match a new attempt.
            attempt: self.attempt,
            tunnel_gen: self.tunnel_gen,
            launching: self.launching,
            deferred: std::mem::take(&mut self.deferred),
            sidebar_layout: std::mem::take(&mut self.sidebar_layout),
            notification_prefs: self.notification_prefs.clone(),
            // Saved searches and recents are this device's, not the server's.
            search: Search {
                saved: std::mem::take(&mut self.search.saved),
                recents: std::mem::take(&mut self.search.recents),
                text_revision: self.search.text_revision.wrapping_add(1),
                ..Default::default()
            },
            ..Default::default()
        };
        *self = keep;
    }

    /// Requests died with the socket: everything waiting on one stops
    /// waiting, so its screen can offer to try again.
    pub fn socket_lost_flags(&mut self) {
        crate::project_icons::disconnected(self);
        crate::agent_tools::disconnected(self);
        crate::project_clone::disconnected(self);
        // Not sent again: the card can be answered anew.
        self.secrets_answering.clear();
        crate::diagrams::disconnected(self);
        if self.sessions.scanning {
            self.sessions.scanning = false;
            if !self.sessions.scanned {
                self.sessions.error =
                    Some("The connection dropped while looking for sessions.".into());
            }
        }
        if self.sessions.importing() {
            let left = self.sessions.total - self.sessions.done;
            self.sessions.failures.push(format!(
                "{left} folder(s) not imported: the connection dropped"
            ));
            self.sessions.queue.clear();
            self.sessions.done = self.sessions.total;
        }
        self.search.searching = false;
        if self.browser.loading {
            self.browser.loading = false;
            self.browser.error = Some("The connection dropped. Pull to try again.".into());
        }
        crate::issues::disconnected(self);
        crate::pull_request_sheet::disconnected(self);
        self.commits.disconnected();
        let pages = &mut self.pages;
        if std::mem::take(&mut pages.prs_loading) {
            pages.prs_error = Some("The connection dropped while loading pull requests.".into());
        }
        if let Some(key) = pages.pr_busy.take() {
            pages.pr_submission = Some((
                key,
                Some("The connection dropped. Refresh the pull request before retrying.".into()),
            ));
        }
        if std::mem::take(&mut pages.pr_files_loading) {
            pages.pr_files_error =
                Some("The connection dropped while loading changed files.".into());
        }
        if std::mem::take(&mut pages.pr_guide_loading) {
            pages.pr_guide_error =
                Some("The connection dropped while loading the review guide.".into());
        }
        if pages.pr_selected.is_some() {
            if pages.pr_detail.is_none() && pages.pr_detail_error.is_none() {
                pages.pr_detail_error = Some("The connection to the server dropped.".into());
            }
            if pages.pr_conversation.is_none() && pages.pr_conversation_error.is_none() {
                pages.pr_conversation_error = Some("The connection to the server dropped.".into());
            }
        }
        if let Some(integration) = pages
            .integration
            .as_mut()
            .filter(|status| status.status == "checking")
        {
            integration.status = "failed".into();
            integration.message = "The connection to the server dropped.".into();
        }
        if self.pages.usage_loading {
            self.pages.usage_loading = false;
            if self.pages.usage.is_none() {
                self.pages.usage_error = Some("The connection dropped while loading usage.".into());
            }
        }
        self.pages.usage_limits_refreshing = false;
        self.pages.storage_busy = false;
        for imported in self.pages.provider_imported.values_mut() {
            imported.busy = false;
        }
        self.pages.remote_busy = false;
        self.panel.git.busy = false;
        self.panel.diff.loading = false;
        self.panel.diff.refreshing = false;
        // Read again once reconnected; what is shown stays meanwhile.
        self.panel.diff.loaded = false;
        for entry in &mut self.panel.diff.entries {
            entry.loading = false;
            entry.loaded = false;
            entry.error = None;
            entry.request = None;
            entry.expanding_context = false;
        }
        self.panel.files.loading.clear();
        self.panel.files.refreshing = false;
        if let Some(p) = self.panel.files.preview.as_mut() {
            p.reading = false;
            p.read_again = false;
            if p.loading {
                p.loading = false;
                p.error = Some("The connection dropped.".into());
            }
        }
        if let Some(before) = self.settings_before.take() {
            self.set_settings(before);
        }
        self.search.asking = None;
        self.search.answered = None;
        self.archived_loaded = false;
        self.composer.mention = None;
        // An upload died with the socket: nothing will finish its send, which
        // can be tried again (the draft is still there). A thread being
        // started is in the outbox and goes again on its own.
        if self.composer.pending_send.is_some()
            || self.composer.attachments.iter().any(|a| a.uploading)
        {
            self.composer.sending = false;
            self.composer.pending_send = None;
            self.composer.upload_target = None;
            for a in &mut self.composer.attachments {
                a.uploading = false;
            }
        }
    }

    /// Replaces the settings held; what was typed into the ones before goes with them.
    pub fn set_settings(&mut self, settings: Option<ServerSettings>) {
        self.settings = settings;
        self.setting_misfits.clear();
    }

    /// Something the server sent does not fit the schema this build knows
    /// and is left out: counted, and the user is told at the first of its kind.
    pub fn left_out(&mut self, what: &'static str, why: &dyn std::fmt::Display) {
        let count = self.unreadable.entry(what).or_default();
        *count += 1;
        if *count == 1 {
            self.toast("error", format!("This app can't read {what} from the server, so what it shows may be incomplete ({why})."));
        }
    }

    /// Brings back what the now active server's composer had.
    pub fn unpark(&mut self) {
        if let Some(p) = self
            .active_env
            .clone()
            .and_then(|id| self.parked.remove(&id))
        {
            self.composer.drafts = p.drafts;
            self.composer.outbox = p.outbox;
            self.composer.model_edits = p.model_edits;
            self.composer.accepted_model_edits = p.accepted_model_edits;
            self.commits.unpark(p.commits);
            self.composer.draft_revision += 1;
        }
    }

    pub fn project(&self, id: &str) -> Option<&ProjectShell> {
        self.projects.iter().find(|p| p.id.as_str() == id)
    }

    pub fn thread_shell(&self, id: &str) -> Option<&ThreadShell> {
        self.threads
            .iter()
            .find(|t| t.id.as_str() == id)
            .or_else(|| self.archived.iter().find(|t| t.id.as_str() == id))
    }

    /// The working directory of a thread: its worktree, else its project root.
    pub fn thread_cwd(&self, id: &str) -> Option<String> {
        let t = self.thread_shell(id)?;
        t.worktree_path
            .clone()
            .or_else(|| Some(self.project(t.project_id.as_str())?.workspace_root.clone()))
    }

    /// The git status for the selected session's own directory, when it has
    /// arrived. Status is per directory, so a result for another one (or for
    /// the project picker while no session is open) never counts here.
    fn selected_vcs_local(&self) -> Option<&VcsStatusLocal> {
        let thread = self.selected_thread.as_deref()?;
        let cwd = self.thread_cwd(thread)?;
        if self.panel.git.cwd != cwd {
            return None;
        }
        self.panel.git.local.as_ref()
    }

    /// The selected session's folder and the fork's code it holds, where
    /// nobody has trusted it.
    pub fn selected_untrusted_folder(
        &self,
    ) -> Option<(&str, &domovoi_model::typed::VcsUntrustedFolder)> {
        let untrusted = self.selected_vcs_local()?.untrusted.as_ref()?;
        Some((self.panel.git.cwd.as_str(), untrusted))
    }

    /// Whether the Git tab can be offered for the selected session.
    pub fn git_tab_availability(&self) -> TabAvailability {
        if self.selected_thread.is_none() {
            return TabAvailability::Absent;
        }
        match self.selected_vcs_local() {
            Some(local) if local.is_repo => TabAvailability::Present,
            Some(_) => TabAvailability::Absent,
            None => TabAvailability::Unknown,
        }
    }

    /// Whether the PR tab can be offered: the selected session is in a
    /// repository whose primary remote is on GitHub or GitLab.
    pub fn pull_request_tab_availability(&self) -> TabAvailability {
        if self.selected_thread.is_none() {
            return TabAvailability::Absent;
        }
        let Some(local) = self.selected_vcs_local() else {
            return TabAvailability::Unknown;
        };
        let code_host = local
            .source_control_provider
            .as_ref()
            .is_some_and(|provider| {
                provider.kind.eq_ignore_ascii_case("github")
                    || provider.kind.eq_ignore_ascii_case("gitlab")
            });
        let supported = local.is_repo && local.has_primary_remote && code_host;
        if supported {
            TabAvailability::Present
        } else {
            TabAvailability::Absent
        }
    }

    /// Whether the **Tasks** tab can be offered: the session has any agent,
    /// delegate, background command, monitor, schedule, or native child work.
    pub fn tasks_tab_availability(&self) -> TabAvailability {
        let Some(tid) = self.selected_thread.as_deref() else {
            return TabAvailability::Absent;
        };
        if crate::subagents::has_any_tasks(self, tid) {
            TabAvailability::Present
        } else {
            TabAvailability::Absent
        }
    }

    /// Whether the **Bot** tab can be offered: the session is a bot's.
    pub fn bot_tab_availability(&self) -> TabAvailability {
        let thread = self.selected_thread.as_deref();
        if thread.is_some_and(|id| crate::bots::of_thread(self, id).is_some()) {
            TabAvailability::Present
        } else {
            TabAvailability::Absent
        }
    }

    /// Whether a panel tab can be opened or shown for the selected session.
    pub fn panel_tab_availability(&self, tab: PanelTab) -> TabAvailability {
        match tab {
            PanelTab::Git => self.git_tab_availability(),
            PanelTab::PullRequest => self.pull_request_tab_availability(),
            PanelTab::Agents => self.tasks_tab_availability(),
            PanelTab::Bot => self.bot_tab_availability(),
            _ => TabAvailability::Present,
        }
    }

    /// The directory the panel tools (files, git, terminals) act on.
    pub fn active_cwd(&self) -> Option<String> {
        if let Some(folder) = crate::bots::page_folder(self) {
            return Some(folder);
        }
        match &self.selected_thread {
            Some(t) => self.thread_cwd(t),
            None => self
                .selected_project
                .as_deref()
                .and_then(|p| self.project(p))
                .map(|p| p.workspace_root.clone()),
        }
    }

    pub fn draft_key(&self) -> String {
        match &self.selected_thread {
            Some(t) => t.clone(),
            None => format!("new:{}", self.selected_project.clone().unwrap_or_default()),
        }
    }

    pub fn draft(&self) -> String {
        self.composer
            .drafts
            .get(&self.draft_key())
            .cloned()
            .unwrap_or_default()
    }

    pub fn toast(&mut self, kind: &str, message: impl Into<String>) {
        self.toast_with_action(kind, message, "", "");
    }

    /// Shows a toast, or queues it behind the one showing (the same message
    /// twice is shown once; at most three wait).
    pub fn toast_with_action(
        &mut self,
        kind: &str,
        message: impl Into<String>,
        action_label: &str,
        action: &str,
    ) {
        self.toast_counter += 1;
        let toast = Toast {
            id: self.toast_counter,
            kind: kind.into(),
            message: message.into(),
            action_label: action_label.into(),
            action: action.into(),
        };
        let shown = self.toast.as_ref().map(|t| t.message.as_str());
        if shown == Some(toast.message.as_str())
            || self.toast_queue.iter().any(|t| t.message == toast.message)
        {
            return;
        }
        if self.toast.is_none() {
            self.toast = Some(toast);
            return;
        }
        if self.toast_queue.len() >= 3 {
            self.toast_queue.pop_front();
        }
        self.toast_queue.push_back(toast);
    }
}
