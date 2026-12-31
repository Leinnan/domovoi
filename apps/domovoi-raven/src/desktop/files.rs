//! The Files pane of a conversation: the workspace's tree or a search in it,
//! with the open file under it.

use std::collections::{HashMap, HashSet};

use domovoi_core::Event;
use domovoi_core::view::{FileEntryView, FilePreviewView, FilesPanelView};
use raven::*;

use super::media::{FetchImage, create_texture};
use super::ui::Action;
use super::widgets::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    Edit,
    Cancel,
    Save,
    /// Drops the edit of a refused save and shows the file as it is now.
    Reload,
    /// Saves over a file that changed under the edit.
    Overwrite,
    Changed,
}

/// A file being changed. Kept by folder and path, so opening another file or
/// conversation and coming back loses nothing.
struct Edit {
    original: String,
    text: String,
    /// Sent to be saved, until the preview shows it.
    saving: Option<String>,
}

pub struct FilesPane {
    pub root: Rid,
    title: Rid,
    search: Rid,
    status: Rid,
    scroll: Rid,
    list: Rid,
    preview: Rid,
    header: Rid,
    extra: Rid,
    image_scroll: Rid,
    image: Rid,
    texture: Rid,
    /// The address of the picture asked for or shown.
    address: Option<String>,
    text: Rid,
    footer: Rid,
    edited: Rid,
    save: Rid,
    edits: HashMap<(String, String), Edit>,
    /// The editor shows the open file's edit, not its saved text.
    editing: bool,
    same_device: bool,
    header_actions: Rid,
    last: Option<FilesPanelView>,
}

fn key(view: &FilesPanelView) -> Option<(String, String)> {
    view.preview
        .as_ref()
        .map(|preview| (view.root.clone(), preview.path.clone()))
}

