//! A cell renderer for the shared host's VT screen, with input sent through
//! the core so terminal ownership, resize and reconnect keep the same rules.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;

use domovoi_core::Event;
use domovoi_core::view::{TerminalPanelView, TerminalScreenView, TerminalTabView};
use domovoi_desktop_host::palette::xterm_rgb;
use raven::*;
use unicode_width::UnicodeWidthStr;

use super::ui::Action;
use super::widgets::*;

const FONT_SIZE: f32 = 13.0;
const ROW_HEIGHT: f32 = 18.0;
const PAD: f32 = 8.0;
const BG: u32 = 0x141820;
const FG: u32 = 0xe9edf4;

pub struct Terminal {
    pub root: Rid,
    toolbar: Rid,
    screen_box: Rid,
    left: Canvas,
    right: Canvas,
    notice: Rid,
    jump_to_live: Rid,
    remembered: Option<Toolbar>,
    layout: Option<bool>,
    split_percent: Option<u32>,
    active: Option<String>,
    rename: Option<(String, Rid)>,
}

#[derive(PartialEq, Eq)]
struct Toolbar {
    tabs: Vec<TerminalTabView>,
    can_rename: bool,
    has_thread: bool,
    watching: bool,
    exited: bool,
    layout: Option<bool>,
}

