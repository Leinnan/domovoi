//! The Crux app: events (user intents and shell callbacks), effects, and the
//! `App` impl that hands off to `update` and `present`.

use crate::copy::CopyOperation;
use crate::local::{LocalOperation, LocalOutput};
use crate::model::Model;
use crate::notify::NotifyOperation;
use crate::socket::{SocketEvent, SocketOperation};
use crate::store::StoreOperation;
use crate::tunnel::{TunnelOperation, TunnelOutput};
use crate::view::ViewModel;
use crux_core::{App, Command, macros::effect, render::RenderOperation};
use crux_http::protocol::HttpRequest;
use facet::Facet;
use facet_generate_attrs as typegen;
use serde::{Deserialize, Serialize};

/// A model in the service editor's model table. An empty `agents` offers
/// it to every agent the service serves; `context_window` 0 is unknown.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ServiceModelDraft {
    pub id: String,
    pub label: String,
    pub agents: Vec<String>,
    pub context_window: u64,
    pub reasoning_efforts: Vec<String>,
}

/// The MCP server editor as typed. `kind` is `stdio` (`command`, `args` one
/// a line) or `http` (`url`); the variables are its environment or headers.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolServerDraft {
    pub name: String,
    pub kind: String,
    pub command: String,
    pub args: String,
    pub url: String,
    /// For a server that registers no apps by itself; empty for none.
    pub oauth_client_id: String,
    pub variables: Vec<ToolVariableDraft>,
}

/// `saved` with an empty value keeps the sensitive value the server has.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolVariableDraft {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
    pub saved: bool,
}

/// The answer to one question: its id and the options chosen (or text typed).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct QuestionAnswer {
    pub question_id: String,
    pub values: Vec<String>,
}

