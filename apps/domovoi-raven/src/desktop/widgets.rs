//! Raven retains callbacks until their widgets are destroyed. The callbacks
//! only queue intents. The main loop processes them outside Raven's dispatch.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::rc::Rc;

use raven::*;

use super::icons;
use super::shortcuts;
use super::ui::Action;

pub type Actions = Rc<RefCell<Vec<Action>>>;

// Unified 4pt-grid layout spacing & margin tokens used across all Raven views.
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const PAGE_PAD_X: f32 = 20.0;
pub const PAGE_PAD_Y: f32 = 16.0;
pub const CARD_PAD_X: f32 = 14.0;
pub const CARD_PAD_Y: f32 = 10.0;

/// Wraps a workspace pane in a borderless container with unified page margins.
/// Returns `(outer_root, inner_vbox)`.
pub fn page_container(parent: Rid, spacing: f32) -> (Rid, Rid) {
    let outer = fill(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    class(outer, "plain");
    unsafe { Rborder_set_padding(outer, PAGE_PAD_X, PAGE_PAD_Y, PAGE_PAD_X, PAGE_PAD_Y) };
    let inner = add(outer, panel(R_WIDGET_VBOX, spacing));
    (outer, inner)
}

type Callback = Box<dyn Fn(c_int)>;

unsafe extern "C" fn release_callback(_: Rid, context: *mut c_void) {
    // SAFETY: Raven invokes this once for the Box installed with callback().
    drop(unsafe { Box::from_raw(context.cast::<Callback>()) });
}

fn callback(widget: Rid, action: impl Fn(c_int) + 'static) -> *mut c_void {
    let action: Callback = Box::new(action);
    let context = Box::into_raw(Box::new(action)).cast();
    // SAFETY: the widget owns the pointer through its destroy callback.
    unsafe { Rwidget_set_destroy_callback(widget, Some(release_callback), context) };
    context
}

unsafe extern "C" fn changed(_: Rid, value: c_int, context: *mut c_void) {
    // SAFETY: callback() supplied the context for this live widget.
    unsafe { (&*context.cast::<Callback>())(value) };
}

unsafe extern "C" fn clicked(widget: Rid, context: *mut c_void) {
    unsafe { changed(widget, 0, context) };
}

unsafe extern "C" fn text_changed(widget: Rid, _: *const c_char, context: *mut c_void) {
    unsafe { clicked(widget, context) };
}

pub fn string(text: &str) -> CString {
    CString::new(text).unwrap_or_else(|_| raven::cstr(&text.replace('\0', "�")))
}

pub fn label(text: &str, size: f32, bold: bool) -> Rid {
    unsafe {
        let widget = Rlabel_create(string(text).as_ptr());
        Rlabel_set_wrap(widget, 1);
        Rlabel_set_text_size(widget, size);
        if bold {
            Rlabel_set_font(widget, Rfont_get_variant(Rfont_get_default(), R_FONT_BOLD));
        }
        widget
    }
}

pub fn set_label(widget: Rid, text: &str) {
    unsafe { Rlabel_set_text(widget, string(text).as_ptr()) };
}

/// Shows `texture` in an icon made by `icon()`, if it shows another. Raven
/// lays an image out again whenever its texture is set, the same one too, and
/// with it every widget around it. The icon's user handle remembers what it
/// shows, so the memory goes with the widget.
pub fn set_icon(widget: Rid, texture: Rid) {
    let handle = texture as usize as *mut c_void;
    unsafe {
        if Rwidget_get_user_handle(widget) != handle {
            Rwidget_set_user_handle(widget, handle);
            Rimage_set_texture(widget, texture);
        }
    }
}

pub fn button(text: &str, style: RButtonStyle, actions: &Actions, intent: Action) -> Rid {
    action_button(text, style, actions, move |_| intent.clone())
}

pub fn empty_button(
    style: RButtonStyle,
    actions: &Actions,
    intent: impl Fn(Rid) -> Action + 'static,
) -> Rid {
    unsafe {
        let widget = Rwidget_create(R_WIDGET_BUTTON);
        Rbutton_set_style(widget, style);
        let actions = Rc::clone(actions);
        let context = callback(widget, move |_| actions.borrow_mut().push(intent(widget)));
        Rbutton_set_clicked_callback(widget, Some(clicked), context);
        widget
    }
}

type EventHandler = Box<dyn Fn(&REvent) -> bool>;

unsafe extern "C" fn release_event_handler(_: Rid, context: *mut c_void) {
    // SAFETY: Raven invokes this once for the EventHandler installed below.
    drop(unsafe { Box::from_raw(context.cast::<EventHandler>()) });
}

unsafe extern "C" fn widget_event(_: Rid, event: *const REvent, context: *mut c_void) -> c_int {
    // SAFETY: the widget owns the handler until it is destroyed.
    let handler = unsafe { &*context.cast::<EventHandler>() };
    i32::from(handler(unsafe { &*event }))
}

/// Installs a widget event callback that only queues an intent. The callback
/// stays alive with the widget, like the click callbacks above.
pub fn on_widget_event(
    widget: Rid,
    actions: &Actions,
    handler: impl Fn(&REvent) -> Option<Action> + 'static,
) {
    let actions = Rc::clone(actions);
    let handler: EventHandler = Box::new(move |event| {
        if let Some(action) = handler(event) {
            actions.borrow_mut().push(action);
            true
        } else {
            false
        }
    });
    let context = Box::into_raw(Box::new(handler)).cast();
    unsafe {
        Rwidget_set_destroy_callback(widget, Some(release_event_handler), context);
        Rwidget_set_event_callback(widget, Some(widget_event), context);
    }
}

/// A dot in a tag's `#rrggbb` colour.
pub fn swatch(parent: Rid, color: &str) -> Rid {
    let dot = add(parent, label("●", 9.0, false));
    let part = |at: usize| {
        color
            .get(at..at + 2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .map_or(0.55, |value| f32::from(value) / 255.0)
    };
    unsafe {
        Rlabel_set_wrap(dot, 0);
        Rlabel_set_color(dot, part(1), part(3), part(5), 1.0);
        Rslot_set_valign(dot, R_VALIGN_CENTER);
    }
    dot
}

pub fn class(widget: Rid, classes: &str) {
    unsafe { Rwidget_set_class(widget, string(classes).as_ptr()) };
}

pub fn add_class(widget: Rid, name: &str) {
    unsafe { Rwidget_add_class(widget, string(name).as_ptr()) };
}

pub fn remove_class(widget: Rid, name: &str) {
    unsafe { Rwidget_remove_class(widget, string(name).as_ptr()) };
}

pub fn icon(parent: Rid, name: &'static str, size: f32) -> Rid {
    let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
    unsafe {
        Rwidget_set_size(widget, size, size);
        Rwidget_set_accessible_hidden(widget, 1);
        Rimage_set_stretch(widget, R_STRETCH_FIT);
        Rimage_set_tint_text(widget, 1);
    }
    set_icon(widget, icons::texture(name));
    widget
}

pub fn icon_button(
    parent: Rid,
    name: &'static str,
    icon_name: &'static str,
    width: f32,
    height: f32,
    actions: &Actions,
    intent: Action,
    tooltip: &str,
    classes: &str,
) -> Rid {
    let tooltip = &shortcuts::keys(tooltip);
    let button = add(
        parent,
        empty_button(R_BUTTON_DEFAULT, actions, move |_| intent.clone()),
    );
    class(button, classes);
    unsafe {
        Rwidget_set_size(button, width, height);
        Rwidget_set_name(button, string(name).as_ptr());
        Rwidget_set_tooltip(button, string(tooltip).as_ptr());
        Rwidget_set_accessible_name(button, string(tooltip).as_ptr());
    }
    let glyph = icon(button, icon_name, 16.0);
    unsafe {
        Rslot_set_halign(glyph, R_HALIGN_CENTER);
        Rslot_set_valign(glyph, R_VALIGN_CENTER);
    }
    button
}

pub fn outline_from_theme(widget: Rid, width: f32) {
    let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
    unsafe {
        Rwidget_get_color(widget, R_COLOR_BORDER, &mut r, &mut g, &mut b, &mut a);
        Rborder_set_outline(widget, width, r, g, b, a);
    }
}

pub fn card(parent: Rid, classes: &str, horizontal: f32, vertical: f32) -> Rid {
    let border = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    class(border, classes);
    unsafe {
        Rborder_set_padding(border, horizontal, vertical, horizontal, vertical);
    }
    outline_from_theme(border, 1.0);
    border
}

pub fn menu_button(text: &str, actions: &Actions, intent: Action) -> Rid {
    action_button(text, R_BUTTON_FLAT, actions, move |anchor| {
        Action::AnchoredMenu(anchor, Box::new(intent.clone()))
    })
}

pub fn action_button(
    text: &str,
    style: RButtonStyle,
    actions: &Actions,
    intent: impl Fn(Rid) -> Action + 'static,
) -> Rid {
    unsafe {
        let widget = Rbutton_create(string(text).as_ptr());
        Rbutton_set_style(widget, style);
        let actions = Rc::clone(actions);
        let context = callback(widget, move |_| actions.borrow_mut().push(intent(widget)));
        Rbutton_set_clicked_callback(widget, Some(clicked), context);
        widget
    }
}

pub fn input(placeholder: &str, text: &str) -> Rid {
    unsafe {
        let widget = Rwidget_create(R_WIDGET_TEXT_INPUT);
        Rtext_input_set_placeholder(widget, string(placeholder).as_ptr());
        Rtext_input_set_text(widget, string(text).as_ptr());
        Rwidget_set_accessible_name(widget, string(placeholder).as_ptr());
        widget
    }
}

pub fn set_input(widget: Rid, text: &str) {
    unsafe { Rtext_input_set_text(widget, string(text).as_ptr()) };
}

pub fn input_text(widget: Rid) -> String {
    unsafe { text(Rtext_input_get_text(widget)) }
}

pub fn editor_text(widget: Rid) -> String {
    unsafe { text(Rtext_editor_get_text(widget)) }
}

pub fn editor_text_matches(widget: Rid, previous: &str) -> bool {
    let text = unsafe { Rtext_editor_get_text(widget) };
    // The returned UTF-8 string remains valid until the editor changes.
    if text.is_null() {
        previous.is_empty()
    } else {
        unsafe { CStr::from_ptr(text) }.to_bytes() == previous.as_bytes()
    }
}

pub fn on_input(widget: Rid, actions: &Actions, intent: Action) {
    let actions = Rc::clone(actions);
    let context = callback(widget, move |_| actions.borrow_mut().push(intent.clone()));
    unsafe { Rtext_input_set_changed_callback(widget, Some(text_changed), context) };
}

pub fn on_commit(widget: Rid, actions: &Actions, intent: Action) {
    let actions = actions.clone();
    let context = callback(widget, move |_| actions.borrow_mut().push(intent.clone()));
    unsafe { Rtext_input_set_committed_callback(widget, Some(text_changed), context) };
}

/// Runs when the user submits a text field, with the text as it is then.
pub fn on_commit_value(
    widget: Rid,
    actions: &Actions,
    intent: impl Fn(String) -> Action + 'static,
) {
    let actions = Rc::clone(actions);
    let context = callback(widget, move |_| {
        actions.borrow_mut().push(intent(input_text(widget)));
    });
    unsafe { Rtext_input_set_committed_callback(widget, Some(text_changed), context) };
}

pub fn checkbox(text: &str, actions: &Actions, intent: Action) -> Rid {
    let widget = unsafe { Rcheckbox_create(string(text).as_ptr()) };
    let actions = Rc::clone(actions);
    let context = callback(widget, move |_| actions.borrow_mut().push(intent.clone()));
    unsafe { Rcheckbox_set_changed_callback(widget, Some(changed), context) };
    widget
}

pub fn on_combo(widget: Rid, actions: &Actions, intent: impl Fn(c_int) -> Action + 'static) {
    let actions = Rc::clone(actions);
    let context = callback(widget, move |index| {
        actions.borrow_mut().push(intent(index))
    });
    unsafe { Rcombo_box_set_changed_callback(widget, Some(changed), context) };
}

pub fn combo_items(
    widget: Rid,
    labels: impl IntoIterator<Item = impl AsRef<str>>,
    selected: Option<usize>,
) {
    unsafe {
        Rcombo_box_clear_items(widget);
        for label in labels {
            Rcombo_box_add_item(widget, string(label.as_ref()).as_ptr());
        }
        Rcombo_box_set_selected(
            widget,
            selected
                .and_then(|index| i32::try_from(index).ok())
                .unwrap_or(-1),
        );
    }
}

pub fn panel(kind: RWidgetType, gap: f32) -> Rid {
    unsafe {
        let panel = Rwidget_create(kind);
        Rpanel_set_spacing(panel, gap);
        panel
    }
}

pub const GAP: f32 = 8.0;
pub const TIGHT: f32 = 4.0;
pub const RADIUS: f32 = 14.0;
pub const CHAT_GUTTER: f32 = 16.0;
pub const CHAT_WIDTH: f32 = super::chat_metrics::COLUMN;
/// The column when the wide one is chosen in the settings.
pub const WIDE_CHAT_WIDTH: f32 = 960.0;
pub const SCROLLBAR_SIZE: f32 = 6.0;
/// How far the transcript reaches into the gutter, for its scrollbar to clear
/// the column. Raven draws the bar a little inside the scroll box.
pub const SCROLLBAR_GUTTER: f32 = 12.0;

pub struct ComposerControls {
    parent: Rid,
    chips_index: c_int,
    chips: Rid,
    compact_row: Rid,
    wide_row: Rid,
    pub options: Rid,
    pub submit: Rid,
    compact: bool,
}

impl ComposerControls {
    /// `chips` is the composer's chip wrap box, already added to `parent`
    /// between the editor and the controls. It joins the compact swap below.
    pub fn new(parent: Rid, chips: Rid) -> Self {
        let mut chips_index = 0;
        unsafe {
            for index in 0..Rwidget_get_child_count(parent) {
                if Rwidget_get_child(parent, index) == chips {
                    chips_index = index;
                }
            }
        }
        let compact_row = add(parent, panel(R_WIDGET_VBOX, TIGHT));
        visible(compact_row, false);
        let wide_row = add(parent, panel(R_WIDGET_HBOX, TIGHT));
        let options = add(wide_row, panel(R_WIDGET_HBOX, TIGHT));
        fill(wide_row, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let submit = add(wide_row, panel(R_WIDGET_HBOX, TIGHT));
        Self {
            parent,
            chips_index,
            chips,
            compact_row,
            wide_row,
            options,
            submit,
            compact: false,
        }
    }

    pub fn layout(&mut self, breakpoint: f32) {
        let available = width(self.wide_row);
        let mut chips = 0.0;
        let mut options = 0.0;
        let mut submit = 0.0;
        unsafe {
            Rwidget_get_desired_size(self.chips, &mut chips, std::ptr::null_mut());
            Rwidget_get_desired_size(self.options, &mut options, std::ptr::null_mut());
            Rwidget_get_desired_size(self.submit, &mut submit, std::ptr::null_mut());
        }
        let compact = available > 0.0 && available < breakpoint.max(options + submit + 2.0 * TIGHT);
        if compact == self.compact {
            return;
        }
        self.compact = compact;
        let window = unsafe { Rwidget_get_window(self.wide_row) };
        let focus = unsafe { Rwindow_get_focused_widget(window) };
        visible(self.compact_row, compact);
        unsafe {
            if compact {
                Rwidget_insert_child(self.compact_row, self.chips, 0);
                Rwidget_insert_child(self.compact_row, self.options, 1);
            } else {
                Rwidget_insert_child(self.parent, self.chips, self.chips_index);
                Rwidget_insert_child(self.wide_row, self.options, 0);
            }
            if focus != R_INVALID_ID && Rwindow_get_focused_widget(window) != focus {
                Rwidget_focus(focus);
            }
        }
    }
}

pub fn surface(parent: Rid, inset: f32, radius: f32) -> Rid {
    let border = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    unsafe {
        Rborder_set_padding(border, inset, inset, inset, inset);
        Rborder_set_corner_radius(border, radius, radius, radius, radius);
    }
    border
}

pub fn tint_placeholder(widget: Rid, _dark: bool) {
    let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
    unsafe {
        Rtheme_get_color(R_COLOR_TEXT_PLACEHOLDER, &mut r, &mut g, &mut b, &mut a);
        Rwidget_set_color(widget, R_COLOR_TEXT_PLACEHOLDER, r, g, b, a);
    }
}

pub fn material(widget: Rid, glass: bool, material: RMaterial) {
    unsafe {
        Rwidget_set_material(widget, if glass { material } else { R_MATERIAL_SOLID });
    }
}

pub fn centered_column(parent: Rid, child: Rid) -> Rid {
    let child = add(parent, child);
    unsafe {
        Rwidget_set_size(child, CHAT_WIDTH, -1.0);
        Rslot_set_halign(child, R_HALIGN_CENTER);
    }
    child
}

/// The composer editor grows with its text: one line is 40 px, each more
/// line adds 18 px, and it stops at 208 px.
pub const EDITOR_LINE: f32 = 40.0;
pub const EDITOR_STEP: f32 = 18.0;
pub const EDITOR_MAX: f32 = 208.0;

pub fn editor_height(editor: Rid) {
    let lines = unsafe { Rtext_editor_get_line_count(editor) }.clamp(1, 11);
    let height = (EDITOR_LINE + EDITOR_STEP * (lines - 1) as f32).min(EDITOR_MAX);
    if (rect(editor).1 - height).abs() > 0.5 {
        unsafe { Rwidget_set_size(editor, 0.0, height) };
    }
}

pub fn add(parent: Rid, child: Rid) -> Rid {
    unsafe { Rwidget_add_child(parent, child) }
}

pub fn fill(parent: Rid, child: Rid) -> Rid {
    let child = add(parent, child);
    unsafe { Rslot_set_fill(child, 1.0) };
    child
}

pub fn padding(widget: Rid, horizontal: f32, vertical: f32) {
    unsafe { Rslot_set_padding(widget, horizontal, vertical, horizontal, vertical) };
}

pub fn visible(widget: Rid, visible: bool) {
    unsafe { Rwidget_set_visibility(widget, if visible { R_VISIBLE } else { R_COLLAPSED }) };
}

pub fn is_visible(mut widget: Rid) -> bool {
    if widget == R_INVALID_ID {
        return false;
    }
    unsafe {
        while widget != R_INVALID_ID {
            if Rwidget_get_visibility(widget) != R_VISIBLE {
                return false;
            }
            widget = Rwidget_get_parent(widget);
        }
    }
    true
}

pub fn enabled(widget: Rid, enabled: bool) {
    unsafe { Rwidget_set_enabled(widget, enabled.into()) };
}

pub fn rect(widget: Rid) -> (f32, f32) {
    let (mut y, mut height) = (0.0, 0.0);
    unsafe {
        Rwidget_get_rect(
            widget,
            std::ptr::null_mut(),
            &mut y,
            std::ptr::null_mut(),
            &mut height,
        )
    };
    (y, height)
}

pub fn offset(widget: Rid) -> f32 {
    let mut y = 0.0;
    unsafe { Rscroll_box_get_offset(widget, std::ptr::null_mut(), &mut y) };
    y
}

pub fn width(widget: Rid) -> f32 {
    let mut width = 0.0;
    unsafe {
        Rwidget_get_rect(
            widget,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut width,
            std::ptr::null_mut(),
        );
    }
    width
}

pub fn menu(
    window: Rid,
    current: &std::cell::Cell<Rid>,
    actions: &Actions,
    entries: Vec<(String, Action)>,
    anchor: Rid,
    checks: &[bool],
) {
    if entries.is_empty() {
        return;
    }
    let menu = unsafe { Rwidget_create(R_WIDGET_MENU) };
    for (index, (title, intent)) in entries.into_iter().enumerate() {
        let item = unsafe { Rmenu_add_item(menu, string(&title).as_ptr()) };
        let actions = actions.clone();
        let context = callback(item, move |_| actions.borrow_mut().push(intent.clone()));
        unsafe {
            if let Some(checked) = checks.get(index) {
                Rmenu_item_set_checkable(item, 1);
                Rmenu_item_set_checked(item, (*checked).into());
            }
            Rmenu_item_set_clicked_callback(item, Some(clicked), context);
        }
    }
    unsafe {
        Rwindow_close_popups(window);
        let old = current.replace(menu);
        if old != R_INVALID_ID {
            Rwidget_destroy(old);
        }
        let focus = if anchor != R_INVALID_ID
            && Rwidget_is_valid(anchor) != 0
            && Rwidget_get_window(anchor) == window
        {
            anchor
        } else {
            Rwindow_get_focused_widget(window)
        };
        let (mut x, mut y, mut h) = (0.0, 0.0, 0.0);
        if focus != R_INVALID_ID {
            Rwidget_get_rect(focus, &mut x, &mut y, std::ptr::null_mut(), &mut h);
        } else {
            Rwindow_get_mouse_position(window, &mut x, &mut y);
        }
        Rmenu_open(menu, window, x, y + h);
    }
}

type LinkCallback = Box<dyn Fn(&str)>;

unsafe extern "C" fn release_link(_: Rid, context: *mut c_void) {
    drop(unsafe { Box::from_raw(context.cast::<LinkCallback>()) });
}

unsafe extern "C" fn clicked_link(_: Rid, url: *const c_char, context: *mut c_void) {
    if !url.is_null()
        && let Ok(url) = unsafe { CStr::from_ptr(url) }.to_str()
    {
        unsafe { (&*context.cast::<LinkCallback>())(url) };
    }
}

pub fn on_link(widget: Rid, action: impl Fn(&str) + 'static) {
    let callback: LinkCallback = Box::new(action);
    let context = Box::into_raw(Box::new(callback)).cast();
    unsafe {
        Rwidget_set_destroy_callback(widget, Some(release_link), context);
        Rlabel_set_link_callback(widget, Some(clicked_link), context);
    }
}

pub fn fit_title(widget: Rid, title: &str, size: f32, bold: bool) {
    fit_label(widget, title, size, bold, width(widget));
}

/// The drawn width of text in the default font at `size`.
pub fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    let font = unsafe {
        if bold {
            Rfont_get_variant(Rfont_get_default(), R_FONT_BOLD)
        } else {
            Rfont_get_default()
        }
    };
    let mut width = 0.0;
    unsafe {
        Rfont_measure_text(
            font,
            size,
            string(text).as_ptr(),
            &mut width,
            std::ptr::null_mut(),
        );
    }
    width
}

pub fn fit_label(widget: Rid, title: &str, size: f32, bold: bool, available: f32) {
    if available <= 0.0 {
        set_label(widget, title);
        return;
    }
    let font = unsafe {
        if bold {
            Rfont_get_variant(Rfont_get_default(), R_FONT_BOLD)
        } else {
            Rfont_get_default()
        }
    };
    let measure = |text: &str| {
        let mut width = 0.0;
        unsafe {
            Rfont_measure_text(
                font,
                size,
                string(text).as_ptr(),
                &mut width,
                std::ptr::null_mut(),
            )
        };
        width
    };
    if measure(title) <= available {
        set_label(widget, title);
    } else {
        let boundaries: Vec<_> = title.char_indices().map(|(index, _)| index).collect();
        let count = boundaries
            .partition_point(|index| measure(&format!("{}…", &title[..*index])) <= available);
        let end = count.checked_sub(1).map_or(0, |index| boundaries[index]);
        set_label(widget, &format!("{}…", &title[..end]));
    }
}

/// A small icon button that keeps its name, so it can be found after a redraw.
pub fn named_button(
    line: Rid,
    name: &str,
    glyph: &'static str,
    tip: &str,
    actions: &Actions,
    intent: Action,
) -> Rid {
    let button = icon_button(
        line, "", glyph, 28.0, 28.0, actions, intent, tip, "icon-btn",
    );
    unsafe {
        Rwidget_set_name(button, string(name).as_ptr());
        Rslot_set_valign(button, R_VALIGN_CENTER);
    }
    button
}

/// The name of the focused widget, when it is inside `parent`.
pub fn focused_name(parent: Rid) -> Option<CString> {
    unsafe {
        let widget = Rwindow_get_focused_widget(Rwidget_get_window(parent));
        if widget == R_INVALID_ID {
            return None;
        }
        let name = Rwidget_get_name(widget);
        if name.is_null() || *name == 0 {
            return None;
        }
        let name = CStr::from_ptr(name).to_owned();
        (Rwidget_find(parent, name.as_ptr()) == widget).then_some(name)
    }
}

/// Calls `intent` with the text after each change to a text field.
pub fn on_text(widget: Rid, actions: &Actions, intent: impl Fn(String) -> Action + 'static) {
    let actions = Rc::clone(actions);
    let context = callback(widget, move |_| {
        actions.borrow_mut().push(intent(input_text(widget)));
    });
    unsafe { Rtext_input_set_changed_callback(widget, Some(text_changed), context) };
}

/// Calls `intent` with the text after each change to a text editor.
pub fn on_editor_text(widget: Rid, actions: &Actions, intent: impl Fn(String) -> Action + 'static) {
    let actions = Rc::clone(actions);
    let context = callback(widget, move |_| {
        actions.borrow_mut().push(intent(editor_text(widget)));
    });
    unsafe { Rtext_editor_set_changed_callback(widget, Some(clicked), context) };
}

/// A row whose children sit on one centre line.
pub fn row(parent: Rid, gap: f32) -> Rid {
    add(parent, panel(R_WIDGET_HBOX, gap))
}

/// A short label on one line, centred in its row.
pub fn word(parent: Rid, text: &str, size: f32, classes: &str) -> Rid {
    let widget = add(parent, label(text, size, false));
    class(widget, classes);
    unsafe {
        Rlabel_set_wrap(widget, 0);
        Rslot_set_valign(widget, R_VALIGN_CENTER);
    }
    widget
}

/// A label that takes the rest of its row and wraps.
pub fn wide(parent: Rid, text: &str, size: f32, classes: &str) -> Rid {
    let widget = fill(parent, label(text, size, false));
    class(widget, classes);
    unsafe { Rslot_set_valign(widget, R_VALIGN_CENTER) };
    widget
}

/// A paragraph on a line of its own.
pub fn note(parent: Rid, text: &str, classes: &str) -> Rid {
    let widget = add(parent, label(text, 12.5, false));
    class(widget, classes);
    widget
}

pub fn heading(parent: Rid, text: &str) -> Rid {
    let widget = add(parent, label(text, 13.0, true));
    class(widget, "section-title");
    unsafe { Rwidget_set_accessible_role(widget, R_ROLE_HEADING) };
    widget
}

/// A text button of a pane, centred in its row.
pub fn chip(parent: Rid, text: &str, actions: &Actions, intent: Action) -> Rid {
    let widget = add(parent, button(text, R_BUTTON_DEFAULT, actions, intent));
    class(widget, "chip");
    unsafe { Rslot_set_valign(widget, R_VALIGN_CENTER) };
    widget
}

/// A button that opens a menu under itself.
pub fn menu_chip(
    parent: Rid,
    text: &str,
    actions: &Actions,
    entries: Vec<(String, Action)>,
) -> Rid {
    let widget = add(parent, menu_button(text, actions, Action::Menu(entries)));
    class(widget, "chip");
    unsafe { Rslot_set_valign(widget, R_VALIGN_CENTER) };
    widget
}

pub fn more_button(
    parent: Rid,
    tip: &str,
    actions: &Actions,
    entries: Vec<(String, Action)>,
) -> Rid {
    let widget = add(
        parent,
        empty_button(R_BUTTON_DEFAULT, actions, move |anchor| {
            Action::AnchoredMenu(anchor, Box::new(Action::Menu(entries.clone())))
        }),
    );
    class(widget, "icon-btn");
    unsafe {
        Rwidget_set_size(widget, 26.0, 26.0);
        Rwidget_set_tooltip(widget, string(tip).as_ptr());
        Rwidget_set_accessible_name(widget, string(tip).as_ptr());
        Rslot_set_valign(widget, R_VALIGN_CENTER);
    }
    let glyph = icon(widget, "ellipsis", 15.0);
    unsafe {
        Rslot_set_halign(glyph, R_HALIGN_CENTER);
        Rslot_set_valign(glyph, R_VALIGN_CENTER);
    }
    widget
}

pub fn name(widget: Rid, name: &str) -> Rid {
    unsafe { Rwidget_set_name(widget, string(name).as_ptr()) };
    widget
}

/// Empties `list` and fills it again, keeping the scroll position and the
/// keyboard focus (by widget name).
pub fn redraw(list: Rid, scroll: Rid, build: impl FnOnce()) {
    let focused = focused_name(list);
    let top = offset(scroll);
    unsafe { Rwidget_clear_children(list) };
    build();
    unsafe { Rscroll_box_set_offset(scroll, 0.0, top) };
    if let Some(name) = focused {
        let widget = unsafe { Rwidget_find(list, name.as_ptr()) };
        if widget != R_INVALID_ID {
            unsafe { Rwidget_focus(widget) };
        }
    }
}

/// "1 file", "2 files".
pub fn count(number: usize, one: &str) -> String {
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

pub fn valid(widget: Rid) -> bool {
    unsafe { Rwidget_is_valid(widget) != 0 }
}

/// Formatted text whose links open in the browser, the Files pane or a
/// conversation.
pub fn markdown(
    parent: Rid,
    blocks: &[domovoi_core::view::MarkdownBlock],
    actions: &Actions,
) -> Rid {
    use domovoi_raven::markdown::{Link, render};
    let (text, links) = render(blocks);
    let widget = add(parent, label(&text, 13.0, false));
    unsafe {
        Rlabel_set_markdown(widget, 1);
        Rlabel_set_selectable(widget, 1);
    }
    let actions = Rc::clone(actions);
    on_link(widget, move |url| {
        let link = url
            .strip_prefix("domovoi-render:")
            .and_then(|index| index.parse::<usize>().ok())
            .and_then(|index| links.get(index));
        let action = match link {
            Some(Link::Web(url)) => Action::OpenUrl(url.clone()),
            Some(Link::Workspace(path)) => Action::OpenWorkspaceFile(path.clone()),
            Some(Link::Thread(thread_id)) => Action::core(domovoi_core::Event::SelectThread {
                thread_id: thread_id.clone(),
            }),
            None => return,
        };
        actions.borrow_mut().push(action);
    });
    widget
}

/// A column inside a card.
pub fn card_column(parent: Rid, gap: f32) -> Rid {
    add(
        card(parent, "card", CARD_PAD_X, CARD_PAD_Y),
        panel(R_WIDGET_VBOX, gap),
    )
}

/// A row of buttons that wraps in a narrow pane.
pub fn wrap_row(parent: Rid) -> Rid {
    let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
    unsafe { Rpanel_set_spacing(widget, 6.0) };
    widget
}

/// A folder with a fork's code, where Claude works without the folder's own
/// settings until a person trusts it.
pub fn untrusted_folder(
    parent: Rid,
    folder: &domovoi_core::view::UntrustedFolderView,
    actions: &Actions,
) {
    heading(parent, &folder.title);
    note(parent, &folder.detail, "meta");
    let row = wrap_row(parent);
    let trust = chip(
        row,
        "Trust this folder…",
        actions,
        Action::Confirm {
            title: "Trust this folder?".into(),
            detail: folder.confirmation.clone(),
            event: Box::new(domovoi_core::Event::TrustFolder {
                path: folder.folder_path.clone(),
            }),
        },
    );
    name(trust, "trust-folder");
    if !folder.url.is_empty() {
        chip(
            row,
            "Pull request",
            actions,
            Action::OpenUrl(folder.url.clone()),
        );
    }
}

/// Whether a claude.ai plan may pay for Claude's work, asked once.
pub fn subscription_choice(
    parent: Rid,
    choice: &domovoi_core::view::SubscriptionChoiceView,
    actions: &Actions,
) {
    heading(parent, &choice.title);
    note(parent, &choice.detail, "meta");
    let row = wrap_row(parent);
    for option in &choice.choices {
        let control = chip(
            row,
            &option.label,
            actions,
            Action::core(domovoi_core::Event::SetSettingText {
                key: choice.key.clone(),
                value: option.value.clone(),
            }),
        );
        name(control, &format!("subscription-choice:{}", option.value));
    }
    chip(
        row,
        "Anthropic's terms",
        actions,
        Action::OpenUrl(choice.url.clone()),
    );
}

/// A title that opens something: it starts the row and leaves the rest free.
pub fn title_button(parent: Rid, text: &str, actions: &Actions, action: Action) -> Rid {
    let widget = fill(parent, button(text, R_BUTTON_FLAT, actions, action));
    class(widget, "link-action");
    unsafe {
        Rslot_set_halign(widget, R_HALIGN_LEFT);
        Rslot_set_valign(widget, R_VALIGN_CENTER);
    }
    widget
}
