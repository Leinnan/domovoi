//! The Settings page.

use domovoi_core::Event;
use domovoi_core::view::{
    KeybindingView, LinearSettingsView, NotificationChoiceView, NotificationSettingsView,
    ProjectSettingsView, SettingsView, ViewModel,
};
use raven::*;

use super::access::AccessPage;
use super::dialog::{Field, Prompt, given};
use super::project_icons::{IconTile, ProjectIcons};
use super::scheduled::ScheduledPage;
use super::ui::Action;
use super::widgets::*;
use super::workspace::Pane;

struct GeneralField {
    key: String,
    kind: String,
    toggle: Rid,
    combo: Rid,
    text: Rid,
}

pub const SCHEDULED: usize = 6;
const SHORTCUTS: usize = 7;
const NOTIFICATIONS: usize = 8;

const TABS: [(&str, usize); 9] = [
    ("General", 0),
    ("Projects", 1),
    ("Scheduled", SCHEDULED),
    ("Archived", 2),
    ("Shortcuts", SHORTCUTS),
    ("Access", 4),
    ("Maintenance", 3),
    ("Appearance", 5),
    ("Notifications", NOTIFICATIONS),
];

pub struct SettingsPane {
    pub root: Rid,
    /// The pages, by tab number.
    views: [Rid; 9],
    /// The tab buttons in the order shown, with their tab numbers.
    tabs: [(usize, Rid); 9],
    pub scheduled: ScheduledPage,
    access: AccessPage,
    shortcuts: Option<(bool, Vec<KeybindingView>)>,
    notifications: Option<NotificationSettingsView>,
    general_fields: Vec<GeneralField>,
    general_signature: String,
    projects_signature: String,
    archived_signature: String,
    maintenance_signature: String,
    appearance_signature: String,
    project_tiles: Vec<(String, IconTile)>,
    active: usize,
    connected: bool,
}

