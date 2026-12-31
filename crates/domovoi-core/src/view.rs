//! View model handed to shells: plain strings, numbers, booleans, options and
//! lists (facet typegen). Every decision a shell would otherwise make (what to
//! show, labels, grouping, enabled states) is made in the core.

use crate::client::{DiffChangeKind, PanelTab, TranscriptRowKind};
use facet::Facet;
use serde::{Deserialize, Serialize};

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewModel {
    pub connection: ConnectionView,
    pub bots: BotsView,
    /// A transient message the shell shows and dismisses with `DismissToast`.
    pub toast: Option<ToastView>,
    pub sidebar: SidebarView,
    /// `thread` | `new-thread` | `pull-requests` | `limits` | `usage` | `empty`
    pub route: String,
    pub thread: Option<ThreadPageView>,
    pub composer: ComposerView,
    pub panel: PanelView,
    /// The side chat open beside the thread, shown in the panel's
    /// `side-chat` tab (a sheet or a screen of its own on phones).
    pub side_chat: Option<SideChatView>,
    /// A subagent or delegated task transcript currently drilled into inside
    /// the Tasks panel (kept apart from the main thread).
    pub task_inspector: Option<TaskInspectorView>,
    pub palette: Option<PaletteView>,
    pub settings: SettingsView,
    pub pull_requests: PullRequestsView,
    pub issues: IssuesView,
    pub limits: LimitsView,
    pub usage: UsageView,
    /// The import picker (after `ScanAgentSessions`).
    pub agent_sessions: AgentSessionsView,
    /// The server folder picker (after `BrowseFolders`).
    pub folder_browser: FolderBrowserView,
    /// The sheet that clones a repository into a new project.
    pub clone_sheet: ProjectCloneSheetView,
    /// The clones under way, and those that failed.
    pub clones: Vec<ProjectCloneRowView>,
    /// Mermaid diagrams asked for with `LoadDiagram`.
    pub diagrams: Vec<DiagramView>,
    /// The selected server's Terminals workspace.
    pub workspace_terminals: WorkspaceTerminalsView,
}

/// Cloning a repository as a project (`ProjectClone`). The shell browses for
/// the folder with `BrowseFolders` and sends it with `start`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectCloneSheetView {
    /// The server can clone: offer it beside adding a project.
    pub supported: bool,
    pub open: bool,
    /// Where the typed repository would be cloned, in the folder browsed;
    /// empty until both are known.
    pub destination: String,
    pub starting: bool,
    pub error: String,
}

/// One clone under way, or one that did not finish.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectCloneRowView {
    pub project_id: String,
    pub name: String,
    /// "Receiving objects · 40%", "Clone failed".
    pub status: String,
    /// Sizes and speed while it runs.
    pub detail: String,
    pub error: String,
    /// It can be cancelled; otherwise retried or dismissed.
    pub running: bool,
}

/// The cross-machine handoff status and destination picker.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineHandoffView {
    pub picker: bool,
    pub status: String,
    pub error: Option<String>,
    pub can_open: bool,
    pub can_decline: bool,
    pub departed: bool,
    pub destination_connected: bool,
    pub locked: bool,
    pub linked_enabled: bool,
    pub loading: bool,
    pub repository: String,
    pub clone_url: String,
    pub peers: Vec<ChoiceView>,
    pub environment: String,
    pub projects: Vec<ChoiceView>,
    pub project: String,
    pub models: Vec<ChoiceView>,
    pub model: String,
    pub permissions: String,
    pub prompt: String,
    pub pairing: String,
    pub can_clone: bool,
    pub can_confirm: bool,
}

/// The sheet that moves a thread to another project or folder of its machine.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadMoveView {
    /// The sheet is open.
    pub picker: bool,
    pub projects: Vec<ChoiceView>,
    /// The project chosen, empty while a folder is given instead.
    pub project: String,
    /// A folder on the server's machine.
    pub path: String,
    pub error: Option<String>,
    pub moving: bool,
    pub can_confirm: bool,
}

/// The MCP servers and skill switches of all projects, or of one.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolsView {
    /// The server keeps them; an older one does not.
    pub supported: bool,
    pub loaded: bool,
    /// All projects (no value), then each project.
    pub scopes: Vec<ChoiceView>,
    pub scope: String,
    pub servers: Vec<ToolServerRowView>,
    pub skills: Vec<ToolSkillRowView>,
    pub editor: Option<ToolEditorView>,
    pub import_open: bool,
    pub importing: bool,
    pub imports: Vec<ToolImportRowView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolServerRowView {
    pub name: String,
    /// Its command line or address.
    pub detail: String,
    pub enabled: bool,
    /// Defined in the scope shown, so it is edited and removed there.
    pub editable: bool,
    /// The project switches a server of all projects.
    pub switched_here: bool,
    /// Defined for all projects, while one project is shown.
    pub inherited: bool,
    /// Its sign-in: empty when it asks for none (or that is not known),
    /// `required`, `signedIn` or `expired`.
    pub auth: String,
    /// What to show beside it for `auth`; empty for none.
    pub auth_label: String,
    /// A sign-in under way or just failed.
    pub sign_in: Option<ToolSignInView>,
}

/// Signing in to one MCP server.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolSignInView {
    /// The page to open in a browser; empty while it starts and once it failed.
    pub url: String,
    /// The browser is waited for: the address a browser on another device
    /// ends on can be pasted (`AgentTools` `completeSignIn`).
    pub waiting: bool,
    pub error: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolSkillRowView {
    pub name: String,
    pub detail: String,
    pub enabled: bool,
    /// The project has a switch of its own.
    pub switched_here: bool,
}

/// The MCP server editor. Sensitive values are never in it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolEditorView {
    /// Another editor has another id.
    pub id: String,
    pub title: String,
    pub name: String,
    /// `stdio` or `http`.
    pub kind: String,
    pub command: String,
    /// One a line.
    pub args: String,
    pub url: String,
    /// The client ID registered for an address's sign-in.
    pub oauth_client_id: String,
    /// Environment variables, or headers of an address.
    pub variables: Vec<ToolVariableView>,
    /// What an import could not carry over.
    pub notes: Vec<String>,
    /// Where the values go.
    pub values_note: String,
    pub saving: bool,
    pub error: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolVariableView {
    pub name: String,
    /// Empty for a sensitive one.
    pub value: String,
    pub sensitive: bool,
    /// The server has its sensitive value.
    pub saved: bool,
}

/// A server an agent's own file names.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolImportRowView {
    pub name: String,
    pub detail: String,
    /// The agents that have it.
    pub from: String,
    /// Why it cannot be imported; empty if it can.
    pub unsupported: String,
}

/// A thread's own switches.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadToolsView {
    /// The sheet is open.
    pub open: bool,
    pub loaded: bool,
    pub servers: Vec<ThreadToolRowView>,
    pub skills: Vec<ThreadToolRowView>,
    pub error: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadToolRowView {
    pub name: String,
    pub detail: String,
    /// `default`, `on` or `off`.
    pub choice: String,
    /// The default choice, with what it comes to.
    pub default_label: String,
}

