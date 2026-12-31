use std::collections::{HashMap, HashSet};

use super::schedule::Schedule;
use domovoi_core::{
    Event, ScheduledTaskEdit,
    view::{ModelRowView, ViewModel},
};
use raven::*;

use super::ui::Action;
use super::widgets::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    Models,
    Folders,
    Import,
    Issue,
    Schedule,
    Clone,
}

#[derive(Clone, PartialEq)]
enum RowAction {
    Text,
    /// A section title (Favorites, a provider).
    Header,
    Core(Box<Event>),
    Model {
        instance: String,
        model: String,
        service_id: Option<String>,
        service_revision: Option<u64>,
        favorite: bool,
        chosen: bool,
        hidden: bool,
    },
    /// Shows or hides a section's hidden models.
    HiddenToggle {
        group: String,
        show: bool,
    },
    AddFolder(String),
    SearchIssues,
    /// Opens the Models pane.
    ManageModels,
}

impl RowAction {
    fn core(event: Event) -> Self {
        Self::Core(Box::new(event))
    }

    fn intent(&self) -> Option<Action> {
        Some(match self {
            Self::Text | Self::Header => return None,
            Self::Core(event) => Action::core(Event::clone(event)),
            Self::HiddenToggle { show, .. } => {
                Action::core(Event::SetShowHiddenModels { show: *show })
            }
            Self::Model {
                instance,
                model,
                service_id,
                service_revision,
                ..
            } => Action::PickModel {
                instance: instance.clone(),
                model: model.clone(),
                service_id: service_id.clone(),
                service_revision: *service_revision,
            },
            Self::AddFolder(path) => Action::AddBrowsedFolder(path.clone()),
            Self::SearchIssues => Action::SearchIssues,
            Self::ManageModels => Action::ManageModels,
        })
    }
}

struct Form {
    kind: FormKind,
    root: Rid,
    list: Rid,
    input: Rid,
    snapshot: Vec<(String, RowAction)>,
    imports: HashMap<String, Rid>,
    schedule: Option<Schedule>,
    fit: Vec<(Rid, String, f32)>,
    /// The core has said the clone sheet is open, so its closing ends this.
    opened: bool,
}

#[derive(Default)]
pub struct Forms {
    form: Option<Form>,
    /// A task to edit once the scheduled tasks have loaded.
    pub schedule_id: Option<String>,
    /// What the schedule form opens with.
    pub schedule_draft: Option<ScheduledTaskEdit>,
}

