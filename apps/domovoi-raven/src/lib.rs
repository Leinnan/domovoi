//! Toolkit-independent parts of the Raven shell, tested without a native SDK.

pub mod markdown;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use domovoi_core::delta::{ThreadChange, ViewDelta};
use domovoi_core::view::{
    ComposerView, ConnectionView, DiffFileView, DiffLineKind, ItemView, MarkdownRun, QuestionView,
    RequestView, ToastView, ViewModel,
};
use domovoi_core::{Event, QuestionAnswer};

/// The renderer can update once per frame after applying all host messages.
#[derive(Default)]
pub struct Changes {
    pub sidebar: bool,
    pub connection: bool,
    pub composer: bool,
    pub thread_header: bool,
    pub thread_order: bool,
    pub toast: bool,
    pub panel: bool,
    pub side_chat: bool,
    pub settings: bool,
    pub workspace_terminals: bool,
    pub bots: bool,
    pub rows: HashSet<String>,
}

impl Changes {
    pub fn apply(&mut self, view: &mut ViewModel, delta: ViewDelta) {
        self.sidebar |= delta.sidebar.is_some();
        self.connection |= delta.connection.is_some();
        self.composer |= delta.composer.is_some() || delta.route.is_some();
        self.toast |= delta.toast.is_some();
        self.panel |= delta.panel.is_some();
        self.bots |= delta.bots.is_some();
        self.side_chat |= delta.side_chat.is_some();
        self.settings |= delta.settings.is_some();
        self.workspace_terminals |= delta.workspace_terminals.is_some();
        match &delta.thread {
            Some(ThreadChange::Closed) => {
                self.thread_header = true;
                self.thread_order = true;
                self.rows.clear();
            }
            Some(ThreadChange::Page(patch)) => {
                self.thread_header |= patch.header.is_some();
                self.thread_order |= patch.order.is_some();
                self.rows
                    .extend(patch.rows.iter().map(|row| row.id.clone()));
            }
            None => {}
        }
        delta.apply(view);
    }
}

#[derive(Default)]
pub struct ReconnectTimer {
    generation: Option<u64>,
    deadline: Option<Instant>,
}

impl ReconnectTimer {
    pub fn observe(&mut self, view: &ConnectionView, now: Instant) {
        if view.state != "reconnecting" || view.offline || view.reconnect_in_seconds == 0 {
            self.deadline = None;
            return;
        }
        if self.generation != Some(view.retry_gen) {
            self.generation = Some(view.retry_gen);
            self.deadline = Some(now + Duration::from_secs(view.reconnect_in_seconds.into()));
        }
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.deadline
            .map(|deadline| deadline.saturating_duration_since(now))
    }

    pub fn take_due(&mut self, now: Instant) -> Option<Event> {
        self.deadline.filter(|deadline| now >= *deadline)?;
        self.deadline = None;
        self.generation
            .map(|retry_gen| Event::RetryTimer { retry_gen })
    }
}

pub fn prompt_events(text: String, steer: bool) -> [Event; 2] {
    [
        Event::SetDraft { text },
        if steer { Event::Steer } else { Event::Send },
    ]
}

/// Holds the Send button until the core consumes the draft or ends its upload.
pub struct PendingSend {
    revision: u32,
    toast_id: Option<u32>,
    uploading: bool,
}

impl PendingSend {
    pub fn new(composer: &ComposerView, toast: Option<&ToastView>) -> Self {
        Self {
            revision: composer.draft_revision,
            toast_id: toast.map(|toast| toast.id),
            uploading: false,
        }
    }

    pub fn finished(&mut self, composer: &ComposerView, toast: Option<&ToastView>) -> bool {
        let upload_stopped = self.uploading && !composer.sending;
        self.uploading |= composer.sending;
        upload_stopped
            || self.revision != composer.draft_revision
            || toast.is_some_and(|toast| self.toast_id != Some(toast.id) && toast.kind == "error")
    }
}

#[derive(Clone, Copy)]
pub enum Approval {
    Allow,
    AllowForSession,
    Decline,
}

impl Approval {
    pub fn respond(self, request: &RequestView) -> Option<Event> {
        let decision = match self {
            Self::Allow => "accept",
            Self::AllowForSession => "acceptForSession",
            Self::Decline => "decline",
        };
        (request.kind != "user_input").then(|| Event::Respond {
            request_id: request.id.clone(),
            decision: decision.into(),
        })
    }
}

