//! Reusable Hearth design-system widgets: buttons, surfaces, rows, pills,
//! modals, popovers, code spans, project icons, and status badges.

use std::borrow::Cow;
use std::collections::HashMap;

use domovoi_core::view::{CodeSpan, ProjectIconView};
use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self as adv_text, Paragraph as _};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Widget, renderer};
use iced::widget::{Space, button, column, container, image, mouse_area, opaque, rich_text, row, rule, scrollable, slider, span, text, text_editor, text_input, tooltip};
use iced::widget::{checkbox as checkbox_w, pick_list as pick_list_w};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Pixels, Rectangle, Shadow, Size, Theme, Vector};

use super::fonts;
use super::icons::{Icon, project_symbol};
use super::theme::{Hearth, agent_color, alpha, code_span_color, colors, project_color};
use super::tokens::*;

pub type Tone = fn(&Hearth) -> Color;

// ── Text ──────────────────────────────────────────────────────────────

pub fn muted<'a>(s: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    text(s).size(size).style(|t: &Theme| text::Style { color: Some(colors(t).muted) })
}

pub fn faint<'a>(s: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    text(s).size(size).style(|t: &Theme| text::Style { color: Some(colors(t).faint) })
}

pub fn colored<'a>(s: impl text::IntoFragment<'a>, size: f32, pick: Tone) -> text::Text<'a> {
    text(s).size(size).style(move |t: &Theme| text::Style { color: Some(pick(&colors(t))) })
}

fn section_text<'a>(s: &str) -> text::Text<'a> {
    text(s.to_uppercase()).size(TEXT_CAPTION).font(fonts::semibold()).style(|t: &Theme| text::Style { color: Some(colors(t).muted) })
}

pub fn section<'a, M: 'a>(s: &str) -> Element<'a, M> {
    container(section_text(s)).padding(Padding { top: M, bottom: XS, left: S, right: S }).into()
}

pub fn heading<'a, M: 'a>(s: &str) -> Element<'a, M> {
    container(section_text(s)).padding(Padding { top: 0.0, bottom: XS, left: 0.0, right: 0.0 }).into()
}

pub fn kbd<'a, M: 'a>(shortcut: &str) -> Element<'a, M> {
    let label = shortcut_label(shortcut);
    container(text(label).size(TEXT_CAPTION).font(fonts::medium()).style(|t: &Theme| text::Style { color: Some(colors(t).muted) }))
        .padding(KBD_PAD)
        .style(|t: &Theme| {
            let c = colors(t);
            container::Style {
                background: Some(Background::Color(c.raised)),
                border: Border { radius: RADIUS_SMALL.into(), width: 1.0, color: c.border },
                ..Default::default()
            }
        })
        .into()
}

pub fn shortcut_label(s: &str) -> String {
    let mac = cfg!(target_os = "macos");
    s.split('+')
        .map(|k| match k {
            "Mod" if mac => "⌘".to_owned(),
            "Mod" => "Ctrl".to_owned(),
            "Shift" if mac => "⇧".to_owned(),
            "Alt" if mac => "⌥".to_owned(),
            "Left" => "←".to_owned(),
            "Right" => "→".to_owned(),
            "Up" => "↑".to_owned(),
            "Down" => "↓".to_owned(),
            other => other.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(if mac { "" } else { "+" })
}

// ── Buttons ───────────────────────────────────────────────────────────

/// `top` laid over `base` at `a`: hover and press tints as a solid colour.
pub fn over(base: Color, top: Color, a: f32) -> Color {
    Color::from_rgb(base.r + (top.r - base.r) * a, base.g + (top.g - base.g) * a, base.b + (top.b - base.b) * a)
}

/// Text that reads on `fill`: the palette's lightest or darkest tone.
pub fn on_color(fill: Color, c: &Hearth) -> Color {
    let (light, dark) = if c.dark { (c.text, c.sunken) } else { (c.raised, c.text) };
    if super::theme::contrast(light, fill) >= super::theme::contrast(dark, fill) { light } else { dark }
}

/// Hover/press overlay for transparent controls.
fn overlay(c: &Hearth, status: button::Status) -> Option<Background> {
    match status {
        button::Status::Hovered => Some(Background::Color(alpha(c.text, HOVER_A))),
        button::Status::Pressed => Some(Background::Color(alpha(c.text, PRESSED_A))),
        _ => None,
    }
}

fn button_base(bg: Option<Color>, text_color: Color, border: Border) -> button::Style {
    button::Style { background: bg.map(Background::Color), text_color, border, shadow: Shadow::default(), snap: true }
}

pub fn primary_style(t: &Theme, status: button::Status) -> button::Style {
    let c = colors(t);
    let bg = match status {
        button::Status::Active => c.accent,
        button::Status::Hovered => c.accent_hover,
        button::Status::Pressed => over(c.accent, c.on_accent, PRESSED_A),
        button::Status::Disabled => alpha(c.accent, DISABLED_A),
    };
    let fg = if status == button::Status::Disabled { alpha(c.on_accent, 0.7) } else { c.on_accent };
    button_base(Some(bg), fg, Border { radius: RADIUS_MEDIUM.into(), ..Border::default() })
}

pub fn secondary_style(t: &Theme, status: button::Status) -> button::Style {
    let c = colors(t);
    let (bg, border) = match status {
        button::Status::Active => (c.raised, c.border),
        button::Status::Hovered => (over(c.raised, c.text, HOVER_A), c.border_strong),
        button::Status::Pressed => (over(c.raised, c.text, PRESSED_A), c.border_strong),
        button::Status::Disabled => (c.surface, c.border),
    };
    let fg = if status == button::Status::Disabled { c.faint } else { c.text };
    button_base(Some(bg), fg, Border { radius: RADIUS_MEDIUM.into(), width: 1.0, color: border })
}

pub fn danger_style(t: &Theme, status: button::Status) -> button::Style {
    let c = colors(t);
    let on = on_color(c.danger, &c);
    let bg = match status {
        button::Status::Active => c.danger,
        button::Status::Hovered => over(c.danger, on, HOVER_A * 2.0),
        button::Status::Pressed => over(c.danger, on, PRESSED_A * 2.0),
        button::Status::Disabled => alpha(c.danger, DISABLED_A),
    };
    button_base(Some(bg), on, Border { radius: RADIUS_MEDIUM.into(), ..Border::default() })
}

pub fn ghost_style(t: &Theme, status: button::Status) -> button::Style {
    let c = colors(t);
    let fg = if status == button::Status::Disabled { c.faint } else { c.text };
    button::Style { background: overlay(&c, status), ..button_base(None, fg, Border { radius: RADIUS_MEDIUM.into(), ..Border::default() }) }
}

pub fn chip_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, status| {
        let c = colors(t);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border, txt) = match (active, hovered) {
            (true, false) => (c.accent_soft, alpha(c.accent, 0.45), c.accent),
            (true, true) => (alpha(c.accent, c.accent_soft.a + HOVER_A), c.accent, c.accent),
            (false, true) => (over(c.surface, c.text, HOVER_A), c.border_strong, c.text),
            (false, false) => (c.surface, c.border, c.muted),
        };
        let fg = if status == button::Status::Disabled { c.faint } else { txt };
        button_base(Some(bg), fg, Border { radius: RADIUS_PILL.into(), width: 1.0, color: border })
    }
}