impl Terminal {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 7.0));
        let toolbar = add(root, panel(R_WIDGET_VBOX, 6.0));
        let status = add(root, panel(R_WIDGET_HBOX, 6.0));
        let notice = fill(status, label("", 12.0, false));
        class(notice, "meta");
        let jump_to_live = add(
            status,
            button(
                "Jump to live",
                R_BUTTON_DEFAULT,
                actions,
                Action::TerminalJumpToLive,
            ),
        );
        class(jump_to_live, "btn-secondary btn-pill");
        visible(jump_to_live, false);
        let screen_box = fill(root, unsafe { Rwidget_create(R_WIDGET_SPLITTER) });
        let left = Canvas::new(screen_box, actions, Dialect::Panel);
        let right = Canvas::new(screen_box, actions, Dialect::Panel);
        visible(right.widget, false);
        Self {
            root,
            toolbar,
            screen_box,
            left,
            right,
            notice,
            jump_to_live,
            remembered: None,
            layout: None,
            split_percent: None,
            active: None,
            rename: None,
        }
    }

    pub fn update(&mut self, view: &TerminalPanelView, has_thread: bool, actions: &Actions) {
        let layout = view.split.as_ref().map(|split| split.stacked);
        let active = view.active.as_ref();
        let next_active = active.map(|screen| screen.id.clone());
        let active_changed = self.active != next_active;
        if active_changed {
            self.rename = None;
        }
        self.active = next_active;
        let next = Toolbar {
            tabs: view.tabs.clone(),
            can_rename: view.can_rename,
            has_thread,
            watching: active.is_some_and(|screen| screen.watching),
            exited: active.is_some_and(|screen| screen.exited),
            layout,
        };
        if self.remembered.as_ref() != Some(&next) {
            self.build_toolbar(&next, actions);
            self.remembered = Some(next);
        }
        let status = match active {
            None if has_thread => "Open a terminal in this conversation's workspace.".to_owned(),
            None => "Open a conversation to use its terminal.".to_owned(),
            Some(screen) if screen.scrollback_offset > 0 => {
                format!(
                    "{} of {} lines back",
                    screen.scrollback_offset,
                    screen.scrollback_max.max(screen.scrollback_offset)
                )
            }
            Some(screen) if screen.exited && screen.has_saved_screen => {
                "Saved screen · process exited".into()
            }
            Some(screen) if screen.exited && screen.restored => "Ended after server restart".into(),
            Some(screen) if screen.watching => "Watching · use Interact to send input".into(),
            Some(screen) => screen.status.clone(),
        };
        set_label(self.notice, &status);
        visible(self.notice, !status.is_empty());
        visible(
            self.jump_to_live,
            active.is_some_and(|screen| screen.scrollback_offset != 0),
        );
        visible(self.screen_box, active.is_some());
        if layout != self.layout {
            unsafe {
                Rsplitter_set_orientation(
                    self.screen_box,
                    if layout == Some(true) {
                        R_VERTICAL
                    } else {
                        R_HORIZONTAL
                    },
                )
            };
            visible(self.right.widget, layout.is_some());
            self.layout = layout;
        }
        let percent = view.split.as_ref().map(|split| split.percent);
        if percent != self.split_percent {
            self.split_percent = percent;
            if let Some(percent) = percent {
                unsafe {
                    Rslot_set_fill(self.left.widget, percent as f32);
                    Rslot_set_fill(self.right.widget, 100_u32.saturating_sub(percent) as f32);
                }
            }
        }
        let (left, right) = view.split.as_ref().map_or((active, None), |split| {
            (Some(&split.left), Some(&split.right))
        });
        self.left.update(left, self.active.as_deref());
        self.right.update(right, self.active.as_deref());
        if active_changed {
            self.focus();
        }
    }

    fn build_toolbar(&mut self, view: &Toolbar, actions: &Actions) {
        let saved_rename = self
            .rename
            .take()
            .map(|(id, field)| (id, input_text(field)));
        unsafe { Rwidget_clear_children(self.toolbar) };
        let header = add(self.toolbar, panel(R_WIDGET_HBOX, 8.0));
        let combo = add(header, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        combo_items(
            combo,
            view.tabs.iter().map(|tab| &tab.label),
            view.tabs.iter().position(|tab| tab.active),
        );
        on_combo(combo, actions, Action::SelectTerminal);
        visible(combo, !view.tabs.is_empty());
        let new = add(
            header,
            button(
                "+ New",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::NewTerminal),
            ),
        );
        class(new, "btn-primary");
        enabled(new, view.has_thread);
        if let Some(tab) = view.tabs.iter().find(|tab| tab.active) {
            let modes_box = add(header, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(modes_box, "segmented");
            unsafe {
                Rborder_set_padding(modes_box, 2.0, 2.0, 2.0, 2.0);
                Rslot_set_valign(modes_box, R_VALIGN_CENTER);
            }
            outline_from_theme(modes_box, 1.0);
            let modes = add(modes_box, panel(R_WIDGET_HBOX, 2.0));
            for (name, mode, selected) in [
                ("Single", "single", view.layout.is_none()),
                ("Side by side", "sideBySide", view.layout == Some(false)),
                ("Stacked", "stacked", view.layout == Some(true)),
            ] {
                let btn = add(
                    modes,
                    button(
                        name,
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::SetTerminalSplit { mode: mode.into() }),
                    ),
                );
                class(
                    btn,
                    if selected {
                        "segment active"
                    } else {
                        "segment"
                    },
                );
            }
            fill(header, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            if view.exited {
                let reopen = add(
                    header,
                    button(
                        "Open fresh shell",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::ReopenTerminal),
                    ),
                );
                class(reopen, "btn-secondary");
            } else {
                let watch = add(
                    header,
                    button(
                        if view.watching { "Interact" } else { "Watch" },
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::SetTerminalWatch {
                            watching: !view.watching,
                        }),
                    ),
                );
                class(watch, "btn-secondary");
            }
            let copy = add(
                header,
                button("Copy", R_BUTTON_DEFAULT, actions, Action::TerminalCopy),
            );
            class(copy, "chip");
            if !view.watching && !view.exited {
                let paste = add(
                    header,
                    button("Paste", R_BUTTON_DEFAULT, actions, Action::TerminalPaste),
                );
                class(paste, "chip");
                let clear = add(
                    header,
                    button(
                        "Clear",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::ClearTerminal),
                    ),
                );
                class(clear, "chip");
            }
            if view.can_rename {
                let rename = add(
                    header,
                    button("Rename…", R_BUTTON_DEFAULT, actions, Action::RenameTerminal),
                );
                class(rename, "chip");
            }
            let close = Event::CloseTerminal {
                terminal_id: tab.id.clone(),
            };
            let action = if tab.running {
                Action::Confirm {
                    title: "Close terminal?".into(),
                    detail: "The running shell and its processes will stop.".into(),
                    event: Box::new(close),
                }
            } else {
                Action::core(close)
            };
            let close_btn = add(header, button("Close", R_BUTTON_DEFAULT, actions, action));
            class(close_btn, "chip danger");
            if let Some((id, draft)) = saved_rename.filter(|(id, _)| id == &tab.id) {
                self.begin_rename(&id, &draft, actions);
            }
        }
    }

    pub fn begin_rename(&mut self, id: &str, name: &str, actions: &Actions) {
        if self.rename.is_some() {
            return;
        }
        let row = add(self.toolbar, panel(R_WIDGET_HBOX, 8.0));
        let field = fill(row, input("Terminal name", name));
        add(
            row,
            button(
                "Save name",
                R_BUTTON_PRIMARY,
                actions,
                Action::SaveTerminalName,
            ),
        );
        add(
            row,
            button("Cancel", R_BUTTON_FLAT, actions, Action::CancelTerminalName),
        );
        self.rename = Some((id.into(), field));
        unsafe { Rwidget_focus(field) };
    }

    pub fn rename_value(&self) -> Option<String> {
        let (id, field) = self.rename.as_ref()?;
        if self.active.as_ref() != Some(id) {
            return None;
        }
        let value = input_text(*field).trim().to_owned();
        (!value.is_empty()).then_some(value)
    }

    pub fn cancel_rename(&mut self) {
        if let Some((_, field)) = self.rename.take() {
            unsafe { Rwidget_destroy(Rwidget_get_parent(field)) };
        }
    }

    pub fn focus(&self) {
        if let Some(canvas) = [&self.left, &self.right]
            .into_iter()
            .find(|canvas| canvas.state.borrow().selected)
        {
            unsafe { Rwidget_focus(canvas.widget) };
        }
    }

    pub fn resize_events(&mut self) -> Vec<Event> {
        let split = self.layout.is_some();
        [&mut self.left, &mut self.right]
            .into_iter()
            .filter_map(|canvas| {
                canvas.resize_event(if split {
                    ResizeTarget::Split
                } else {
                    ResizeTarget::Panel
                })
            })
            .collect()
    }

    pub fn divider_position(&self) -> Option<Event> {
        let stacked = self.layout?;
        let extent = |widget| {
            let (mut width, mut height) = (0.0, 0.0);
            unsafe {
                Rwidget_get_rect(
                    widget,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut width,
                    &mut height,
                )
            };
            if stacked { height } else { width }
        };
        let first = extent(self.left.widget);
        let second = extent(self.right.widget);
        if first <= 0.0 || second <= 0.0 {
            return None;
        }
        let percent = (first / (first + second) * 100.0).round().clamp(15.0, 85.0) as u32;
        (self.split_percent != Some(percent)).then_some(Event::ResizeTerminalSplit { percent })
    }
}

