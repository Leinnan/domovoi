//! The visual project-icon picker. It keeps its own draft and only sends one
//! server event when Done is pressed.

use std::collections::HashSet;

use domovoi_core::Event;
use domovoi_core::view::{ProjectIconFileView, ProjectIconFilesView, ProjectIconView, ViewModel};
use domovoi_desktop_host::palette::PROJECT_KEYS;
use raven::*;
use unicode_segmentation::UnicodeSegmentation;

use super::project_icons::{EMOJIS, IconRequest, IconTile, ProjectIcons, SYMBOLS, symbol_label};
use super::ui::Action;
use super::widgets::*;

const KINDS: [(&str, &str); 5] = [
    ("", "Automatic"),
    ("monogram", "Letters"),
    ("emoji", "Emoji"),
    ("symbol", "Symbol"),
    ("file", "From Project Files"),
];

#[derive(Clone, Default)]
struct Draft {
    kind: String,
    text: String,
    symbol: String,
    color: String,
    path: Option<String>,
    url: Option<String>,
    query: String,
}

pub struct IconEditor {
    open: bool,
    root: Rid,
    title: Rid,
    preview: Option<IconTile>,
    preview_text: Rid,
    kind: Rid,
    content: Rid,
    text_field: Rid,
    search: Rid,
    files_list: Rid,
    error: Rid,
    done: Rid,
    actions: Option<Actions>,
    project_id: String,
    environment: String,
    original_kind: String,
    original_path: Option<String>,
    automatic: ProjectIconView,
    current: ProjectIconView,
    draft: Draft,
    saving: bool,
    connected: bool,
    dark: bool,
    files_signature: Option<String>,
    refreshed: HashSet<(String, String)>,
    icons: ProjectIcons,
}

impl Default for IconEditor {
    fn default() -> Self {
        Self {
            open: false,
            root: R_INVALID_ID,
            title: R_INVALID_ID,
            preview: None,
            preview_text: R_INVALID_ID,
            kind: R_INVALID_ID,
            content: R_INVALID_ID,
            text_field: R_INVALID_ID,
            search: R_INVALID_ID,
            files_list: R_INVALID_ID,
            error: R_INVALID_ID,
            done: R_INVALID_ID,
            actions: None,
            project_id: String::new(),
            environment: String::new(),
            original_kind: String::new(),
            original_path: None,
            automatic: ProjectIconView::default(),
            current: ProjectIconView::default(),
            draft: Draft::default(),
            saving: false,
            connected: false,
            dark: false,
            files_signature: None,
            refreshed: HashSet::new(),
            icons: ProjectIcons::default(),
        }
    }
}