pub fn bar_chip_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, status| {
        let mut s = chip_style(active)(t, status);
        s.border.radius = RADIUS_CHIP.into();
        s
    }
}

/// Solid background colour of a sidebar row composited over `c.surface`.
pub fn row_bg_color(c: &Hearth, selected: bool, hovered: bool) -> Color {
    if selected {
        let a = c.accent_soft.a + if hovered { HOVER_A } else { 0.0 };
        over(c.surface, c.accent, a)
    } else if hovered {
        over(c.surface, c.text, HOVER_A)
    } else {
        c.surface
    }
}

pub fn row_container_style(selected: bool, hovered: bool) -> impl Fn(&Theme) -> container::Style {
    move |t| {
        let c = colors(t);
        let bg = if selected {
            let hover = if hovered { HOVER_A } else { 0.0 };
            Some(Background::Color(alpha(c.accent, c.accent_soft.a + hover)))
        } else if hovered {
            Some(Background::Color(alpha(c.text, HOVER_A)))
        } else {
            None
        };
        container::Style {
            background: bg,
            text_color: Some(c.text),
            border: Border { radius: RADIUS_MEDIUM.into(), ..Border::default() },
            ..Default::default()
        }
    }
}

pub fn row_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, status| {
        let c = colors(t);
        let bg = if selected {
            let hover = if matches!(status, button::Status::Hovered | button::Status::Pressed) { HOVER_A } else { 0.0 };
            Some(Background::Color(alpha(c.accent, c.accent_soft.a + hover)))
        } else {
            overlay(&c, status)
        };
        let fg = if status == button::Status::Disabled { c.faint } else { c.text };
        button::Style { background: bg, ..button_base(None, fg, Border { radius: RADIUS_MEDIUM.into(), ..Border::default() }) }
    }
}

pub fn segment_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, status| {
        let c = colors(t);
        let fg = match (status, active) {
            (button::Status::Disabled, _) => c.faint,
            (_, true) => c.text,
            _ => c.muted,
        };
        let border = Border { radius: RADIUS_SMALL.into(), width: if active { 1.0 } else { 0.0 }, color: c.border };
        let bg = if active { Some(Background::Color(c.raised)) } else { overlay(&c, status) };
        button::Style { background: bg, ..button_base(None, fg, border) }
    }
}

pub fn label_button<'a, M: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    style: fn(&Theme, button::Status) -> button::Style,
    msg: Option<M>,
) -> button::Button<'a, M> {
    button(text(label).size(TEXT_UI).font(fonts::medium())).padding(BUTTON_PAD).style(style).on_press_maybe(msg)
}

pub fn small_button<'a, M: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    style: fn(&Theme, button::Status) -> button::Style,
    msg: Option<M>,
) -> button::Button<'a, M> {
    button(text(label).size(TEXT_SMALL).font(fonts::medium())).padding(SMALL_BUTTON_PAD).style(style).on_press_maybe(msg)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
}

impl Kind {
    fn style(self) -> fn(&Theme, button::Status) -> button::Style {
        match self {
            Kind::Primary => primary_style,
            Kind::Secondary => secondary_style,
            Kind::Danger => danger_style,
        }
    }
}

pub fn icon_label_button<'a, M: Clone + 'a>(i: Icon, label: impl text::IntoFragment<'a>, kind: Kind, msg: Option<M>) -> button::Button<'a, M> {
    let style = kind.style();
    button(
        row![
            themed_icon(i, ICON_SMALL, move |c| match kind {
                Kind::Primary => c.on_accent,
                Kind::Danger => on_color(c.danger, c),
                _ => c.text,
            }),
            text(label).size(TEXT_UI).font(fonts::medium()),
        ]
        .spacing(ICON_GAP)
        .align_y(Alignment::Center),
    )
    .padding(BUTTON_PAD)
    .style(style)
    .on_press_maybe(msg)
}

pub fn icon_button<'a, M: Clone + 'a>(i: Icon, tip: &str, msg: Option<M>) -> Element<'a, M> {
    icon_button_tinted(i, tip, msg, false)
}

pub fn icon_button_tinted<'a, M: Clone + 'a>(i: Icon, tip: &str, msg: Option<M>, active: bool) -> Element<'a, M> {
    let enabled = msg.is_some();
    let b = button(themed_icon(i, ICON, move |c| {
        if !enabled {
            c.faint
        } else if active {
            c.accent
        } else {
            c.muted
        }
    }))
    .padding(TIGHT)
    .style(ghost_style)
    .on_press_maybe(msg);
    with_tooltip(b, tip)
}

pub fn icon_button_compact<'a, M: Clone + 'a>(i: Icon, tip: &str, msg: Option<M>) -> Element<'a, M> {
    let enabled = msg.is_some();
    let b = button(themed_icon(i, ICON_SMALL, move |c| if enabled { c.muted } else { c.faint }))
        .padding(XS)
        .style(ghost_style)
        .on_press_maybe(msg);
    with_tooltip(b, tip)
}

