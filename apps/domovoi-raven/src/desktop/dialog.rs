//! A small dialog that asks for a few values and turns them into one event.

use std::rc::Rc;

use domovoi_core::Event;
use raven::*;

use super::ui::Action;
use super::widgets::*;

/// One value the dialog asks for. Its answer is a string: the text, or the
/// chosen option's value.
#[derive(Clone)]
pub enum Field {
    Text {
        label: String,
        value: String,
    },
    Secret {
        label: String,
    },
    Lines {
        label: String,
        value: String,
    },
    /// `options` are (value, label).
    Choice {
        label: String,
        options: Vec<(String, String)>,
        value: String,
    },
}

impl Field {
    pub fn text(label: &str, value: &str) -> Self {
        Self::Text {
            label: label.into(),
            value: value.into(),
        }
    }

    pub fn lines(label: &str, value: &str) -> Self {
        Self::Lines {
            label: label.into(),
            value: value.into(),
        }
    }
}

type Answer = dyn Fn(&[String]) -> Option<Event>;

#[derive(Clone)]
pub struct Prompt {
    title: String,
    detail: String,
    commit: String,
    fields: Vec<Field>,
    /// None keeps the dialog open: something it needs is missing.
    answer: Rc<Answer>,
}

impl Prompt {
    pub fn new(
        title: impl Into<String>,
        commit: impl Into<String>,
        fields: Vec<Field>,
        answer: impl Fn(&[String]) -> Option<Event> + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            detail: String::new(),
            commit: commit.into(),
            fields,
            answer: Rc::new(answer),
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn open(self, window: Rid, actions: &Actions) {
        let root = panel(R_WIDGET_VBOX, 8.0);
        padding(root, 18.0, 14.0);
        unsafe {
            Rwidget_set_min_size(root, 400.0, 0.0);
            Rwidget_set_name(root, c"prompt-dialog".as_ptr());
        }
        add(root, label(&self.title, 17.0, true));
        if !self.detail.is_empty() {
            let detail = add(root, label(&self.detail, 12.5, false));
            class(detail, "muted");
        }
        let widgets: Rc<[Rid]> = self
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let widget = field.build(root);
                unsafe { Rwidget_set_name(widget, string(&format!("prompt-{index}")).as_ptr()) };
                widget
            })
            .collect();
        let commit = Action::CommitPrompt {
            dialog: root,
            widgets: Rc::clone(&widgets),
            prompt: self.clone(),
        };
        if let ([field], [widget]) = (&self.fields[..], &widgets[..])
            && matches!(field, Field::Text { .. } | Field::Secret { .. })
        {
            on_commit(*widget, actions, commit.clone());
        }
        let buttons = add(root, panel(R_WIDGET_HBOX, 8.0));
        fill(buttons, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let cancel = add(
            buttons,
            button("Cancel", R_BUTTON_FLAT, actions, Action::CloseDialog(root)),
        );
        class(cancel, "btn-secondary");
        let save = add(
            buttons,
            button(&self.commit, R_BUTTON_PRIMARY, actions, commit),
        );
        class(save, "btn-primary");
        unsafe {
            Rwidget_set_name(save, c"prompt-commit".as_ptr());
            Rdialog_open(window, root, None, std::ptr::null_mut());
            Rwidget_focus(widgets.first().copied().unwrap_or(save));
        }
    }

    pub fn event(&self, widgets: &[Rid]) -> Option<Event> {
        let answers: Vec<String> = self
            .fields
            .iter()
            .zip(widgets)
            .map(|(field, widget)| field.read(*widget))
            .collect();
        (self.answer)(&answers)
    }
}

impl Field {
    fn build(&self, root: Rid) -> Rid {
        let caption = |text: &str| {
            let caption = add(root, label(text, 12.0, false));
            class(caption, "meta");
        };
        match self {
            Self::Text { label, value } => {
                caption(label);
                add(root, input(label, value))
            }
            Self::Secret { label } => {
                caption(label);
                let field = add(root, input(label, ""));
                unsafe { Rtext_input_set_password(field, 1) };
                field
            }
            Self::Lines { label, value } => {
                caption(label);
                let field = add(root, unsafe { Rtext_editor_create(string(value).as_ptr()) });
                unsafe {
                    Rtext_editor_set_word_wrap(field, 1);
                    Rwidget_set_size(field, 460.0, 120.0);
                    Rwidget_set_accessible_name(field, string(label).as_ptr());
                }
                field
            }
            Self::Choice {
                label,
                options,
                value,
            } => {
                caption(label);
                let field = add(root, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
                combo_items(
                    field,
                    options.iter().map(|(_, label)| label),
                    options.iter().position(|(option, _)| option == value),
                );
                unsafe { Rwidget_set_accessible_name(field, string(label).as_ptr()) };
                field
            }
        }
    }

    fn read(&self, widget: Rid) -> String {
        match self {
            Self::Text { .. } | Self::Secret { .. } => input_text(widget),
            Self::Lines { .. } => editor_text(widget),
            Self::Choice { options, .. } => {
                usize::try_from(unsafe { Rcombo_box_get_selected(widget) })
                    .ok()
                    .and_then(|index| options.get(index))
                    .map_or_else(String::new, |(value, _)| value.clone())
            }
        }
    }
}

/// The text without the spaces around it, when there is any.
pub fn given(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
