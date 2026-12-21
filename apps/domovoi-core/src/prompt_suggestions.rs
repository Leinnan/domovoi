//! Ephemeral prompt suggestions in the shared composer.
//!
//! The server owns prediction and freshness. Core additionally hides a hint as
//! soon as the draft is no longer empty, remembers dismissals for this app
//! session, and only accepts a suggestion while it still belongs to the open
//! thread's latest completed run.

use crate::model::Model;
use crate::rpc::Route;
use crate::update;
use crate::update::Cmd;
use crux_core::Command;
use domovoi_model::typed::{MessageRole, PromptSuggestion, Run, RunStatus};

/// Whether the server predicts prompts at all; an older one has no such
/// setting, so it is not offered there.
pub fn supported(model: &Model) -> bool {
    model
        .environment
        .as_ref()
        .is_some_and(|env| env.capabilities.prompt_suggestions == Some(true))
}

pub fn enabled(model: &Model) -> bool {
    model
        .settings
        .as_ref()
        .and_then(|settings| settings.prompt_suggestions_enabled)
        == Some(true)
}

/// Keep exactly the open thread's suggestion stream when the setting allows
/// it. Called when the config changes, a thread opens, and a connection
/// resumes; it is idempotent.
pub fn ensure(model: &mut Model) -> Cmd {
    let desired = (enabled(model) && model.route == "thread")
        .then(|| model.selected_thread.clone())
        .flatten();
    let previous = model.composer.prompt_suggestion_thread.clone();
    if previous == desired
        && match desired.as_ref() {
            Some(thread) => model
                .rpc
                .has(&Route::PromptSuggestion(thread.as_str().into())),
            None => true,
        }
    {
        return Command::done();
    }

    let mut commands = Vec::new();
    if let Some(previous) = previous {
        commands.push(update::unsubscribe(
            model,
            &Route::PromptSuggestion(previous.as_str().into()),
        ));
    }
    model.composer.prompt_suggestion_thread = desired.clone();
    model.composer.prompt_suggestion = None;
    if let Some(thread) = desired {
        commands.push(update::call(
            model,
            crate::requests::orchestration_subscribe_prompt_suggestion(&thread.as_str().into()),
            Route::PromptSuggestion(thread.into()),
        ));
    }
    Command::all(commands)
}

pub fn receive(model: &mut Model, thread: &str, suggestion: Option<PromptSuggestion>) {
    if model.selected_thread.as_deref() == Some(thread)
        && model.composer.prompt_suggestion_thread.as_deref() == Some(thread)
    {
        model.composer.prompt_suggestion = suggestion;
    }
}

pub fn offered(model: &Model) -> Option<PromptSuggestion> {
    if !enabled(model) || model.route != "thread" {
        return None;
    }
    let thread_id = model.selected_thread.as_deref()?;
    let suggestion = model.composer.prompt_suggestion.as_ref()?;
    if model
        .composer
        .prompt_suggestion_dismissed
        .contains(suggestion.run_id.as_str())
    {
        return None;
    }
    let thread = model.held_thread(thread_id)?;
    let run = latest_executed_run(thread.runs.iter())?;
    if run.id != suggestion.run_id || run.status != RunStatus::Completed {
        return None;
    }
    let mut messages: Vec<_> = thread.messages.iter().collect();
    messages.sort_by(|a, b| {
        a.created_at
            .as_str()
            .cmp(b.created_at.as_str())
            .then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
    if messages
        .iter()
        .any(|message| message.role == MessageRole::Assistant && message.streaming)
    {
        return None;
    }
    let latest_user = messages
        .into_iter()
        .rev()
        .find(|message| message.role == MessageRole::User)?;
    (latest_user.run_id.as_ref() == Some(&run.id)).then(|| suggestion.clone())
}

fn latest_executed_run<'a>(runs: impl IntoIterator<Item = &'a Run>) -> Option<&'a Run> {
    let mut latest = None;
    for run in runs {
        if run.status == RunStatus::Queued {
            continue;
        }
        if run.status == RunStatus::Cancelled && run.started_at.is_none() {
            continue;
        }
        if latest.is_none_or(|current| ran_after(run, current)) {
            latest = Some(run);
        }
    }
    latest
}

