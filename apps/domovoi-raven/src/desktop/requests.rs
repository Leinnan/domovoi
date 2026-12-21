use std::collections::HashMap;

use domovoi_core::view::{QuestionView, RequestView};
use domovoi_core::{Event, QuestionAnswer};
use domovoi_raven::{Approval, proposed_edit, question_answers};
use raven::*;

use super::ui::Action;
use super::widgets::*;

struct Question {
    spec: QuestionView,
    combo: Option<Rid>,
    checks: Vec<(Rid, String)>,
    custom: Option<Rid>,
}

impl Question {
    fn new(parent: Rid, spec: &QuestionView, actions: &Actions) -> Self {
        let title = match spec.header.as_str() {
            "" => spec.question.clone(),
            header if spec.question.is_empty() => header.to_owned(),
            header => format!("{header} · {}", spec.question),
        };
        add(parent, label(&title, 14.0, true));
        if !spec.link.is_empty() {
            let open = add(
                parent,
                button(
                    "Open sign-in page",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::OpenUrl(spec.link.clone()),
                ),
            );
            class(open, "btn-secondary");
        }
        let mut checks = Vec::new();
        let combo = if spec.multi_select {
            for option in &spec.options {
                let check = add(
                    parent,
                    checkbox(&option.label, actions, Action::QuestionChanged),
                );
                if !option.description.is_empty() {
                    let detail = add(parent, label(&option.description, 13.0, false));
                    padding(detail, 22.0, 0.0);
                }
                checks.push((check, option.value.clone()));
            }
            None
        } else if spec.options.is_empty() {
            None
        } else {
            let combo = add(parent, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
            let labels = std::iter::once("Choose an answer".to_owned()).chain(
                spec.options.iter().map(|option| {
                    if option.description.is_empty() {
                        option.label.clone()
                    } else {
                        format!("{} · {}", option.label, option.description)
                    }
                }),
            );
            combo_items(combo, labels, Some(0));
            on_combo(combo, actions, |_| Action::QuestionChanged);
            Some(combo)
        };
        let custom = (spec.allow_custom_answer || spec.options.is_empty()).then(|| {
            let input = add(parent, input("Type an answer", ""));
            on_input(input, actions, Action::QuestionChanged);
            input
        });
        Self {
            spec: spec.clone(),
            combo,
            checks,
            custom,
        }
    }

    fn values(&self) -> Vec<String> {
        if let Some(combo) = self.combo {
            let index = unsafe { Rcombo_box_get_selected(combo) };
            return usize::try_from(index - 1)
                .ok()
                .and_then(|index| self.spec.options.get(index))
                .map_or_else(Vec::new, |option| vec![option.value.clone()]);
        }
        self.checks
            .iter()
            .filter(|(widget, _)| unsafe { Rcheckbox_is_checked(*widget) != 0 })
            .map(|(_, value)| value.clone())
            .collect()
    }
}

struct RequestCard {
    root: Rid,
    spec: RequestView,
    questions: Vec<Question>,
    submit: Option<Rid>,
    sent: bool,
}

impl RequestCard {
    fn new(request: &RequestView, actions: &Actions) -> Self {
        let root = unsafe { Rwidget_create(R_WIDGET_BORDER) };
        let form = add(root, panel(R_WIDGET_VBOX, 7.0));
        unsafe {
            Rborder_set_padding(root, 12.0, 10.0, 12.0, 10.0);
            Rborder_set_corner_radius(root, RADIUS, RADIUS, RADIUS, RADIUS);
        }
        let title = if request.kind == "user_input" {
            "Question from the agent"
        } else {
            "Approval required"
        };
        add(form, label(title, 15.0, true));
        if !request.prompt.is_empty() {
            add(form, label(&request.prompt, 14.0, false));
        }
        if let Some(detail) = &request.detail {
            let detail = add(form, label(detail, 13.0, false));
            unsafe { Rlabel_set_selectable(detail, 1) };
        }
        for file in &request.files {
            let code = add(form, label(&proposed_edit(file), 13.0, false));
            unsafe {
                Rlabel_set_font(code, Rfont_get_monospace());
                Rlabel_set_selectable(code, 1);
            }
        }
        let questions = request
            .questions
            .iter()
            .map(|question| Question::new(form, question, actions))
            .collect::<Vec<_>>();
        let buttons = add(form, panel(R_WIDGET_HBOX, 7.0));
        let submit = if request.kind == "user_input" {
            let submit = (!questions.is_empty()).then(|| {
                let control = add(
                    buttons,
                    button(
                        "Submit answer",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::SubmitQuestion(request.id.clone()),
                    ),
                );
                class(control, "btn-primary");
                control
            });
            let dismiss = add(
                buttons,
                button(
                    "Dismiss",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::DismissUserInput {
                        request_id: request.id.clone(),
                    }),
                ),
            );
            class(dismiss, "btn-secondary");
            submit
        } else {
            let session_label = if request.session_label.is_empty() {
                "Allow for Session"
            } else {
                &request.session_label
            };
            for (label, decision, classes) in [
                ("Allow", Approval::Allow, "btn-primary"),
                (session_label, Approval::AllowForSession, "btn-secondary"),
                ("Decline", Approval::Decline, "btn-secondary"),
            ] {
                let control = add(
                    buttons,
                    button(
                        label,
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::Approve {
                            request_id: request.id.clone(),
                            decision,
                        },
                    ),
                );
                class(control, classes);
            }
            None
        };
        let card = Self {
            root,
            spec: request.clone(),
            questions,
            submit,
            sent: false,
        };
        card.update_submit();
        card
    }

