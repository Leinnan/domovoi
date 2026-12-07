//! The Side chat tab: a side question about the thread, answered by a hidden
//! fork of it while the thread keeps working. Its rows are drawn as the
//! thread's are; under them what it waits on, then the quote and a small composer.

use domovoi_core::Event;
use domovoi_core::view::SideChatView;
use windows_reactor::{
    Border, ButtonStyle, FontWeight, Grid, GridLength, HorizontalAlignment, Menu, MenuExt as _, MenuItem, Orientation, ProgressRing, ScrollBarVisibility,
    ScrollViewer, StackPanel, TextBlock, TextBox, TextTrimming, TextWrapping, Thickness, TooltipExt as _, VerticalAlignment, View,
};

use super::{Act, Hooks, Shown, caption, icon, nothing, tell, tell_icon};
use crate::core_link::{CoreLink, now_ms};
use crate::theme;
use crate::views::transcript::{Draw, Entry, duration};
use crate::views::{items, pending};

/// The most of a quote shown on hover.
const QUOTE_TIP: usize = 600;

pub fn view(core: &CoreLink, shown: &Shown<'_>, hooks: Hooks<'_>) -> View {
    let Some(side) = shown.side_chat else {
        return nothing("\u{E8BD}", "No side chat", "Ask about a reply to open one here.", None);
    };
    Grid::new()
        .rows([GridLength::Auto, GridLength::STAR, GridLength::Auto])
        .children((head(core, side, shown), Border::new().grid_row(1).content(rows(core, side, shown, &hooks)), Border::new().grid_row(2).content(composer(core, side, shown, &hooks))))
        .into()
}

/// Its name, the thread it asks about and with what; Add to Chat, the other side chats and Delete, Close.
fn head(core: &CoreLink, side: &SideChatView, shown: &Shown<'_>) -> View {
    let mut about: Vec<View> = Vec::new();
    if !side.parent_title.is_empty() {
        about.push(
            tell(core, &format!("↑ {}", side.parent_title), Event::SelectThread { thread_id: side.parent_thread_id.clone() })
                .style(ButtonStyle::Subtle)
                .tooltip("The thread this side chat asks about"),
        );
    }
    let mut details = vec![side.model_label.as_str()];
    // Working shows below; another state (an approval, an error) is said here.
    if !side.working && side.status != "idle" {
        details.push(side.status.as_str());
    }
    details.retain(|d| !d.is_empty());
    if !details.is_empty() {
        about.push(caption(&details.join(" · ")).vertical_alignment(VerticalAlignment::Center).into());
    }

    let mut actions: Vec<View> = Vec::new();
    if side.can_add_to_chat {
        actions.push(tell(core, "Add to Chat", Event::AddSideChatToChat).tooltip("Put a reference to this side chat into the thread's message"));
    }
    let mut choices: Vec<MenuItem> = side.others.iter().map(|other| MenuItem::item(format!("side-chat:{}", other.thread_id), if other.title.is_empty() { "Side chat" } else { other.title.as_str() })).collect();
    if side.can_delete {
        if !choices.is_empty() {
            choices.push(MenuItem::separator("separator-side"));
        }
        choices.push(MenuItem::item("side-chat-delete:", "Delete Side Chat…"));
    }
    if !choices.is_empty() {
        actions.push(icon("\u{E712}", "Side chat actions").menu(Menu::new(choices, shown.on_menu.clone())).tooltip("Other side chats, and Delete"));
    }
    actions.push(tell_icon(core, "\u{E711}", "Close the side chat", Event::CloseSideChat).tooltip("Close the side chat"));

    Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(6.0)
        .margin(Thickness::new(10.0, 6.0, 6.0, 4.0))
        .children((
            StackPanel::new().orientation(Orientation::Vertical).spacing(2.0).children(vec![
                TextBlock::new().text(&side.title).font_weight(FontWeight::SEMI_BOLD).text_trimming(TextTrimming::CharacterEllipsis).into(),
                StackPanel::new().orientation(Orientation::Horizontal).spacing(4.0).children(about).into(),
            ]),
            StackPanel::new().grid_column(1).orientation(Orientation::Horizontal).spacing(2.0).vertical_alignment(VerticalAlignment::Top).children(actions),
        ))
        .into()
}