impl Forms {
    pub fn show(&mut self, kind: FormKind, window: Rid, view: &ViewModel, actions: &Actions) {
        if self
            .form
            .as_ref()
            .is_some_and(|form| form.kind == kind && valid(form.root))
        {
            return;
        }
        self.close();
        let root = panel(R_WIDGET_VBOX, 10.0);
        padding(root, 18.0, 16.0);
        unsafe {
            Rwidget_set_min_size(
                root,
                if kind == FormKind::Issue {
                    560.0
                } else {
                    460.0
                },
                0.0,
            );
        }
        let title = match kind {
            FormKind::Models => "Choose model",
            FormKind::Folders => "Browse server folders",
            FormKind::Import => "Import agent sessions",
            FormKind::Issue => "Choose issue",
            FormKind::Schedule
                if self
                    .schedule_draft
                    .as_ref()
                    .is_some_and(|task| !task.id.is_empty()) =>
            {
                "Edit scheduled task"
            }
            FormKind::Schedule => "New scheduled task",
            FormKind::Clone => "Clone repository",
        };
        let header = add(root, panel(R_WIDGET_HBOX, 8.0));
        let title = match &view.composer.issue_picker {
            Some(picker) if kind == FormKind::Issue && !picker.issue_picker_project.is_empty() => {
                format!("{title} · {}", picker.issue_picker_project)
            }
            _ => title.to_owned(),
        };
        let title_label = fill(header, label(&title, 17.0, true));
        unsafe { Rslot_set_valign(title_label, R_VALIGN_CENTER) };
        icon_button(
            header,
            "dialog-close",
            "x",
            28.0,
            28.0,
            actions,
            Action::CloseForm,
            "Close",
            "icon-btn",
        );

        let input = match kind {
            FormKind::Models => {
                let field_card = card(root, "search-field", 10.0, 6.0);
                let row = add(field_card, panel(R_WIDGET_HBOX, 8.0));
                let glyph = icon(row, "search", 14.0);
                unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
                let field = fill(row, input("Search models", ""));
                class(field, "search-input");
                unsafe { Rwidget_set_name(field, c"models-search".as_ptr()) };
                on_text(field, actions, |query| {
                    Action::core(Event::SetModelQuery { query })
                });
                unsafe { Rslot_set_valign(field, R_VALIGN_CENTER) };
                // A short list needs no search.
                visible(field_card, view.composer.model_count > 8);
                field
            }
            FormKind::Issue => {
                let row = add(root, panel(R_WIDGET_HBOX, 8.0));
                let query = view
                    .composer
                    .issue_picker
                    .as_ref()
                    .map_or("", |picker| picker.issue_picker_query.as_str());
                let search = card(row, "search-field", 10.0, 6.0);
                unsafe { Rslot_set_fill(search, 1.0) };
                let line = add(search, panel(R_WIDGET_HBOX, 8.0));
                let glyph = icon(line, "search", 14.0);
                unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
                let field = fill(line, input("Search issues or paste a link", query));
                class(field, "search-input");
                on_commit(field, actions, Action::SearchIssues);
                unsafe { Rslot_set_valign(field, R_VALIGN_CENTER) };
                let search_button = add(
                    row,
                    button("Search", R_BUTTON_DEFAULT, actions, Action::SearchIssues),
                );
                class(search_button, "btn-secondary");
                unsafe {
                    Rwidget_set_min_size(search_button, 86.0, 34.0);
                    Rslot_set_valign(search_button, R_VALIGN_CENTER);
                }
                field
            }
            FormKind::Clone => {
                let field_card = card(root, "search-field", 10.0, 6.0);
                let field = add(field_card, input("owner/name or address", ""));
                class(field, "search-input");
                unsafe { Rwidget_set_name(field, c"clone-source".as_ptr()) };
                on_text(field, actions, |value| {
                    Action::core(Event::ProjectClone {
                        action: "source".into(),
                        value,
                    })
                });
                field
            }
            _ => R_INVALID_ID,
        };
        let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let tall = if kind == FormKind::Schedule {
            380.0
        } else {
            280.0
        };
        unsafe { Rwidget_set_max_size(scroll, -1.0, tall) };
        let list = add(scroll, panel(R_WIDGET_VBOX, 4.0));

        let schedule = if kind == FormKind::Schedule {
            let Some(draft) = self.schedule_draft.take() else {
                unsafe { Rwidget_destroy(root) };
                return;
            };
            Some(Schedule::new(list, draft, view, actions))
        } else {
            None
        };

        let footer = add(root, panel(R_WIDGET_HBOX, 8.0));
        let mut has_footer = false;
        if kind == FormKind::Import {
            fill(footer, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            let commit = add(
                footer,
                button(
                    "Import selected",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::CommitImport,
                ),
            );
            class(commit, "btn-primary");
            has_footer = true;
        }
        if kind == FormKind::Schedule {
            fill(footer, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            let commit = add(
                footer,
                button(
                    "Save schedule",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::CommitSchedule,
                ),
            );
            class(commit, "btn-primary");
            has_footer = true;
        }
        visible(footer, has_footer);

        self.form = Some(Form {
            kind,
            root,
            list,
            input,
            snapshot: Vec::new(),
            imports: HashMap::new(),
            schedule,
            fit: Vec::new(),
            opened: false,
        });
        self.update(view, actions);
        unsafe {
            Rdialog_open(window, root, None, std::ptr::null_mut());
            if input != R_INVALID_ID && is_visible(input) {
                Rwidget_focus(input);
            }
        }
    }

    pub fn kind(&self) -> Option<FormKind> {
        self.form
            .as_ref()
            .filter(|form| valid(form.root))
            .map(|form| form.kind)
    }

    /// The open form's root, to look up its widgets (the UI fixture).
    pub fn root(&self) -> Option<Rid> {
        self.form
            .as_ref()
            .filter(|form| valid(form.root))
            .map(|form| form.root)
    }

    pub fn dismissed(&mut self) -> Option<FormKind> {
        if self.form.as_ref().is_some_and(|form| !valid(form.root)) {
            return self.form.take().map(|form| form.kind);
        }
        None
    }

    pub fn close(&mut self) {
        if let Some(form) = self.form.take()
            && valid(form.root)
        {
            unsafe { Rdialog_close(form.root, 0) };
        }
    }

    pub fn layout(&mut self) {
        let Some(form) = self.form.as_mut().filter(|form| valid(form.root)) else {
            return;
        };
        let widths: Vec<_> = form
            .fit
            .iter()
            .map(|(widget, text, size)| (*widget, text.clone(), *size, width(*widget)))
            .collect();
        for (widget, text, size, available) in widths {
            if available > 0.0 {
                fit_label(widget, &text, size, false, available);
            }
        }
    }

    pub fn issue_query(&self) -> Option<String> {
        let form = self
            .form
            .as_ref()
            .filter(|form| form.kind == FormKind::Issue && valid(form.root))?;
        Some(input_text(form.input))
    }

    pub fn import(&self) -> Option<Event> {
        let form = self
            .form
            .as_ref()
            .filter(|form| form.kind == FormKind::Import && valid(form.root))?;
        let mut paths: Vec<_> = form
            .imports
            .iter()
            .filter(|(_, field)| unsafe { Rcheckbox_is_checked(**field) != 0 })
            .map(|(path, _)| path.clone())
            .collect();
        paths.sort();
        (!paths.is_empty()).then_some(Event::ImportAgentSessions { paths })
    }

    /// What saving the open schedule form sends; empty when it can't be saved.
    pub fn schedule(&self, view: &ViewModel) -> Vec<Event> {
        self.open_schedule()
            .map_or_else(Vec::new, |schedule| schedule.save(view))
    }

    pub fn insert_schedule_token(&self, token: &str) {
        if let Some(schedule) = self.open_schedule() {
            schedule.insert(token);
        }
    }

    fn open_schedule(&self) -> Option<&Schedule> {
        self.form
            .as_ref()
            .filter(|form| valid(form.root))?
            .schedule
            .as_ref()
    }

    pub fn update(&mut self, view: &ViewModel, actions: &Actions) {
        // The clone started, or the server it was for went away.
        if !view.clone_sheet.open && self.form.as_ref().is_some_and(|form| form.opened) {
            self.close();
        }
        let Some(form) = self.form.as_mut().filter(|form| valid(form.root)) else {
            return;
        };
        let mut rows = Vec::new();
        match form.kind {
            FormKind::Models => {
                // The core searches: it alone has the hidden models to find.
                let searching = !view.composer.model_query.trim().is_empty();
                let show_hidden = view.composer.show_hidden_models || searching;
                let mut seen = HashSet::new();
                let favorites: Vec<&ModelRowView> = view
                    .composer
                    .favorite_models
                    .iter()
                    .filter(|model| !model.hidden || model.chosen || show_hidden)
                    .collect();
                if !favorites.is_empty() {
                    rows.push(("Favorites".into(), RowAction::Header));
                }
                for model in &favorites {
                    let option = &model.option;
                    if seen.insert((
                        &option.instance_id,
                        &option.model,
                        &option.model_service_id,
                        option.model_service_revision,
                    )) {
                        rows.push((
                            option.label.clone(),
                            RowAction::Model {
                                instance: option.instance_id.clone(),
                                model: option.model.clone(),
                                service_id: option.model_service_id.clone(),
                                service_revision: option.model_service_revision,
                                favorite: true,
                                chosen: model.chosen,
                                hidden: model.hidden,
                            },
                        ));
                    }
                }
                for group in &view.composer.model_groups {
                    let models: Vec<&ModelRowView> = group
                        .models
                        .iter()
                        .filter(|model| !model.hidden || model.chosen || show_hidden)
                        .collect();
                    if models.is_empty() && group.message.is_empty() {
                        continue;
                    }
                    rows.push((group.provider.clone(), RowAction::Header));
                    if !group.message.is_empty() {
                        rows.push((group.message.clone(), RowAction::Text));
                    }
                    for model in &models {
                        let option = &model.option;
                        if seen.insert((
                            &option.instance_id,
                            &option.model,
                            &option.model_service_id,
                            option.model_service_revision,
                        )) {
                            rows.push((
                                option.label.clone(),
                                RowAction::Model {
                                    instance: option.instance_id.clone(),
                                    model: option.model.clone(),
                                    service_id: option.model_service_id.clone(),
                                    service_revision: option.model_service_revision,
                                    favorite: model.favorite,
                                    chosen: model.chosen,
                                    hidden: model.hidden,
                                },
                            ));
                        }
                    }
                    if group.hidden_count > 0 && !searching {
                        let label = if view.composer.show_hidden_models {
                            "Hide hidden models".to_owned()
                        } else {
                            format!("Show {} hidden", group.hidden_count)
                        };
                        rows.push((
                            label,
                            RowAction::HiddenToggle {
                                group: group.key.clone(),
                                show: !view.composer.show_hidden_models,
                            },
                        ));
                    }
                }
                if !searching {
                    rows.push(("Manage models…".into(), RowAction::ManageModels));
                }
            }
            FormKind::Folders => {
                let folders = &view.folder_browser;
                if !folders.path.is_empty() {
                    rows.push((
                        format!("Current folder · {}", folders.path),
                        RowAction::Text,
                    ));
                }
                if !folders.parent_path.is_empty() {
                    rows.push((
                        "Up one folder".into(),
                        RowAction::core(Event::BrowseFolders {
                            path: folders.parent_path.clone(),
                        }),
                    ));
                }
                if folders.loading {
                    rows.push(("Loading folders…".into(), RowAction::Text));
                } else if let Some(error) = &folders.error {
                    rows.push((error.clone(), RowAction::Text));
                } else if !folders.path.is_empty() && !folders.is_project {
                    rows.push((
                        "Add current folder".into(),
                        RowAction::AddFolder(folders.path.clone()),
                    ));
                }
                for folder in &folders.entries {
                    rows.push((
                        folder.name.clone(),
                        RowAction::core(Event::BrowseFolders {
                            path: folder.full_path.clone(),
                        }),
                    ));
                }
            }
            FormKind::Clone => {
                let sheet = &view.clone_sheet;
                let folders = &view.folder_browser;
                form.opened |= sheet.open;
                if !sheet.error.is_empty() {
                    rows.push((sheet.error.clone(), RowAction::Text));
                }
                if !folders.path.is_empty() {
                    rows.push((
                        if sheet.destination.is_empty() {
                            format!("Clone into · {}", folders.path)
                        } else {
                            format!("Clone to · {}", sheet.destination)
                        },
                        RowAction::Text,
                    ));
                }
                if sheet.starting {
                    rows.push(("Starting the clone…".into(), RowAction::Text));
                } else if !folders.loading && folders.error.is_none() && !folders.path.is_empty() {
                    rows.push((
                        "Clone here".into(),
                        RowAction::core(Event::ProjectClone {
                            action: "start".into(),
                            value: folders.path.clone(),
                        }),
                    ));
                }
                if !folders.parent_path.is_empty() {
                    rows.push((
                        "Up one folder".into(),
                        RowAction::core(Event::BrowseFolders {
                            path: folders.parent_path.clone(),
                        }),
                    ));
                }
                if folders.loading {
                    rows.push(("Loading folders…".into(), RowAction::Text));
                } else if let Some(error) = &folders.error {
                    rows.push((error.clone(), RowAction::Text));
                }
                for folder in &folders.entries {
                    rows.push((
                        folder.name.clone(),
                        RowAction::core(Event::BrowseFolders {
                            path: folder.full_path.clone(),
                        }),
                    ));
                }
            }
            FormKind::Import => {
                let import = &view.agent_sessions;
                let signature = format!("{import:?}");
                if form
                    .snapshot
                    .first()
                    .is_some_and(|(key, _)| key == &signature)
                {
                    return;
                }
                form.snapshot = vec![(signature, RowAction::Text)];
                let selected: HashMap<_, _> = form
                    .imports
                    .drain()
                    .map(|(path, field)| (path, unsafe { Rcheckbox_is_checked(field) != 0 }))
                    .collect();
                unsafe { Rwidget_clear_children(form.list) };
                if let Some(error) = &import.error {
                    add(form.list, label(error, 13.0, false));
                }
                if import.scanning || !import.scanned {
                    add(form.list, label("Scanning for sessions…", 13.0, false));
                } else if import.importing {
                    add(
                        form.list,
                        label(
                            &format!("Importing {} of {}…", import.done, import.total),
                            13.0,
                            false,
                        ),
                    );
                } else {
                    for item in import
                        .candidates
                        .iter()
                        .filter(|item| !item.already_imported)
                    {
                        let field = unsafe {
                            Rcheckbox_create(
                                string(&format!("{} · {}", item.title, item.detail)).as_ptr(),
                            )
                        };
                        add(form.list, field);
                        unsafe {
                            Rcheckbox_set_checked(
                                field,
                                selected
                                    .get(&item.path)
                                    .copied()
                                    .unwrap_or(item.recent)
                                    .into(),
                            )
                        };
                        form.imports.insert(item.path.clone(), field);
                    }
                    if form.imports.is_empty() {
                        add(form.list, label("No sessions to import", 13.0, false));
                    }
                }
                return;
            }
            FormKind::Issue => {
                if let Some(issue) = &view.composer.issue_picker {
                    if issue.issue_picker_loading {
                        rows.push(("Loading issues…".into(), RowAction::Text));
                    }
                    if let Some(notice) = &issue.issue_picker_notice {
                        rows.push((notice.clone(), RowAction::Text));
                    }
                    if issue.issue_picker_retry {
                        rows.push(("Retry search".into(), RowAction::SearchIssues));
                    }
                    if let Some(confirm) = &issue.issue_picker_confirmation {
                        rows.push((confirm.clone(), RowAction::core(Event::ConfirmOutsideIssue)));
                    }
                    for row in &issue.issue_picker_rows {
                        rows.push((
                            row.issue_label.clone(),
                            RowAction::core(Event::SelectIssuePickerResult {
                                issue_id: row.issue_id.clone(),
                            }),
                        ));
                    }
                    if issue.issue_picker_more {
                        rows.push((
                            "Load more".into(),
                            RowAction::core(Event::LoadMoreIssuePicker),
                        ));
                    }
                }
            }
            FormKind::Schedule => {
                if let Some(schedule) = &mut form.schedule {
                    schedule.refresh(view);
                }
                return;
            }
        }
        if rows.is_empty() {
            rows.push((
                if form.kind == FormKind::Issue {
                    "No issues match your search.".into()
                } else {
                    "No results".into()
                },
                RowAction::Text,
            ));
        }
        if rows == form.snapshot {
            return;
        }
        unsafe { Rwidget_clear_children(form.list) };
        form.fit.clear();
        for (raw, action) in &rows {
            if let RowAction::Model {
                instance,
                model,
                service_id,
                service_revision,
                favorite,
                chosen,
                hidden,
            } = action
            {
                model_row(
                    form,
                    raw,
                    instance,
                    model,
                    service_id.as_deref(),
                    *service_revision,
                    *favorite,
                    *chosen,
                    *hidden,
                    actions,
                );
            } else if let Some(intent) = action.intent() {
                let button = add(
                    form.list,
                    empty_button(R_BUTTON_DEFAULT, actions, {
                        let intent = intent.clone();
                        move |_| intent.clone()
                    }),
                );
                class(button, "picker-row");
                if let RowAction::HiddenToggle { group, .. } = action {
                    unsafe {
                        Rwidget_set_name(
                            button,
                            string(&format!("model-hidden-toggle:{group}")).as_ptr(),
                        );
                    }
                }
                unsafe {
                    Rwidget_set_tooltip(button, string(raw).as_ptr());
                    Rwidget_set_accessible_name(button, string(raw).as_ptr());
                }
                let row = add(button, panel(R_WIDGET_HBOX, 8.0));
                let mut title = raw.clone();
                if form.kind == FormKind::Issue
                    && let Some(rest) = raw.strip_prefix('#')
                {
                    let mut split = rest.splitn(2, ' ');
                    let number = split.next().unwrap_or("");
                    let rest = split.next().unwrap_or("");
                    if !number.is_empty() && !rest.is_empty() {
                        let prefix = add(row, label(&format!("#{number}"), 12.0, true));
                        class(prefix, "issue-number");
                        unsafe {
                            Rlabel_set_font(prefix, Rfont_get_monospace());
                            Rlabel_set_wrap(prefix, 0);
                            Rwidget_set_min_size(prefix, 36.0, -1.0);
                            Rslot_set_valign(prefix, R_VALIGN_CENTER);
                        }
                        title = rest.to_owned();
                    }
                }
                let text = fill(row, label(&title, 13.0, false));
                class(text, "row-title");
                unsafe {
                    Rlabel_set_wrap(text, 0);
                    Rslot_set_valign(text, R_VALIGN_CENTER);
                }
                form.fit.push((text, title, 13.0));
            } else if matches!(action, RowAction::Header) {
                let title = add(form.list, label(raw, 12.0, true));
                class(title, "section-title");
                padding(title, 10.0, 6.0);
            } else {
                let note = add(form.list, label(raw, 13.0, false));
                class(note, "muted");
                padding(note, 10.0, 8.0);
            }
        }
        form.snapshot = rows;
    }
}

/// A model row: a pick button with the chosen checkmark, plus the favorite
/// star beside it (the picker stays open when the star is pressed).
fn model_row(
    form: &mut Form,
    raw: &str,
    instance: &str,
    model: &str,
    service_id: Option<&str>,
    service_revision: Option<u64>,
    favorite: bool,
    chosen: bool,
    hidden: bool,
    actions: &Actions,
) {
    let line = add(form.list, panel(R_WIDGET_HBOX, 6.0));
    let pick = add(
        line,
        empty_button(R_BUTTON_DEFAULT, actions, {
            let intent = Action::PickModel {
                instance: instance.to_owned(),
                model: model.to_owned(),
                service_id: service_id.map(str::to_owned),
                service_revision,
            };
            move |_| intent.clone()
        }),
    );
    class(pick, "picker-row");
    unsafe {
        Rslot_set_fill(pick, 1.0);
        Rwidget_set_tooltip(pick, string(raw).as_ptr());
        Rwidget_set_accessible_name(pick, string(raw).as_ptr());
        Rwidget_set_name(
            pick,
            string(&format!("model-row:{instance}:{model}")).as_ptr(),
        );
    }
    let row = add(pick, panel(R_WIDGET_HBOX, 8.0));
    let text = fill(row, label(raw, 13.0, false));
    class(text, "row-title");
    unsafe {
        Rlabel_set_wrap(text, 0);
        Rslot_set_valign(text, R_VALIGN_CENTER);
    }
    form.fit.push((text, raw.to_owned(), 13.0));
    if chosen {
        let check = add(row, label("✓", 13.0, true));
        class(check, "model-check");
        unsafe {
            Rwidget_set_name(
                check,
                string(&format!("model-check:{instance}:{model}")).as_ptr(),
            );
            Rslot_set_valign(check, R_VALIGN_CENTER);
        }
    }
    if hidden {
        add_class(pick, "row-hidden");
    }
    let (icon_name, tip) = if favorite {
        ("star-filled", "Remove from Favorites")
    } else {
        ("star", "Add to Favorites")
    };
    let star = icon_button(
        line,
        "model-star",
        icon_name,
        28.0,
        28.0,
        actions,
        Action::core(Event::SetModelFavorite {
            instance_id: instance.to_owned(),
            service_id: service_id.unwrap_or_default().to_owned(),
            model: model.to_owned(),
            favorite: !favorite,
        }),
        tip,
        "icon-btn",
    );
    unsafe {
        Rwidget_set_name(
            star,
            string(&format!("model-star:{instance}:{model}")).as_ptr(),
        );
        Rslot_set_valign(star, R_VALIGN_CENTER);
    }
    let named = if favorite {
        format!("Remove {raw} from Favorites")
    } else {
        format!("Add {raw} to Favorites")
    };
    unsafe {
        Rwidget_set_accessible_name(star, string(&named).as_ptr());
    }
    if favorite {
        add_class(star, "favorite-on");
    }
}
