//! Bots: persistent agents with a home, a memory and a list of work. What the
//! clients' Bots screen shows, and what it asks of the server.

#![expect(
    clippy::disallowed_types,
    reason = "bot replies are read into records here, one envelope per RPC"
)]

use crate::app::{iso_from_millis, millis_from_iso};
use crate::companion::CompanionLook;
use crate::model::Model;
use crate::replies::shell_status;
use crate::requests;
use crate::rpc::{BotData, Route};
use crate::update::{self, Cmd};
use crate::view::{BotMenuItemView, BotOriginView, ThreadBotView, ThreadPageView, ThreadRowView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    Bot, BotInbox, BotItem, BotItemStatus, BotList, BotLoops, BotMemory, BotMemoryRevision,
    BotPastThread, BotSuggestion, BotTemplate, MessageRole, NoticeCategory, RuntimeRequestKind,
    ScheduledTask, ScheduledTaskRunStatus, ShellStatus, ThreadShell, is_silence_reply,
};
use facet::Facet;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod form;
mod page;
use form::Form;
pub use page::view;
use page::welcome;

#[derive(Default)]
pub struct Bots {
    pub list: Vec<Bot>,
    pub templates: Vec<BotTemplate>,
    pub inbox: Vec<BotItem>,
    pub suggestions: Vec<BotSuggestion>,
    /// The bot whose page is open, and what was read of it.
    pub open: Option<String>,
    pub soul: String,
    pub soul_blocks: std::sync::Arc<Vec<crate::view::MarkdownBlock>>,
    pub memory: String,
    pub history: Vec<BotMemoryRevision>,
    pub items: Vec<BotItem>,
    pub loops: BotLoops,
    /// What ran beside its chat, and its earlier chats, latest first.
    pub past: Vec<BotPastThread>,
    pub past_query: String,
    pub editor: Option<Editor>,
    /// The open bot is the open chat's, for the panel beside it.
    pub follows_chat: bool,
    /// The questions already told of, by item; None before the first list.
    told: Option<rustc_hash::FxHashSet<(String, String)>>,
    /// The page asked for a chat: the reply selects its thread.
    pub opening_chat: bool,
    pub form: Option<Form>,
    /// The bot's chat whose model was picked in its composer.
    pub model_picked: Option<String>,
}

