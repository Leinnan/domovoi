//! The Bots page: the bots and what waits on the owner, or one bot.

use domovoi_core::Event;
use domovoi_core::bots::BotAction;
use domovoi_core::companion::CompanionLook;
use domovoi_core::view::{
    BotDetailView, BotItemView, BotSuggestionView, BotTaskView, BotsView, ThreadBotView,
};
use raven::*;

use super::dialog::{Field, Prompt};
use super::project_icons::IconTile;
use super::schedule;
use super::ui::{Action, TextEdit};
use super::widgets::*;

pub struct BotsPane {
    pub root: Rid,
    back: Rid,
    scroll: Rid,
    list: Rid,
    last: Option<(BotsView, bool, bool)>,
}

fn act(action: BotAction) -> Action {
    Action::core(Event::Bots { action })
}

fn button_for(parent: Rid, text: &str, actions: &Actions, action: BotAction) -> Rid {
    chip(parent, text, actions, act(action))
}

/// The bot's picture at the start of a line.
fn picture(line: Rid, look: &CompanionLook, paused: bool, size: f32, dark: bool) {
    IconTile::sized(line, size).show_bot(look, paused, dark);
}

/// What a menu on a bot's chat offers (`ThreadBotView.bot_menu`).
pub fn menu(bot: &ThreadBotView, thread_id: &str) -> Vec<(String, Action)> {
    let id = || bot.bot_id.clone();
    let entries = bot.bot_menu.iter().map(|item| {
        let action = match item.entry.as_str() {
            "settings" | "automations" => Action::OpenBot(id()),
            "files" => Action::ShowPanel("files"),
            "copy_id" => Action::CopyText(thread_id.to_owned()),
            "archive" => Action::core(Event::ArchiveThread {
                thread_id: thread_id.to_owned(),
                archived: true,
            }),
            "delete" => delete(id(), &bot.bot_name),
            "rename" => Action::EditText {
                title: "Rename bot",
                initial: bot.bot_name.clone(),
                edit: TextEdit::Bot(id()),
            },
            entry => act(BotAction::Menu {
                id: id(),
                entry: entry.to_owned(),
            }),
        };
        (item.entry_label.clone(), action)
    });
    entries.collect()
}

fn delete(id: String, name: &str) -> Action {
    Action::Confirm {
        title: format!("Delete {name}?"),
        detail: "Its automations are disabled, its chat is archived and its home folder goes to the trash."
            .into(),
        event: Box::new(Event::Bots {
            action: BotAction::Delete { id },
        }),
    }
}

fn yes_no(label: &str, value: bool, yes: &str, no: &str) -> Field {
    Field::Choice {
        label: label.into(),
        options: vec![("yes".into(), yes.into()), ("no".into(), no.into())],
        value: if value { "yes" } else { "no" }.into(),
    }
}

fn answer(item: &BotItemView) -> Action {
    let id = item.item_id.clone();
    Action::Prompt(Box::new(
        Prompt::new(
            "Answer",
            "Send",
            vec![Field::lines("Answer", "")],
            move |answers| {
                (!answers[0].trim().is_empty()).then(|| Event::Bots {
                    action: BotAction::Answer {
                        item: id.clone(),
                        text: answers[0].clone(),
                    },
                })
            },
        )
        .detail(item.question.clone()),
    ))
}

fn item_card(page: Rid, item: &BotItemView, with_bot: bool, actions: &Actions) {
    let column = card_column(page, SPACE_XS);
    let new = if item.unseen { "● " } else { "" };
    add(
        column,
        label(
            &format!("{new}{} {}", item.number_label, item.item_title),
            13.0,
            true,
        ),
    );
    let about = joined(&[
        if with_bot { &item.bot_name } else { "" },
        &item.status_label,
        &item.stale_label,
    ]);
    let tone = if item.stale_label.is_empty() {
        "meta"
    } else {
        "plan"
    };
    note(column, &about, tone);
    if !item.item_note.is_empty() {
        note(column, &item.item_note, "muted");
    }
    if item.needs_answer && !item.question.is_empty() {
        add(column, label(&item.question, 13.0, false));
    }
    let buttons = wrap_row(column);
    if item.needs_answer {
        for option in &item.answer_options {
            button_for(
                buttons,
                option,
                actions,
                BotAction::Answer {
                    item: item.item_id.clone(),
                    text: option.clone(),
                },
            );
        }
        chip(buttons, "Answer…", actions, answer(item));
    }
    if !item.item_thread_id.is_empty() {
        chip(
            buttons,
            "Open thread",
            actions,
            thread(&item.item_thread_id),
        );
    }
    if item.unseen {
        button_for(
            buttons,
            "Mark seen",
            actions,
            BotAction::MarkSeen {
                item: item.item_id.clone(),
            },
        );
    }
    if !item.closed {
        for (text, status) in [("Done", "done"), ("Cancel item", "canceled")] {
            button_for(
                buttons,
                text,
                actions,
                BotAction::CloseItem {
                    item: item.item_id.clone(),
                    status: status.into(),
                },
            );
        }
        button_for(
            buttons,
            "Snooze a day",
            actions,
            BotAction::Snooze {
                item: item.item_id.clone(),
                hours: 24,
            },
        );
    }
}