/// One terminal's screen, drawn cell by cell. Shared with the host
/// workspace pane, which embeds one for its selected terminal.
pub(crate) struct Canvas {
    widget: Rid,
    state: Box<RefCell<Screen>>,
    last_size: Option<(u32, u32)>,
}

struct Screen {
    view: Option<TerminalScreenView>,
    actions: Actions,
    dialect: Dialect,
    font: Rid,
    cell_width: f32,
    selected: bool,
    focused: bool,
    wheel: f32,
}

/// Which grid a canvas reports its size to.
pub(crate) enum ResizeTarget {
    /// The active terminal of the thread panel.
    Panel,
    /// One pane of a split.
    Split,
    /// A terminal of the host's workspace.
    Workspace,
}

/// Which feature a canvas types into: the thread panel or the host's
/// workspace. The keyboard and wheel speak the dialect of their canvas.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    Panel,
    Workspace,
}

impl Canvas {
    pub(crate) fn new(parent: Rid, actions: &Actions, dialect: Dialect) -> Self {
        let widget = fill(parent, unsafe { Rwidget_create(R_WIDGET_CUSTOM) });
        let font = unsafe { Rfont_get_monospace() };
        let mut cell_width = 8.0;
        unsafe {
            Rfont_measure_text(
                font,
                FONT_SIZE,
                c"M".as_ptr(),
                &mut cell_width,
                ptr::null_mut(),
            )
        };
        let mut state = Box::new(RefCell::new(Screen {
            view: None,
            actions: actions.clone(),
            dialect,
            font,
            cell_width: cell_width.max(1.0),
            selected: false,
            focused: false,
            wheel: 0.0,
        }));
        let context = (&mut *state as *mut RefCell<Screen>).cast::<c_void>();
        unsafe {
            Rwidget_set_focusable(widget, 1);
            Rwidget_set_accessible_name(widget, c"Terminal screen".as_ptr());
            Rcustom_set_paint_callback(widget, Some(paint), context);
            Rwidget_set_event_callback(widget, Some(canvas_event), context);
        }
        Self {
            widget,
            state,
            last_size: None,
        }
    }

