//! The form that makes or changes a bot, and the editor of its persona and
//! memory. The core says when they are open; closing them tells it.

use domovoi_core::Event;
use domovoi_core::bots::BotAction;
use domovoi_core::view::{
    BotEditorView, BotFormView, BotTemplateView, ModelOption, ModelRowView, TraitView, ViewModel,
};
use raven::*;

use super::project_icons::IconTile;
use super::schedule::Pick;
use super::ui::Action;
use super::widgets::*;

fn act(action: BotAction) -> Action {
    Action::core(Event::Bots { action })
}

struct Form {
    root: Rid,
    picture: IconTile,
    name: Rid,
    about: Rid,
    template: Option<Pick>,
    template_note: Rid,
    agent: Rid,
    plan: Rid,
    permission: Pick,
    project: Pick,
    own_project: Rid,
    paused: Rid,
    problem: Rid,
    save: Rid,
    templates: Vec<BotTemplateView>,
    shown: Option<(BotFormView, bool)>,
}

struct Editor {
    root: Rid,
    text: Rid,
    problem: Rid,
    save: Rid,
}

#[derive(Default)]
pub struct BotDialogs {
    form: Option<Form>,
    editor: Option<Editor>,
}

fn check(parent: Rid, text: &str, on: bool, actions: &Actions) -> Rid {
    let widget = add(parent, checkbox(text, actions, Action::RefreshForm));
    unsafe { Rcheckbox_set_checked(widget, on.into()) };
    widget
}

fn checked(widget: Rid) -> bool {
    unsafe { Rcheckbox_is_checked(widget) != 0 }
}

/// The dialog's frame: a title, what `fill_in` puts in it, and its buttons.
fn dialog(title: &str, width: f32, close: BotAction, actions: &Actions) -> (Rid, Rid) {
    let root = panel(R_WIDGET_VBOX, 10.0);
    padding(root, 18.0, 16.0);
    unsafe { Rwidget_set_min_size(root, width, 0.0) };
    let header = add(root, panel(R_WIDGET_HBOX, 8.0));
    let title = fill(header, label(title, 17.0, true));
    unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
    icon_button(
        header,
        "dialog-close",
        "x",
        28.0,
        28.0,
        actions,
        act(close),
        "Close",
        "icon-btn",
    );
    let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
    name(scroll, "bot-dialog-scroll");
    (root, add(scroll, panel(R_WIDGET_VBOX, 6.0)))
}

/// Leaves room for the title and the buttons in a low window.
fn fit(window: Rid, root: Rid) {
    let (mut x, mut y, mut width, mut height) = (0.0, 0.0, 0.0, 0.0);
    unsafe {
        let content = Rwindow_get_content(window);
        Rwidget_get_rect(content, &mut x, &mut y, &mut width, &mut height);
        let scroll = Rwidget_find(root, c"bot-dialog-scroll".as_ptr());
        if height > 0.0 && scroll != R_INVALID_ID {
            Rwidget_set_max_size(scroll, -1.0, (height - 200.0).clamp(120.0, 460.0));
        }
    }
}

fn commit(root: Rid, text: &str, actions: &Actions, action: Action) -> Rid {
    let footer = add(root, panel(R_WIDGET_HBOX, 8.0));
    fill(footer, unsafe { Rwidget_create(R_WIDGET_SPACER) });
    let save = add(footer, button(text, R_BUTTON_PRIMARY, actions, action));
    class(save, "btn-primary");
    name(save, "bot-save")
}

fn problem_line(parent: Rid) -> Rid {
    let line = note(parent, "", "failed");
    visible(line, false);
    line
}

fn show_problem(line: Rid, text: &str) {
    set_label(line, text);
    visible(line, !text.is_empty());
}

fn lines(parent: Rid, title: &str, text: &str, height: f32) -> Rid {
    let field = add(parent, unsafe {
        Rtext_editor_create(string(text).as_ptr())
    });
    unsafe {
        Rtext_editor_set_word_wrap(field, 1);
        Rtext_editor_set_line_numbers(field, 0);
        Rwidget_set_size(field, 0.0, height);
        Rwidget_set_accessible_name(field, string(title).as_ptr());
    }
    field
}

