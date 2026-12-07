//! Side chat panel: a hidden fork of the open thread asked about a quoted
//! reply, with its transcript, approvals and a compact composer.

use domovoi_core::Event;
use domovoi_core::view::SideChatView;
use iced::widget::{Column, Id, Space, button, column, container, row, text, text_editor};
use iced::{Alignment, Element, Length};

use crate::app::{App, Message, Overlay};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::tokens::*;
use crate::ui::widgets as w;
use crate::views::thread;

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

/// The composer, focused when the core bumps `focus_revision`.
pub fn draft_id() -> Id {
    Id::new("side-chat-draft")
}

pub fn view(app: &App) -> Element<'_, Message> {
    let Some(sc) = &app.vm.side_chat else {
        return w::empty_state(Icon::MessageSquare, "No side chat", "Ask about a reply to open one.", None);
    };
    column![
        header(app, sc),
        w::divider(),
        w::scroll(transcript(app, sc)).anchor_bottom().height(Length::Fill),
        w::divider(),
        composer(app, sc),
    ]
    .height(Length::Fill)
    .into()
}

fn header<'a>(app: &App, sc: &'a SideChatView) -> Element<'a, Message> {
    let mut titles = Column::new()
        .spacing(XXS)
        .push(text(if sc.title.is_empty() { "Side chat" } else { sc.title.as_str() }).size(TEXT_UI).font(fonts::semibold()).wrapping(text::Wrapping::None));
    let mut sub = row![].spacing(XS).align_y(Alignment::Center);
    if !sc.parent_title.is_empty() {
        let on = format!("On {}", sc.parent_title);
        // Away from its thread, the parent's title leads back to it.
        sub = if app.vm.thread.as_ref().is_some_and(|t| t.id == sc.parent_thread_id) {
            sub.push(w::faint(on, TEXT_CAPTION).wrapping(text::Wrapping::None))
        } else {
            sub.push(w::small_button(on, w::ghost_style, Some(core(Event::SelectThread { thread_id: sc.parent_thread_id.clone() }))))
        };
    }
    if !sc.model_label.is_empty() {
        sub = sub.push(w::faint(&sc.model_label, TEXT_CAPTION).wrapping(text::Wrapping::None));
    }
    titles = titles.push(sub);

    let mut r = row![titles.width(Length::Fill)].spacing(XS).align_y(Alignment::Center);
    if sc.working {
        r = r.push(w::themed_icon(Icon::Loader, ICON_SMALL, |c| c.accent));
    } else if sc.status == "approval" {
        r = r.push(w::badge_capsule("Waiting for you", Some(|c| c.warning)));
    }
    if sc.can_add_to_chat {
        r = r.push(w::with_tooltip(
            w::small_button("Add to chat", w::secondary_style, Some(core(Event::AddSideChatToChat))),
            "Put a reference to this side chat into the thread's message",
        ));
    }
    if !sc.others.is_empty() {
        r = r.push(w::icon_button(Icon::ListTree, "Other side chats", Some(Message::Overlay(Some(Overlay::SideChatMenu)))));
    }
    if sc.can_delete {
        let title = if sc.title.is_empty() { "Side chat".to_owned() } else { sc.title.clone() };
        r = r.push(w::icon_button(Icon::Trash2, "Delete side chat…", Some(Message::Overlay(Some(Overlay::ConfirmDeleteSideChat { title })))));
    }
    r = r.push(w::icon_button(Icon::X, "Close side chat", Some(core(Event::CloseSideChat))));
    container(r).padding([S, CHROME_PAD_X]).width(Length::Fill).into()
}

