//! The Models pane: every model of every provider and model service, to star,
//! hide and put in order. The toolkit has no drag and drop, so things move
//! with their up and down buttons.

use std::collections::HashMap;

use domovoi_core::Event;
use domovoi_core::view::{ModelPrefGroupView, ModelRowView, ModelsSettingsView};
use raven::*;

use super::ui::Action;
use super::widgets::*;

/// A section longer than this starts folded.
const LONG_SECTION: usize = 20;

pub struct Models {
    pub root: Rid,
    search: Rid,
    reset: Rid,
    scroll: Rid,
    sections: Rid,
    /// Sections the user folded or opened, by key.
    open: HashMap<String, bool>,
    previous: Option<(ModelsSettingsView, bool)>,
}

impl Models {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_SM));
        let toolbar = add(root, panel(R_WIDGET_HBOX, SPACE_SM));
        let search = fill(toolbar, input("Search models…", ""));
        on_input(search, actions, Action::ModelsSearch);
        let reset = add(
            toolbar,
            button(
                "Reset section order",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::ResetModelGroupOrder),
            ),
        );
        class(reset, "chip");
        let providers = add(
            toolbar,
            button(
                "Providers",
                R_BUTTON_FLAT,
                actions,
                Action::OpenPane(super::workspace::Pane::Providers),
            ),
        );
        class(providers, "chip");
        let close = add(
            toolbar,
            button(
                "Close",
                R_BUTTON_FLAT,
                actions,
                Action::OpenPane(super::workspace::Pane::Chat),
            ),
        );
        class(close, "chip");
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let sections = add(scroll, panel(R_WIDGET_VBOX, SPACE_MD));
        unsafe {
            Rwidget_set_name(search, c"models-search".as_ptr());
            Rwidget_set_accessible_name(search, c"Search models".as_ptr());
            Rwidget_set_name(scroll, c"models-scroll".as_ptr());
            Rwidget_set_size(sections, 860.0, -1.0);
            Rslot_set_halign(sections, R_HALIGN_CENTER);
            Rslot_set_padding(sections, 28.0, 12.0, 28.0, 24.0);
            for item in [search, reset, providers, close] {
                Rslot_set_valign(item, R_VALIGN_CENTER);
            }
        }
        Self {
            root,
            search,
            reset,
            scroll,
            sections,
            open: HashMap::new(),
            previous: None,
        }
    }

    pub fn query(&self) -> String {
        input_text(self.search)
    }

    /// The pane was opened: its search starts empty, as the core's does.
    pub fn opened(&self) {
        set_input(self.search, "");
    }

    /// Folds an open section, or opens a folded one.
    pub fn toggle(&mut self, key: &str, actions: &Actions) {
        let Some((view, connected)) = self.previous.take() else {
            return;
        };
        if let Some(group) = view.groups.iter().find(|g| g.key == key) {
            let open = self.is_open(group);
            self.open.insert(key.to_owned(), !open);
        }
        self.update(&view, connected, actions);
    }

    fn is_open(&self, group: &ModelPrefGroupView) -> bool {
        self.open
            .get(&group.key)
            .copied()
            .unwrap_or(group.models.len() <= LONG_SECTION)
    }

    pub fn update(&mut self, view: &ModelsSettingsView, connected: bool, actions: &Actions) {
        if self
            .previous
            .as_ref()
            .is_some_and(|(shown, was)| *was == connected && shown == view)
        {
            return;
        }
        let searching = !view.query.trim().is_empty();
        visible(self.reset, view.custom_group_order);
        enabled(self.search, connected);
        let focused = focused_name(self.sections);
        let top = offset(self.scroll);
        unsafe { Rwidget_clear_children(self.sections) };
        let note = |text: &str| {
            let note = add(self.sections, label(text, 13.0, false));
            class(note, "muted");
        };
        if !connected {
            note("Connect to the server to manage its models.");
        } else if view.groups.is_empty() && view.favorites.is_empty() {
            note(if searching {
                "No models match."
            } else {
                "No models reported by this server."
            });
        } else {
            note(
                "Favorites come first in the model picker. Hidden models stay out of it unless you search for them.",
            );
        }
        if !view.favorites.is_empty() {
            let body = section(self.sections);
            let title = add(body, label("Favorites", 16.0, true));
            padding(title, 0.0, 2.0);
            let places = (!searching).then_some(view.favorites.len());
            for (index, row) in view.favorites.iter().enumerate() {
                model_row(
                    body,
                    "favorite",
                    row,
                    places.map(|n| (index, n)),
                    actions,
                    |to| Event::MoveFavoriteModel {
                        instance_id: row.option.instance_id.clone(),
                        service_id: service(row),
                        model: row.option.model.clone(),
                        to,
                    },
                );
            }
        }
        let places = (!searching).then_some(view.groups.len());
        for (index, group) in view.groups.iter().enumerate() {
            let open = searching || self.is_open(group);
            let body = section(self.sections);
            group_header(
                body,
                group,
                open,
                searching,
                places.map(|n| (index, n)),
                actions,
            );
            if !open {
                continue;
            }
            let places = (!searching).then_some(group.models.len());
            for (index, row) in group.models.iter().enumerate() {
                model_row(
                    body,
                    &group.key,
                    row,
                    places.map(|n| (index, n)),
                    actions,
                    |to| Event::MoveModel {
                        instance_id: group.instance_id.clone(),
                        service_id: group.service_id.clone(),
                        model: row.option.model.clone(),
                        to,
                    },
                );
            }
        }
        unsafe { Rscroll_box_set_offset(self.scroll, 0.0, top) };
        if let Some(name) = focused {
            // The same button, where its row is now.
            let button = unsafe { Rwidget_find(self.sections, name.as_ptr()) };
            if button != R_INVALID_ID {
                unsafe { Rwidget_focus(button) };
            }
        }
        self.previous = Some((view.clone(), connected));
    }
}