fn ran_after(run: &Run, other: &Run) -> bool {
    let ended_at = |run: &Run| {
        run.completed_at
            .as_ref()
            .map(|at| crate::app::millis_from_iso(at.as_str()))
    };
    match (ended_at(run), ended_at(other)) {
        (None, None) => run.ordinal > other.ordinal,
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(run_end), Some(other_end)) => {
            run_end > other_end || (run_end == other_end && run.ordinal > other.ordinal)
        }
    }
}

pub fn visible(model: &Model) -> Option<String> {
    if !model.draft().is_empty()
        || model.composer.sending
        || model.composer.pending_send.is_some()
        || !model.composer.attachments.is_empty()
        || model.composer.mention.is_some()
        || model.composer.issue_picker.is_some()
    {
        return None;
    }
    offered(model).map(|suggestion| suggestion.text)
}

pub fn accept(model: &mut Model) -> Cmd {
    let Some(suggestion) = visible(model).and_then(|_| offered(model)) else {
        return Command::done();
    };
    model
        .composer
        .drafts
        .insert(model.draft_key(), suggestion.text);
    model.drafts_dirty = true;
    model.composer.draft_revision = model.composer.draft_revision.wrapping_add(1);
    model.composer.recall = None;
    model
        .composer
        .prompt_suggestion_dismissed
        .insert(suggestion.run_id.to_string());
    model.composer.prompt_suggestion = None;
    update::redraw()
}

pub fn dismiss(model: &mut Model) -> Cmd {
    let Some(suggestion) = offered(model) else {
        return Command::done();
    };
    model
        .composer
        .prompt_suggestion_dismissed
        .insert(suggestion.run_id.to_string());
    model.composer.prompt_suggestion = None;
    update::redraw()
}