/// A bot's persona or memory being written.
pub struct Editor {
    pub bot: String,
    pub memory: bool,
    /// The file as it was when writing began.
    pub before: String,
    pub saving: bool,
    pub problem: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum BotAction {
    /// The Bots screen opened, or was refreshed.
    Show,
    Open {
        id: String,
    },
    Close,
    /// Opens the form (`BotsView.form`) for a bot, or for a new one with `id`
    /// empty. It closes when it was saved.
    OpenForm {
        id: String,
    },
    CloseForm,
    PickModel {
        option: crate::view::ModelOption,
    },
    /// An option of the form's model (`TraitView`): `true`/`false` for a switch.
    PickOption {
        option_id: String,
        value: String,
    },
    ShuffleLook,
    SetLook {
        look: CompanionLook,
    },
    /// Makes the bot, or changes it. `about` (what it should do) and
    /// `template_id` are a new one's; `project_id` empty links it to none.
    SaveForm {
        name: String,
        about: String,
        template_id: String,
        project_id: String,
        /// `approval-required` | `auto-accept-edits` | `full-access`.
        runtime_mode: String,
        may_use_plan: bool,
        /// It may start work only in the project it is linked to.
        own_project_only: bool,
        paused: bool,
    },
    /// Answers `ThreadBotView.model_question`: the model picked in a bot's
    /// chat is the bot's from now on, or that chat's only.
    KeepModel {
        id: String,
        always: bool,
    },
    Delete {
        id: String,
    },
    Chat {
        id: String,
    },
    /// An entry of `ThreadBotView.bot_menu` the core carries out: `pause`,
    /// `resume`, `mute`, `unmute`, `new_chat`, `side_chat`, or `delete` once
    /// the owner said yes.
    Menu {
        id: String,
        entry: String,
    },
    /// Has a new bot whose first message failed try again.
    Greet {
        id: String,
    },
    Rename {
        id: String,
        name: String,
    },
    /// Up or down among the bots.
    Move {
        id: String,
        up: bool,
    },
    /// Opens `BotsView.editor` on the open bot's persona, or its memory. It
    /// closes when it was saved.
    OpenEditor {
        memory: bool,
    },
    CloseEditor,
    SaveEditor {
        text: String,
    },
    /// Narrows `BotDetailView.past`.
    FindPast {
        query: String,
    },
    Forget {
        id: String,
        fact: String,
    },
    UndoMemory {
        id: String,
        revision: String,
    },
    Answer {
        item: String,
        text: String,
    },
    /// `status`: `done` | `canceled`.
    CloseItem {
        item: String,
        status: String,
    },
    Snooze {
        item: String,
        hours: u32,
    },
    MarkSeen {
        item: String,
    },
    StartSuggestion {
        id: String,
    },
    DismissSuggestion {
        id: String,
    },
    SetTidyUp {
        id: String,
        on: bool,
        /// `HH:MM`.
        at: String,
        /// With the bot's own model, not the one the server writes texts with.
        own_model: bool,
    },
    SetLookAround {
        id: String,
        on: bool,
        /// `every-4h` | `twice-daily` | `mornings`.
        every: String,
        weekdays_only: bool,
        focus: String,
        own_model: bool,
    },
    TidyNow {
        id: String,
    },
    LookNow {
        id: String,
    },
    UndoTidyUp {
        id: String,
    },
}

fn folder_changed(model: &mut Model) -> Cmd {
    if model.route == "bots" {
        update::refresh_context(model)
    } else {
        Command::done()
    }
}

fn ask(model: &mut Model, request: requests::Request, data: BotData) -> Cmd {
    update::call(model, request, Route::Bot(data))
}

/// Something that changes a bot: its page is read again once it is done.
fn change(model: &mut Model, request: requests::Request, what: &str) -> Cmd {
    ask(model, request, BotData::Changed(what.to_owned()))
}

/// What is read for the whole screen, and for the open bot.
fn refresh(model: &mut Model) -> Vec<Cmd> {
    let mut cmds = vec![
        ask(model, requests::bots_inbox(), BotData::Inbox),
        ask(model, requests::bots_suggestions(), BotData::Suggestions),
    ];
    if let Some(id) = model.pages.bots.open.clone() {
        cmds.extend([
            ask(
                model,
                requests::bots_get_soul(&id),
                BotData::Soul(id.clone()),
            ),
            ask(
                model,
                requests::bots_memory_read(&id),
                BotData::Memory(id.clone()),
            ),
            ask(
                model,
                requests::bots_memory_history(&id),
                BotData::History(id.clone()),
            ),
            ask(model, requests::bots_items(&id), BotData::Items(id.clone())),
            ask(model, requests::bots_loops(&id), BotData::Loops(id.clone())),
            ask(
                model,
                requests::bots_history(&id),
                BotData::Past(id.clone()),
            ),
        ]);
    }
    cmds
}

fn open(bots: &mut Bots, id: Option<String>) {
    bots.open = id;
    bots.soul.clear();
    bots.soul_blocks = Default::default();
    bots.memory.clear();
    bots.history.clear();
    bots.items.clear();
    bots.loops = BotLoops::default();
    bots.past.clear();
    bots.past_query.clear();
    bots.editor = None;
    bots.follows_chat = false;
}

/// The panel's Bot tab is shown: it is about the open chat's bot.
pub(crate) fn follow_chat(model: &mut Model) -> Cmd {
    let Some(id) = model
        .selected_thread
        .as_deref()
        .and_then(|thread| of_thread(model, thread))
        .map(|bot| bot.id.clone())
    else {
        return Command::done();
    };
    if model.pages.bots.open.as_deref() != Some(&id) {
        open(&mut model.pages.bots, Some(id));
    }
    model.pages.bots.follows_chat = true;
    Command::all(refresh(model))
}

/// On the Bots page the tools beside it are the open bot's.
pub(crate) fn page_folder(model: &Model) -> Option<String> {
    if model.route != "bots" {
        return None;
    }
    let open = model.pages.bots.open.as_deref()?;
    Some(find(model, open)?.home_path.clone())
}

pub fn act(model: &mut Model, action: BotAction) -> Cmd {
    let cmd = match action {
        BotAction::Show => {
            if model.pages.bots.follows_chat {
                open(&mut model.pages.bots, None);
            }
            let templates = ask(model, requests::bots_templates(), BotData::Templates);
            Command::all(refresh(model))
                .and(templates)
                .and(update::refresh_context(model))
        }
        BotAction::Open { id } => {
            open(&mut model.pages.bots, Some(id));
            Command::all(refresh(model)).and(folder_changed(model))
        }
        BotAction::Close => {
            open(&mut model.pages.bots, None);
            folder_changed(model)
        }
        BotAction::OpenForm { id } => {
            model.pages.bots.form = Form::open(model, &id);
            ask(model, requests::bots_templates(), BotData::Templates)
        }
        BotAction::CloseForm => {
            model.pages.bots.form = None;
            Command::done()
        }
        BotAction::PickModel { .. }
        | BotAction::PickOption { .. }
        | BotAction::ShuffleLook
        | BotAction::SetLook { .. } => {
            if matches!(action, BotAction::PickModel { .. }) {
                model.composer.model_query.clear();
            }
            if let Some(mut form) = model.pages.bots.form.take() {
                form.edit(model, action);
                model.pages.bots.form = Some(form);
            }
            Command::done()
        }
        BotAction::SaveForm {
            name,
            about,
            template_id,
            project_id,
            runtime_mode,
            may_use_plan,
            own_project_only,
            paused,
        } => {
            let sent = SentForm {
                name: name.trim(),
                about: about.trim(),
                template: &template_id,
                project: &project_id,
                runtime_mode: &runtime_mode,
                may_use_plan,
                own_project_only: own_project_only && !project_id.is_empty(),
                paused,
            };
            save_form(model, &sent)
        }
        BotAction::KeepModel { id, always } => {
            model.pages.bots.model_picked = None;
            let selection = find(model, &id)
                .and_then(|bot| chat_of(model, bot))
                .map(|chat| chat.model_selection.clone());
            match selection.filter(|_| always) {
                Some(selection) => {
                    change(model, requests::bots_set_model(&id, &selection), "Save bot")
                }
                None => Command::done(),
            }
        }
        BotAction::Delete { id } => {
            if model.pages.bots.open.as_deref() == Some(&id) {
                open(&mut model.pages.bots, None);
            }
            change(model, requests::bots_delete(&id), "Delete bot")
        }
        BotAction::Chat { id } => {
            model.pages.bots.opening_chat = true;
            ask(model, requests::bots_open_chat(&id, false), BotData::Chat)
        }
        BotAction::Menu { id, entry } => return menu_chosen(model, id, &entry),
        BotAction::Greet { id } => change(model, requests::bots_greet(&id), "Say hello"),
        BotAction::Rename { id, name } => match name.trim() {
            "" => Command::done(),
            name => change(model, requests::bots_rename(&id, name), "Rename bot"),
        },
        BotAction::Move { id, up } => moved(model, &id, up),
        BotAction::OpenEditor { memory } => {
            let bots = &mut model.pages.bots;
            let before = if memory { &bots.memory } else { &bots.soul };
            bots.editor = bots.open.clone().map(|bot| Editor {
                bot,
                memory,
                before: before.clone(),
                saving: false,
                problem: String::new(),
            });
            Command::done()
        }
        BotAction::CloseEditor => {
            model.pages.bots.editor = None;
            Command::done()
        }
        BotAction::SaveEditor { text } => {
            let Some(editor) = model.pages.bots.editor.as_mut().filter(|e| !e.saving) else {
                return Command::done();
            };
            editor.saving = true;
            editor.problem.clear();
            let request = if editor.memory {
                requests::bots_memory_edit(&editor.bot, &text, &editor.before)
            } else {
                requests::bots_set_soul(&editor.bot, &text, &editor.before)
            };
            ask(model, request, BotData::Written)
        }
        BotAction::FindPast { query } => {
            model.pages.bots.past_query = query;
            Command::done()
        }
        BotAction::Forget { id, fact } => {
            change(model, requests::bots_memory_forget(&id, &fact), "Forget")
        }
        BotAction::UndoMemory { id, revision } => {
            change(model, requests::bots_memory_undo(&id, &revision), "Undo")
        }
        BotAction::Answer { item, text } => {
            if text.trim().is_empty() {
                Command::done()
            } else {
                change(model, requests::bots_item_answer(&item, &text), "Answer")
            }
        }
        BotAction::CloseItem { item, status } => change(
            model,
            requests::bots_item_close(&item, &status),
            "Close item",
        ),
        BotAction::Snooze { item, hours } => {
            let until = model.shown_ms + i64::from(hours) * 3_600_000;
            change(model, requests::bots_item_snooze(&item, until), "Snooze")
        }
        BotAction::MarkSeen { item } => change(model, requests::bots_item_seen(&item), "Mark seen"),
        BotAction::StartSuggestion { id } => change(
            model,
            requests::bots_suggestion_start(&id),
            "Start suggestion",
        ),
        BotAction::DismissSuggestion { id } => {
            change(model, requests::bots_suggestion_dismiss(&id), "Dismiss")
        }
        BotAction::SetTidyUp {
            id,
            on,
            at,
            own_model,
        } => change(
            model,
            requests::bots_set_tidy_up(&id, on, &at, own_model),
            "Save tidy up",
        ),
        BotAction::SetLookAround {
            id,
            on,
            every,
            weekdays_only,
            focus,
            own_model,
        } => change(
            model,
            requests::bots_set_look_around(&id, on, &every, weekdays_only, &focus, own_model),
            "Save look around",
        ),
        BotAction::TidyNow { id } => change(model, requests::bots_tidy_now(&id), "Tidy up"),
        BotAction::LookNow { id } => change(model, requests::bots_look_now(&id), "Look around"),
        BotAction::UndoTidyUp { id } => change(model, requests::bots_undo_tidy_up(&id), "Undo"),
    };
    cmd.and(render())
}

struct SentForm<'a> {
    name: &'a str,
    about: &'a str,
    template: &'a str,
    project: &'a str,
    runtime_mode: &'a str,
    may_use_plan: bool,
    own_project_only: bool,
    paused: bool,
}

