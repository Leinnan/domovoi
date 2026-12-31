//! The Terminals workspace: every terminal of the selected server, the
//! threads' terminals and standalone shells alike, found again after
//! detaching. One screen is drawn, the selected terminal's, by the same
//! canvas the thread panel uses.

use domovoi_core::Event;
use domovoi_core::view::WorkspaceTerminalsView;
use raven::*;

use super::terminal::{Canvas, Dialect, ResizeTarget};
use super::ui::Action;
use super::widgets::*;

pub(crate) struct HostTerminals {
    pub root: Rid,
    list: Rid,
    notice: Rid,
    screen: Canvas,
    form: Rid,
    name: Rid,
    cwd: Rid,
    actions: Rid,
    rename: Option<(String, Rid)>,
    remembered: Option<Remembered>,
}

/// What the pane was built from, so it is rebuilt only when it changed.
struct Remembered {
    asked: bool,
    available: bool,
    rows: Vec<Row>,
    selected: Option<String>,
    watching: bool,
    exited: bool,
    scrollback: u32,
    has_screen: bool,
}

#[derive(Clone)]
struct Row {
    id: String,
    name: String,
    thread_id: Option<String>,
    subtitle: String,
    running: bool,
    restored: bool,
    agent_label: Option<String>,
    open: bool,
    watching: bool,
    selected: bool,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.thread_id == other.thread_id
            && self.subtitle == other.subtitle
            && self.running == other.running
            && self.restored == other.restored
            && self.agent_label == other.agent_label
            && self.open == other.open
            && self.watching == other.watching
            && self.selected == other.selected
    }
}

impl PartialEq for Remembered {
    fn eq(&self, other: &Self) -> bool {
        self.asked == other.asked
            && self.available == other.available
            && self.rows == other.rows
            && self.selected == other.selected
            && self.watching == other.watching
            && self.exited == other.exited
            && self.scrollback == other.scrollback
            && self.has_screen == other.has_screen
    }
}

