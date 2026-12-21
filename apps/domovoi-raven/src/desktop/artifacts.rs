use domovoi_core::Event;
use domovoi_core::view::{ActiveArtifactView, ArtifactsPanelView, FilePreviewView, ViewModel};
use raven::*;

use super::dialog::{Field, Prompt, given};
use super::media::{FetchImage, ImagePreview};
use super::ui::Action;
use super::widgets::*;

pub struct Artifacts {
    pub root: Rid,
    controls: Rid,
    scroll: Rid,
    body: Rid,
    image: ImagePreview,
    last: Option<ArtifactsPanelView>,
    /// The artifact's file in the workspace, shown instead of the list.
    file: Option<FilePreviewView>,
}

impl Artifacts {
    pub fn new(parent: Rid) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        let controls = add(root, panel(R_WIDGET_VBOX, 8.0));
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let body = add(scroll, panel(R_WIDGET_VBOX, 8.0));
        let image = ImagePreview::new(root);
        Self {
            root,
            controls,
            scroll,
            body,
            image,
            last: None,
            file: None,
        }
    }

    pub fn update(&mut self, model: &ViewModel, actions: &Actions, dark: bool) {
        let view = &model.panel.artifacts;
        let file = model.panel.files.artifact_preview.as_ref();
        let thread_id = model.thread.as_ref().map(|thread| thread.id.as_str());
        if self.last.as_ref() == Some(view) && self.file.as_ref() == file {
            return;
        }
        self.file = file.cloned();
        let old = self.last.as_ref().and_then(|last| last.active.as_ref());
        let same_version = old
            .zip(view.active.as_ref())
            .is_some_and(|(old, active)| old.id == active.id && old.version == active.version);
        let old_offset = if same_version {
            offset(self.scroll)
        } else {
            0.0
        };
        let same_source = old.zip(view.active.as_ref()).is_some_and(|(old, active)| {
            same_version && old.mode == active.mode && old.source == active.source
        });
        unsafe {
            Rwidget_clear_children(self.controls);
            Rwidget_clear_children(self.body);
        }
        let inline = if let Some(file) = file {
            self.show_file(file, actions);
            false
        } else if let Some(active) = &view.active {
            self.show_artifact(active, actions, dark, same_source)
        } else {
            let title = match view.total {
                0 => "Artifacts".to_owned(),
                total => format!("Artifacts ({total})"),
            };
            add(self.controls, label(&title, 20.0, true));
            if view.items.is_empty() && !view.loading && view.error.is_none() {
                add(
                    self.body,
                    label("This conversation has no artifacts.", 14.0, false),
                );
            }
            for item in &view.items {
                let row = add(self.body, panel(R_WIDGET_HBOX, 8.0));
                fill(
                    row,
                    button(
                        &item.title,
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::OpenArtifact(item.id.clone()),
                    ),
                );
                let summary = if item.streaming {
                    "Updating…".into()
                } else if item.version_count > 1 {
                    format!(
                        "{} · v{} · {}",
                        item.kind,
                        item.latest_version,
                        count(item.version_count as usize, "version")
                    )
                } else {
                    format!("{} · v{}", item.kind, item.latest_version)
                };
                add(row, label(&summary, 13.0, false));
                if let (Some(thread_id), Some(path)) = (
                    thread_id,
                    item.path.as_ref().filter(|path| {
                        let path = path.to_lowercase();
                        path.ends_with(".html") || path.ends_with(".htm")
                    }),
                ) {
                    named_button(
                        row,
                        "artifact-file",
                        "file-text",
                        "View the workspace file",
                        actions,
                        Action::core(Event::OpenArtifactFile {
                            thread_id: thread_id.to_owned(),
                            path: path.clone(),
                        }),
                    );
                }
                if !item.item_id.is_empty() {
                    named_button(
                        row,
                        &format!("artifact-jump:{}", item.id),
                        "message-square",
                        "Jump to message",
                        actions,
                        Action::RevealItem(item.item_id.clone()),
                    );
                }
            }
            if view.loading {
                note(self.body, "Loading artifacts…", "muted");
            }
            if let Some(error) = &view.error {
                note(self.body, error, "muted");
            }
            let more = |text: &str, event: Event, on: bool| {
                let button = chip(row(self.body, 0.0), text, actions, Action::core(event));
                name(button, "artifacts-more");
                enabled(button, on);
            };
            if view.has_more {
                let text = if view.loading_more {
                    "Loading…"
                } else {
                    "Load more"
                };
                more(
                    text,
                    Event::LoadMoreArtifacts,
                    !view.loading && !view.loading_more,
                );
            } else if view.error.is_some() {
                more("Try again", Event::LoadArtifactGallery, !view.loading);
            } else if view.can_load_earlier {
                // An older server has no gallery: the loaded rows are the
                // gallery, and this brings more of them.
                more("Load earlier", Event::LoadEarlier, !view.loading);
            }
            false
        };
        if !inline {
            self.image.reset();
        }
        visible(self.scroll, !inline);
        visible(self.image.root, inline);
        if !inline {
            unsafe { Rscroll_box_set_offset(self.scroll, 0.0, old_offset) };
        }
        self.last = Some(view.clone());
    }

    fn show_file(&self, file: &FilePreviewView, actions: &Actions) {
        let header = add(self.controls, panel(R_WIDGET_HBOX, 8.0));
        add(
            header,
            button(
                "All artifacts",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::CloseArtifactFile),
            ),
        );
        wide(header, &file.path, 13.0, "row-title");
        if file.loading {
            note(self.body, "Loading the file…", "muted");
            return;
        }
        if let Some(error) = &file.error {
            note(self.body, error, "muted");
            return;
        }
        chip(
            header,
            "Preview",
            actions,
            Action::PreviewFile(file.path.clone()),
        );
        chip(
            header,
            "Add to message",
            actions,
            Action::core(Event::AppendToDraft {
                text: format!("@{} ", file.path),
            }),
        );
        let source = add(self.body, label(&file.text, 13.0, false));
        unsafe {
            Rlabel_set_selectable(source, 1);
            Rlabel_set_font(source, Rfont_get_monospace());
        }
        if file.truncated {
            note(self.body, "The server truncated this file.", "muted");
        }
    }

    fn show_artifact(
        &mut self,
        view: &ActiveArtifactView,
        actions: &Actions,
        dark: bool,
        same_source: bool,
    ) -> bool {
        let header = add(self.controls, panel(R_WIDGET_HBOX, 8.0));
        add(
            header,
            button(
                "All artifacts",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::CloseArtifact),
            ),
        );
        fill(header, label(&view.title, 20.0, true));
        let toolbar = wrap_row(self.controls);
        let version = add(toolbar, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        unsafe { Rwidget_set_accessible_name(version, c"Artifact version".as_ptr()) };
        let versions: Vec<u32> = view
            .versions
            .iter()
            .map(|version| version.version)
            .collect();
        let selected = versions.iter().position(|version| *version == view.version);
        combo_items(
            version,
            versions.iter().map(|version| format!("Version {version}")),
            selected,
        );
        on_combo(version, actions, move |index| {
            Action::ArtifactVersion(
                usize::try_from(index)
                    .ok()
                    .and_then(|index| versions.get(index).copied()),
            )
        });
        visible(version, view.versions.len() > 1);
        for (mode, title) in [("preview", "Preview"), ("code", "Source")] {
            let style = if view.mode == mode {
                R_BUTTON_PRIMARY
            } else {
                R_BUTTON_FLAT
            };
            add(
                toolbar,
                button(
                    title,
                    style,
                    actions,
                    Action::core(Event::SetArtifactViewMode { mode: mode.into() }),
                ),
            );
        }
        if let Some(url) = view.preview_url.as_ref().or(view.hosted_url.as_ref()) {
            add(
                toolbar,
                button(
                    "Open in browser",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::OpenUrl(url.clone()),
                ),
            );
        }
        add(
            toolbar,
            button(
                "Refresh",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::RefreshArtifactPreview { dark }),
            ),
        );
        if !view.item_id.is_empty() {
            chip(
                toolbar,
                "Jump to message",
                actions,
                Action::RevealItem(view.item_id.clone()),
            );
        }
        let id = view.id.clone();
        let ask = Prompt::new(
            "Change this artifact",
            "Add to message",
            vec![Field::lines("What should change?", "")],
            move |answers| {
                Some(Event::AskAboutArtifact {
                    artifact_id: id.clone(),
                    prompt: given(answers.first()?)?,
                })
            },
        )
        .detail("This goes into your message, where you can edit it before sending.");
        chip(
            toolbar,
            "Ask for a change…",
            actions,
            Action::Prompt(Box::new(ask)),
        );
        if view.loading {
            add(self.body, label("Loading artifact…", 14.0, false));
            return false;
        }
        if let Some(error) = &view.error {
            add(self.body, label(error, 14.0, false));
            return false;
        }
        if view.mode != "code" {
            if view.kind == "svg" && !view.source.trim().is_empty() {
                if !same_source {
                    self.image.inline_svg(&view.source);
                }
                return true;
            }
            if view.kind == "mermaid"
                && let Some(url) = &view.preview_url
            {
                if self.image.begin(url, true) {
                    actions.borrow_mut().push(Action::FetchImage(FetchImage {
                        url: url.clone(),
                        cache_key: String::new(),
                    }));
                }
                return true;
            }
        }
        if !view.source.is_empty() {
            let source = add(self.body, label(&view.source, 14.0, false));
            unsafe {
                Rlabel_set_selectable(source, 1);
                if view.mode == "code" || view.kind != "markdown" {
                    Rlabel_set_font(source, Rfont_get_monospace());
                }
            }
        } else {
            add(
                self.body,
                label("Open the preview in your browser.", 14.0, false),
            );
        }
        if view.truncated {
            add(
                self.body,
                label("The server truncated this preview.", 13.0, false),
            );
        }
        false
    }

    pub fn image_loaded(&mut self, url: &str, bytes: &[u8]) {
        self.image.loaded(url, bytes);
    }
    pub fn image_failed(&self, url: &str) {
        self.image.failed(url);
    }
}