fn save_form(model: &mut Model, sent: &SentForm<'_>) -> Cmd {
    let Some(mut form) = model.pages.bots.form.take() else {
        return Command::done();
    };
    let chosen = form.chosen(model);
    let new = form.bot.is_none();
    let request = if form.saving {
        None
    } else if sent.name.is_empty() {
        form.problem = "Name the bot.".into();
        None
    } else if new && chosen.selection.is_none() {
        form.problem = "No agent is ready to run it.".into();
        None
    } else {
        form.problem.clear();
        form.saving = true;
        Some(requests::bots_save(requests::SavedBot {
            id: form.bot.as_deref(),
            name: sent.name,
            about: Some(sent.about).filter(|_| new),
            template: Some(sent.template).filter(|t| new && !t.is_empty()),
            project: Some(sent.project).filter(|p| !p.is_empty()),
            model_selection: chosen.selection.as_ref(),
            look: chosen.look.as_ref(),
            runtime_mode: sent.runtime_mode,
            may_use_plan: sent.may_use_plan,
            own_project_only: sent.own_project_only,
            paused: sent.paused,
        }))
    };
    model.pages.bots.form = Some(form);
    match request {
        Some(request) => ask(model, request, BotData::Saved { new }),
        None => Command::done(),
    }
}

/// The form could not be saved: it stays, and says why.
pub(crate) fn save_failed(model: &mut Model, why: String) {
    if let Some(form) = &mut model.pages.bots.form {
        form.saving = false;
        form.problem = why;
    } else {
        model.toast("error", format!("Save bot: {why}"));
    }
}

/// The editor's text was refused (the bot wrote the file meanwhile): it
/// stays, and says why.
pub(crate) fn write_failed(model: &mut Model, why: String) {
    if let Some(editor) = &mut model.pages.bots.editor {
        editor.saving = false;
        editor.problem = why;
    } else {
        model.toast("error", why);
    }
}