/// Its rows as the thread draws them (no Ask on them: a side chat is not asked about), then what is under way and what waits.
fn rows(core: &CoreLink, side: &SideChatView, shown: &Shown<'_>, hooks: &Hooks<'_>) -> View {
    let draw = Draw { can_ask: false, in_side_chat: true, ..*shown.draw };
    let mut lines: Vec<View> = Vec::new();
    if side.loading && side.items.is_empty() {
        lines.push(ProgressRing::new().is_active(true).width(22.0).height(22.0).margin(Thickness::uniform(20.0)).into());
    } else if side.items.is_empty() && side.pending_sends.is_empty() && !side.working {
        lines.push(
            caption("Ask about the thread here: the answer knows its history, and the thread keeps working.")
                .text_wrapping(TextWrapping::WrapWholeWords)
                .horizontal_alignment(HorizontalAlignment::Center)
                .margin(Thickness::uniform(20.0))
                .into(),
        );
    }
    lines.extend(side.items.iter().map(|item| items::entry(core, &Entry::Row(item), &draw)));
    if side.working {
        let doing = match side.working_activity.as_ref().and_then(|a| a.kind.as_deref()) {
            Some("starting") => "Starting",
            Some("reasoning") => "Thinking",
            Some("command") => "Running a command",
            Some("file_change") => "Editing",
            _ => "Working",
        };
        let since = if side.working_since_ms > 0 { format!(" · {}", duration(now_ms() - side.working_since_ms)) } else { String::new() };
        lines.push(
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(8.0)
                .children(vec![ProgressRing::new().is_active(true).width(14.0).height(14.0).into(), caption(&format!("{doing}…{since}")).vertical_alignment(VerticalAlignment::Center).into()])
                .into(),
        );
    }
    lines.extend(side.pending_sends.iter().map(|send| {
        let mut cells: Vec<View> = vec![
            TextBlock::new().text(&send.text).text_wrapping(TextWrapping::WrapWholeWords).into(),
            caption(if send.state == "waiting" { "Waiting for the connection" } else { "Sending…" }).into(),
        ];
        if send.state == "waiting" {
            cells.push(tell(core, "Take Back", Event::CancelSend { id: send.id.clone() }).horizontal_alignment(HorizontalAlignment::Right).into());
        }
        Border::new()
            .horizontal_alignment(HorizontalAlignment::Right)
            .padding(Thickness::xy(12.0, 8.0))
            .background(theme::card())
            .border_brush(theme::stroke())
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(12.0)
            .opacity(0.75)
            .content(StackPanel::new().orientation(Orientation::Vertical).spacing(4.0).children(cells))
            .into()
    }));
    lines.extend(side.pending_requests.iter().map(|request| pending::request(core, request, shown.pending, shown.pending_hooks)));
    ScrollViewer::new()
        .element_ref(hooks.side_scroll)
        .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
        .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
        .content(StackPanel::new().orientation(Orientation::Vertical).spacing(10.0).margin(Thickness::new(12.0, 8.0, 16.0, 12.0)).children(lines))
        .into()
}

/// The quote asked about, the message box, the mode, and Send or Stop.
fn composer(core: &CoreLink, side: &SideChatView, shown: &Shown<'_>, hooks: &Hooks<'_>) -> View {
    let mut lines: Vec<View> = Vec::new();
    if let Some(quote) = &side.quote {
        let tip: String = quote.text.chars().take(QUOTE_TIP).collect();
        lines.push(
            Border::new()
                .padding(Thickness::new(8.0, 0.0, 0.0, 0.0))
                .corner_radius(6.0)
                .background(theme::code())
                .content(
                    Grid::new().columns([GridLength::Auto, GridLength::STAR, GridLength::Auto]).column_spacing(6.0).children((
                        theme::glyph("\u{E9B2}", 11.0).opacity(0.7).vertical_alignment(VerticalAlignment::Center),
                        TextBlock::new().grid_column(1).text(&quote.preview).font_size(theme::CAPTION).text_trimming(TextTrimming::CharacterEllipsis).vertical_alignment(VerticalAlignment::Center).tooltip(tip),
                        tell_icon(core, "\u{E711}", "Remove the quote", Event::ClearSideChatQuote).grid_column(2).tooltip("Ask without the quote"),
                    )),
                )
                .into(),
        );
    }
    let on_act = shown.on_act.clone();
    lines.push(
        Border::new()
            .on_preview_key_down(hooks.on_side_keys.clone())
            .content(
                TextBox::new()
                    .element_ref(hooks.side_field)
                    .automation_name("Side question")
                    .placeholder_text("Ask a side question (Enter sends)")
                    .accepts_return(true)
                    .text_wrapping(TextWrapping::Wrap)
                    .min_height(40.0)
                    .max_height(160.0)
                    .text(&shown.state.side_draft)
                    .on_text_changed(move |text| on_act.call(Act::SideDraft(text))),
            )
            .into(),
    );
    let modes: Vec<View> = side
        .interaction_modes
        .iter()
        .map(|mode| {
            let chosen = mode.value == side.interaction_mode;
            tell(core, &mode.label, Event::SetSideChatInteractionMode { mode: mode.value.clone() }).style(if chosen { ButtonStyle::Accent } else { ButtonStyle::Subtle }).into()
        })
        .collect();
    let go: View = if side.can_stop {
        tell(core, "Stop", Event::StopSideChat).tooltip("Stop the side chat's turn")
    } else {
        tell(core, "Send", Event::SendSideChat).style(ButtonStyle::Accent).is_enabled(side.can_send).into()
    };
    lines.push(
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .children((StackPanel::new().orientation(Orientation::Horizontal).spacing(2.0).children(modes).tooltip("Plan answers without changing anything"), Border::new().grid_column(1).content(go)))
            .into(),
    );
    StackPanel::new().orientation(Orientation::Vertical).spacing(6.0).margin(Thickness::uniform(8.0)).children(lines).into()
}
