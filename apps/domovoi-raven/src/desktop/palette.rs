//! The command palette: one field that finds commands, conversations and
//! projects, or a file and text in the project (`PaletteView`). The core holds
//! the query, the results and the highlighted one.

use domovoi_core::Event;
use domovoi_core::view::{PaletteItemView, PaletteView};
use raven::*;

use super::shortcuts;
use super::ui::Action;
use super::widgets::*;

/// The field's name: the window sends it the keys of the palette.
pub const FIELD: &std::ffi::CStr = c"palette-search";

struct Sheet {
    root: Rid,
    back: Rid,
    field: Rid,
    scroll: Rid,
    list: Rid,
    rows: Vec<Rid>,
    last: PaletteView,
}

#[derive(Default)]
pub struct Palette {
    sheet: Option<Sheet>,
    /// The user closed it and the core hasn't yet.
    closing: bool,
}

fn searches_files(view: &PaletteView) -> bool {
    matches!(view.mode.as_str(), "files" | "content")
}

impl Palette {
    /// The open dialog, to look up its widgets (the UI fixture).
    #[cfg(debug_assertions)]
    pub fn root(&self) -> Option<Rid> {
        self.sheet.as_ref().map(|sheet| sheet.root)
    }

    /// True once when the user closed the dialog themself.
    pub fn dismissed(&mut self) -> bool {
        let dismissed = self.sheet.take_if(|sheet| !valid(sheet.root)).is_some();
        self.closing |= dismissed;
        dismissed
    }

    pub fn update(
        &mut self,
        window: Rid,
        view: Option<&PaletteView>,
        dark: bool,
        actions: &Actions,
    ) {
        let Some(view) = view else {
            self.closing = false;
            if let Some(sheet) = self.sheet.take()
                && valid(sheet.root)
            {
                unsafe { Rdialog_close(sheet.root, 0) };
            }
            return;
        };
        if self.closing {
            return;
        }
        let sheet = self
            .sheet
            .get_or_insert_with(|| Sheet::open(window, actions));
        sheet.show(view, dark, actions);
    }
}

impl Sheet {
    fn open(window: Rid, actions: &Actions) -> Self {
        let root = name(panel(R_WIDGET_VBOX, 8.0), "command-palette");
        padding(root, 14.0, 12.0);
        unsafe { Rwidget_set_min_size(root, 560.0, 0.0) };
        let line = row(root, 8.0);
        let back = named_button(
            line,
            "palette-back",
            "arrow-left",
            "Back to commands",
            actions,
            Action::core(Event::SetPaletteMode {
                mode: "commands".into(),
            }),
        );
        let field = fill(line, input("", ""));
        unsafe { Rwidget_set_name(field, FIELD.as_ptr()) };
        on_text(field, actions, |query| {
            Action::core(Event::SetPaletteQuery { query })
        });
        let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        // One height, so the dialog stays still while the results change.
        unsafe { Rwidget_set_size(scroll, -1.0, 380.0) };
        let list = add(scroll, panel(R_WIDGET_VBOX, 2.0));
        note(root, "↑↓ choose · ↵ open · esc close", "muted");
        unsafe {
            Rdialog_open(window, root, None, std::ptr::null_mut());
            Rwidget_focus(field);
        }
        Self {
            root,
            back,
            field,
            scroll,
            list,
            rows: Vec::new(),
            last: PaletteView {
                // Never what the core sends, so the first draw happens.
                mode: "\0".into(),
                ..Default::default()
            },
        }
    }