/// Puts a bot before or after its neighbour. Every bot is numbered where it
/// stands then: until one was moved they all have the same number.
fn moved(model: &mut Model, id: &str, up: bool) -> Cmd {
    let bots = &mut model.pages.bots.list;
    let Some(at) = bots.iter().position(|bot| bot.id == id) else {
        return Command::done();
    };
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    let Some(to) = to.filter(|to| *to < bots.len()) else {
        return Command::done();
    };
    bots.swap(at, to);
    let mut changed = vec![];
    for (place, bot) in (0i64..).zip(bots.iter_mut()) {
        if bot.sidebar_order != place {
            bot.sidebar_order = place;
            changed.push((bot.id.clone(), place));
        }
    }
    let sent = changed.into_iter().map(|(id, place)| {
        let request = requests::bots_set_order(&id, place);
        ask(model, request, BotData::Changed("Move bot".into()))
    });
    Command::all(sent.collect::<Vec<_>>())
}

/// The model of a thread was picked in its composer: a bot's chat asks
/// whether it is the bot's from now on.
pub(crate) fn model_picked(model: &mut Model, thread_id: &str) {
    let bots = &model.pages.bots.list;
    if bots.iter().any(|bot| is_chat(bot, thread_id)) {
        model.pages.bots.model_picked = Some(thread_id.to_owned());
    }
}

fn menu_chosen(model: &mut Model, id: String, entry: &str) -> Cmd {
    let chat = model
        .pages
        .bots
        .list
        .iter()
        .find(|bot| bot.id == id)
        .and_then(|bot| bot.home_thread_id.as_ref())
        .map(|thread| thread.as_str().to_owned());
    match (entry, chat) {
        ("pause" | "resume", _) => change(
            model,
            requests::bots_set_paused(&id, entry == "pause"),
            "Save bot",
        )
        .and(render()),
        ("mute" | "unmute", Some(thread_id)) => {
            let muted = entry == "mute";
            update::update(crate::Event::MuteThread { thread_id, muted }, model)
        }
        ("new_chat", _) => {
            model.pages.bots.opening_chat = true;
            ask(model, requests::bots_open_chat(&id, true), BotData::Chat).and(render())
        }
        ("side_chat", _) => update::update(
            crate::Event::AskInSideChat {
                item_id: None,
                quote: String::new(),
                question: None,
            },
            model,
        ),
        ("move_up" | "move_down", _) => {
            let up = entry == "move_up";
            act(model, BotAction::Move { id, up })
        }
        ("delete", _) => act(model, BotAction::Delete { id }),
        _ => Command::done(),
    }
}

/// The list the server streams, sent again whenever a bot or its work
/// changes: what waits on the owner is read with it, and the open page.
pub fn listed(model: &mut Model, sent: Value) -> Vec<Cmd> {
    match serde_json::from_value::<BotList>(sent) {
        Ok(list) => model.pages.bots.list = list.bots,
        Err(why) => {
            model.left_out("the bots", &why);
            return vec![];
        }
    }
    let bots = &mut model.pages.bots;
    if bots
        .open
        .as_ref()
        .is_some_and(|open| !bots.list.iter().any(|bot| &bot.id == open))
    {
        self::open(bots, None);
    }
    if bots.list.is_empty() {
        bots.inbox.clear();
        bots.suggestions.clear();
        return vec![];
    }
    refresh(model)
}

fn field<T: serde::de::DeserializeOwned>(
    model: &mut Model,
    mut sent: Value,
    name: &str,
) -> Option<T> {
    match serde_json::from_value(sent.get_mut(name).map(Value::take).unwrap_or(Value::Null)) {
        Ok(read) => Some(read),
        Err(why) => {
            model.left_out("a bot's page", &why);
            None
        }
    }
}

fn whole<T: serde::de::DeserializeOwned>(model: &mut Model, sent: Value) -> Option<T> {
    match serde_json::from_value(sent) {
        Ok(read) => Some(read),
        Err(why) => {
            model.left_out("a bot's page", &why);
            None
        }
    }
}

pub fn replied(model: &mut Model, data: BotData, sent: Value) -> Vec<Cmd> {
    let shown = |model: &Model, id: &str| model.pages.bots.open.as_deref() == Some(id);
    match data {
        BotData::Templates => {
            if let Some(templates) = field(model, sent, "templates") {
                model.pages.bots.templates = templates;
            }
        }
        BotData::Inbox => {
            if let Some(inbox) = whole::<BotInbox>(model, sent) {
                model.pages.bots.inbox = inbox.items;
                return tell_new_questions(model);
            }
        }
        BotData::Suggestions => {
            if let Some(suggestions) = field(model, sent, "suggestions") {
                model.pages.bots.suggestions = suggestions;
            }
        }
        BotData::Soul(id) if shown(model, &id) => {
            if let Some(content) = field::<String>(model, sent, "content")
                && content != model.pages.bots.soul
            {
                model.pages.bots.soul_blocks = crate::markdown::parse(&content).into();
                model.pages.bots.soul = content;
            }
        }
        BotData::Memory(id) if shown(model, &id) => {
            if let Some(memory) = whole::<BotMemory>(model, sent) {
                model.pages.bots.memory = memory.content;
            }
        }
        BotData::History(id) if shown(model, &id) => {
            if let Some(history) = field(model, sent, "revisions") {
                model.pages.bots.history = history;
            }
        }
        BotData::Items(id) if shown(model, &id) => {
            if let Some(items) = field(model, sent, "items") {
                model.pages.bots.items = items;
            }
        }
        BotData::Loops(id) if shown(model, &id) => {
            if let Some(loops) = whole(model, sent) {
                model.pages.bots.loops = loops;
            }
        }
        BotData::Past(id) if shown(model, &id) => {
            if let Some(threads) = field(model, sent, "threads") {
                model.pages.bots.past = threads;
            }
        }
        BotData::Written => {
            model.pages.bots.editor = None;
            return refresh(model);
        }
        BotData::Changed(_) => return refresh(model),
        BotData::Saved { new } => {
            model.pages.bots.form = None;
            if let Some(bot) = field::<Bot>(model, sent, "bot").filter(|_| new) {
                model.pages.bots.opening_chat = true;
                let chat = requests::bots_open_chat(&bot.id, false);
                return vec![ask(model, chat, BotData::Chat)];
            }
            return refresh(model);
        }
        BotData::Chat => {
            let wanted = std::mem::take(&mut model.pages.bots.opening_chat);
            if let Some(thread) = field::<String>(model, sent, "threadId")
                && wanted
            {
                return vec![update::select_thread(model, thread)];
            }
        }
        _ => {}
    }
    vec![]
}