/// The parts that say something, " · " between them.
fn joined(parts: &[&str]) -> String {
    let parts: Vec<_> = parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" · ")
}

/// A line of `joined` parts, when there is anything to say.
fn about(parent: Rid, parts: &[&str]) {
    let text = joined(parts);
    if !text.is_empty() {
        note(parent, &text, "meta");
    }
}

fn thread(id: &str) -> Action {
    Action::core(Event::SelectThread {
        thread_id: id.to_owned(),
    })
}

fn overview(page: Rid, view: &BotsView, dark: bool, actions: &Actions) {
    if view.rows.is_empty() {
        heading(page, "Meet your first bot");
        note(
            page,
            "A bot is an agent that stays: it has a chat, a memory and a folder of its own, works on a schedule, and asks you when it needs to.",
            "muted",
        );
    }
    let new = act(BotAction::OpenForm { id: String::new() });
    name(chip(row(page, 8.0), "New bot…", actions, new), "bot-new");
    if !view.inbox.is_empty() {
        heading(page, "Needs you");
        for item in &view.inbox {
            item_card(page, item, true, actions);
        }
    }
    for bot in &view.rows {
        let id = || bot.bot_id.clone();
        let column = card_column(page, SPACE_XS);
        let line = row(column, 8.0);
        picture(line, &bot.look, bot.paused, 26.0, dark);
        let open = title_button(
            line,
            &bot.bot_name,
            actions,
            act(BotAction::Open { id: id() }),
        );
        name(open, &format!("bot:{}", bot.bot_id));
        button_for(line, "Chat", actions, BotAction::Chat { id: id() });
        if !bot.row_line.is_empty() {
            let tone = match bot.row_tone.as_str() {
                "needs_you" => "plan",
                "failed" => "failed",
                _ => "meta",
            };
            note(column, &bot.row_line, tone);
        }
        let waiting = match bot.waiting_on_you {
            0 => String::new(),
            count => format!("{count} waiting on you"),
        };
        about(column, &[&bot.agent_label, &bot.project_name, &waiting]);
        if !bot.agent_problem.is_empty() {
            note(column, &bot.agent_problem, "failed");
        }
    }
}

/// Everything about one bot, in the order it matters.
fn detail(page: Rid, bot: &BotDetailView, panel: bool, dark: bool, actions: &Actions) {
    let id = || bot.bot_id.clone();
    let line = row(page, 8.0);
    picture(line, &bot.look, bot.paused, 32.0, dark);
    wide(line, &bot.bot_name, 17.0, "");
    let paused = if bot.paused { "Paused" } else { "" };
    let only = format!("Only in {}", bot.linked_project);
    let project = if bot.own_project_only && !bot.linked_project.is_empty() {
        &only
    } else {
        &bot.linked_project
    };
    about(page, &[&bot.agent_label, project, paused]);
    if !bot.agent_problem.is_empty() {
        note(page, &bot.agent_problem, "failed");
    }
    let buttons = wrap_row(page);
    if !panel {
        button_for(buttons, "Chat", actions, BotAction::Chat { id: id() });
    }
    name(
        chip(
            buttons,
            "Settings…",
            actions,
            act(BotAction::OpenForm { id: id() }),
        ),
        "bot-settings",
    );
    if !bot.bot_chat_id.is_empty() {
        let (text, entry) = if bot.bot_muted {
            ("Unmute", "unmute")
        } else {
            ("Mute", "mute")
        };
        let entry = entry.to_owned();
        button_for(buttons, text, actions, BotAction::Menu { id: id(), entry });
    }
    chip(buttons, "Delete…", actions, delete(id(), &bot.bot_name));

    let mut group = "";
    for item in &bot.work_items {
        if item.item_group != group {
            group = &item.item_group;
            heading(page, group);
        }
        item_card(page, item, false, actions);
    }
    if !bot.bot_suggestions.is_empty() {
        heading(page, "Suggestions");
        for suggestion in &bot.bot_suggestions {
            suggestion_card(page, suggestion, actions);
        }
    }

    heading(page, "Automations");
    for task in &bot.automations {
        automation(page, task, actions);
    }
    let mut task = schedule::new_task("");
    task.bot_id = id();
    task.runtime_mode.clone_from(&bot.permission_mode);
    task.results_to = "bot_chat".into();
    chip(
        row(page, 0.0),
        "New automation…",
        actions,
        Action::ScheduleDraft(Box::new(task)),
    );

    if !bot.bot_workers.is_empty() {
        heading(page, "Handed over");
        for worker in &bot.bot_workers {
            let line = row(page, 8.0);
            title_button(line, &worker.title, actions, thread(&worker.thread_id));
            word(line, &worker.progress, 11.5, "meta");
        }
    }

    heading(page, "Persona");
    if bot.soul_blocks.is_empty() {
        note(page, "Not written yet.", "muted");
    } else {
        markdown(card_column(page, SPACE_XS), &bot.soul_blocks, actions);
    }
    button_for(
        row(page, 0.0),
        "Edit persona…",
        actions,
        BotAction::OpenEditor { memory: false },
    );
    memory(page, bot, actions);
    loops(page, bot, actions);
    past(page, bot, actions);
    note(page, &bot.home_path, "meta");
}