fn transcript<'a>(app: &'a App, sc: &'a SideChatView) -> Element<'a, Message> {
    let mut col = Column::new().spacing(M).padding(L).width(Length::Fill);
    if sc.loading && sc.items.is_empty() {
        col = col.push(w::muted("Loading side chat…", TEXT_UI));
    } else if sc.items.is_empty() && sc.pending_sends.is_empty() && !sc.working {
        col = col.push(w::faint("Ask about the thread. The agent knows its history; the thread keeps running.", TEXT_SMALL));
    } else {
        col = thread::push_rows(app, col, &sc.items, false);
    }
    if sc.working {
        let (title, ic) = thread::activity_title(sc.status == "approval", sc.working, sc.working_activity.as_ref());
        let mut r = row![w::themed_icon(ic, ICON_SMALL, |c| c.accent), w::muted(title, TEXT_SMALL).font(fonts::medium())]
            .spacing(S)
            .align_y(Alignment::Center);
        if sc.working_since_ms > 0 {
            r = r.push(w::faint(thread::format_duration_ms(app.clock_ms - sc.working_since_ms), TEXT_SMALL).font(fonts::MONO));
        }
        col = col.push(r);
    }
    for req in &sc.pending_requests {
        col = col.push(thread::pending_request_card(app, req));
    }
    for pending in &sc.pending_sends {
        col = col.push(thread::pending_send_row(pending));
    }
    col.into()
}

fn composer<'a>(app: &'a App, sc: &'a SideChatView) -> Element<'a, Message> {
    let mut col = Column::new().spacing(S).padding([S, CHROME_PAD_X]);

    if let Some(quote) = &sc.quote {
        col = col.push(
            container(
                row![
                    w::themed_icon(Icon::Quote, ICON_XS, |c| c.muted),
                    w::muted(&quote.preview, TEXT_SMALL).width(Length::Fill).wrapping(text::Wrapping::None),
                    button(w::themed_icon(Icon::X, ICON_XS, |c| c.muted))
                        .padding(2.0)
                        .style(w::ghost_style)
                        .on_press(core(Event::ClearSideChatQuote)),
                ]
                .spacing(XS)
                .align_y(Alignment::Center),
            )
            .padding(CHIP_PAD)
            .width(Length::Fill)
            .style(w::inset_surface),
        );
    }

    let can_send = sc.can_send;
    let editor = text_editor(&app.side_chat_draft)
        .id(draft_id())
        .placeholder("Ask a side question… (Enter to send)")
        .on_action(Message::SideChatDraftAction)
        .key_binding(move |kp| {
            use iced::keyboard::{Key, key::Named};
            let m = kp.modifiers;
            let plain = !m.shift() && !m.alt() && !m.control() && !m.logo();
            if matches!(kp.status, text_editor::Status::Focused { .. }) && plain && kp.key.as_ref() == Key::Named(Named::Enter) {
                return can_send.then_some(text_editor::Binding::Custom(core(Event::SendSideChat)));
            }
            text_editor::Binding::from_key_press(kp)
        })
        .size(app.prefs.text_size)
        .padding([S, M])
        .min_height(44.0)
        .max_height(160.0)
        .style(w::editor_style);
    col = col.push(editor);

    let mut controls = row![].spacing(TIGHT).align_y(Alignment::Center);
    for mode in &sc.interaction_modes {
        let active = mode.value == sc.interaction_mode;
        controls = controls.push(
            button(text(&mode.label).size(TEXT_SMALL).font(fonts::medium()))
                .padding(CHIP_PAD)
                .style(w::chip_style(active))
                .on_press_maybe((!active).then(|| core(Event::SetSideChatInteractionMode { mode: mode.value.clone() }))),
        );
    }
    controls = controls.push(Space::new().width(Length::Fill));
    if sc.can_stop {
        controls = controls.push(w::icon_label_button(Icon::Square, "Stop", w::Kind::Danger, Some(core(Event::StopSideChat))));
    }
    if sc.can_send || !sc.can_stop {
        controls = controls.push(w::icon_label_button(Icon::Send, "Send", w::Kind::Primary, sc.can_send.then(|| core(Event::SendSideChat))));
    }
    col.push(controls).into()
}