impl SettingsPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_MD));
        unsafe { Rwidget_set_name(root, c"settings-pane".as_ptr()) };
        let nav = add(root, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        unsafe { Rpanel_set_spacing(nav, 4.0) };
        let tabs = TABS.map(|(title, tab)| {
            let button = add(
                nav,
                button(title, R_BUTTON_FLAT, actions, Action::SettingsTab(tab)),
            );
            class(button, "segment");
            name(button, &format!("settings-tab:{tab}"));
            (tab, button)
        });
        for (title, pane) in [
            ("Providers", Pane::Providers),
            ("Models", Pane::Models),
            ("Tools", Pane::Tools),
        ] {
            let button = add(
                nav,
                button(title, R_BUTTON_DEFAULT, actions, Action::OpenPane(pane)),
            );
            class(button, "btn-secondary");
        }

        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let pages = add(scroll, panel(R_WIDGET_VBOX, SPACE_MD));
        let views = std::array::from_fn(|index| {
            let page = add(pages, panel(R_WIDGET_VBOX, SPACE_MD));
            visible(page, index == 0);
            page
        });
        Self {
            root,
            scheduled: ScheduledPage::new(views[SCHEDULED], actions),
            access: AccessPage::new(views[4]),
            views,
            tabs,
            general_fields: Vec::new(),
            general_signature: String::new(),
            projects_signature: String::new(),
            archived_signature: String::new(),
            maintenance_signature: String::new(),
            shortcuts: None,
            notifications: None,
            appearance_signature: String::new(),
            project_tiles: Vec::new(),
            active: 0,
            connected: false,
        }
    }

    pub fn on_projects(&self) -> bool {
        self.active == 1
    }

    pub fn set_tab(&mut self, tab: usize, actions: &Actions, icons: &mut ProjectIcons, dark: bool) {
        let tab = tab.min(self.views.len() - 1);
        self.active = tab;
        for (index, button) in self.tabs {
            visible(self.views[index], index == tab);
            unsafe {
                Rbutton_set_style(
                    button,
                    if index == tab {
                        R_BUTTON_PRIMARY
                    } else {
                        R_BUTTON_FLAT
                    },
                );
            }
        }
        if tab == 1 {
            self.projects_signature.clear();
            icons.reconcile(std::iter::empty());
        } else if tab == 2 {
            self.archived_signature.clear();
        } else if tab == 3 {
            self.maintenance_signature.clear();
        }
        let _ = (actions, dark);
    }

    pub fn update_appearance(
        &mut self,
        prefs: &domovoi_desktop_host::prefs::Prefs,
        system_glass: bool,
        actions: &Actions,
    ) {
        use domovoi_desktop_host::prefs::{Appearance, GlassBackdrop, ThemeLook};

        let sig = format!(
            "{}:{}:{}:{}",
            prefs.appearance.name(),
            prefs.theme_look.name(),
            prefs.glass_backdrop.name(),
            system_glass
        );
        if self.appearance_signature == sig {
            return;
        }
        self.appearance_signature = sig;

        let page = self.views[5];
        unsafe { Rwidget_clear_children(page) };

        // Mode card (System / Light / Dark).
        let mode_card = card(page, "card", 14.0, 12.0);
        let mode_box = add(mode_card, panel(R_WIDGET_VBOX, SPACE_SM));
        let mode_title = add(mode_box, label("Appearance Mode", 13.0, true));
        class(mode_title, "section-title");
        let mode_seg_wrap = add(mode_box, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(mode_seg_wrap, "segmented");
        unsafe { Rborder_set_padding(mode_seg_wrap, 2.0, 2.0, 2.0, 2.0) };
        outline_from_theme(mode_seg_wrap, 1.0);
        let mode_seg = add(mode_seg_wrap, panel(R_WIDGET_HBOX, 2.0));
        for appearance in Appearance::ALL {
            let btn = add(
                mode_seg,
                button(
                    appearance.label(),
                    R_BUTTON_FLAT,
                    actions,
                    Action::SetAppearance(appearance),
                ),
            );
            class(
                btn,
                if prefs.appearance == appearance {
                    "segment active"
                } else {
                    "segment"
                },
            );
        }

        // Theme / Look card.
        let theme_card = card(page, "card", 14.0, 12.0);
        let theme_box = add(theme_card, panel(R_WIDGET_VBOX, SPACE_SM));
        let theme_title = add(theme_box, label("Raven Theme", 13.0, true));
        class(theme_title, "section-title");
        let theme_hint = add(
            theme_box,
            label(
                "Choose a built-in Raven look. Changes apply immediately.",
                12.0,
                false,
            ),
        );
        class(theme_hint, "meta");
        for look in ThemeLook::ALL {
            let selected = prefs.theme_look == look;
            let text = format!("{} — {}", look.label(), look.description());
            let btn = add(
                theme_box,
                button(&text, R_BUTTON_FLAT, actions, Action::SetThemeLook(look)),
            );
            class(
                btn,
                if selected {
                    "picker-row picker-row-selected"
                } else {
                    "picker-row"
                },
            );
        }

        // Glass Display card (visible when a glass look is selected).
        if prefs.theme_look.is_glass() {
            let glass_card = card(page, "card", 14.0, 12.0);
            let glass_box = add(glass_card, panel(R_WIDGET_VBOX, SPACE_SM));
            let glass_title = add(glass_box, label("Glass Display", 13.0, true));
            class(glass_title, "section-title");
            let glass_hint = add(
                glass_box,
                label(
                    "Choose what shows through translucent glass surfaces.",
                    12.0,
                    false,
                ),
            );
            class(glass_hint, "meta");
            let backdrop_wrap = add(glass_box, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(backdrop_wrap, "segmented");
            unsafe { Rborder_set_padding(backdrop_wrap, 2.0, 2.0, 2.0, 2.0) };
            outline_from_theme(backdrop_wrap, 1.0);
            let backdrop_seg = add(backdrop_wrap, panel(R_WIDGET_HBOX, 2.0));
            for backdrop in GlassBackdrop::ALL {
                let btn = add(
                    backdrop_seg,
                    button(
                        backdrop.label(),
                        R_BUTTON_FLAT,
                        actions,
                        Action::SetGlassBackdrop(backdrop),
                    ),
                );
                class(
                    btn,
                    if prefs.glass_backdrop == backdrop {
                        "segment active"
                    } else {
                        "segment"
                    },
                );
            }
            if !system_glass {
                let note = add(
                    glass_box,
                    label(
                        "System Reduce Transparency is enabled; surfaces are shown solid.",
                        12.0,
                        false,
                    ),
                );
                class(note, "meta");
            }
        }
    }

    pub fn update(
        &mut self,
        view: &ViewModel,
        actions: &Actions,
        icons: &mut ProjectIcons,
        dark: bool,
    ) {
        let settings = &view.settings;
        let connected = view.connection.state == "connected";
        self.connected = connected;
        let structure = settings
            .groups
            .iter()
            .flat_map(|g| {
                std::iter::once(format!("G:{}", g.title)).chain(g.fields.iter().map(|f| {
                    let choices = f
                        .choices
                        .iter()
                        .map(|c| format!("{}={}", c.value, c.label))
                        .collect::<Vec<_>>()
                        .join("|");
                    format!("{}:{}:{}:{}", f.key, f.kind, f.label, choices)
                }))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if self.general_signature != structure {
            self.general_signature = structure;
            self.build_general(settings, actions);
        }
        self.sync_general(settings);

        icons.reconcile(settings.projects.iter().map(|p| &p.icon));
        if self.active == 1 {
            let signature = settings
                .projects
                .iter()
                .map(|p| {
                    format!(
                        "{}|{}|{}|{}|{}|{}|{:?}|{:?}",
                        p.id,
                        p.title,
                        p.workspace_root,
                        p.thread_count,
                        p.is_scratch,
                        p.icon.saving,
                        p.index,
                        p.linear_scope,
                    )
                })
                .chain(std::iter::once(format!(
                    "connected={connected} {:?}",
                    settings.linear_settings
                )))
                .collect::<Vec<_>>()
                .join("\n");
            if self.projects_signature != signature {
                self.projects_signature = signature;
                self.build_projects(settings, actions);
            }
            self.draw_project_icons(settings, icons, dark);
        }
        if self.active == 2 {
            let signature = settings
                .archived
                .iter()
                .map(|thread| format!("{}|{}|{}", thread.id, thread.title, thread.project_title))
                .collect::<Vec<_>>()
                .join("\n");
            if self.archived_signature != signature {
                self.archived_signature = signature;
                self.build_archived(settings, actions, connected);
            }
        }
        if self.active == 3 {
            let signature = format!(
                "{connected} {:?} {:?}",
                settings.storage, settings.diagnostics
            );
            if self.maintenance_signature != signature {
                self.maintenance_signature = signature;
                self.build_maintenance(settings, actions, connected);
            }
        }
        if self.active == 4 {
            self.access.update(view, actions);
        }
        if self.active == SCHEDULED {
            self.scheduled.update(settings, connected, actions);
        }
        if self.active == NOTIFICATIONS
            && self.notifications.as_ref() != Some(&settings.notifications)
        {
            self.build_notifications(&settings.notifications, actions);
            self.notifications = Some(settings.notifications.clone());
        }
        if self.active == SHORTCUTS {
            let next = (connected, settings.keybindings.clone());
            if self.shortcuts.as_ref() != Some(&next) {
                self.build_shortcuts(&next.1, connected, actions);
                self.shortcuts = Some(next);
            }
        }
    }

    /// What this computer is notified of, on every server.
    fn build_notifications(&self, prefs: &NotificationSettingsView, actions: &Actions) {
        let body = self.views[NOTIFICATIONS];
        unsafe { Rwidget_clear_children(body) };
        note(
            body,
            "What this computer is notified of, on every server.",
            "muted",
        );
        let set = |key: &str, value: String| {
            Action::core(Event::SetNotificationPreference {
                key: key.to_owned(),
                value,
            })
        };
        let pause = row(card_column(body, SPACE_SM), 10.0);
        let hours = |count: i64| (super::now_ms() + count * 3_600_000).to_string();
        let offers = if prefs.paused_until_ms > 0 {
            let left = (prefs.paused_until_ms - super::now_ms()).max(0) / 60_000 + 1;
            let left = if left > 90 {
                format!("about {} hours", (left + 30) / 60)
            } else {
                format!("{left} min")
            };
            wide(pause, &format!("Paused for {left}"), 13.0, "row-title");
            vec![("Resume", "0".to_owned())]
        } else {
            wide(pause, "Pause notifications", 13.0, "row-title");
            vec![("1 hour", hours(1)), ("8 hours", hours(8))]
        };
        for (title, value) in offers {
            let offer = add(
                pause,
                button(
                    title,
                    R_BUTTON_DEFAULT,
                    actions,
                    set("pausedUntilMs", value),
                ),
            );
            name(offer, &format!("notify-pause:{title}"));
        }

        let column = card_column(body, SPACE_SM);
        let choice = |key: &str, title: &str, value: &str, choices: &[NotificationChoiceView]| {
            let line = row(column, SPACE_SM);
            wide(line, title, 13.0, "row-title");
            let combo = add(line, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
            name(combo, &format!("notify:{key}"));
            combo_items(
                combo,
                choices.iter().map(|choice| &choice.label),
                choices.iter().position(|choice| choice.value == value),
            );
            let (key, choices) = (key.to_owned(), choices.to_vec());
            on_combo(combo, actions, move |index| {
                match choices.get(index as usize) {
                    Some(choice) => set(&key, choice.value.clone()),
                    None => Action::Noop,
                }
            });
            unsafe { Rslot_set_valign(combo, R_VALIGN_CENTER) };
        };
        for kind in &prefs.kinds {
            choice(&kind.key, &kind.label, &kind.value, &prefs.modes);
        }
        choice(
            "minTurnSecs",
            "Skip turns shorter than",
            &prefs.min_turn_secs.to_string(),
            &prefs.min_turn_choices,
        );

        if !prefs.muted_threads.is_empty() {
            heading(body, "Muted conversations");
            let column = card_column(body, 4.0);
            for thread in &prefs.muted_threads {
                let line = row(column, 10.0);
                wide(line, &thread.title, 12.5, "row-title");
                let unmute = Event::MuteThread {
                    thread_id: thread.id.clone(),
                    muted: false,
                };
                add(
                    line,
                    button("Unmute", R_BUTTON_DEFAULT, actions, Action::core(unmute)),
                );
            }
        }
    }

    fn build_shortcuts(&self, bindings: &[KeybindingView], connected: bool, actions: &Actions) {
        let body = self.views[SHORTCUTS];
        unsafe { Rwidget_clear_children(body) };
        note(
            body,
            "The server's keybindings, shared by the apps connected to it.",
            "muted",
        );
        if bindings.is_empty() {
            note(body, "No shortcuts.", "muted");
            return;
        }
        let column = card_column(body, 4.0);
        for (index, binding) in bindings.iter().enumerate() {
            let line = row(column, 10.0);
            wide(line, &binding.command, 12.5, "row-title");
            if !binding.condition.is_empty() {
                word(line, &format!("when {}", binding.condition), 11.5, "muted");
            }
            word(line, &binding.shortcut, 12.5, "meta");
            let remove = named_button(
                line,
                &format!("shortcut-remove:{index}"),
                "trash-2",
                &format!("Remove {} for {}", binding.shortcut, binding.command),
                actions,
                Action::Confirm {
                    title: "Remove this shortcut?".into(),
                    detail: format!(
                        "{} for “{}” comes off the server's keybindings.",
                        binding.shortcut, binding.command
                    ),
                    event: Box::new(Event::RemoveKeybinding {
                        command: binding.command.clone(),
                        shortcut: binding.shortcut.clone(),
                        condition: binding.condition.clone(),
                    }),
                },
            );
            enabled(remove, connected);
        }
    }

    /// Linear's connection, above the projects that use it.
    fn build_linear(&self, body: Rid, settings: &SettingsView, actions: &Actions) {
        let Some(linear) = &settings.linear_settings else {
            return;
        };
        heading(body, "Linear issue tracker");
        let column = card_column(body, SPACE_SM);
        if let Some(account) = &linear.linear_account {
            note(column, &format!("Connected as {account}"), "row-title");
        }
        if let Some(notice) = &linear.linear_notice {
            note(column, notice, "muted");
        }
        let buttons = wrap_row(column);
        let connect = chip(
            buttons,
            if linear.linear_connected {
                "Replace API key…"
            } else {
                "Connect Linear…"
            },
            actions,
            Action::Prompt(Box::new(
                Prompt::new(
                    "Connect Linear",
                    "Connect",
                    vec![Field::Secret {
                        label: "Personal API key".into(),
                    }],
                    |answers| {
                        Some(Event::ConnectIssueTracker {
                            token: Some(given(&answers[0])?),
                        })
                    },
                )
                .detail("The key is kept on the server."),
            )),
        );
        name(connect, "linear-connect");
        enabled(connect, self.connected);
        if linear.linear_connected {
            let disconnect = chip(
                buttons,
                "Disconnect Linear…",
                actions,
                Action::Confirm {
                    title: "Disconnect Linear?".into(),
                    detail:
                        "The server forgets the API key. Issues already linked keep their links."
                            .into(),
                    event: Box::new(Event::ConnectIssueTracker { token: None }),
                },
            );
            name(disconnect, "linear-disconnect");
            enabled(disconnect, self.connected);
        }
    }

    fn build_general(&mut self, settings: &SettingsView, actions: &Actions) {
        let body = self.views[0];
        unsafe { Rwidget_clear_children(body) };
        self.general_fields.clear();
        if settings.groups.is_empty() {
            let empty = add(
                body,
                label(
                    "No server settings are available. Connect to a server to see them.",
                    12.5,
                    false,
                ),
            );
            class(empty, "muted");
            return;
        }
        for group in &settings.groups {
            let title = add(body, label(&group.title, 14.0, true));
            class(title, "section-title");
            let group_card = card(body, "card", CARD_PAD_X, CARD_PAD_Y);
            let column = add(group_card, panel(R_WIDGET_VBOX, SPACE_SM));
            for field in &group.fields {
                let row = add(column, panel(R_WIDGET_HBOX, SPACE_SM));
                let info = fill(row, panel(R_WIDGET_VBOX, 2.0));
                let label_widget = add(info, label(&field.label, 13.0, false));
                class(label_widget, "row-title");
                if !field.help.is_empty() {
                    let help = add(info, label(&field.help, 11.5, false));
                    class(help, "muted");
                }
                let mut toggle = R_INVALID_ID;
                let mut combo = R_INVALID_ID;
                let mut text = R_INVALID_ID;
                if field.kind == "bool" {
                    toggle = add(
                        row,
                        button(
                            if field.bool_value { "On" } else { "Off" },
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::core(Event::SetSettingBool {
                                key: field.key.clone(),
                                value: !field.bool_value,
                            }),
                        ),
                    );
                    class(toggle, "chip");
                    enabled(toggle, self.connected);
                    unsafe { Rslot_set_valign(toggle, R_VALIGN_CENTER) };
                } else if field.kind == "choice" {
                    combo = add(row, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
                    combo_items(
                        combo,
                        field.choices.iter().map(|choice| &choice.label),
                        field
                            .choices
                            .iter()
                            .position(|choice| choice.value == field.text_value),
                    );
                    let choices = field.choices.clone();
                    let key = field.key.clone();
                    on_combo(combo, actions, move |index| {
                        match choices.get(index as usize) {
                            Some(choice) => Action::SetSettingText {
                                key: key.clone(),
                                value: choice.value.clone(),
                            },
                            None => Action::Noop,
                        }
                    });
                    enabled(combo, self.connected);
                    unsafe { Rslot_set_valign(combo, R_VALIGN_CENTER) };
                } else {
                    text = add(row, input(&field.label, &field.text_value));
                    let key = field.key.clone();
                    on_commit_value(text, actions, move |value| Action::SetSettingText {
                        key: key.clone(),
                        value,
                    });
                    unsafe {
                        Rwidget_set_min_size(text, 170.0, 0.0);
                        Rslot_set_valign(text, R_VALIGN_CENTER);
                    }
                    enabled(text, self.connected);
                }
                self.general_fields.push(GeneralField {
                    key: field.key.clone(),
                    kind: field.kind.clone(),
                    toggle,
                    combo,
                    text,
                });
            }
        }
        // Desktop subagent & side chat open target preference.
        let group = card(self.views[0], "card", CARD_PAD_X, CARD_PAD_Y);
        let box_v = add(group, panel(R_WIDGET_VBOX, 6.0));
        let heading = add(box_v, label("Subagents & Side Chats", 13.5, true));
        class(heading, "row-title");
        let row_h = add(box_v, panel(R_WIDGET_HBOX, 10.0));
        let lbl = fill(row_h, label("Open subagents and side chats in", 12.5, false));
        class(lbl, "muted");
        let current = if settings.side_thread_open_target == "main" {
            "main"
        } else {
            "panel"
        };
        for (value, title) in [("panel", "Side panel"), ("main", "Main view")] {
            let btn = add(
                row_h,
                button(
                    title,
                    if current == value {
                        R_BUTTON_PRIMARY
                    } else {
                        R_BUTTON_FLAT
                    },
                    actions,
                    Action::core(Event::SetSideThreadOpenTarget {
                        target: value.into(),
                    }),
                ),
            );
            class(btn, if current == value { "segment active" } else { "segment" });
        }
    }

    fn sync_general(&mut self, settings: &SettingsView) {
        for field in &self.general_fields {
            let Some(source) = settings
                .groups
                .iter()
                .flat_map(|group| &group.fields)
                .find(|candidate| candidate.key == field.key)
            else {
                continue;
            };
            if field.kind == "bool" {
                set_label(field.toggle, if source.bool_value { "On" } else { "Off" });
                unsafe {
                    Rbutton_set_style(
                        field.toggle,
                        if source.bool_value {
                            R_BUTTON_PRIMARY
                        } else {
                            R_BUTTON_DEFAULT
                        },
                    );
                }
            } else if field.kind == "choice" {
                let selected = source
                    .choices
                    .iter()
                    .position(|choice| choice.value == source.text_value)
                    .map(|i| i as i32)
                    .unwrap_or(-1);
                unsafe { Rcombo_box_set_selected(field.combo, selected) };
            } else if field.text != R_INVALID_ID
                && unsafe { Rwidget_is_focused(field.text) } == 0
                && input_text(field.text) != source.text_value
            {
                set_input(field.text, &source.text_value);
            }
        }
    }

    fn build_projects(&mut self, settings: &SettingsView, actions: &Actions) {
        let body = self.views[1];
        unsafe { Rwidget_clear_children(body) };
        self.project_tiles.clear();
        let toolbar = add(body, panel(R_WIDGET_HBOX, SPACE_SM));
        let add_project = add(
            toolbar,
            button(
                "Add project…",
                R_BUTTON_PRIMARY,
                actions,
                Action::SidebarAdd,
            ),
        );
        class(add_project, "chip");
        enabled(add_project, self.connected);
        let import = add(
            toolbar,
            button(
                "Import sessions…",
                R_BUTTON_DEFAULT,
                actions,
                Action::ImportSessions,
            ),
        );
        class(import, "chip");
        enabled(import, self.connected);
        note(
            body,
            "Projects and their icons are stored on the server and shared across your devices.",
            "muted",
        );
        self.build_linear(body, settings, actions);
        if settings.projects.is_empty() {
            let empty = add(
                body,
                label(
                    "No projects to show. Add a folder or import existing sessions.",
                    12.5,
                    false,
                ),
            );
            class(empty, "muted");
            return;
        }
        for project in &settings.projects {
            let item = card(body, "card", CARD_PAD_X, CARD_PAD_Y);
            let column = add(item, panel(R_WIDGET_VBOX, SPACE_SM));
            let row = add(column, panel(R_WIDGET_HBOX, SPACE_SM));
            let tile = IconTile::sized(row, 32.0);
            self.project_tiles.push((project.id.clone(), tile));
            let info = fill(row, panel(R_WIDGET_VBOX, 2.0));
            let name = add(info, label(&project.title, 13.0, true));
            class(name, "row-title");
            let path = add(info, label(&project.workspace_root, 11.5, false));
            class(path, "muted");
            let details = if project.is_scratch {
                "Threads without a project".to_owned()
            } else {
                format!(
                    "{} · {}",
                    plural(project.thread_count, "thread", "threads"),
                    index_label(project)
                )
            };
            let meta = add(info, label(&details, 11.5, false));
            class(meta, "muted");
            if !project.is_scratch {
                let index = &project.index;
                if !index.convention_paths.is_empty() {
                    let conventions = format!("Conventions: {}", index.convention_paths.join(", "));
                    note(info, &conventions, "muted");
                }
                if let Some(linear) = &settings.linear_settings
                    && !linear.linear_teams.is_empty()
                {
                    self.team_picker(column, project, linear, actions);
                }
            }
            let buttons = wrap_row(column);
            let change = add(
                buttons,
                button(
                    "Change icon…",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::OpenIconEditor(project.id.clone()),
                ),
            );
            class(change, "chip");
            enabled(change, self.connected && !project.icon.saving);
            let rename = add(
                buttons,
                button(
                    "Rename…",
                    R_BUTTON_FLAT,
                    actions,
                    Action::EditText {
                        title: "Rename project",
                        initial: project.title.clone(),
                        edit: super::ui::TextEdit::Project(project.id.clone()),
                    },
                ),
            );
            class(rename, "chip");
            enabled(rename, self.connected);
            if !project.is_scratch {
                let reindex = add(
                    buttons,
                    button(
                        if project.index.status == "indexing" {
                            "Indexing…"
                        } else {
                            "Reindex"
                        },
                        R_BUTTON_FLAT,
                        actions,
                        Action::core(Event::ReindexProject {
                            project_id: project.id.clone(),
                        }),
                    ),
                );
                class(reindex, "chip");
                enabled(
                    reindex,
                    self.connected && project.index.status != "indexing",
                );
            }
            let remove = add(
                buttons,
                button(
                    "Remove…",
                    R_BUTTON_FLAT,
                    actions,
                    Action::Confirm {
                        title: "Remove project?".into(),
                        detail: format!(
                            "Remove {} from this server? Its folder and files stay where they are.",
                            project.title
                        ),
                        event: Box::new(Event::RemoveProject {
                            project_id: project.id.clone(),
                        }),
                    },
                ),
            );
            class(remove, "chip danger");
            enabled(remove, self.connected && !project.is_scratch);
            for control in [change, rename, remove] {
                unsafe { Rslot_set_valign(control, R_VALIGN_CENTER) };
            }
        }
    }

    /// Which Linear team a project's issues come from.
    fn team_picker(
        &self,
        parent: Rid,
        project: &ProjectSettingsView,
        linear: &LinearSettingsView,
        actions: &Actions,
    ) {
        let line = row(parent, SPACE_SM);
        wide(line, "Linear team", 12.5, "meta");
        let combo = add(line, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        name(combo, &format!("linear-team:{}", project.id));
        let keys: Vec<Option<String>> = std::iter::once(None)
            .chain(
                linear
                    .linear_teams
                    .iter()
                    .map(|team| Some(team.linear_team_key.clone())),
            )
            .collect();
        combo_items(
            combo,
            std::iter::once("No Linear team").chain(
                linear
                    .linear_teams
                    .iter()
                    .map(|team| team.linear_team_name.as_str()),
            ),
            keys.iter().position(|key| *key == project.linear_scope),
        );
        unsafe {
            Rwidget_set_accessible_name(
                combo,
                string(&format!("Linear team for {}", project.title)).as_ptr(),
            );
            Rslot_set_valign(combo, R_VALIGN_CENTER);
        }
        enabled(combo, self.connected);
        let project_id = project.id.clone();
        on_combo(combo, actions, move |index| {
            usize::try_from(index)
                .ok()
                .and_then(|index| keys.get(index))
                .map_or(Action::Noop, |scope| {
                    Action::core(Event::BindProjectIssueTracker {
                        project_id: project_id.clone(),
                        scope: scope.clone(),
                    })
                })
        });
    }

    fn build_archived(&mut self, settings: &SettingsView, actions: &Actions, connected: bool) {
        let body = self.views[2];
        unsafe { Rwidget_clear_children(body) };
        if settings.archived.is_empty() {
            let empty = add(body, label("No archived threads.", 12.5, false));
            class(empty, "muted");
            return;
        }
        for thread in &settings.archived {
            let item = card(body, "card", CARD_PAD_X, CARD_PAD_Y);
            let row = add(item, panel(R_WIDGET_HBOX, SPACE_SM));
            let info = fill(row, panel(R_WIDGET_VBOX, 2.0));
            let title = add(info, label(&thread.title, 13.0, true));
            class(title, "row-title");
            let detail = add(info, label(&thread.project_title, 11.5, false));
            class(detail, "muted");
            let buttons = add(row, panel(R_WIDGET_HBOX, 4.0));
            let open = add(
                buttons,
                button(
                    "Open",
                    R_BUTTON_FLAT,
                    actions,
                    Action::core(Event::SelectThread {
                        thread_id: thread.id.clone(),
                    }),
                ),
            );
            class(open, "chip");
            let restore = add(
                buttons,
                button(
                    "Restore",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::ArchiveThread {
                        thread_id: thread.id.clone(),
                        archived: false,
                    }),
                ),
            );
            class(restore, "chip");
            enabled(restore, connected);
            let delete = add(
                buttons,
                button(
                    "Delete…",
                    R_BUTTON_FLAT,
                    actions,
                    Action::Confirm {
                        title: "Delete archived thread?".into(),
                        detail: format!(
                            "Delete {} and its messages for good? This cannot be undone.",
                            thread.title
                        ),
                        event: Box::new(Event::DeleteThread {
                            thread_id: thread.id.clone(),
                        }),
                    },
                ),
            );
            class(delete, "chip danger");
            enabled(delete, connected);
            for control in [open, restore, delete] {
                unsafe { Rslot_set_valign(control, R_VALIGN_CENTER) };
            }
        }
    }

    fn build_maintenance(&mut self, settings: &SettingsView, actions: &Actions, connected: bool) {
        let body = self.views[3];
        unsafe { Rwidget_clear_children(body) };
        let storage = &settings.storage;
        let title = add(body, label("Storage", 14.0, true));
        class(title, "section-title");
        let storage_card = card(body, "card", CARD_PAD_X, CARD_PAD_Y);
        let column = add(storage_card, panel(R_WIDGET_VBOX, SPACE_SM));
        for (label_text, value) in [
            ("Database", storage.database_size.as_str()),
            ("Reclaimable", storage.reclaimable.as_str()),
            ("Last cleanup", storage.last_cleanup.as_str()),
        ] {
            let row = add(column, panel(R_WIDGET_HBOX, SPACE_SM));
            let name = add(row, label(label_text, 12.5, false));
            class(name, "row-title");
            fill(row, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            let val = add(
                row,
                label(if value.is_empty() { "—" } else { value }, 12.0, false),
            );
            class(val, "meta");
        }
        let actions_row = add(column, panel(R_WIDGET_HBOX, SPACE_SM));
        let cleanup = add(
            actions_row,
            button(
                "Clean Up Now",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::RunStorageCleanup),
            ),
        );
        class(cleanup, "btn-secondary");
        enabled(cleanup, connected && !storage.busy);
        let reclaim = add(
            actions_row,
            button(
                "Reclaim Database Space",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::ReclaimDatabase),
            ),
        );
        class(reclaim, "btn-secondary");
        enabled(reclaim, connected && !storage.busy);
        if storage.busy {
            let busy = add(actions_row, label("Working…", 11.5, false));
            class(busy, "muted");
        }

        let diagnostics_title = add(body, label("Server processes", 14.0, true));
        class(diagnostics_title, "section-title");
        let diagnostics_card = card(body, "card", CARD_PAD_X, CARD_PAD_Y);
        let column = add(diagnostics_card, panel(R_WIDGET_VBOX, SPACE_SM));
        let summary = add(
            column,
            label(
                &format!(
                    "CPU {} · Memory {}",
                    if settings.diagnostics.cpu.is_empty() {
                        "—"
                    } else {
                        &settings.diagnostics.cpu
                    },
                    if settings.diagnostics.memory.is_empty() {
                        "—"
                    } else {
                        &settings.diagnostics.memory
                    }
                ),
                12.0,
                false,
            ),
        );
        class(summary, "meta");
        if settings.diagnostics.processes.is_empty() {
            let empty = add(
                column,
                label("No process information has been loaded.", 12.0, false),
            );
            class(empty, "muted");
        }
        for process in &settings.diagnostics.processes {
            let row = add(column, panel(R_WIDGET_HBOX, SPACE_SM));
            let indent = "  ".repeat(process.depth as usize);
            let command = fill(
                row,
                label(&format!("{indent}{}", process.command), 11.5, false),
            );
            let pid = add(row, label(&process.pid.to_string(), 11.5, false));
            class(pid, "muted");
            let cpu = add(row, label(&process.cpu, 11.5, false));
            class(cpu, "meta");
            let memory = add(row, label(&process.memory, 11.5, false));
            class(memory, "meta");
            let _ = command;
        }
        let refresh = add(
            column,
            button("Refresh", R_BUTTON_FLAT, actions, Action::SettingsTab(3)),
        );
        class(refresh, "chip");
    }

    fn draw_project_icons(
        &mut self,
        settings: &SettingsView,
        icons: &mut ProjectIcons,
        dark: bool,
    ) {
        for (id, tile) in &mut self.project_tiles {
            let icon = settings
                .projects
                .iter()
                .find(|project| &project.id == id)
                .map(|project| &project.icon);
            tile.update(icon, dark, icons);
        }
    }
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn index_label(project: &domovoi_core::view::ProjectSettingsView) -> String {
    match project.index.status.as_str() {
        "indexing" => "Indexing…".into(),
        "ready" => {
            if project.index.file_count > 0 {
                format!(
                    "Indexed: {} · {} · {} edges · {} symbols{}{}",
                    plural(project.index.file_count, "file", "files"),
                    plural(project.index.package_count, "package", "packages"),
                    project.index.edge_count,
                    project.index.symbol_count,
                    match project.index.commit_sha.get(..8) {
                        Some(commit) => format!(" · {commit}"),
                        None => String::new(),
                    },
                    match project.index.indexed_at.as_str() {
                        "" => String::new(),
                        at => format!(
                            " · {}",
                            super::schedule::ago(at).unwrap_or_else(|| at.to_owned())
                        ),
                    }
                )
            } else {
                "Indexed".into()
            }
        }
        "failed" => format!(
            "Index failed{}",
            project
                .index
                .error
                .as_deref()
                .filter(|error| !error.is_empty())
                .map(|error| format!(": {error}"))
                .unwrap_or_default()
        ),
        _ => "Not indexed".into(),
    }
}