pub fn with_tooltip<'a, M: 'a>(content: impl Into<Element<'a, M>>, tip: &str) -> Element<'a, M> {
    if tip.is_empty() {
        return content.into();
    }
    tooltip(
        content,
        container(text(tip.to_owned()).size(TEXT_SMALL)).padding(TOOLTIP_PAD).style(|t: &Theme| {
            let c = colors(t);
            container::Style {
                background: Some(Background::Color(c.raised)),
                text_color: Some(c.text),
                border: Border { radius: RADIUS_SMALL.into(), width: 1.0, color: c.border },
                shadow: popover_shadow(&c),
                ..Default::default()
            }
        }),
        tooltip::Position::Bottom,
    )
    .gap(XS)
    .into()
}

pub fn themed_icon<'a, M: 'a>(i: Icon, size: f32, pick: impl Fn(&Hearth) -> Color + 'a) -> Element<'a, M> {
    iced::widget::svg(i.handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |t: &Theme, _| iced::widget::svg::Style { color: Some(pick(&colors(t))) })
        .into()
}

// ── Surfaces ──────────────────────────────────────────────────────────

pub fn surface(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style { background: Some(Background::Color(c.surface)), text_color: Some(c.text), ..Default::default() }
}

pub fn sunken(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style { background: Some(Background::Color(c.sunken)), text_color: Some(c.text), ..Default::default() }
}

pub fn page(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style { background: Some(Background::Color(c.bg)), text_color: Some(c.text), ..Default::default() }
}

pub fn card_style(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style {
        background: Some(Background::Color(c.raised)),
        text_color: Some(c.text),
        border: Border { radius: RADIUS_CARD.into(), width: 1.0, color: c.border },
        ..Default::default()
    }
}

pub fn popover_style(t: &Theme) -> container::Style {
    container::Style { shadow: popover_shadow(&colors(t)), ..card_style(t) }
}

/// A soft drop shadow: deeper on dark surfaces, where it has less to show against.
pub fn popover_shadow(c: &Hearth) -> Shadow {
    let a = if c.dark { SHADOW_A_DARK } else { SHADOW_A_LIGHT };
    Shadow { color: Color { a, ..Color::BLACK }, offset: Vector::new(0.0, 6.0), blur_radius: 18.0 }
}

pub fn banner_style(pick: Tone) -> impl Fn(&Theme) -> container::Style {
    move |t| {
        let c = colors(t);
        let tone = pick(&c);
        container::Style {
            background: Some(Background::Color(alpha(tone, if c.dark { 0.14 } else { 0.10 }))),
            text_color: Some(c.text),
            border: Border { radius: RADIUS_CHIP.into(), width: 1.0, color: alpha(tone, 0.35) },
            ..Default::default()
        }
    }
}

pub fn inset_surface(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style {
        background: Some(Background::Color(c.surface)),
        text_color: Some(c.text),
        border: Border { radius: RADIUS_CHIP.into(), width: 1.0, color: c.border },
        ..Default::default()
    }
}

pub fn inset_sunken(t: &Theme) -> container::Style {
    let c = colors(t);
    container::Style {
        background: Some(Background::Color(c.sunken)),
        text_color: Some(c.text),
        border: Border { radius: RADIUS_CHIP.into(), width: 1.0, color: c.border },
        ..Default::default()
    }
}

pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).padding(CARD_PAD).style(card_style)
}

pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    rule::horizontal(1).style(|t: &Theme| rule::Style { color: colors(t).border, ..rule::default(t) }).into()
}

pub fn vdivider<'a, M: 'a>() -> Element<'a, M> {
    rule::vertical(1).style(|t: &Theme| rule::Style { color: colors(t).border, ..rule::default(t) }).into()
}

pub fn scroll_style(t: &Theme, status: scrollable::Status) -> scrollable::Style {
    let c = colors(t);
    let mut s = scrollable::default(t, status);
    let hovered = matches!(status, scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. });
    // "Show scroll bars: Always" gets a visible track; otherwise a thin
    // scroller floats over the content, as overlay scrollbars do.
    let always = super::system::always_show_scrollbars();
    for rail in [&mut s.vertical_rail, &mut s.horizontal_rail] {
        rail.background = always.then(|| Background::Color(alpha(c.text, 0.05)));
        rail.border = Border { radius: RADIUS_PILL.into(), ..Border::default() };
        let rest = if always { 0.38 } else { 0.24 };
        rail.scroller.background = Background::Color(alpha(c.muted, if hovered { 0.55 } else { rest }));
        rail.scroller.border = Border { radius: RADIUS_PILL.into(), ..Border::default() };
    }
    s
}

/// A scrollbar sized for the OS scrollbar style.
fn scrollbar() -> scrollable::Scrollbar {
    let width = if super::system::always_show_scrollbars() { SCROLLBAR_ALWAYS } else { SCROLLBAR };
    scrollable::Scrollbar::new().width(width).scroller_width(width).margin(XXS)
}

pub fn scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content).direction(scrollable::Direction::Vertical(scrollbar())).style(scroll_style)
}

pub fn scroll_both<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content)
        .direction(scrollable::Direction::Both { vertical: scrollbar(), horizontal: scrollbar() })
        .style(scroll_style)
}

pub fn input_style(t: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors(t);
    let (border, width) = match status {
        text_input::Status::Focused { .. } => (c.accent, 1.5),
        text_input::Status::Hovered => (c.border_strong, 1.0),
        _ => (c.border, 1.0),
    };
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: Background::Color(if disabled { c.surface } else { c.raised }),
        border: Border { radius: RADIUS_MEDIUM.into(), width, color: border },
        icon: c.muted,
        placeholder: c.faint,
        value: if disabled { c.muted } else { c.text },
        selection: alpha(c.accent, 0.3),
    }
}

pub fn input<'a, M: Clone + 'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value).size(TEXT_UI).padding(INPUT_PAD).style(input_style)
}

/// Compact single-line input sized to align with `CONTROL_H` (28 px) toolbar controls.
pub fn input_compact<'a, M: Clone + 'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value).size(TEXT_SMALL).padding(COMPACT_INPUT_PAD).style(input_style)
}

pub fn editor_style(t: &Theme, status: text_editor::Status) -> text_editor::Style {
    let c = colors(t);
    let (border, width) = match status {
        text_editor::Status::Focused { .. } => (c.accent, 1.5),
        text_editor::Status::Hovered => (c.border_strong, 1.0),
        _ => (c.border, 1.0),
    };
    let disabled = matches!(status, text_editor::Status::Disabled);
    text_editor::Style {
        background: Background::Color(if disabled { c.surface } else { c.raised }),
        border: Border { radius: RADIUS_MEDIUM.into(), width, color: border },
        placeholder: c.faint,
        value: if disabled { c.muted } else { c.text },
        selection: alpha(c.accent, 0.3),
    }
}