/// A notification for each question asked since the last list, unless its
/// chat is being looked at. The first list is what was there already.
fn tell_new_questions(model: &mut Model) -> Vec<Cmd> {
    let asked = |item: &BotItem| (item.id.clone(), item.ask.clone());
    let now = model.pages.bots.inbox.iter().map(asked).collect();
    let Some(told) = model.pages.bots.told.replace(now) else {
        return vec![];
    };
    let watched = model.selected_thread.as_deref().filter(|_| model.focused);
    let new = model
        .pages
        .bots
        .inbox
        .iter()
        .filter(|item| item.status == BotItemStatus::NeedsYou && !told.contains(&asked(item)));
    new.filter_map(|item| {
        let bot = find(model, &item.bot_id)?;
        let chat = chat_of(model, bot).filter(|chat| watched != Some(chat.id.as_str()))?;
        let level = crate::replies::wanted(model, chat, NoticeCategory::Question)?;
        let notice = crate::notify::NotifyOperation {
            title: bot.name.clone(),
            body: format!("Needs you: {}", first_line(&item.ask)),
            thread_id: chat.id.as_str().to_owned(),
            environment_id: crate::replies::environment_id(model),
            request_id: None,
            level: level.as_apns_level().into(),
        };
        Some(Command::request_from_shell(notice).then_send(|_| crate::Event::Notified))
    })
    .collect()
}

pub(crate) fn find<'a>(model: &'a Model, id: &str) -> Option<&'a Bot> {
    model.pages.bots.list.iter().find(|bot| bot.id == id)
}

/// The agent as a line names it: "Claude · Opus 5.6".
fn agent_label(model: &Model, bot: &Bot) -> String {
    let (instance, slug) = (
        bot.model_selection.instance_id.as_str(),
        bot.model_selection.model.as_str(),
    );
    update::find_option(
        model,
        instance,
        slug,
        bot.model_selection.model_service.as_ref(),
    )
    .map_or_else(|| slug.to_owned(), |(_, option)| option.label)
}

fn model_question(model: &Model, bot: &Bot) -> String {
    let chat = chat_of(model, bot)
        .filter(|chat| model.pages.bots.model_picked.as_deref() == Some(chat.id.as_str()))
        .filter(|chat| {
            let (now, own) = (&chat.model_selection, &bot.model_selection);
            now.instance_id != own.instance_id
                || now.model != own.model
                || now.options != own.options
        });
    chat.map(|_| format!("Use this model for {} from now on?", bot.name))
        .unwrap_or_default()
}

fn name_of(model: &Model, bot: &str) -> String {
    model
        .pages
        .bots
        .list
        .iter()
        .find(|b| b.id == bot)
        .map(|b| b.name.clone())
        .unwrap_or_default()
}

/// What stands where a thread's project would: "Bot" for its chat, its name
/// for what ran beside it.
pub(crate) fn kind_label(bot: &Bot, thread_id: &str) -> String {
    if is_chat(bot, thread_id) {
        "Bot".into()
    } else {
        bot.name.clone()
    }
}

/// The bot a row's or a chat's id stands for: renaming one renames the bot.
pub(crate) fn named_by(model: &Model, thread_id: &str) -> Option<String> {
    let mut bots = model.pages.bots.list.iter();
    bots.find(|bot| is_chat(bot, thread_id) || thread_id.strip_prefix(UNOPENED) == Some(&bot.id))
        .map(|bot| bot.id.clone())
}

/// Whether `thread_id` is the bot's own chat, not a run beside it.
pub(crate) fn is_chat(bot: &Bot, thread_id: &str) -> bool {
    bot.home_thread_id
        .as_ref()
        .is_some_and(|chat| chat.as_str() == thread_id)
}

/// Work a bot or another agent handed over is not the bot, wherever it runs.
fn is_handed_over(thread: &ThreadShell) -> bool {
    thread
        .delegated_from
        .as_ref()
        .and_then(Option::as_ref)
        .is_some()
        || crate::sidebar::relation(thread) == "subagent"
}

/// The bots by the project that is their own workspace.
fn by_workspace(model: &Model) -> FxHashMap<&str, &Bot> {
    let bots = &model.pages.bots.list;
    if bots.is_empty() {
        return FxHashMap::default();
    }
    let owned = model.projects.iter().filter_map(|p| {
        let of = p.bot_id.as_deref()?;
        Some((p.id.as_str(), bots.iter().find(|bot| bot.id == of)?))
    });
    owned.collect()
}