impl Form {
    fn new(view: &BotFormView, templates: &[BotTemplateView], actions: &Actions) -> Self {
        let is_new = view.form_bot_id.is_empty();
        let title = if is_new { "New bot" } else { "Bot settings" };
        let (root, page) = dialog(title, 520.0, BotAction::CloseForm, actions);
        let line = row(page, 10.0);
        let picture = IconTile::sized(line, 44.0);
        let name_field = fill(line, input("Name", &view.form_name));
        name(name_field, "bot-name");
        on_commit(name_field, actions, Action::SaveBot);
        unsafe { Rslot_set_valign(name_field, R_VALIGN_CENTER) };
        name(
            chip(line, "Shuffle", actions, act(BotAction::ShuffleLook)),
            "bot-shuffle",
        );

        let mut about = R_INVALID_ID;
        let mut template = None;
        if is_new {
            heading(page, "What should it do?");
            about = name(lines(page, "What should it do?", "", 76.0), "bot-about");
            let mut pick = Pick::new(page, "Template", actions);
            let options = std::iter::once((String::new(), "No template".to_owned())).chain(
                templates.iter().map(|template| {
                    (
                        template.template_id.clone(),
                        format!("{}: {}", template.template_category, template.template_name),
                    )
                }),
            );
            pick.set(options.collect(), "");
            name(pick.widget, "bot-template");
            template = Some(pick);
        }
        let template_note = note(page, "", "muted");
        if is_new {
            note(
                page,
                "It gets a folder of its own, says hello, and learns the rest by talking to you.",
                "muted",
            );
        }

        heading(page, "Agent");
        let agent = add(page, panel(R_WIDGET_VBOX, 6.0));
        let plan = check(
            page,
            "Use my Claude plan for its scheduled work",
            view.form_may_use_plan,
            actions,
        );

        heading(page, "Work");
        let mut permission = Pick::new(page, "Permissions", actions);
        permission.set(
            view.form_permissions
                .iter()
                .map(|choice| (choice.value.clone(), choice.label.clone()))
                .collect(),
            &view.form_permission,
        );
        name(permission.widget, "bot-permission");
        note(page, "Linked project", "meta");
        let mut project = Pick::new(page, "Linked project", actions);
        project.set(
            view.form_projects
                .iter()
                .map(|choice| (choice.value.clone(), choice.label.clone()))
                .collect(),
            &view.form_project,
        );
        name(project.widget, "bot-project");
        let own_project = check(
            page,
            "Start work only in this project",
            view.form_own_project_only,
            actions,
        );
        let paused = check(
            page,
            "Paused: its automations and background work don't run",
            view.form_paused,
            actions,
        );
        visible(paused, !is_new);
        let problem = problem_line(root);
        let save = commit(
            root,
            if is_new { "Create" } else { "Save" },
            actions,
            Action::SaveBot,
        );
        Self {
            root,
            picture,
            name: name_field,
            about,
            template,
            template_note,
            agent,
            plan,
            permission,
            project,
            own_project,
            paused,
            problem,
            save,
            templates: templates.to_vec(),
            shown: None,
        }
    }

    /// What depends on what is chosen in the form itself.
    fn refresh(&self) {
        visible(self.own_project, !self.project.value().is_empty());
        let chosen = self.template.as_ref().map_or("", Pick::value);
        let about = self
            .templates
            .iter()
            .find(|template| template.template_id == chosen)
            .map(|template| {
                let mut parts = vec![template.template_summary.clone()];
                if !template.template_sample.is_empty() {
                    parts.push(format!("“{}”", template.template_sample));
                }
                if !template.template_automation.is_empty() {
                    parts.push(format!(
                        "{}, off until you turn it on",
                        template.template_automation
                    ));
                }
                if !template.template_needs.is_empty() {
                    parts.push(format!("Needs {}", template.template_needs));
                }
                parts.join("\n")
            })
            .unwrap_or_default();
        set_label(self.template_note, &about);
        visible(self.template_note, !about.is_empty());
    }

