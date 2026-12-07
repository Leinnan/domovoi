//! Right side panel: Diff, Artifacts, Terminal, Files, Git, and Side chat tabs.

pub mod artifacts;
pub mod diff;
pub mod files;
pub mod git;
pub mod side_chat;
pub mod terminal;

use domovoi_core::Event;
use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::app::{App, Message};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::tokens::*;
use crate::ui::widgets as w;

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

const TABS: [(&str, &str, Icon, &str); 7] = [
    ("diff", "Diff", Icon::Diff, "Mod+Shift+D"),
    ("pr", "PR", Icon::GitPullRequest, "Mod+Alt+P"),
    ("artifacts", "Artifacts", Icon::Sparkles, "Mod+Shift+A"),
    ("terminal", "Terminal", Icon::Terminal, "Mod+Shift+T"),
    ("files", "Files", Icon::Folder, "Mod+Shift+E"),
    ("git", "Git", Icon::GitBranch, "Mod+Alt+G"),
    // Only while a side chat is open.
    ("side-chat", "Side chat", Icon::MessageSquare, ""),
];

/// Rough width of a labelled tab button: icon, gap, text and padding.
fn tab_width(label: &str) -> f32 {
    ICON_SMALL + XS + label.chars().count() as f32 * TEXT_SMALL * 0.6 + 2.0 * S
}

pub fn view(app: &App) -> Element<'_, Message> {
    let panel = &app.vm.panel;
    let side_chat = app.vm.side_chat.is_some();
    let shown = |id: &str| side_chat || id != "side-chat";
    let active_tab = if TABS.iter().any(|(id, _, _, _)| *id == panel.tab.as_str() && shown(id)) {
        panel.tab.as_str()
    } else {
        "diff"
    };

    let tabs: Vec<_> = TABS.into_iter().filter(|(id, _, _, _)| shown(id)).collect();
    // Labels only while they all fit; a narrow panel keeps the icons (the
    // tooltip still names each tab). The selected tab keeps its label.
    let labelled: f32 = tabs.iter().map(|(_, label, _, _)| tab_width(label)).sum::<f32>() + XXS * tabs.len() as f32 + 2.0 * CHROME_PAD_X;
    let icons_only = app.pane_widths().1.unwrap_or(app.prefs.panel_width) < labelled;
    let mut bar = row![].spacing(XXS).align_y(Alignment::Center);
    for (id, label, ic, shortcut) in tabs {
        let selected = active_tab == id;
        let tip = if shortcut.is_empty() { label.to_owned() } else { format!("{label} ({})", w::shortcut_label(shortcut)) };
        let mut inner = row![w::themed_icon(ic, ICON_SMALL, move |c| if selected { c.accent } else { c.muted })].spacing(XS).align_y(Alignment::Center);
        if !icons_only || selected {
            inner = inner.push(text(label).size(TEXT_SMALL).font(if selected { fonts::semibold() } else { fonts::ui() }));
        }
        let btn = button(inner)
        .padding([TIGHT, S])
        .style(w::segment_style(selected))
        .on_press(core(Event::ShowPanel { tab: id.into() }));
        bar = bar.push(w::with_tooltip(btn, &tip));
    }

    let content: Element<'_, Message> = match active_tab {
        "pr" => super::pull_requests::inspector(app),
        "artifacts" => artifacts::view(app),
        "terminal" => terminal::view(app),
        "files" => files::view(app),
        "git" => git::view(app),
        "side-chat" => side_chat::view(app),
        _ => diff::view(app),
    };

    column![
        container(bar)
            .height(SUB_BAR_HEIGHT)
            .align_y(Alignment::Center)
            .padding([0.0, CHROME_PAD_X])
            .width(Length::Fill),
        w::divider(),
        container(content).width(Length::Fill).height(Length::Fill),
    ]
    .height(Length::Fill)
    .into()
}