    fn answers(&self) -> Option<Vec<QuestionAnswer>> {
        let fields = self
            .questions
            .iter()
            .map(|q| {
                (
                    &q.spec,
                    q.values(),
                    q.custom.map(input_text).unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>();
        question_answers(
            fields
                .iter()
                .map(|(spec, values, custom)| (*spec, values.as_slice(), custom.as_str())),
        )
    }

    fn update_submit(&self) {
        if let Some(submit) = self.submit {
            enabled(submit, self.answers().is_some());
        }
    }
}

pub struct Requests {
    pub scroll: Rid,
    list: Rid,
    cards: HashMap<String, RequestCard>,
    secrets: HashMap<String, (Rid, Rid, bool)>,
}

impl Requests {
    pub fn new(parent: Rid) -> Self {
        let scroll = add(parent, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let list = add(scroll, panel(R_WIDGET_VBOX, 8.0));
        unsafe { Rwidget_set_max_size(scroll, -1.0, 235.0) };
        visible(scroll, false);
        Self {
            scroll,
            list,
            cards: HashMap::new(),
            secrets: HashMap::new(),
        }
    }

    pub fn update(
        &mut self,
        requests: &[RequestView],
        switched: bool,
        secrets: &[domovoi_core::view::SecretRequestView],
        actions: &Actions,
    ) {
        self.secrets.retain(|id, (root, field, _)| {
            if !switched && secrets.iter().any(|secret| &secret.item_id == id) {
                return true;
            }
            set_input(*field, "");
            unsafe { Rwidget_destroy(*root) };
            false
        });
        for secret in secrets {
            self.secrets
                .entry(secret.item_id.clone())
                .or_insert_with(|| {
                    let root = add(self.list, panel(R_WIDGET_VBOX, 6.0));
                    padding(root, 10.0, 7.0);
                    add(root, label(&secret.label, 14.0, true));
                    if !secret.reason.is_empty() {
                        add(root, label(&secret.reason, 13.0, false));
                    }
                    let field = add(
                        root,
                        input(
                            if secret.placeholder.is_empty() {
                                "Enter secret"
                            } else {
                                &secret.placeholder
                            },
                            "",
                        ),
                    );
                    unsafe { Rtext_input_set_password(field, 1) };
                    if !secret.hint.is_empty() {
                        add(root, label(&secret.hint, 12.0, false));
                    }
                    let actions_row = add(root, panel(R_WIDGET_HBOX, 6.0));
                    let provide = add(
                        actions_row,
                        button(
                            "Provide secret",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::SecretAnswer(secret.item_id.clone()),
                        ),
                    );
                    class(provide, "btn-primary");
                    let decline = add(
                        actions_row,
                        button(
                            "Decline",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::SecretDecline(secret.item_id.clone()),
                        ),
                    );
                    class(decline, "btn-secondary");
                    if let Some(url) = &secret.url {
                        let open = add(
                            actions_row,
                            button(
                                "Open link",
                                R_BUTTON_DEFAULT,
                                actions,
                                Action::OpenUrl(url.clone()),
                            ),
                        );
                        class(open, "btn-secondary");
                    }
                    (root, field, false)
                });
        }
        self.cards.retain(|id, card| {
            if !switched
                && requests
                    .iter()
                    .any(|request| request.id == *id && *request == card.spec)
            {
                return true;
            }
            unsafe { Rwidget_destroy(card.root) };
            false
        });
        for (index, request) in requests.iter().enumerate() {
            let card = self
                .cards
                .entry(request.id.clone())
                .or_insert_with(|| RequestCard::new(request, actions));
            let index = i32::try_from(index).expect("Raven request index fits in an int");
            unsafe {
                if Rwidget_get_child(self.list, index) != card.root {
                    Rwidget_insert_child(self.list, card.root, index);
                }
            }
        }
        visible(self.scroll, !requests.is_empty() || !secrets.is_empty());
    }

    pub fn secret(&self, id: &str, decline: bool) -> Option<Event> {
        let (_, field, sent) = self.secrets.get(id)?;
        if *sent {
            return None;
        }
        if decline {
            return Some(Event::DeclineSecret { item_id: id.into() });
        }
        let value = input_text(*field);
        (!value.is_empty()).then(|| Event::AnswerSecret {
            item_id: id.into(),
            value,
        })
    }

    pub fn clear_secret(&mut self, id: &str) {
        if let Some((root, field, sent)) = self.secrets.get_mut(id) {
            set_input(*field, "");
            enabled(*root, false);
            *sent = true;
        }
    }

    pub fn changed(&self) {
        self.cards.values().for_each(RequestCard::update_submit);
    }

    pub fn answer(&self, id: &str) -> Option<Event> {
        let card = self
            .cards
            .get(id)
            .filter(|card| !card.sent && card.submit.is_some())?;
        Some(Event::RespondUserInput {
            request_id: id.to_owned(),
            answers: card.answers()?,
        })
    }

    pub fn approval(&self, id: &str, decision: Approval) -> Option<Event> {
        let card = self.cards.get(id).filter(|card| !card.sent)?;
        decision.respond(&card.spec)
    }

    pub fn mark_sent(&mut self, id: &str) {
        if let Some(card) = self.cards.get_mut(id) {
            card.sent = true;
            enabled(card.root, false);
        }
    }

    pub fn unlock(&mut self) {
        for (root, _, sent) in self.secrets.values_mut() {
            if *sent {
                *sent = false;
                enabled(*root, true);
            }
        }
        for card in self.cards.values_mut().filter(|card| card.sent) {
            card.sent = false;
            enabled(card.root, true);
        }
    }
}