    fn update(&mut self, view: &BotFormView, dark: bool, actions: &Actions) {
        let next = (view.clone(), dark);
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        self.picture.show_bot(&view.form_look, false, dark);
        visible(self.plan, view.form_asks_plan);
        show_problem(self.problem, &view.form_problem);
        enabled(self.save, !view.form_saving);
        let same_agent = self.shown.as_ref().is_some_and(|(last, _)| {
            last.form_model == view.form_model
                && last.form_traits == view.form_traits
                && last.form_groups == view.form_groups
                && last.form_favorites == view.form_favorites
                && last.form_blocked == view.form_blocked
                && last.form_new_chat == view.form_new_chat
        });
        if !same_agent {
            unsafe { Rwidget_clear_children(self.agent) };
            agent(self.agent, view, actions);
        }
        self.shown = Some(next);
        self.refresh();
    }

    fn save(&self) -> Option<Event> {
        let name = input_text(self.name);
        if name.trim().is_empty() {
            unsafe { Rwidget_focus(self.name) };
            return None;
        }
        let about = match self.about {
            R_INVALID_ID => String::new(),
            about => editor_text(about),
        };
        Some(Event::Bots {
            action: BotAction::SaveForm {
                name,
                about,
                template_id: self.template.as_ref().map_or("", Pick::value).to_owned(),
                project_id: self.project.value().to_owned(),
                runtime_mode: self.permission.value().to_owned(),
                may_use_plan: checked(self.plan),
                own_project_only: checked(self.own_project),
                paused: checked(self.paused),
            },
        })
    }
}

