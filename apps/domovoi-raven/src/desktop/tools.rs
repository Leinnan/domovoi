//! The Tools pane: the MCP servers and skill switches every agent gets, for
//! all projects or for one, with the editor and the import from the agents'
//! own files.
//!
//! The editor's fields are built once per opened editor and read when it is
//! saved, so a rerender never takes away what is being typed, and a
//! sensitive value goes no further than the save.

use domovoi_core::view::{ToolEditorView, ToolServerRowView, ToolVariableView, ToolsView};
use domovoi_core::{Event, ToolServerDraft, ToolVariableDraft};
use raven::*;

use super::ui::Action;
use super::widgets::*;

/// What a button of the editor asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolOp {
    Save,
    /// Command or address: the other one's fields go away.
    Kind,
    AddVariable,
    RemoveVariable(usize),
    /// A variable became sensitive, or no longer is.
    Sensitive(usize),
    /// Sends the pasted address of a server's sign-in.
    CompleteSignIn(String),
}

struct Variable {
    key: usize,
    row: Rid,
    name: Rid,
    value: Rid,
    sensitive: Rid,
    saved: bool,
}

struct Form {
    id: String,
    name: Rid,
    kind: Rid,
    command_part: Rid,
    command: Rid,
    args: Rid,
    url_part: Rid,
    url: Rid,
    client_id: Rid,
    variables_title: Rid,
    variables: Rid,
    rows: Vec<Variable>,
    next_key: usize,
    status: Rid,
    status_shown: Option<(bool, String, bool)>,
}

pub struct Tools {
    pub root: Rid,
    scroll: Rid,
    list: Rid,
    editor_scroll: Rid,
    editor: Rid,
    form: Option<Form>,
    /// The field for a sign-in's pasted address, and its server.
    paste: Option<(String, Rid)>,
    previous: Option<(ToolsView, bool)>,
}

fn act(action: &str, name: &str, value: &str) -> Action {
    Action::core(Event::AgentTools {
        action: action.into(),
        name: name.into(),
        value: value.into(),
    })
}

fn on_or_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn page(root: Rid, scroll_name: &str) -> (Rid, Rid) {
    let scroll = name(
        fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) }),
        scroll_name,
    );
    let column = add(scroll, panel(R_WIDGET_VBOX, SPACE_MD));
    unsafe {
        Rwidget_set_size(column, 760.0, -1.0);
        Rslot_set_halign(column, R_HALIGN_CENTER);
        Rslot_set_padding(column, 28.0, 12.0, 28.0, 24.0);
    }
    (scroll, column)
}

