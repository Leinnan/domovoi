//! Bots: persistent agents with a home folder of their own (identity, persona,
//! memory and skills on disk) and a home chat. `bots.*` RPCs carry these.

use super::macros::string_enum;
use super::{InteractionMode, ModelSelection, ProjectId, RuntimeMode, ThreadId, Timestamp};
use serde::{Deserialize, Serialize};

/// What the id of the message that begins a bot's first conversation starts
/// with, and of one that ends a wait. No person wrote them.
pub const BOT_FIRST_MESSAGE: &str = "message:bot-first:";
pub const BOT_WAIT_MESSAGE: &str = "message:bot-wait:";
/// What the id of the notice of a tidied memory starts with; the change to
/// undo follows.
pub const BOT_TIDIED_ITEM: &str = "turn-item:bot-tidied:";

/// A bot's mascot: the same look schema as an environment's companion.
/// Clients derive one from the bot's id when it has none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotLook {
    pub body: String,
    pub eye_shape: String,
    pub pupil: String,
    pub pupil_size: String,
    pub antenna: bool,
    pub ears: String,
    pub eyebrows: bool,
    pub energy: String,
    pub blink: String,
    pub follow: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bot {
    pub id: String,
    /// The name of its home folder.
    pub slug: String,
    pub name: String,
    /// The project it is linked to: context for it, and where it hands work
    /// unless told otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    /// Its chat, once opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_thread_id: Option<ThreadId>,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<BotLook>,
    pub paused: bool,
    /// A person let its background work use their claude.ai plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may_use_plan: Option<bool>,
    /// Its first conversation is not over: it greets its owner, who answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_run: Option<bool>,
    /// It may start work only in the project it is linked to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_project_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    pub sidebar_order: i64,
    /// Its home folder on the server's machine.
    pub home_path: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotList {
    pub bots: Vec<Bot>,
}

/// A starter persona a new bot can be made from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotTemplate {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub soul: String,
    /// What it is listed under.
    #[serde(default)]
    pub category: String,
    /// What a report of it looks like.
    #[serde(default)]
    pub sample: String,
    /// What it asks for first.
    #[serde(default)]
    pub opening: String,
    /// What it can't work without; empty when nothing.
    #[serde(default)]
    pub needs: String,
    /// What comes with it, turned off, as people read it: "Weekdays at 9:00".
    #[serde(default)]
    pub automation: String,
}

/// A thread in a bot's own workspace: a run of an automation, a suggestion
/// that was started, or an earlier chat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotPastThread {
    pub thread_id: ThreadId,
    pub title: String,
    /// It was the bot's main chat.
    pub chat: bool,
    /// `working`, `failed`, `stopped`, `result_available` or `idle`.
    pub status: String,
    /// The start of the last thing it said.
    pub said: String,
    pub archived: bool,
    pub updated_at: Timestamp,
}

/// Something a bot waits for, and is woken by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotWait {
    pub id: String,
    pub bot_id: String,
    pub thread_id: ThreadId,
    /// `time`, `thread` or `pull_request`.
    pub kind: String,
    /// An ISO time, a thread's id, or `owner/repository#12`.
    pub target: String,
    pub note: String,
    pub created_at: Timestamp,
}

/// `MEMORY.md` as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotMemory {
    pub content: String,
    /// Lines past what an agent is given.
    pub lines_over: u64,
}

/// One change to a bot's memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotMemoryRevision {
    pub id: String,
    /// `owner`, `bot`, or `restore_guard` (the server put lines back).
    pub actor: String,
    pub summary: String,
    /// The change as a unified diff.
    pub diff: String,
    pub created_at: Timestamp,
}

string_enum! {
    /// Where a piece of a bot's work stands.
    BotItemStatus {
        Planned = "planned",
        Working = "working",
        /// On something outside: a build, a review, a date.
        Waiting = "waiting",
        /// On the owner's answer.
        NeedsYou = "needs_you",
        Done = "done",
        Canceled = "canceled",
    }
}

/// A piece of work a bot keeps track of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotItem {
    pub id: String,
    /// What it is called by: `#12`.
    pub number: u64,
    pub bot_id: String,
    pub thread_id: Option<ThreadId>,
    pub title: String,
    pub description: String,
    pub done_means: String,
    pub status: BotItemStatus,
    /// The question, while it needs the owner.
    pub ask: String,
    /// Answers the owner can pick from.
    pub options: Vec<String>,
    /// What a waiting one waits for, or why a closed one closed.
    pub note: String,
    pub snoozed_until: Option<Timestamp>,
    /// Something happened since the owner last looked.
    pub unseen: bool,
    pub last_activity_at: Timestamp,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotItemEvent {
    pub id: u64,
    /// `made`, `status`, `commented`, `linked`, `snoozed`, `edited`.
    pub kind: String,
    /// `owner` or `bot`.
    pub actor: String,
    pub text: String,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotItemLink {
    /// `thread`, `pr`, `url`, `file` or `task`.
    pub kind: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotItemDetail {
    pub item: BotItem,
    pub events: Vec<BotItemEvent>,
    pub links: Vec<BotItemLink>,
}

/// What waits for the owner across every bot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotInbox {
    /// Items that need an answer, not snoozed, latest first.
    pub items: Vec<BotItem>,
    pub open_suggestions: u64,
}

/// Work a bot proposes and the owner may start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSuggestion {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub why: String,
    /// What the agent is asked if it is started.
    pub ask: String,
    pub link: Option<String>,
    /// `open`, `started` or `dismissed`.
    pub status: String,
    pub started_thread_id: Option<ThreadId>,
    pub created_at: Timestamp,
}

/// How one of a bot's background loops last went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotLoopState {
    pub last_run_at: Option<Timestamp>,
    pub last_ok_at: Option<Timestamp>,
    pub last_error: Option<String>,
    pub failures: u64,
    pub last_summary: Option<String>,
    /// The memory change its last run made, to undo.
    pub revision: Option<String>,
    /// When it runs next, while it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_at: Option<Timestamp>,
}

/// The nightly curation of a bot's memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotTidyUp {
    pub on: bool,
    /// `HH:MM`.
    pub at: String,
    pub time_zone: Option<String>,
    /// With the bot's own model, not the one the server writes texts with.
    pub own_model: bool,
}

impl Default for BotTidyUp {
    fn default() -> Self {
        BotTidyUp {
            on: false,
            at: "03:00".into(),
            time_zone: None,
            own_model: false,
        }
    }
}

/// A bot's proactive read-only look for work to suggest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotLookAround {
    pub on: bool,
    /// `every-4h`, `twice-daily` or `mornings`.
    pub every: String,
    pub weekdays_only: bool,
    pub focus: String,
    pub own_model: bool,
}

impl Default for BotLookAround {
    fn default() -> Self {
        BotLookAround {
            on: false,
            every: "mornings".into(),
            weekdays_only: true,
            focus: String::new(),
            own_model: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotLoops {
    pub tidy_up: BotTidyUp,
    pub tidy_up_state: BotLoopState,
    pub look_around: BotLookAround,
    pub look_around_state: BotLoopState,
}