/// The model, its options and what stands in their way.
fn agent(parent: Rid, view: &BotFormView, actions: &Actions) {
    let mut rows: Vec<(String, ModelOption)> = Vec::new();
    let mut offer = |group: &str, models: &[ModelRowView]| {
        for model in models.iter().filter(|model| !model.hidden || model.chosen) {
            if !rows.iter().any(|(_, option)| *option == model.option) {
                rows.push((format!("{group} · {}", model.name), model.option.clone()));
            }
        }
    };
    offer("Favorites", &view.form_favorites);
    for group in &view.form_groups {
        offer(&group.provider, &group.models);
    }
    let model = add(parent, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    unsafe { Rwidget_set_accessible_name(model, c"Model".as_ptr()) };
    name(model, "bot-model");
    let chosen = view.form_model.as_ref().and_then(|chosen| {
        rows.iter().position(|(_, option)| {
            option.instance_id == chosen.instance_id
                && option.model == chosen.model
                && option.model_service_id == chosen.model_service_id
        })
    });
    combo_items(model, rows.iter().map(|(label, _)| label), chosen);
    on_combo(model, actions, move |index| {
        usize::try_from(index)
            .ok()
            .and_then(|index| rows.get(index))
            .map_or(Action::RefreshForm, |(_, option)| {
                act(BotAction::PickModel {
                    option: option.clone(),
                })
            })
    });
    for option in &view.form_traits {
        trait_row(parent, option, actions);
    }
    if !view.form_blocked.is_empty() {
        note(parent, &view.form_blocked, "failed");
    }
    if view.form_new_chat {
        note(
            parent,
            "Another agent starts a new chat. Persona, memory and automations stay, and this chat is kept under Past.",
            "muted",
        );
    }
}

fn trait_row(parent: Rid, option: &TraitView, actions: &Actions) {
    let id = option.id.clone();
    if option.kind == "switch" {
        let set = act(BotAction::PickOption {
            option_id: id,
            value: if option.on { "false" } else { "true" }.into(),
        });
        let widget = add(parent, checkbox(&option.label, actions, set));
        unsafe { Rcheckbox_set_checked(widget, option.on.into()) };
        return;
    }
    note(parent, &option.label, "meta");
    let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    unsafe { Rwidget_set_accessible_name(widget, string(&option.label).as_ptr()) };
    combo_items(
        widget,
        option.choices.iter().map(|choice| &choice.label),
        option
            .choices
            .iter()
            .position(|choice| choice.value == option.value),
    );
    let values: Vec<String> = option
        .choices
        .iter()
        .map(|choice| choice.value.clone())
        .collect();
    on_combo(widget, actions, move |index| {
        usize::try_from(index)
            .ok()
            .and_then(|index| values.get(index))
            .map_or(Action::RefreshForm, |value| {
                act(BotAction::PickOption {
                    option_id: id.clone(),
                    value: value.clone(),
                })
            })
    });
}

impl Editor {
    fn new(view: &BotEditorView, actions: &Actions) -> Self {
        let title = if view.editor_memory {
            "Memory"
        } else {
            "Persona"
        };
        let (root, page) = dialog(title, 600.0, BotAction::CloseEditor, actions);
        let text = name(lines(page, title, &view.editor_text, 380.0), "bot-text");
        let problem = problem_line(root);
        let save = commit(root, "Save", actions, Action::SaveBotText);
        Self {
            root,
            text,
            problem,
            save,
        }
    }
}

impl BotDialogs {
    pub fn update(&mut self, window: Rid, view: &ViewModel, dark: bool, actions: &Actions) {
        let open = [
            self.form.as_ref().map(|form| form.root),
            self.editor.as_ref().map(|editor| editor.root),
        ];
        for root in open.into_iter().flatten().filter(|root| valid(*root)) {
            fit(window, root);
        }
        match &view.bots.form {
            Some(form) => {
                let open = self.form.get_or_insert_with(|| {
                    let form = Form::new(form, &view.bots.templates, actions);
                    fit(window, form.root);
                    unsafe {
                        Rdialog_open(window, form.root, None, std::ptr::null_mut());
                        Rwidget_focus(form.name);
                    }
                    form
                });
                if valid(open.root) {
                    open.update(form, dark, actions);
                }
            }
            None => close(self.form.take().map(|form| form.root)),
        }
        match &view.bots.editor {
            Some(editor) => {
                let open = self.editor.get_or_insert_with(|| {
                    let editor = Editor::new(editor, actions);
                    fit(window, editor.root);
                    unsafe {
                        Rdialog_open(window, editor.root, None, std::ptr::null_mut());
                        Rwidget_focus(editor.text);
                    }
                    editor
                });
                if valid(open.root) {
                    show_problem(open.problem, &editor.editor_problem);
                    enabled(open.save, !editor.editor_saving);
                }
            }
            None => close(self.editor.take().map(|editor| editor.root)),
        }
    }

    /// What to tell the core when a dialog was dismissed (Escape, a click
    /// outside). The dialog stays known until the core closed it too.
    pub fn dismissed(&mut self) -> Option<BotAction> {
        if let Some(form) = &mut self.form
            && form.root != R_INVALID_ID
            && !valid(form.root)
        {
            form.root = R_INVALID_ID;
            return Some(BotAction::CloseForm);
        }
        if let Some(editor) = &mut self.editor
            && editor.root != R_INVALID_ID
            && !valid(editor.root)
        {
            editor.root = R_INVALID_ID;
            return Some(BotAction::CloseEditor);
        }
        None
    }

    pub fn refresh(&self) {
        if let Some(form) = self.form.as_ref().filter(|form| valid(form.root)) {
            form.refresh();
        }
    }

    /// What saving the form sends; none while something is missing.
    pub fn save(&self) -> Option<Event> {
        self.form.as_ref().filter(|form| valid(form.root))?.save()
    }

    pub fn save_text(&self) -> Option<Event> {
        let editor = self.editor.as_ref().filter(|open| valid(open.root))?;
        Some(Event::Bots {
            action: BotAction::SaveEditor {
                text: editor_text(editor.text),
            },
        })
    }

    /// The open form's root, to look up its widgets (the UI fixture).
    pub fn root(&self) -> Option<Rid> {
        self.form
            .as_ref()
            .map(|form| form.root)
            .filter(|root| valid(*root))
    }
}

fn close(root: Option<Rid>) {
    if let Some(root) = root.filter(|root| valid(*root)) {
        unsafe { Rdialog_close(root, 0) };
    }
}
