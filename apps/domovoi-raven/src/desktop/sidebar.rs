use std::collections::{HashMap, HashSet};

use domovoi_core::Event;
use domovoi_core::view::{ProjectIconView, SidebarView, ThreadRowView};
use raven::*;

use super::icons;
use super::project_icons::{IconRequest, IconTile, ProjectIcons};
use super::shortcuts;
use super::ui::Action;
use super::widgets::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Project(String),
    Section(String),
    MoreProject(String),
    MoreSection(String),
    Thread(String, String),
    Search(usize, String),
    Heading(&'static str),
    Terminal(String),
    Status,
}

/// A small mark of a conversation's row: a glyph, a short text, or both.
#[derive(Clone, PartialEq)]
struct Mark {
    glyph: Option<&'static str>,
    text: String,
    classes: &'static str,
    tip: String,
}

fn marks(row: &ThreadRowView) -> Vec<Mark> {
    let mut marks = Vec::new();
    let glyph = |marks: &mut Vec<Mark>, glyph: &'static str, tip: String| {
        marks.push(Mark {
            glyph: Some(glyph),
            text: String::new(),
            classes: "row-status",
            tip,
        })
    };
    if row.secret_pending {
        glyph(&mut marks, "key", "Needs a secret".into());
    }
    if row.muted {
        glyph(&mut marks, "bell-off", "Notifications muted".into());
    }
    match row.active_subagent_count {
        0 => {}
        1 => marks.push(Mark {
            glyph: Some("bot"),
            text: "1".into(),
            classes: "row-status",
            tip: "1 subagent working".into(),
        }),
        count => marks.push(Mark {
            glyph: Some("bot"),
            text: count.to_string(),
            classes: "row-status",
            tip: format!("{count} subagents working"),
        }),
    }
    if row.waiting_child_count > 0 {
        let count = row.waiting_child_count;
        marks.push(Mark {
            glyph: Some("hand"),
            text: count.to_string(),
            classes: "row-status",
            tip: if count == 1 {
                "1 subagent waiting on you".into()
            } else {
                format!("{count} subagents waiting on you")
            },
        });
    }
    match (row.scheduled_task_count, row.scheduled_active) {
        (0, _) => {}
        (1, true) => glyph(&mut marks, "calendar-clock", "Scheduled task".into()),
        (1, false) => glyph(&mut marks, "calendar-clock", "Scheduled task, paused".into()),
        (count, _) => glyph(&mut marks, "calendar-clock", format!("{count} scheduled tasks")),
    }
    if row.in_worktree {
        glyph(&mut marks, "list-tree", "In its own worktree".into());
    }
    if let Some(issue) = &row.issue_badge {
        marks.push(Mark {
            glyph: None,
            text: issue.clone(),
            classes: "row-status",
            tip: format!("Issue {issue}"),
        });
    }
    if !row.pull_request.is_empty() {
        let state = &row.pull_request_state;
        marks.push(Mark {
            glyph: Some(if state == "merged" {
                "git-merge"
            } else {
                "git-pull-request"
            }),
            text: row.pull_request.clone(),
            classes: super::work::state_class(state),
            tip: if state.is_empty() {
                format!("Pull request {}", row.pull_request)
            } else {
                format!("Pull request {}, {state}", row.pull_request)
            },
        });
    }
    marks
}

/// A terminal's agent, as the row says what it does.
fn terminal_status(activity: &str) -> &'static str {
    match activity {
        "needsInput" => "Needs input",
        "finished" => "Finished",
        _ => "Working",
    }
}

/// The last two folders of a path tell terminals apart.
fn place(path: &str) -> String {
    let parts: Vec<_> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > 2 {
        format!("…/{}", parts[parts.len() - 2..].join("/"))
    } else {
        path.to_owned()
    }
}

struct Entry {
    root: Rid,
    button: Rid,
    title: Rid,
    detail: Rid,
    chevron: Rid,
    semantic: Rid,
    icon: IconTile,
    badge: Rid,
    badge_label: Rid,
    right: Rid,
    trailing: Rid,
    pin: Rid,
    unread: Rid,
    running: Rid,
    marks: Rid,
    marks_shown: (Vec<Mark>, bool),
    trailing_text: String,
    full_title: String,
    full_detail: String,
    full_trailing: String,
    selected: bool,
    tone: &'static str,
    trailing_classes: String,
}

struct Row<'a> {
    title: &'a str,
    detail: &'a str,
    semantic: Option<&'static str>,
    icon: Option<&'a ProjectIconView>,
    trailing: &'a str,
    count_badge: bool,
    selected: bool,
    expanded: Option<bool>,
    indent: bool,
    action: Option<Action>,
    unread: bool,
    pinned: bool,
    running: bool,
    marks: Vec<Mark>,
    tone: &'static str,
}