/// A Mermaid diagram the server draws.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagramView {
    /// The shell's key from `LoadDiagram`.
    pub key: String,
    /// The PNG, while the link is valid.
    pub url: Option<String>,
    /// Waiting for the server.
    pub pending: bool,
    /// The server could not draw it (or does not draw diagrams): show the source.
    pub failed: bool,
    /// Not connected: it is drawn once the server is back.
    pub offline: bool,
    /// Set when the diagram should be asked for again (`LoadDiagram`); it
    /// changes with each connection.
    pub load_key: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentSessionsView {
    pub scanned: bool,
    pub scanning: bool,
    pub importing: bool,
    /// Folders imported so far, of `total`.
    pub done: u32,
    pub total: u32,
    pub error: Option<String>,
    /// Newest activity first.
    pub candidates: Vec<AgentSessionCandidateView>,
    /// Candidates not imported yet.
    pub available: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentSessionCandidateView {
    pub path: String,
    pub title: String,
    /// `Claude Code`, `Codex`, `Pi`, or several joined with ` · `.
    pub sources: String,
    /// Sessions the import takes (the last 30 days).
    pub thread_count: u32,
    /// e.g. `3 sessions · 2d ago`.
    pub detail: String,
    pub already_imported: bool,
    /// Active in the last two weeks: worth preselecting.
    pub recent: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderBrowserView {
    /// The folder listed (absolute).
    pub path: String,
    /// The folder above it (empty at `/`).
    pub parent_path: String,
    pub entries: Vec<FolderEntryView>,
    pub loading: bool,
    pub error: Option<String>,
    /// `path` is already a project.
    pub is_project: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderEntryView {
    pub name: String,
    pub full_path: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionView {
    /// `disconnected` | `pairing` | `connecting` | `connected` | `reconnecting` | `failed`
    pub state: String,
    pub server_url: String,
    pub error: Option<String>,
    pub server_version: String,
    pub environment_label: String,
    pub platform: String,
    /// The shell should schedule `Reconnect` after this many seconds (0 = none).
    pub reconnect_in_seconds: u32,
    pub environments: Vec<EnvironmentView>,
    pub active_environment_id: String,
    /// The list shown is the offline copy from the last time connected.
    pub showing_saved: bool,
    /// The active environment is remote (reached over iroh).
    pub remote: bool,
    /// `direct` | `relay` | empty: how remote traffic flows now.
    pub path: String,
    pub rtt_ms: u32,
    /// The active environment has no token: show the pairing form.
    pub needs_pairing: bool,
    /// The server refuses this device for good: offer Pair Again and Forget.
    pub server_changed: bool,
    /// A line of advice under the connection error (empty when none).
    pub hint: String,
    /// Numbers the scheduled retry: the shell restarts its timer when this
    /// changes and sends `RetryTimer` with it.
    pub retry_gen: u64,
    /// The device has no network.
    pub offline: bool,
    /// An attempt is under way now (no countdown).
    pub attempting: bool,
    pub companion: CompanionLookView,
    pub activity: ActivityView,
    /// The active connection talks to a server running on this same device
    /// (verified by `environment_id` match against the local descriptor, or
    /// loopback fallback when no descriptor exists).
    #[serde(default)]
    pub same_device: bool,
    /// A Domovoi server runs on this machine and this app can sign in to it
    /// with no pairing code: offer it (`ConnectLocalServer`). Desktop only,
    /// and only while the app is not already using that server.
    pub local_server: Option<LocalServerView>,
    /// A `domovoi://` link reached the app from outside and waits for the
    /// user: ask before anything connects (`AnswerLinkRequest`).
    pub link_request: Option<LinkRequestView>,
    /// The server's machine is nearly out of memory or disk
    /// (`HideMachineWarning` hides it until that has passed).
    pub machine_warning: Option<MachineWarningView>,
    /// Outcome of the most recent headless `BackgroundAction` (for awaited
    /// Live Activity / notification / widget intents).
    #[serde(default)]
    pub action_result: Option<BackgroundActionResultView>,
}

/// A warning about the machine the server runs on.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineWarningView {
    pub title: String,
    pub detail: String,
}

/// Confirmed outcome of a headless background action sent via
/// `POST /api/domovoi/push/action` (or WS fallback on older servers).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BackgroundActionResultView {
    pub action_id: String,
    pub ok: bool,
    /// `"succeeded" | "queued" | "already_resolved" | "not_working" | "needs_app" | "failed"`.
    /// `queued` has not reached the server yet: the thread's status says when it has.
    pub status: String,
    pub message: String,
}

/// The server running on this machine.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalServerView {
    /// The machine's name, as the server gives it.
    pub label: String,
    /// `http://127.0.0.1:13773`.
    pub url: String,
}

/// A link's request to connect, as a dialog asks it: `title`, `message`,
/// then what identifies the server, one line each, then Cancel and
/// `confirm_label`. The lines, the same on every client:
///
/// - `Server key` with `endpoint` and an ellipsis, in a fixed-width face;
/// - `Saved here as` with `known_label`, when the server is a saved one;
/// - otherwise `Name in the link` with `link_name`, when the link gives one.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkRequestView {
    /// Goes back in `AnswerLinkRequest`.
    pub id: u32,
    pub title: String,
    pub message: String,
    /// The accepting button's label.
    pub confirm_label: String,
    /// The start of the server's key (its endpoint id), which the link cannot fake.
    pub endpoint: String,
    /// What the link calls the server (anyone can write anything there);
    /// empty when it gives no name. Never shown as a saved server's name.
    pub link_name: String,
    /// The saved server the link is for; empty for a server not saved here.
    pub known_label: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CompanionLookView {
    pub look: crate::companion::CompanionLook,
    pub custom: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityView {
    pub working: u32,
    pub attention: u32,
    /// The latest reaction: `finished`, `failed`, or empty.
    pub beat: String,
    pub beat_seq: u64,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentView {
    pub id: String,
    pub label: String,
    /// The URL, or `Remote · <endpoint id prefix>`.
    pub detail: String,
    pub remote: bool,
    pub active: bool,
    /// The server's own id (what its pushes and deep links name).
    pub server_id: String,
    pub companion: CompanionLookView,
}

/// Settings → Remote Access: the connected server's iroh side.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteAccessView {
    /// The server has remote access routes.
    pub available: bool,
    pub enabled: bool,
    pub running: bool,
    pub endpoint_id: String,
    pub home_relay: String,
    pub relays: Vec<String>,
    /// The last pairing link minted (shown as a QR code), and its code.
    pub link: String,
    pub code: String,
    pub link_expires_at: String,
    pub busy: bool,
    pub error: Option<String>,
    /// `off` | `starting` | `online` | `lanOnly` | `error` (older servers: empty).
    pub state: String,
    /// The server can send pushes (it has an APNs key).
    pub push_configured: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastView {
    pub id: u32,
    /// `error` | `info` | `success`
    pub kind: String,
    pub message: String,
    /// A button ("Undo") that sends `ToastAction`; empty for none.
    pub action_label: String,
    /// More toasts wait behind this one.
    pub queued: u32,
}

// ---- sidebar ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarView {
    #[serde(default)]
    pub terminal_attention: Vec<TerminalDetailView>,
    /// `status` (by what each thread needs: `sections`) | `project`
    /// (under project headers: `projects`, `settled`, `snoozed`).
    pub grouping: String,
    /// Bots first, whichever the grouping: each bot's main chat, which no
    /// other list holds. Then, when grouped by status: Inbox, Plan Ready,
    /// Running, Snoozed, Inactive, Archived. When grouped by project: active
    /// tray sections (Needs You, Plan Ready, Running, Snoozed). Only those with rows.
    pub sections: Vec<SidebarSectionView>,
    /// Every project; grouped by status, without their threads (for
    /// pickers), so `threads` and `earlier` are empty.
    pub projects: Vec<SidebarProjectView>,
    /// Hidden project headers (without threads), populated when hidden
    /// projects are filtered out of `projects`, so pickers can search/reveal
    /// them and lookup helpers still know about scratch/existing projects.
    #[serde(default)]
    pub hidden_projects: Vec<SidebarProjectView>,
    #[serde(default)]
    pub show_hidden_projects: bool,
    #[serde(default)]
    pub hidden_project_count: u32,
    /// Settled threads of every project, newest first.
    pub settled: Vec<ThreadRowView>,
    /// Snoozed threads, the next to wake first.
    pub snoozed: Vec<ThreadRowView>,
    /// The threads most worth a glance, whichever the grouping: waiting on
    /// you, then working, then unread, then the latest (widgets, shortcuts,
    /// live activities).
    pub surface_threads: Vec<ThreadRowView>,
    /// Only unread threads (and ones waiting on you) are listed.
    pub unread_only: bool,
    pub selected_thread_id: Option<String>,
    pub selected_project_id: Option<String>,
    /// Message matches from the server when a query is active.
    pub search_results: Vec<SearchHitView>,
    pub searching: bool,
    pub threads_needing_attention: u32,
    /// Draft text in the search field.
    #[serde(default)]
    pub search_text: String,
    /// Changes when the core rewrote `search_text`; the field takes it then,
    /// and otherwise keeps what is being typed.
    #[serde(default)]
    pub search_text_revision: u32,
    /// A default-query chip was taken off (`RestoreSearchDefault`).
    #[serde(default)]
    pub default_modified: bool,
    /// Why message hits are missing or partial.
    #[serde(default)]
    pub search_notice: String,
    /// Flat results beyond the ones sent (`ShowAllSearchResults`).
    #[serde(default)]
    pub search_hidden_count: u32,
    /// Chips in the search bar: active default chips (`is_default`) then committed chips.
    #[serde(default)]
    pub search_chips: Vec<QueryChipView>,
    /// Autocomplete suggestions for the draft text's active token.
    #[serde(default)]
    pub search_suggestions: Vec<QuerySuggestionView>,
    /// `recent` | `created` | `title` | `status`.
    #[serde(default)]
    pub search_sort: String,
    /// A user query or committed chip is active: show the flat `search_rows`.
    #[serde(default)]
    pub search_active: bool,
    /// Flat, sorted search results (frame data, not a `SidebarPatch` list).
    #[serde(default)]
    pub search_rows: Vec<ThreadRowView>,
    #[serde(default)]
    pub search_help: Vec<SearchHelpView>,
    /// Every tag definition, for pickers and menus.
    #[serde(default)]
    pub tags: Vec<TagRefView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarSectionView {
    /// `bots` | `inbox` | `needs-you` | `plan-ready` | `running` | `snoozed` | `inactive` | `archived`
    pub kind: String,
    pub title: String,
    /// Every thread in the section, shown or not.
    pub count: u32,
    pub expanded: bool,
    /// Empty while collapsed.
    pub rows: Vec<ThreadRowView>,
    /// Threads past the "show more" limit.
    pub hidden_count: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectIconView {
    pub kind: String,
    pub text: String,
    pub symbol: String,
    pub color: String,
    pub custom: bool,
    pub file_path: Option<String>,
    pub image_url: Option<String>,
    pub project_id: String,
    pub load_key: Option<String>,
    pub saving: bool,
    /// Stable content revision (`file_revision`) for persistent disk caching
    /// across expiring asset URLs and offline launches.
    #[serde(default)]
    pub cache_key: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarProjectView {
    pub id: String,
    pub title: String,
    pub workspace_root: String,
    pub icon: ProjectIconView,
    pub automatic_icon: ProjectIconView,
    pub expanded: bool,
    pub is_scratch: bool,
    pub pinned: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub thread_count: u32,
    #[serde(default)]
    pub last_active: String,
    #[serde(default)]
    pub last_active_ms: i64,
    pub threads: Vec<ThreadRowView>,
    /// Threads hidden by the "show more" limit.
    pub hidden_count: u32,
    /// Settled threads of this project (imported sessions among them),
    /// newest first; all of them after `ShowAllThreads`.
    pub earlier: Vec<ThreadRowView>,
    pub earlier_count: u32,
    /// The project's own tags, in definition order.
    #[serde(default)]
    pub tags: Vec<TagRefView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadRowView {
    pub issue_badge: Option<String>,
    pub project_icon: ProjectIconView,
    pub id: String,
    pub project_id: String,
    pub project_title: String,
    pub title: String,
    /// The model's short name, such as `Opus 4.7`.
    pub model_label: String,
    /// What the thread is doing, when that beats its age: `Needs you`,
    /// `Question`, `Working 6m`, `Planning 6m`, `Failed`; empty otherwise.
    pub status_label: String,
    /// `working` | `approval` | `failed` | `interrupted` | `completed` | `idle`
    pub status: String,
    /// When the turn under way started (Unix ms; 0: none, or not known).
    pub working_since_ms: i64,
    /// What the thread waits on (status `approval`) is a question, not an approval.
    pub question: bool,
    pub unread: bool,
    pub pinned: bool,
    pub settled: bool,
    pub archived: bool,
    pub branch: Option<String>,
    pub in_worktree: bool,
    /// Worktree name and branch / `detached` / `missing` for sidebar tooltips.
    #[serde(default)]
    pub worktree_tooltip: Option<String>,
    /// Relative age such as `5m`, `3h`, `2d`.
    pub age: String,
    /// Imported from `Claude Code`, `Codex` or `Pi`; empty for Domovoi's own threads.
    pub source: String,
    /// When a snoozed thread wakes (Unix ms; 0: not snoozed).
    pub snoozed_until_ms: i64,
    /// `fork` for a fork of another thread; empty otherwise.
    pub relation: String,
    /// The agent proposed a plan that waits to be carried out.
    pub plan_ready: bool,
    /// The thread is in plan mode (its turns plan rather than act); while
    /// it works, `status_label` says `Planning`.
    pub plan_mode: bool,
    /// The thread's pull request (`#12`); empty when it has none.
    pub pull_request: String,
    /// `open` | `draft` | `merged` | `closed` (empty when not known).
    pub pull_request_state: String,
    /// Number of scheduled tasks bound directly to this thread.
    pub scheduled_task_count: u32,
    /// True when at least one scheduled task bound to this thread is enabled.
    pub scheduled_active: bool,
    /// True when the thread waits on a pending secret request.
    #[serde(default)]
    pub secret_pending: bool,
    /// Active (pending/running/waiting) subagent count.
    #[serde(default)]
    pub active_subagent_count: u32,
    /// Children of this thread currently waiting on an approval, question or secret.
    #[serde(default)]
    pub waiting_child_count: u32,
    /// This device is not notified of the thread (`MuteThread`).
    #[serde(default)]
    pub muted: bool,
    /// The bot this is the thread of: shown by its picture and name, never by
    /// its project. A bot with no chat yet has a row too, whose id
    /// (`bot:<bot id>`) `SelectThread` takes as any other.
    #[serde(default)]
    pub bot: Option<ThreadBotView>,
    /// Work a bot handed over: "from Andrzej".
    #[serde(default)]
    pub from_bot: Option<BotOriginView>,
    /// The thread's tags: own, plus the project's marked inherited.
    #[serde(default)]
    pub tags: Vec<TagRefView>,
}

/// Whose thread a thread is, when it is a bot's.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadBotView {
    pub bot_id: String,
    pub bot_name: String,
    pub bot_look: crate::companion::CompanionLook,
    /// The one line a row says about it: what it needs, what it does, what
    /// failed, what it said last, or when it runs next. Empty on the page.
    pub live_line: String,
    /// `needs_you` | `working` | `failed` | `paused` | `` (plain).
    pub live_tone: String,
    /// Under the name in a chat's header: "Idle · next run Fri 12:00 · Opus 5.6".
    pub header_line: String,
    pub bot_paused: bool,
    /// A run, a suggestion or an earlier chat, not the bot's main one: the
    /// thread keeps its own title, and its row stands under the bot's.
    pub beside_chat: bool,
    /// The project it is linked to; empty for none.
    pub linked_project: String,
    /// The model picked in this chat is not the bot's: whether it should be
    /// (`BotAction::KeepModel`). Empty when there is nothing to ask.
    pub model_question: String,
    /// In place of the conversation until a new bot's first message begins.
    pub welcome: Option<BotWelcomeView>,
    /// What a menu on the thread offers, in place of a thread's own entries.
    pub bot_menu: Vec<BotMenuItemView>,
}

/// A new bot's first-run screen: how far it is, and what to do when it can't
/// start. `BotAction::Greet` tries again, `BotAction::OpenForm` chooses
/// another agent; signing in is in the server's provider settings.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotWelcomeView {
    /// "Runs on Opus 5.6".
    pub welcome_detail: String,
    pub welcome_steps: Vec<BotStepView>,
    /// Why it can't go on; empty while it can.
    pub welcome_problem: String,
    pub welcome_can_sign_in: bool,
    pub welcome_can_retry: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotStepView {
    pub step_label: String,
    /// `done` | `now` | `later` | `failed`
    pub step_state: String,
}

/// The bot that handed a thread its work.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotOriginView {
    pub origin_bot_name: String,
    pub origin_bot_look: crate::companion::CompanionLook,
    /// Where it asked (`SelectThread`).
    pub origin_thread_id: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotMenuItemView {
    /// `settings` | `rename` | `automations` | `pause` | `resume` | `mute` |
    /// `unmute` | `new_chat` | `side_chat` | `move_up` | `move_down` |
    /// `files` | `archive` | `copy_id` | `delete`.
    /// The core carries out `BotAction::Menu` for those it can; `settings`,
    /// `rename` (`RenameThread` with the row's id), `automations`, `files`, `archive`, `copy_id` and asking before `delete`
    /// are the shell's.
    pub entry: String,
    pub entry_label: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchHitView {
    /// The thread is a bot's: its picture stands for the project's.
    #[serde(default)]
    pub hit_look: Option<crate::companion::CompanionLook>,
    pub thread_id: String,
    pub title: String,
    pub project_title: String,
    pub snippet: String,
    pub source: String,
}

/// One chip in the search bar.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryChipView {
    /// Canonical text form (`-status:archived`, `tag:"In Progress"`).
    pub token: String,
    /// Human text (`Not: Status: archived`).
    pub label: String,
    /// `text|content|tag|status|provider|model|branch|project|in|updated|created|flag`
    pub kind: String,
    pub negative: bool,
    /// Tag colour for tag chips, else empty.
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub detail: String,
    /// Comes from the server default query.
    #[serde(default)]
    pub is_default: bool,
}

/// One autocomplete suggestion.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct QuerySuggestionView {
    /// Section title, e.g. `Tags`, `Exclude tags`, `Filter syntax`, `Recent searches`.
    pub section: String,
    /// Row text (`tag:work`, a saved search's name, a recent query).
    pub label: String,
    #[serde(default)]
    pub detail: String,
    /// Token for `AcceptSearchSuggestion` (a key prefix like `status:` or a full chip token).
    #[serde(default)]
    pub token: String,
    /// `tag|status|provider|model|branch|project|in|is|updated|created|flag|key|saved|recent`
    pub kind: String,
    #[serde(default)]
    pub color: String,
    /// Tag/project id, saved id, or recent query text; empty otherwise.
    #[serde(default)]
    pub value: String,
}

/// A tag on a row, project or picker.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TagRefView {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    /// On a thread: the tag comes from its project.
    #[serde(default)]
    pub inherited: bool,
    #[serde(default)]
    pub detail: String,
}

/// A tag on the tags settings page.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TagSettingView {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub thread_count: u32,
    #[serde(default)]
    pub project_count: u32,
}

/// One row of the query syntax help table.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchHelpView {
    pub example: String,
    pub meaning: String,
}

/// Weakly detected workspace offered as Switch / Dismiss.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectedWorkspaceView {
    pub path: String,
    pub label: String,
    pub branch: Option<String>,
}

// ---- thread ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadPageView {
    /// Set on a bot's thread: the header, the empty chat and the replies show
    /// the bot, and no project, branch or worktree.
    pub bot: Option<ThreadBotView>,
    /// Work a bot handed over: its header links back to where it asked.
    pub from_bot: Option<BotOriginView>,
    pub machine_handoff: Option<MachineHandoffView>,
    /// Set while the thread can move to another project or folder.
    pub thread_move: Option<ThreadMoveView>,
    /// Set while the thread can switch its own servers and skills.
    pub tools: Option<ThreadToolsView>,
    pub can_create_pull_request: bool,
    pub pull_request_sheet: Option<PullRequestSheetView>,
    pub pull_request_status: Option<PullRequestStatusView>,
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub project_title: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    /// Short label for the thread header: `<name> · <branch>`, `detached`, or `missing`.
    #[serde(default)]
    pub worktree_label: Option<String>,
    /// Weak workspace suggestion chip (`Switch` / `Dismiss`).
    #[serde(default)]
    pub detected_workspace: Option<DetectedWorkspaceView>,
    pub cwd: String,
    pub model_label: String,
    pub provider_instance_id: String,
    /// The thread's model selection (what a task scheduled from it starts with).
    pub model_instance_id: String,
    pub model: String,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub status: String,
    pub working: bool,
    pub loading: bool,
    pub has_earlier: bool,
    pub loading_earlier: bool,
    pub pinned: bool,
    pub settled: bool,
    pub archived: bool,
    pub items: Vec<std::sync::Arc<ItemView>>,
    pub pending_requests: Vec<RequestView>,
    /// Messages sent from here the server hasn't taken yet.
    pub pending_sends: Vec<PendingSendView>,
    /// When the turn under way started (Unix ms; 0 when none), for an
    /// elapsed time next to "Working".
    pub working_since_ms: i64,
    pub working_activity: Option<WorkingActivityView>,
    pub checkpoints: Vec<CheckpointView>,
    pub find: Option<FindView>,
    /// The thread this one was forked from, or whose subagent it is.
    pub parent: Option<ThreadLinkView>,
    /// The tasks this thread's agent delegated (`delegate_task`), working
    /// ones first: a strip over the timeline says how many work and are done.
    pub delegates: Vec<DelegateView>,
    /// A fork: its work can go back to the thread it came from (`MergeBack`).
    pub can_merge_back: bool,
    /// A finished turn to fork from (`ForkThread`).
    pub can_fork: bool,
    /// The thread can go on in Claude Code itself (`ContinueInClaudeCode`).
    pub can_continue_in_claude_code: bool,
    /// How full the agent's context window is (when the provider says).
    pub context: Option<ContextUsageView>,
    /// The thread's usage at a glance, for the header meter and its
    /// details: the context window and its provider's limits. `None` when
    /// neither is known.
    pub usage: Option<SessionUsageView>,
    /// Messages waiting for the turn under way, in the order they run.
    pub queued: Vec<QueuedMessageView>,
    /// A stop held the queue: nothing starts until `ResumeQueue` or a new message.
    pub queue_held: bool,
    /// The agent replied but work it started in the background goes on
    /// ("Waiting for 2 background agents"); empty when there is none.
    pub background: String,
    /// Provider-reported background work for the open thread, in provider order.
    pub background_tasks: Vec<BackgroundTaskView>,
    /// Number of finished background tasks dismissed locally for this thread.
    pub dismissed_tasks_count: u32,
    /// The last turn stopped on a usage limit: when it resets ("in 3h", or
    /// "now" once it has); empty when it isn't limited.
    pub limit_resets: String,
    /// What is set for the reset: `resume`, `snooze`, or empty.
    pub limit_plan: String,
    /// The last turn was refused because nobody has said whether a claude.ai
    /// plan may pay: asked here. `Retry` sends the message again afterwards.
    pub subscription_choice: Option<SubscriptionChoiceView>,
    /// Claude works in a fork's code nobody has trusted, without the
    /// folder's own settings: `TrustFolder` ends that.
    pub untrusted_folder: Option<UntrustedFolderView>,
    pub plan: Option<PlanProgressView>,
    pub tasks: Option<TaskProgressView>,
    /// The strip with `plan` and `tasks` belongs above the composer: a plan is
    /// open or steps are left. Not while something there waits for the person.
    pub shows_work: bool,
    /// Subagents and side threads of this one that wait on you (an approval
    /// or a question): a banner opens each.
    pub waiting_children: Vec<ThreadLinkView>,
    /// Number of distinct artifacts discovered or published in this thread.
    pub artifact_count: u32,
    /// Whether offering the artifact gallery makes sense for this session.
    pub artifact_presence: crate::client::ArtifactPresence,
    /// Secrets the agent asked for (`request_secret`) that wait for an
    /// answer: `AnswerSecret` or `DeclineSecret`, by `item_id`.
    pub secret_requests: Vec<SecretRequestView>,
    /// The pull requests and issues linked to the thread (by an agent or by
    /// hand), pull requests first; each opens its `url` in the browser.
    pub links: Vec<WorkLinkView>,
    /// Scheduled tasks connected to this thread (bound to post into it, or
    /// the new-thread task that started it).
    pub scheduled_tasks: Vec<ThreadScheduledTaskView>,
    /// A side question can be asked beside this thread: an "Ask" on a
    /// selection or a reply (`AskInSideChat`), and `/side`.
    pub can_ask_side_chat: bool,
    /// Its side chats that were asked something, newest first (`OpenSideChat`).
    pub side_chats: Vec<ThreadLinkView>,
    /// True for a provider-native subagent thread (read-only; no composer).
    pub is_read_only_subagent: bool,
    /// Concise metadata shown in the read-only subagent bar.
    pub subagent_meta: String,
    /// True when Antigravity child work can be loaded via `LoadNativeChildWork`.
    pub has_native_child_work: bool,
    /// Unified agents roster, swimlane spans, and turn rollup stats.
    pub agents: Option<AgentsView>,
    /// On-demand read-only child work steps (Antigravity).
    pub native_child_work: Vec<NativeChildWorkView>,
    pub native_child_work_loading: bool,
    /// Actionable pending approvals, questions and secrets from child threads.
    pub bubbled_requests: Vec<BubbledRequestView>,
}