/// A multi-line field in the house style.
pub fn editor<'a, M: Clone + 'a>(content: &'a text_editor::Content) -> text_editor::TextEditor<'a, iced::advanced::text::highlighter::PlainText, M> {
    text_editor(content).size(TEXT_UI).padding(INPUT_PAD).style(editor_style)
}

// ── Form controls ─────────────────────────────────────────────────────

pub fn pick_list_style(t: &Theme, status: pick_list_w::Status) -> pick_list_w::Style {
    let c = colors(t);
    let (bg, border) = match status {
        pick_list_w::Status::Active => (c.raised, c.border),
        pick_list_w::Status::Hovered => (over(c.raised, c.text, HOVER_A), c.border_strong),
        pick_list_w::Status::Opened { .. } => (c.raised, c.accent),
    };
    pick_list_w::Style {
        text_color: c.text,
        placeholder_color: c.faint,
        handle_color: c.muted,
        background: Background::Color(bg),
        border: Border { radius: RADIUS_MEDIUM.into(), width: 1.0, color: border },
    }
}

pub fn menu_style(t: &Theme) -> iced::overlay::menu::Style {
    let c = colors(t);
    iced::overlay::menu::Style {
        background: Background::Color(c.raised),
        border: Border { radius: RADIUS_MEDIUM.into(), width: 1.0, color: c.border },
        text_color: c.text,
        selected_text_color: c.text,
        selected_background: Background::Color(c.accent_soft),
        shadow: popover_shadow(&c),
    }
}

/// A drop-down in the house style.
pub fn pick_list<'a, T, L, V, M>(options: L, selected: Option<V>, on_select: impl Fn(T) -> M + 'a) -> pick_list_w::PickList<'a, T, L, V, M>
where
    T: ToString + PartialEq + Clone + 'a,
    L: std::borrow::Borrow<[T]> + 'a,
    V: std::borrow::Borrow<T> + 'a,
    M: Clone + 'a,
{
    iced::widget::pick_list(options, selected, on_select)
        .text_size(TEXT_UI)
        .padding(INPUT_PAD)
        .style(pick_list_style)
        .menu_style(menu_style)
}

pub fn checkbox_style(t: &Theme, status: checkbox_w::Status) -> checkbox_w::Style {
    let c = colors(t);
    let (checked, hovered, disabled) = match status {
        checkbox_w::Status::Active { is_checked } => (is_checked, false, false),
        checkbox_w::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox_w::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let fill = if checked { if hovered { c.accent_hover } else { c.accent } } else { c.raised };
    let border = if checked { fill } else { c.border_strong };
    checkbox_w::Style {
        background: Background::Color(if disabled { alpha(fill, DISABLED_A) } else { fill }),
        icon_color: c.on_accent,
        border: Border { radius: RADIUS_SMALL.into(), width: 1.0, color: border },
        text_color: Some(if disabled { c.faint } else { c.text }),
    }
}

/// A checkbox in the house style (chain `.label(..)` for its text).
pub fn checkbox<'a, M: 'a>(checked: bool) -> checkbox_w::Checkbox<'a, M> {
    iced::widget::checkbox(checked).text_size(TEXT_UI).spacing(S).style(checkbox_style)
}

pub fn slider_style(t: &Theme, status: slider::Status) -> slider::Style {
    let c = colors(t);
    let active = !matches!(status, slider::Status::Active);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(c.accent), Background::Color(c.border)),
            width: 4.0,
            border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: Background::Color(if active { c.accent_hover } else { c.accent }),
            border_width: 2.0,
            border_color: c.raised,
        },
    }
}

// ── Composites ────────────────────────────────────────────────────────

pub fn empty_state<'a, M: 'a>(i: Icon, title: &str, detail: &str, actions: Option<Element<'a, M>>) -> Element<'a, M> {
    let mut col = column![
        themed_icon(i, EMPTY_ICON, |c| c.faint),
        text(title.to_owned()).size(TEXT_TITLE).font(fonts::semibold()),
        muted(detail.to_owned(), TEXT_UI).align_x(Alignment::Center),
    ]
    .spacing(S)
    .align_x(Alignment::Center)
    .max_width(DIALOG_M - XL);
    if let Some(a) = actions {
        col = col.push(Space::new().height(S)).push(a);
    }
    container(col).center(Length::Fill).into()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    Top(f32),
    Center,
}

pub fn modal<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, close: M, placement: Placement) -> Element<'a, M> {
    modal_layer(content, Some(close), placement)
}

/// A modal that only its own buttons answer: a press on the backdrop is
/// swallowed and sends nothing.
pub fn blocking_modal<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, placement: Placement) -> Element<'a, M> {
    modal_layer(content, None, placement)
}

fn modal_layer<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, close: Option<M>, placement: Placement) -> Element<'a, M> {
    let layer = container(opaque(content)).center_x(Length::Fill).height(Length::Fill);
    let layer = match placement {
        Placement::Top(top) => layer.padding(Padding { top, bottom: XL, left: XL, right: XL }),
        Placement::Center => layer.center_y(Length::Fill).padding(XL),
    };
    let backdrop = mouse_area(layer.style(|t: &Theme| container::Style {
        background: Some(Background::Color(Color { a: if colors(t).dark { BACKDROP_A_DARK } else { BACKDROP_A_LIGHT }, ..Color::BLACK })),
        ..Default::default()
    }));
    opaque(match close {
        Some(close) => backdrop.on_press(close),
        None => backdrop,
    })
}