    pub(crate) fn update(&mut self, screen: Option<&TerminalScreenView>, selected: Option<&str>) {
        let mut state = self.state.borrow_mut();
        let is_selected = screen.is_some_and(|screen| Some(screen.id.as_str()) == selected);
        if state.view.as_ref() == screen && state.selected == is_selected {
            return;
        }
        if state.view.as_ref().map(|view| &view.id) != screen.map(|screen| &screen.id) {
            self.last_size = None;
        }
        state.view = screen.cloned();
        state.selected = is_selected;
        drop(state);
        unsafe { Rwidget_invalidate(self.widget) };
    }

    /// The widget to focus when the pane takes the keyboard.
    pub(crate) fn widget(&self) -> Rid {
        self.widget
    }

    /// The grid to ask for, when the drawn size and the widget differ.
    pub(crate) fn resize_event(&mut self, target: ResizeTarget) -> Option<Event> {
        let state = self.state.borrow();
        let Some(screen) = state
            .view
            .as_ref()
            .filter(|screen| !screen.watching && !screen.exited)
        else {
            self.last_size = None;
            return None;
        };
        let (mut width, mut height) = (0.0, 0.0);
        unsafe {
            Rwidget_get_rect(
                self.widget,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut width,
                &mut height,
            )
        };
        if width <= 2.0 * PAD || height <= 2.0 * PAD {
            return None;
        }
        let rows = ((height - 2.0 * PAD) / ROW_HEIGHT)
            .floor()
            .clamp(2.0, 500.0) as u32;
        let cols = ((width - 2.0 * PAD) / state.cell_width)
            .floor()
            .clamp(10.0, 1000.0) as u32;
        if self.last_size.replace((rows, cols)) == Some((rows, cols))
            || (rows, cols) == (screen.rows, screen.cols)
        {
            return None;
        }
        Some(match target {
            ResizeTarget::Panel => Event::TerminalResize { rows, cols },
            ResizeTarget::Split => Event::TerminalPaneResize {
                terminal_id: screen.id.clone(),
                rows,
                cols,
            },
            ResizeTarget::Workspace => Event::WorkspaceResize {
                terminal_id: screen.id.clone(),
                rows,
                cols,
            },
        })
    }
}

fn color(rgb: u32) -> (f32, f32, f32) {
    (
        ((rgb >> 16) & 255) as f32 / 255.0,
        ((rgb >> 8) & 255) as f32 / 255.0,
        (rgb & 255) as f32 / 255.0,
    )
}

unsafe extern "C" fn paint(
    _: Rid,
    painter: *mut RPainter,
    width: f32,
    height: f32,
    context: *mut c_void,
) {
    // Raven builds the draw list on the UI thread. The state belongs to this canvas.
    let state = unsafe { &*context.cast::<RefCell<Screen>>() }.borrow();
    let (r, g, b) = color(BG);
    unsafe { Rdraw_rect(painter, 0.0, 0.0, width, height, 5.0, r, g, b, 1.0) };
    let Some(screen) = &state.view else {
        return;
    };
    unsafe { Rdraw_push_clip_rect(painter, 0.0, 0.0, width, height) };
    for (row, line) in screen.lines.iter().enumerate() {
        let y = PAD + row as f32 * ROW_HEIGHT;
        if y >= height {
            break;
        }
        let mut x = PAD;
        for span in &line.spans {
            if x >= width {
                break;
            }
            let cells = span.text.width() as f32 * state.cell_width;
            let fg = xterm_rgb(span.fg).unwrap_or(FG);
            let bg = xterm_rgb(span.bg).unwrap_or(BG);
            let (fg, bg) = if span.inverse { (bg, fg) } else { (fg, bg) };
            if bg != BG {
                let (r, g, b) = color(bg);
                unsafe { Rdraw_rect(painter, x, y, cells, ROW_HEIGHT, 0.0, r, g, b, 1.0) };
            }
            let (r, g, b) = color(fg);
            let font = match (span.bold, span.italic) {
                (true, true) => unsafe { Rfont_get_variant(state.font, R_FONT_BOLD_ITALIC) },
                (true, false) => unsafe { Rfont_get_variant(state.font, R_FONT_BOLD) },
                (false, true) => unsafe { Rfont_get_variant(state.font, R_FONT_ITALIC) },
                _ => state.font,
            };
            unsafe {
                Rdraw_text(
                    painter,
                    font,
                    FONT_SIZE,
                    x,
                    y + 1.0,
                    string(&span.text).as_ptr(),
                    r,
                    g,
                    b,
                    1.0,
                );
                if span.underline {
                    Rdraw_rect(
                        painter,
                        x,
                        y + ROW_HEIGHT - 2.0,
                        cells,
                        1.0,
                        0.0,
                        r,
                        g,
                        b,
                        1.0,
                    );
                }
            }
            x += cells;
        }
    }
    if screen.cursor_visible && state.selected && !screen.exited && screen.scrollback_offset == 0 {
        let x = PAD + screen.cursor_col as f32 * state.cell_width;
        let y = PAD + screen.cursor_row as f32 * ROW_HEIGHT;
        unsafe {
            Rdraw_rect_outline(
                painter,
                x,
                y,
                state.cell_width,
                ROW_HEIGHT,
                0.0,
                1.0,
                0.84,
                0.9,
                0.99,
                if state.focused { 1.0 } else { 0.45 },
            )
        };
    }
    unsafe { Rdraw_pop_clip_rect(painter) };
}

