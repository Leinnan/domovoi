//! What stands over a bot's chat: a question about its model, what a new bot
//! can't start without, and who handed a thread over.

use domovoi_core::Event;
use domovoi_core::bots::BotAction;
use domovoi_core::view::{BotWelcomeView, ThreadPageView};
use raven::*;

use super::project_icons::IconTile;
use super::ui::Action;
use super::widgets::*;
use super::workspace::Pane;

/// How far a new bot is, a line for each step.
pub fn progress(welcome: &BotWelcomeView) -> String {
    let steps = welcome.welcome_steps.iter().map(|step| {
        let mark = match step.step_state.as_str() {
            "done" => "✓",
            "failed" => "✗",
            "now" => "…",
            _ => "·",
        };
        format!("{mark} {}", step.step_label)
    });
    std::iter::once(welcome.welcome_detail.clone())
        .chain(steps)
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct BotNote {
    root: Rid,
    row: Rid,
    shown: Option<(String, Vec<(&'static str, Action)>)>,
}

impl BotNote {
    pub fn new(parent: Rid) -> Self {
        let root = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(root, "notice");
        name(root, "bot-note");
        unsafe {
            Rborder_set_padding(root, 12.0, 8.0, 12.0, 8.0);
            Rslot_set_padding(root, CHAT_GUTTER, 6.0, CHAT_GUTTER, 0.0);
        }
        outline_from_theme(root, 1.0);
        let row = add(root, panel(R_WIDGET_HBOX, 8.0));
        visible(root, false);
        Self {
            root,
            row,
            shown: None,
        }
    }

    pub fn update(&mut self, page: Option<&ThreadPageView>, dark: bool, actions: &Actions) {
        let next = page.and_then(note_of);
        let text = |shown: &Option<(String, Vec<(&'static str, Action)>)>| {
            shown
                .as_ref()
                .map(|(text, buttons)| (text.clone(), buttons.len()))
        };
        if text(&self.shown) == text(&next) {
            return;
        }
        unsafe { Rwidget_clear_children(self.row) };
        if let Some((text, buttons)) = &next {
            if let Some(from) = page.and_then(|page| page.from_bot.as_ref()) {
                IconTile::sized(self.row, 20.0).show_bot(&from.origin_bot_look, false, dark);
            }
            let message = fill(self.row, label(text, 12.5, false));
            class(message, "notice-text");
            unsafe {
                Rlabel_set_wrap(message, 1);
                Rslot_set_valign(message, R_VALIGN_CENTER);
            }
            for (text, action) in buttons {
                let button = chip(self.row, text, actions, action.clone());
                unsafe { Rslot_set_valign(button, R_VALIGN_CENTER) };
            }
        }
        visible(self.root, next.is_some());
        self.shown = next;
    }
}

fn note_of(page: &ThreadPageView) -> Option<(String, Vec<(&'static str, Action)>)> {
    let act = |action| Action::core(Event::Bots { action });
    if let Some(from) = &page.from_bot {
        let open = Action::core(Event::SelectThread {
            thread_id: from.origin_thread_id.clone(),
        });
        return Some((
            format!("From {}", from.origin_bot_name),
            vec![("Open its chat", open)],
        ));
    }
    let bot = page.bot.as_ref()?;
    let id = || bot.bot_id.clone();
    if let Some(welcome) = &bot.welcome
        && !welcome.welcome_problem.is_empty()
    {
        let mut buttons = Vec::new();
        if welcome.welcome_can_sign_in {
            buttons.push(("Set up the agent", Action::OpenPane(Pane::Providers)));
        }
        if welcome.welcome_can_retry {
            buttons.push(("Try again", act(BotAction::Greet { id: id() })));
        }
        let choose = act(BotAction::OpenForm { id: id() });
        buttons.push(("Choose another agent", choose));
        return Some((welcome.welcome_problem.clone(), buttons));
    }
    let keep = |always| act(BotAction::KeepModel { id: id(), always });
    (!bot.model_question.is_empty()).then(|| {
        (
            bot.model_question.clone(),
            vec![("This chat only", keep(false)), ("Always", keep(true))],
        )
    })
}