/// A dialog card `width` wide, narrower when the window is (the modal layer
/// keeps `XL` clear on each side).
pub fn dialog<'a, M: 'a>(content: impl Into<Element<'a, M>>, width: f32) -> container::Container<'a, M> {
    container(content).padding(XL).width(Length::Fill).max_width(width).style(popover_style)
}

pub fn menu_dialog<'a, M: 'a>(content: impl Into<Element<'a, M>>, width: f32) -> container::Container<'a, M> {
    container(content).padding(L).width(Length::Fill).max_width(width).style(popover_style)
}

// ── Page structure ────────────────────────────────────────────────────

/// The title of a page header: one line, clipped by `page_header`.
pub fn page_title<'a>(s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(s).size(TEXT_BODY).font(fonts::semibold()).wrapping(text::Wrapping::None)
}

/// The bar under the top bar of every main page: `leading` (title, badges)
/// takes the room left by `actions` and is clipped rather than pushing them
/// off the edge. Same height and gutters everywhere.
pub fn page_header<'a, M: 'a>(leading: impl Into<Element<'a, M>>, actions: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let leading = container(leading).width(Length::Fill).clip(true);
    container(row![leading, actions.into()].spacing(M).align_y(Alignment::Center))
        .height(SUB_BAR_HEIGHT)
        .align_y(Alignment::Center)
        .padding([0.0, CONTENT_GUTTER])
        .width(Length::Fill)
        .style(surface)
        .into()
}

/// "Loading pull requests…", centred in the space it is given.
pub fn loading_state<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    container(row![themed_icon(Icon::Loader, ICON, |c| c.faint), muted(label, TEXT_UI)].spacing(S).align_y(Alignment::Center))
        .center(Length::Fill)
        .padding(XL)
        .into()
}

pub fn dialog_header<'a, M: Clone + 'a>(i: Option<(Icon, Tone)>, title: impl text::IntoFragment<'a>, close: Option<M>) -> Element<'a, M> {
    let mut r = row![].spacing(S).align_y(Alignment::Center);
    if let Some((i, tone)) = i {
        r = r.push(themed_icon(i, ICON_LARGE, tone));
    }
    r = r.push(text(title).size(TEXT_TITLE).font(fonts::semibold()).width(Length::Fill));
    if let Some(close) = close {
        r = r.push(icon_button(Icon::X, "Close", Some(close)));
    }
    r.into()
}

pub fn dialog_actions<'a, M: 'a>(buttons: Vec<Element<'a, M>>) -> Element<'a, M> {
    let mut r = row![Space::new().width(Length::Fill)].spacing(S).align_y(Alignment::Center);
    for b in buttons {
        r = r.push(b);
    }
    container(r).padding(Padding { top: XS, ..Padding::ZERO }).into()
}

pub fn list_row<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, selected: bool, tall: bool) -> button::Button<'a, M> {
    button(content).width(Length::Fill).padding(if tall { ROW_PAD_TALL } else { ROW_PAD }).style(row_style(selected))
}

pub fn menu_item<'a, M: Clone + 'a>(i: Icon, label: impl text::IntoFragment<'a>, msg: M, danger: bool) -> Element<'a, M> {
    list_row(
        row![
            themed_icon(i, ICON_SMALL, move |c| if danger { c.danger } else { c.muted }),
            text(label)
                .size(TEXT_UI)
                .width(Length::Fill)
                .style(move |t: &Theme| text::Style { color: Some(if danger { colors(t).danger } else { colors(t).text }) }),
        ]
        .spacing(ICON_GAP)
        .align_y(Alignment::Center),
        false,
        false,
    )
    .on_press(msg)
    .into()
}

pub fn badge_capsule<'a, M: 'a>(label: impl Into<String>, tone: Option<Tone>) -> Element<'a, M> {
    let s = label.into();
    container(
        text(s)
            .size(TEXT_CAPTION)
            .font(fonts::medium())
            .style(move |t: &Theme| {
                let c = colors(t);
                text::Style { color: Some(tone.map_or(c.muted, |f| f(&c))) }
            }),
    )
    .padding(CAPSULE_PAD)
    .style(move |t: &Theme| {
        let c = colors(t);
        let bg = tone.map_or(alpha(c.muted, 0.14), |f| alpha(f(&c), 0.16));
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
            ..Default::default()
        }
    })
    .into()
}

pub fn icon_capsule<'a, M: 'a>(i: Icon, label: impl Into<String>, tone: Tone) -> Element<'a, M> {
    let s = label.into();
    container(
        row![
            themed_icon(i, ICON_XS, tone),
            text(s).size(TEXT_CAPTION).font(fonts::medium()).style(move |t: &Theme| text::Style { color: Some(tone(&colors(t))) }),
        ]
        .spacing(XXS)
        .align_y(Alignment::Center),
    )
    .padding(CAPSULE_PAD)
    .style(move |t: &Theme| container::Style {
        background: Some(Background::Color(alpha(tone(&colors(t)), 0.16))),
        border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
        ..Default::default()
    })
    .into()
}

pub fn micro_badge<'a, M: 'a>(label: impl Into<String>, tone: Option<Tone>) -> Element<'a, M> {
    let s = label.into();
    container(
        text(s)
            .size(10.0)
            .font(fonts::medium())
            .style(move |t: &Theme| {
                let c = colors(t);
                text::Style { color: Some(tone.map_or(c.muted, |f| f(&c))) }
            }),
    )
    .padding(MICRO_CAPSULE_PAD)
    .style(move |t: &Theme| {
        let c = colors(t);
        let bg = tone.map_or(alpha(c.muted, 0.14), |f| alpha(f(&c), 0.16));
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
            ..Default::default()
        }
    })
    .into()
}

pub fn micro_icon_capsule<'a, M: 'a>(i: Icon, label: impl Into<String>, tone: Tone) -> Element<'a, M> {
    let s = label.into();
    container(
        row![
            themed_icon(i, 10.0, tone),
            text(s).size(10.0).font(fonts::medium()).style(move |t: &Theme| text::Style { color: Some(tone(&colors(t))) }),
        ]
        .spacing(XXS)
        .align_y(Alignment::Center),
    )
    .padding(MICRO_CAPSULE_PAD)
    .style(move |t: &Theme| container::Style {
        background: Some(Background::Color(alpha(tone(&colors(t)), 0.16))),
        border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
        ..Default::default()
    })
    .into()
}

fn source_short_code(name: &str) -> String {
    match name {
        "Claude Code" => "CC".to_owned(),
        "Codex" => "CX".to_owned(),
        "Pi" => "Pi".to_owned(),
        "Antigravity" => "AG".to_owned(),
        other => {
            let parts: Vec<&str> = other.split_whitespace().collect();
            if parts.len() >= 2 {
                parts.iter().take(2).filter_map(|p| p.chars().next()).collect::<String>().to_uppercase()
            } else {
                other.chars().take(2).collect::<String>().to_uppercase()
            }
        }
    }
}