/// Returns None while any required answer is blank. Values come from the
/// server's choices, in the order it supplied them, followed by custom text.
pub fn question_answers<'a>(
    fields: impl IntoIterator<Item = (&'a QuestionView, &'a [String], &'a str)>,
) -> Option<Vec<QuestionAnswer>> {
    let mut answers = Vec::new();
    for (question, selected, custom) in fields {
        let mut values: Vec<String> = question
            .options
            .iter()
            .filter(|option| selected.contains(&option.value))
            .take(if question.multi_select { usize::MAX } else { 1 })
            .map(|option| option.value.clone())
            .collect();
        let custom = custom.trim();
        if (question.allow_custom_answer || question.options.is_empty()) && !custom.is_empty() {
            if !question.multi_select {
                values.clear();
            }
            values.push(custom.to_owned());
        }
        if !values.is_empty() {
            answers.push(QuestionAnswer {
                question_id: question.id.clone(),
                values,
            });
        } else if question.required {
            return None;
        }
    }
    Some(answers)
}

fn inline_text(runs: &[MarkdownRun], source: &str) -> String {
    if runs.is_empty() {
        source.to_owned()
    } else {
        runs.iter().map(|run| run.text.as_str()).collect()
    }
}

/// Maps the core's Markdown blocks to selectable text, with line breaks for
/// block boundaries. User text and tool output are already plain text.
pub fn transcript_text(item: &ItemView) -> String {
    if item.kind == "todo" && !item.todos.is_empty() {
        return item
            .todos
            .iter()
            .map(|todo| {
                let mark = match todo.status.as_str() {
                    "completed" => "✓",
                    "in_progress" => "◐",
                    "failed" => "✗",
                    "skipped" => "−",
                    _ => "○",
                };
                format!("{mark}  {}", todo.text)
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if item.blocks.is_empty() {
        return match item.output.as_deref() {
            Some(output) if !item.text.is_empty() => format!("{}\n\n{output}", item.text),
            Some(output) => output.to_owned(),
            None => item.text.clone(),
        };
    }
    item.blocks
        .iter()
        .map(|block| {
            let text = inline_text(&block.runs, &block.text);
            match block.kind.as_str() {
                "list_item" if block.ordered => format!("{}. {text}", block.number),
                "list_item" => format!("• {text}"),
                "quote" => format!("│ {text}"),
                "rule" => "────────".into(),
                "table_row" => block
                    .cells
                    .iter()
                    .enumerate()
                    .map(|(index, source)| {
                        inline_text(
                            block.cell_runs.get(index).map_or(&[], Vec::as_slice),
                            source,
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("  │  "),
                _ => text,
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn proposed_edit(file: &DiffFileView) -> String {
    let mut text = match &file.old_path {
        Some(old) if old != &file.path => format!("{old} → {}", file.path),
        _ => file.path.clone(),
    };
    for hunk in &file.hunks {
        let _ = write!(text, "\n{}", hunk.header);
        for line in &hunk.lines {
            let prefix = match line.kind {
                DiffLineKind::Add => '+',
                DiffLineKind::Del => '-',
                _ => ' ',
            };
            let _ = write!(text, "\n{prefix}{}", line.text);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_core::view::{QuestionOptionView, ThreadPageView};

    #[test]
    fn interrupted_attachment_upload_unlocks_the_unchanged_draft() {
        let mut composer = ComposerView {
            draft: "see the screenshot".into(),
            draft_revision: 10,
            ..Default::default()
        };
        let mut send = PendingSend::new(&composer, None);
        assert!(!send.finished(&composer, None));
        composer.sending = true;
        assert!(!send.finished(&composer, None));
        composer.sending = false;
        assert!(send.finished(&composer, None));
        assert_eq!(composer.draft, "see the screenshot");
    }

    #[test]
    fn approvals_target_the_request_and_keep_the_core_decisions() {
        let mut request = RequestView {
            id: "patch-approval".into(),
            kind: "file-change".into(),
            ..Default::default()
        };
        for (approval, decision) in [
            (Approval::Allow, "accept"),
            (Approval::AllowForSession, "acceptForSession"),
            (Approval::Decline, "decline"),
        ] {
            assert_eq!(
                approval.respond(&request),
                Some(Event::Respond {
                    request_id: "patch-approval".into(),
                    decision: decision.into()
                })
            );
        }
        request.kind = "user_input".into();
        assert_eq!(Approval::Allow.respond(&request), None);
    }

    #[test]
    fn applies_ordered_stream_updates_before_rendering() {
        let mut visible = ViewModel::default();
        let mut next = ViewModel {
            thread: Some(ThreadPageView {
                id: "chat".into(),
                items: vec![std::sync::Arc::new(ItemView {
                    id: "reply".into(),
                    text: "he".into(),
                    streaming: true,
                    ..Default::default()
                })],
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut changes = Changes::default();
        changes.apply(&mut visible, ViewDelta::between(None, &next));
        let previous = next.clone();
        let thread = next.thread.as_mut().expect("fixture thread");
        std::sync::Arc::make_mut(&mut thread.items[0]).text = "hello".into();
        std::sync::Arc::make_mut(&mut thread.items[0]).streaming = false;
        thread.items.insert(
            0,
            std::sync::Arc::new(ItemView {
                id: "older".into(),
                text: "earlier history".into(),
                ..Default::default()
            }),
        );
        changes.apply(&mut visible, ViewDelta::between(Some(&previous), &next));
        assert_eq!(visible, next);
        assert!(changes.thread_order);
        assert_eq!(
            changes.rows,
            HashSet::from(["older".into(), "reply".into()])
        );
    }

    #[test]
    fn submits_the_latest_draft_before_send_or_steer() {
        for (steer, submit) in [(false, Event::Send), (true, Event::Steer)] {
            assert_eq!(
                prompt_events("first line\nlatest edit".into(), steer),
                [
                    Event::SetDraft {
                        text: "first line\nlatest edit".into()
                    },
                    submit
                ]
            );
        }
    }

    #[test]
    fn uses_typed_values_and_requires_an_answer_for_each_required_question() {
        let options = ["first", "second"].map(|value| QuestionOptionView {
            value: value.into(),
            ..Default::default()
        });
        let multi = QuestionView {
            id: "checks".into(),
            multi_select: true,
            options: options.to_vec(),
            required: true,
            ..Default::default()
        };
        let custom = QuestionView {
            id: "reason".into(),
            required: true,
            ..Default::default()
        };
        let selected = ["second".into(), "first".into(), "unknown".into()];
        assert!(
            question_answers([(&multi, selected.as_slice(), ""), (&custom, &[], " ")]).is_none()
        );
        assert_eq!(
            question_answers([
                (&multi, selected.as_slice(), "ignored"),
                (&custom, &[], " answer ")
            ]),
            Some(vec![
                QuestionAnswer {
                    question_id: "checks".into(),
                    values: vec!["first".into(), "second".into()]
                },
                QuestionAnswer {
                    question_id: "reason".into(),
                    values: vec!["answer".into()]
                },
            ])
        );
    }

    #[test]
    fn a_new_generation_replaces_an_old_timer_and_fires_once() {
        let now = Instant::now();
        let mut view = ConnectionView {
            state: "reconnecting".into(),
            reconnect_in_seconds: 1,
            retry_gen: 4,
            ..Default::default()
        };
        let mut timer = ReconnectTimer::default();
        timer.observe(&view, now);
        view.retry_gen = 5;
        view.reconnect_in_seconds = 3;
        timer.observe(&view, now);
        assert_eq!(timer.take_due(now + Duration::from_secs(1)), None);
        assert_eq!(
            timer.take_due(now + Duration::from_secs(3)),
            Some(Event::RetryTimer { retry_gen: 5 })
        );
        timer.observe(&view, now + Duration::from_secs(3));
        assert_eq!(timer.take_due(now + Duration::from_secs(6)), None);
        view.retry_gen = 6;
        timer.observe(&view, now);
        view.state = "connected".into();
        timer.observe(&view, now);
        assert_eq!(timer.take_due(now + Duration::from_secs(10)), None);
    }

    #[test]
    fn transcript_text_formats_todo_checklist() {
        let item = ItemView {
            kind: "todo".into(),
            todos: std::sync::Arc::new(vec![
                domovoi_core::view::TodoView {
                    text: "Read code".into(),
                    status: "completed".into(),
                },
                domovoi_core::view::TodoView {
                    text: "Add tests".into(),
                    status: "in_progress".into(),
                },
                domovoi_core::view::TodoView {
                    text: "Ship".into(),
                    status: "pending".into(),
                },
            ]),
            ..Default::default()
        };
        assert_eq!(
            transcript_text(&item),
            "✓  Read code\n◐  Add tests\n○  Ship"
        );
    }
}