impl Tools {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_SM));
        let toolbar = row(root, SPACE_SM);
        for (title, pane) in [
            ("Settings", super::workspace::Pane::Settings),
            ("Close", super::workspace::Pane::Chat),
        ] {
            chip(toolbar, title, actions, Action::OpenPane(pane));
        }
        let (scroll, list) = page(root, "tools-scroll");
        let (editor_scroll, editor) = page(root, "tool-editor-scroll");
        visible(editor_scroll, false);
        Self {
            root,
            scroll,
            list,
            editor_scroll,
            editor,
            form: None,
            paste: None,
            previous: None,
        }
    }

    pub fn update(&mut self, view: &ToolsView, connected: bool, actions: &Actions) {
        if self
            .previous
            .as_ref()
            .is_some_and(|(shown, was)| *was == connected && shown == view)
        {
            return;
        }
        visible(self.scroll, view.editor.is_none());
        visible(self.editor_scroll, view.editor.is_some());
        match &view.editor {
            Some(editor) => {
                if self.form.as_ref().is_none_or(|form| form.id != editor.id) {
                    unsafe { Rwidget_clear_children(self.editor) };
                    self.form = Some(build(self.editor, editor, actions));
                }
                if let Some(form) = self.form.as_mut() {
                    form.status(editor, connected, actions);
                }
            }
            None => {
                if self.form.take().is_some() {
                    unsafe { Rwidget_clear_children(self.editor) };
                }
                // What was pasted outlives the redraw.
                let typed = self
                    .paste
                    .take()
                    .map(|(server, field)| (server, input_text(field)));
                redraw(self.list, self.scroll, || {
                    self.paste = draw(self.list, view, connected, actions);
                });
                if let (Some((server, field)), Some((was, text))) = (&self.paste, &typed)
                    && server == was
                {
                    unsafe { Rtext_input_set_text(*field, string(text).as_ptr()) };
                }
            }
        }
        self.previous = Some((view.clone(), connected));
    }

    /// Does what a button of the editor asks for; the draft to save, if it
    /// was that one.
    pub fn op(&mut self, op: ToolOp, actions: &Actions) -> Option<Event> {
        if let ToolOp::CompleteSignIn(server) = &op {
            let (_, field) = self.paste.as_ref().filter(|(name, _)| name == server)?;
            return Some(Event::AgentTools {
                action: "completeSignIn".into(),
                name: server.clone(),
                value: input_text(*field),
            });
        }
        let form = self.form.as_mut()?;
        match op {
            ToolOp::CompleteSignIn(_) => {}
            ToolOp::Save => {
                return Some(Event::SaveToolServer {
                    draft: form.draft(),
                });
            }
            ToolOp::Kind => form.show_kind(),
            ToolOp::AddVariable => form.add(&ToolVariableView::new_sensitive(), actions),
            ToolOp::RemoveVariable(key) => {
                if let Some(at) = form.rows.iter().position(|row| row.key == key) {
                    let row = form.rows.remove(at);
                    unsafe { Rwidget_destroy(row.row) };
                }
            }
            ToolOp::Sensitive(key) => {
                if let Some(row) = form.rows.iter().find(|row| row.key == key) {
                    let on = unsafe { Rcheckbox_is_checked(row.sensitive) };
                    unsafe { Rtext_input_set_password(row.value, on) };
                }
            }
        }
        None
    }
}

trait NewVariable {
    fn new_sensitive() -> Self;
}

impl NewVariable for ToolVariableView {
    fn new_sensitive() -> Self {
        Self {
            name: String::new(),
            value: String::new(),
            sensitive: true,
            saved: false,
        }
    }
}