/// Compact provider/source mark for thread rows (`CC`, `CX`, `Pi`, `AG`),
/// matching Apple's `ThreadSourceMark` while keeping subtitles spacious.
pub fn source_marks<'a, M: 'a>(source: &str) -> Element<'a, M> {
    let mut r = row![].spacing(XXS).align_y(Alignment::Center);
    for entry in source.split(" · ").filter(|s| !s.is_empty()) {
        let name = entry.to_owned();
        let code = source_short_code(entry);
        let name_fg = name.clone();
        let name_bg = name.clone();
        let pill = container(
            text(code)
                .size(9.5)
                .font(fonts::MONO_BOLD)
                .style(move |t: &Theme| text::Style { color: Some(agent_color(&name_fg, &colors(t))) }),
        )
        .padding(MICRO_CAPSULE_PAD)
        .style(move |t: &Theme| {
            let tint = agent_color(&name_bg, &colors(t));
            container::Style {
                background: Some(Background::Color(alpha(tint, 0.15))),
                border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
                ..Default::default()
            }
        });
        r = r.push(with_tooltip(pill, &format!("Imported from {name}")));
    }
    r.into()
}

pub fn segmented<'a, T: Copy + PartialEq + 'a, M: Clone + 'a>(
    options: &[(T, Option<Icon>, &'a str)],
    current: T,
    msg: impl Fn(T) -> M,
) -> Element<'a, M> {
    let mut r = row![].spacing(XXS);
    for (value, i, label) in options.iter().copied() {
        let active = value == current;
        let mut content = row![].spacing(ICON_GAP).align_y(Alignment::Center);
        if let Some(i) = i {
            content = content.push(themed_icon(i, ICON_SMALL, move |c| if active { c.accent } else { c.muted }));
        }
        if !label.is_empty() {
            content = content.push(text(label).size(TEXT_SMALL).font(fonts::medium()));
        }
        r = r.push(button(content).padding(SMALL_BUTTON_PAD).style(segment_style(active)).on_press(msg(value)));
    }
    container(r)
        .padding(XXS)
        .style(|t: &Theme| {
            let c = colors(t);
            container::Style {
                background: Some(Background::Color(c.surface)),
                border: Border { radius: RADIUS_MEDIUM.into(), width: 1.0, color: c.border },
                ..Default::default()
            }
        })
        .into()
}

pub fn dot<'a, M: 'a>(pick: impl Fn(&Hearth) -> Color + 'a, size: f32) -> Element<'a, M> {
    container(Space::new().width(size).height(size))
        .style(move |t: &Theme| container::Style {
            background: Some(Background::Color(pick(&colors(t)))),
            border: Border { radius: (size / 2.0).into(), ..Border::default() },
            ..Default::default()
        })
        .into()
}

pub fn toast<'a, M: Clone + 'a>(
    kind: &str,
    message: &str,
    action_label: &str,
    on_action: Option<M>,
    dismiss: M,
) -> Element<'a, M> {
    let (ic, tone): (Icon, Tone) = match kind {
        "error" => (Icon::CircleAlert, |c| c.danger),
        "success" => (Icon::CircleCheck, |c| c.success),
        _ => (Icon::Info, |c| c.info),
    };
    let mut r = row![themed_icon(ic, ICON_SMALL, tone), text(message.to_owned()).size(TEXT_UI)].spacing(S).align_y(Alignment::Center);
    if !action_label.is_empty()
        && let Some(act) = on_action {
            r = r.push(small_button(action_label.to_owned(), secondary_style, Some(act)));
        }
    r = r.push(button(themed_icon(Icon::X, ICON_XS, |c| c.muted)).padding(2.0).style(ghost_style).on_press(dismiss));
    let pill = container(r).padding([S, M]).style(popover_style);
    container(pill)
        .center_x(Length::Fill)
        .align_bottom(Length::Fill)
        .padding(Padding { bottom: STATUS_BAR + M, ..Padding::ZERO })
        .into()
}

pub fn project_icon_tile<'a, M: 'a>(icon_view: &'a ProjectIconView, size: f32, images: &'a HashMap<String, image::Handle>) -> Element<'a, M> {
    if let Some(url) = icon_view.image_url.as_deref()
        && let Some(handle) = images.get(url) {
            return container(image(handle.clone()).width(size).height(size))
                .width(size)
                .height(size)
                .clip(true)
                .style(move |_| container::Style {
                    border: Border { radius: (size * 0.25).into(), ..Border::default() },
                    ..Default::default()
                })
                .into();
        }
    let color_key = icon_view.color.clone();
    let inner: Element<'a, M> = match icon_view.kind.as_str() {
        "emoji" => text(icon_view.text.clone()).size(size * 0.62).into(),
        "symbol" => {
            let sym = project_symbol(&icon_view.symbol);
            let k = color_key.clone();
            themed_icon(sym, size * 0.56, move |h| project_color(&k, h.dark))
        }
        _ => {
            let k = color_key.clone();
            text(icon_view.text.clone())
                .size((size * 0.44).max(9.0))
                .font(fonts::MONO_BOLD)
                .style(move |t: &Theme| text::Style { color: Some(project_color(&k, colors(t).dark)) })
                .into()
        }
    };
    container(inner)
        .width(size)
        .height(size)
        .center_x(size)
        .center_y(size)
        .style(move |t: &Theme| {
            let h = colors(t);
            let fg = project_color(&color_key, h.dark);
            container::Style {
                background: Some(Background::Color(alpha(fg, if h.dark { 0.16 } else { 0.11 }))),
                border: Border { radius: (size * 0.25).into(), ..Border::default() },
                ..Default::default()
            }
        })
        .into()
}

/// Renders `domovoi_core` syntax-highlighted `CodeSpan`s as an Iced `rich_text`.
pub fn code_spans_view<'a, M: 'a>(spans: &[CodeSpan], fallback: &str, h: &Hearth, size: f32) -> Element<'a, M> {
    if spans.is_empty() {
        return text(fallback.to_owned()).font(fonts::MONO).size(size).into();
    }
    let mut out = Vec::with_capacity(spans.len());
    for sp in spans {
        let mut s = span::<(), _>(sp.text.clone()).font(if sp.kind == "comment" { fonts::MONO_ITALIC } else { fonts::MONO });
        if let Some(c) = code_span_color(&sp.kind, h) {
            s = s.color(c);
        }
        out.push(s);
    }
    rich_text(out).size(size).into()
}