/// Summary and concurrent swimlane roster of a thread's subagents and delegates.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentsView {
    pub active_count: u32,
    pub waiting_count: u32,
    pub wall_label: String,
    pub compute_label: String,
    pub cost_summary: String,
    pub rows: Vec<AgentRowView>,
    pub family_loaded: bool,
    pub family_loading: bool,
}

/// One row in the Agents roster / Swarm swimlane timeline.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentRowView {
    pub id: String,
    pub child_thread_id: String,
    pub title: String,
    /// `native` | `delegated` | `remote`
    pub origin: String,
    pub model_label: String,
    /// `running` | `pending` | `waiting` | `completed` | `failed` | `cancelled` | `interrupted`
    pub status: String,
    pub progress: String,
    pub duration_label: String,
    pub tool_calls: u32,
    pub stats_label: String,
    pub can_stop: bool,
    /// Normalized swimlane offset and width in per-mille (0..=1000).
    pub lane_start: u32,
    pub lane_width: u32,
}

/// Read-only transcript of a native provider subagent batch (Antigravity).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeChildWorkView {
    pub conversation_id: String,
    pub role: String,
    pub prompt: String,
    pub steps: Vec<NativeChildStepView>,
    pub truncated: bool,
}

/// One step in a `NativeChildWorkView`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeChildStepView {
    pub index: u64,
    pub kind: String,
    pub status: String,
    pub text: String,
    pub tools: String,
}

/// A pending approval, question or secret request bubbled up from a child thread.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BubbledRequestView {
    pub thread_id: String,
    pub thread_title: String,
    pub relation: String,
    pub request_id: String,
    /// `approval` | `question` | `secret`
    pub kind: String,
    pub title: String,
    pub detail: String,
}

/// A side chat: a hidden fork of the thread that answers a side question
/// while the thread keeps working. It starts in plan mode.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SideChatView {
    /// `None` until its first message has it made.
    pub thread_id: Option<String>,
    pub parent_thread_id: String,
    pub parent_title: String,
    pub title: String,
    /// The side chat's shell status (`idle` before it exists).
    pub status: String,
    pub working: bool,
    pub loading: bool,
    pub has_earlier: bool,
    pub loading_earlier: bool,
    pub working_since_ms: i64,
    pub working_activity: Option<WorkingActivityView>,
    pub items: Vec<std::sync::Arc<ItemView>>,
    pub pending_requests: Vec<RequestView>,
    pub pending_sends: Vec<PendingSendView>,
    /// What is being asked about, until the first message takes it (`ClearSideChatQuote`).
    pub quote: Option<SideChatQuoteView>,
    pub draft: String,
    /// Bumped when the core changed the draft (not as typed): shells set their field.
    pub draft_revision: u32,
    /// Bumped when the side chat opens to be typed in: shells focus its composer.
    pub focus_revision: u32,
    pub can_send: bool,
    pub can_stop: bool,
    /// Its reference can go into the thread's draft (`AddSideChatToChat`).
    pub can_add_to_chat: bool,
    pub can_delete: bool,
    /// `default` | `plan` (`SetSideChatInteractionMode`).
    pub interaction_mode: String,
    pub interaction_modes: Vec<ChoiceView>,
    pub model_label: String,
    /// The thread's other side chats, newest first, to switch to (`OpenSideChat`).
    pub others: Vec<ThreadLinkView>,
}

/// Text quoted into a side chat.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SideChatQuoteView {
    /// The reply it was selected in, when known.
    pub item_id: Option<String>,
    pub text: String,
    /// Its first line, shortened, for a one-line chip.
    pub preview: String,
}

/// Summary of a scheduled task connected to the open thread.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadScheduledTaskView {
    pub id: String,
    pub name: String,
    pub schedule: String,
    pub schedule_kind: String,
    pub next_run: String,
    pub next_run_at: String,
    pub enabled: bool,
    /// `continue` | `fresh_session` | `new_thread`
    pub thread_mode: String,
    /// `bound` (future runs go into this thread) | `origin` (started this thread)
    pub relation: String,
    /// `Running` | `Needs you` | `Waiting in its thread` | empty
    pub run_state: String,
    /// `never` | `running` | `succeeded` | `failed`
    pub last_run_status: String,
    pub last_error: String,
    pub blocked_by_policy: String,
}

/// A secret the agent asked for, as its card shows it. The value typed is
/// the shell's until it is sent: never part of the view or the model.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretRequestView {
    /// The `secret_request` item's id (`secrets.answerRequest`'s `turnItemId`).
    pub item_id: String,
    /// What is asked for ("OpenAI API key").
    pub label: String,
    /// Why the agent needs it.
    pub reason: String,
    /// Where to get one, to open in the browser.
    pub url: Option<String>,
    /// The field's placeholder (empty: the shell's own).
    pub placeholder: String,
    /// `file`: the agent reads the value from an owner-only file; empty:
    /// the agent gets a reference to it, never the value.
    pub delivery: String,
    /// One line under the field on how the value is kept and handed over.
    pub hint: String,
    /// An answer is on its way: the buttons wait.
    pub sending: bool,
}

/// A pull request or issue linked to a thread.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkLinkView {
    /// `pull_request` | `issue`
    pub kind: String,
    /// As the host writes it: `#12`, `ENG-123`.
    pub label: String,
    /// The title when it was linked (or last synced); may be empty.
    pub title: String,
    pub url: String,
    /// A pull request's `open` | `draft` | `merged` | `closed`; empty when
    /// not known, and for issues (a link keeps no issue state).
    pub state: String,
    /// Canonical PR key for in-app inspection (empty for issues or legacy links).
    pub pr_key: String,
}

/// The latest plan, with the Markdown blocks used by the transcript.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanProgressView {
    pub plan_id: String,
    pub label: String,
    pub blocks: std::sync::Arc<Vec<MarkdownBlock>>,
    pub can_implement: bool,
}

/// How far the agent is through its to-do list.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskProgressView {
    pub done: u32,
    pub total: u32,
    /// The step in progress (or the next one); empty when all are done.
    pub current: String,
    /// `Tasks 2/5 · Write the tests`.
    pub label: String,
    pub previous_run: bool,
    pub explanation: Option<String>,
    pub todos: std::sync::Arc<Vec<TodoView>>,
}

/// What the current run is doing and the step the reader can inspect.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkingActivityView {
    /// `starting` or the kind of a live transcript item.
    pub kind: Option<String>,
    pub step_item_id: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BackgroundTaskView {
    pub id: String,
    /// `subagent` | `delegated` | `command` | `monitor` | `schedule` | `task`
    pub kind: String,
    pub label: String,
    /// `pending` | `running` | `waiting` | `completed` | `failed` | `cancelled` | `interrupted`
    pub status: String,
    pub progress: Option<String>,
    pub child_thread_id: Option<String>,
    /// Matching `TurnItem` id on the parent thread (`CommandExecution` / `Subagent`).
    pub item_id: Option<String>,
    /// Raw shell command text for `command` / `monitor` entries.
    pub command: Option<String>,
    /// Bounded stdout/stderr preview for inline expansion.
    pub output: Option<String>,
    /// True when `output` was truncated from a larger log.
    pub output_truncated: bool,
    pub exit_code: Option<i64>,
    /// Epoch ms for live client elapsed timers.
    pub started_ms: i64,
    pub completed_ms: i64,
    pub duration_label: String,
    /// Tool call rollup for subagents (`22 finished >`).
    pub tool_calls: u32,
    pub failed_steps: u32,
    /// Concise model/token/cost metadata line for subagents.
    pub stats_label: String,
    /// `native` | `delegated` | `remote` | empty for commands.
    pub origin: String,
    pub can_stop: bool,
    /// True when the task accepts follow-up messages inside the panel.
    pub can_message: bool,
    /// True when active (`Running` section); false for `Finished`.
    pub running: bool,
    /// True when running detached without holding the turn open (`awaited == false`).
    pub detached: bool,
}

/// Child thread transcript drilled into inside the **Tasks** panel.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskInspectorView {
    pub task_id: String,
    pub thread_id: String,
    pub title: String,
    /// `running` | `pending` | `waiting` | `completed` | `failed` | `cancelled` | `interrupted`
    pub status: String,
    /// `native` | `delegated` | `remote`
    pub origin: String,
    pub started_ms: i64,
    pub duration_label: String,
    pub loading: bool,
    pub items: Vec<std::sync::Arc<ItemView>>,
    pub can_stop: bool,
    pub can_message: bool,
    pub draft: String,
    pub draft_revision: u32,
    pub can_send: bool,
}

/// Another thread this one comes from.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadLinkView {
    pub thread_id: String,
    pub title: String,
    /// `fork` | `subagent` | `side_chat`
    pub relation: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextUsageView {
    pub used_tokens: u64,
    /// 0 when the window size isn't known.
    pub max_tokens: u64,
    /// Of the window, 0–100 (0 when its size isn't known).
    pub percent: u32,
    /// `48k of 200k tokens` or `48k tokens`.
    pub label: String,
    /// `152k left` or `Full`; empty when the window size isn't known.
    pub remaining_label: String,
    /// Share of input tokens served from prompt cache, 0–100 (0 when not known).
    pub cache_hit_percent: u32,
    /// `78%`; empty when not known.
    pub cache_hit_label: String,
    /// Nearly full (80 % or more): the agent will compact soon.
    pub high: bool,
    /// All but full (90 % or more).
    pub critical: bool,
    /// Where the agent compacts on its own, 0–100 of the window (0: not known).
    pub compact_at_percent: u32,
    /// The counts behind `used_tokens` the provider reported: `Input 41k`,
    /// `Cached 30k`, `Output 6k`, `Reasoning 2k`, for a details popover.
    pub breakdown: Vec<StatLineView>,
    /// What the conversation has cost so far (`$1.24`); empty when not known.
    pub cost: String,
    /// The provider has `/compact`: `Compact` frees the window now.
    pub can_compact: bool,
}

/// A named figure in a list of them.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct StatLineView {
    pub label: String,
    pub value: String,
}

/// One usage window of a provider account (`Session`, `Weekly`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LimitWindowView {
    /// Stable unique id within a provider (`w.id` or `kind:label:index`).
    pub id: String,
    pub label: String,
    /// Used, 0–100.
    pub percent: u32,
    /// Remaining headroom, 0–100 (`100 - percent`).
    pub remaining_percent: u32,
    /// When it refills (`in 3h`); empty when not known.
    pub resets: String,
    /// 75 % or more used (<= 25 % remaining): worth alerting.
    pub high: bool,
    /// How far through the window the period is, 0–100, for a pace tick
    /// on its bar (0: not known).
    pub elapsed_percent: u32,
    /// Using it faster than time passes: `ahead`, `on` or `under` (within
    /// 5 points is `on`); empty when the window's length isn't known.
    pub pace: String,
    /// When it refills, as the provider said (RFC 3339 UTC), for a local
    /// clock time; empty when not known.
    pub resets_at: String,
}

/// The open thread's usage: how full its context window is and how much of
/// its provider account's limits (or model service's plan usage / balance) is used.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUsageView {
    /// The context window (the same as `ThreadPageView.context`).
    pub context: Option<ContextUsageView>,
    /// The windows of the provider or coding-plan service the thread runs on, fullest first.
    pub limits: Option<ProviderLimitsView>,
    /// The account balance of a non-native model service (e.g. DeepSeek),
    /// when the thread runs on one that reports a balance.
    #[serde(default)]
    pub balance: Option<ProviderBalanceView>,
    /// The fullest of those windows, for the meter when there is no context.
    pub fullest: Option<LimitWindowView>,
    /// A dot on the meter: `caution` (a window at 75 % or more), `danger`
    /// (90 % or more), or empty.
    pub limit_alert: String,
    /// Why the limits can't be shown (`Could not read limits.`); empty when they can.
    pub limits_notice: String,
    /// When the limits were read (`5m`, `now`); empty when not known.
    pub limits_checked: String,
    #[serde(default)]
    pub can_inspect_context: bool,
    #[serde(default)]
    pub context_inspection: Option<ContextInspectionView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextInspectionView {
    pub loading: bool,
    pub error: String,
    pub usage: Vec<StatLineView>,
    pub history: Vec<StatLineView>,
    pub truncated: bool,
}

/// A provider's or coding plan's usage windows.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderLimitsView {
    pub instance_id: String,
    /// Non-empty for coding-plan model services (`RefreshServiceUsage`).
    pub service_id: String,
    /// Provider tint/mark key (`claude`, `codex`, `pi`, `antigravity`, or service id).
    pub provider_key: String,
    /// `"provider"` (native subscription limits) or `"plan"` (coding-plan quota).
    pub kind: String,
    pub provider: String,
    /// Plan tier badge (e.g. `"max"`); empty when not reported.
    pub plan: String,
    /// `"danger"` | `"caution"` | `"ok"` | `"unavailable"`.
    pub status: String,
    pub refreshing: bool,
    pub windows: Vec<LimitWindowView>,
    /// Where the account's usage is shown on the web (empty: nowhere known).
    pub external_label: String,
    pub external_url: String,
    /// When the limits were last read (`now`, `5m`); empty when not known.
    pub checked: String,
    /// Error, staleness, or unavailability explanation; may coexist with windows.
    pub notice: String,
}

/// Live account limits, coding-plan quotas, and prepaid balances across providers.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LimitsView {
    pub refreshing: bool,
    /// `"danger"` | `"caution"` | `"ok"` | `"empty"`.
    pub overall_status: String,
    /// Short status label (`"All healthy"`, `"1 near limit"`, `"Limit reached"`, `"Needs attention"`).
    pub status_label: String,
    /// Number of providers, coding plans, and balances with anything reported.
    pub total_accounts: u32,
    /// Accounts with <= 25% remaining, an error/notice, or an unusable balance.
    pub attention_count: u32,
    /// Freshest `checked` label across all entries (`"now"`, `"5m"`).
    pub last_checked: String,
    /// Name of the provider/plan owning `tightest`.
    pub tightest_provider: String,
    /// Lowest-remaining (highest-used) window across all providers and coding plans.
    pub tightest: Option<LimitWindowView>,
    /// Native provider limits and coding-plan quotas, unified in one list.
    pub providers: Vec<ProviderLimitsView>,
    /// Prepaid account money balances (e.g. DeepSeek), rendered separately from percentage quotas.
    pub balances: Vec<ProviderBalanceView>,
}

/// One currency in a provider account's balance.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderBalanceAmountView {
    pub currency: String,
    pub total: String,
    /// Empty when the provider did not break the total down.
    pub granted: String,
    pub topped_up: String,
}

/// A provider account's money balance, as the provider last reported it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderBalanceView {
    pub instance_id: String,
    /// The model service whose account it is (`RefreshServiceBalance`);
    /// empty for a provider's own.
    pub service_id: String,
    pub provider: String,
    /// A balance has been read; `usable` and the amounts then have meaning.
    #[serde(default)]
    pub observed: bool,
    /// Whether the provider says the account can currently be used.
    #[serde(default)]
    pub usable: bool,
    pub amounts: Vec<ProviderBalanceAmountView>,
    /// When it was read (`now`, `5m`); empty when never read.
    pub checked: String,
    /// Why the last read failed; empty when there is no problem.
    pub issue: String,
    pub refreshing: bool,
}