impl<'a> Row<'a> {
    fn new(title: &'a str) -> Self {
        Self {
            title,
            detail: "",
            semantic: None,
            icon: None,
            trailing: "",
            count_badge: false,
            selected: false,
            expanded: None,
            indent: false,
            action: None,
            unread: false,
            pinned: false,
            running: false,
            marks: Vec::new(),
            tone: "",
        }
    }
}

pub struct Sidebar {
    pub root: Rid,
    pub search: Rid,
    clear: Rid,
    scroll: Rid,
    list: Rid,
    empty: Rid,
    attention: Rid,
    pub connection_panel: Rid,
    pub connection_status: Rid,
    entries: HashMap<Key, Entry>,
    icons: ProjectIcons,
    order: Vec<Key>,
    width: f32,
    dark: bool,
    searching: bool,
}

impl Sidebar {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        unsafe {
            Rwidget_set_name(root, c"sidebar-surface".as_ptr());
            Rborder_set_padding(root, 10.0, 10.0, 10.0, 8.0);
        }
        class(root, "sidebar");
        let stack = add(root, panel(R_WIDGET_VBOX, GAP));

        // Primary New Thread action, full width at the top of the sidebar.
        let new_thread = add(
            stack,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::NewConversation),
        );
        class(new_thread, "btn-primary");
        let shortcut = shortcuts::keys("⌘N");
        unsafe {
            let tip = string(&format!("New thread ({shortcut})"));
            Rwidget_set_name(new_thread, c"sidebar-new".as_ptr());
            Rwidget_set_tooltip(new_thread, tip.as_ptr());
            Rwidget_set_accessible_name(new_thread, tip.as_ptr());
        }
        let inner = add(new_thread, panel(R_WIDGET_HBOX, 8.0));
        let compose = icon(inner, "square-pen", 15.0);
        let title = add(inner, label("New thread", 13.0, true));
        let hint = add(inner, label(&shortcut, 11.0, false));
        class(hint, "btn-primary-hint");
        unsafe {
            Rlabel_set_wrap(title, 0);
            Rslot_set_fill(title, 1.0);
            Rlabel_set_wrap(hint, 0);
            Rslot_set_valign(compose, R_VALIGN_CENTER);
            Rslot_set_valign(title, R_VALIGN_CENTER);
            Rslot_set_valign(hint, R_VALIGN_CENTER);
        }

        // Rounded search field spanning the sidebar width below the button.
        let search_field = card(stack, "search-field", 9.0, 4.0);
        unsafe { Rslot_set_valign(search_field, R_VALIGN_CENTER) };
        let search_row = add(search_field, panel(R_WIDGET_HBOX, 6.0));
        let leading = icon(search_row, "search", 14.0);
        unsafe {
            Rslot_set_valign(leading, R_VALIGN_CENTER);
        }
        let search = fill(search_row, input("Search threads", ""));
        class(search, "search-input");
        on_input(search, actions, Action::SidebarSearch);
        unsafe {
            Rwidget_set_name(search, c"sidebar-search".as_ptr());
            Rslot_set_valign(search, R_VALIGN_CENTER);
        }
        let clear = add(
            search_row,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::ClearSidebarSearch),
        );
        class(clear, "icon-btn");
        unsafe {
            Rwidget_set_size(clear, 22.0, 22.0);
            Rwidget_set_tooltip(clear, c"Clear search".as_ptr());
            Rwidget_set_accessible_name(clear, c"Clear search".as_ptr());
        }
        let clear_glyph = icon(clear, "x", 12.0);
        unsafe {
            Rslot_set_halign(clear_glyph, R_HALIGN_CENTER);
            Rslot_set_valign(clear_glyph, R_VALIGN_CENTER);
            Rslot_set_valign(clear, R_VALIGN_CENTER);
        }
        visible(clear, false);

        // Quick navigation strip (Issues & Pull Requests) matching macOS.
        let nav_row = add(stack, panel(R_WIDGET_HBOX, 6.0));
        unsafe { Rwidget_set_name(nav_row, c"sidebar-quick-nav".as_ptr()) };
        for (name, glyph, title, pane) in [
            (
                "sidebar-nav-issues",
                "hash",
                "Issues",
                super::workspace::Pane::Issues,
            ),
            (
                "sidebar-nav-prs",
                "git-pull-request",
                "Pull Requests",
                super::workspace::Pane::PullRequests,
            ),
        ] {
            let btn = fill(
                nav_row,
                empty_button(R_BUTTON_DEFAULT, actions, move |_| Action::OpenPane(pane)),
            );
            class(btn, "chip");
            unsafe {
                Rwidget_set_name(btn, string(name).as_ptr());
                Rwidget_set_tooltip(btn, string(title).as_ptr());
                Rwidget_set_accessible_name(btn, string(title).as_ptr());
            }
            let inner = add(btn, panel(R_WIDGET_HBOX, 5.0));
            let g = icon(inner, glyph, 13.0);
            let lbl = add(inner, label(title, 12.0, false));
            unsafe {
                Rlabel_set_wrap(lbl, 0);
                Rslot_set_valign(g, R_VALIGN_CENTER);
                Rslot_set_valign(lbl, R_VALIGN_CENTER);
            }
        }

        icon_button(
            nav_row,
            "sidebar-nav-usage",
            "bar-chart",
            28.0,
            28.0,
            actions,
            Action::OpenPane(super::workspace::Pane::Usage),
            "Usage",
            "icon-btn",
        );

        add(stack, unsafe { Rwidget_create(R_WIDGET_SEPARATOR) });

        let attention = add(
            stack,
            button("", R_BUTTON_DEFAULT, actions, Action::SidebarAttention),
        );
        class(attention, "chip warn");
        visible(attention, false);

        let scroll = fill(stack, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let content = add(scroll, panel(R_WIDGET_VBOX, 6.0));
        let list = add(content, panel(R_WIDGET_VBOX, 6.0));
        let empty = add(content, label("No conversations", 13.0, false));
        class(empty, "muted");
        unsafe { Rwidget_set_name(empty, c"sidebar-empty".as_ptr()) };
        padding(empty, GAP, GAP);
        visible(empty, false);

        let connection_panel = add(stack, panel(R_WIDGET_VBOX, 6.0));
        unsafe { Rwidget_set_name(connection_panel, c"sidebar-connection-panel".as_ptr()) };
        add(stack, unsafe { Rwidget_create(R_WIDGET_SEPARATOR) });

        let footer = add(stack, panel(R_WIDGET_HBOX, TIGHT));
        unsafe { Rwidget_set_name(footer, c"sidebar-footer".as_ptr()) };
        let connection_status = fill(footer, panel(R_WIDGET_HBOX, 0.0));
        unsafe {
            Rwidget_set_name(connection_status, c"sidebar-connection-status".as_ptr());
            Rslot_set_valign(connection_status, R_VALIGN_CENTER);
        }
        icon_button(
            footer,
            "sidebar-add",
            "plus",
            28.0,
            28.0,
            actions,
            Action::SidebarAdd,
            "Add project…",
            "icon-btn",
        );
        let grouping = add(
            footer,
            empty_button(R_BUTTON_DEFAULT, actions, |anchor| {
                Action::AnchoredMenu(anchor, Box::new(Action::SidebarGrouping))
            }),
        );
        class(grouping, "icon-btn");
        unsafe {
            Rwidget_set_size(grouping, 28.0, 28.0);
            Rwidget_set_name(grouping, c"sidebar-grouping".as_ptr());
            Rwidget_set_tooltip(grouping, c"Group by…".as_ptr());
            Rwidget_set_accessible_name(grouping, c"Group by".as_ptr());
        }
        let grouping_glyph = icon(grouping, "layers", 15.0);
        unsafe {
            Rslot_set_halign(grouping_glyph, R_HALIGN_CENTER);
            Rslot_set_valign(grouping_glyph, R_VALIGN_CENTER);
        }
        icon_button(
            footer,
            "sidebar-settings",
            "settings",
            28.0,
            28.0,
            actions,
            Action::OpenPane(super::workspace::Pane::Settings),
            "Server, Providers & Projects Settings",
            "icon-btn",
        );

        Self {
            root,
            search,
            clear,
            scroll,
            list,
            empty,
            attention,
            connection_panel,
            connection_status,
            entries: HashMap::new(),
            icons: ProjectIcons::default(),
            order: Vec::new(),
            width: 0.0,
            dark: false,
            searching: false,
        }
    }

    /// The width the footer lets the connection chip take, after its three
    /// fixed buttons and the footer's gaps.
    pub fn footer_available(&self) -> f32 {
        const PADDING_X: f32 = 10.0;
        const BUTTONS: f32 = 3.0 * 28.0 + 3.0 * TIGHT;
        (width(self.root) - 2.0 * PADDING_X - BUTTONS).max(0.0)
    }

    pub fn layout(&mut self, dark: bool) {
        let available = width(self.scroll);
        if (available == self.width && dark == self.dark) || available <= 0.0 {
            return;
        }
        self.width = available;
        self.dark = dark;
        // Measure the slots together before changing any labels. Each title
        // change invalidates Raven's layout for the list.
        let widths: Vec<_> = self
            .entries
            .iter()
            .map(|(key, entry)| {
                (
                    key,
                    entry,
                    width(entry.title),
                    width(entry.detail),
                    width(entry.trailing),
                )
            })
            .collect();
        for (key, entry, title, detail, trailing) in widths {
            let heading = is_heading(key);
            fit_label(
                entry.title,
                &entry.full_title,
                if heading { 12.0 } else { 13.0 },
                heading,
                title,
            );
            fit_label(entry.detail, &entry.full_detail, 11.0, false, detail);
            let _ = trailing;
        }
    }

    pub fn refresh_clear(&self) {
        visible(self.clear, !input_text(self.search).is_empty());
    }

    pub fn prefetch_icons(&mut self, send: impl FnMut(IconRequest<'_>) -> bool) {
        self.icons.prefetch(send);
    }

    pub fn icon_result(&mut self, url: &str, bytes: Option<&[u8]>) -> bool {
        self.icons.finish(url, bytes)
    }

    pub fn icons_mut(&mut self) -> &mut ProjectIcons {
        &mut self.icons
    }

    /// Keeps the textures the sidebar and any open composer panel show.
    pub fn reconcile_icons(&mut self, extra: &[ProjectIconView]) {
        let mut sources: Vec<ProjectIconView> = self
            .entries
            .values()
            .filter_map(|entry| entry.icon.source().cloned())
            .collect();
        sources.extend_from_slice(extra);
        self.icons.reconcile(sources.iter());
    }

    pub fn update(&mut self, view: &SidebarView, switched: bool, dark: bool, actions: &Actions) {
        let query = view.search_query.trim().to_lowercase();
        let searching = !query.is_empty();
        let reset_scroll = switched || searching != self.searching;
        self.searching = searching;
        let old_offset = offset(self.scroll);
        let top = rect(self.scroll).0;
        let anchor = self.order.iter().find_map(|key| {
            let (y, height) = rect(self.entries.get(key)?.root);
            (height > 0.0 && y + height > top).then(|| (key.clone(), y - top))
        });
        if switched {
            unsafe { Rwidget_clear_children(self.list) };
            self.entries.clear();
            self.order.clear();
            set_input(self.search, &view.search_query);
        } else if unsafe { Rwindow_get_focused_widget(Rwidget_get_window(self.search)) }
            != self.search
            && input_text(self.search) != view.search_query
        {
            set_input(self.search, &view.search_query);
        }
        self.refresh_clear();
        unsafe {
            Rbutton_set_text(
                self.attention,
                string(&format!(
                    "Needs attention ({})",
                    format_count(view.threads_needing_attention)
                ))
                .as_ptr(),
            );
        }
        visible(self.attention, view.threads_needing_attention > 0);

        let mut order = Vec::new();
        let mut dirty = false;
        let mut put = |key: Key, row: Row<'_>| {
            let heading = is_heading(&key);
            let entry = self.entries.entry(key.clone()).or_insert_with(|| {
                dirty = true;
                let root = unsafe { Rwidget_create(R_WIDGET_BORDER) };
                class(root, "sidebar-row");
                unsafe {
                    Rslot_set_padding(root, if row.indent { 10.0 } else { 0.0 }, 0.0, 0.0, 0.0);
                    match &key {
                        Key::Thread(_, id) => {
                            Rwidget_set_name(root, string(&format!("thread-menu:{id}")).as_ptr())
                        }
                        Key::Project(id) => {
                            Rwidget_set_name(root, string(&format!("project-menu:{id}")).as_ptr())
                        }
                        Key::Terminal(id) => {
                            Rwidget_set_name(root, string(&format!("terminal-menu:{id}")).as_ptr())
                        }
                        Key::Status => Rwidget_set_name(root, c"sidebar-search-pending".as_ptr()),
                        _ => {}
                    }
                }
                let mut button = R_INVALID_ID;
                let controls = if let Some(action) = row.action.clone() {
                    let hit = add(
                        root,
                        empty_button(R_BUTTON_FLAT, actions, move |_| action.clone()),
                    );
                    class(hit, "row-hit");
                    unsafe {
                        Rslot_set_fill(hit, 1.0);
                        Rslot_set_halign(hit, R_HALIGN_FILL);
                        Rwidget_set_accessible_hidden(hit, 0);
                    }
                    button = hit;
                    if let Key::Thread(_, id) | Key::Search(_, id) = &key {
                        unsafe { Rwidget_set_name(button, string(id).as_ptr()) };
                    }
                    add(hit, panel(R_WIDGET_HBOX, 8.0))
                } else {
                    unsafe { Rborder_set_padding(root, 8.0, 4.0, 8.0, 4.0) };
                    add(root, panel(R_WIDGET_HBOX, 8.0))
                };
                let left = fill(controls, panel(R_WIDGET_HBOX, 4.0));
                let chevron = icon(left, "chevron-right", 11.0);
                let semantic = icon(left, "inbox", 13.0);
                let icon_tile = IconTile::new(left);
                if let Key::Project(id) = &key {
                    unsafe {
                        Rwidget_set_name(
                            icon_tile.root,
                            string(&format!("project-icon-{id}")).as_ptr(),
                        );
                    }
                }
                let labels = fill(left, panel(R_WIDGET_VBOX, 0.0));
                let title = add(
                    labels,
                    label("", if heading { 12.0 } else { 13.0 }, heading),
                );
                class(
                    title,
                    if heading {
                        "section-title"
                    } else {
                        "row-title"
                    },
                );
                let detail = add(labels, label("", 11.0, false));
                class(detail, "row-detail");
                let badge = unsafe { Rwidget_create(R_WIDGET_BORDER) };
                class(badge, "count-badge");
                unsafe {
                    Rborder_set_padding(badge, 7.0, 2.0, 7.0, 2.0);
                    Rwidget_set_min_size(badge, 22.0, -1.0);
                    Rslot_set_valign(badge, R_VALIGN_CENTER);
                }
                add(controls, badge);
                let badge_label = add(badge, label("", 10.5, false));
                class(badge_label, "meta");
                unsafe { Rlabel_set_wrap(badge_label, 0) };
                let right = add(controls, panel(R_WIDGET_VBOX, 0.0));
                let trailing = add(right, label("", 11.0, false));
                class(trailing, "row-status");
                unsafe {
                    Rlabel_set_wrap(trailing, 0);
                    Rslot_set_halign(trailing, R_HALIGN_RIGHT);
                    Rslot_set_valign(trailing, R_VALIGN_CENTER);
                    Rslot_set_valign(right, R_VALIGN_CENTER);
                }
                let glyphs = add(right, panel(R_WIDGET_HBOX, 3.0));
                unsafe { Rslot_set_halign(glyphs, R_HALIGN_RIGHT) };
                let marks = add(glyphs, panel(R_WIDGET_HBOX, 4.0));
                let pin = icon(glyphs, "pin", 11.0);
                let unread = icon(glyphs, "circle-dot", 11.0);
                let running = icon(glyphs, "loader", 11.0);
                unsafe {
                    for label in [title, detail] {
                        Rlabel_set_wrap(label, 0);
                        Rslot_set_valign(label, R_VALIGN_CENTER);
                        Rwidget_set_clipping(label, 1);
                    }
                    for glyph in [
                        left,
                        chevron,
                        semantic,
                        icon_tile.root,
                        badge,
                        right,
                        glyphs,
                        marks,
                        pin,
                        unread,
                        running,
                    ] {
                        Rslot_set_valign(glyph, R_VALIGN_CENTER);
                    }
                    if button != R_INVALID_ID {
                        Rwidget_set_accessible_hidden(controls, 1);
                    } else if heading {
                        Rwidget_set_accessible_role(title, R_ROLE_HEADING);
                    }
                }
                visible(chevron, false);
                visible(semantic, false);
                visible(badge, false);
                visible(right, false);
                Entry {
                    root,
                    button,
                    title,
                    detail,
                    chevron,
                    semantic,
                    icon: icon_tile,
                    badge,
                    badge_label,
                    right,
                    trailing,
                    pin,
                    unread,
                    running,
                    marks,
                    marks_shown: Default::default(),
                    trailing_text: String::new(),
                    full_title: String::new(),
                    full_detail: String::new(),
                    full_trailing: String::new(),
                    selected: false,
                    tone: "",
                    trailing_classes: "row-status".into(),
                }
            });
            unsafe {
                let description = [
                    row.selected.then_some("Selected"),
                    row.expanded
                        .map(|expanded| if expanded { "Expanded" } else { "Collapsed" }),
                    (!row.detail.is_empty()).then_some(row.detail),
                    (!row.trailing.is_empty()).then_some(row.trailing),
                ]
                .into_iter()
                .flatten()
                .chain(row.marks.iter().map(|mark| mark.tip.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
                if entry.button != R_INVALID_ID {
                    Rwidget_set_accessible_name(entry.button, string(row.title).as_ptr());
                    Rwidget_set_tooltip(entry.button, string(row.title).as_ptr());
                    Rwidget_set_accessible_description(entry.button, string(&description).as_ptr());
                }
            }
            if entry.selected != row.selected {
                entry.selected = row.selected;
                unsafe {
                    if row.selected {
                        Rwidget_add_class(entry.root, c"sidebar-selected".as_ptr());
                        if entry.button != R_INVALID_ID {
                            Rwidget_add_class(entry.button, c"selected-hit".as_ptr());
                        }
                        if !heading {
                            Rwidget_add_class(entry.title, c"row-title-on-accent".as_ptr());
                            Rwidget_add_class(entry.detail, c"row-detail-on-accent".as_ptr());
                        } else {
                            Rwidget_add_class(entry.title, c"section-title-on-accent".as_ptr());
                        }
                    } else {
                        Rwidget_remove_class(entry.root, c"sidebar-selected".as_ptr());
                        if entry.button != R_INVALID_ID {
                            Rwidget_remove_class(entry.button, c"selected-hit".as_ptr());
                        }
                        Rwidget_remove_class(entry.title, c"row-title-on-accent".as_ptr());
                        Rwidget_remove_class(entry.detail, c"row-detail-on-accent".as_ptr());
                        Rwidget_remove_class(entry.title, c"section-title-on-accent".as_ptr());
                    }
                }
            }
            let trailing_classes = if row.selected {
                "row-status row-status-on-accent".to_owned()
            } else if row.tone == "failed" {
                "row-status row-status-failed".to_owned()
            } else if row.tone == "plan" {
                "row-status row-status-plan".to_owned()
            } else {
                "row-status".to_owned()
            };
            if entry.trailing_classes != trailing_classes {
                entry.trailing_classes = trailing_classes.clone();
                class(entry.trailing, &trailing_classes);
            }
            entry.tone = row.tone;
            if entry.full_title != row.title
                || entry.full_detail != row.detail
                || entry.trailing_text != row.trailing
            {
                entry.trailing_text = row.trailing.into();
                entry.full_title = row.title.into();
                entry.full_detail = row.detail.into();
                entry.full_trailing = row.trailing.into();
                dirty = true;
            }
            if let Some(expanded) = row.expanded {
                unsafe {
                    Rimage_set_texture(
                        entry.chevron,
                        icons::texture(if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        }),
                    );
                }
                visible(entry.chevron, true);
            } else {
                visible(entry.chevron, false);
            }
            if let Some(name) = row.semantic {
                unsafe { Rimage_set_texture(entry.semantic, icons::texture(name)) };
                visible(entry.semantic, true);
            } else {
                visible(entry.semantic, false);
            }
            if entry.icon.source().is_some() != row.icon.is_some() {
                dirty = true;
            }
            entry.icon.update(row.icon, dark, &mut self.icons);
            set_label(entry.title, row.title);
            set_label(entry.detail, row.detail);
            visible(entry.detail, !row.detail.is_empty() && !row.count_badge);
            if row.count_badge {
                set_label(entry.badge_label, row.trailing);
                visible(entry.badge, !row.trailing.is_empty());
                visible(entry.right, false);
            } else {
                visible(entry.badge, false);
                set_label(entry.trailing, row.trailing);
                visible(entry.trailing, !row.trailing.is_empty());
                visible(entry.pin, row.pinned);
                visible(entry.unread, row.unread);
                visible(entry.running, row.running);
                if entry.marks_shown.0 != row.marks || entry.marks_shown.1 != row.selected {
                    unsafe { Rwidget_clear_children(entry.marks) };
                    for mark in &row.marks {
                        let line = super::widgets::row(entry.marks, 2.0);
                        unsafe {
                            Rslot_set_valign(line, R_VALIGN_CENTER);
                            Rwidget_set_tooltip(line, string(&mark.tip).as_ptr());
                        }
                        if let Some(glyph) = mark.glyph {
                            let glyph = icon(line, glyph, 11.0);
                            unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
                        }
                        if !mark.text.is_empty() {
                            let classes = if row.selected {
                                "row-status row-status-on-accent"
                            } else {
                                mark.classes
                            };
                            word(line, &mark.text, 10.5, classes);
                        }
                    }
                    entry.marks_shown = (row.marks.clone(), row.selected);
                    dirty = true;
                }
                visible(entry.marks, !row.marks.is_empty());
                let has_glyphs = row.pinned || row.unread || row.running || !row.marks.is_empty();
                visible(entry.right, !row.trailing.is_empty() || has_glyphs);
            }
            order.push(key);
        };

        let mut conversations = 0;
        macro_rules! thread {
            ($group:expr, $row:expr, $project:expr) => {{
                let row: &ThreadRowView = $row;
                let mut spec = Row::new(if row.title.is_empty() {
                    "Untitled conversation"
                } else {
                    &row.title
                });
                let mut parts: Vec<&str> = Vec::new();
                if !row.project_title.is_empty() {
                    parts.push(&row.project_title);
                }
                if !row.model_label.is_empty() {
                    parts.push(&row.model_label);
                }
                if let Some(branch) = &row.branch
                    && !branch.is_empty()
                {
                    parts.push(branch);
                }
                let detail = parts.join(" · ");
                spec.detail = &detail;
                let badge = if row.plan_ready {
                    "Plan ready"
                } else if !row.status_label.is_empty() {
                    &row.status_label
                } else {
                    &row.age
                };
                spec.trailing = badge;
                spec.marks = marks(row);
                spec.tone = if row.plan_ready || (row.plan_mode && row.status == "working") {
                    "plan"
                } else if row.status == "failed"
                    || row.status_label.eq_ignore_ascii_case("failed")
                    || row.status_label.to_ascii_lowercase().contains("error")
                {
                    "failed"
                } else {
                    ""
                };
                spec.icon = $project.then_some(&row.project_icon);
                spec.selected = view.selected_thread_id.as_deref() == Some(&row.id);
                spec.indent = true;
                spec.pinned = row.pinned;
                spec.unread = row.unread;
                spec.running = row.status == "working";
                spec.action = Some(Action::core(Event::SelectThread {
                    thread_id: row.id.clone(),
                }));
                put(Key::Thread($group.into(), row.id.clone()), spec);
                conversations += 1;
            }};
        }

        if !searching && !view.terminal_attention.is_empty() {
            let mut heading = Row::new("Terminal activity");
            heading.semantic = Some("terminal");
            put(Key::Heading("terminals"), heading);
            for terminal in &view.terminal_attention {
                let status =
                    terminal_status(terminal.agent.as_ref().map_or("", |agent| &agent.activity));
                let place = place(terminal.reported_cwd.as_deref().unwrap_or(&terminal.cwd));
                let place = match super::schedule::ago(&terminal.updated_at) {
                    Some(ago) => format!("{place} · {ago}"),
                    None => place,
                };
                let mut row = Row::new(terminal.title.as_deref().unwrap_or(&terminal.label));
                row.detail = &place;
                row.trailing = status;
                row.indent = true;
                row.action = Some(Action::OpenTerminal {
                    thread_id: terminal.thread_id.clone(),
                    terminal_id: terminal.terminal_id.clone(),
                });
                put(Key::Terminal(terminal.instance_id.clone()), row);
            }
        }

        let show_messages = searching && (view.searching || !view.search_results.is_empty());
        if show_messages {
            let mut row = Row::new("Messages");
            row.semantic = Some("message-square");
            put(Key::Heading("messages"), row);
        }
        if searching && view.searching {
            let mut row = Row::new("Searching messages…");
            row.semantic = Some("loader");
            put(Key::Status, row);
        }
        let listed_icons: HashMap<_, _> = if show_messages && !view.searching {
            view.projects
                .iter()
                .flat_map(|project| project.threads.iter().chain(&project.earlier))
                .chain(view.sections.iter().flat_map(|section| &section.rows))
                .chain(&view.settled)
                .chain(&view.snoozed)
                .map(|row| (row.id.as_str(), &row.project_icon))
                .collect()
        } else {
            HashMap::new()
        };
        let message_icon = ProjectIconView {
            kind: "symbol".into(),
            symbol: "message-square-dashed".into(),
            color: "gray".into(),
            ..Default::default()
        };
        for (index, hit) in view
            .search_results
            .iter()
            .enumerate()
            .filter(|_| searching && !view.searching)
        {
            let detail = [&hit.project_title, &hit.snippet]
                .into_iter()
                .filter(|text| !text.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" · ");
            let mut row = Row::new(if hit.title.is_empty() {
                "Untitled conversation"
            } else {
                &hit.title
            });
            row.detail = &detail;
            row.icon = Some(
                listed_icons
                    .get(hit.thread_id.as_str())
                    .copied()
                    .unwrap_or(&message_icon),
            );
            row.indent = true;
            row.action = Some(Action::core(Event::SelectThread {
                thread_id: hit.thread_id.clone(),
            }));
            put(Key::Search(index, hit.thread_id.clone()), row);
        }
        if searching {
            let mut seen = HashSet::new();
            let rows = if view.grouping == "project" {
                view.projects
                    .iter()
                    .flat_map(|project| project.threads.iter().chain(&project.earlier))
                    .chain(&view.settled)
                    .chain(&view.snoozed)
                    .collect::<Vec<_>>()
            } else {
                view.sections
                    .iter()
                    .flat_map(|section| &section.rows)
                    .collect::<Vec<_>>()
            };
            for row in rows
                .into_iter()
                .filter(|row| row.title.to_lowercase().contains(&query) && seen.insert(&row.id))
            {
                if conversations == 0 {
                    let mut heading = Row::new("Conversations");
                    heading.semantic = Some("message-square");
                    put(Key::Heading("conversations"), heading);
                }
                thread!("search", row, true);
            }
        } else if view.grouping == "project" {
            for project in &view.projects {
                let expanded = project.expanded;
                let mut row = Row::new(&project.title);
                row.expanded = Some(expanded);
                row.icon = Some(&project.icon);
                let count = format_count(
                    project.threads.len() as u32 + project.hidden_count + project.earlier_count,
                );
                row.trailing = &count;
                row.count_badge = true;
                row.action = Some(Action::core(Event::ToggleProject {
                    project_id: project.id.clone(),
                }));
                put(Key::Project(project.id.clone()), row);
                if expanded {
                    for thread in project.threads.iter().chain(&project.earlier) {
                        thread!(project.id.as_str(), thread, false);
                    }
                    if project.hidden_count > 0
                        || project.earlier_count > project.earlier.len() as u32
                    {
                        let mut row = Row::new("Show more");
                        row.indent = true;
                        row.action = Some(Action::core(Event::ShowAllThreads {
                            project_id: project.id.clone(),
                        }));
                        put(Key::MoreProject(project.id.clone()), row);
                    }
                }
            }
            for (key, title, semantic, rows) in [
                ("settled", "Settled", "circle-check", &view.settled),
                ("snoozed", "Snoozed", "clock", &view.snoozed),
            ] {
                if !rows.is_empty() {
                    let mut heading = Row::new(title);
                    heading.semantic = Some(semantic);
                    put(Key::Section(key.into()), heading);
                    for row in rows {
                        thread!(key, row, true);
                    }
                }
            }
        } else {
            for section in &view.sections {
                let count = format_count(section.count);
                let mut row = Row::new(&section.title);
                row.semantic = Some(section_icon(&section.kind, &section.title));
                row.expanded = Some(section.expanded);
                row.trailing = &count;
                row.count_badge = true;
                row.action = Some(Action::core(Event::ToggleSection {
                    section: section.kind.clone(),
                }));
                put(Key::Section(section.kind.clone()), row);
                for thread in &section.rows {
                    thread!(section.kind.as_str(), thread, true);
                }
                if section.expanded && section.hidden_count > 0 {
                    let mut row = Row::new("Show more");
                    row.indent = true;
                    row.action = Some(Action::core(Event::ShowAllInSection {
                        section: section.kind.clone(),
                    }));
                    put(Key::MoreSection(section.kind.clone()), row);
                }
            }
        }
        set_label(
            self.empty,
            if searching {
                "No matches"
            } else {
                "No conversations"
            },
        );
        visible(
            self.empty,
            if searching {
                !show_messages && conversations == 0
            } else {
                order.is_empty()
            },
        );
        if dirty {
            self.width = 0.0;
        }
        let order_changed = order != self.order || reset_scroll;
        if !order_changed {
            return;
        }

        let window = unsafe { Rwidget_get_window(self.root) };
        let focus = unsafe { Rwindow_get_focused_widget(window) };
        let keep: HashSet<_> = order.iter().collect();
        self.entries.retain(|key, entry| {
            if keep.contains(key) {
                return true;
            }
            unsafe { Rwidget_destroy(entry.root) };
            false
        });
        for (index, key) in order.iter().enumerate() {
            let root = self.entries[key].root;
            let index = i32::try_from(index).expect("sidebar row fits in an int");
            unsafe {
                if Rwidget_get_child(self.list, index) != root {
                    Rwidget_insert_child(self.list, root, index);
                }
            }
        }
        self.order = order;
        self.width = 0.0;
        unsafe {
            if focus != R_INVALID_ID
                && Rwidget_is_valid(focus) != 0
                && Rwidget_get_window(focus) == window
                && Rwindow_get_focused_widget(window) != focus
            {
                Rwidget_focus(focus);
            }
            Rscroll_box_set_offset(
                self.scroll,
                0.0,
                if reset_scroll { 0.0 } else { old_offset },
            );
            if !reset_scroll
                && let Some((key, y)) = anchor
                && let Some(entry) = self.entries.get(&key)
            {
                let shift = rect(entry.root).0 - rect(self.scroll).0 - y;
                Rscroll_box_set_offset(self.scroll, 0.0, offset(self.scroll) + shift);
            }
        }
    }
}

fn is_heading(key: &Key) -> bool {
    matches!(key, Key::Project(_) | Key::Section(_) | Key::Heading(_))
}

fn section_icon(kind: &str, title: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "inbox" => "inbox",
        "running" => "loader",
        "inactive" => "archive",
        "archived" => "archive",
        _ => match title.to_ascii_lowercase().as_str() {
            "inbox" => "inbox",
            "running" => "loader",
            "inactive" | "archived" => "archive",
            "settled" => "circle-check",
            "snoozed" => "clock",
            _ => "inbox",
        },
    }
}

fn format_count(value: u32) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