// ── Usage meters ──────────────────────────────────────────────────────

/// A horizontal bar `percent` full (0–100), with an optional tick at
/// `tick` (0: none), e.g. how far through a limit window the period is.
pub fn percent_bar<'a, M: 'a>(percent: u32, tick: u32, tone: Tone) -> Element<'a, M> {
    const H: f32 = 6.0;
    let p = percent.min(100) as u16;
    let track = |t: &Theme| container::Style {
        background: Some(Background::Color(colors(t).sunken)),
        border: Border { radius: (H / 2.0).into(), ..Border::default() },
        ..Default::default()
    };
    let mut fill = row![].height(H);
    if p > 0 {
        fill = fill.push(container(Space::new()).width(Length::FillPortion(p)).height(H).style(move |t: &Theme| container::Style {
            background: Some(Background::Color(tone(&colors(t)))),
            border: Border { radius: (H / 2.0).into(), ..Border::default() },
            ..Default::default()
        }));
    }
    if p < 100 {
        fill = fill.push(Space::new().width(Length::FillPortion(100 - p)));
    }
    let mut layers = iced::widget::stack![container(fill).width(Length::Fill).height(H).style(track)];
    if (1..100).contains(&tick) {
        let t = tick as u16;
        layers = layers.push(row![
            Space::new().width(Length::FillPortion(t)),
            container(Space::new()).width(2.0).height(H + 4.0).style(|t: &Theme| container::Style {
                background: Some(Background::Color(alpha(colors(t).text, 0.75))),
                ..Default::default()
            }),
            Space::new().width(Length::FillPortion(100 - t)),
        ]);
    }
    container(layers).height(H + 4.0).align_y(Alignment::Center).width(Length::Fill).into()
}

/// A limit window's tone: danger at 90 %, caution at `high` (75 %), else accent.
pub fn limit_tone(w: &domovoi_core::view::LimitWindowView) -> Tone {
    if w.percent >= 90 {
        |c| c.danger
    } else if w.high {
        |c| c.warning
    } else {
        |c| c.accent
    }
}

/// A provider's usage windows: how much is used, how far through its period
/// it is (the tick), when it refills and whether usage runs ahead of time.
pub fn limit_windows<'a, M: 'a>(windows: &'a [domovoi_core::view::LimitWindowView]) -> Element<'a, M> {
    let mut col = column![].spacing(M);
    for win in windows {
        let tone = limit_tone(win);
        let resets = match win.resets.as_str() {
            "" => String::new(),
            "now" => "Resets now".to_owned(),
            r => {
                let clock = super::time::local_clock(&win.resets_at);
                if clock.is_empty() { format!("Resets {r}") } else { format!("Resets {r} · {clock}") }
            }
        };
        let pace = match win.pace.as_str() {
            "ahead" => "Ahead of pace",
            "on" => "On pace",
            "under" => "Under pace",
            _ => "",
        };
        let details = [resets.as_str(), pace].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let mut c = column![
            row![
                text(&win.label).size(TEXT_UI).font(fonts::medium()).width(Length::Fill),
                text(format!("{}%", win.percent)).size(TEXT_UI).font(fonts::MONO).style(move |t: &Theme| text::Style {
                    color: Some(if win.high { tone(&colors(t)) } else { colors(t).muted }),
                }),
            ]
            .align_y(Alignment::Center),
            percent_bar(win.percent, win.elapsed_percent, tone),
        ]
        .spacing(XS);
        if !details.is_empty() {
            let warn = win.pace == "ahead" && win.high;
            c = c.push(text(details).size(TEXT_CAPTION).style(move |t: &Theme| text::Style { color: Some(if warn { tone(&colors(t)) } else { colors(t).muted }) }));
        }
        col = col.push(c);
    }
    col.into()
}

// ── Image tiles ───────────────────────────────────────────────────────

/// What a transcript image tile has to show.
#[derive(Clone, Copy)]
pub enum TileImage<'a> {
    Loaded(&'a image::Handle),
    Loading,
    Failed,
}

/// A clickable image thumbnail: cropped to fill, rounded, with a hover ring.
/// A failed one offers Retry; `more` covers it with "+N" (images not shown).
pub struct ImageTile<'a, M> {
    pub image: TileImage<'a>,
    pub width: f32,
    pub height: f32,
    pub name: &'a str,
    pub more: Option<usize>,
    pub selected: bool,
    pub on_press: Option<M>,
    pub on_right_press: Option<M>,
}

impl<'a, M: Clone + 'a> ImageTile<'a, M> {
    pub fn view(self) -> Element<'a, M> {
        let (w, h) = (self.width, self.height);
        let small = w.min(h) < 64.0;
        let body: Element<'a, M> = match self.image {
            TileImage::Loaded(handle) => image(handle.clone())
                .width(w)
                .height(h)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(RADIUS_CHIP)
                .into(),
            TileImage::Loading => container(themed_icon(Icon::Image, ICON, |c| c.faint)).center(Length::Fixed(w)).height(h).into(),
            TileImage::Failed => {
                let mut col = column![themed_icon(Icon::RefreshCw, ICON_SMALL, |c| c.muted)].spacing(XXS).align_x(Alignment::Center);
                if !small {
                    col = col.push(muted("Retry", TEXT_CAPTION));
                }
                container(col).center(Length::Fixed(w)).height(h).into()
            }
        };
        let body: Element<'a, M> = match self.more {
            Some(n) if n > 0 => iced::widget::stack![
                body,
                container(text(format!("+{n}")).size(TEXT_TITLE).font(fonts::semibold()).style(|_| text::Style { color: Some(Color::WHITE) }))
                    .center(Length::Fixed(w))
                    .height(h)
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color { a: 0.5, ..Color::BLACK })),
                        border: Border { radius: RADIUS_CHIP.into(), ..Border::default() },
                        ..Default::default()
                    }),
            ]
            .into(),
            _ => body,
        };
        let selected = self.selected;
        let tile = button(body).padding(0).width(w).height(h).on_press_maybe(self.on_press).style(move |t: &Theme, status| {
            let c = colors(t);
            let ring = if selected {
                c.accent
            } else {
                match status {
                    button::Status::Hovered | button::Status::Pressed => alpha(c.accent, 0.6),
                    _ => c.border,
                }
            };
            button::Style {
                background: Some(Background::Color(alpha(c.muted, 0.10))),
                text_color: c.text,
                border: Border { radius: RADIUS_CHIP.into(), width: if selected { 2.0 } else { 1.0 }, color: ring },
                ..Default::default()
            }
        });
        let tile: Element<'a, M> = match self.on_right_press {
            Some(m) => mouse_area(tile).on_right_press(m).into(),
            None => tile.into(),
        };
        let tip = match self.image {
            TileImage::Failed => format!("{} — couldn’t load", self.name),
            _ => self.name.to_owned(),
        };
        with_tooltip(tile, &tip)
    }
}