impl HostTerminals {
    pub(crate) fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_MD));
        unsafe {
            Rwidget_set_accessible_name(root, c"Terminals workspace".as_ptr());
        }
        let form = panel(R_WIDGET_HBOX, SPACE_SM);
        add(root, form);
        let name = fill(form, input("Name (optional)", ""));
        unsafe { Rwidget_set_name(name, c"host-terminal-name".as_ptr()) };
        let cwd = fill(form, input("Starting directory (optional)", ""));
        unsafe { Rwidget_set_name(cwd, c"host-terminal-cwd".as_ptr()) };
        add(
            form,
            button(
                "New Terminal",
                R_BUTTON_PRIMARY,
                actions,
                Action::CreateHostTerminal,
            ),
        );
        let notice = add(root, label("", 13.0, false));
        class(notice, "muted");
        unsafe { Rlabel_set_wrap(notice, 0) };
        let actions_row = add(root, panel(R_WIDGET_HBOX, SPACE_SM));
        visible(actions_row, false);
        let body = fill(root, panel(R_WIDGET_HBOX, SPACE_MD));
        let list = fill(body, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let column = add(list, panel(R_WIDGET_VBOX, 2.0));
        let screen = fill(body, panel(R_WIDGET_VBOX, 0.0));
        let canvas = Canvas::new(screen, actions, Dialect::Workspace);

        Self {
            root,
            list: column,
            notice,
            screen: canvas,
            form,
            name,
            cwd,
            actions: actions_row,
            rename: None,
            remembered: None,
        }
    }

    pub(crate) fn focus(&self) {
        unsafe { Rwidget_focus(self.screen.widget()) };
    }

    pub(crate) fn resize_event(&mut self) -> Option<Event> {
        self.screen.resize_event(ResizeTarget::Workspace)
    }

    /// The new-terminal form's optional name and starting directory.
    pub(crate) fn draft(&self) -> Option<(String, String)> {
        let name = input_text(self.name).trim().to_owned();
        let cwd = input_text(self.cwd).trim().to_owned();
        (!name.is_empty() || !cwd.is_empty()).then_some((name, cwd))
    }

    /// The rename field, when one is open and filled in.
    pub(crate) fn rename_value(&self) -> Option<(String, String)> {
        let (id, field) = self.rename.as_ref()?;
        let value = input_text(*field).trim().to_owned();
        (!value.is_empty()).then(|| (id.clone(), value))
    }

    pub(crate) fn cancel_rename(&mut self) {
        if let Some((_, field)) = self.rename.take() {
            unsafe { Rwidget_destroy(Rwidget_get_parent(field)) };
        }
    }

    pub(crate) fn update(&mut self, view: &WorkspaceTerminalsView, actions: &Actions) {
        let screen = view.screens.first();
        let rows: Vec<Row> = view
            .entries
            .iter()
            .map(|entry| Row {
                id: entry.id.clone(),
                name: entry.name.clone(),
                thread_id: entry.thread_id.clone(),
                subtitle: match super::schedule::ago(&entry.updated_at) {
                    Some(ago) if entry.subtitle.is_empty() => ago,
                    Some(ago) => format!("{} · {ago}", entry.subtitle),
                    None => entry.subtitle.clone(),
                },
                running: entry.running,
                restored: entry.restored,
                agent_label: entry.agent.as_ref().map(|agent| {
                    let who = match agent.agent.as_str() {
                        "claudeCode" => "Claude Code",
                        "codex" => "Codex",
                        other => other,
                    };
                    let state = match agent.activity.as_str() {
                        "needsInput" => "needs input",
                        "working" => "working",
                        "finished" => "finished",
                        "idle" => "idle",
                        other => other,
                    };
                    format!("{who} · {state}")
                }),
                open: entry.open,
                watching: entry.watching,
                selected: entry.selected,
            })
            .collect();
        let remembered = Remembered {
            asked: view.asked,
            available: view.available,
            rows,
            selected: view.selected.clone(),
            watching: screen.is_some_and(|screen| screen.watching),
            exited: screen.is_some_and(|screen| screen.exited),
            scrollback: screen.map_or(0, |screen| screen.scrollback_offset),
            has_screen: screen.is_some(),
        };
        let unchanged = self.remembered.as_ref() == Some(&remembered);
        if unchanged && self.rename.is_none() {
            self.screen.update(screen, view.selected.as_deref());
            return;
        }
        let saved_rename = self
            .rename
            .take()
            .map(|(id, field)| (id, input_text(field)));
        let selection_changed = self
            .remembered
            .as_ref()
            .is_some_and(|was| was.selected != remembered.selected);
        let rows = remembered.rows.clone();
        self.remembered = Some(remembered);

        if !view.asked {
            set_label(self.notice, "Asking the server for its terminals…");
            visible(self.notice, true);
            visible(self.form, false);
            visible(self.actions, false);
            self.screen.update(None, None);
            return;
        }
        if !view.available {
            set_label(
                self.notice,
                "This server is older than the Terminals workspace. Update the server to see and keep shells here.",
            );
            visible(self.notice, true);
            visible(self.form, false);
            visible(self.actions, false);
            self.screen.update(None, None);
            return;
        }
        self.build_list(&rows, actions);
        self.build_actions(&rows, actions);
        self.screen.update(screen, view.selected.as_deref());
        let status = match screen {
            None => "Select a terminal to see it here. A shell opened on another device starts in watch mode.".to_owned(),
            Some(screen) if screen.scrollback_offset > 0 => {
                format!("{} lines back", screen.scrollback_offset)
            }
            Some(screen) if screen.exited => {
                if screen.has_saved_screen {
                    "Saved screen · shell ended. Open Fresh Shell starts one like it.".into()
                } else {
                    "Shell ended.".into()
                }
            }
            Some(screen) if screen.watching => "Watching · Take Control to send input".into(),
            Some(_) => String::new(),
        };
        set_label(self.notice, &status);
        visible(self.notice, !status.is_empty());
        if let Some((id, draft)) = saved_rename
            && rows.iter().any(|row| row.id == id && row.selected)
        {
            self.open_rename(&id, &draft, actions);
        }
        if selection_changed {
            self.focus();
        }
    }

    fn build_list(&mut self, rows: &[Row], actions: &Actions) {
        unsafe { Rwidget_clear_children(self.list) };
        if rows.is_empty() {
            let empty = add(
                self.list,
                label(
                    "No terminals on this server yet. New Terminal starts one.",
                    13.0,
                    false,
                ),
            );
            class(empty, "muted");
            return;
        }
        for row in rows {
            let item = add(self.list, panel(R_WIDGET_VBOX, 2.0));
            class(item, "card");
            unsafe { Rborder_set_padding(item, SPACE_SM, SPACE_SM, SPACE_SM, SPACE_SM) };
            let open = Action::core(match &row.thread_id {
                Some(thread_id) => Event::WorkspaceOpenThreadTerminal {
                    thread_id: thread_id.clone(),
                    terminal_id: row.id.clone(),
                },
                None => Event::WorkspaceSelect {
                    terminal_id: row.id.clone(),
                },
            });
            let open_button = fill(item, button(&row.name, R_BUTTON_FLAT, actions, open));
            if row.selected {
                class(open_button, "active");
            }
            let mut badges: Vec<&str> = Vec::new();
            if row.thread_id.is_some() {
                badges.push("thread");
            }
            if !row.running {
                badges.push(if row.restored { "restored" } else { "ended" });
            } else if row.open && row.watching {
                badges.push("watching");
            }
            if let Some(agent) = row.agent_label.as_deref() {
                badges.push(agent);
            }
            if !badges.is_empty() {
                let chips = add(item, panel(R_WIDGET_HBOX, 4.0));
                for badge in badges {
                    let chip = add(chips, label(badge, 11.0, false));
                    class(chip, "chip");
                }
            }
            if !row.subtitle.is_empty() {
                let subtitle = add(item, label(&row.subtitle, 12.0, false));
                class(subtitle, "muted");
            }
        }
    }

    fn build_actions(&mut self, rows: &[Row], actions: &Actions) {
        unsafe { Rwidget_clear_children(self.actions) };
        let Some(selected) = rows.iter().find(|row| row.selected) else {
            visible(self.actions, false);
            return;
        };
        visible(self.actions, true);
        let id = selected.id.clone();
        if selected.running {
            let (label, intent) = if selected.watching {
                (
                    "Take Control",
                    Action::core(Event::WorkspaceTakeControl {
                        terminal_id: id.clone(),
                    }),
                )
            } else {
                (
                    "Watch",
                    Action::core(Event::WorkspaceWatch {
                        terminal_id: id.clone(),
                    }),
                )
            };
            add(
                self.actions,
                button(label, R_BUTTON_DEFAULT, actions, intent),
            );
            add(
                self.actions,
                button(
                    "Detach",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::WorkspaceDetach {
                        terminal_id: id.clone(),
                    }),
                ),
            );
            add(
                self.actions,
                button(
                    "Stop",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::Confirm {
                        title: "Stop this shell?".into(),
                        detail: "The shell and its processes end. Its record stays on the server."
                            .into(),
                        event: Box::new(Event::WorkspaceStop {
                            terminal_id: id.clone(),
                        }),
                    },
                ),
            );
        } else {
            add(
                self.actions,
                button(
                    "Open Fresh Shell",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::WorkspaceReopenFresh {
                        terminal_id: id.clone(),
                    }),
                ),
            );
            add(
                self.actions,
                button(
                    "Remove",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::Confirm {
                        title: "Remove this shell's record?".into(),
                        detail: "The ended shell's record is deleted from the server.".into(),
                        event: Box::new(Event::WorkspaceRemove {
                            terminal_id: id.clone(),
                        }),
                    },
                ),
            );
        }
        add(
            self.actions,
            button(
                "Rename",
                R_BUTTON_DEFAULT,
                actions,
                Action::BeginHostTerminalRename(selected.name.clone()),
            ),
        );
    }

    pub(crate) fn begin_rename(&mut self, name: &str, actions: &Actions) {
        let id = self
            .remembered
            .as_ref()
            .and_then(|remembered| remembered.selected.clone())
            .unwrap_or_default();
        self.open_rename(&id, name, actions);
    }

    fn open_rename(&mut self, id: &str, name: &str, actions: &Actions) {
        if self.rename.is_some() {
            return;
        }
        let row = add(self.actions, panel(R_WIDGET_HBOX, SPACE_SM));
        let id = id.to_owned();
        let field = fill(row, input("Terminal name", name));
        add(
            row,
            button(
                "Save name",
                R_BUTTON_PRIMARY,
                actions,
                Action::SubmitHostTerminalRename,
            ),
        );
        add(
            row,
            button(
                "Cancel",
                R_BUTTON_FLAT,
                actions,
                Action::CancelHostTerminalRename,
            ),
        );
        self.rename = Some((id, field));
        unsafe { Rwidget_focus(field) };
    }
}