/// What the Artifacts pane can draw.
fn renders(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        ["html", "htm", "svg", "jsx", "tsx", "mmd", "mermaid"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

impl FilesPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "files-pane");
        let header = row(root, 8.0);
        let glyph = icon(header, "folder", 16.0);
        unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
        let title = fill(header, label("Files", 16.0, true));
        unsafe {
            Rlabel_set_wrap(title, 0);
            Rslot_set_valign(title, R_VALIGN_CENTER);
        }
        let header_actions = row(header, 4.0);
        let search = add(root, input("Search files", ""));
        name(search, "files-search");
        on_text(search, actions, |query| {
            Action::core(Event::SetFileQuery { query })
        });
        let status = note(root, "", "muted");
        visible(status, false);
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let list = add(scroll, panel(R_WIDGET_VBOX, 2.0));

        let preview = fill(root, panel(R_WIDGET_VBOX, 6.0));
        let header = row(preview, 6.0);
        let extra = add(preview, panel(R_WIDGET_VBOX, 6.0));
        let image_scroll = fill(preview, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let image = add(image_scroll, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
        unsafe { Rimage_set_stretch(image, R_STRETCH_FIT) };
        let text = fill(preview, unsafe { Rtext_editor_create(c"".as_ptr()) });
        name(text, "file-text");
        unsafe {
            Rtext_editor_set_read_only(text, 1);
            Rtext_editor_set_word_wrap(text, 1);
            Rwidget_set_accessible_name(text, c"Workspace file".as_ptr());
        }
        on_editor_text(text, actions, |_| Action::File(FileOp::Changed));
        let footer = row(preview, 8.0);
        let edited = wide(footer, "", 12.0, "muted");
        chip(footer, "Cancel", actions, Action::File(FileOp::Cancel));
        let save = add(
            footer,
            button(
                "Save",
                R_BUTTON_PRIMARY,
                actions,
                Action::File(FileOp::Save),
            ),
        );
        class(save, "btn-primary");
        name(save, "file-save");
        visible(footer, false);
        visible(preview, false);
        visible(root, false);
        Self {
            root,
            title,
            search,
            status,
            scroll,
            list,
            preview,
            header,
            extra,
            image_scroll,
            image,
            texture: R_INVALID_ID,
            address: None,
            text,
            footer,
            edited,
            save,
            edits: HashMap::new(),
            editing: false,
            same_device: false,
            header_actions,
            last: None,
        }
    }

    pub fn update(&mut self, view: &FilesPanelView, same_device: bool, actions: &Actions) {
        if self.last.as_ref() == Some(view) && self.same_device == same_device {
            return;
        }
        self.same_device = same_device;
        let last = self.last.replace(view.clone());
        let folder = view
            .root
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty());
        set_label(self.title, folder.unwrap_or("Files"));
        unsafe { Rwidget_set_tooltip(self.title, string(&view.root).as_ptr()) };
        unsafe { Rwidget_clear_children(self.header_actions) };
        chip(
            self.header_actions,
            "Collapse",
            actions,
            Action::core(Event::CollapseAllDirectories),
        );
        chip(
            self.header_actions,
            if view.refreshing {
                "Refreshing…"
            } else {
                "Refresh"
            },
            actions,
            Action::core(Event::RefreshFiles),
        );
        let mut root_menu = vec![(
            if view.show_ignored {
                "Hide ignored files".to_owned()
            } else {
                "Show ignored files".to_owned()
            },
            Action::core(Event::SetShowIgnoredFiles {
                show: !view.show_ignored,
            }),
        )];
        if !view.root.is_empty() {
            let root_path = std::path::PathBuf::from(&view.root);
            root_menu.push((
                "Copy full path".to_owned(),
                Action::CopyText(view.root.clone()),
            ));
            if super::local_files::can_reveal(same_device, &root_path) {
                root_menu.push((
                    "Reveal in file manager".to_owned(),
                    Action::LocalReveal(root_path.clone()),
                ));
                root_menu.push((
                    "Open in terminal".to_owned(),
                    Action::LocalTerminal(root_path),
                ));
            }
        }
        more_button(self.header_actions, "File tree actions", actions, root_menu);
        if last.as_ref().is_none_or(|last| last.root != view.root)
            && input_text(self.search) != view.query
        {
            set_input(self.search, &view.query);
        }
        let searching = !view.query.is_empty();
        let status = if view.loading {
            "Loading files…".to_owned()
        } else if searching && view.results.is_empty() {
            format!("No files match “{}”.", view.query)
        } else if !searching && view.entries.is_empty() {
            "No files in workspace.".to_owned()
        } else {
            String::new()
        };
        set_label(self.status, &status);
        visible(self.status, !status.is_empty());
        let modified: HashSet<&str> = view.modified_paths.iter().map(String::as_str).collect();
        redraw(self.list, self.scroll, || {
            let entries = if searching {
                &view.results
            } else {
                &view.entries
            };
            for entry in entries {
                file_row(
                    self.list,
                    entry,
                    searching,
                    &view.root,
                    same_device,
                    modified.contains(entry.path.as_str()),
                    actions,
                );
            }
        });
        if last.is_none_or(|last| last.preview != view.preview || last.root != view.root) {
            self.show_preview(view, actions);
        }
    }

    fn show_preview(&mut self, view: &FilesPanelView, actions: &Actions) {
        visible(self.preview, view.preview.is_some());
        let Some(file) = &view.preview else {
            return;
        };
        let key = (view.root.clone(), file.path.clone());
        if self
            .edits
            .get(&key)
            .is_some_and(|edit| edit.saving.as_ref() == Some(&file.text) && !file.loading)
        {
            self.edits.remove(&key);
        }
        self.editing = self.edits.contains_key(&key);
        self.draw_header(file, actions);
        self.draw_notes(file, actions);

        if self.address != file.image_url {
            self.drop_texture();
            self.address.clone_from(&file.image_url);
            if let Some(url) = &file.image_url {
                actions.borrow_mut().push(Action::FetchImage(FetchImage {
                    url: url.clone(),
                    cache_key: String::new(),
                }));
            }
        }
        visible(self.image_scroll, file.image_url.is_some());
        let shows_text =
            !file.loading && file.error.is_none() && file.image_url.is_none() || self.editing;
        visible(self.text, shows_text);
        let text = self.edits.get(&key).map_or(&file.text, |edit| &edit.text);
        if !editor_text_matches(self.text, text) {
            unsafe { Rtext_editor_set_text(self.text, string(text).as_ptr()) };
        }
        unsafe { Rtext_editor_set_read_only(self.text, (!self.editing).into()) };
        self.show_footer();
    }

    fn draw_header(&self, file: &FilePreviewView, actions: &Actions) {
        unsafe { Rwidget_clear_children(self.header) };
        wide(self.header, &file.path, 12.5, "row-title");
        if let Some(size) = &file.size_label {
            word(self.header, size, 11.5, "muted");
        }
        if file.loading || file.error.is_some() {
            return;
        }
        if file.image_url.is_none() && !file.truncated && renders(&file.path) {
            chip(
                self.header,
                "Preview",
                actions,
                Action::PreviewFile(file.path.clone()),
            );
        }
        if file.editable && !self.editing {
            named_button(
                self.header,
                "file-edit",
                "pencil",
                "Edit this file",
                actions,
                Action::File(FileOp::Edit),
            );
        }
        named_button(
            self.header,
            "file-mention",
            "message-square",
            "Ask about this file (mentions it in the message)",
            actions,
            Action::MentionFile(file.path.clone()),
        );
        let (tip, copied) = if file.image_url.is_some() {
            ("Copy the file path", &file.path)
        } else {
            ("Copy the file's text", &file.text)
        };
        named_button(
            self.header,
            "file-copy",
            "copy",
            tip,
            actions,
            Action::CopyText(copied.clone()),
        );
        let root = self
            .last
            .as_ref()
            .map(|v| v.root.as_str())
            .unwrap_or_default();
        let full = super::local_files::resolve(root, &file.path);
        let mut menu = vec![("Copy path".to_owned(), Action::CopyText(file.path.clone()))];
        if !root.is_empty() {
            menu.push((
                "Copy full path".to_owned(),
                Action::CopyText(full.to_string_lossy().into_owned()),
            ));
        }
        if super::local_files::can_reveal(self.same_device, &full) {
            menu.push((
                "Reveal in file manager".to_owned(),
                Action::LocalReveal(full.clone()),
            ));
            menu.push(("Open in default app".to_owned(), Action::LocalOpen(full)));
        }
        more_button(self.header, "File actions", actions, menu);
    }

    fn draw_notes(&self, file: &FilePreviewView, actions: &Actions) {
        unsafe { Rwidget_clear_children(self.extra) };
        // Only after a save from this edit; an older refusal says nothing about it.
        if file.save_conflict
            && self
                .editing_edit()
                .is_some_and(|edit| edit.saving.is_some())
        {
            let line = row(self.extra, 8.0);
            wide(line, "Changed on disk. Not saved.", 12.5, "usage-warn-text");
            chip(line, "Reload", actions, Action::File(FileOp::Reload));
            chip(line, "Overwrite", actions, Action::File(FileOp::Overwrite));
        }
        if file.loading {
            note(self.extra, "Loading…", "muted");
        } else if let Some(error) = &file.error {
            note(self.extra, error, "error-text");
        } else if file.truncated {
            note(self.extra, "Showing the first megabyte.", "usage-warn-text");
        }
        let Some(lfs) = file
            .lfs
            .as_ref()
            .filter(|_| !file.loading && file.error.is_none())
        else {
            return;
        };
        let body = add(
            card(self.extra, "card", 10.0, 7.0),
            panel(R_WIDGET_VBOX, 4.0),
        );
        let line = row(body, 8.0);
        wide(
            line,
            &format!("Git LFS · {} · {}", lfs.size_label, lfs.state_label),
            12.5,
            "row-title",
        );
        let id = word(line, &lfs.oid_short, 11.5, "muted");
        unsafe { Rwidget_set_tooltip(id, string(&lfs.oid).as_ptr()) };
        if lfs.fetching {
            word(line, "Fetching…", 12.0, "muted");
        } else if lfs.can_fetch {
            chip(
                line,
                "Fetch",
                actions,
                Action::core(Event::FetchLfsObject {
                    path: file.path.clone(),
                }),
            );
        }
        if let Some(message) = &lfs.message {
            note(body, message, "muted");
        }
    }

    /// The open file's edit.
    fn editing_edit(&self) -> Option<&Edit> {
        self.last
            .as_ref()
            .and_then(key)
            .and_then(|key| self.edits.get(&key))
    }

    fn show_footer(&self) {
        visible(self.footer, self.editing);
        let refused = self
            .last
            .as_ref()
            .and_then(|view| view.preview.as_ref())
            .is_some_and(|file| file.save_conflict);
        let edit = self.editing_edit();
        let dirty = edit.is_some_and(|edit| edit.text != edit.original);
        let saving = !refused && edit.is_some_and(|edit| edit.saving.as_ref() == Some(&edit.text));
        set_label(
            self.edited,
            match (saving, dirty) {
                (true, _) => "Saving…",
                (_, true) => "Edited",
                _ => "",
            },
        );
        enabled(self.save, dirty);
    }

    /// The open file's edit would lose changes when cancelled.
    pub fn dirty(&self) -> bool {
        self.editing_edit()
            .is_some_and(|edit| edit.text != edit.original)
    }

    pub fn op(&mut self, op: FileOp, actions: &Actions) -> Option<Event> {
        let view = self.last.clone()?;
        let file = view.preview.as_ref()?;
        let key = key(&view)?;
        let mut event = None;
        match op {
            FileOp::Edit => {
                self.edits.insert(
                    key,
                    Edit {
                        original: file.text.clone(),
                        text: file.text.clone(),
                        saving: None,
                    },
                );
            }
            FileOp::Cancel => {
                self.edits.remove(&key);
            }
            FileOp::Reload => {
                self.edits.remove(&key);
                event = Some(Event::OpenFile {
                    path: file.path.clone(),
                });
            }
            FileOp::Changed => {
                if self.editing
                    && let Some(edit) = self.edits.get_mut(&key)
                {
                    edit.text = editor_text(self.text);
                }
                self.show_footer();
                return None;
            }
            FileOp::Save | FileOp::Overwrite => {
                let edit = self.edits.get_mut(&key)?;
                edit.text = editor_text(self.text);
                edit.saving = Some(edit.text.clone());
                event = Some(Event::SaveFile {
                    path: file.path.clone(),
                    text: edit.text.clone(),
                    base: (op == FileOp::Save).then(|| edit.original.clone()),
                });
            }
        }
        self.show_preview(&view, actions);
        if op == FileOp::Edit {
            unsafe { Rwidget_focus(self.text) };
        }
        event
    }

    fn drop_texture(&mut self) {
        unsafe {
            Rimage_set_texture(self.image, R_INVALID_ID);
            if self.texture != R_INVALID_ID {
                Rtexture_destroy(self.texture);
            }
        }
        self.texture = R_INVALID_ID;
    }

    pub fn image_loaded(&mut self, url: &str, bytes: Option<&[u8]>) {
        if self.address.as_deref() != Some(url) {
            return;
        }
        self.drop_texture();
        if let Some(bytes) = bytes {
            self.texture = create_texture(bytes);
            unsafe { Rimage_set_texture(self.image, self.texture) };
        }
        if self.texture == R_INVALID_ID {
            unsafe { Rwidget_clear_children(self.extra) };
            note(self.extra, "This picture could not be shown.", "error-text");
        }
    }
}

