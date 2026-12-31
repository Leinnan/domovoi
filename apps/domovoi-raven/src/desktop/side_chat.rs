use domovoi_core::{
    Event,
    view::{SideChatView, ThreadPageView},
};
use domovoi_raven::Changes;
use raven::*;

use super::{requests::Requests, transcript::Transcript, ui::Action, widgets::*};

pub struct SideChat {
    root: Rid,
    pub requests: Requests,
    pub transcript: Transcript,
    editor: Rid,
    composer_surface: Rid,
    controls: ComposerControls,
    glass: bool,
    plan: bool,
    applied_material: Option<bool>,
    title: Rid,
    title_width: f32,
    full_title: String,
    quote: Rid,
    clear_quote: Rid,
    status: Rid,
    send: Rid,
    stop: Rid,
    add_to_chat: Rid,
    mode: Rid,
    other: Rid,
    delete: Rid,
    draft_revision: Option<u32>,
    focus_revision: Option<u32>,
    page: Option<ThreadPageView>,
}

impl SideChat {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 0.0));
        let column = centered_column(root, panel(R_WIDGET_VBOX, GAP));
        unsafe {
            Rslot_set_fill(column, 1.0);
            Rwidget_set_name(root, c"side-chat-pane".as_ptr());
        }
        let header = add(column, panel(R_WIDGET_HBOX, 6.0));
        let title = fill(header, label("Side chat", 16.0, true));
        unsafe {
            Rlabel_set_wrap(title, 0);
            Rslot_set_valign(title, R_VALIGN_CENTER);
            Rwidget_set_accessible_role(title, R_ROLE_HEADING);
        }
        let other = add(
            header,
            menu_button("Chats…", actions, Action::OtherSideChats),
        );
        add(
            header,
            button(
                "Close",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::CloseSideChat),
            ),
        );
        let transcript = Transcript::new(column, actions, true);
        let requests = Requests::new(column);
        let status = add(column, label("", 13.0, false));
        let quote = add(column, label("", 13.0, false));
        let clear_quote = add(
            column,
            button(
                "Remove quote",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::ClearSideChatQuote),
            ),
        );
        let composer_surface = card(column, "composer", 12.0, 10.0);
        unsafe { Rwidget_set_name(composer_surface, c"side-composer-surface".as_ptr()) };
        let composer = add(composer_surface, panel(R_WIDGET_VBOX, 6.0));
        let editor = add(composer, unsafe { Rtext_editor_create(c"".as_ptr()) });
        class(editor, "composer-editor");
        unsafe {
            Rwidget_set_name(editor, c"side-composer".as_ptr());
            Rwidget_set_accessible_name(editor, c"Side chat message".as_ptr());
            Rwidget_set_size(editor, 0.0, EDITOR_LINE);
            Rtext_editor_set_line_numbers(editor, 0);
            Rtext_editor_set_auto_pairs(editor, 0);
            Rtext_editor_set_tab_inserts_spaces(editor, 0);
            Rtext_editor_set_word_wrap(editor, 1);
            Rtext_editor_set_placeholder(editor, c"Ask about this conversation".as_ptr());
        }
        let chips = add(composer, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        visible(chips, false);
        let controls = ComposerControls::new(composer, chips);
        let utilities = controls.options;
        let mode = add(utilities, menu_button("Mode…", actions, Action::SideMode));
        let add_to_chat = add(
            utilities,
            button(
                "Add to chat",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::AddSideChatToChat),
            ),
        );
        let delete = add(
            utilities,
            button(
                "Delete…",
                R_BUTTON_FLAT,
                actions,
                Action::Confirm {
                    title: "Delete side chat?".into(),
                    detail: "This removes the side conversation.".into(),
                    event: Box::new(Event::DeleteSideChat),
                },
            ),
        );
        let actions_row = controls.submit;
        let stop = add(
            actions_row,
            button(
                "Stop",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::StopSideChat),
            ),
        );
        let send = add(
            actions_row,
            button("Send", R_BUTTON_PRIMARY, actions, Action::SideSubmit),
        );
        visible(root, false);
        Self {
            root,
            requests,
            transcript,
            editor,
            composer_surface,
            controls,
            glass: true,
            plan: false,
            applied_material: None,
            title,
            title_width: -1.0,
            full_title: String::new(),
            quote,
            clear_quote,
            status,
            send,
            stop,
            add_to_chat,
            mode,
            other,
            delete,
            draft_revision: None,
            focus_revision: None,
            page: None,
        }
    }

    pub fn set_glass(&mut self, glass: bool) {
        self.glass = glass;
        self.applied_material = None;
        self.apply_material();
        self.transcript.set_glass(glass);
    }

    fn apply_material(&mut self) {
        if self.applied_material == Some(self.glass) {
            return;
        }
        self.applied_material = Some(self.glass);
        material(self.composer_surface, self.glass, R_MATERIAL_FROSTED_GLASS);
    }

    pub fn update_placeholder(&self, dark: bool) {
        tint_placeholder(self.editor, dark);
    }

    pub fn draft(&self) -> String {
        editor_text(self.editor)
    }

    pub fn set_visible(&self, show: bool) {
        visible(self.root, show);
    }

    pub fn update(
        &mut self,
        view: Option<&SideChatView>,
        changed: bool,
        show: bool,
        actions: &Actions,
    ) {
        self.set_visible(show && view.is_some());
        let Some(view) = view else {
            if self.draft_revision.take().is_some() {
                self.focus_revision = None;
                self.page = None;
                self.transcript
                    .update(None, true, &Changes::default(), actions);
                self.requests.update(&[], true, &[], actions);
            }
            return;
        };
        let mut delta = Changes::default();
        if changed || self.draft_revision.is_none() {
            let id = view
                .thread_id
                .clone()
                .unwrap_or_else(|| format!("unstarted:{}", view.parent_thread_id));
            let new_page = self.page.as_ref().is_none_or(|page| page.id != id);
            delta.thread_order = self.page.as_ref().is_none_or(|page| {
                !page
                    .items
                    .iter()
                    .map(|item| &item.id)
                    .eq(view.items.iter().map(|item| &item.id))
            });
            delta.thread_header = self.page.as_ref().is_none_or(|page| {
                page.loading != view.loading
                    || page.has_earlier != view.has_earlier
                    || page.loading_earlier != view.loading_earlier
                    || page.working != view.working
                    || page.working_since_ms != view.working_since_ms
                    || page.working_activity != view.working_activity
                    || page.status != view.status
            });
            if let Some(page) = &self.page {
                let old: std::collections::HashMap<_, _> =
                    page.items.iter().map(|item| (&item.id, item)).collect();
                delta.rows.extend(
                    view.items
                        .iter()
                        .filter(|item| old.get(&item.id) != Some(item))
                        .map(|item| item.id.clone()),
                );
            }
            if new_page || delta.thread_order || delta.thread_header || !delta.rows.is_empty() {
                self.page = Some(ThreadPageView {
                    id,
                    items: view.items.clone(),
                    loading: view.loading,
                    has_earlier: view.has_earlier,
                    loading_earlier: view.loading_earlier,
                    status: view.status.clone(),
                    working: view.working,
                    working_since_ms: view.working_since_ms,
                    working_activity: view.working_activity.clone(),
                    ..Default::default()
                });
            }
            self.requests
                .update(&view.pending_requests, new_page, &[], actions);
            let title = if view.title.is_empty() {
                "Side chat"
            } else {
                &view.title
            };
            if title != self.full_title {
                self.full_title = title.into();
                self.title_width = -1.0;
                unsafe {
                    let tip = if view.parent_title.is_empty() {
                        title.to_owned()
                    } else {
                        format!("{title}\nBeside {}", view.parent_title)
                    };
                    Rwidget_set_tooltip(self.title, string(&tip).as_ptr());
                    Rwidget_set_accessible_name(self.title, string(title).as_ptr());
                }
            }
            let note = if !view.pending_sends.is_empty() {
                "Waiting to send…"
            } else {
                ""
            };
            set_label(self.status, note);
            visible(self.status, !note.is_empty());
            set_label(
                self.quote,
                view.quote.as_ref().map_or("", |quote| &quote.preview),
            );
            visible(self.quote, view.quote.is_some());
            visible(self.clear_quote, view.quote.is_some());
            visible(self.stop, view.can_stop);
            visible(self.add_to_chat, view.can_add_to_chat);
            visible(self.mode, !view.interaction_modes.is_empty());
            visible(self.other, !view.others.is_empty());
            visible(self.delete, view.can_delete);
            enabled(self.send, view.can_send);
            if self.draft_revision != Some(view.draft_revision) {
                if !editor_text_matches(self.editor, &view.draft) {
                    unsafe { Rtext_editor_set_text(self.editor, string(&view.draft).as_ptr()) };
                }
                self.draft_revision = Some(view.draft_revision);
            }
            if show && self.focus_revision != Some(view.focus_revision) {
                self.focus_revision = Some(view.focus_revision);
                unsafe { Rwidget_focus(self.editor) };
            }
        }
        self.plan = view.interaction_mode == "plan";
        self.apply_material();
        unsafe {
            Rtext_editor_set_placeholder(
                self.editor,
                if self.plan {
                    c"Describe what to plan…"
                } else {
                    c"Ask about this conversation"
                }
                .as_ptr(),
            )
        };
        if show {
            let width = width(self.title);
            if self.title_width != width {
                self.title_width = width;
                fit_label(self.title, &self.full_title, 16.0, true, width);
            }
            editor_height(self.editor);
            self.controls.layout(0.0);
        }
        self.transcript
            .update(self.page.as_ref(), false, &delta, actions);
    }
}