unsafe extern "C" fn canvas_event(widget: Rid, event: *const REvent, context: *mut c_void) -> i32 {
    let event = unsafe { &*event };
    let state = unsafe { &*context.cast::<RefCell<Screen>>() };
    if event.type_ == R_EVENT_MOUSE_DOWN {
        // Raven can immediately send a nested focus event, so release state first.
        let (terminal_id, dialect) = {
            let state = state.borrow();
            (
                state.view.as_ref().map(|view| view.id.clone()),
                state.dialect,
            )
        };
        if let Some(terminal_id) = terminal_id {
            unsafe { Rwidget_focus(widget) };
            let state = state.borrow();
            if !state.selected {
                let select = match dialect {
                    Dialect::Panel => Event::SelectTerminal { terminal_id },
                    Dialect::Workspace => Event::WorkspaceSelect { terminal_id },
                };
                state.actions.borrow_mut().push(Action::core(select));
            }
            return 1;
        }
    }
    let mut state = state.borrow_mut();
    if matches!(event.type_, R_EVENT_FOCUS_GAINED | R_EVENT_FOCUS_LOST) {
        state.focused = event.type_ == R_EVENT_FOCUS_GAINED;
        unsafe { Rwidget_invalidate(widget) };
        return 0;
    }
    if !state.selected {
        return 0;
    }
    if event.type_ == R_EVENT_MOUSE_WHEEL {
        state.wheel += event.wheel_y
            * if event.wheel_precise != 0 {
                48.0 / ROW_HEIGHT
            } else {
                3.0
            };
        let lines = state.wheel.trunc() as i32;
        state.wheel -= lines as f32;
        if lines != 0 {
            let scroll = match state.dialect {
                Dialect::Panel => Event::TerminalScroll { lines },
                Dialect::Workspace => Event::WorkspaceScroll { lines },
            };
            state.actions.borrow_mut().push(Action::core(scroll));
        }
        return 1;
    }
    let writable = state
        .view
        .as_ref()
        .is_some_and(|view| !view.exited && !view.watching);
    let dialect = state.dialect;
    let action = keyboard_action(event, writable, dialect);
    if let Some(action) = action {
        state.actions.borrow_mut().push(action);
        return 1;
    }
    0
}