/// Every thread that is a bot's, by its id: its chat, and what ran beside it.
pub(crate) fn by_thread(model: &Model) -> FxHashMap<&str, &Bot> {
    let workspaces = by_workspace(model);
    let mut threads: FxHashMap<&str, &Bot> = FxHashMap::default();
    if !workspaces.is_empty() {
        for thread in model.threads.iter().chain(&model.archived) {
            if let Some(bot) = workspaces.get(thread.project_id.as_str())
                && !is_handed_over(thread)
            {
                threads.insert(thread.id.as_str(), bot);
            }
        }
    }
    for bot in &model.pages.bots.list {
        if let Some(chat) = &bot.home_thread_id {
            threads.insert(chat.as_str(), bot);
        }
    }
    threads
}

/// The bot whose thread this is: its chat, a run of an automation, a
/// suggestion that was started or an earlier chat.
pub(crate) fn of_thread<'a>(model: &'a Model, thread_id: &str) -> Option<&'a Bot> {
    let bots = &model.pages.bots.list;
    if bots.is_empty() {
        return None;
    }
    if let Some(bot) = bots.iter().find(|bot| is_chat(bot, thread_id)) {
        return Some(bot);
    }
    let thread = model
        .thread_shell(thread_id)
        .or_else(|| model.archived.iter().find(|t| t.id.as_str() == thread_id))
        .filter(|thread| !is_handed_over(thread))?;
    let of = model
        .project(thread.project_id.as_str())?
        .bot_id
        .as_deref()?;
    bots.iter().find(|bot| bot.id == of)
}

/// A bot's threads beside its chat that are worth a row of their own now:
/// what works, asks or has news. The rest is in its panel.
pub(crate) fn beside<'a>(
    model: &'a Model,
    whose: &FxHashMap<&'a str, &'a Bot>,
    bot: &Bot,
) -> Vec<&'a ThreadShell> {
    let mut threads: Vec<&ThreadShell> = crate::sidebar::live_threads(model)
        .filter(|t| !is_chat(bot, t.id.as_str()))
        .filter(|t| whose.get(t.id.as_str()).is_some_and(|of| of.id == bot.id))
        .filter(|t| {
            matches!(
                shell_status(t),
                ShellStatus::Working | ShellStatus::Approval
            ) || crate::sidebar::is_unread(model, t)
                || model.selected_thread.as_deref() == Some(t.id.as_str())
        })
        .collect();
    threads.sort_by(|a, b| b.updated_at.as_str().cmp(a.updated_at.as_str()));
    threads.truncate(MAX_BESIDE);
    threads
}

const MAX_BESIDE: usize = 4;

/// A bot's chat, while it has one that is not put away.
pub(crate) fn chat_of<'a>(model: &'a Model, bot: &Bot) -> Option<&'a ThreadShell> {
    model
        .thread_shell(bot.home_thread_id.as_ref()?.as_str())
        .filter(|chat| crate::sidebar::is_live_thread(chat))
}

/// What a bot asked its owner on an item of its work.
fn asked<'a>(model: &'a Model, bot: &Bot) -> Option<&'a BotItem> {
    let bots = &model.pages.bots;
    bots.inbox
        .iter()
        .find(|item| item.bot_id == bot.id && item.status == BotItemStatus::NeedsYou)
}

pub(crate) fn waits_on_owner(model: &Model, bot: &Bot) -> bool {
    asked(model, bot).is_some()
        || chat_of(model, bot).is_some_and(|chat| shell_status(chat) == ShellStatus::Approval)
}

/// The bots that wait on their owner while their chat does not.
pub(crate) fn asking_beside_chat(model: &Model) -> u32 {
    let bots = model.pages.bots.list.iter().filter(|bot| {
        asked(model, bot).is_some()
            && chat_of(model, bot).is_none_or(|chat| shell_status(chat) != ShellStatus::Approval)
    });
    u32::try_from(bots.count()).unwrap_or(u32::MAX)
}

fn automations<'a>(model: &'a Model, bot: &'a Bot) -> impl Iterator<Item = &'a ScheduledTask> {
    let tasks = model.pages.scheduled.iter();
    tasks.filter(|task| task.bot_id.as_deref() == Some(bot.id.as_str()))
}

/// When its next automation runs: "Fri 12:00".
fn next_run(model: &Model, bot: &Bot) -> Option<String> {
    if bot.paused {
        return None;
    }
    automations(model, bot)
        .filter(|task| task.enabled)
        .filter_map(|task| Some(millis_from_iso(task.next_run_at.as_ref()?.as_str())))
        .filter(|at| *at > 0)
        .min()
        .map(|at| when_label(model.shown_ms, model.utc_offset_secs, at))
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A time as the owner's own calendar has it.
struct Civil {
    /// Days since 1970-01-01, a Thursday.
    day: i64,
    /// `2026-12-22T09:30:…`
    text: String,
}

impl Civil {
    fn at(ms: i64, utc_offset_secs: i32) -> Self {
        let local = ms + i64::from(utc_offset_secs) * 1000;
        Civil {
            day: local.div_euclid(86_400_000),
            text: iso_from_millis(local),
        }
    }

    fn weekday(&self) -> &'static str {
        WEEKDAYS[(self.day + 3).rem_euclid(7) as usize]
    }

    fn year(&self) -> &str {
        &self.text[..4]
    }

    /// "19 December".
    fn date(&self) -> String {
        let month: usize = self.text[5..7].parse().unwrap_or(1);
        format!(
            "{} {}",
            self.text[8..10].trim_start_matches('0'),
            MONTHS[(month - 1).min(11)]
        )
    }
}