impl IconEditor {
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub fn open(
        &mut self,
        window: Rid,
        project_id: &str,
        title: &str,
        icon: &ProjectIconView,
        automatic: &ProjectIconView,
        environment: &str,
        connected: bool,
        dark: bool,
        actions: &Actions,
    ) {
        if self.open {
            self.dismiss(true);
        }
        self.actions = Some(actions.clone());
        self.open = true;
        self.project_id = project_id.into();
        self.environment = environment.into();
        self.current = icon.clone();
        self.automatic = automatic.clone();
        self.original_kind = icon.kind.clone();
        self.original_path = icon.file_path.clone();
        self.saving = icon.saving;
        self.connected = connected;
        self.dark = dark;
        self.draft = Draft {
            kind: if icon.file_path.is_some() {
                "file".into()
            } else if icon.custom {
                icon.kind.clone()
            } else {
                String::new()
            },
            text: icon.text.clone(),
            symbol: if icon.symbol.is_empty() {
                "folder-code".into()
            } else {
                icon.symbol.clone()
            },
            color: if PROJECT_KEYS.contains(&icon.color.as_str()) {
                icon.color.clone()
            } else {
                "gray".into()
            },
            path: icon.file_path.clone(),
            url: icon.image_url.clone(),
            query: String::new(),
        };
        if self.draft.kind == "monogram" && !valid_monogram(&self.draft.text) {
            self.draft.text = self.automatic.text.clone();
        }
        if self.draft.kind == "emoji" && !valid_emoji(&self.draft.text) {
            self.draft.text = "💻".into();
        }

        let root = panel(R_WIDGET_VBOX, 10.0);
        padding(root, 18.0, 16.0);
        unsafe { Rwidget_set_min_size(root, 440.0, 0.0) };
        let header = add(root, panel(R_WIDGET_HBOX, 8.0));
        let title_label = fill(header, label("", 17.0, true));
        unsafe { Rslot_set_valign(title_label, R_VALIGN_CENTER) };
        icon_button(
            header,
            "icon-editor-close",
            "x",
            28.0,
            28.0,
            actions,
            Action::CloseIconEditor,
            "Close",
            "icon-btn",
        );
        let preview_row = add(root, panel(R_WIDGET_HBOX, 12.0));
        let preview = IconTile::sized(preview_row, 56.0);
        let detail = fill(preview_row, panel(R_WIDGET_VBOX, 2.0));
        let preview_text = add(detail, label("", 14.0, true));
        let preview_note = add(detail, label("Live preview", 11.5, false));
        class(preview_note, "muted");
        unsafe { Rslot_set_valign(preview.root, R_VALIGN_CENTER) };

        let kind_row = add(root, panel(R_WIDGET_HBOX, 8.0));
        let kind_label = add(kind_row, label("Icon style", 12.5, true));
        unsafe { Rslot_set_valign(kind_label, R_VALIGN_CENTER) };
        let kind = add(kind_row, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        combo_items(
            kind,
            KINDS.iter().map(|(_, label)| *label),
            Some(kind_index(&self.draft.kind)),
        );
        on_combo(kind, actions, |index| {
            Action::IconKind(KINDS.get(index as usize).map(|k| k.0).unwrap_or("").into())
        });
        unsafe { Rslot_set_valign(kind, R_VALIGN_CENTER) };

        let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe { Rwidget_set_max_size(scroll, -1.0, 290.0) };
        let content = add(scroll, panel(R_WIDGET_VBOX, 10.0));

        let footer = add(root, panel(R_WIDGET_HBOX, 8.0));
        let error = fill(footer, label("", 11.5, false));
        class(error, "error-text");
        unsafe { Rslot_set_valign(error, R_VALIGN_CENTER) };
        let cancel = add(
            footer,
            button("Cancel", R_BUTTON_FLAT, actions, Action::CloseIconEditor),
        );
        class(cancel, "chip");
        let done = add(
            footer,
            button("Done", R_BUTTON_PRIMARY, actions, Action::IconSave),
        );
        class(done, "chip");

        self.root = root;
        self.title = title_label;
        self.preview = Some(preview);
        self.preview_text = preview_text;
        self.kind = kind;
        self.content = content;
        self.text_field = R_INVALID_ID;
        self.search = R_INVALID_ID;
        self.files_list = R_INVALID_ID;
        self.error = error;
        self.done = done;
        self.files_signature = None;
        self.refreshed.clear();
        set_label(title_label, &format!("Icon for {title}"));
        unsafe {
            Rdialog_open(window, root, None, std::ptr::null_mut());
        }
        self.build_content(actions);
        self.refresh(actions);
    }

    /// Rebuilds the controls that depend on the selected icon kind.
    fn build_content(&mut self, _actions: &Actions) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        unsafe { Rwidget_clear_children(self.content) };
        self.text_field = R_INVALID_ID;
        self.search = R_INVALID_ID;
        self.files_list = R_INVALID_ID;
        match self.draft.kind.as_str() {
            "" => {
                let note = add(
                    self.content,
                    label(
                        "Uses a project icon file when one is found, or the project's initials.",
                        12.0,
                        false,
                    ),
                );
                class(note, "muted");
            }
            "monogram" => {
                let hint = add(
                    self.content,
                    label("One or two letters or digits", 12.0, false),
                );
                class(hint, "muted");
                let field = add(self.content, input("Letters", &self.draft.text));
                on_input(field, &actions, Action::IconTextChanged);
                self.text_field = field;
            }
            "emoji" => {
                let field = add(self.content, input("One emoji", &self.draft.text));
                on_input(field, &actions, Action::IconTextChanged);
                self.text_field = field;
                let grid = add(self.content, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
                for emoji in EMOJIS {
                    let selected = self.draft.text.trim() == emoji;
                    let choice = add(
                        grid,
                        button(
                            emoji,
                            if selected {
                                R_BUTTON_PRIMARY
                            } else {
                                R_BUTTON_FLAT
                            },
                            &actions,
                            Action::IconPickEmoji(emoji.into()),
                        ),
                    );
                    class(choice, "chip");
                }
            }
            "symbol" => {
                let grid = add(self.content, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
                for name in SYMBOLS {
                    let choice = add(
                        grid,
                        empty_button(
                            if self.draft.symbol == name {
                                R_BUTTON_PRIMARY
                            } else {
                                R_BUTTON_FLAT
                            },
                            &actions,
                            move |_| Action::IconPickSymbol(name.into()),
                        ),
                    );
                    class(choice, "chip");
                    let row = add(choice, panel(R_WIDGET_HBOX, 5.0));
                    let glyph = add(row, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
                    unsafe {
                        Rwidget_set_size(glyph, 16.0, 16.0);
                        Rimage_set_stretch(glyph, R_STRETCH_FIT);
                        Rimage_set_texture(glyph, self.icons.symbol(name));
                        Rimage_set_tint_color(glyph, 0.95, 0.95, 0.95, 1.0);
                        Rwidget_set_accessible_hidden(glyph, 1);
                        Rslot_set_valign(glyph, R_VALIGN_CENTER);
                    }
                    let text = add(row, label(&symbol_label(name), 11.5, false));
                    unsafe { Rslot_set_valign(text, R_VALIGN_CENTER) };
                }
                self.build_palette(&actions);
            }
            "file" => {
                let search = add(
                    self.content,
                    input("Search project images", &self.draft.query),
                );
                on_input(search, &actions, Action::IconQueryChanged);
                self.search = search;
                let selected = self.draft.path.clone();
                let hint = add(
                    self.content,
                    label(
                        selected.as_deref().unwrap_or("No image selected"),
                        11.5,
                        false,
                    ),
                );
                class(hint, "muted");
                let list = add(self.content, panel(R_WIDGET_VBOX, 4.0));
                self.files_list = list;
                self.files_signature = None;
            }
            _ => {}
        }
    }

    fn build_palette(&mut self, actions: &Actions) {
        let palette = add(self.content, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        for key in PROJECT_KEYS {
            let choice = add(
                palette,
                empty_button(
                    if self.draft.color == key {
                        R_BUTTON_PRIMARY
                    } else {
                        R_BUTTON_FLAT
                    },
                    actions,
                    move |_| Action::IconPickColor(key.into()),
                ),
            );
            class(choice, "chip");
            let row = add(choice, panel(R_WIDGET_HBOX, 5.0));
            let rgb = domovoi_desktop_host::palette::project_rgb(key, self.dark);
            let dot = add(row, label("●", 11.0, false));
            unsafe {
                Rlabel_set_wrap(dot, 0);
                Rlabel_set_color(
                    dot,
                    ((rgb >> 16) & 255) as f32 / 255.0,
                    ((rgb >> 8) & 255) as f32 / 255.0,
                    (rgb & 255) as f32 / 255.0,
                    1.0,
                );
            }
            let name = add(row, label(key, 11.5, false));
            unsafe { Rslot_set_valign(name, R_VALIGN_CENTER) };
        }
    }

    fn preview(&self) -> ProjectIconView {
        let mut icon = self.automatic.clone();
        icon.custom = true;
        match self.draft.kind.as_str() {
            "" => self.automatic.clone(),
            "monogram" | "emoji" | "symbol" => {
                icon.kind = self.draft.kind.clone();
                icon.text = self.draft.text.trim().into();
                icon.symbol = self.draft.symbol.clone();
                icon.color = self.draft.color.clone();
                icon.file_path = None;
                icon.image_url = None;
                icon.load_key = None;
                icon
            }
            "file" => {
                icon.kind = "file".into();
                icon.file_path = self.draft.path.clone();
                icon.image_url = self.draft.url.clone();
                icon.load_key = None;
                icon
            }
            _ => self.automatic.clone(),
        }
    }

    pub fn set_kind(&mut self, kind: &str, actions: &Actions, view: &ViewModel) {
        if !self.open || self.draft.kind == kind {
            return;
        }
        self.draft.kind = kind.into();
        match kind {
            "monogram" => {
                if !valid_monogram(&self.draft.text) {
                    self.draft.text = self.automatic.text.clone();
                }
            }
            "emoji" => {
                if !valid_emoji(&self.draft.text) {
                    self.draft.text = "💻".into();
                }
            }
            "symbol" => {
                if self.draft.symbol.is_empty() {
                    self.draft.symbol = "folder-code".into();
                }
            }
            "file" => {
                let files = &view.settings.project_icon_files;
                if files.project_id == self.project_id {
                    self.files_signature = None;
                }
            }
            _ => {}
        }
        combo_items(
            self.kind,
            KINDS.iter().map(|(_, label)| *label),
            Some(kind_index(kind)),
        );
        self.build_content(actions);
    }

    pub fn text_changed(&mut self, actions: &Actions) {
        if self.text_field == R_INVALID_ID {
            return;
        }
        self.draft.text = input_text(self.text_field);
        self.refresh(actions);
    }

    pub fn query_changed(&mut self) {
        if self.search != R_INVALID_ID {
            self.draft.query = input_text(self.search);
        }
    }

    pub fn pick_emoji(&mut self, emoji: &str, actions: &Actions) {
        self.draft.text = emoji.into();
        if self.text_field != R_INVALID_ID {
            set_input(self.text_field, emoji);
        }
        self.build_content(actions);
        self.refresh(actions);
    }

    pub fn pick_symbol(&mut self, symbol: &str, actions: &Actions) {
        self.draft.symbol = symbol.into();
        self.build_content(actions);
        self.refresh(actions);
    }

    pub fn pick_color(&mut self, color: &str, actions: &Actions) {
        self.draft.color = color.into();
        self.build_content(actions);
        self.refresh(actions);
    }

    pub fn pick_file(&mut self, path: &str, url: &str, actions: &Actions) {
        self.draft.path = Some(path.into());
        self.draft.url = Some(url.into());
        self.build_content(actions);
        self.refresh(actions);
    }

    pub fn query(&self) -> String {
        self.draft.query.clone()
    }

    fn validation(&self) -> Result<(), &'static str> {
        match self.draft.kind.as_str() {
            "monogram" if !valid_monogram(&self.draft.text) => {
                Err("Use one or two letters or digits, starting with a letter or digit.")
            }
            "emoji" if !valid_emoji(&self.draft.text) => Err("Choose exactly one emoji."),
            "file" if self.draft.path.is_none() || self.draft.url.is_none() => {
                Err("Choose an image from this project.")
            }
            _ => Ok(()),
        }
    }

    fn refresh(&mut self, actions: &Actions) {
        if !self.open {
            return;
        }
        let preview = self.preview();
        set_label(
            self.preview_text,
            if self.draft.kind.is_empty() {
                "Automatic"
            } else {
                KINDS[kind_index(&self.draft.kind)].1
            },
        );
        let previews = [preview.clone()];
        self.icons
            .reconcile_with_urls(previews.iter(), std::iter::empty());
        if let Some(preview_tile) = &mut self.preview {
            preview_tile.update(Some(&preview), self.dark, &mut self.icons);
        }
        let valid = self.validation().is_ok();
        set_label(
            self.error,
            match self.validation() {
                Ok(()) => "",
                Err(message) => message,
            },
        );
        enabled(self.done, valid && self.connected && !self.saving);
        let _ = actions;
    }

    pub fn save_event(&self) -> Option<Event> {
        if !self.open || !self.connected || self.saving || self.validation().is_err() {
            return None;
        }
        if self.draft.kind == "file" {
            let path = self.draft.path.clone()?;
            if self.original_kind == "file" && self.original_path.as_deref() == Some(path.as_str())
            {
                return None;
            }
            Some(Event::SetProjectIconFile {
                project_id: self.project_id.clone(),
                path,
            })
        } else {
            if self.draft.kind.is_empty()
                && !self.automatic.custom
                && self.original_kind.is_empty()
                && self.original_path.is_none()
            {
                return None;
            }
            Some(Event::SetProjectIcon {
                project_id: self.project_id.clone(),
                kind: self.draft.kind.clone(),
                text: if self.draft.kind == "emoji" || self.draft.kind == "monogram" {
                    self.draft.text.trim().into()
                } else {
                    String::new()
                },
                symbol: if self.draft.kind == "symbol" {
                    self.draft.symbol.clone()
                } else {
                    String::new()
                },
                color: self.draft.color.clone(),
            })
        }
    }

    pub fn dismiss(&mut self, close_dialog: bool) -> bool {
        if !self.open {
            return false;
        }
        if close_dialog && self.root != R_INVALID_ID && dialog_valid(self.root) {
            unsafe { Rdialog_close(self.root, 0) };
        }
        self.open = false;
        self.root = R_INVALID_ID;
        self.preview = None;
        self.content = R_INVALID_ID;
        self.text_field = R_INVALID_ID;
        self.search = R_INVALID_ID;
        self.files_list = R_INVALID_ID;
        self.files_signature = None;
        self.refreshed.clear();
        true
    }

    /// The user closed the native dialog (Escape, window close, or a server switch).
    pub fn dismissed(&mut self) -> bool {
        if self.open && !dialog_valid(self.root) {
            self.dismiss(false);
            return true;
        }
        false
    }

    pub fn update(&mut self, view: &ViewModel, dark: bool, actions: &Actions) -> Vec<Event> {
        let mut events = Vec::new();
        if self.dismissed() {
            events.push(Event::CloseProjectIconFiles {
                project_id: self.project_id.clone(),
            });
            return events;
        }
        if !self.open {
            return events;
        }
        if view.connection.active_environment_id != self.environment {
            let id = self.project_id.clone();
            self.dismiss(true);
            events.push(Event::CloseProjectIconFiles { project_id: id });
            return events;
        }
        let project = view
            .settings
            .projects
            .iter()
            .find(|p| p.id == self.project_id);
        let sidebar = view
            .sidebar
            .projects
            .iter()
            .find(|p| p.id == self.project_id);
        if project.is_none() && sidebar.is_none() {
            let id = self.project_id.clone();
            self.dismiss(true);
            events.push(Event::CloseProjectIconFiles { project_id: id });
            return events;
        }
        if let Some(project) = project {
            self.saving = project.icon.saving;
            self.current = project.icon.clone();
            self.automatic = project.automatic_icon.clone();
        } else if let Some(sidebar) = sidebar {
            self.saving = sidebar.icon.saving;
            self.current = sidebar.icon.clone();
            self.automatic = sidebar.automatic_icon.clone();
        }
        self.connected = view.connection.state == "connected";
        self.dark = dark;
        let preview = self.preview();
        let files = &view.settings.project_icon_files;
        let files_for_project = files.project_id == self.project_id;
        let urls: Vec<String> = if files_for_project {
            files.files.iter().filter_map(|f| f.url.clone()).collect()
        } else {
            Vec::new()
        };
        let previews = [preview.clone()];
        self.icons
            .reconcile_with_urls(previews.iter(), urls.into_iter());
        if let Some(preview_tile) = &mut self.preview {
            preview_tile.update(Some(&preview), dark, &mut self.icons);
        }
        let valid = self.validation().is_ok();
        set_label(
            self.error,
            match self.validation() {
                Ok(()) => "",
                Err(message) => message,
            },
        );
        enabled(self.done, valid && self.connected && !self.saving);

        if files_for_project {
            if !files.loading {
                for file in &files.files {
                    if file.refresh
                        && file.url.is_some()
                        && self
                            .refreshed
                            .insert((file.path.clone(), files.revision.clone()))
                    {
                        events.push(Event::LoadProjectIconThumbnail {
                            project_id: self.project_id.clone(),
                            path: file.path.clone(),
                        });
                    }
                }
            }
            let signature = format!(
                "{}|{}|{}|{}|{}",
                files.project_id,
                files.revision,
                files.loading,
                files.error.as_deref().unwrap_or(""),
                files
                    .files
                    .iter()
                    .map(|f| format!(
                        "{}:{}:{}",
                        f.path,
                        f.url.as_deref().unwrap_or(""),
                        f.unavailable
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            if self.files_signature.as_deref() != Some(signature.as_str()) {
                self.files_signature = Some(signature);
                self.build_files(files, actions);
            }
        }
        events
    }

    fn build_files(&mut self, files: &ProjectIconFilesView, actions: &Actions) {
        if self.files_list == R_INVALID_ID {
            return;
        }
        unsafe { Rwidget_clear_children(self.files_list) };
        if files.loading {
            let note = add(
                self.files_list,
                label("Finding project images…", 12.0, false),
            );
            class(note, "muted");
            return;
        }
        if let Some(error) = &files.error {
            let note = add(self.files_list, label(error, 12.0, false));
            class(note, "error-text");
            return;
        }
        if files.files.is_empty() {
            let note = add(
                self.files_list,
                label(
                    if self.draft.query.is_empty() {
                        "No project images found."
                    } else {
                        "No matching project images."
                    },
                    12.0,
                    false,
                ),
            );
            class(note, "muted");
            return;
        }
        for file in &files.files {
            self.file_row(file, actions);
        }
        if files.truncated {
            let note = add(
                self.files_list,
                label("Search to narrow the results.", 11.5, false),
            );
            class(note, "muted");
        }
    }

    fn file_row(&mut self, file: &ProjectIconFileView, actions: &Actions) {
        let path = file.path.clone();
        let url = file.url.clone();
        let selected = self.draft.path.as_deref() == Some(path.as_str());
        let choice = add(
            self.files_list,
            empty_button(
                if selected {
                    R_BUTTON_PRIMARY
                } else {
                    R_BUTTON_FLAT
                },
                actions,
                move |_| match &url {
                    Some(url) => Action::IconPickFile {
                        path: path.clone(),
                        url: url.clone(),
                    },
                    None => Action::Noop,
                },
            ),
        );
        class(choice, "project-icon-file");
        enabled(choice, file.url.is_some());
        let row = add(choice, panel(R_WIDGET_HBOX, 8.0));
        let thumb = add(row, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
        unsafe {
            Rwidget_set_size(thumb, 32.0, 32.0);
            Rimage_set_stretch(thumb, R_STRETCH_FIT);
            Rimage_set_corner_radius(thumb, 4.0);
            Rimage_set_texture(
                thumb,
                file.url
                    .as_deref()
                    .map(|url| self.icons.texture_for_url(url))
                    .unwrap_or(R_INVALID_ID),
            );
            Rwidget_set_accessible_hidden(thumb, 1);
            Rslot_set_valign(thumb, R_VALIGN_CENTER);
        }
        let text = fill(row, panel(R_WIDGET_VBOX, 1.0));
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        let name_label = add(text, label(name, 12.5, true));
        class(name_label, "row-title");
        let mut detail = file.path.clone();
        if file.unavailable {
            detail.push_str(" · Preview unavailable");
        }
        let detail = add(text, label(&detail, 11.0, false));
        class(detail, "muted");
        if selected {
            let check = add(row, label("✓", 14.0, true));
            unsafe { Rslot_set_valign(check, R_VALIGN_CENTER) };
        }
        let _ = self.files_list;
    }

    pub fn prefetch(&mut self, mut send: impl FnMut(IconRequest<'_>) -> bool) {
        if self.open && self.draft.kind == "file" {
            self.icons.prefetch(&mut send);
        }
    }

    pub fn image_result(&mut self, url: &str, bytes: Option<&[u8]>) -> bool {
        if !self.open {
            return false;
        }
        let changed = self.icons.finish(url, bytes);
        if changed {
            self.files_signature = None;
        }
        changed
    }
}

fn kind_index(kind: &str) -> usize {
    KINDS.iter().position(|(key, _)| *key == kind).unwrap_or(0)
}

pub fn valid_monogram(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.encode_utf16().count() > 32 || text.graphemes(true).count() > 2 {
        return false;
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_alphanumeric()
        && text.chars().all(|c| {
            c.is_alphanumeric()
                || unicode_normalization::char::is_combining_mark(c)
                || matches!(c, '\u{200c}' | '\u{200d}')
        })
}

pub fn valid_emoji(text: &str) -> bool {
    let text = text.trim();
    text.graphemes(true).count() == 1
        && text.encode_utf16().count() <= 32
        && text
            .chars()
            .any(|c| c == '\u{20e3}' || (!c.is_ascii() && c != '\u{fe0f}'))
}

fn dialog_valid(root: Rid) -> bool {
    root != R_INVALID_ID && unsafe { Rwidget_is_valid(root) } != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monograms_follow_the_server_rules() {
        assert!(valid_monogram("AB"));
        assert!(valid_monogram("a1"));
        assert!(valid_monogram("e\u{301}"));
        assert!(!valid_monogram(""));
        assert!(!valid_monogram("A B"));
        assert!(!valid_monogram("ABC"));
        assert!(!valid_monogram("!A"));
        assert!(!valid_monogram("_A"));
    }

    #[test]
    fn emoji_must_be_one_visible_grapheme() {
        assert!(valid_emoji("🚀"));
        assert!(valid_emoji("🛠️"));
        assert!(valid_emoji("1️⃣"));
        assert!(!valid_emoji(""));
        assert!(!valid_emoji("A"));
        assert!(!valid_emoji("🚀🌱"));
        assert!(!valid_emoji("\u{fe0f}"));
    }
    fn editor_for_draft(kind: &str) -> IconEditor {
        let mut editor = IconEditor::default();
        editor.open = true;
        editor.connected = true;
        editor.project_id = "p".into();
        editor.draft.kind = kind.into();
        editor.draft.symbol = "folder-code".into();
        editor.draft.color = "blue".into();
        editor
    }

    #[test]
    fn automatic_resets_a_custom_icon_in_one_event() {
        let mut editor = editor_for_draft("");
        editor.original_kind = "monogram".into();
        assert!(matches!(
            editor.save_event(),
            Some(Event::SetProjectIcon { kind, .. }) if kind.is_empty()
        ));
    }

    #[test]
    fn unchanged_or_invalid_icons_are_not_saved() {
        let mut editor = editor_for_draft("file");
        editor.original_kind = "file".into();
        editor.original_path = Some("assets/logo.svg".into());
        editor.draft.path = editor.original_path.clone();
        editor.draft.url = Some("https://example.invalid/logo".into());
        assert!(editor.save_event().is_none());
        editor.draft.path = Some("assets/other.svg".into());
        assert!(matches!(
            editor.save_event(),
            Some(Event::SetProjectIconFile { .. })
        ));

        let mut letters = editor_for_draft("monogram");
        letters.draft.text = "!?".into();
        assert!(letters.save_event().is_none());
        letters.draft.text = "AB".into();
        assert!(matches!(
            letters.save_event(),
            Some(Event::SetProjectIcon { .. })
        ));

        let mut emoji = editor_for_draft("emoji");
        emoji.draft.text = "🚀🌱".into();
        assert!(emoji.save_event().is_none());
        emoji.draft.text = "🛠️".into();
        assert!(matches!(
            emoji.save_event(),
            Some(Event::SetProjectIcon { .. })
        ));
    }
}
