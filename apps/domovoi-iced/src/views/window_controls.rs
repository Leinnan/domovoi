//! Drawn window chrome (Windows and Linux without a system title bar):
//! minimize, maximize/restore and close at the top bar's trailing edge, and
//! resize areas along the window edges.

use iced::widget::{Space, button, column, container, hover, mouse_area, row};
use iced::window::Direction;
use iced::{Background, Border, Color, Element, Length, Theme, mouse};

use crate::app::{App, Message};
use crate::ui::icons::Icon;
use crate::ui::theme::{alpha, colors};
use crate::ui::tokens::*;
use crate::ui::widgets as w;

/// Caption button width (the Windows 11 size).
const BUTTON_W: f32 = 46.0;
/// Windows' close-button red, and its pressed shade.
const CLOSE_HOVER: Color = Color::from_rgb(0.769, 0.169, 0.110);
const CLOSE_PRESSED: Color = Color::from_rgb(0.784, 0.247, 0.192);
/// How far into the window an edge still resizes it.
const EDGE: f32 = 5.0;

fn caption_style(close: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t: &Theme, status: button::Status| {
        let c = colors(t);
        let bg = match (close, status) {
            (true, button::Status::Pressed) => CLOSE_PRESSED,
            (true, _) => CLOSE_HOVER,
            (false, button::Status::Hovered) => alpha(c.text, HOVER_A),
            (false, button::Status::Pressed) => alpha(c.text, PRESSED_A),
            _ => Color::TRANSPARENT,
        };
        button::Style { background: Some(Background::Color(bg)), border: Border::default(), ..Default::default() }
    }
}

fn caption_button<'a>(glyph: Element<'a, Message>, close: bool, msg: Message) -> Element<'a, Message> {
    button(container(glyph).center(Length::Fill)).width(BUTTON_W).height(TOP_BAR).padding(0).style(caption_style(close)).on_press(msg).into()
}

fn caption<'a>(icon: Icon, msg: Message) -> Element<'a, Message> {
    caption_button(w::themed_icon(icon, ICON_SMALL, |c| c.text), false, msg)
}

/// Close turns red with a white glyph under the pointer, as on Windows.
fn close_caption<'a>() -> Element<'a, Message> {
    hover(
        caption(Icon::X, Message::CloseRequested),
        caption_button(w::themed_icon(Icon::X, ICON_SMALL, |_| Color::WHITE), true, Message::CloseRequested),
    )
}

/// Minimize, maximize/restore and close, flush with the window's top-right corner.
pub fn buttons(app: &App) -> Element<'static, Message> {
    row![
        caption(Icon::Minus, Message::WindowMinimize),
        // Restore shows two squares (as Windows does), maximize one.
        caption(if app.maximized { Icon::Copy } else { Icon::Square }, Message::WindowToggleMaximize),
        close_caption(),
    ]
    .into()
}

fn edge<'a>(width: Length, height: Length, direction: Direction, cursor: mouse::Interaction) -> Element<'a, Message> {
    mouse_area(Space::new().width(width).height(height)).on_press(Message::WindowResizeEdge(direction)).interaction(cursor).into()
}

/// A layer of thin resize areas around the window; the middle passes the
/// pointer through to the app.
pub fn resize_edges<'a>() -> Element<'a, Message> {
    use mouse::Interaction::{ResizingDiagonallyDown as Nwse, ResizingDiagonallyUp as Nesw, ResizingHorizontally as Ew, ResizingVertically as Ns};
    let e = Length::Fixed(EDGE);
    column![
        row![
            edge(e, e, Direction::NorthWest, Nwse),
            edge(Length::Fill, e, Direction::North, Ns),
            edge(e, e, Direction::NorthEast, Nesw),
        ],
        row![
            edge(e, Length::Fill, Direction::West, Ew),
            Space::new().width(Length::Fill).height(Length::Fill),
            edge(e, Length::Fill, Direction::East, Ew),
        ]
        .height(Length::Fill),
        row![
            edge(e, e, Direction::SouthWest, Nesw),
            edge(Length::Fill, e, Direction::South, Ns),
            edge(e, e, Direction::SouthEast, Nwse),
        ],
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