/// A sent message supersedes the old hint immediately, before the server's
/// next frame arrives. Keeping the old cache is harmless because its run no
/// longer matches; clearing it avoids briefly showing it on a later failed
/// attempt in the same composer.
pub fn supersede(model: &mut Model) {
    if let Some(suggestion) = model.composer.prompt_suggestion.take() {
        model
            .composer
            .prompt_suggestion_dismissed
            .insert(suggestion.run_id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Connection, Mention};
    use domovoi_model::typed::{
        AppThread, ConversationMessage, ServerSettings, StoredRecord, Thread,
    };
    use serde_json::json;
    use std::sync::Arc;

    const AT: &str = "2026-11-16T00:00:00.000Z";

    fn hint(run_id: &str, text: &str) -> Option<PromptSuggestion> {
        Some(PromptSuggestion {
            run_id: run_id.into(),
            text: text.into(),
        })
    }

    fn run_record(
        thread_id: &str,
        id: &str,
        status: &str,
        ordinal: u64,
        completed_at: Option<&str>,
    ) -> Run {
        let mut record = json!({
            "id": id,
            "threadId": thread_id,
            "ordinal": ordinal,
            "providerInstanceId": "codex",
            "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" },
            "userMessageId": format!("message-of-{id}"),
            "status": status,
            "requestedAt": AT,
        });
        if let Some(completed_at) = completed_at {
            record["completedAt"] = json!(completed_at);
        }
        serde_json::from_value(record).expect("a run")
    }

    fn message_record(
        thread_id: &str,
        id: &str,
        role: MessageRole,
        run_id: Option<&str>,
        text: &str,
        created_at: &str,
    ) -> ConversationMessage {
        let mut record = json!({
            "createdBy": if role == MessageRole::User { "user" } else { "agent" },
            "creationSource": if role == MessageRole::User { "web" } else { "provider" },
            "id": id,
            "threadId": thread_id,
            "role": role,
            "text": text,
            "attachments": [],
            "streaming": false,
            "createdAt": created_at,
            "updatedAt": created_at,
        });
        if let Some(run_id) = run_id {
            record["runId"] = json!(run_id);
        }
        serde_json::from_value(record).expect("a message")
    }

    fn thread_with(thread_id: &str, runs: Vec<Run>, messages: Vec<ConversationMessage>) -> Thread {
        let record: AppThread = serde_json::from_value(json!({
            "createdBy": "user",
            "creationSource": "web",
            "id": thread_id,
            "projectId": "project",
            "title": "Thread",
            "providerInstanceId": "codex",
            "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" },
            "runtimeMode": "approval-required",
            "interactionMode": "default",
            "lineage": {
                "parentThreadId": null,
                "relationshipToParent": null,
                "rootThreadId": thread_id,
            },
            "createdAt": AT,
            "updatedAt": AT,
        }))
        .expect("a thread");
        let records = runs
            .into_iter()
            .map(|run| StoredRecord::Run(Arc::new(run)))
            .chain(
                messages
                    .into_iter()
                    .map(|message| StoredRecord::Message(Arc::new(message))),
            );
        Thread::from_records(record, records)
    }

    fn model_with(runs: Vec<Run>, messages: Vec<ConversationMessage>) -> Model {
        let mut model = Model::default();
        model.connection = Connection::Connected;
        model.route = "thread".into();
        model.selected_thread = Some("t".into());
        model.thread = Some(thread_with("t", runs, messages));
        model.settings = Some(ServerSettings {
            prompt_suggestions_enabled: Some(true),
            ..Default::default()
        });
        model.composer.prompt_suggestion_thread = Some("t".into());
        model
    }

    fn ready_model() -> Model {
        let mut model = model_with(
            vec![
                run_record("t", "r1", "completed", 1, Some("2026-11-16T00:00:01.000Z")),
                run_record("t", "r2", "completed", 2, Some("2026-11-16T00:00:03.000Z")),
            ],
            vec![
                message_record(
                    "t",
                    "m1",
                    MessageRole::User,
                    Some("r1"),
                    "First",
                    "2026-11-16T00:00:00.500Z",
                ),
                message_record(
                    "t",
                    "m2",
                    MessageRole::User,
                    Some("r2"),
                    "Second",
                    "2026-11-16T00:00:02.000Z",
                ),
                message_record(
                    "t",
                    "m3",
                    MessageRole::Assistant,
                    Some("r2"),
                    "Done",
                    "2026-11-16T00:00:02.500Z",
                ),
            ],
        );
        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r2".into(),
            text: "Run the checks".into(),
        });
        model
    }

    #[test]
    fn a_suggestion_must_match_the_latest_executed_run_and_user_message() {
        let mut model = ready_model();
        assert_eq!(
            offered(&model).map(|suggestion| suggestion.run_id.to_string()),
            Some("r2".into())
        );
        assert_eq!(visible(&model).as_deref(), Some("Run the checks"));

        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Stale".into(),
        });
        assert!(offered(&model).is_none());

        let newer_unrun_user = model_with(
            vec![
                run_record("t", "r2", "completed", 2, Some("2026-11-16T00:00:03.000Z")),
                run_record("t", "r3", "queued", 3, None),
            ],
            vec![
                message_record(
                    "t",
                    "m2",
                    MessageRole::User,
                    Some("r2"),
                    "Second",
                    "2026-11-16T00:00:02.000Z",
                ),
                message_record(
                    "t",
                    "m4",
                    MessageRole::User,
                    Some("r3"),
                    "Third",
                    "2026-11-16T00:00:04.000Z",
                ),
            ],
        );
        let mut newer_unrun_user = newer_unrun_user;
        newer_unrun_user.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r2".into(),
            text: "Run the checks".into(),
        });
        assert!(offered(&newer_unrun_user).is_none());

        let mut with_streaming = ready_model();
        let thread = with_streaming.thread.as_mut().expect("thread");
        let record = thread_with(
            "t",
            thread.runs.iter().cloned().collect(),
            thread
                .messages
                .iter()
                .cloned()
                .map(|mut message| {
                    if message.id.as_str() == "m3" {
                        message.streaming = true;
                    }
                    message
                })
                .collect(),
        );
        with_streaming.thread = Some(record);
        assert!(offered(&with_streaming).is_none());
    }

    #[test]
    fn dismissal_is_per_run_and_survives_a_temporary_removal() {
        let mut model = ready_model();
        let _ = dismiss(&mut model);
        assert!(offered(&model).is_none());
        assert!(visible(&model).is_none());
        assert!(model.composer.prompt_suggestion_dismissed.contains("r2"));

        receive(&mut model, "t", hint("r2", "Run the checks"));
        assert!(offered(&model).is_none());

        let mut newer = ready_model();
        newer.thread = Some(thread_with(
            "t",
            vec![
                run_record("t", "r2", "completed", 2, Some("2026-11-16T00:00:03.000Z")),
                run_record("t", "r3", "completed", 3, Some("2026-11-16T00:00:05.000Z")),
            ],
            vec![
                message_record(
                    "t",
                    "m2",
                    MessageRole::User,
                    Some("r2"),
                    "Second",
                    "2026-11-16T00:00:02.000Z",
                ),
                message_record(
                    "t",
                    "m4",
                    MessageRole::User,
                    Some("r3"),
                    "Third",
                    "2026-11-16T00:00:04.000Z",
                ),
            ],
        ));
        newer.composer.prompt_suggestion_dismissed =
            model.composer.prompt_suggestion_dismissed.clone();
        newer.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r3".into(),
            text: "Run the new checks".into(),
        });
        assert_eq!(
            offered(&newer).map(|suggestion| suggestion.text),
            Some("Run the new checks".into())
        );
    }

    #[test]
    fn suggestions_are_hidden_when_the_composer_is_busy_or_has_another_prompt() {
        let mut model = ready_model();
        assert!(visible(&model).is_some());

        model
            .composer
            .drafts
            .insert(model.draft_key(), "typing".into());
        assert!(visible(&model).is_none());
        model.composer.drafts.clear();

        model.composer.sending = true;
        assert!(visible(&model).is_none());
        model.composer.sending = false;

        model.composer.pending_send = Some("waiting".into());
        assert!(visible(&model).is_none());
        model.composer.pending_send = None;

        model
            .composer
            .attachments
            .push(crate::model::Attachment::default());
        assert!(visible(&model).is_none());
        model.composer.attachments.clear();

        model.composer.mention = Some(Mention::default());
        assert!(visible(&model).is_none());
        model.composer.mention = None;

        model.composer.issue_picker = Some(crate::issues::Picker::default());
        assert!(visible(&model).is_none());
        model.composer.issue_picker = None;

        assert!(visible(&model).is_some());
        model.route = "settings".into();
        assert!(visible(&model).is_none());
    }

    #[test]
    fn accepting_inserts_the_suggestion_once_and_marks_the_draft_dirty() {
        let mut model = ready_model();
        let revision = model.composer.draft_revision;
        let _ = accept(&mut model);

        assert_eq!(model.draft(), "Run the checks");
        assert_eq!(model.composer.draft_revision, revision + 1);
        assert!(model.drafts_dirty);
        assert!(model.composer.prompt_suggestion_dismissed.contains("r2"));
        assert!(model.composer.prompt_suggestion.is_none());
        assert!(visible(&model).is_none());

        let mut blocked = ready_model();
        blocked.composer.sending = true;
        let revision = blocked.composer.draft_revision;
        let _ = accept(&mut blocked);
        assert!(blocked.draft().is_empty());
        assert_eq!(blocked.composer.draft_revision, revision);
        assert!(!blocked.drafts_dirty);
        assert!(blocked.composer.prompt_suggestion.is_some());
        assert!(blocked.composer.prompt_suggestion_dismissed.is_empty());

        let mut stale = ready_model();
        stale.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Stale".into(),
        });
        let _ = accept(&mut stale);
        assert!(stale.draft().is_empty());
        assert!(!stale.drafts_dirty);
    }

    #[test]
    fn ensure_keeps_only_the_open_enabled_threads_subscription() {
        let mut model = Model::default();
        model.connection = Connection::Connected;
        model.route = "thread".into();
        model.selected_thread = Some("t1".into());
        model.settings = Some(ServerSettings {
            prompt_suggestions_enabled: Some(true),
            ..Default::default()
        });

        let _ = ensure(&mut model);
        assert_eq!(
            model.composer.prompt_suggestion_thread.as_deref(),
            Some("t1")
        );
        assert!(model.rpc.has(&Route::PromptSuggestion("t1".into())));

        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Keep me".into(),
        });
        let _ = ensure(&mut model);
        assert_eq!(model.rpc.routes().len(), 1);
        assert!(model.composer.prompt_suggestion.is_some());

        model
            .settings
            .as_mut()
            .expect("settings")
            .prompt_suggestions_enabled = Some(false);
        let _ = ensure(&mut model);
        assert!(model.composer.prompt_suggestion_thread.is_none());
        assert!(model.composer.prompt_suggestion.is_none());
        assert!(!model.rpc.has(&Route::PromptSuggestion("t1".into())));

        model
            .settings
            .as_mut()
            .expect("settings")
            .prompt_suggestions_enabled = Some(true);
        let _ = ensure(&mut model);
        assert!(model.rpc.has(&Route::PromptSuggestion("t1".into())));

        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Clear on switch".into(),
        });
        model.selected_thread = Some("t2".into());
        let _ = ensure(&mut model);
        assert!(!model.rpc.has(&Route::PromptSuggestion("t1".into())));
        assert!(model.rpc.has(&Route::PromptSuggestion("t2".into())));
        assert!(model.composer.prompt_suggestion.is_none());

        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r2".into(),
            text: "Clear on leave".into(),
        });
        model.route = "settings".into();
        let _ = ensure(&mut model);
        assert!(model.composer.prompt_suggestion_thread.is_none());
        assert!(model.composer.prompt_suggestion.is_none());
        assert!(!model.rpc.has(&Route::PromptSuggestion("t2".into())));
    }

    #[test]
    fn only_the_subscribed_open_thread_can_replace_the_hint() {
        let mut model = Model::default();
        model.selected_thread = Some("t".into());
        model.composer.prompt_suggestion_thread = Some("t".into());

        receive(&mut model, "t", hint("r1", "Run the checks"));
        assert_eq!(
            model
                .composer
                .prompt_suggestion
                .as_ref()
                .map(|value| value.text.as_str()),
            Some("Run the checks")
        );

        receive(&mut model, "other", None);
        assert!(model.composer.prompt_suggestion.is_some());
        receive(&mut model, "other", hint("r9", "Wrong thread"));
        assert_eq!(
            model
                .composer
                .prompt_suggestion
                .as_ref()
                .map(|value| value.text.as_str()),
            Some("Run the checks")
        );
        receive(&mut model, "t", None);
        assert!(model.composer.prompt_suggestion.is_none());
    }

    #[test]
    fn a_sent_message_supersedes_the_old_run_permanently_for_this_session() {
        let mut model = Model::default();
        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Run the checks".into(),
        });

        supersede(&mut model);
        model.composer.prompt_suggestion = Some(PromptSuggestion {
            run_id: "r1".into(),
            text: "Run the checks".into(),
        });

        assert!(model.composer.prompt_suggestion_dismissed.contains("r1"));
    }
}