// ── Ellipsized single-line text ───────────────────────────────────────

/// Colour choice for [`EllipsizedText`].
#[derive(Clone, Copy)]
enum EllipsizedColor {
    Default,
    Muted,
    Faint,
    Tone(Tone),
}

/// Single-line text that measures against its layout width and truncates cleanly
/// with a trailing `…` instead of scissor-clipping mid-character. Reports the
/// full source string to `operate` so UI tests and accessibility queries still
/// see the unclipped text.
pub struct EllipsizedText<'a> {
    content: Cow<'a, str>,
    size: f32,
    font: Option<iced::Font>,
    color: EllipsizedColor,
    width: Length,
}

pub fn ellipsized<'a>(content: impl Into<Cow<'a, str>>, size: f32) -> EllipsizedText<'a> {
    EllipsizedText {
        content: content.into(),
        size,
        font: None,
        color: EllipsizedColor::Default,
        width: Length::Fill,
    }
}

#[allow(dead_code)]
impl<'a> EllipsizedText<'a> {
    pub fn font(mut self, font: iced::Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn muted(mut self) -> Self {
        self.color = EllipsizedColor::Muted;
        self
    }

    pub fn faint(mut self) -> Self {
        self.color = EllipsizedColor::Faint;
        self
    }

    pub fn colored(mut self, tone: Tone) -> Self {
        self.color = EllipsizedColor::Tone(tone);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

struct EllipsizedState<P: adv_text::Paragraph> {
    source: String,
    max_width: f32,
    size: f32,
    font: P::Font,
    paragraph: adv_text::paragraph::Plain<P>,
}

impl<P: adv_text::Paragraph> Default for EllipsizedState<P> {
    fn default() -> Self {
        Self {
            source: String::new(),
            max_width: -1.0,
            size: 0.0,
            font: P::default().font(),
            paragraph: adv_text::paragraph::Plain::default(),
        }
    }
}

fn shape_single_line(content: &str, size: f32, font: iced::Font, bounds: Size) -> adv_text::Text<&str, iced::Font> {
    adv_text::Text {
        content,
        bounds,
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Auto,
        wrapping: text::Wrapping::None,
    }
}

impl<'a, M, Renderer> Widget<M, Theme, Renderer> for EllipsizedText<'a>
where
    Renderer: adv_text::Renderer<Font = iced::Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<EllipsizedState<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(EllipsizedState::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<EllipsizedState<Renderer::Paragraph>>();
        let font = self.font.unwrap_or_else(|| renderer.default_font());
        let max_width = limits.max().width;
        let max_height = limits.max().height;
        let unchanged = state.source == self.content.as_ref()
            && (state.max_width - max_width).abs() < 0.25
            && (state.size - self.size).abs() < f32::EPSILON
            && state.font == font;

        if !unchanged {
            state.source.clear();
            state.source.push_str(self.content.as_ref());
            state.max_width = max_width;
            state.size = self.size;
            state.font = font;

            let full = Renderer::Paragraph::with_text(shape_single_line(&state.source, self.size, font, Size::INFINITE));
            let display: Cow<'_, str> = if !max_width.is_finite() || full.min_width() <= max_width + 0.5 || state.source.is_empty() {
                Cow::Borrowed(state.source.as_str())
            } else {
                let boundaries: Vec<usize> = state.source.char_indices().map(|(i, _)| i).collect();
                let mut lo = 0usize;
                let mut hi = boundaries.len().saturating_sub(1);
                let mut best = String::from("…");
                while lo < hi {
                    let mid = (lo + hi).div_ceil(2);
                    let prefix = state.source[..boundaries[mid]].trim_end();
                    let candidate = format!("{prefix}…");
                    let probe = Renderer::Paragraph::with_text(shape_single_line(&candidate, self.size, font, Size::INFINITE));
                    if probe.min_width() <= max_width {
                        best = candidate;
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                Cow::Owned(best)
            };

            let target_bounds = Size::new(if max_width.is_finite() { max_width } else { f32::INFINITY }, max_height);
            let _ = state.paragraph.update(shape_single_line(display.as_ref(), self.size, font, target_bounds));
        }

        let min = state.paragraph.min_bounds();
        let height = if min.height > 0.0 { min.height } else { self.size * 1.3 };
        let width = match self.width {
            Length::Fill | Length::FillPortion(_) if max_width.is_finite() => max_width,
            Length::Fixed(w) => w.min(max_width),
            _ => min.width.min(max_width),
        };
        layout::Node::new(limits.resolve(self.width, Length::Shrink, Size::new(width, height)))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if self.content.is_empty() {
            return;
        }
        let bounds = layout.bounds();
        let Some(clip) = viewport.intersection(&bounds) else {
            return;
        };
        let state = tree.state.downcast_ref::<EllipsizedState<Renderer::Paragraph>>();
        let c = colors(theme);
        let color = match self.color {
            EllipsizedColor::Default => style.text_color,
            EllipsizedColor::Muted => c.muted,
            EllipsizedColor::Faint => c.faint,
            EllipsizedColor::Tone(pick) => pick(&c),
        };
        let anchor = bounds.anchor(state.paragraph.min_bounds(), state.paragraph.align_x(), state.paragraph.align_y());
        renderer.fill_paragraph(state.paragraph.raw(), anchor, color, clip);
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        operation.text(None, layout.bounds(), self.content.as_ref());
    }
}

impl<'a, M: 'a, Renderer> From<EllipsizedText<'a>> for Element<'a, M, Theme, Renderer>
where
    Renderer: adv_text::Renderer<Font = iced::Font> + 'a,
{
    fn from(w: EllipsizedText<'a>) -> Self {
        Element::new(w)
    }
}