/// One named quota window of a coding plan, as the provider reported it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderPlanUsageWindowView {
    /// `5-hour quota` or `Weekly quota`.
    pub label: String,
    /// Percentage used as reported, e.g. `42.5%` (`0%` is an observation).
    pub percent: String,
    /// When it resets (`in 3h`); empty when not reported.
    pub resets: String,
}

/// An optional tool allowance reported beside a coding plan. It has no reset
/// countdown.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderPlanUsageAllowanceView {
    /// `MCP tool allowance`.
    pub label: String,
    /// Percentage used as reported (or derived from reported counters).
    pub percent: String,
}

/// A model service's coding-plan usage, as the provider last reported it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderPlanUsageView {
    pub instance_id: String,
    /// The model service whose account it is (`RefreshServiceUsage`);
    /// empty for a provider's own.
    pub service_id: String,
    pub provider: String,
    /// The plan tier (`max`); empty when not reported.
    pub plan: String,
    /// A usage report has been read. With no windows, no plan was reported.
    #[serde(default)]
    pub observed: bool,
    /// Reported quota windows (`5-hour quota`, `Weekly quota`).
    pub windows: Vec<ProviderPlanUsageWindowView>,
    /// The optional MCP tool allowance, without a reset countdown.
    pub mcp_tools: Option<ProviderPlanUsageAllowanceView>,
    /// When it was read (`now`, `5m`); empty when never read.
    pub checked: String,
    /// Why the last read failed or why an old report is out of date; empty
    /// when there is no problem.
    pub issue: String,
    pub refreshing: bool,
}

/// A message queued behind the turn under way.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct QueuedMessageView {
    /// Its run (what `CancelQueued`, `EditQueued`, `SteerQueued`, `MoveQueued` take).
    pub run_id: String,
    pub text: String,
    /// It can join the turn under way now (`SteerQueued`).
    pub can_steer: bool,
    pub first: bool,
    pub last: bool,
}

/// A message on its way (in the outbox).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingSendView {
    /// Its command id (`CancelSend` takes it).
    pub id: String,
    pub text: String,
    /// `sending` | `waiting` (no connection; goes once it's back)
    pub state: String,
}

/// A notice's presentation: who issued it and how much attention it asks for.
/// Its text stays in the row's blocks.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeView {
    /// Who spoke, when known. Empty on records from before this was recorded.
    pub source: String,
    /// `info` | `warning`
    pub tone: String,
}

// The heavy parts (diff, markdown, to-dos, output) are shared behind `Arc`:
// a row from the render cache is copied without copying them. `Arc`
// serializes as what it holds, so shells see the same types and bytes.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemView {
    pub issue_card: Option<Box<IssueCardView>>,
    pub id: String,
    /// The row kind. A question's title contains its questions and its text
    /// contains the answers. JSON retains spellings such as `"assistant"`.
    pub kind: TranscriptRowKind,
    /// A notice card, rather than an activity row with type `notice`.
    #[serde(default)]
    pub notice: Option<Box<NoticeView>>,
    /// `running` | `waiting` | `completed` | `failed` | `cancelled` | `interrupted` | ...
    pub status: String,
    pub title: std::sync::Arc<str>,
    /// Plain text (user messages, reasoning, tool input).
    pub text: String,
    /// A user message with mentions, as text and chips (empty: show `text`).
    pub segments: Vec<TextSegmentView>,
    /// Markdown blocks (assistant messages, plans).
    pub blocks: std::sync::Arc<Vec<MarkdownBlock>>,
    pub output: Option<std::sync::Arc<str>>,
    pub exit_code: Option<i64>,
    pub diff: Option<std::sync::Arc<DiffFileView>>,
    pub attachments: Vec<String>,
    /// A message's images whose URLs have come (full URLs to load).
    pub images: Vec<ImageView>,
    /// An error that ended the thread's last turn: its message can be sent again.
    pub can_retry: bool,
    pub streaming: bool,
    /// Whether the shell should start this row collapsed.
    pub collapsed: bool,
    /// Matches of the active find query in this row.
    pub find_matches: u32,
    pub find_active: bool,
    /// `output` (or a tool's `text`) shows only its end; `ExpandItem` shows all.
    pub truncated: bool,
    /// Consecutive tool steps of one turn share a group id (empty: none);
    /// the shell folds them under one summary row.
    pub group: String,
    /// On a group's first row: "Ran 3 commands · edited 2 files".
    pub group_summary: std::sync::Arc<str>,
    /// A to-do list the agent keeps (Claude's `TodoWrite`), kind `todo`.
    pub todos: std::sync::Arc<Vec<TodoView>>,
    /// The rows of a finished turn's work share a fold id (empty: not folded).
    /// They stay hidden under one line until it is opened; rows between them
    /// without the id are always shown.
    pub fold: String,
    /// On a fold's first row: "Worked for 5m 4s".
    pub fold_summary: std::sync::Arc<str>,
    /// The first row of a turn: more room above it than between two of its rows.
    pub starts_turn: bool,
    /// On the last row of a finished turn, the line that closes it.
    pub turn_end: Option<Box<TurnEndView>>,
    /// A `subagent` row: the child thread with its work (empty: none yet).
    pub child_thread_id: String,
    /// A running `subagent` that `StopSubagent` (with `id`) can stop.
    pub can_stop: bool,
    /// What a running subagent is doing now ("Reading app.rs", "Running in the background").
    pub progress: std::sync::Arc<str>,
    /// `native` | `delegated` | `remote` for a `subagent` row; empty otherwise.
    pub subagent_origin: String,
    /// Pre-formatted subagent telemetry ("haiku · 14s · 6 tools · $0.08").
    pub subagent_meta: String,
    /// When a subagent item started (Unix ms; 0 when unknown).
    pub started_ms: i64,
    /// Elapsed duration of a subagent item (ms; 0 when unknown).
    pub duration_ms: i64,
    /// A `plan` row the agent proposed: `ImplementPlan` (with `plan_id`) carries it out.
    pub plan_id: String,
    pub can_implement: bool,
    pub artifact_paths: Vec<String>,
    /// A `plan` row a later plan replaced (shown dimmed).
    pub superseded: bool,
    /// The last reply of a finished turn: `ForkFromItem` forks from here.
    pub can_fork_here: bool,
    /// A step's verb in the tense of its status: "Reading", "Read", "Ran".
    /// The shell shows it before `title` (what the step worked on).
    pub verb: String,
    /// What kind of step this is, for its icon: `read` | `image` | `search` |
    /// `list` | `command` | `edit` | `web` | `fetch` | `mcp` | `skill` |
    /// `agent` | `question` | `wait` | `tool` (empty: not a step).
    pub icon: String,
    /// The title is code (a command, a path, a pattern): set it monospaced.
    pub mono: bool,
    /// What else the step's line says: "lines 1–60", "in src · 14 matches".
    pub subtitle: std::sync::Arc<str>,
    /// A short mark at the line's end: "exit 101", "No matches", "1m 12s".
    pub badge: String,
    /// `failed` (shown as an error) | `neutral` | "" (plain).
    pub badge_tone: String,
    /// Opening the step shows more (output, a file, a diff, links, fields,
    /// images); when false it is one plain line with no disclosure.
    pub expandable: bool,
    /// A tool's arguments by name, shown as a two-column list when opened.
    pub fields: std::sync::Arc<Vec<FieldView>>,
    /// A web search's results.
    pub links: std::sync::Arc<Vec<LinkView>>,
    /// On a group's first row: the images its steps viewed (at most six), shown
    /// even while the group is folded.
    pub group_images: Vec<ImageView>,
    /// Populated when this row represents or created an artifact (MCP or Claude `Artifact`).
    pub artifact_id: Option<String>,
    pub artifact_title: String,
    pub artifact_kind: String,
    pub artifact_version: u32,
    pub artifact_hosted_url: Option<String>,
    /// What stands above the row, and who asked it when no person typed it.
    #[serde(default)]
    pub mark: Option<Box<RowMarkView>>,
}

/// What a row is given by the conversation it is in.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct RowMarkView {
    /// The row starts a day of a bot's chat: a divider that says "Today" or
    /// "Friday 19 December". Empty otherwise.
    pub day_label: String,
    /// The first thing a bot says in a turn: its picture and name stand above.
    pub bot_speaks: bool,
    /// A `user` row no person typed: `automation` | `thread` | `worker` |
    /// `first` (it began the first conversation) | `wait` (what the bot
    /// waited for came). A
    /// thin centred line with `origin_label` and the time stands for it, and
    /// opens to show the text. Empty for a person's message.
    pub origin_kind: String,
    /// The automation's name, or the other thread's.
    pub origin_label: String,
    /// When it was asked (Unix ms).
    pub origin_ms: i64,
    /// The notice of a memory the bot tidied: `BotAction::UndoMemory` with
    /// these undoes it. Empty otherwise.
    pub undo_bot: String,
    pub undo_revision: String,
}

/// The line under a finished turn: what can be done with its reply, the files
/// it changed, and when it ran.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnEndView {
    /// The turn's last reply, to copy, fork from or ask about (empty: none).
    pub reply_id: String,
    /// `ForkFromItem` (with `reply_id`) forks from here.
    pub can_fork: bool,
    /// When the turn started (Unix ms; 0 when unknown) and how long it took (ms).
    pub started_ms: i64,
    pub duration_ms: i64,
    /// The workspace after the turn: the files it changed, and `Revert`. None
    /// when it changed nothing and can't be reverted to.
    pub checkpoint: Option<CheckpointView>,
}

/// One argument of a tool call.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldView {
    pub label: String,
    pub value: String,
    /// The value is code or a path: set it monospaced.
    pub mono: bool,
}

/// One result of a web search.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkView {
    pub title: String,
    pub url: String,
    /// The site, as shown beside the title ("docs.rs").
    pub host: String,
    pub snippet: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageView {
    pub name: String,
    /// The full-size image (absolute).
    pub url: String,
    /// A smaller rendering for a tile (absolute); empty when there is none,
    /// in which case `url` serves for both.
    pub thumb_url: String,
    /// What a shell caches the bytes under (with `-thumb` for the
    /// thumbnail's): the image's SHA-256, the same across URLs and launches.
    /// Empty when the server gives none; then cache by URL.
    pub cache_key: String,
    /// The image's size in pixels, so its frame is laid out before the bytes
    /// come; 0 when not known.
    pub width: u32,
    pub height: u32,
}