fn keyboard_action(event: &REvent, writable: bool, dialect: Dialect) -> Option<Action> {
    let key_event: fn(&str, String, bool, bool) -> Event = match dialect {
        Dialect::Panel => |key: &str, text: String, ctrl: bool, alt: bool| Event::TerminalKey {
            key: key.into(),
            text,
            ctrl,
            alt,
        },
        Dialect::Workspace => {
            |key: &str, text: String, ctrl: bool, alt: bool| Event::WorkspaceKey {
                key: key.into(),
                text,
                ctrl,
                alt,
            }
        }
    };
    let paste = match dialect {
        Dialect::Panel => Action::TerminalPaste,
        Dialect::Workspace => Action::HostTerminalPaste,
    };
    let ctrl = event.modifiers & R_MOD_CTRL as u32 != 0;
    let alt = event.modifiers & R_MOD_ALT as u32 != 0;
    let shift = event.modifiers & R_MOD_SHIFT as u32 != 0;
    // Control belongs to the shell; copy and paste outside a Mac add Shift.
    let command = if cfg!(target_os = "macos") {
        event.modifiers & R_MOD_SUPER as u32 != 0
    } else {
        ctrl && shift
    };
    if event.type_ == R_EVENT_KEY_DOWN && command {
        return match event.key {
            R_KEY_C => Some(Action::TerminalCopy),
            R_KEY_V if writable => Some(paste),
            _ => None,
        };
    }
    if !writable {
        return None;
    }
    let (key, text) = match event.type_ {
        R_EVENT_TEXT if !command && !ctrl => {
            let char = char::from_u32(event.codepoint).filter(|char| !char.is_control())?;
            ("char", char.to_string())
        }
        R_EVENT_KEY_DOWN => {
            let key = match event.key {
                R_KEY_ENTER | R_KEY_KP_ENTER => "enter",
                R_KEY_TAB if shift => "backtab",
                R_KEY_TAB => "tab",
                R_KEY_BACKSPACE => "backspace",
                R_KEY_ESCAPE => "escape",
                R_KEY_UP => "up",
                R_KEY_DOWN => "down",
                R_KEY_LEFT => "left",
                R_KEY_RIGHT => "right",
                R_KEY_HOME => "home",
                R_KEY_END => "end",
                R_KEY_PAGE_UP => "pageup",
                R_KEY_PAGE_DOWN => "pagedown",
                R_KEY_DELETE => "delete",
                _ if ctrl && (R_KEY_A..=R_KEY_Z).contains(&event.key) => {
                    let char = char::from_u32(u32::try_from(event.key).ok()?)?.to_ascii_lowercase();
                    return Some(Action::core(key_event("char", char.to_string(), ctrl, alt)));
                }
                _ => return None,
            };
            (key, String::new())
        }
        _ => return None,
    };
    Some(Action::core(key_event(key, text, ctrl, alt)))
}

pub fn copy_screen(screen: &TerminalScreenView) {
    let mut lines: Vec<String> = screen
        .lines
        .iter()
        .map(|line| {
            let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
            text.trim_end().to_owned()
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    unsafe { Rclipboard_set_text(string(&lines.join("\n")).as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_event(kind: REventType, key: RKey, codepoint: u32, modifiers: RModifier) -> REvent {
        // REvent is a C struct of integers and floating-point values.
        let mut event: REvent = unsafe { std::mem::zeroed() };
        event.type_ = kind;
        event.key = key;
        event.codepoint = codepoint;
        event.modifiers = modifiers as u32;
        event
    }

    #[test]
    fn terminal_keyboard_separates_interrupt_copy_and_unicode_input() {
        let ctrl_c = key_event(R_EVENT_KEY_DOWN, R_KEY_C, 0, R_MOD_CTRL);
        assert!(
            matches!(keyboard_action(&ctrl_c, true, Dialect::Panel), Some(Action::Core(event)) if *event == Event::TerminalKey {
                key: "char".into(), text: "c".into(), ctrl: true, alt: false,
            })
        );
        let copy = if cfg!(target_os = "macos") {
            R_MOD_SUPER
        } else {
            R_MOD_CTRL | R_MOD_SHIFT
        };
        let cmd_c = key_event(R_EVENT_KEY_DOWN, R_KEY_C, 0, copy);
        assert!(matches!(
            keyboard_action(&cmd_c, false, Dialect::Panel),
            Some(Action::TerminalCopy)
        ));
        let letter = key_event(R_EVENT_TEXT, R_KEY_UNKNOWN, 'ż' as u32, 0);
        assert!(
            matches!(keyboard_action(&letter, true, Dialect::Panel), Some(Action::Core(event)) if *event == Event::TerminalKey {
                key: "char".into(), text: "ż".into(), ctrl: false, alt: false,
            })
        );
        assert!(keyboard_action(&letter, false, Dialect::Panel).is_none());
        // The workspace's canvas speaks the workspace dialect.
        assert!(
            matches!(keyboard_action(&letter, true, Dialect::Workspace), Some(Action::Core(event)) if *event == Event::WorkspaceKey {
                key: "char".into(), text: "ż".into(), ctrl: false, alt: false,
            })
        );
    }
}