fn service(row: &ModelRowView) -> String {
    row.option.model_service_id.clone().unwrap_or_default()
}

fn section(parent: Rid) -> Rid {
    let card = card(parent, "card", CARD_PAD_X, CARD_PAD_Y);
    add(card, panel(R_WIDGET_VBOX, 2.0))
}

/// A section's title, which folds and moves it.
fn group_header(
    body: Rid,
    group: &ModelPrefGroupView,
    open: bool,
    searching: bool,
    place: Option<(usize, usize)>,
    actions: &Actions,
) {
    let line = add(body, panel(R_WIDGET_HBOX, SPACE_XS));
    if !searching && !group.models.is_empty() {
        let (glyph, tip) = if open {
            ("chevron-down", format!("Fold {}", group.title))
        } else {
            ("chevron-right", format!("Open {}", group.title))
        };
        named_button(
            line,
            &format!("models-fold:{}", group.key),
            glyph,
            &tip,
            actions,
            Action::ToggleModelSection(group.key.clone()),
        );
    }
    let title = fill(line, label(&group.title, 16.0, true));
    unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
    if let Some(place) = place {
        move_buttons(line, &group.key, &group.title, place, actions, |to| {
            Event::MoveModelGroup {
                instance_id: group.instance_id.clone(),
                service_id: group.service_id.clone(),
                to,
            }
        });
    }
    if !group.models.is_empty() {
        group_tools(body, group, searching, actions);
    }
    if !group.message.is_empty() {
        let note = add(body, label(&group.message, 13.0, false));
        class(
            note,
            if group.status == "error" {
                "error-text"
            } else {
                "muted"
            },
        );
    }
}