/// A scheduled task as its editor saves it (`id` empty for a new one).
///
/// `schedule_kind`: `interval` (`interval_minutes`), `fixed_time`
/// (`time_of_day` "HH:MM", `weekdays` 0 = Sunday, none for every day), `once`
/// (`run_at`, ISO with an offset), `cron` (`cron_expression`) or `webhook`.
/// `time_zone` applies to `fixed_time` and `cron`. `thread_mode`: `new_thread`,
/// `continue` or `fresh_session` (both with `thread_id`). `workspace`: `root`,
/// or `worktree` from `base_branch`. An empty model uses the composer's.
/// A provider instance's settings as an editor saves them (Antigravity's:
/// `auth_method` `oauth-personal` | `oauth-business` | `gemini-api-key` |
/// `agent-platform`). An empty `instance_id` adds a new instance; an empty
/// `api_key` keeps the one saved.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ProviderInstanceEdit {
    pub instance_id: String,
    pub driver: String,
    pub display_name: String,
    pub enabled: bool,
    pub auth_method: String,
    pub api_key: String,
    pub gcp_project: String,
    pub gcp_location: String,
    pub binary_path: String,
    /// Where a Claude account (`claudeAgent`) keeps its sign-in, settings and
    /// sessions. Empty for a new one: a folder of its own is chosen.
    pub config_dir: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ScheduledTaskEdit {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub project_id: String,
    pub schedule_kind: String,
    pub interval_minutes: u32,
    pub time_of_day: String,
    pub weekdays: Vec<u8>,
    pub run_at: String,
    /// For `cron`: `minute hour day month weekday`.
    pub cron_expression: String,
    /// The IANA zone of a `fixed_time` or `cron` schedule; empty for the server's.
    pub time_zone: String,
    pub thread_mode: String,
    pub thread_id: String,
    pub workspace: String,
    pub base_branch: String,
    pub model_instance: String,
    pub model: String,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub enabled: bool,
    /// Its runs may use the owner's Claude plan, up to its reserve.
    pub may_use_plan: bool,
    /// The bot whose automation this is; empty for none.
    pub bot_id: String,
    /// A shell command run first: the run is skipped when it fails.
    pub precheck_command: String,
    /// `thread` | `bot_chat` | `none` | `owner_inbox`; empty for the usual place.
    pub results_to: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[repr(C)]
pub enum Event {
    /// An action in the cross-machine thread picker.
    ThreadHandoff {
        action: String,
        value: String,
    },
    /// An action in the sheet that moves the open thread to another project
    /// or folder of its machine: `open`, `project`, `path`, `confirm`, `close`.
    ThreadMove {
        action: String,
        value: String,
    },
    /// An action in the Tools settings on the server or skill `name`:
    /// `scope`, `add`, `edit`, `close`, `switch`, `skill`, `remove`, `import`,
    /// `signIn`, `completeSignIn` (`value`: the address a browser ended on),
    /// `cancelSignIn`, `signOut`.
    AgentTools {
        action: String,
        name: String,
        value: String,
    },
    /// Saves the MCP server editor. Sensitive values travel only in this
    /// event, never in the model.
    SaveToolServer {
        draft: ToolServerDraft,
    },
    /// An action in the open thread's Tools sheet: `open`, `close`, or
    /// `server` and `skill` with `on`, `off` or `default`.
    ThreadTools {
        action: String,
        name: String,
        value: String,
    },
    // Connection and lifecycle
    /// At launch: restore saved environments and reconnect to the last one.
    /// `surface` is `desktop` or `mobile`; the label and OS describe this
    /// device in the server's access list.
    Launch {
        surface: String,
        device_label: String,
        device_os: String,
    },
    /// A local server by URL: pair with a one-time code, or (empty code)
    /// reuse this device's saved token.
    Connect {
        server_url: String,
        pairing_code: String,
    },
    /// A remote server from a `domovoi://connect?ticket=…&code=…` link (over
    /// iroh) that the user gave the app: pasted, typed or scanned. Connects
    /// at once. A link that reached the app from outside is `OpenLink`.
    ConnectRemote {
        link: String,
    },
    /// A `domovoi://connect` link the system handed the app (clicked in a
    /// browser, a mail, another app). Nothing connects yet: the core asks
    /// first (`ConnectionView.link_request`), and what is connected stays so.
    OpenLink {
        link: String,
    },
    /// The user's answer to `ConnectionView.link_request` (`id` is its id).
    AnswerLinkRequest {
        id: u32,
        accept: bool,
    },
    /// Signs in to the server running on this machine
    /// (`ConnectionView.local_server`), with no pairing code.
    ConnectLocalServer,
    SelectEnvironment {
        id: String,
    },
    /// Signs this device out of the server (when reachable) and forgets it.
    ForgetEnvironment {
        id: String,
    },
    RenameEnvironment {
        id: String,
        label: String,
    },
    SetCompanion {
        id: String,
        look: crate::companion::CompanionLook,
    },
    ResetCompanion {
        id: String,
    },
    /// Moves a saved server up (`delta` < 0) or down the list.
    MoveEnvironment {
        id: String,
        delta: i32,
    },
    /// The user asked to connect now: skips the backoff, undoes Disconnect.
    Reconnect,
    /// Pull to refresh: connected, the shell and the open thread catch up
    /// on anything missed; otherwise the same as `Reconnect`.
    Resync,
    /// The shell's backoff timer for the retry numbered `retry_gen` fired.
    RetryTimer {
        retry_gen: u64,
    },
    Disconnect,
    /// The app went to the background / came back (mobile).
    Suspend,
    Resume,
    /// The device's network changed (Wi-Fi to cellular).
    NetworkChanged,
    /// The device has a network path (`online`) or none.
    NetworkStatus {
        online: bool,
    },
    /// The device's APNs token (`environment`: `sandbox` | `production`);
    /// registered with each server this device connects to.
    PushToken {
        token: String,
        environment: String,
    },
    /// A UnifiedPush endpoint this device got from its distributor, with its
    /// Web Push keys (`p256dh`, `auth`, base64url); registered with each
    /// server this device connects to (`/api/domovoi/push/webpush`). An empty
    /// endpoint: the distributor dropped it.
    PushEndpoint {
        endpoint: String,
        p256dh: String,
        auth: String,
    },
    /// A Live Activity for a thread of the server `server_id` (empty: the one
    /// in use), and its push token (APNs host `environment`: `sandbox` or
    /// `production`); registered with that server only. An empty token: the
    /// activity is over.
    ActivityToken {
        server_id: String,
        thread_id: String,
        token: String,
        environment: String,
    },
    /// The device's token that lets a server start a Live Activity while the
    /// app is closed; registered with each server this device connects to.
    ActivityStartToken {
        token: String,
        environment: String,
    },
    /// A push notification was opened: `environment_id` is the server's.
    OpenNotification {
        environment_id: String,
        thread_id: String,
    },
    /// Allow or Decline on an approval's notification: answered without
    /// opening the app (queued until the connection is back).
    RespondFromNotification {
        environment_id: String,
        thread_id: String,
        request_id: String,
        decision: String,
    },
    /// Allow / Decline from a Live Activity, which knows the thread but not
    /// the request: the thread's pending approval is answered.
    RespondToThread {
        environment_id: String,
        thread_id: String,
        decision: String,
    },
    /// Stop from a Live Activity: ends the turn under way in that thread.
    StopThread {
        environment_id: String,
        thread_id: String,
    },
    /// A question answered by typing in its notification (`QUESTION`).
    AnswerFromNotification {
        environment_id: String,
        thread_id: String,
        request_id: String,
        question_id: String,
        text: String,
    },
    /// Syncs device-local notification & Live Activity preferences (and E2EE public key).
    SyncPushPreferences {
        prefs_json: String,
        e2ee_public_key: Option<String>,
    },
    /// Registers or unregisters the unified Fleet Live Activity update token.
    FleetActivityToken {
        server_id: String,
        token: String,
        environment: String,
    },
    /// Registers the device's Fleet Live Activity push-to-start token.
    FleetStartToken {
        token: String,
        environment: String,
    },
    /// Headless action executed via `POST /api/domovoi/push/action` with confirmed result.
    BackgroundAction {
        action_id: String,
        environment_id: String,
        thread_id: String,
        request_id: Option<String>,
        question_id: Option<String>,
        kind: String,
        text: Option<String>,
    },
    /// Wall clock from the shell, at launch and periodically (for ages).
    Tick {
        now_ms: i64,
    },
    AppFocus {
        focused: bool,
    },
    DismissToast,
    /// The toast's button ("Undo") was tapped.
    ToastAction,
    /// Something the shell did itself (an image copied or saved) to tell the
    /// user about, in the same toast as the core's own. `kind` is `error` |
    /// `info` | `success`.
    ShowNotice {
        kind: String,
        message: String,
    },

    // Navigation and sidebar
    SelectThread {
        thread_id: String,
    },
    NewThread {
        project_id: Option<String>,
    },
    /// `pull-requests` | `usage`
    ShowRoute {
        route: String,
    },
    ToggleProject {
        project_id: String,
    },
    /// What this device is notified of (`SettingsView.notifications`): a kind's
    /// `key` and a mode's `value`, `minTurnSecs` and seconds, or
    /// `pausedUntilMs` and Unix ms (0 ends the pause).
    SetNotificationPreference {
        key: String,
        value: String,
    },
    /// No notifications of this thread on this device, or again.
    MuteThread {
        thread_id: String,
        muted: bool,
    },
    /// Hides the machine's warning until what it is about has passed.
    HideMachineWarning,
    ShowAllThreads {
        project_id: String,
    },
    /// Groups the thread list by `status` (Inbox, Running, Inactive,
    /// Archived) or by `project`; saved on this device.
    SetSidebarGrouping {
        grouping: String,
    },
    /// Collapses or expands a status section: `inbox` | `running` |
    /// `inactive` | `archived`; saved on this device.
    ToggleSection {
        section: String,
    },
    /// Shows all of a section's rows (or the first ones again).
    ShowAllInSection {
        section: String,
    },
    SetSearch {
        query: String,
    },
    /// Enter in the search field: moves the draft text into chips.
    CommitSearch,
    /// Accepts an autocomplete suggestion for the draft's active token.
    AcceptSearchSuggestion {
        token: String,
    },
    /// Removes a search chip by its place in `SidebarView.search_chips`.
    RemoveSearchChip {
        index: u32,
    },
    /// Negates (or un-negates) a committed search chip.
    ToggleSearchChipNegated {
        index: u32,
    },
    ClearSearch,
    /// The search field was entered (`on`) or left with Escape or Back.
    SetSearchFocus {
        on: bool,
    },
    /// Brings back the default-query chips this search took off.
    RestoreSearchDefault,
    /// Lists every flat result, past the first ones.
    ShowAllSearchResults,
    /// `recent` | `created` | `title` | `status`.
    SetSearchSort {
        sort: String,
    },
    /// Saves the current query under `name` (empty: derived from the query).
    SaveSearch {
        name: String,
    },
    RunSavedSearch {
        id: String,
    },
    DeleteSavedSearch {
        id: String,
    },
    /// Replaces the search with a recent one.
    RunRecentSearch {
        query: String,
    },
    DeleteRecentSearch {
        query: String,
    },
    ClearRecentSearches,
    SavedSearchesLoaded {
        value: Option<String>,
    },
    RecentsLoaded {
        value: Option<String>,
    },
    /// Creates a user tag; `color` empty picks the next palette colour.
    /// With `thread_id` or `project_id`, the new tag is put on it too.
    CreateTag {
        name: String,
        color: String,
        thread_id: Option<String>,
        project_id: Option<String>,
    },
    UpdateTag {
        id: String,
        name: String,
        color: String,
    },
    DeleteTag {
        id: String,
    },
    /// Moves every assignment of `from` to `to` and deletes `from`.
    MergeTags {
        from: String,
        to: String,
    },
    SetThreadTag {
        thread_id: String,
        tag_id: String,
        on: bool,
    },
    SetProjectTag {
        project_id: String,
        tag_id: String,
        on: bool,
    },
    /// Replaces the tag colour suggestions (`#rrggbb`).
    SetTagPalette {
        colors: Vec<String>,
    },
    /// Sets the default search query (`""` clears it).
    SetDefaultThreadQuery {
        query: String,
    },
    RenameThread {
        thread_id: String,
        title: String,
    },
    /// The open thread, stopped by a usage limit: continue it when the limit
    /// resets (`snooze` false), or snooze it until then (`snooze` true).
    PlanForLimitReset {
        snooze: bool,
    },
    /// Takes back what `PlanForLimitReset` set.
    CancelLimitPlan,
    PinThread {
        thread_id: String,
        pinned: bool,
    },
    SettleThread {
        thread_id: String,
        settled: bool,
    },
    /// Hides the thread until `until_ms` (Unix ms); 0 wakes it now.
    SnoozeThread {
        thread_id: String,
        until_ms: i64,
    },
    MarkThreadUnread {
        thread_id: String,
    },
    /// Shows only unread threads (and ones waiting on you) in the list.
    SetUnreadOnly {
        on: bool,
    },
    ArchiveThread {
        thread_id: String,
        archived: bool,
    },
    DeleteThread {
        thread_id: String,
    },
    AddProject {
        path: String,
    },
    CreateProject {
        name: String,
    },
    SetProjectIcon {
        project_id: String,
        kind: String,
        text: String,
        symbol: String,
        color: String,
    },
    LoadProjectIcon {
        project_id: String,
    },
    /// Draw a completed Mermaid block (`key` is the shell's own, one per
    /// source and theme); its URL comes in `ViewModel::diagrams`.
    LoadDiagram {
        key: String,
        source: String,
        dark: bool,
    },
    SearchProjectIconFiles {
        project_id: String,
        query: String,
    },
    LoadProjectIconThumbnail {
        project_id: String,
        path: String,
    },
    CloseProjectIconFiles {
        project_id: String,
    },
    SetProjectIconFile {
        project_id: String,
        path: String,
    },
    RenameProject {
        project_id: String,
        title: String,
    },
    RemoveProject {
        project_id: String,
    },
    SetProjectHidden {
        project_id: String,
        hidden: bool,
    },
    SetProjectsHidden {
        project_ids: Vec<String>,
        hidden: bool,
    },
    SetProjectPinned {
        project_id: String,
        pinned: bool,
    },
    SetShowHiddenProjects {
        show: bool,
    },
    OpenScratch,
    PromoteScratchThread {
        thread_id: String,
    },
    /// Lists folders with Claude Code / Codex / Pi sessions on the server.
    ScanAgentSessions,
    /// Makes each folder a project (unless it is one) and imports its recent sessions.
    ImportAgentSessions {
        paths: Vec<String>,
    },
    /// Cloning a repository as a project: `open`, `close`, `source` (`value`:
    /// what was typed), `start` (`value`: the folder to clone into), and
    /// `cancel`, `retry` and `dismiss` (`value`: the project).
    ProjectClone {
        action: String,
        value: String,
    },
    /// The server's folders at `path` (empty: the home folder).
    BrowseFolders {
        path: String,
    },

    // Thread
    /// `accept` | `acceptForSession` | `decline`
    Respond {
        request_id: String,
        decision: String,
    },
    /// Answers a question (`user_input` request with questions).
    RespondUserInput {
        request_id: String,
        answers: Vec<QuestionAnswer>,
    },
    /// Leaves a question unanswered (the agent carries on).
    DismissUserInput {
        request_id: String,
    },
    /// Answers the open thread's secret request (`SecretRequestView.item_id`)
    /// with `value`, sent once (`secrets.answerRequest`) and kept nowhere:
    /// not in the model, the outbox or anything saved, and not sent again
    /// after a dropped connection. The shell clears its field once sent.
    AnswerSecret {
        item_id: String,
        value: String,
    },
    /// Declines a secret request: the agent is told no value comes.
    DeclineSecret {
        item_id: String,
    },
    Interrupt,
    Revert {
        checkpoint_id: String,
    },
    /// Sends the draft into the turn under way (`can_steer`), instead of
    /// queueing it behind the turn as `Send` does.
    Steer,
    /// A queued message (`QueuedMessageView.run_id`): dropped, changed,
    /// sent into the turn under way now, or moved up (`delta` < 0) or down.
    CancelQueued {
        run_id: String,
    },
    EditQueued {
        run_id: String,
        text: String,
    },
    SteerQueued {
        run_id: String,
    },
    MoveQueued {
        run_id: String,
        delta: i32,
    },
    /// Starts the queue a stop held.
    ResumeQueue,
    /// A new thread with the conversation so far (its last finished turn),
    /// opened once the server has made it.
    ForkThread {
        thread_id: String,
    },
    /// A new thread with the conversation up to the turn of a row
    /// (`ItemView.can_fork_here`), opened once the server has made it.
    ForkFromItem {
        item_id: String,
    },
    /// Sends the open fork's work back to the thread it came from.
    MergeBack,
    /// Stops a running subagent (its row's `id`).
    StopSubagent {
        subagent_id: String,
    },
    /// Opens the side panel directly to the unified **Tasks** tab.
    OpenTasksPanel,
    /// Drills into a subagent or delegated task transcript inside the Tasks panel.
    InspectBackgroundTask {
        task_id: String,
        thread_id: String,
    },
    /// Returns from the in-panel task transcript back to the Tasks overview list.
    CloseTaskInspector,
    /// Updates the draft message in the embedded Tasks inspector composer.
    SetTaskInspectorDraft {
        text: String,
    },
    /// Sends the draft message to the inspected writable delegated task.
    SendTaskInspectorMessage,
    /// Stops a running background task (`subagent`, `delegated`, or future `command`).
    StopBackgroundTask {
        id: String,
        kind: String,
        child_thread_id: Option<String>,
    },
    /// Dismisses finished background tasks locally for the open thread (non-destructive).
    ClearFinishedBackgroundTasks,
    /// Restores dismissed finished background tasks for the open thread.
    RestoreDismissedBackgroundTasks,
    /// Carries out the plan the agent proposed (a `plan` row's `plan_id`).
    ImplementPlan {
        plan_id: String,
    },
    /// Saves a `plan` row's markdown to the thread's workspace at `path`
    /// (relative; `plans/<title>.md` when empty).
    SavePlan {
        item_id: String,
        path: String,
    },
    /// Goes on with the open thread in Claude Code itself, in one of the
    /// thread's terminals (`ThreadPageView.can_continue_in_claude_code`).
    /// The thread takes no messages until Claude Code ends there.
    ContinueInClaudeCode,
    /// Has the agent compact its context now (`/compact`), leaving the draft
    /// as it is (`ContextUsageView.can_compact`).
    Compact,
    /// Loads the active conversation behind the OpenCode context meter.
    InspectOpenCodeContext,
    CloseOpenCodeContext,
    /// Has the server name the thread again from its conversation.
    RegenerateTitle {
        thread_id: String,
    },
    /// Forgets the tools "Allow for Thread" allowed in the thread: its next
    /// agent sessions ask again (Domovoi's own).
    ForgetThreadPermissions {
        thread_id: String,
    },
    /// Changes a thread's permissions without opening it (a scheduled task's thread).
    SetThreadRuntimeMode {
        thread_id: String,
        mode: String,
    },
    SetRuntimeMode {
        mode: String,
    },
    SetInteractionMode {
        mode: String,
    },
    FindInThread {
        query: String,
    },
    FindNext {
        forward: bool,
    },
    CloseFind,

    // Composer
    SetDraft {
        text: String,
    },
    SelectModel {
        instance_id: String,
        model: String,
    },
    /// Chooses a model through a particular service. Unlike `SelectModel`'s
    /// older form this distinguishes equal model ids offered by two services.
    SelectModelService {
        instance_id: String,
        model: String,
        service_id: String,
        service_revision: u64,
    },
    /// The model picker's search field.
    SetModelQuery {
        query: String,
    },
    /// Lists the models hidden from the picker too.
    SetShowHiddenModels {
        show: bool,
    },
    /// Reloads the server's model services (the settings page shows them).
    LoadModelServices,
    /// Explicitly probes the server for running local oMLX instances (port
    /// 8000, non-secret ~/.omlx/settings.json, and saved local oMLX services).
    /// Never triggered automatically.
    DetectLocalModelServices,
    /// Opens the service editor pre-filled from a detected local server (or
    /// opens the matching saved service with the detected models listed).
    StartDetectedServiceDraft {
        detected_id: String,
    },
    RemoveModelService {
        id: String,
    },
    /// Opens the service editor: a new service from `preset_id` (empty for
    /// a blank one), or the saved service `service_id`.
    StartServiceDraft {
        preset_id: String,
        service_id: String,
    },
    /// Changes one field of the service editor: `label`, `useClaude` and
    /// `useCodex` (`true` | `false`), `claudeUrl`, `codexUrl`, `claudeAuth`
    /// (`bearer` | `apiKey`), `claudeModel` (Claude Code's main model),
    /// `claudeSmallModel` (its background and subagent model) or
    /// `credentialPolicy` (`required` | `optional` | `none`).
    EditServiceDraft {
        field: String,
        value: String,
    },
    /// Replaces the service editor's models.
    SetServiceDraftModels {
        models: Vec<ServiceModelDraft>,
    },
    /// Adds models the service listed (`DiscoverServiceModels`) to the editor.
    AddDiscoveredServiceModels {
        ids: Vec<String>,
    },
    CancelServiceDraft,
    /// Saves the service editor. `key` absent keeps the saved key, empty
    /// removes it. The key travels only in this event, never in the model.
    SaveServiceDraft {
        key: Option<String>,
    },
    /// Checks the editor's draft against the service with `key`, or the
    /// saved key when absent. Each agent's smallest request is sent.
    TestServiceDraft {
        key: Option<String>,
    },
    /// Lists the models the draft's address for `driver` offers.
    DiscoverServiceModels {
        driver: String,
        key: Option<String>,
    },
    /// Checks a saved service.
    TestModelService {
        id: String,
    },
    /// The service new work on `driver` uses unless another is chosen;
    /// an empty `service_id` is the agent's own.
    SetDefaultModelService {
        driver: String,
        service_id: String,
    },
    /// Reads a service's account balance now.
    RefreshServiceBalance {
        id: String,
    },
    /// Reads a service's coding-plan usage now.
    RefreshServiceUsage {
        id: String,
    },
    /// Marks a model favorite (shown first, on every client) or not.
    /// `service_id` is the model service it is offered on: empty or `native`
    /// for the agent's own, here and in the events below.
    SetModelFavorite {
        instance_id: String,
        service_id: String,
        model: String,
        favorite: bool,
    },
    /// Hides a model from the picker (it no longer shows unless searched
    /// for), or shows it again. Hiding a favorite also unmarks it.
    SetModelHidden {
        instance_id: String,
        service_id: String,
        model: String,
        hidden: bool,
    },
    /// Hides or shows the models of a section of the Models page: those its
    /// search finds, when there is one.
    SetModelGroupHidden {
        instance_id: String,
        service_id: String,
        hidden: bool,
    },
    /// Puts a model at place `to` (from 0) among its section's models on the
    /// Models page, hidden ones included.
    MoveModel {
        instance_id: String,
        service_id: String,
        model: String,
        to: u32,
    },
    /// The section's models in the provider's order again.
    ResetModelOrder {
        instance_id: String,
        service_id: String,
    },
    /// Puts a section at place `to` (from 0) among the sections.
    MoveModelGroup {
        instance_id: String,
        service_id: String,
        to: u32,
    },
    ResetModelGroupOrder,
    /// Puts a favorite at place `to` (from 0) among the favorites.
    MoveFavoriteModel {
        instance_id: String,
        service_id: String,
        model: String,
        to: u32,
    },
    /// The Models page's search.
    SetModelsSettingsQuery {
        query: String,
    },
    SelectEffort {
        value: String,
    },
    /// Sets one of the model's other options (`TraitView.id`): `true` or
    /// `false` for a switch, a choice's id for a list.
    SetModelOption {
        id: String,
        value: String,
    },
    /// `local` | `worktree` | `existing_worktree`
    SetWorkspaceMode {
        mode: String,
    },
    SetBaseBranch {
        branch: String,
    },
    /// Selects an existing worktree for a new thread.
    SetExistingWorktree {
        path: String,
        branch: Option<String>,
    },
    /// Opens a new thread composer targeting an existing worktree.
    NewThreadInWorktree {
        project_id: String,
        path: String,
        branch: Option<String>,
    },
    /// Moves an existing thread into a worktree (via `threads.moveWorkspace`).
    MoveThreadToWorktree {
        thread_id: String,
        path: String,
    },
    /// Switches a thread to the workspace suggested by weak signals.
    SwitchToDetectedWorkspace {
        thread_id: String,
        path: String,
    },
    /// Dismisses the workspace suggestion chip on a thread.
    DismissDetectedWorkspace {
        thread_id: String,
    },
    /// An image picked for the message: its bytes as the shell prepared them
    /// (`ComposerView::upload_policy`), sent to the server as they are.
    AddAttachment {
        name: String,
        mime_type: String,
        size_bytes: u64,
        #[serde(with = "serde_bytes")]
        #[facet(typegen::bytes)]
        bytes: Vec<u8>,
    },
    RemoveAttachment {
        id: String,
    },
    MoveMention {
        delta: i32,
    },
    /// Puts a `@` item into the draft: its `MentionItemView.id` (`file:<path>`
    /// or a mention token); empty for the highlighted one.
    PickMention {
        id: String,
    },
    /// Completes the draft to `/name ` from the command list.
    PickSlashCommand {
        name: String,
    },
    /// Replaces the `$word` being typed with `$name ` (a skill).
    PickSkill {
        name: String,
    },
    /// Inserts the visible provider prediction into an empty composer.
    AcceptPromptSuggestion,
    /// Hides the current provider prediction for its run in this app session.
    DismissPromptSuggestion,
    /// Puts one of the open thread's earlier messages in the composer (`delta`
    /// -1: an older one, 1: a newer one, back to the draft past the latest).
    RecallPrompt {
        delta: i32,
    },
    /// Puts the draft aside for later and empties the composer.
    StashDraft,
    /// Takes a stashed draft back into the composer (`index` in `stash`).
    RestoreStash {
        index: u32,
    },
    DropStash {
        index: u32,
    },
    /// Ends the turn under way even if the agent doesn't stop (after `Interrupt`).
    ForceStop,
    /// Closes the mention list (Escape) and keeps it closed for this `@`.
    DismissMention,
    /// Stops a task this thread's agent delegated: its child thread's turn.
    StopDelegate {
        thread_id: String,
    },
    /// Stops all active delegated child tasks of the open thread.
    StopAllDelegates,
    /// Loads the open thread's full lineage family (`getThreadFamily`).
    LoadThreadFamily,
    /// Loads read-only Antigravity child work (`getNativeChildWork`).
    LoadNativeChildWork,
    /// Quotes a subagent's result into the parent thread's composer draft.
    QuoteSubagentResult {
        title: String,
        text: String,
    },
    /// Sets where desktop clients open subagents and side chats (`panel` | `main`).
    SetSideThreadOpenTarget {
        target: String,
    },
    /// Answers a bubbled approval request from a child thread directly.
    RespondChildRequest {
        thread_id: String,
        request_id: String,
        decision: String,
    },
    Send,
    /// Sends the thread's last message of yours again (after a failed turn).
    Retry,
    /// Takes a message that hasn't gone yet (no connection) back into the
    /// composer; `id` is its `PendingSendView` id.
    CancelSend {
        id: String,
    },
    /// Shows a row's long output in full.
    ExpandItem {
        id: String,
    },
    /// Copies a file change's changed lines: the same text an opened row's
    /// "Copy Changed Lines" gives, worked out once from the thread's records.
    CopyChangedLines {
        item_id: String,
    },
    LoadEarlier,
    /// Puts a message's text in the composer to change and send again.
    EditMessage {
        text: String,
    },
    /// Adds `text` to the end of the draft (a quoted diff line), on its own paragraph.
    AppendToDraft {
        text: String,
    },
    /// Loads the open thread again (after it failed to load).
    ReloadThread,

    // Right panel
    TogglePanel,
    ShowPanel {
        tab: String,
    },
    /// Switches the Files tab between its Changes and All files views.
    SelectFilesMode {
        mode: crate::client::FilesMode,
    },
    SelectDiffSource {
        source: String,
    },
    /// Refreshes the active diff source without blanking the list.
    RefreshDiff,
    /// Expands or collapses one file card in the Changes view (loads lazily on expand).
    SetDiffFileExpanded {
        path: String,
        expanded: bool,
    },
    /// Expands or collapses every file card currently in the Changes view.
    SetAllDiffFilesExpanded {
        expanded: bool,
    },
    /// Retries loading a single file's diff in the Changes view.
    ReloadDiffFile {
        path: String,
    },
    /// Toggles ignoring whitespace in the Changes diff view.
    ToggleDiffIgnoreWhitespace,
    /// Filters visible files in the Changes diff view by path substring.
    SetDiffFilter {
        query: String,
    },
    /// Loads full before/after file contents to expand all context lines.
    ExpandDiffFileContext {
        path: String,
    },
    NewTerminal,
    ReopenTerminal,
    RenameTerminal {
        label: String,
    },
    SetTerminalSplit {
        mode: String,
    },
    ResizeTerminalSplit {
        percent: u32,
    },
    TerminalPaneResize {
        terminal_id: String,
        rows: u32,
        cols: u32,
    },
    OpenTerminalAttention {
        thread_id: String,
        terminal_id: String,
    },
    OpenTerminalOnEnvironment {
        environment_id: String,
        thread_id: String,
        terminal_id: String,
    },
    SetTerminalWatch {
        watching: bool,
    },
    SelectTerminal {
        terminal_id: String,
    },
    CloseTerminal {
        terminal_id: String,
    },
    /// `key` is `char` (with `text`) or a named key (`enter`, `up`, ...).
    TerminalKey {
        key: String,
        text: String,
        ctrl: bool,
        alt: bool,
    },
    TerminalPaste {
        text: String,
    },
    /// Clears the active terminal's screen and scrollback.
    ClearTerminal,
    TerminalResize {
        rows: u32,
        cols: u32,
    },
    /// Looks `lines` rows back into the active terminal's history
    /// (negative: towards the live screen).
    TerminalScroll {
        lines: i32,
    },
    // The selected server's Terminals workspace.
    OpenHostTerminals,
    CloseHostTerminals,
    WorkspaceSelect {
        terminal_id: String,
    },
    WorkspaceTakeControl {
        terminal_id: String,
    },
    WorkspaceWatch {
        terminal_id: String,
    },
    WorkspaceDetach {
        terminal_id: String,
    },
    WorkspaceNewTerminal,
    WorkspaceDraft {
        name: String,
        cwd: String,
    },
    WorkspaceStop {
        terminal_id: String,
    },
    WorkspaceRemove {
        terminal_id: String,
    },
    WorkspaceReopenFresh {
        terminal_id: String,
    },
    WorkspaceRename {
        terminal_id: String,
        label: String,
    },
    WorkspaceOpenThreadTerminal {
        thread_id: String,
        terminal_id: String,
    },
    /// `key` is `char` (with `text`) or a named key (`enter`, `up`, ...).
    WorkspaceKey {
        key: String,
        text: String,
        ctrl: bool,
        alt: bool,
    },
    WorkspacePaste {
        text: String,
    },
    WorkspaceScroll {
        lines: i32,
    },
    WorkspaceResize {
        terminal_id: String,
        rows: u32,
        cols: u32,
    },
    ToggleDirectory {
        path: String,
    },
    OpenFile {
        path: String,
    },
    /// Fetches the open preview's Git LFS object onto the server, then shows
    /// the file again.
    FetchLfsObject {
        path: String,
    },
    /// Writes an edited file back to the workspace (the open preview's
    /// text, changed), then shows it again.
    SaveFile {
        path: String,
        text: String,
        /// The text the edit started from: the server refuses the write when
        /// the file no longer reads so. `None` writes over whatever is there.
        base: Option<String>,
    },
    OpenArtifactFile {
        thread_id: String,
        path: String,
    },
    CloseArtifactFile,
    /// Opens an artifact (by its unified id) in the Artifacts panel/viewer.
    OpenArtifact {
        thread_id: String,
        artifact_id: String,
        version: Option<u32>,
        dark: bool,
    },
    /// Opens a workspace file artifact by relative or absolute path in the active thread.
    OpenArtifactWorkspacePath {
        thread_id: String,
        path: String,
        dark: bool,
    },
    /// Switches the active artifact to a specific 1-based version.
    SelectArtifactVersion {
        version: u32,
        dark: bool,
    },
    /// Switches the active artifact view between `preview` and `code`.
    SetArtifactViewMode {
        mode: String,
    },
    /// Closes the active artifact selection.
    CloseArtifact,
    /// Re-fetches signed preview URLs (React / Mermaid SVG / multi-file bundle) for the current theme.
    RefreshArtifactPreview {
        dark: bool,
    },
    /// Pre-fills the thread composer with context referencing the artifact (e.g. a runtime error or edit ask).
    AskAboutArtifact {
        artifact_id: String,
        prompt: String,
    },
    /// Loads the first page of the open thread's artifact metadata (`artifacts.gallery`).
    LoadArtifactGallery,
    /// Loads the next page of the gallery.
    LoadMoreArtifacts,
    /// Brings a row beyond the loaded window in (the history-around request),
    /// so jump-to-message from a gallery page has a message to go to.
    RevealItem {
        item_id: String,
    },
    SetFileQuery {
        query: String,
    },
    /// Re-fetches visible directories and clears file preview cache.
    RefreshFiles,
    /// Collapses all expanded directories in the Files tree.
    CollapseAllDirectories,
    /// Shows or hides git-ignored entries in the Files tree.
    SetShowIgnoredFiles {
        show: bool,
    },
    RefreshGit,
    /// Opens or closes one changed file's diff in the Git view.
    SetGitFileExpanded {
        path: String,
        expanded: bool,
    },
    /// Loads one changed file's diff again (after a failure or a refresh).
    ReloadGitFileDiff {
        path: String,
    },
    /// `commit` | `push` | `create_pr` | `commit_push` | `commit_push_pr`
    /// A commit takes its message from the workspace's draft.
    GitAction {
        action: String,
    },
    /// What the open workspace's next commit says. Ignored while a message is
    /// being written for it or a git action runs.
    SetCommitSubject {
        text: String,
    },
    SetCommitDescription {
        text: String,
    },
    /// Has the server's commit message model write both; asks first
    /// (`commit_confirming`) when there is text to lose.
    GenerateCommitMessage,
    ConfirmCommitGeneration {
        replace: bool,
    },
    GitPull,
    SwitchBranch {
        name: String,
    },
    /// A worktree of the workspace from `base`, on the new branch `branch`
    /// (empty: `base` itself, checked out there).
    CreateWorktree {
        base: String,
        branch: String,
    },
    /// Removes a worktree (`force`: even with changes in it).
    RemoveWorktree {
        path: String,
        force: bool,
    },
    /// Runs a project script (`ScriptView.id`) in a new terminal of the open thread.
    RunScript {
        id: String,
    },
    CreateBranch {
        name: String,
    },

    // Command palette
    OpenPalette,
    ClosePalette,
    SetPaletteQuery {
        query: String,
    },
    /// `commands`, `files` (go to file) or `content` (search the project).
    SetPaletteMode {
        mode: String,
    },
    MovePalette {
        delta: i32,
    },
    RunPaletteItem {
        id: String,
    },

    // Settings window
    /// `general` | `providers` | `models` | `keybindings` | `scheduled` | `archived` |
    /// `storage` | `diagnostics` | `access` | `projects`
    LoadSettings {
        section: String,
    },
    SetSettingBool {
        key: String,
        value: bool,
    },
    SetSettingText {
        key: String,
        value: String,
    },
    RefreshProviders,
    /// A provider's sign-in: started, finished with the redirect URL pasted
    /// from another device's browser, or given up. `method` is one of
    /// `ProviderView.sign_in_methods`, empty for the provider's only one.
    StartProviderSignIn {
        instance_id: String,
        method: String,
    },
    /// Opens the server terminal a sign-in goes on in, under control
    /// (`ProviderSignInView.terminal_id`), in the Terminals workspace.
    OpenProviderSignInTerminal {
        instance_id: String,
    },
    /// Signs the provider out, once the user agreed to `ProviderView.sign_out`.
    SignOutProvider {
        instance_id: String,
    },
    CompleteProviderSignIn {
        instance_id: String,
        callback_url: String,
    },
    CancelProviderSignIn {
        instance_id: String,
    },
    /// The provider's managed runtime: installed (or updated), the install
    /// under way stopped, or removed.
    InstallProvider {
        instance_id: String,
    },
    CancelProviderInstall {
        instance_id: String,
    },
    RemoveProviderInstall {
        instance_id: String,
    },
    /// A provider instance's settings saved (or a new instance added), or the instance removed.
    SaveProviderInstance {
        edit: Box<ProviderInstanceEdit>,
    },
    RemoveProviderInstance {
        instance_id: String,
    },
    /// A provider instance switched on or off. Off, the server leaves its
    /// CLI alone, runs no turn on it and imports none of its sessions.
    SetProviderEnabled {
        instance_id: String,
        enabled: bool,
    },
    /// Whether sessions made in the provider's terminal CLI are imported as
    /// threads (Claude Code, Codex and Pi).
    SetProviderSessionImport {
        instance_id: String,
        enabled: bool,
    },
    /// The threads the instance's import made: counted, so a removal can
    /// say what it takes, then removed. Threads work went on in here are
    /// kept unless `include_continued`.
    CountImportedSessions {
        instance_id: String,
    },
    RemoveImportedSessions {
        instance_id: String,
        include_continued: bool,
    },
    /// The count (or the last removal's notice) put away without removing.
    DismissImportedSessions {
        instance_id: String,
    },
    RunStorageCleanup,
    ReclaimDatabase,
    SetScheduledEnabled {
        id: String,
        enabled: bool,
    },
    RunScheduledNow {
        id: String,
    },
    DeleteScheduled {
        id: String,
    },
    /// Everything the Bots screen does.
    Bots {
        action: crate::bots::BotAction,
    },
    CreateScheduled {
        name: String,
        prompt: String,
        project_id: String,
        interval_minutes: u32,
    },
    /// Creates or changes a scheduled task with every setting it has.
    SaveScheduled {
        task: Box<ScheduledTaskEdit>,
    },
    /// Trusts the folder at `path`, which holds a fork's code: Claude loads
    /// its hooks, skills, MCP servers and `CLAUDE.md` from the next turn on.
    TrustFolder {
        path: String,
    },
    /// A webhook task's URL gets a new token (the old one stops working).
    RotateWebhookToken {
        id: String,
    },
    /// The deliveries a webhook task received, newest first.
    LoadWebhookDeliveries {
        id: String,
    },
    /// One delivery of a webhook task in full; an empty delivery closes it.
    LoadWebhookDelivery {
        id: String,
        delivery_id: String,
    },
    /// A scheduled task's last runs, newest first (`settings.scheduledRuns`);
    /// an empty id closes them.
    LoadScheduledRuns {
        id: String,
    },
    RemoveKeybinding {
        command: String,
        shortcut: String,
        condition: String,
    },

    // Remote access (the connected server's iroh side)
    LoadRemoteAccess,
    SetRemoteAccess {
        enabled: bool,
    },
    CreatePairingLink,
    RevokeClient {
        session_id: String,
    },

    // Pull requests and usage
    ConnectIssueTracker {
        token: Option<String>,
    },
    BindProjectIssueTracker {
        project_id: String,
        scope: Option<String>,
    },
    LoadIssues {
        project_id: String,
    },
    SetIssueFilter {
        filter: String,
    },
    LoadMoreIssues,
    SelectIssue {
        issue_id: String,
    },
    StartIssueThread {
        issue_id: String,
    },
    OpenIssuePicker {
        project_id: Option<String>,
        from_draft: bool,
    },
    SetIssuePickerQuery {
        query: String,
    },
    SearchIssuePicker,
    LoadMoreIssuePicker,
    SelectIssuePickerResult {
        issue_id: String,
    },
    ConfirmOutsideIssue,
    CloseIssuePicker,
    DetachIssue,
    SetAssignIssueToMe {
        assign: bool,
    },
    PreparePullRequest,
    GeneratePullRequestDraft,
    SetPullRequestSheetField {
        field: String,
        value: String,
    },
    TogglePullRequestFile {
        path: String,
    },
    CreatePullRequest,
    ClosePullRequestSheet,
    HandReviewCommentsToAgent,
    /// Starts or stops following a pull request (`until`: `"checks"` | `"merged"` | `""` to stop).
    WatchPullRequest {
        key: String,
        until: String,
    },
    /// Resolves a PR URL or `#number` and links it to the active thread.
    LinkPullRequest {
        reference: String,
    },
    /// Unlinks a pull request from the active thread.
    UnlinkPullRequest {
        key: String,
    },
    LoadPullRequests,
    FilterPullRequests {
        project_id: String,
        state: String,
        query: String,
        involvement: String,
        checks: String,
        review: String,
        draft: String,
    },
    CheckProjectIntegration {
        project_id: String,
    },
    LoadPullRequestFiles {
        key: String,
    },
    /// Open a pull request in-app (desktop: SidePanel `"pr"` tab; mobile: PR inspector).
    InspectPullRequest {
        key: String,
    },
    SearchIssues {
        query: String,
    },
    LoadOlderIssueComments,
    /// Opens the form for a new issue of the project browsed, for one of its
    /// `scopes` (empty: the first), and fetches that one's templates.
    NewIssue {
        scope: String,
    },
    /// Files it. `template` is the key of the one it started from, whose
    /// labels and assignees it takes; empty for a blank issue.
    CreateIssue {
        title: String,
        body: String,
        scope: String,
        template: String,
    },
    CommentOnIssue {
        issue_id: String,
        body: String,
    },
    /// Moves the open issue to one of its `issue_write.states`.
    SetIssueState {
        issue_id: String,
        state: String,
    },
    /// `merge` / `enable-auto-merge` (with `merge_method` `merge` | `squash` | `rebase`) |
    /// `update-branch` (with `merge_method` `merge` | `rebase`) | `disable-auto-merge` |
    /// `close` | `reopen` | `ready` | `draft` | `delete-branch` | `revert` | `approve-workflows`.
    PullRequestAction {
        key: String,
        action: String,
        merge_method: String,
    },
    /// `approve` | `request-changes` | `comment`, with a summary.
    ReviewPullRequest {
        key: String,
        verdict: String,
        body: String,
    },
    CommentOnPullRequest {
        key: String,
        body: String,
    },
    ReplyToPullRequestThread {
        key: String,
        thread_id: String,
        body: String,
    },
    SetPullRequestThreadResolved {
        key: String,
        thread_id: String,
        resolved: bool,
    },
    SetPullRequestFileViewed {
        key: String,
        path: String,
        viewed: bool,
    },
    GeneratePullRequestGuide {
        key: String,
    },
    /// Checks the pull request out in a worktree and starts a new thread there.
    StartPullRequestThread {
        key: String,
    },
    SelectPullRequest {
        key: String,
    },
    /// Starts an evidence-checked AI code review on the pull request (`full: true` skips incremental reuse).
    StartPrReview {
        key: String,
        full: bool,
    },
    CancelPrReview {
        run_id: String,
    },
    TogglePrFinding {
        run_id: String,
        finding_id: String,
        selected: bool,
    },
    SetAllPrFindingsSelected {
        run_id: String,
        selected: bool,
    },
    PublishPrReview {
        key: String,
        run_id: String,
    },
    /// Rebuilds the local SQLite codebase index for a project.
    ReindexProject {
        project_id: String,
    },
    /// Updates or creates a priority-ordered provider failover pool.
    SaveFailoverPool {
        pool_id: String,
        name: String,
        instance_ids: Vec<String>,
        same_driver_first: bool,
        allow_cross_provider: bool,
    },
    LoadUsage {
        days: u32,
    },
    /// Restricts the Usage page to one provider (`""` shows all).
    FilterUsageProvider {
        provider: String,
    },
    /// Loads the live account limits and balances (cached provider state plus
    /// model service reports) without forcing live probes.
    LoadLimits,
    /// Re-reads every provider's live subscription limits and service reports.
    RefreshLimits,
    /// The device's IANA time zone and current UTC offset in seconds, for
    /// local calendar boundaries on Usage.
    SetTimeZone {
        iana: String,
        utc_offset_secs: i32,
    },

    /// A split-view selection. Let the transcript lay out before refreshing an open Artifacts pane.
    SelectThreadForPresentation {
        thread_id: String,
    },
    ThreadTranscriptPresented {
        thread_id: String,
    },

    // Side chats
    /// Opens a side chat beside the open thread (`ThreadPageView.can_ask_side_chat`)
    /// to ask about `quote`: text selected in a reply (`item_id`), or with an
    /// empty quote the whole reply `item_id`. A `question` sends at once;
    /// otherwise its composer waits, focused (`SideChatView.focus_revision`).
    AskInSideChat {
        item_id: Option<String>,
        quote: String,
        question: Option<String>,
    },
    /// Opens one of the open thread's side chats (`ThreadPageView.side_chats`).
    OpenSideChat {
        thread_id: String,
    },
    /// Closes the side chat pane. One never asked anything is not kept.
    CloseSideChat,
    /// Deletes the open side chat (ask the user first).
    DeleteSideChat,
    SetSideChatDraft {
        text: String,
    },
    /// Drops the quote from a side chat not yet asked.
    ClearSideChatQuote,
    SendSideChat,
    /// Stops the side chat's turn.
    StopSideChat,
    /// `default` | `plan` (`SideChatView.interaction_modes`).
    SetSideChatInteractionMode {
        mode: String,
    },
    /// Puts a reference to the side chat into the thread's draft, for its agent to read.
    AddSideChatToChat,
    /// Loads earlier messages of a windowed side chat.
    LoadEarlierSideChat,

    /// Closes the panel if it is open.
    ClosePanel,

    #[serde(skip)]
    #[facet(skip)]
    TokenIssued {
        attempt: u64,
        environment_id: String,
        #[facet(opaque)]
        res: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    /// The server answered the upload of a picked image's bytes.
    #[serde(skip)]
    #[facet(skip)]
    AttachmentUploaded {
        local_id: String,
        attachment_id: String,
        #[facet(opaque)]
        res: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    TicketIssued {
        attempt: u64,
        #[facet(opaque)]
        res: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    /// The saved token, looked up after a pairing code was refused.
    #[serde(skip)]
    #[facet(skip)]
    FallbackTokenLoaded {
        attempt: u64,
        environment_id: String,
        value: Option<String>,
    },
    /// The server was told this device is leaving (or could not be).
    #[serde(skip)]
    #[facet(skip)]
    SignedOut {
        id: String,
    },
    /// The token of a server being forgotten that is not the connected one:
    /// `url` is where to end its sign-in (empty for a remote server).
    #[serde(skip)]
    #[facet(skip)]
    ForgetTokenLoaded {
        id: String,
        label: String,
        url: String,
        value: Option<String>,
    },
    /// A forgotten server answered (or did not) the request to end this device's sign-in.
    #[serde(skip)]
    #[facet(skip)]
    ForgottenSignedOut {
        label: String,
        #[facet(opaque)]
        res: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    /// Whether this install has signed in to its machine's server by itself before.
    #[serde(skip)]
    #[facet(skip)]
    LocalAutoLoaded {
        value: Option<String>,
    },
    /// The descriptor of the server on this machine, now or after a change.
    #[serde(skip)]
    #[facet(skip)]
    LocalServer {
        #[facet(opaque)]
        out: LocalOutput,
    },
    /// The request file for a sign-in to this machine's server was written (or could not be).
    #[serde(skip)]
    #[facet(skip)]
    LocalRequested {
        attempt: u64,
        #[facet(opaque)]
        out: LocalOutput,
    },
    /// This machine's server answered a sign-in without a code.
    #[serde(skip)]
    #[facet(skip)]
    LocalSignedIn {
        attempt: u64,
        #[facet(opaque)]
        res: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    RemoteAccessLoaded(#[facet(opaque)] crux_http::Result<crux_http::Response<Vec<u8>>>),
    #[serde(skip)]
    #[facet(skip)]
    PairingLinkCreated(#[facet(opaque)] crux_http::Result<crux_http::Response<Vec<u8>>>),
    #[serde(skip)]
    #[facet(skip)]
    ClientRevoked(#[facet(opaque)] crux_http::Result<crux_http::Response<Vec<u8>>>),
    #[serde(skip)]
    #[facet(skip)]
    Tunnel {
        tunnel_gen: u64,
        #[facet(opaque)]
        out: TunnelOutput,
    },
    #[serde(skip)]
    #[facet(skip)]
    EnvironmentsLoaded {
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    ActiveEnvironmentLoaded {
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    SidebarLayoutLoaded {
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    SideThreadOpenTargetLoaded {
        value: Option<String>,
    },
    /// Per-thread dismissed finished background task watermarks loaded from device store.
    #[serde(skip)]
    #[facet(skip)]
    DismissedTasksLoaded {
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    NotificationPrefsLoaded {
        value: Option<String>,
    },
    /// The saved terminal split preferences, read at launch.
    #[serde(skip)]
    #[facet(skip)]
    TerminalSplitsLoaded {
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    TokenLoaded {
        environment_id: String,
        value: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    DraftsLoaded {
        environment_id: String,
        value: Option<String>,
    },
    /// The offline copy of a server's thread list (and open thread).
    CacheLoaded {
        environment_id: String,
        value: Option<String>,
    },
    /// A cached thread projection loaded from disk (`cache:thread:<env>:<id>`).
    #[serde(skip)]
    #[facet(skip)]
    ThreadCacheLoaded {
        environment_id: String,
        thread_id: String,
        value: Option<String>,
    },
    /// Flushes drafts and offline shell/thread caches immediately (app terminate / background).
    FlushOfflineCache,
    #[serde(skip)]
    #[facet(skip)]
    Stored,
    #[serde(skip)]
    #[facet(skip)]
    PushRegistered(#[facet(opaque)] crux_http::Result<crux_http::Response<Vec<u8>>>),
    #[serde(skip)]
    #[facet(skip)]
    PushPrefsSynced(#[facet(opaque)] crux_http::Result<crux_http::Response<Vec<u8>>>),
    #[serde(skip)]
    #[facet(skip)]
    BackgroundActionTokenLoaded {
        action_id: String,
        environment_id: String,
        url: String,
        thread_id: String,
        request_id: Option<String>,
        question_id: Option<String>,
        kind: String,
        text: Option<String>,
        token: Option<String>,
    },
    #[serde(skip)]
    #[facet(skip)]
    BackgroundActionReplied {
        action_id: String,
        environment_id: String,
        thread_id: String,
        request_id: Option<String>,
        question_id: Option<String>,
        kind: String,
        text: Option<String>,
        #[facet(opaque)]
        response: crux_http::Result<crux_http::Response<Vec<u8>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    Socket {
        attempt: u64,
        #[facet(opaque)]
        event: SocketEvent,
    },
    #[serde(skip)]
    #[facet(skip)]
    Notified,
    /// The clipboard has the text the core asked it to hold.
    #[serde(skip)]
    #[facet(skip)]
    Copied,
}

#[effect(facet_typegen)]
#[derive(Debug)]
pub enum Effect {
    Render(RenderOperation),
    Http(HttpRequest),
    Socket(SocketOperation),
    Notify(NotifyOperation),
    Copy(CopyOperation),
    Tunnel(TunnelOperation),
    Store(StoreOperation),
    Local(LocalOperation),
}

#[derive(Default)]
pub struct DomovoiApp;

use crate::model::Ended;

impl App for DomovoiApp {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        // A socket frame says how far it reaches (`replies`); anything else
        // may change any part of the view.
        let frame = matches!(
            event,
            Event::Socket {
                event: SocketEvent::Message { .. },
                ..
            }
        );
        let command = crate::update::update(event, model);
        // The records held as the open thread are always the selected thread's own.
        debug_assert!(
            model
                .thread
                .as_ref()
                .is_none_or(|t| model.selected_thread.as_deref() == Some(t.record.id.as_str())),
            "open thread {:?} held under selection {:?}",
            model.thread.as_ref().map(|t| t.record.id.as_str()),
            model.selected_thread,
        );
        let ended = if frame {
            model.changes.end_frame()
        } else {
            model.changes.end_update()
        };
        match ended {
            Ended::Wide => {
                model.shown_ms = model.now_ms;
                model.page_ms = model.now_ms;
            }
            Ended::Thread => model.page_ms = model.now_ms,
            Ended::Narrow => {}
        }
        command
    }

    fn view(&self, model: &Model) -> ViewModel {
        crate::present::view(model)
    }
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` from Unix milliseconds (civil-from-days).
pub fn iso_from_millis(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        rem / 60_000 % 60,
        rem / 1000 % 60,
        rem % 1000
    )
}

/// Unix milliseconds from an RFC 3339 UTC timestamp (`...Z`); 0 if unparsable.
pub fn millis_from_iso(s: &str) -> i64 {
    let b = s.as_bytes();
    if b.len() < 19 {
        return 0;
    }
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d) = (n(0..4), n(5..7), n(8..10));
    let (hh, mm, ss) = (n(11..13), n(14..16), n(17..19));
    let ms = if b.get(19) == Some(&b'.') {
        n(20..23.min(s.len()))
    } else {
        0
    };
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400_000 + hh * 3_600_000 + mm * 60_000 + ss * 1000 + ms
}

/// How long until `iso`: `in 5m`, `in 3h`, `in 2d`, or `now` once it passed.
pub fn until_label(now_ms: i64, iso: &str) -> String {
    let t = millis_from_iso(iso);
    if t == 0 || now_ms == 0 {
        return String::new();
    }
    let secs = (t - now_ms) / 1000;
    match secs {
        ..60 => "now".into(),
        60..3600 => format!("in {}m", secs / 60),
        3600..86_400 => format!("in {}h", secs / 3600),
        _ => format!("in {}d", secs / 86_400),
    }
}

/// `now`, `5m`, `3h`, `2d`, `6w`.
pub fn age_label(now_ms: i64, iso: &str) -> String {
    let t = millis_from_iso(iso);
    if t == 0 || now_ms == 0 {
        return String::new();
    }
    let secs = ((now_ms - t) / 1000).max(0);
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        86_400..1_209_600 => format!("{}d", secs / 86_400),
        _ => format!("{}w", secs / 604_800),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip() {
        assert_eq!(iso_from_millis(1794583650705), "2026-11-13T15:27:30.705Z");
        assert_eq!(millis_from_iso("2026-11-13T15:27:30.705Z"), 1794583650705);
        assert_eq!(millis_from_iso("1970-01-01T00:00:00Z"), 0);
        let now = millis_from_iso("2026-11-13T12:00:00.000Z");
        assert_eq!(age_label(now, "2026-11-13T11:55:00.000Z"), "5m");
        assert_eq!(age_label(now, "2026-11-11T12:00:00.000Z"), "2d");
        assert_eq!(age_label(now, "garbage"), "");
    }
}