    fn show(&mut self, view: &PaletteView, dark: bool, actions: &Actions) {
        if self.last == *view {
            return;
        }
        // Only a new mode writes the field: what is typed runs ahead of the core.
        if self.last.mode != view.mode {
            set_input(self.field, &view.query);
            visible(self.back, searches_files(view));
            unsafe {
                Rtext_input_set_placeholder(self.field, string(&view.placeholder).as_ptr());
                Rwidget_set_accessible_name(self.field, string(&view.placeholder).as_ptr());
                Rwidget_focus(self.field);
            }
        }
        let moved = self.last.highlighted != view.highlighted;
        let found = self.last.items != view.items
            || self.last.searching != view.searching
            || self.last.mode != view.mode
            || self.last.query.is_empty() != view.query.is_empty();
        if found {
            unsafe { Rwidget_clear_children(self.list) };
            self.rows = view
                .items
                .iter()
                .map(|item| item_row(self.list, item, dark, actions))
                .collect();
            if view.items.is_empty() {
                let text = if view.searching {
                    "Searching…"
                } else if searches_files(view) && view.query.trim().is_empty() {
                    "Type to search this project."
                } else {
                    "No matches"
                };
                note(self.list, text, "muted");
            }
            unsafe { Rscroll_box_set_offset(self.scroll, 0.0, 0.0) };
        }
        if found || moved {
            for (index, row) in self.rows.iter().enumerate() {
                let chosen = index == view.highlighted as usize;
                if chosen {
                    add_class(*row, "chosen");
                } else {
                    remove_class(*row, "chosen");
                }
                unsafe {
                    // A flat button draws nothing until the pointer is on it.
                    Rbutton_set_style(
                        *row,
                        if chosen {
                            R_BUTTON_DEFAULT
                        } else {
                            R_BUTTON_FLAT
                        },
                    );
                    Rwidget_set_accessible_description(
                        *row,
                        if chosen { c"Selected" } else { c"" }.as_ptr(),
                    )
                };
            }
        }
        if moved && let Some(row) = self.rows.get(view.highlighted as usize) {
            unsafe { Rwidget_scroll_into_view(*row) };
        }
        self.last = view.clone();
    }
}

fn item_row(list: Rid, item: &PaletteItemView, dark: bool, actions: &Actions) -> Rid {
    let id = item.id.clone();
    let hit = add(
        list,
        empty_button(R_BUTTON_FLAT, actions, move |_| {
            Action::RunPaletteItem(id.clone())
        }),
    );
    class(hit, "row-hit");
    name(hit, &format!("palette:{}", item.id));
    unsafe { Rwidget_set_accessible_name(hit, string(&item.title).as_ptr()) };
    let line = add(hit, panel(R_WIDGET_HBOX, 8.0));
    if let Some(look) = &item.item_look {
        super::project_icons::IconTile::sized(line, 18.0).show_bot(look, false, dark);
    } else {
        let glyph = icon(line, glyph(item), 14.0);
        unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
    }
    // A match shows its line of text, which is the long part.
    let (title, rest) = if item.kind == "match" {
        (word(line, &item.subtitle, 12.0, "muted"), &item.title)
    } else {
        (word(line, &item.title, 13.0, "row-title"), &item.subtitle)
    };
    unsafe { Rlabel_set_wrap(title, 0) };
    let rest = wide(line, rest, 12.0, "meta");
    unsafe {
        Rlabel_set_wrap(rest, 0);
        Rwidget_set_clipping(rest, 1);
    }
    if !item.shortcut.is_empty() {
        word(line, &shortcuts::keys(&item.shortcut), 11.5, "muted");
    }
    hit
}

fn glyph(item: &PaletteItemView) -> &'static str {
    match item.kind.as_str() {
        "thread" => "message-square",
        "project" => "square-pen",
        "file" => "file",
        "match" => "file-text",
        _ => match item.id.strip_prefix("action:").unwrap_or_default() {
            "new-thread" | "scratch" => "square-pen",
            "diff" => "diff",
            "artifacts" => "layers",
            "terminal" => "terminal",
            "files" => "folder",
            "git" => "git-branch",
            "find" | "search-project" => "search",
            "go-to-file" => "file",
            "pin" => "pin",
            "settle" => "circle-check",
            "issues" => "hash",
            "pull-requests" => "git-pull-request",
            "limits" => "clock",
            "usage" => "bar-chart",
            "scheduled-tasks" => "calendar-clock",
            "toggle-panel" => "panel-left",
            _ => "command",
        },
    }
}