/// How many models a section has, and what can be done to all of them.
fn group_tools(body: Rid, group: &ModelPrefGroupView, searching: bool, actions: &Actions) {
    let line = add(body, panel(R_WIDGET_HBOX, SPACE_XS));
    let count = match group.hidden_count {
        0 => format!("{} models", group.models.len()),
        hidden => format!("{} models, {hidden} hidden", group.models.len()),
    };
    let count = fill(
        line,
        label(if searching { "" } else { &count }, 12.0, false),
    );
    class(count, "muted");
    unsafe { Rslot_set_valign(count, R_VALIGN_CENTER) };
    let chip = |text: &str, event: Event| {
        let chip = add(
            line,
            button(text, R_BUTTON_FLAT, actions, Action::core(event)),
        );
        class(chip, "chip");
        unsafe {
            Rslot_set_valign(chip, R_VALIGN_CENTER);
            Rwidget_set_name(
                chip,
                string(&format!("models-{text}:{}", group.key)).as_ptr(),
            );
            Rwidget_set_accessible_name(chip, string(&format!("{text}: {}", group.title)).as_ptr());
        }
    };
    let hide = |hidden| Event::SetModelGroupHidden {
        instance_id: group.instance_id.clone(),
        service_id: group.service_id.clone(),
        hidden,
    };
    if group.models.iter().any(|row| !row.hidden) {
        chip(
            if searching {
                "Hide matches"
            } else {
                "Hide all"
            },
            hide(true),
        );
    }
    if group.models.iter().any(|row| row.hidden) {
        chip(
            if searching {
                "Show matches"
            } else {
                "Show all"
            },
            hide(false),
        );
    }
    if group.custom_order {
        chip(
            "Reset order",
            Event::ResetModelOrder {
                instance_id: group.instance_id.clone(),
                service_id: group.service_id.clone(),
            },
        );
    }
}

fn model_row(
    body: Rid,
    list: &str,
    row: &ModelRowView,
    place: Option<(usize, usize)>,
    actions: &Actions,
    moved: impl Fn(u32) -> Event,
) {
    let key = format!(
        "{list}:{}:{}:{}",
        row.option.instance_id,
        service(row),
        row.option.model
    );
    let line = add(body, panel(R_WIDGET_HBOX, SPACE_XS));
    let star = named_button(
        line,
        &format!("models-star:{key}"),
        if row.favorite { "star-filled" } else { "star" },
        &if row.favorite {
            format!("Remove {} from Favorites", row.name)
        } else {
            format!("Add {} to Favorites", row.name)
        },
        actions,
        Action::core(Event::SetModelFavorite {
            instance_id: row.option.instance_id.clone(),
            service_id: service(row),
            model: row.option.model.clone(),
            favorite: !row.favorite,
        }),
    );
    if row.favorite {
        add_class(star, "favorite-on");
    }
    let name = add(line, label(&row.name, 14.0, false));
    if row.hidden {
        class(name, "muted");
    }
    let detail = if row.detail.is_empty() && row.name != row.option.model {
        &row.option.model
    } else {
        &row.detail
    };
    let detail = fill(line, label(detail, 12.0, false));
    class(detail, "muted");
    unsafe {
        Rlabel_set_wrap(detail, 0);
        Rslot_set_valign(name, R_VALIGN_CENTER);
        Rslot_set_valign(detail, R_VALIGN_CENTER);
    }
    named_button(
        line,
        &format!("models-eye:{key}"),
        if row.hidden { "eye-off" } else { "eye" },
        &if row.hidden {
            format!("Show {} in the model picker", row.name)
        } else {
            format!("Hide {} from the model picker", row.name)
        },
        actions,
        Action::core(Event::SetModelHidden {
            instance_id: row.option.instance_id.clone(),
            service_id: service(row),
            model: row.option.model.clone(),
            hidden: !row.hidden,
        }),
    );
    if let Some(place) = place {
        move_buttons(line, &key, &row.name, place, actions, moved);
    }
}

fn move_buttons(
    line: Rid,
    key: &str,
    title: &str,
    (index, count): (usize, usize),
    actions: &Actions,
    moved: impl Fn(u32) -> Event,
) {
    let up = named_button(
        line,
        &format!("models-up:{key}"),
        "arrow-up",
        &format!("Move {title} up"),
        actions,
        Action::core(moved(index.saturating_sub(1) as u32)),
    );
    enabled(up, index > 0);
    let down = named_button(
        line,
        &format!("models-down:{key}"),
        "arrow-down",
        &format!("Move {title} down"),
        actions,
        Action::core(moved(index as u32 + 1)),
    );
    enabled(down, index + 1 < count);
}