/// "12:00", "tomorrow 12:00", "Fri 12:00" or "19 Dec 12:00".
fn when_label(now_ms: i64, utc_offset_secs: i32, at_ms: i64) -> String {
    let (now, at) = (
        Civil::at(now_ms, utc_offset_secs),
        Civil::at(at_ms, utc_offset_secs),
    );
    let time = &at.text[11..16];
    match at.day - now.day {
        0 => time.to_owned(),
        1 => format!("tomorrow {time}"),
        2..=6 => format!("{} {time}", &at.weekday()[..3]),
        _ => {
            let date = at.date();
            let (day, month) = date.split_once(' ').unwrap_or((&date, ""));
            format!("{day} {} {time}", month.get(..3).unwrap_or(month))
        }
    }
}

/// Which day a time is in, and how a divider names it.
pub(crate) fn day_of(now_ms: i64, utc_offset_secs: i32, at_ms: i64) -> (i64, String) {
    let (now, at) = (
        Civil::at(now_ms, utc_offset_secs),
        Civil::at(at_ms, utc_offset_secs),
    );
    let label = match now.day - at.day {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ if now.year() == at.year() => format!("{} {}", at.weekday(), at.date()),
        _ => format!("{} {}", at.date(), at.year()),
    };
    (at.day, label)
}

/// The start of a message as one plain line.
fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '>', '*', '-', ' ']))
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .replace("**", "")
        .replace('`', "");
    let mut short: String = line.chars().take(140).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// What a row says of a bot, and how: the first that is so.
fn live_line(model: &Model, bot: &Bot, chat: Option<&ThreadShell>) -> (String, &'static str) {
    let status = chat.map(shell_status);
    if let Some(item) = asked(model, bot) {
        let what = if item.ask.trim().is_empty() {
            &item.title
        } else {
            &item.ask
        };
        return (format!("Needs you: {}", first_line(what)), "needs_you");
    }
    if let Some(chat) = chat.filter(|_| status == Some(ShellStatus::Approval)) {
        let what = match chat
            .pending_runtime_request
            .as_ref()
            .map(|asked| &asked.kind)
        {
            Some(RuntimeRequestKind::UserInput) => "Has a question for you",
            _ => "Needs your approval",
        };
        return (what.into(), "needs_you");
    }
    if let Some(chat) = chat.filter(|_| status == Some(ShellStatus::Working)) {
        return (crate::sidebar::status_label(model, chat), "working");
    }
    if bot.paused {
        return ("Paused".into(), "paused");
    }
    let said = chat.and_then(|chat| chat.latest_visible_message.as_ref());
    let said_at = said.map_or(0, |m| millis_from_iso(m.updated_at.as_str()));
    let failed = automations(model, bot)
        .filter(|task| task.last_run_status == ScheduledTaskRunStatus::Failed)
        .filter(|task| {
            let ran = task.last_run_at.as_ref();
            ran.is_some_and(|at| millis_from_iso(at.as_str()) >= said_at)
        })
        .max_by_key(|task| task.last_run_at.as_ref().map(|at| at.as_str().to_owned()));
    if let Some(task) = failed {
        return (format!("{} failed", task.title), "failed");
    }
    if status == Some(ShellStatus::Failed) {
        return ("The last turn failed".into(), "failed");
    }
    match said {
        Some(m) if m.role == MessageRole::User => (format!("You: {}", first_line(&m.text)), ""),
        Some(m) if !is_silence_reply(&m.text) && !m.text.trim().is_empty() => {
            (first_line(&m.text), "")
        }
        _ => match next_run(model, bot) {
            Some(at) => (format!("Next run {at}"), ""),
            None => ("Say hello".into(), ""),
        },
    }
}

fn menu(model: &Model, bot: &Bot, chat: Option<&ThreadShell>) -> Vec<BotMenuItemView> {
    let mut entries = vec![
        ("settings", "Bot Settings"),
        ("rename", "Rename…"),
        ("automations", "Automations"),
        if bot.paused {
            ("resume", "Resume")
        } else {
            ("pause", "Pause")
        },
    ];
    if let Some(chat) = chat {
        entries.push(
            if crate::notification_prefs::is_muted(model, chat.id.as_str()) {
                ("unmute", "Unmute")
            } else {
                ("mute", "Mute")
            },
        );
        entries.push(("new_chat", "New Chat"));
    }
    let bots = &model.pages.bots.list;
    if bots.first().is_some_and(|first| first.id != bot.id) {
        entries.push(("move_up", "Move Up"));
    }
    if bots.last().is_some_and(|last| last.id != bot.id) {
        entries.push(("move_down", "Move Down"));
    }
    if chat.is_some() {
        entries.push(("copy_id", "Copy Thread ID"));
    }
    entries.push(("delete", "Delete Bot…"));
    entries
        .into_iter()
        .map(|(entry, label)| BotMenuItemView {
            entry: entry.into(),
            entry_label: label.into(),
        })
        .collect()
}

fn linked_project(model: &Model, bot: &Bot) -> String {
    let project = bot.project_id.as_ref();
    project
        .and_then(|p| model.project(p.as_str()))
        .map(|p| p.title.clone())
        .unwrap_or_default()
}

fn thread_view(model: &Model, bot: &Bot, chat: Option<&ThreadShell>) -> ThreadBotView {
    ThreadBotView {
        bot_id: bot.id.clone(),
        bot_name: bot.name.clone(),
        bot_look: look(bot),
        bot_paused: bot.paused,
        linked_project: linked_project(model, bot),
        bot_menu: menu(model, bot, chat),
        ..ThreadBotView::default()
    }
}