fn suggestion_card(page: Rid, suggestion: &BotSuggestionView, actions: &Actions) {
    let id = || suggestion.suggestion_id.clone();
    let column = card_column(page, SPACE_XS);
    add(column, label(&suggestion.suggestion_title, 13.0, true));
    note(column, &suggestion.why, "muted");
    note(column, &suggestion.suggested_ask, "meta");
    let buttons = wrap_row(column);
    button_for(
        buttons,
        "Start",
        actions,
        BotAction::StartSuggestion { id: id() },
    );
    button_for(
        buttons,
        "Dismiss",
        actions,
        BotAction::DismissSuggestion { id: id() },
    );
}

fn automation(page: Rid, task: &BotTaskView, actions: &Actions) {
    let id = || task.task_id.clone();
    let column = card_column(page, SPACE_XS);
    add(column, label(&task.task_title, 13.0, true));
    about(column, &[&task.task_schedule, &task.task_next]);
    let last = if task.task_state.is_empty() {
        &task.task_last
    } else {
        &task.task_state
    };
    if !last.is_empty() {
        note(
            column,
            last,
            if task.task_failed { "failed" } else { "meta" },
        );
    }
    let buttons = wrap_row(column);
    let (text, turn_on) = if task.task_enabled {
        ("Pause", false)
    } else {
        ("Turn on", true)
    };
    let set = Event::SetScheduledEnabled {
        id: id(),
        enabled: turn_on,
    };
    chip(buttons, text, actions, Action::core(set));
    chip(
        buttons,
        "Run now",
        actions,
        Action::core(Event::RunScheduledNow { id: id() }),
    );
    chip(buttons, "Edit…", actions, Action::EditSchedule(id()));
}

fn memory(page: Rid, bot: &BotDetailView, actions: &Actions) {
    heading(page, "Memory");
    if bot.memory_facts.is_empty() {
        note(page, "Nothing remembered yet.", "muted");
    }
    for fact in &bot.memory_facts {
        let line = row(page, 8.0);
        wide(line, fact.strip_prefix("- ").unwrap_or(fact), 12.5, "");
        let forget = BotAction::Forget {
            id: bot.bot_id.clone(),
            fact: fact.clone(),
        };
        button_for(line, "Forget", actions, forget);
    }
    button_for(
        row(page, 0.0),
        "Edit memory…",
        actions,
        BotAction::OpenEditor { memory: true },
    );
    for revision in &bot.revisions {
        let line = row(page, 8.0);
        let summary = wide(line, &revision.revision_summary, 12.0, "meta");
        unsafe { Rwidget_set_tooltip(summary, string(&revision.diff).as_ptr()) };
        let undo = BotAction::UndoMemory {
            id: bot.bot_id.clone(),
            revision: revision.revision_id.clone(),
        };
        button_for(line, "Undo", actions, undo);
    }
}

fn past(page: Rid, bot: &BotDetailView, actions: &Actions) {
    if bot.past.is_empty() && bot.past_query.is_empty() {
        return;
    }
    heading(page, "Past");
    let search = add(
        page,
        input("Search past runs and chats, then Enter", &bot.past_query),
    );
    name(search, "bot-past");
    on_commit_value(search, actions, |query| act(BotAction::FindPast { query }));
    for run in &bot.past {
        let line = row(page, 8.0);
        let open = title_button(line, &run.past_title, actions, thread(&run.past_thread_id));
        unsafe { Rwidget_set_tooltip(open, string(&run.past_said).as_ptr()) };
        word(
            line,
            &joined(&[&run.past_state, &run.past_age]),
            11.5,
            "meta",
        );
    }
}