fn file_row(
    list: Rid,
    entry: &FileEntryView,
    whole_path: bool,
    workspace_root: &str,
    same_device: bool,
    modified: bool,
    actions: &Actions,
) {
    let row_wrap = add(list, panel(R_WIDGET_HBOX, 4.0));
    let path = entry.path.clone();
    let event = if entry.directory {
        Event::ToggleDirectory { path }
    } else {
        Event::OpenFile { path }
    };
    let button = fill(
        row_wrap,
        empty_button(R_BUTTON_FLAT, actions, move |_| Action::core(event.clone())),
    );
    class(button, "row-hit");
    name(button, &format!("file:{}", entry.path));
    let line = row(button, 6.0);
    if !whole_path && entry.depth > 0 {
        let indent = add(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        unsafe { Rwidget_set_size(indent, 14.0 * entry.depth as f32, 1.0) };
    }
    let glyph = icon(
        line,
        match (entry.directory, entry.expanded) {
            (true, true) => "chevron-down",
            (true, false) => "chevron-right",
            _ => "file-text",
        },
        13.0,
    );
    let text = fill(
        line,
        label(
            if whole_path { &entry.path } else { &entry.name },
            12.5,
            entry.directory,
        ),
    );
    class(text, if entry.ignored { "muted" } else { "row-title" });
    if modified {
        let dot = add(line, label("•", 14.0, true));
        class(dot, "usage-warn-text");
        unsafe { Rslot_set_valign(dot, R_VALIGN_CENTER) };
    }
    unsafe {
        Rlabel_set_wrap(text, 0);
        Rslot_set_valign(glyph, R_VALIGN_CENTER);
        Rslot_set_valign(text, R_VALIGN_CENTER);
    }
    let full = super::local_files::resolve(workspace_root, &entry.path);
    let mut menu = vec![
        ("Copy path".to_owned(), Action::CopyText(entry.path.clone())),
        (
            "Add to message".to_owned(),
            Action::MentionFile(entry.path.clone()),
        ),
    ];
    if !workspace_root.is_empty() {
        menu.push((
            "Copy full path".to_owned(),
            Action::CopyText(full.to_string_lossy().into_owned()),
        ));
    }
    if super::local_files::can_reveal(same_device, &full) {
        menu.push((
            "Reveal in file manager".to_owned(),
            Action::LocalReveal(full.clone()),
        ));
        if entry.directory {
            menu.push(("Open in terminal".to_owned(), Action::LocalTerminal(full)));
        } else {
            menu.push(("Open in default app".to_owned(), Action::LocalOpen(full)));
        }
    }
    more_button(row_wrap, "Entry actions", actions, menu);
}