impl ImageView {
    /// What a tile loads: the thumbnail, or the image itself when it has none.
    pub fn tile_url(&self) -> &str {
        if self.thumb_url.is_empty() {
            &self.url
        } else {
            &self.thumb_url
        }
    }
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoView {
    pub text: String,
    /// `pending` | `in_progress` | `completed`
    pub status: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownBlock {
    /// `paragraph` | `heading` | `code` | `list_item` | `quote` | `rule` | `table_row`
    pub kind: String,
    /// Inline markdown (paragraphs, headings, list items, quotes) or raw code.
    pub text: String,
    pub level: u32,
    pub language: String,
    pub ordered: bool,
    pub number: u32,
    /// Table cells (inline markdown) for `table_row`.
    pub cells: Vec<String>,
    pub header: bool,
    pub runs: Vec<MarkdownRun>,
    pub cell_runs: Vec<Vec<MarkdownRun>>,
    pub alignments: Vec<String>,
    pub task_checked: Option<bool>,
    pub continuation: bool,
    pub quote_depth: u32,
    pub fence_closed: bool,
    /// A finished code block's highlighting (empty: plain).
    pub spans: Vec<CodeSpan>,
    /// Populated when this block is a previewable inline artifact (HTML/SVG/React/Mermaid).
    pub artifact_id: Option<String>,
    pub artifact_title: String,
    pub artifact_kind: String,
    pub artifact_version: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    pub workspace_link: Option<String>,
}

/// A piece of highlighted code: `plain` | `keyword` | `string` | `comment` |
/// `number` | `type` | `function` | `added` | `removed`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeSpan {
    pub text: String,
    pub kind: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestView {
    pub id: String,
    /// `command` | `file-change` | `file-read` | `permission` | ...
    pub kind: String,
    pub prompt: String,
    pub detail: Option<String>,
    /// A `user_input` request's questions (empty: answered by a message).
    pub questions: Vec<QuestionView>,
    /// The change an edit approval would make, when the provider sent it.
    pub files: Vec<DiffFileView>,
    /// The button that allows more than this call: "Allow for Thread" where
    /// the server keeps the grant for the thread's later sessions (Claude,
    /// Antigravity), else "Allow for Session".
    pub session_label: String,
}

/// A question the agent asks, answered with its options.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct QuestionView {
    /// What the answer is keyed by.
    pub id: String,
    pub header: String,
    pub question: String,
    pub multi_select: bool,
    pub allow_custom_answer: bool,
    pub required: bool,
    pub options: Vec<QuestionOptionView>,
    /// A web page to open before answering (a sign-in); empty for none.
    pub link: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct QuestionOptionView {
    pub label: String,
    pub value: String,
    pub description: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointView {
    pub id: String,
    pub scope_id: String,
    /// The turn count this checkpoint closes (diffs are requested by turn count).
    pub turn_count: u32,
    pub label: String,
    pub files_changed: u32,
    pub additions: u32,
    pub deletions: u32,
    pub can_revert: bool,
    /// The files the turn changed, for a card under it.
    pub files: Vec<ChangedFileView>,
    /// What `SelectDiffSource` takes to show this turn's diff (`turn:3`).
    pub diff_source: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FindView {
    pub query: String,
    pub total: u32,
    /// 1-based index of the active match (0 when none).
    pub active: u32,
    pub active_item_id: Option<String>,
}

// ---- composer ----

/// How every shell prepares a picked image before `AddAttachment`, so all
/// of them send the same: scaled to fit `max_edge` and encoded as JPEG at
/// `jpeg_quality` (percent). An image that is see-through anywhere stays
/// PNG (scaled the same), and an animated GIF is sent as it is. Bytes over
/// `max_bytes` are refused.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UploadPolicyView {
    pub max_edge: u32,
    pub jpeg_quality: u8,
    pub max_bytes: u64,
}

impl UploadPolicyView {
    pub const MAX_EDGE: u32 = 4096;
    pub const JPEG_QUALITY: u8 = 92;
    pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
}

impl Default for UploadPolicyView {
    fn default() -> Self {
        Self {
            max_edge: Self::MAX_EDGE,
            jpeg_quality: Self::JPEG_QUALITY,
            max_bytes: Self::MAX_BYTES,
        }
    }
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ComposerView {
    /// How a picked image is prepared before `AddAttachment`.
    pub upload_policy: UploadPolicyView,
    pub issue_chip: Option<String>,
    pub issue_available: bool,
    pub issue_disabled_reason: Option<String>,
    pub issue_picker: Option<IssuePickerView>,
    pub issue_reference_in_draft: bool,
    pub issue_can_assign: bool,
    pub issue_assign_to_me: bool,
    pub workspace_required: bool,
    pub issue_handoff: u32,
    pub draft: String,
    /// An ephemeral provider prediction, shown while the draft is empty.
    pub prompt_suggestion: Option<String>,
    /// Bumped whenever the core replaces the draft (the shell then reloads it).
    pub draft_revision: u32,
    pub placeholder: String,
    pub attachments: Vec<AttachmentView>,
    pub model_groups: Vec<ModelGroupView>,
    /// The models marked favorite, across providers, shown before the groups
    /// (filtered by `model_query` like the groups).
    pub favorite_models: Vec<ModelRowView>,
    /// What the model picker's search field holds.
    pub model_query: String,
    /// Models the picker can show (not hidden), to decide whether it offers
    /// search.
    pub model_count: u32,
    /// The groups list the models hidden from the picker too.
    pub show_hidden_models: bool,
    pub selected_model: Option<ModelOption>,
    pub efforts: Vec<ChoiceView>,
    pub selected_effort: Option<String>,
    /// What the effort control is called: "Effort", or the model's own name
    /// for it ("Thinking Level").
    pub effort_label: String,
    /// The model's other options: fast mode, context window, agent…
    pub traits: Vec<TraitView>,
    pub runtime_modes: Vec<ChoiceView>,
    pub runtime_mode: String,
    pub interaction_mode: String,
    /// New threads only: `local`, `worktree`, or `existing_worktree`.
    pub workspace_mode: String,
    pub base_branch: Option<String>,
    pub branches: Vec<String>,
    /// Existing linked worktrees available when choosing `existing_worktree`.
    #[serde(default)]
    pub existing_worktrees: Vec<WorktreeView>,
    /// Path of the currently chosen existing worktree, if any.
    #[serde(default)]
    pub existing_worktree_path: Option<String>,
    pub is_new_thread: bool,
    pub mention: Option<MentionView>,
    /// A new thread goes into this pull request's worktree ("PR #12 · fix");
    /// empty otherwise.
    pub pr_worktree: String,
    /// Commands matching a draft that is `/` and a word so far (Claude's
    /// commands and skills); empty when the draft isn't one.
    pub slash_commands: Vec<SlashCommandView>,
    pub can_send: bool,
    pub can_stop: bool,
    /// A turn is under way that can take the message now (`Steer`), rather
    /// than after it (`Send` queues it).
    pub can_steer: bool,
    /// The selected provider has plan mode.
    pub shows_interaction_mode: bool,
    pub sending: bool,
    /// Why the selected provider can't run on the server (not installed, not
    /// signed in); sending is off while set.
    pub blocked_reason: String,
    /// A line under the composer about sending now (not connected, starting
    /// the thread); empty when there's nothing to say.
    pub send_hint: String,
    /// Not connected, but what's sent waits in the outbox and goes once the
    /// connection is back (the connection banner says so).
    pub queues_offline: bool,
    /// The selected provider's usage windows (account limits).
    pub limits: Vec<LimitWindowView>,
    /// Skills matching a `$word` being typed at the end of the draft (picked
    /// with `PickSkill`); empty when none is being typed.
    pub skills: Vec<SlashCommandView>,
    /// Drafts put aside (`StashDraft`), newest first, as their first line.
    pub stash: Vec<String>,
    /// Stop was asked a while ago and the turn goes on: `ForceStop` ends it.
    pub can_force_stop: bool,
    /// Bumped when `/model` asks the shell to open the model picker.
    pub model_picker_requested: u32,
    /// A short chip by the model picker when a window is nearly used up
    /// (`Weekly 92% · resets in 2d`); empty otherwise.
    pub limits_chip: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AttachmentView {
    pub id: String,
    pub name: String,
    pub size_label: String,
    pub uploading: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelOption {
    pub instance_id: String,
    pub model: String,
    pub label: String,
    /// The service the model is reached through. The built-in service is
    /// explicit (`native`) so choosing it also switches away from a custom
    /// service that offers the same model id.
    pub model_service_id: Option<String>,
    pub model_service_revision: Option<u64>,
}

/// A model in the picker.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelRowView {
    pub option: ModelOption,
    /// The model's own name (without the provider).
    pub name: String,
    /// A second line: OpenCode's upstream provider (`openrouter`) in a
    /// group; the provider (and upstream provider) under Favorites.
    pub detail: String,
    pub favorite: bool,
    pub hidden: bool,
    /// The model selected now (also when selected by one of its aliases).
    pub chosen: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelGroupView {
    /// Names the group in a list: an instance has one per model service.
    pub key: String,
    pub instance_id: String,
    /// The provider's name, with the model service's (`Claude Code · DeepSeek`).
    pub provider: String,
    pub status: String,
    /// Why a provider that isn't ready can't be used (sign in…), else empty.
    pub message: String,
    /// Not favorites (those are in `favorite_models`); hidden ones only with
    /// `show_hidden_models` or a search (and the selected one always).
    pub models: Vec<ModelRowView>,
    /// The group's hidden models (for "Show N hidden").
    pub hidden_count: u32,
}

/// An option of the selected model besides its effort (`SetModelOption`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TraitView {
    pub id: String,
    pub label: String,
    pub description: String,
    /// `switch` (on or off) or `choice` (one of `choices`).
    pub kind: String,
    /// A switch that is on.
    pub on: bool,
    /// A choice's id as set (or the default).
    pub value: String,
    pub choices: Vec<ChoiceView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChoiceView {
    pub value: String,
    pub label: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SlashCommandView {
    pub name: String,
    pub description: String,
    /// `builtin` (the app's own: `/model`, `/plan`, `/fork`, `/clear`),
    /// `command` (the provider's) or `skill` (`$name`).
    pub kind: String,
    /// What the command takes after its name (`[model]`); empty for none.
    pub hint: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionView {
    pub query: String,
    /// Threads, machines and models the query names, then files.
    pub items: Vec<MentionItemView>,
    pub highlighted: u32,
}

/// One row of the `@` list.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct MentionItemView {
    /// What `PickMention` takes: `file:<path>`, or the mention picking it
    /// writes (`model:…`, `thread:…`, `machine:…`).
    pub id: String,
    /// `bot` | `thread` | `machine` | `model` | `file` | `directory`
    pub kind: String,
    pub label: String,
    /// A model's provider (and service), a thread's project, a file's folder.
    pub detail: String,
    /// A model's provider driver, for its icon (`codex`, `claudeAgent`…).
    pub provider: String,
    /// A `bot`'s picture.
    pub mention_look: Option<crate::companion::CompanionLook>,
}

/// A task the thread's agent delegated to a child thread.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DelegateView {
    /// The child thread (`SelectThread`; `StopDelegate` stops it).
    pub thread_id: String,
    pub title: String,
    /// The model it runs on, as the model list names it.
    pub model: String,
    /// `working` | `approval` | `completed` | `failed` | `interrupted` | `idle`
    pub status: String,
    /// "Working", "Waiting for an answer", "Done"…
    pub progress: String,
    pub can_stop: bool,
}

/// A piece of a user message: its text, or a mention drawn as a chip.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSegmentView {
    /// `text` | `thread` | `machine` | `model`
    pub kind: String,
    /// The text, or the chip's label.
    pub text: String,
    /// A chip's detail: the provider and service, the thread's project.
    pub detail: String,
    /// What the chip names: a thread's id (`SelectThread`), a machine's
    /// environment id, a model's provider driver.
    pub target: String,
}

// ---- right panel ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelView {
    pub open: bool,
    pub tab: PanelTab,
    /// Whether the Git tab applies to the selected session's directory.
    pub git_tab: crate::client::TabAvailability,
    /// Whether the PR tab applies: a GitHub or GitLab remote.
    pub pull_request_tab: crate::client::TabAvailability,
    /// Whether the Tasks tab applies: the session has agents or background commands.
    pub tasks_tab: crate::client::TabAvailability,
    /// Which view the Files tab shows.
    pub files_mode: crate::client::FilesMode,
    pub diff: DiffPanelView,
    pub terminal: TerminalPanelView,
    pub files: FilesPanelView,
    pub git: GitPanelView,
    pub artifacts: ArtifactsPanelView,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtifactsPanelView {
    pub items: Vec<ArtifactSummaryView>,
    pub active: Option<ActiveArtifactView>,
    /// Every artifact the thread has, across the server gallery's pages.
    pub total: u32,
    /// The server has another page (`LoadMoreArtifacts`).
    pub has_more: bool,
    /// The first gallery page is on its way.
    pub loading: bool,
    pub loading_more: bool,
    /// An older server has no gallery: `LoadEarlier` brings more rows.
    pub can_load_earlier: bool,
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtifactSummaryView {
    pub id: String,
    pub title: String,
    /// `html` | `svg` | `react` | `mermaid` | `markdown` | `code` | `hosted`
    pub kind: String,
    pub language: String,
    pub latest_version: u32,
    pub version_count: u32,
    pub item_id: String,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
    pub streaming: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveArtifactView {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub language: String,
    pub version: u32,
    pub versions: Vec<ArtifactVersionView>,
    /// `preview` | `code`
    pub mode: String,
    pub source: String,
    pub spans: Vec<CodeSpan>,
    /// Signed server URL for multi-file bundles, React runtime previews, or vector Mermaid SVGs.
    pub preview_url: Option<String>,
    pub hosted_url: Option<String>,
    pub path: Option<String>,
    pub item_id: String,
    pub loading: bool,
    pub truncated: bool,
    pub streaming: bool,
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtifactVersionView {
    pub version: u32,
    pub summary: String,
    pub item_id: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelChromeView {
    pub open: bool,
    pub tab: PanelTab,
    /// Whether the Git tab applies to the selected session's directory.
    pub git_tab: crate::client::TabAvailability,
    /// Whether the PR tab applies: a GitHub or GitLab remote.
    pub pull_request_tab: crate::client::TabAvailability,
    /// Whether the Tasks tab applies: the session has agents or background commands.
    pub tasks_tab: crate::client::TabAvailability,
    /// Which view the Files tab shows.
    pub files_mode: crate::client::FilesMode,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffPanelHeaderView {
    pub sources: Vec<ChoiceView>,
    pub selected_source: String,
    pub loading: bool,
    /// True once a diff answer has completed without error for the current context.
    pub loaded: bool,
    /// True while revalidating an already-displayed file list.
    pub refreshing: bool,
    pub error: Option<String>,
    pub truncated: bool,
    pub ignore_whitespace: bool,
    pub filter: String,
    pub total_files: u32,
    pub total_additions: u32,
    pub total_deletions: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffFileEntryView {
    pub path: String,
    pub old_path: Option<String>,
    pub change: DiffChangeKind,
    pub additions: u32,
    pub deletions: u32,
    pub expanded: bool,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub file: Option<DiffFileView>,
    pub truncated: bool,
    pub expanded_context: bool,
    pub expanding_context: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffPanelView {
    pub sources: Vec<ChoiceView>,
    pub selected_source: String,
    pub loading: bool,
    /// True once a diff answer has completed without error for the current context.
    pub loaded: bool,
    /// True while revalidating an already-displayed file list.
    pub refreshing: bool,
    pub error: Option<String>,
    pub files: Vec<DiffFileEntryView>,
    pub truncated: bool,
    pub ignore_whitespace: bool,
    pub filter: String,
    pub total_files: u32,
    pub total_additions: u32,
    pub total_deletions: u32,
}

impl DiffPanelView {
    pub fn header(&self) -> DiffPanelHeaderView {
        DiffPanelHeaderView {
            sources: self.sources.clone(),
            selected_source: self.selected_source.clone(),
            loading: self.loading,
            loaded: self.loaded,
            refreshing: self.refreshing,
            error: self.error.clone(),
            truncated: self.truncated,
            ignore_whitespace: self.ignore_whitespace,
            filter: self.filter.clone(),
            total_files: self.total_files,
            total_additions: self.total_additions,
            total_deletions: self.total_deletions,
        }
    }

    pub fn set_header(&mut self, h: DiffPanelHeaderView) {
        self.sources = h.sources;
        self.selected_source = h.selected_source;
        self.loading = h.loading;
        self.loaded = h.loaded;
        self.refreshing = h.refreshing;
        self.error = h.error;
        self.truncated = h.truncated;
        self.ignore_whitespace = h.ignore_whitespace;
        self.filter = h.filter;
        self.total_files = h.total_files;
        self.total_additions = h.total_additions;
        self.total_deletions = h.total_deletions;
    }
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffPanelPatch {
    pub header: Option<DiffPanelHeaderView>,
    pub order: Option<Vec<String>>,
    pub files: Vec<DiffFileEntryView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesTreeView {
    pub root: String,
    pub entries: Vec<FileEntryView>,
    pub loading: bool,
    pub refreshing: bool,
    pub query: String,
    pub results: Vec<FileEntryView>,
    pub modified_paths: Vec<String>,
    pub show_ignored: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePreviewChange {
    pub preview: Option<FilePreviewView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesPanelPatch {
    pub tree: Option<FilesTreeView>,
    pub preview: Option<FilePreviewChange>,
    pub artifact_preview: Option<FilePreviewChange>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct GitPanelPatch {
    pub frame: Option<GitPanelView>,
    pub diff_order: Option<Vec<String>>,
    pub file_diffs: Vec<GitFileDiffView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelPatch {
    pub chrome: Option<PanelChromeView>,
    pub diff: Option<DiffPanelPatch>,
    pub terminal: Option<TerminalPanelView>,
    pub files: Option<FilesPanelPatch>,
    pub git: Option<GitPanelPatch>,
    pub artifacts: Option<ArtifactsPanelView>,
}

impl PanelView {
    pub fn chrome(&self) -> PanelChromeView {
        PanelChromeView {
            open: self.open,
            tab: self.tab,
            git_tab: self.git_tab,
            pull_request_tab: self.pull_request_tab,
            tasks_tab: self.tasks_tab,
            files_mode: self.files_mode,
        }
    }

    pub fn set_chrome(&mut self, c: PanelChromeView) {
        self.open = c.open;
        self.tab = c.tab;
        self.git_tab = c.git_tab;
        self.pull_request_tab = c.pull_request_tab;
        self.tasks_tab = c.tasks_tab;
        self.files_mode = c.files_mode;
    }

    pub fn files_tree(&self) -> FilesTreeView {
        FilesTreeView {
            root: self.files.root.clone(),
            entries: self.files.entries.clone(),
            loading: self.files.loading,
            refreshing: self.files.refreshing,
            query: self.files.query.clone(),
            results: self.files.results.clone(),
            modified_paths: self.files.modified_paths.clone(),
            show_ignored: self.files.show_ignored,
        }
    }

    pub fn set_files_tree(&mut self, t: FilesTreeView) {
        self.files.root = t.root;
        self.files.entries = t.entries;
        self.files.loading = t.loading;
        self.files.refreshing = t.refreshing;
        self.files.query = t.query;
        self.files.results = t.results;
        self.files.modified_paths = t.modified_paths;
        self.files.show_ignored = t.show_ignored;
    }
}

/// Syntax token category for highlighted diff lines.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
#[repr(C)]
pub enum SyntaxKind {
    #[default]
    Plain,
    Comment,
    String,
    Keyword,
    Number,
    Type,
    Function,
}

/// UTF-8 byte range `[start, end)` inside `DiffLineView.text`.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffSyntaxSpan {
    pub start: u32,
    pub end: u32,
    pub kind: SyntaxKind,
}

/// Changed word/token UTF-8 byte range `[start, end)` inside `DiffLineView.text`.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffWordSpan {
    pub start: u32,
    pub end: u32,
}

/// Availability state of one side (`before` or `after`) of an image diff.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
#[repr(C)]
pub enum DiffImageStatus {
    #[default]
    Missing,
    Ready,
    NotImage,
    TooLarge,
    Unreadable,
    LfsMissing,
    LfsTooLarge,
    LfsUnreadable,
}

/// One side of a binary/image diff preview.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffImageSideView {
    pub status: DiffImageStatus,
    pub url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub byte_length: Option<u64>,
    pub cache_key: String,
    pub is_svg: bool,
    pub message: Option<String>,
    pub lfs: Option<LfsView>,
}

/// Before/after image preview attached to a diffed image or SVG file.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffImagePairView {
    pub loading: bool,
    pub error: Option<String>,
    pub before: Option<DiffImageSideView>,
    pub after: Option<DiffImageSideView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffFileView {
    pub path: String,
    pub old_path: Option<String>,
    pub change: DiffChangeKind,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<DiffHunkView>,
    /// True when the viewer has marked this file viewed on a pull request.
    pub viewed: bool,
    /// Optional before/after preview for image or SVG diffs.
    #[serde(default)]
    pub images: Option<DiffImagePairView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffHunkView {
    pub header: String,
    pub lines: Vec<DiffLineView>,
}

/// What a diff line shows: a line added, removed, kept for context, or the
/// note git writes after a hunk with no newline at its end.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
#[repr(C)]
pub enum DiffLineKind {
    #[default]
    Ctx,
    Add,
    Del,
    Note,
}

impl DiffLineKind {
    /// The kind's name, as it reads in a log or a test.
    pub fn as_str(self) -> &'static str {
        match self {
            DiffLineKind::Ctx => "ctx",
            DiffLineKind::Add => "add",
            DiffLineKind::Del => "del",
            DiffLineKind::Note => "note",
        }
    }
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffLineView {
    pub kind: DiffLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: std::sync::Arc<str>,
    #[serde(default)]
    pub syntax: Vec<DiffSyntaxSpan>,
    #[serde(default)]
    pub words: Vec<DiffWordSpan>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalPanelView {
    #[serde(default)]
    pub can_rename: bool,
    #[serde(default)]
    pub split: Option<TerminalSplitView>,
    pub tabs: Vec<TerminalTabView>,
    pub active: Option<TerminalScreenView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalSplitView {
    pub stacked: bool,
    pub percent: u32,
    pub left: TerminalScreenView,
    pub right: TerminalScreenView,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalDetailView {
    pub thread_id: String,
    pub terminal_id: String,
    pub instance_id: String,
    pub cwd: String,
    pub reported_cwd: Option<String>,
    pub label: String,
    pub title: Option<String>,
    pub running: bool,
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub restored: bool,
    pub has_saved_screen: bool,
    pub agent: Option<TerminalAgentView>,
    #[serde(default)]
    pub agent_thread_id: Option<String>,
    pub updated_at: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalAgentView {
    pub agent: String,
    pub activity: String,
    pub revision: u64,
}

/// The Terminals workspace: every terminal of the selected server, the
/// threads' terminals and standalone shells alike.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTerminalsView {
    /// The server keeps a catalog; without one it needs a newer server.
    pub available: bool,
    /// The server was asked (false: waiting for its first answer).
    pub asked: bool,
    pub entries: Vec<WorkspaceTerminalEntryView>,
    pub selected: Option<String>,
    /// The selected terminal's screen, drawn by the shared emulator.
    pub screens: Vec<TerminalScreenView>,
}

/// One row of the workspace's list.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTerminalEntryView {
    pub id: String,
    pub name: String,
    /// The title the running program set, when it did.
    pub title: Option<String>,
    /// The thread a terminal belongs to; none for a standalone shell.
    pub thread_id: Option<String>,
    /// Where the shell is (its last reported directory, or where it started).
    pub subtitle: String,
    pub running: bool,
    pub exit_code: Option<i64>,
    /// An ended shell whose screen was saved (shown read-only).
    pub has_saved_screen: bool,
    /// Restored as an ended record after a server restart.
    #[serde(default)]
    pub restored: bool,
    /// Live CLI agent detected in this terminal, if any.
    #[serde(default)]
    pub agent: Option<TerminalAgentView>,
    /// Matched managed thread for the agent's resumed session, if unique.
    #[serde(default)]
    pub agent_thread_id: Option<String>,
    /// A terminal streamed to this device.
    pub open: bool,
    /// Watch mode: the shell runs, this viewer writes nothing.
    pub watching: bool,
    pub selected: bool,
    pub updated_at: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalTabView {
    pub id: String,
    pub label: String,
    pub running: bool,
    pub active: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalScreenView {
    pub id: String,
    #[serde(default)]
    pub watching: bool,
    #[serde(default)]
    pub restored: bool,
    #[serde(default)]
    pub has_saved_screen: bool,
    pub rows: u32,
    pub cols: u32,
    pub lines: Vec<TerminalLineView>,
    pub cursor_row: u32,
    pub cursor_col: u32,
    pub cursor_visible: bool,
    pub exited: bool,
    pub status: String,
    /// Rows scrolled back into the history (0: the live screen).
    pub scrollback_offset: u32,
    /// How far back the history goes.
    pub scrollback_max: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalLineView {
    pub spans: Vec<TerminalSpanView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalSpanView {
    pub text: String,
    /// -1 default, 0..=255 palette index, or 0x1000000 | 0xRRGGBB.
    pub fg: i32,
    pub bg: i32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesPanelView {
    pub root: String,
    pub entries: Vec<FileEntryView>,
    pub loading: bool,
    pub refreshing: bool,
    pub query: String,
    pub results: Vec<FileEntryView>,
    pub modified_paths: Vec<String>,
    pub show_ignored: bool,
    pub preview: Option<FilePreviewView>,
    pub artifact_preview: Option<FilePreviewView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FileEntryView {
    pub path: String,
    pub name: String,
    pub depth: u32,
    pub directory: bool,
    pub expanded: bool,
    pub ignored: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePreviewView {
    pub path: String,
    pub text: String,
    pub image_url: Option<String>,
    /// The text highlighted for its file type (empty: plain).
    pub spans: Vec<CodeSpan>,
    pub truncated: bool,
    pub error: Option<String>,
    pub loading: bool,
    /// Text that can be edited and saved back (`SaveFile`): whole, not an
    /// image, not kept in Git LFS.
    pub editable: bool,
    /// The file's size ("2.6 KB"), once read.
    pub size_label: Option<String>,
    /// The file is kept in Git LFS.
    pub lfs: Option<LfsView>,
    /// Monotonic version bumped whenever the preview content changes (cache key).
    pub version: u64,
    /// The last save was refused: the file changed on disk since the edit
    /// started. `SaveFile` without a `base` writes over it.
    pub save_conflict: bool,
}

/// A file kept in Git LFS, as its preview's card shows it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LfsView {
    /// The object's SHA-256.
    pub oid: String,
    /// Its first 10 characters.
    pub oid_short: String,
    pub size_label: String,
    /// `cached`, `missing`, `too-large`, `mismatch` or `unsupported`.
    pub state: String,
    /// "Stored locally", "Not downloaded", …
    pub state_label: String,
    /// What it means for the preview, or why fetching failed.
    pub message: Option<String>,
    /// Fetch is offered: the server doesn't have the object.
    pub can_fetch: bool,
    /// A fetch is under way.
    pub fetching: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct GitPanelView {
    /// Status hasn't arrived yet (don't say "not a repository").
    pub loading: bool,
    pub is_repo: bool,
    pub branch: Option<String>,
    pub has_upstream: bool,
    pub ahead: u32,
    pub behind: u32,
    pub changed_files: Vec<ChangedFileView>,
    /// One entry for each changed file whose change has been opened.
    pub file_diffs: Vec<GitFileDiffView>,
    pub insertions: u32,
    pub deletions: u32,
    pub pull_request: Option<PullRequestRowView>,
    pub branches: Vec<String>,
    pub busy: bool,
    pub progress: Vec<String>,
    pub error: Option<String>,
    pub has_remote: bool,
    /// The repository's worktrees (with a branch checked out in each).
    pub worktrees: Vec<WorktreeView>,
    /// The project's scripts (`RunScript`).
    pub scripts: Vec<ScriptView>,
    pub commit: CommitDraftView,
}

/// What the workspace's next commit says, and what can be done with it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitDraftView {
    /// The text is this folder's: fields load it again when the folder or
    /// `commit_revision` changes, and keep what is typed otherwise.
    pub commit_workspace: String,
    pub commit_revision: u32,
    pub commit_subject: String,
    pub commit_description: String,
    /// A message is being written or a git action runs: nothing is typed.
    pub commit_locked: bool,
    /// There are changes and a subject, and nothing is under way.
    pub can_commit: bool,
    /// The server can write a message when asked.
    pub commit_generate_offered: bool,
    pub can_generate_commit: bool,
    /// Why not, where the person can do something about it.
    pub commit_generate_hint: Option<String>,
    /// The agent and model writing a message now.
    pub commit_generating: Option<String>,
    /// A written message would replace text: `ConfirmCommitGeneration` answers.
    pub commit_confirming: bool,
    pub commit_error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeView {
    pub path: String,
    pub branch: String,
    /// The open thread works here.
    pub current: bool,
    /// HEAD is detached (no checked-out branch).
    #[serde(default)]
    pub detached: bool,
    /// The worktree folder is missing on disk (`prunable`).
    #[serde(default)]
    pub missing: bool,
    /// Threads that work in it, by title.
    pub threads: Vec<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptView {
    pub id: String,
    pub name: String,
    pub command: String,
    /// `play` | `test` | `lint` | `configure` | `build` | `debug` | …
    pub icon: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangedFileView {
    pub path: String,
    pub insertions: u32,
    pub deletions: u32,
}

/// A changed file's content shown in the Git view (`file_diffs` is keyed by
/// `path`). It starts collapsed; the diff arrives only once it is opened.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFileDiffView {
    pub path: String,
    pub expanded: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub file: Option<DiffFileView>,
    /// The server cut this file's patch short.
    pub truncated: bool,
}

// ---- palette ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteView {
    pub query: String,
    pub items: Vec<PaletteItemView>,
    pub highlighted: u32,
    /// `commands` | `files` | `content` (`SetPaletteMode`).
    pub mode: String,
    /// What the search field says when it is empty.
    pub placeholder: String,
    /// A file search is under way.
    pub searching: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteItemView {
    pub id: String,
    /// `thread` | `project` | `action` | `file` | `match`
    pub kind: String,
    /// A bot's chat: the bot's picture.
    pub item_look: Option<crate::companion::CompanionLook>,
    pub title: String,
    pub subtitle: String,
    pub shortcut: String,
}

// ---- settings ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsView {
    /// What this device is notified of; the iPhone has its own.
    pub notifications: NotificationSettingsView,
    pub linear_settings: Option<LinearSettingsView>,
    /// The model services manager: services, presets, each agent's default
    /// and the editor.
    pub services: ModelServicesView,
    /// The MCP servers and skill switches every agent gets.
    pub tools: ToolsView,
    /// The Models page. Empty until it is opened (`LoadSettings("models")`).
    pub models: ModelsSettingsView,
    pub groups: Vec<SettingGroupView>,
    pub providers: Vec<ProviderView>,
    /// Another Antigravity instance can be added (with an API key or Vertex).
    pub can_add_antigravity: bool,
    /// Another Claude account can be added (with a folder of its own).
    pub can_add_claude: bool,
    pub keybindings: Vec<KeybindingView>,
    pub scheduled_tasks: Vec<ScheduledTaskView>,
    /// The threads a scheduled task can post into, newest first, from every
    /// project (the editor shows its project's): every live thread, whatever
    /// the thread list's layout, and any thread a task is bound to. Empty
    /// until the scheduled tasks are loaded (`LoadSettings("scheduled")`).
    pub scheduled_thread_choices: Vec<ScheduledThreadChoiceView>,
    pub scheduled_time_zone: String,
    /// The webhook task whose deliveries are open, and the deliveries.
    pub webhook_deliveries_task: String,
    pub webhook_deliveries: Vec<WebhookDeliveryView>,
    /// The delivery opened in full (empty for none) and what it carried.
    pub webhook_delivery_id: String,
    pub webhook_delivery_text: String,
    /// The task whose runs are open (`LoadScheduledRuns`), and its runs, newest first.
    pub scheduled_runs_task: String,
    pub scheduled_runs: Vec<ScheduledRunView>,
    pub archived: Vec<ThreadRowView>,
    pub storage: StorageView,
    pub diagnostics: DiagnosticsView,
    pub access: Vec<AccessEntryView>,
    pub projects: Vec<ProjectSettingsView>,
    pub project_icon_files: ProjectIconFilesView,
    pub remote: RemoteAccessView,
    pub failover_pools: Vec<FailoverPoolView>,
    pub failover_instances: Vec<FailoverInstanceView>,
    /// Where desktop clients open subagents and side chats: `panel` | `main`.
    pub side_thread_open_target: String,
    /// User tag definitions with their counts (the tags settings page).
    #[serde(default)]
    pub tags: Vec<TagSettingView>,
    /// Colour suggestions for tags (`#rrggbb`).
    #[serde(default)]
    pub tag_palette: Vec<String>,
    /// The effective default search query text ("" when cleared).
    #[serde(default)]
    pub default_thread_query: String,
}

/// What this device is notified of, and how (`SetNotificationPreference`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationSettingsView {
    /// No notifications until then (Unix ms; 0: not paused).
    pub paused_until_ms: i64,
    /// Each kind of news: its key, its name, and the mode it has.
    pub kinds: Vec<NotificationChoiceView>,
    /// The modes a kind can have, loudest first.
    pub modes: Vec<NotificationChoiceView>,
    /// A turn shorter than this finishes without a notification.
    pub min_turn_secs: u32,
    pub min_turn_choices: Vec<NotificationChoiceView>,
    pub muted_threads: Vec<NotificationThreadView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationChoiceView {
    /// What to send as the event's `key`; empty for a mode, which any kind can have.
    pub key: String,
    pub label: String,
    pub value: String,
}

/// A thread this device is not notified of.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationThreadView {
    pub id: String,
    pub title: String,
}

/// Every model of every provider, to star, hide and put in order. While the
/// search narrows it, rows and sections cannot be moved: their places are
/// those of the whole list.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelsSettingsView {
    pub query: String,
    /// In their order; `detail` names the section each is from.
    pub favorites: Vec<ModelRowView>,
    pub groups: Vec<ModelPrefGroupView>,
    /// The sections are in an order of the user's (`ResetModelGroupOrder`).
    pub custom_group_order: bool,
}

/// A section of the Models page: a provider's own models, or its models on
/// one model service.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelPrefGroupView {
    /// Names the section in a list.
    pub key: String,
    pub instance_id: String,
    /// Empty for the provider's own models.
    pub service_id: String,
    pub title: String,
    pub status: String,
    /// Why a provider that isn't ready can't be used, else empty.
    pub message: String,
    /// The models are in an order of the user's (`ResetModelOrder`).
    pub custom_order: bool,
    pub hidden_count: u32,
    /// Favorites and hidden ones included.
    pub models: Vec<ModelRowView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelServicesView {
    /// The services have been asked for (Settings loaded them).
    pub loaded: bool,
    pub services: Vec<ServiceRowView>,
    /// What "Add service" offers, in order.
    pub presets: Vec<ServicePresetView>,
    /// Local oMLX servers found by the last manual "Detect oMLX" click.
    pub detected: Vec<DetectedServiceView>,
    /// A manual detection probe is currently in flight.
    pub detecting: bool,
    /// Feedback from the last manual detection (e.g. "No running oMLX server found...").
    pub detect_message: String,
    /// One per agent (Claude Code, then Codex).
    pub defaults: Vec<ServiceDefaultView>,
    /// The service being added or changed.
    pub editor: Option<ServiceEditorView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DetectedServiceView {
    pub id: String,
    pub preset_id: String,
    pub label: String,
    pub base_url: String,
    /// Where this endpoint came from (e.g. `~/.omlx/settings.json`, `default port 8000`).
    pub source: String,
    pub auth_required: bool,
    pub model_count: u32,
    pub loaded_model_count: u32,
    /// Matching saved service id when already configured; empty otherwise.
    pub configured_service_id: String,
    /// Detected models not yet listed in the matching saved service.
    pub new_models_count: u32,
    pub note: String,
    pub models: Vec<ServiceModelRowView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceRowView {
    pub id: String,
    pub label: String,
    /// The preset it was made from; empty for a custom one.
    pub preset_label: String,
    /// The preset has changed since the service was made from it.
    pub preset_updated: bool,
    /// One per agent the service serves.
    pub agents: Vec<ServiceAgentView>,
    pub key_saved: bool,
    pub key_required: bool,
    pub models: Vec<ServiceModelRowView>,
    pub balance: Option<ProviderBalanceView>,
    pub usage: Option<ProviderPlanUsageView>,
    /// A check is under way.
    pub testing: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceAgentView {
    /// `claudeAgent` or `codex`.
    pub driver: String,
    /// `Claude Code` or `Codex`.
    pub agent: String,
    pub url: String,
    /// The agent can run on the service now (it may not have been tested).
    pub available: bool,
    /// `ready` (its last check passed), `untested`, `failed` or `unavailable`.
    pub status: String,
    /// What the last check or the problem says.
    pub message: String,
    /// When it was last checked (`5m`); empty when never.
    pub checked: String,
    /// New work on this agent uses this service.
    pub is_default: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServicePresetView {
    pub id: String,
    pub label: String,
    pub description: String,
    /// A server the user runs (Ollama, vLLM, LiteLLM…) rather than a vendor.
    pub self_hosted: bool,
    /// `Claude Code` and/or `Codex`; empty for the custom preset.
    pub agents: Vec<String>,
    pub docs_url: String,
    /// Where the vendor's API keys are made.
    pub key_url: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceDefaultView {
    pub driver: String,
    pub agent: String,
    /// The chosen service; empty for the agent's own.
    pub service_id: String,
    /// The agent's own first, then every service serving the agent.
    pub choices: Vec<ServiceDefaultChoiceView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceDefaultChoiceView {
    /// Empty for the agent's own.
    pub service_id: String,
    pub label: String,
    /// It can be chosen: available, and its last check for the agent passed.
    pub enabled: bool,
    /// Why it cannot; empty when it can.
    pub reason: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceModelRowView {
    pub id: String,
    pub label: String,
    /// The agents it is offered to; empty for every agent the service serves.
    pub agents: Vec<String>,
    /// 0 when not declared.
    pub context_window: u64,
    pub reasoning_efforts: Vec<String>,
    /// For a listed (discovered) model: it is already in the editor's table.
    pub in_draft: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceCheckView {
    pub driver: String,
    pub agent: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceEditorView {
    /// Empty for a new service.
    pub service_id: String,
    pub title: String,
    pub preset_label: String,
    pub description: String,
    pub docs_url: String,
    pub key_url: String,
    pub label: String,
    pub use_claude: bool,
    pub claude_url: String,
    /// `bearer` (`Authorization: Bearer`) or `apiKey` (`x-api-key`).
    pub claude_auth: String,
    /// Claude Code's main model (also its Opus and Sonnet choices).
    pub claude_model: String,
    /// Claude Code's background and subagent model (its Haiku); empty uses
    /// the main model.
    pub claude_small_model: String,
    pub use_codex: bool,
    pub codex_url: String,
    pub models: Vec<ServiceModelRowView>,
    /// `required`, `optional` (self-hosted) or `none`.
    pub credential_policy: String,
    pub key_saved: bool,
    /// Where the key goes, for the key field.
    pub note: String,
    /// What stops it being saved; empty when it can be.
    pub problems: Vec<String>,
    pub saving: bool,
    /// The server refused the save or check.
    pub error: String,
    /// Saving changes where the service's conversations run: those started
    /// before cannot continue on it.
    pub moves_conversations: bool,
    pub testing: bool,
    pub checks: Vec<ServiceCheckView>,
    pub discovering: bool,
    pub discovered: Vec<ServiceModelRowView>,
    pub discover_message: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FailoverPoolView {
    pub id: String,
    pub name: String,
    pub instance_ids: Vec<String>,
    pub same_driver_first: bool,
    pub allow_cross_provider: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct FailoverInstanceView {
    pub instance_id: String,
    pub driver: String,
    pub display_name: String,
    pub available: bool,
    pub limited_until: Option<String>,
    pub last_error: Option<String>,
    pub active_jobs: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingGroupView {
    pub title: String,
    pub fields: Vec<SettingFieldView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingFieldView {
    pub key: String,
    pub label: String,
    pub help: String,
    /// `bool` | `choice` | `text`
    pub kind: String,
    pub bool_value: bool,
    pub text_value: String,
    pub choices: Vec<ChoiceView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderView {
    pub instance_id: String,
    pub name: String,
    pub driver: String,
    pub status: String,
    pub version: String,
    pub auth: String,
    pub message: String,
    pub model_count: u32,
    pub enabled: bool,
    /// The account's usage limits as last reported ("Session 45% · Weekly
    /// 97%, resets in 2d"); empty when the provider has said none.
    pub limits: String,
    /// The server can sign this instance in (`StartProviderSignIn`).
    pub can_authenticate: bool,
    /// The server can install its runtime (`InstallProvider`).
    pub can_install: bool,
    pub signed_in: bool,
    /// The ways to sign in to choose from (`StartProviderSignIn.method`);
    /// empty when there is only one.
    pub sign_in_methods: Vec<ChoiceView>,
    /// What signing out does beyond Domovoi, to ask about before
    /// `SignOutProvider`; empty when the server cannot sign it out.
    pub sign_out: String,
    pub sign_in: ProviderSignInView,
    pub install: ProviderInstallView,
    /// Its settings, for an editor (`SaveProviderInstance`).
    pub config: ProviderConfigView,
    /// `SetProviderEnabled` can change `enabled`. Not when the server was
    /// started without the provider or a policy leaves it out: `message` says why.
    pub can_switch: bool,
    /// Sessions of its terminal CLI can be imported as threads (Claude Code, Codex, Pi).
    pub has_session_import: bool,
    /// They are (`SetProviderSessionImport`).
    pub imports_sessions: bool,
    /// The threads its import made (`CountImportedSessions`, `RemoveImportedSessions`).
    pub imported: ImportedSessionsView,
    /// It is signed in with a claude.ai plan nobody has said may pay.
    pub subscription_choice: Option<SubscriptionChoiceView>,
}

/// A folder that holds a pull request from another repository, for a person
/// to trust or leave.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UntrustedFolderView {
    /// What `TrustFolder` takes.
    pub folder_path: String,
    pub title: String,
    pub detail: String,
    /// Asked before the folder is trusted.
    pub confirmation: String,
    /// The pull request's page.
    pub url: String,
}

/// Who a claude.ai plan may pay for, asked once: each choice is a value of
/// the setting `key` (`SetSettingText`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionChoiceView {
    pub key: String,
    pub title: String,
    pub detail: String,
    /// Anthropic's page on what a plan may be used for.
    pub url: String,
    pub choices: Vec<ChoiceView>,
}

/// The threads a provider instance's import made.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedSessionsView {
    /// A count or a removal is under way.
    pub busy: bool,
    /// `removable` and `continued` are a count just made: ask before removing.
    pub counted: bool,
    /// Those a removal takes.
    pub removable: u32,
    /// Those work went on in here: kept unless the removal includes them.
    pub continued: u32,
    /// How the last removal went, or why it could not be done.
    pub notice: String,
}

/// A provider's sign-in under way (or as it ended).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderSignInView {
    /// `idle` | `starting` | `waiting` | `verifying` | `succeeded` | `failed` | `cancelled`.
    pub phase: String,
    pub message: String,
    /// The page to sign in on, while it waits.
    pub url: String,
    /// The redirect URL from a browser on another device can be pasted
    /// (`CompleteProviderSignIn`).
    pub takes_redirect: bool,
    pub busy: bool,
    /// The server terminal it goes on in, or ended in
    /// (`OpenProviderSignInTerminal`); empty for none.
    pub terminal_id: String,
}

/// A provider's managed runtime.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderInstallView {
    /// `idle` | `downloading` | `extracting` | `verifying` | `succeeded` | `failed` | `cancelled`.
    pub phase: String,
    pub message: String,
    pub busy: bool,
    /// How far a download is, in thousandths; 0 when unknown.
    pub progress: u32,
    /// "12 MB of 120 MB".
    pub progress_label: String,
    /// The release Domovoi installed (empty: none of its own).
    pub installed_version: String,
    /// The release offered.
    pub offered_version: String,
    pub update_available: bool,
    pub can_remove: bool,
}

/// A provider instance's settings as its editor shows them.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderConfigView {
    /// Domovoi has an editor for this driver's settings.
    pub editable: bool,
    /// The driver's built-in instance (it can't be removed).
    pub built_in: bool,
    pub display_name: String,
    pub auth_method: String,
    /// The sign-in methods this instance can use.
    pub auth_methods: Vec<ChoiceView>,
    /// A key is saved (it is never shown).
    pub has_api_key: bool,
    pub gcp_project: String,
    pub gcp_location: String,
    pub binary_path: String,
    /// A Claude account's folder on the server's machine.
    pub config_dir: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct KeybindingView {
    pub command: String,
    pub shortcut: String,
    /// The context the shortcut applies in (`when` on the wire).
    pub condition: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledTaskView {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub enabled: bool,
    pub next_run: String,
    /// Raw ISO timestamp of the next scheduled run; empty when none.
    pub next_run_at: String,
    pub last_run: String,
    /// `never` | `running` | `succeeded` | `failed`
    pub last_run_status: String,
    /// Relative age of the last run (e.g. `2h`, `now`); empty when never run.
    pub last_run_age: String,
    /// Total number of runs recorded for this task.
    pub run_count: u32,
    pub project_title: String,
    /// What the editor opens with (see `ScheduledTaskEdit`).
    pub project_id: String,
    pub schedule_kind: String,
    pub interval_minutes: u32,
    pub time_of_day: String,
    pub weekdays: Vec<u8>,
    pub run_at: String,
    pub cron_expression: String,
    pub time_zone: String,
    pub thread_mode: String,
    pub thread_id: String,
    /// The bound thread's title; empty when the task has no thread yet.
    pub thread_title: String,
    /// What its latest run is doing when that is still going ("Waiting in
    /// its thread", "Running", "Needs you" on an approval); empty otherwise.
    pub run_state: String,
    /// The thread its latest run went to (a new-thread task's last one).
    pub last_thread_id: String,
    pub workspace: String,
    pub base_branch: String,
    pub model_instance: String,
    pub model: String,
    /// Resolved human-readable model label (or the bound thread's model).
    pub model_label: String,
    pub runtime_mode: String,
    pub interaction_mode: String,
    /// Its runs may use the owner's Claude plan, up to its reserve.
    pub may_use_plan: bool,
    /// Why the last run failed; empty otherwise.
    pub last_error: String,
    /// Why a managed policy prevents this task from running; empty otherwise.
    pub blocked_by_policy: String,
    /// A webhook task's URL (or its path, when the server has no public address).
    pub webhook_url: String,
    pub bot_id: String,
    pub precheck_command: String,
    pub results_to: String,
}

/// A scheduled task's run, as its history lists it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledRunView {
    /// When it started: how long ago, and the time.
    pub started: String,
    /// "On schedule", "Run now" or "Webhook".
    pub trigger: String,
    /// "Waiting in its thread", "Running", "Needs you", "Finished", "Stopped",
    /// "Failed", "Skipped" or "Sent".
    pub status: String,
    pub failed: bool,
    /// Why it failed; empty otherwise.
    pub error: String,
    pub thread_id: String,
    pub thread_title: String,
}

/// A thread a scheduled task can be bound to.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledThreadChoiceView {
    pub id: String,
    pub project_id: String,
    pub title: String,
    /// What it is doing (when that says more than its age) and when it was
    /// last active, or "archived" for an archived bound thread.
    pub detail: String,
    /// The model its runs use (a bound task's runs follow the thread's).
    pub model_label: String,
    /// Its permissions (`approval-required` | `auto-accept-edits` |
    /// `full-access`), which a bound task's runs follow too.
    pub runtime_mode: String,
}

/// A webhook delivery as the task's log shows it.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WebhookDeliveryView {
    pub id: String,
    pub received: String,
    pub method: String,
    pub outcome: String,
    pub detail: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageView {
    pub database_size: String,
    pub reclaimable: String,
    pub last_cleanup: String,
    pub busy: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticsView {
    pub cpu: String,
    pub memory: String,
    pub processes: Vec<ProcessView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessView {
    pub pid: u32,
    pub command: String,
    pub cpu: String,
    pub memory: String,
    pub depth: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessEntryView {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub current: bool,
    /// `desktop` | `mobile` | `tablet` | `unknown` (sessions only)
    pub device_type: String,
    pub connected: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectSettingsView {
    pub linear_scope: Option<String>,
    pub id: String,
    pub title: String,
    pub workspace_root: String,
    pub thread_count: u32,
    /// The "No project" folder, where threads without a project go.
    pub is_scratch: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub last_active: String,
    #[serde(default)]
    pub last_active_ms: i64,
    pub icon: ProjectIconView,
    pub automatic_icon: ProjectIconView,
    pub index: ProjectIndexView,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectIndexView {
    /// `idle` | `indexing` | `ready` | `failed`
    pub status: String,
    pub commit_sha: String,
    pub indexed_at: String,
    pub file_count: u32,
    pub package_count: u32,
    pub edge_count: u32,
    pub symbol_count: u32,
    pub convention_paths: Vec<String>,
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectIconFilesView {
    pub project_id: String,
    pub revision: String,
    pub loading: bool,
    pub error: Option<String>,
    pub truncated: bool,
    pub files: Vec<ProjectIconFileView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectIconFileView {
    pub path: String,
    pub url: Option<String>,
    pub unavailable: bool,
    pub refresh: bool,
}

// ---- pull requests / usage ----

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestsView {
    pub loading: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub items: Vec<PullRequestRowView>,
    pub selected: Option<PullRequestDetailView>,
    pub project_id: Option<String>,
    pub state_filter: String,
    pub query: String,
    pub involvement: String,
    /// `""` | `"passing"` | `"failing"` | `"pending"`
    pub checks_filter: String,
    /// `""` | `"approved"` | `"changes-requested"` | `"review-required"`
    pub review_filter: String,
    /// `""` | `"hide"` | `"only"`
    pub draft_filter: String,
    pub truncated: bool,
    pub project_errors: Vec<String>,
    pub viewers: Vec<String>,
    pub integration: Option<ProjectIntegrationView>,
    /// An action on the selected pull request, or its checkout, is under way.
    pub busy: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestRowView {
    pub key: String,
    pub repository: String,
    pub number: u32,
    pub title: String,
    pub author: String,
    pub state: String,
    pub draft: bool,
    pub url: String,
    pub head: String,
    pub base: String,
    pub age: String,
    pub checks: String,
    pub review_status: String,
    pub review_requested: bool,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestLinkedThreadView {
    pub id: String,
    pub title: String,
    pub settled: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestReviewThreadView {
    pub id: String,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub resolved: bool,
    pub outdated: bool,
    pub can_resolve: bool,
    pub comments: Vec<WorkCommentView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestGuideStopView {
    pub title: String,
    pub summary: String,
    pub attention_kind: String,
    pub attention_note: String,
    pub files: Vec<String>,
    pub questions: Vec<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestGuideView {
    /// `idle` | `running` | `ready` | `failed`
    pub status: String,
    pub is_stale: bool,
    pub error: Option<String>,
    pub stops: Vec<PullRequestGuideStopView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestDetailView {
    pub key: String,
    pub title: String,
    pub body: Vec<MarkdownBlock>,
    pub url: String,
    pub state: String,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: u32,
    pub checks: Vec<CheckView>,
    pub loading: bool,
    pub draft: bool,
    pub number: u32,
    /// The branch it merges into.
    pub base: String,
    /// The branch it comes from.
    pub head: String,
    pub ai_review: Option<PrReviewView>,
    pub error: Option<String>,
    pub repository: String,
    pub provider: String,
    pub author: String,
    pub review_status: String,
    pub merge_status: String,
    pub reviewers: Vec<String>,
    pub labels: Vec<String>,
    pub behind_by: u32,
    pub update_methods: Vec<String>,
    pub auto_merge_enabled: bool,
    pub allowed_actions: Vec<String>,
    pub merge_methods: Vec<String>,
    pub review_verdicts: Vec<String>,
    pub can_comment: bool,
    pub linked_threads: Vec<PullRequestLinkedThreadView>,
    pub conversation: Vec<WorkCommentView>,
    pub review_threads: Vec<PullRequestReviewThreadView>,
    pub conversation_loading: bool,
    pub conversation_error: Option<String>,
    pub conversation_truncated: bool,
    pub submission_result: Option<String>,
    pub files: Vec<DiffFileView>,
    pub files_loading: bool,
    pub files_loaded: bool,
    pub files_truncated: bool,
    pub files_error: Option<String>,
    pub review_guide: Option<PullRequestGuideView>,
    pub breakdown_summary: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectIntegrationView {
    pub project_id: String,
    pub host: String,
    pub provider: String,
    pub repository: String,
    pub account: String,
    pub status: String,
    pub message: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkCommentView {
    pub author: String,
    pub time: String,
    pub body: Vec<MarkdownBlock>,
    pub url: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrReviewRiskDriverView {
    pub points: i32,
    pub label: String,
    pub detail: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrReviewFindingView {
    pub id: String,
    /// `finding` | `suggestion` | `question`
    pub kind: String,
    /// `high` | `medium` | `low`
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub action: String,
    pub path: String,
    pub line: u32,
    pub side: String,
    pub evidence_quotes: Vec<String>,
    pub counter_evidence: String,
    pub selected: bool,
    pub source_stage: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrReviewView {
    pub run_id: String,
    /// `idle` | `queued` | `running` | `validated` | `failed` | `cancelled` | `published` | `superseded`
    pub status: String,
    pub phase: String,
    pub phase_message: Option<String>,
    pub scope_mode: String,
    pub head_sha: String,
    pub is_stale: bool,
    pub risk_score: u32,
    pub risk_drivers: Vec<PrReviewRiskDriverView>,
    pub summary: String,
    pub findings: Vec<PrReviewFindingView>,
    pub selected_count: u32,
    pub published_review_id: Option<String>,
    pub error: Option<String>,
    pub can_publish: bool,
    pub busy: bool,
    pub usage_summary: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckView {
    pub name: String,
    pub status: String,
    pub description: String,
    pub required: bool,
    pub url: String,
}

/// One slice of the token composition bar (`input`, `cached`, `cache_write`, `output`, `reasoning`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageSliceView {
    pub kind: String,
    pub label: String,
    pub tokens: u64,
    pub tokens_label: String,
    pub percent: u32,
}

/// One provider's share of usage in the selected window, for filter chips and summary bars.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageProviderSummaryView {
    /// Raw provider key (`claude`, `codex`, `pi`, `antigravity`, …).
    pub key: String,
    /// Friendly display name (`Claude`, `Codex`, `Pi`, `Antigravity`, …).
    pub label: String,
    pub tokens: u64,
    pub tokens_label: String,
    pub share_percent: u32,
    pub cost: String,
}

/// One provider's contribution inside a chart bucket.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageProviderPointView {
    pub provider_key: String,
    pub provider: String,
    pub tokens: u64,
}

/// One chronological slot of the usage trend chart (an hour for Today, a day otherwise).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageSeriesPointView {
    /// Stable slot key (`YYYY-MM-DD` or `HH:00`).
    pub key: String,
    /// Short axis label (`Nov 22`, `14:00`).
    pub label: String,
    /// Readable label for callouts and accessibility (`Nov 22, 2026`, `14:00–15:00`).
    pub detail_label: String,
    pub total_tokens: u64,
    pub total_label: String,
    pub cost: String,
    pub by_provider: Vec<UsageProviderPointView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageView {
    pub loading: bool,
    pub error: Option<String>,
    pub range_label: String,
    /// The span asked for (`LoadUsage`), in days: 1, 7, 30 or 90.
    pub days: u32,
    /// True when the series and rows are bucketed by hour (Today).
    pub hourly: bool,
    /// Compact total (`14.8M`).
    pub total_tokens: String,
    /// Exact comma-grouped total (`14,823,901`), for tooltips and accessibility.
    pub total_tokens_exact: String,
    /// What the span cost (`$12.40`); empty when the server has no prices.
    pub total_cost: String,
    /// Cache read share of total input tokens, 0–100.
    pub cache_hit_percent: u32,
    /// `74%`; empty when there are no input tokens.
    pub cache_hit_label: String,
    /// Average tokens per active day (`2.1M/day`) or active hour (`620k/hr`).
    pub daily_avg_tokens: String,
    pub active_days: u32,
    pub sessions: u64,
    pub turns: u64,
    /// Non-empty token categories for the stacked mix bar.
    pub token_mix: Vec<UsageSliceView>,
    /// Active provider filter key, or empty for all providers.
    pub selected_provider: String,
    /// Providers present in the loaded window (always unfiltered, so chips stay stable).
    pub providers: Vec<UsageProviderSummaryView>,
    /// Chronological, zero-filled series points for the activity bar chart.
    pub series: Vec<UsageSeriesPointView>,
    /// Activity rows sorted newest-first.
    pub rows: Vec<UsageRowView>,
    /// The span's totals by model, most tokens first.
    pub by_model: Vec<UsageRowView>,
    /// Non-empty scan warnings from partial/failed provider log sources.
    pub source_notices: Vec<String>,
    pub notice: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageRowView {
    pub day: String,
    /// Short hour label (`14:00`) for hourly rows; empty for daily or by-model rows.
    pub hour_label: String,
    /// Raw provider key (`claude`, `codex`, `pi`, `antigravity`, …).
    pub provider_key: String,
    /// Friendly provider display name (`Claude`, `Codex`, …).
    pub provider: String,
    pub model: String,
    pub input: String,
    pub cached: String,
    pub cache_write: String,
    pub output: String,
    pub reasoning: String,
    pub total: String,
    pub total_tokens: u64,
    /// Share of the filtered total, 0–100.
    pub share_percent: u32,
    /// Cache hit share of this row's input tokens, 0–100.
    pub cache_hit_percent: u32,
    pub sessions: u64,
    /// `$0.42`; empty when the server has no prices.
    pub cost: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssuesView {
    pub issue_project: Option<String>,
    pub issue_filter: String,
    pub issue_rows: Vec<IssueRowView>,
    pub issue_detail: Option<IssueDetailView>,
    pub issues_loading: bool,
    pub issues_notice: Option<String>,
    pub more_issues: bool,
    pub issue_query: String,
    pub issue_selected: Option<IssueRowView>,
    pub issue_detail_loading: bool,
    pub issue_detail_error: Option<String>,
    pub issue_compose: IssueComposeView,
    pub issue_write: IssueWriteView,
}

/// Filing an issue in the project browsed. The client keeps what is typed.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueComposeView {
    /// The project's tracker takes new issues: offer the form.
    pub available: bool,
    /// Where it can go; a choice only when there are several.
    pub scopes: Vec<String>,
    pub scope: String,
    pub templates: Vec<IssueTemplateView>,
    pub loading_templates: bool,
    pub sending: bool,
    pub error: String,
    /// Moves when an issue has been filed: the form is done with.
    pub filed: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueTemplateView {
    pub key: String,
    pub name: String,
    pub about: String,
    pub title: String,
    pub body: String,
}

/// What can be written to the open issue.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueWriteView {
    pub can_comment: bool,
    pub states: Vec<IssueStateChoiceView>,
    pub sending: bool,
    pub error: String,
    /// Moves when a comment has landed: empty `commented_issue`'s box.
    pub commented: u32,
    pub commented_issue: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueStateChoiceView {
    /// What `SetIssueState` takes.
    pub name: String,
    /// "Close as completed", "Reopen".
    pub label: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssuePickerView {
    pub issue_picker_project: String,
    pub issue_picker_query: String,
    pub issue_picker_rows: Vec<IssueRowView>,
    pub issue_picker_loading: bool,
    pub issue_picker_notice: Option<String>,
    pub issue_picker_retry: bool,
    pub issue_picker_more: bool,
    pub issue_picker_confirmation: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueRowView {
    pub issue_id: String,
    pub issue_source: String,
    pub issue_label: String,
    pub issue_url: String,
    pub issue_state: String,
    pub issue_assignees: String,
    pub linked_thread_id: Option<String>,
    pub linked_thread_title: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueDetailView {
    pub issue_body: String,
    pub issue_comments: Vec<String>,
    pub closing_pull_request_url: Option<String>,
    pub description: Vec<MarkdownBlock>,
    pub comments: Vec<WorkCommentView>,
    pub related: Vec<IssueRelatedPullRequestView>,
    pub older_comments: bool,
    pub loading_comments: bool,
    pub comments_error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueRelatedPullRequestView {
    pub title: String,
    pub state: String,
    pub url: String,
    pub key: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueCardView {
    pub issue_label: String,
    pub issue_url: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestSheetView {
    pub pr_sheet_title: String,
    pub pr_sheet_body: String,
    pub pr_sheet_draft: bool,
    pub pr_sheet_supports_draft: bool,
    pub pr_sheet_base: String,
    pub pr_sheet_repository: Option<String>,
    pub pr_sheet_bases: Vec<String>,
    pub pr_sheet_files: Vec<PullRequestFileView>,
    pub pr_sheet_branch: Option<String>,
    pub pr_sheet_existing_url: Option<String>,
    pub pr_sheet_notice: Option<String>,
    pub pr_sheet_loading: bool,
    pub pr_sheet_progress: Option<String>,
    pub pr_sheet_can_create: bool,
    pub pr_sheet_can_generate: bool,
    pub pr_sheet_generating: bool,
    pub pr_sheet_linked_ticket: Option<String>,
    pub pr_sheet_ticket: Option<String>,
    pub pr_sheet_template: Option<String>,
    pub pr_sheet_templates: Vec<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestFileView {
    pub pr_file_path: String,
    pub pr_file_selected: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequestStatusView {
    /// Canonical PR key (`projectId#owner/repo#number`) for in-app inspection.
    pub pr_status_key: String,
    pub pr_status_number: u32,
    pub pr_status_title: String,
    /// `open` | `draft` | `merged` | `closed` | ``
    pub pr_status_state: String,
    pub pr_status_url: String,
    /// Only populated while the pull request is open or draft.
    pub pr_status_checks: Option<String>,
    /// Only populated while the pull request is open or draft.
    pub pr_status_review: Option<String>,
    pub pr_status_following: bool,
    /// Number of unresolved review threads (0 when merged or closed).
    pub pr_status_unresolved_count: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LinearSettingsView {
    pub linear_account: Option<String>,
    pub linear_notice: Option<String>,
    pub linear_connected: bool,
    pub linear_teams: Vec<LinearTeamView>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LinearTeamView {
    pub linear_team_key: String,
    pub linear_team_name: String,
}

/// The Bots screen (`BotAction::Show` fills it).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotsView {
    pub rows: Vec<BotRowView>,
    /// What waits for the owner's answer across every bot.
    pub inbox: Vec<BotItemView>,
    pub templates: Vec<BotTemplateView>,
    /// The open bot's page.
    pub detail: Option<BotDetailView>,
    /// The form that makes or changes a bot, while it is open.
    pub form: Option<BotFormView>,
    /// The open bot's persona or memory being written, while it is.
    pub editor: Option<BotEditorView>,
}

/// `BotAction::OpenEditor` opens it; `BotAction::SaveEditor` closes it once
/// it is saved.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotEditorView {
    /// The memory, not the persona.
    pub editor_memory: bool,
    /// What writing starts from.
    pub editor_text: String,
    pub editor_saving: bool,
    pub editor_problem: String,
}

/// `BotAction::OpenForm` opens it. What the shell edits starts from here.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotFormView {
    /// Empty for a new one.
    pub form_bot_id: String,
    pub form_name: String,
    pub form_look: crate::companion::CompanionLook,
    pub form_favorites: Vec<ModelRowView>,
    pub form_groups: Vec<ModelGroupView>,
    pub form_model: Option<ModelOption>,
    /// The model's options, its effort first (`PickOption`).
    pub form_traits: Vec<TraitView>,
    /// Why the chosen agent can't run now; empty when it can.
    pub form_blocked: String,
    pub form_permissions: Vec<ChoiceView>,
    pub form_permission: String,
    /// What it can be linked to; the first, with an empty value, is none.
    pub form_projects: Vec<ChoiceView>,
    pub form_project: String,
    /// The agent is Claude on a claude.ai plan, so `may_use_plan` is asked.
    pub form_asks_plan: bool,
    pub form_may_use_plan: bool,
    /// It starts work only in the project it is linked to (asked with one).
    pub form_own_project_only: bool,
    pub form_paused: bool,
    /// Saving moves the bot to another agent, with a new chat.
    pub form_new_chat: bool,
    pub form_saving: bool,
    pub form_problem: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotRowView {
    pub bot_id: String,
    pub bot_name: String,
    pub look: crate::companion::CompanionLook,
    pub paused: bool,
    /// "Claude · Opus 5.6".
    pub agent_label: String,
    /// Why that agent can't run now (not installed, signed out).
    pub agent_problem: String,
    /// Empty for a bot on no project.
    pub project_name: String,
    pub waiting_on_you: u32,
    /// Its live line and how it is meant, as in the sidebar.
    pub row_line: String,
    pub row_tone: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotTemplateView {
    pub template_id: String,
    pub template_name: String,
    pub template_summary: String,
    /// What it is listed under.
    pub template_category: String,
    /// What a report of it looks like.
    pub template_sample: String,
    /// What it can't work without; empty for nothing.
    pub template_needs: String,
    /// The automation that comes with it, turned off ("Weekdays at 9:00").
    pub template_automation: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotItemView {
    pub item_id: String,
    pub number_label: String,
    pub bot_name: String,
    pub item_title: String,
    pub status_label: String,
    pub needs_answer: bool,
    pub closed: bool,
    pub question: String,
    pub answer_options: Vec<String>,
    pub item_note: String,
    /// Something happened on it since the owner looked.
    pub unseen: bool,
    /// The heading it stands under: "Needs You", "In Progress", "Waiting" or
    /// "Closed". Those of one group follow one another.
    pub item_group: String,
    /// "No change for 4 days" for work that stopped moving.
    pub stale_label: String,
    /// Where it is worked on (empty: nowhere yet).
    pub item_thread_id: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotSuggestionView {
    pub suggestion_id: String,
    pub bot_name: String,
    pub suggestion_title: String,
    pub why: String,
    pub suggested_ask: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotRevisionView {
    pub revision_id: String,
    pub revision_summary: String,
    pub diff: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotTaskView {
    pub task_id: String,
    pub task_title: String,
    pub task_schedule: String,
    pub task_enabled: bool,
    /// "Next Fri 12:00"; empty when it is off.
    pub task_next: String,
    /// "Ran 2h ago", "Failed 2h ago: …".
    pub task_last: String,
    pub task_failed: bool,
    /// `Running` | `Needs you` | `Waiting in its thread` | empty
    pub task_state: String,
}

/// A run of an automation or a started suggestion in a thread of its own, or
/// an earlier chat.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotPastView {
    pub past_thread_id: String,
    pub past_title: String,
    /// The start of the last thing it said.
    pub past_said: String,
    /// `Working` | `Failed` | `Stopped` | empty
    pub past_state: String,
    pub past_age: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct BotDetailView {
    pub bot_id: String,
    pub bot_name: String,
    pub look: crate::companion::CompanionLook,
    pub paused: bool,
    pub agent_label: String,
    pub agent_problem: String,
    /// Its background work may use the owner's Claude plan.
    pub may_use_plan: bool,
    /// `approval-required` | `auto-accept-edits` | `full-access`.
    pub permission_mode: String,
    pub home_path: String,
    /// Its persona (`SOUL.md`), as text to read.
    pub soul_blocks: std::sync::Arc<Vec<MarkdownBlock>>,
    /// Nothing of it is notified on this device (`mute`, `unmute`).
    pub bot_muted: bool,
    /// The memory's facts, each of which can be forgotten.
    pub memory_facts: Vec<String>,
    pub revisions: Vec<BotRevisionView>,
    /// Its work, by `item_group`.
    pub work_items: Vec<BotItemView>,
    /// The work it handed to projects, what goes on first.
    pub bot_workers: Vec<DelegateView>,
    /// What ran beside its chat and its earlier chats, narrowed by
    /// `past_query` (`BotAction::FindPast`).
    pub past: Vec<BotPastView>,
    pub past_query: String,
    /// Its chat's thread; empty before it has one.
    pub bot_chat_id: String,
    pub linked_project: String,
    pub own_project_only: bool,
    pub bot_suggestions: Vec<BotSuggestionView>,
    pub automations: Vec<BotTaskView>,
    pub tidy_on: bool,
    pub tidy_at: String,
    pub tidy_own_model: bool,
    /// "Next tomorrow 03:00"; empty when it is off.
    pub tidy_next: String,
    pub tidy_status: String,
    pub tidy_can_undo: bool,
    pub look_on: bool,
    pub look_every: String,
    pub look_weekdays_only: bool,
    pub look_focus: String,
    pub look_own_model: bool,
    pub look_next: String,
    pub look_status: String,
}