/// What it does in the background, each with its settings and its last run.
fn loops(page: Rid, bot: &BotDetailView, actions: &Actions) {
    let id = || bot.bot_id.clone();
    heading(page, "Look for work");
    let every = [
        ("mornings", "Mornings"),
        ("twice-daily", "Twice a day"),
        ("every-4h", "Every 4 hours"),
    ];
    let often = every
        .iter()
        .find(|(value, _)| *value == bot.look_every)
        .map_or("Mornings", |(_, text)| text);
    let days = if bot.look_weekdays_only {
        "weekdays"
    } else {
        ""
    };
    if bot.look_on {
        about(page, &[often, days, &bot.look_next, &bot.look_status]);
    } else {
        about(
            page,
            &[
                "Off. It only reads, and starts nothing until you say so.",
                &bot.look_status,
            ],
        );
    }
    let buttons = wrap_row(page);
    let look_id = id();
    let fields = vec![
        yes_no("Look for work to suggest", bot.look_on, "On", "Off"),
        Field::Choice {
            label: "How often".into(),
            options: every
                .iter()
                .map(|(value, text)| ((*value).into(), (*text).into()))
                .collect(),
            value: bot.look_every.clone(),
        },
        yes_no("Days", bot.look_weekdays_only, "Weekdays only", "Every day"),
        Field::lines("Look for", &bot.look_focus),
        yes_no("Model", bot.look_own_model, "Its own", "A small one"),
    ];
    let set_up = Prompt::new("Look for work", "Save", fields, move |answers| {
        Some(Event::Bots {
            action: BotAction::SetLookAround {
                id: look_id.clone(),
                on: answers[0] == "yes",
                every: answers[1].clone(),
                weekdays_only: answers[2] == "yes",
                focus: answers[3].clone(),
                own_model: answers[4] == "yes",
            },
        })
    });
    chip(
        buttons,
        "Set up…",
        actions,
        Action::Prompt(Box::new(set_up)),
    );
    button_for(
        buttons,
        "Look now",
        actions,
        BotAction::LookNow { id: id() },
    );

    heading(page, "Tidy memory");
    if bot.tidy_on {
        let at = format!("Every night at {}", bot.tidy_at);
        about(page, &[&at, &bot.tidy_next, &bot.tidy_status]);
    } else {
        about(page, &["Off", &bot.tidy_status]);
    }
    let buttons = wrap_row(page);
    let tidy_id = id();
    let fields = vec![
        yes_no("Every night", bot.tidy_on, "On", "Off"),
        Field::text("At (HH:MM)", &bot.tidy_at),
        yes_no("Model", bot.tidy_own_model, "Its own", "A small one"),
    ];
    let set_up = Prompt::new("Tidy memory", "Save", fields, move |answers| {
        Some(Event::Bots {
            action: BotAction::SetTidyUp {
                id: tidy_id.clone(),
                on: answers[0] == "yes",
                at: answers[1].clone(),
                own_model: answers[2] == "yes",
            },
        })
    });
    chip(
        buttons,
        "Set up…",
        actions,
        Action::Prompt(Box::new(set_up)),
    );
    button_for(
        buttons,
        "Tidy now",
        actions,
        BotAction::TidyNow { id: id() },
    );
    if bot.tidy_can_undo {
        button_for(
            buttons,
            "Undo the last tidy",
            actions,
            BotAction::UndoTidyUp { id: id() },
        );
    }
}

impl BotsPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "bots-pane");
        let header = row(root, 8.0);
        let back = name(
            chip(header, "All bots", actions, act(BotAction::Close)),
            "bot-back",
        );
        visible(back, false);
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let list = add(scroll, panel(R_WIDGET_VBOX, 6.0));
        visible(root, false);
        Self {
            root,
            back,
            scroll,
            list,
            last: None,
        }
    }

    /// `panel`: beside a bot's chat, about that bot.
    pub fn update(&mut self, view: &BotsView, panel: bool, dark: bool, actions: &Actions) {
        let next = (view.clone(), panel, dark);
        if self.last.as_ref() == Some(&next) {
            return;
        }
        let opened = |view: &BotsView| view.detail.as_ref().map(|bot| bot.bot_id.clone());
        if self.last.as_ref().and_then(|(last, ..)| opened(last)) != opened(view) {
            unsafe { Rscroll_box_set_offset(self.scroll, 0.0, 0.0) };
        }
        visible(self.back, view.detail.is_some() && !panel);
        redraw(self.list, self.scroll, || match &view.detail {
            Some(bot) => detail(self.list, bot, panel, dark, actions),
            None if panel => {}
            None => overview(self.list, view, dark, actions),
        });
        self.last = Some(next);
    }
}