/// The list; the field it has for a pasted address, if it has one.
fn draw(list: Rid, view: &ToolsView, connected: bool, actions: &Actions) -> Option<(String, Rid)> {
    if !connected {
        note(list, "Connect to the server to manage its tools.", "muted");
        return None;
    }
    if !view.supported {
        note(
            list,
            "Update Domovoi on this server to manage its tools.",
            "muted",
        );
        return None;
    }
    let scope = row(list, SPACE_SM);
    word(scope, "Settings for", 13.0, "");
    let combo = add(scope, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    unsafe { Rwidget_set_accessible_name(combo, c"Settings for".as_ptr()) };
    name(combo, "tools-scope");
    combo_items(
        combo,
        view.scopes.iter().map(|choice| choice.label.as_str()),
        view.scopes.iter().position(|c| c.value == view.scope),
    );
    let scopes = view.scopes.clone();
    on_combo(combo, actions, move |index| {
        let chosen = usize::try_from(index).ok().and_then(|i| scopes.get(i));
        act("scope", "", chosen.map_or("", |choice| &choice.value))
    });

    if view.import_open {
        draw_import(list, view, actions);
        return None;
    }

    let servers = card_column(list, SPACE_SM);
    heading(servers, "MCP servers");
    note(
        servers,
        "Every agent gets these servers at its next turn, and asks before it uses their tools as it does for others. A thread can switch them for itself.",
        "muted",
    );
    if !view.loaded {
        note(servers, "Loading tools…", "muted");
    }
    let mut paste = None;
    for server in &view.servers {
        server_row(servers, server, actions);
        if let Some(field) = sign_in_block(servers, server, actions) {
            paste = Some((server.name.clone(), field));
        }
    }
    let buttons = wrap_row(servers);
    name(
        chip(buttons, "Add server…", actions, act("add", "", "")),
        "tools-add",
    );
    name(
        chip(buttons, "Import…", actions, act("import", "", "")),
        "tools-import",
    );

    if view.skills.is_empty() {
        return paste;
    }
    let skills = card_column(list, SPACE_SM);
    heading(skills, "Skills");
    note(
        skills,
        "A skill that is off is hidden from Claude, Codex, OpenCode and Pi. Other agents have no switch for skills.",
        "muted",
    );
    for skill in &view.skills {
        let line = row(skills, SPACE_SM);
        switch(
            line,
            "skill",
            &skill.name,
            &skill.detail,
            skill.enabled,
            actions,
        );
        if skill.switched_here {
            chip(
                line,
                "Use default",
                actions,
                act("skill", &skill.name, "default"),
            );
        }
    }
    paste
}

/// A sign-in under way or just failed; the field for a pasted address.
fn sign_in_block(parent: Rid, server: &ToolServerRowView, actions: &Actions) -> Option<Rid> {
    let sign_in = server.sign_in.as_ref()?;
    let block = add(parent, panel(R_WIDGET_VBOX, SPACE_SM));
    let named = |what: &str| format!("tools-{what}:{}", server.name);
    let cancel = |line: Rid, title: &str| {
        let cancel = chip(line, title, actions, act("cancelSignIn", &server.name, ""));
        name(cancel, &named("sign-in-cancel"));
    };
    if !sign_in.error.is_empty() {
        note(block, &sign_in.error, "error-text");
    }
    let mut field = None;
    if sign_in.waiting {
        note(
            block,
            "Sign in on the page. A browser on another device ends on an address it cannot open: paste it here.",
            "muted",
        );
        let line = row(block, SPACE_SM);
        let open = chip(
            line,
            "Open sign-in page",
            actions,
            Action::OpenUrl(sign_in.url.clone()),
        );
        name(open, &named("sign-in-open"));
        let pasted = fill(line, input("Paste the address", ""));
        unsafe { Rwidget_set_accessible_name(pasted, c"Sign-in address".as_ptr()) };
        name(pasted, &named("sign-in-address"));
        chip(
            line,
            "Complete",
            actions,
            Action::Tool(ToolOp::CompleteSignIn(server.name.clone())),
        );
        cancel(line, "Cancel");
        field = Some(pasted);
    } else if sign_in.error.is_empty() {
        let line = row(block, SPACE_SM);
        word(line, "Starting the sign-in…", 12.0, "muted");
        cancel(line, "Cancel");
    } else {
        cancel(wrap_row(block), "Dismiss");
    }
    field
}

/// A switch that says what it is, with the detail under it.
fn switch(line: Rid, kind: &str, title: &str, detail: &str, on: bool, actions: &Actions) {
    let column = fill(line, panel(R_WIDGET_VBOX, 2.0));
    let toggle = add(
        column,
        checkbox(title, actions, act(kind, title, on_or_off(!on))),
    );
    unsafe { Rcheckbox_set_checked(toggle, on.into()) };
    name(toggle, &format!("tools-{kind}:{title}"));
    if !detail.is_empty() {
        note(column, detail, "muted");
    }
}

fn server_row(parent: Rid, server: &ToolServerRowView, actions: &Actions) {
    let line = row(parent, SPACE_SM);
    switch(
        line,
        "switch",
        &server.name,
        &server.detail,
        server.enabled,
        actions,
    );
    if server.inherited {
        word(line, "From all projects", 12.0, "muted");
    }
    if !server.auth_label.is_empty() {
        word(line, &server.auth_label, 12.0, "muted");
    }
    let busy = server
        .sign_in
        .as_ref()
        .is_some_and(|sign_in| sign_in.waiting || sign_in.error.is_empty());
    let (action, title) = match server.auth.as_str() {
        "required" | "expired" => ("signIn", "Sign in"),
        "signedIn" => ("signOut", "Sign out"),
        _ => ("", ""),
    };
    if !action.is_empty() && !busy {
        let sign = chip(line, title, actions, act(action, &server.name, ""));
        name(sign, &format!("tools-{action}:{}", server.name));
    }
    if server.switched_here {
        chip(
            line,
            "Use default",
            actions,
            act("switch", &server.name, "default"),
        );
    }
    if server.editable {
        let edit = chip(line, "Edit…", actions, act("edit", &server.name, ""));
        name(edit, &format!("tools-edit:{}", server.name));
        let remove = chip(
            line,
            "Remove",
            actions,
            Action::Confirm {
                title: "Remove this MCP server?".into(),
                detail: format!(
                    "{}: its saved values are deleted from the server.",
                    server.name
                ),
                event: Box::new(Event::AgentTools {
                    action: "remove".into(),
                    name: server.name.clone(),
                    value: String::new(),
                }),
            },
        );
        name(remove, &format!("tools-remove:{}", server.name));
    }
}

fn draw_import(list: Rid, view: &ToolsView, actions: &Actions) {
    let card = card_column(list, SPACE_SM);
    heading(card, "Import MCP servers");
    note(
        card,
        "The agents' own files stay as they are. Values that look secret are not copied: you enter them.",
        "muted",
    );
    if view.importing {
        note(card, "Reading the agents' files…", "muted");
    } else if view.imports.is_empty() {
        note(
            card,
            "Claude, Codex and OpenCode have no other servers on this machine.",
            "muted",
        );
    }
    for found in &view.imports {
        let line = row(card, SPACE_SM);
        let column = fill(line, panel(R_WIDGET_VBOX, 2.0));
        add(column, label(&found.name, 13.0, true));
        note(
            column,
            &format!("{} — {}", found.detail, found.from),
            "muted",
        );
        if !found.unsupported.is_empty() {
            note(column, &found.unsupported, "error-text");
        }
        let import = chip(line, "Import…", actions, act("import", &found.name, ""));
        enabled(import, found.unsupported.is_empty());
    }
    let buttons = wrap_row(card);
    chip(buttons, "Done", actions, act("close", "", ""));
}

fn caption(parent: Rid, text: &str) -> Rid {
    let widget = add(parent, label(text, 12.0, true));
    class(widget, "muted");
    widget
}

fn field(parent: Rid, title: &str, placeholder: &str, text: &str) -> Rid {
    caption(parent, title);
    let widget = add(parent, input(placeholder, text));
    unsafe { Rwidget_set_accessible_name(widget, string(title).as_ptr()) };
    widget
}

fn build(column: Rid, editor: &ToolEditorView, actions: &Actions) -> Form {
    add(column, label(&editor.title, 22.0, true));
    for text in &editor.notes {
        note(column, text, "muted");
    }
    let title = name(field(column, "Name", "files", &editor.name), "tool-name");
    caption(column, "Reached by");
    let kind = add(column, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    unsafe { Rwidget_set_accessible_name(kind, c"Reached by".as_ptr()) };
    combo_items(
        kind,
        ["Command", "Address"],
        Some(usize::from(editor.kind == "http")),
    );
    on_combo(kind, actions, |_| Action::Tool(ToolOp::Kind));

    let command_part = add(column, panel(R_WIDGET_VBOX, SPACE_SM));
    let command = field(command_part, "Command", "npx", &editor.command);
    caption(command_part, "Arguments, one a line");
    let args = add(command_part, unsafe { Rtext_editor_create(c"".as_ptr()) });
    unsafe {
        Rwidget_set_size(args, 0.0, 96.0);
        Rtext_editor_set_line_numbers(args, 0);
        Rtext_editor_set_word_wrap(args, 0);
        Rwidget_set_accessible_name(args, c"Arguments".as_ptr());
        Rtext_editor_set_text(args, string(&editor.args).as_ptr());
    }
    let url_part = add(column, panel(R_WIDGET_VBOX, SPACE_SM));
    let url = field(url_part, "Address", "https://example.com/mcp", &editor.url);
    let client_id = field(
        url_part,
        "OAuth client ID (only for a server that registers no apps by itself)",
        "",
        &editor.oauth_client_id,
    );

    let variables_title = caption(column, "");
    let variables = add(column, panel(R_WIDGET_VBOX, SPACE_SM));
    let add_row = wrap_row(column);
    name(
        chip(add_row, "Add", actions, Action::Tool(ToolOp::AddVariable)),
        "tool-add-variable",
    );
    note(column, &editor.values_note, "muted");
    let status = add(column, panel(R_WIDGET_VBOX, SPACE_SM));
    let mut form = Form {
        id: editor.id.clone(),
        name: title,
        kind,
        command_part,
        command,
        args,
        url_part,
        url,
        client_id,
        variables_title,
        variables,
        rows: Vec::new(),
        next_key: 0,
        status,
        status_shown: None,
    };
    for variable in &editor.variables {
        form.add(variable, actions);
    }
    form.show_kind();
    form
}

impl Form {
    fn http(&self) -> bool {
        unsafe { Rcombo_box_get_selected(self.kind) == 1 }
    }

    fn show_kind(&self) {
        let http = self.http();
        visible(self.command_part, !http);
        visible(self.url_part, http);
        set_label(
            self.variables_title,
            if http {
                "Headers"
            } else {
                "Environment variables"
            },
        );
    }

    fn add(&mut self, variable: &ToolVariableView, actions: &Actions) {
        let key = self.next_key;
        self.next_key += 1;
        let line = row(self.variables, SPACE_SM);
        let title = fill(line, input("Name", &variable.name));
        let value = fill(
            line,
            input(
                if variable.saved {
                    "Saved; type to replace"
                } else {
                    "Value"
                },
                &variable.value,
            ),
        );
        let sensitive = add(
            line,
            checkbox("Sensitive", actions, Action::Tool(ToolOp::Sensitive(key))),
        );
        unsafe {
            Rwidget_set_accessible_name(title, c"Name".as_ptr());
            Rwidget_set_accessible_name(value, c"Value".as_ptr());
            Rtext_input_set_password(value, variable.sensitive.into());
            Rcheckbox_set_checked(sensitive, variable.sensitive.into());
            Rslot_set_valign(sensitive, R_VALIGN_CENTER);
        }
        chip(
            line,
            "Remove",
            actions,
            Action::Tool(ToolOp::RemoveVariable(key)),
        );
        self.rows.push(Variable {
            key,
            row: line,
            name: title,
            value,
            sensitive,
            saved: variable.saved,
        });
    }

    fn draft(&self) -> ToolServerDraft {
        ToolServerDraft {
            name: input_text(self.name),
            kind: if self.http() { "http" } else { "stdio" }.into(),
            command: input_text(self.command),
            args: editor_text(self.args),
            url: input_text(self.url),
            oauth_client_id: input_text(self.client_id),
            variables: self
                .rows
                .iter()
                .map(|row| ToolVariableDraft {
                    name: input_text(row.name),
                    value: input_text(row.value),
                    sensitive: unsafe { Rcheckbox_is_checked(row.sensitive) != 0 },
                    saved: row.saved,
                })
                .collect(),
        }
    }

    fn status(&mut self, editor: &ToolEditorView, connected: bool, actions: &Actions) {
        let now = (editor.saving, editor.error.clone(), connected);
        if self.status_shown.as_ref() == Some(&now) {
            return;
        }
        unsafe { Rwidget_clear_children(self.status) };
        if !editor.error.is_empty() {
            note(self.status, &editor.error, "error-text");
        }
        let buttons = row(self.status, SPACE_SM);
        name(
            chip(buttons, "Cancel", actions, act("close", "", "")),
            "tool-cancel",
        );
        let save = add(
            buttons,
            button(
                if editor.saving { "Saving…" } else { "Save" },
                R_BUTTON_PRIMARY,
                actions,
                Action::Tool(ToolOp::Save),
            ),
        );
        name(save, "tool-save");
        enabled(save, connected && !editor.saving);
        self.status_shown = Some(now);
    }
}