/// A thread's row as its bot's.
pub(crate) fn as_row(
    model: &Model,
    bot: &Bot,
    chat: Option<&ThreadShell>,
    mut row: ThreadRowView,
) -> ThreadRowView {
    if let Some(thread) = chat.filter(|t| !is_chat(bot, t.id.as_str())) {
        return as_row_beside(model, bot, thread, row);
    }
    let mut view = thread_view(model, bot, chat);
    let (line, tone) = live_line(model, bot, chat);
    if row.id.is_empty() {
        row.id = format!("{UNOPENED}{}", bot.id);
        row.status = "idle".into();
    }
    if tone == "needs_you" {
        row.status = "approval".into();
        if row.status_label.is_empty() {
            row.status_label = "Needs you".into();
        }
    }
    view.live_line = line;
    view.live_tone = tone.into();
    row.title.clone_from(&bot.name);
    of_no_project(&mut row);
    row.bot = Some(view);
    row
}

fn of_no_project(row: &mut ThreadRowView) {
    row.project_title = String::new();
    row.project_icon = Default::default();
    row.branch = None;
    row.in_worktree = false;
}

/// A thread beside the bot's chat: under its own title, with how it went.
fn as_row_beside(
    model: &Model,
    bot: &Bot,
    thread: &ThreadShell,
    mut row: ThreadRowView,
) -> ThreadRowView {
    let (line, tone) = match shell_status(thread) {
        ShellStatus::Approval => ("Needs your answer".into(), "needs_you"),
        ShellStatus::Working => (crate::sidebar::status_label(model, thread), "working"),
        ShellStatus::Failed => ("Failed".into(), "failed"),
        _ => match &thread.latest_visible_message {
            Some(m) if is_silence_reply(&m.text) => ("Nothing new".into(), ""),
            Some(m) if m.role != MessageRole::User => (first_line(&m.text), ""),
            _ => (String::new(), ""),
        },
    };
    of_no_project(&mut row);
    row.bot = Some(ThreadBotView {
        live_line: line,
        live_tone: tone.into(),
        ..beside_view(model, bot)
    });
    row
}

fn beside_view(model: &Model, bot: &Bot) -> ThreadBotView {
    let entries = [
        ("settings", "Bot Settings"),
        ("archive", "Archive"),
        ("copy_id", "Copy Thread ID"),
    ];
    ThreadBotView {
        beside_chat: true,
        bot_menu: entries
            .into_iter()
            .map(|(entry, label)| BotMenuItemView {
                entry: entry.into(),
                entry_label: label.into(),
            })
            .collect(),
        ..thread_view(model, bot, None)
    }
}

/// The bot a thread's work was handed over by.
pub(crate) fn origin(whose: &FxHashMap<&str, &Bot>, thread: &ThreadShell) -> Option<BotOriginView> {
    let from = thread.delegated_from.as_ref()?.as_ref()?;
    let bot = whose.get(from.thread_id.as_str())?;
    Some(BotOriginView {
        origin_bot_name: bot.name.clone(),
        origin_bot_look: look(bot),
        origin_thread_id: from.thread_id.as_str().to_owned(),
    })
}

/// What a row's id starts with while its bot has no chat.
pub(crate) const UNOPENED: &str = "bot:";

/// The open chat's bot, for its header.
pub(crate) fn page_view(model: &Model, bot: &Bot, page: &ThreadPageView) -> ThreadBotView {
    if !is_chat(bot, &page.id) {
        let mut view = beside_view(model, bot);
        let state = match page.status.as_str() {
            "approval" => "Needs you",
            "failed" => "Failed",
            _ if page.working => "Working",
            _ => "",
        };
        view.header_line = [bot.name.as_str(), state, &page.model_label]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        return view;
    }
    let mut view = thread_view(model, bot, model.thread_shell(&page.id));
    let state = match page.status.as_str() {
        "approval" => "Needs you",
        _ if page.working => "Working",
        _ if asked(model, bot).is_some() => "Needs you",
        _ if bot.paused => "Paused",
        "failed" => "Failed",
        _ => "Idle",
    };
    let next = next_run(model, bot).map(|at| format!("next run {at}"));
    view.model_question = model_question(model, bot);
    view.welcome = welcome(model, bot, page);
    view.header_line = [
        Some(state.to_owned()),
        next,
        Some(page.model_label.clone()).filter(|label| !label.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    if page.can_ask_side_chat {
        let at = view
            .bot_menu
            .iter()
            .position(|item| item.entry == "new_chat")
            .map_or(view.bot_menu.len(), |at| at + 1);
        view.bot_menu.insert(
            at,
            BotMenuItemView {
                entry: "side_chat".into(),
                entry_label: "Side Chat".into(),
            },
        );
    }
    let copy = |item: &BotMenuItemView| item.entry == "copy_id";
    if let Some(at) = view.bot_menu.iter().position(copy) {
        view.bot_menu.insert(
            at,
            BotMenuItemView {
                entry: "files".into(),
                entry_label: "Show Files".into(),
            },
        );
    }
    view
}

pub(crate) fn look(bot: &Bot) -> CompanionLook {
    match &bot.look {
        Some(look) => CompanionLook {
            body: look.body.clone(),
            eye_shape: look.eye_shape.clone(),
            pupil: look.pupil.clone(),
            pupil_size: look.pupil_size.clone(),
            antenna: look.antenna,
            ears: look.ears.clone(),
            eyebrows: look.eyebrows,
            energy: look.energy.clone(),
            blink: look.blink.clone(),
            follow: look.follow,
        },
        None => crate::companion::derive(&bot.id),
    }
}

#[cfg(test)]
mod tests;
