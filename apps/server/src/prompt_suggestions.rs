//! Ephemeral, provider-generated follow-up prompts.
//!
//! Predictions are deliberately outside the orchestration event log. A
//! suggestion belongs to one completed run, is generated only for an enabled
//! thread with a subscriber, and is discarded as soon as newer input or a
//! setting change makes it stale.

use crate::orchestration::failure::Failure;
use crate::state::SharedState;
use crate::store::StoredEvent;
use domovoi_model::ProviderDriver;
use domovoi_model::typed::{
    AppThread, ConversationMessage, EventBody, MessageRole, ModelBackendRef, ModelServiceRef,
    PromptSuggestion, ProviderThread, RecordRef, Run, RunStatus, TextGenerationModelSelection,
};
use futures::stream::BoxStream;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

const MAX_TEXT_CHARS: usize = 2_000;
const MAX_CONTEXT_MESSAGES: usize = 10;
const MAX_MESSAGE_CHARS: usize = 2_000;
const MAX_CACHED_THREADS: usize = 256;
const OPERATION: &str = "promptSuggestion";
const PREDICTION_TIMEOUT: Duration = Duration::from_secs(45);

pub struct Service {
    inner: Mutex<Inner>,
    updates: broadcast::Sender<Update>,
}

#[derive(Default)]
struct Inner {
    slots: HashMap<String, Slot>,
    next_generation: u64,
    clock: u64,
}

#[derive(Default)]
struct Slot {
    subscribers: usize,
    touched: u64,
    value: Option<PromptSuggestion>,
    generation: Option<Generation>,
    /// Not asked about again until the thread is opened anew.
    failed_run: Option<String>,
    /// The provider answered that it has nothing to suggest: not asked about
    /// again at all, since each question may be charged for.
    empty_run: Option<String>,
}

/// How a prediction ended.
enum Outcome {
    Suggested(PromptSuggestion),
    Nothing,
    Failed,
}

struct Generation {
    id: u64,
    run_id: String,
    cancel: CancellationToken,
}

#[derive(Clone)]
struct Update {
    thread_id: String,
    value: Option<PromptSuggestion>,
}

struct Candidate {
    run_id: String,
    request: String,
    selection: TextGenerationModelSelection,
    backend: ModelBackendRef,
    /// The model service the run was on, which the prediction is billed to too.
    service: Option<ModelServiceRef>,
    /// Whether a person is behind the run (`Run::attended`): a subscription
    /// the settings keep for attended work pays for no other prediction.
    attended: bool,
}

struct Lease {
    service: Arc<Service>,
    thread_id: String,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.service.release(&self.thread_id);
    }
}

impl Service {
    pub fn new() -> Arc<Self> {
        let (updates, _) = broadcast::channel(512);
        Arc::new(Self {
            inner: Mutex::new(Inner::default()),
            updates,
        })
    }

    /// A stream's first value is the current cache (or `null`). Store events
    /// reconcile freshness, while prediction completions arrive over the
    /// service's private update channel.
    pub fn subscribe(
        self: &Arc<Self>,
        state: SharedState,
        thread_id: String,
    ) -> BoxStream<'static, Result<Option<PromptSuggestion>, Failure>> {
        if state.store.app_thread(&thread_id).ok().flatten().is_none() {
            return Box::pin(async_stream::stream! {
                yield Err(Failure::PromptSuggestion {
                    thread_id,
                    message: "No such thread.".into(),
                });
            });
        }

        let mut updates = self.updates.subscribe();
        let mut live = state.store.subscribe();
        let service = self.clone();
        let lease = Lease {
            service: self.clone(),
            thread_id: thread_id.clone(),
        };
        self.join(&thread_id);

        Box::pin(async_stream::stream! {
            let _lease = lease;
            let enabled = state
                .settings
                .read()
                .await
                .prompt_suggestions_enabled
                .unwrap_or(false);
            Arc::clone(&service).sync(enabled, state.clone(), thread_id.clone());
            let initial = service.current(&thread_id);
            let mut last = initial.clone();
            yield Ok(initial);
            loop {
                tokio::select! {
                    update = updates.recv() => match update {
                        Ok(update) if update.thread_id == thread_id => {
                            if update.value != last {
                                last = update.value.clone();
                                yield Ok(update.value);
                            }
                        }
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let value = service.current(&thread_id);
                            if value != last {
                                last = value.clone();
                                yield Ok(value);
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    event = live.recv() => match event {
                        Ok(event) if event.aggregate_id == thread_id && may_change_the_candidate(&event) => {
                            let enabled = state.settings.read().await.prompt_suggestions_enabled.unwrap_or(false);
                            Arc::clone(&service).sync(enabled, state.clone(), thread_id.clone());
                        }
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let enabled = state.settings.read().await.prompt_suggestions_enabled.unwrap_or(false);
                            Arc::clone(&service).sync(enabled, state.clone(), thread_id.clone());
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                }
            }
        })
    }

    /// Turning the setting off clears current hints immediately. Turning it on
    /// starts nothing: an eligible visible thread may request a prediction.
    pub fn setting_changed(&self, enabled: bool) {
        if enabled {
            return;
        }
        let cleared = {
            let mut inner = self.lock();
            let mut cleared = Vec::new();
            for (thread_id, slot) in &mut inner.slots {
                if let Some(generation) = slot.generation.take() {
                    generation.cancel.cancel();
                }
                let had_value = slot.value.take().is_some();
                if had_value || slot.subscribers > 0 {
                    cleared.push(Update {
                        thread_id: thread_id.clone(),
                        value: None,
                    });
                }
            }
            cleared
        };
        for update in cleared {
            let _ = self.updates.send(update);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn join(&self, thread_id: &str) {
        let mut inner = self.lock();
        inner.clock = inner.clock.wrapping_add(1);
        let clock = inner.clock;
        let slot = inner.slots.entry(thread_id.to_owned()).or_default();
        if slot.subscribers == 0 {
            slot.failed_run = None;
        }
        slot.subscribers += 1;
        slot.touched = clock;
        trim_cache(&mut inner);
    }

    fn release(&self, thread_id: &str) {
        let mut inner = self.lock();
        let Some(slot) = inner.slots.get_mut(thread_id) else {
            return;
        };
        slot.subscribers = slot.subscribers.saturating_sub(1);
        if slot.subscribers == 0
            && let Some(generation) = slot.generation.take()
        {
            generation.cancel.cancel();
        }
    }

    fn current(&self, thread_id: &str) -> Option<PromptSuggestion> {
        self.lock()
            .slots
            .get(thread_id)
            .and_then(|slot| slot.value.clone())
    }

    fn publish(&self, thread_id: &str, value: Option<PromptSuggestion>) {
        let _ = self.updates.send(Update {
            thread_id: thread_id.to_owned(),
            value,
        });
    }

    /// Recompute the one piece of state that matters: which run an active
    /// hint or prediction belongs to. This is called for each store event of a
    /// watched thread, so newer input cancels a prediction before it can land.
    fn sync(self: Arc<Self>, enabled: bool, state: SharedState, thread_id: String) {
        let eligible = enabled.then(|| candidate(&state, &thread_id)).flatten();
        let candidate_run = eligible.as_ref().map(|candidate| candidate.run_id.clone());
        let mut changed = None;
        let mut start = None;

        {
            let mut inner = self.lock();
            inner.clock = inner.clock.wrapping_add(1);
            let clock = inner.clock;
            inner.next_generation = inner.next_generation.wrapping_add(1);
            let next_generation = inner.next_generation;
            let slot = inner.slots.entry(thread_id.clone()).or_default();
            slot.touched = clock;

            let reconciled = reconcile(slot, candidate_run.as_deref());
            if let Some(generation) = reconciled.cancel {
                generation.cancel.cancel();
            }
            if reconciled.clear_value {
                changed = Some(None);
            }

            if reconciled.start
                && let Some(candidate) = eligible
            {
                let id = next_generation;
                let cancel = CancellationToken::new();
                slot.generation = Some(Generation {
                    id,
                    run_id: candidate.run_id.clone(),
                    cancel: cancel.clone(),
                });
                start = Some((candidate, id, cancel));
            }
            trim_cache(&mut inner);
        }

        if let Some(value) = changed {
            self.publish(&thread_id, value);
        }
        if let Some((asked, id, cancel)) = start {
            tokio::spawn(async move {
                let run_id = asked.run_id.clone();
                let predicted = tokio::select! {
                    _ = cancel.cancelled() => return,
                    answer = tokio::time::timeout(PREDICTION_TIMEOUT, generate(asked)) => answer,
                };
                let still_current = state
                    .settings
                    .read()
                    .await
                    .prompt_suggestions_enabled
                    .unwrap_or(false)
                    && candidate(&state, &thread_id)
                        .is_some_and(|candidate| candidate.run_id == run_id);
                let outcome = match predicted {
                    _ if !still_current => Outcome::Failed,
                    Ok(Ok(Some(text))) => Outcome::Suggested(PromptSuggestion {
                        run_id: run_id.as_str().into(),
                        text,
                    }),
                    Ok(Ok(None)) => Outcome::Nothing,
                    Ok(Err(error)) => {
                        tracing::info!(%thread_id, "next prompt not predicted: {}", error.detail);
                        Outcome::Failed
                    }
                    Err(_) => {
                        tracing::info!(%thread_id, "next prompt not predicted in time");
                        Outcome::Failed
                    }
                };
                self.finish(&thread_id, id, outcome);
            });
        }
    }

    fn finish(&self, thread_id: &str, generation_id: u64, outcome: Outcome) {
        let mut publish = None;
        {
            let mut inner = self.lock();
            let Some(slot) = inner.slots.get_mut(thread_id) else {
                return;
            };
            let Some(generation) = slot
                .generation
                .as_ref()
                .filter(|generation| generation.id == generation_id)
            else {
                return;
            };
            let run_id = generation.run_id.clone();
            slot.generation = None;
            match outcome {
                Outcome::Suggested(value) => {
                    slot.failed_run = None;
                    if slot.value.as_ref() != Some(&value) {
                        slot.value = Some(value.clone());
                        publish = Some(value);
                    }
                }
                Outcome::Nothing => slot.empty_run = Some(run_id),
                Outcome::Failed => slot.failed_run = Some(run_id),
            }
        }
        if let Some(value) = publish {
            self.publish(thread_id, Some(value));
        }
    }
}

struct Reconcile {
    cancel: Option<Generation>,
    clear_value: bool,
    start: bool,
}

/// Decides what one store update means for a slot: stale predictions and
/// hints are dropped, a failed run stays suppressed, and a newly eligible run
/// gets a fresh prediction. A missing candidate is treated as transient so a
/// store catch-up cannot retry the same failed run.
fn reconcile(slot: &mut Slot, candidate_run: Option<&str>) -> Reconcile {
    if let Some(run_id) = candidate_run {
        for settled in [&mut slot.failed_run, &mut slot.empty_run] {
            if settled.as_deref().is_some_and(|settled| settled != run_id) {
                *settled = None;
            }
        }
    }

    let cancel = if slot
        .generation
        .as_ref()
        .is_some_and(|generation| candidate_run != Some(generation.run_id.as_str()))
    {
        slot.generation.take()
    } else {
        None
    };

    let clear_value = slot
        .value
        .as_ref()
        .is_some_and(|value| candidate_run != Some(value.run_id.as_str()));
    if clear_value {
        slot.value = None;
    }

    let start = candidate_run.is_some()
        && slot.value.is_none()
        && slot.generation.is_none()
        && slot.failed_run.is_none()
        && slot.empty_run.is_none();
    Reconcile {
        cancel,
        clear_value,
        start,
    }
}

fn trim_cache(inner: &mut Inner) {
    while inner.slots.len() > MAX_CACHED_THREADS {
        let Some(oldest) = inner
            .slots
            .iter()
            .filter(|(_, slot)| slot.subscribers == 0 && slot.generation.is_none())
            .min_by_key(|(_, slot)| slot.touched)
            .map(|(thread_id, _)| thread_id.clone())
        else {
            break;
        };
        inner.slots.remove(&oldest);
    }
}

/// Whether an event of a watched thread can change which run is eligible.
/// Most are the parts of a running turn and text still being written; reading
/// the thread's records again for each of those would cost a long thread dearly.
fn may_change_the_candidate(event: &StoredEvent) -> bool {
    let Some(event) = event.thread_event.as_ref() else {
        return true;
    };
    match &event.body {
        EventBody::MessageUpdated(message) => !message.streaming,
        // Without a record of a collection it is the thread's own (deleted).
        body => matches!(body.record(), None | Some(RecordRef::Run(_))),
    }
}

/// The one eligible run is the last run that actually executed, completed
/// successfully, and reached by the thread's latest user message. Queued runs
/// and cancellations before start do not mask the last completed run; any
/// unfinished or newer user work does.
fn candidate(state: &SharedState, thread_id: &str) -> Option<Candidate> {
    let thread = state.store.app_thread(thread_id).ok().flatten()?;
    if thread.deleted_at.is_some() {
        return None;
    }
    let runs = state.store.records::<Run>(thread_id).ok()?;
    // Before the messages are read, which is most of the work.
    if latest_executed_run(runs.iter().map(Arc::as_ref))?.status != RunStatus::Completed {
        return None;
    }
    let messages = state.store.records::<ConversationMessage>(thread_id).ok()?;
    let has_claude_history = state
        .store
        .records::<ProviderThread>(thread_id)
        .map(|threads| {
            threads
                .iter()
                .any(|provider| provider.driver.as_str() == ProviderDriver::ClaudeAgent.as_str())
        })
        .unwrap_or(false);
    candidate_from_records(
        &thread,
        runs.iter().map(Arc::as_ref),
        messages.iter().map(Arc::as_ref),
        has_claude_history,
    )
}

fn candidate_from_records<'a>(
    thread: &AppThread,
    runs: impl IntoIterator<Item = &'a Run>,
    messages: impl IntoIterator<Item = &'a ConversationMessage>,
    has_claude_history: bool,
) -> Option<Candidate> {
    if thread.deleted_at.is_some() {
        return None;
    }
    let run = latest_executed_run(runs)?;
    if run.status != RunStatus::Completed {
        return None;
    }
    let mut ordered: Vec<&ConversationMessage> = messages.into_iter().collect();
    ordered.sort_by(|a, b| {
        a.created_at
            .as_str()
            .cmp(b.created_at.as_str())
            .then_with(|| a.id.as_str().cmp(b.id.as_str()))
    });
    if ordered
        .iter()
        .any(|message| message.role == MessageRole::Assistant && message.streaming)
    {
        return None;
    }
    let latest_user = ordered
        .iter()
        .rev()
        .find(|message| message.role == MessageRole::User)?;
    if latest_user.run_id.as_ref() != Some(&run.id) {
        return None;
    }
    let driver =
        crate::orchestration::commands::driver_for_instance(run.provider_instance_id.as_str());
    if !matches!(
        ProviderDriver::parse(&driver),
        Some(ProviderDriver::Codex | ProviderDriver::ClaudeAgent)
    ) {
        return None;
    }
    let backend = binding_for_run(thread, run, has_claude_history);
    let context = ordered
        .iter()
        .filter(|message| matches!(message.role, MessageRole::User | MessageRole::Assistant))
        .filter(|message| !message.text.trim().is_empty())
        .rev()
        .take(MAX_CONTEXT_MESSAGES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|message| {
            format!(
                "{}: {}",
                if message.role == MessageRole::User {
                    "USER"
                } else {
                    "ASSISTANT"
                },
                tail(&message.text, MAX_MESSAGE_CHARS)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let request = format!(
        "Predict the single most useful next message the user is likely to send after this conversation. Write it as a short prompt they could send unchanged. Do not answer the conversation, add commentary, or use tools. Return an empty string when there is no useful prediction.\n\n{context}"
    );
    Some(Candidate {
        run_id: run.id.to_string(),
        request,
        selection: TextGenerationModelSelection {
            instance_id: Some(run.provider_instance_id.as_str().into()),
            model: Some(run.model_selection.model.clone()),
            // Not the run's own: a guess at one line is not worth the turn's
            // reasoning effort, nor its price and its wait.
            options: None,
        },
        backend,
        service: run
            .model_selection
            .model_service
            .clone()
            .filter(|service| !service.is_native()),
        attended: run.attended == Some(true),
    })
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
            .map(|at| crate::time_fmt::millis_from_iso(at.as_str()))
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

fn binding_for_run(thread: &AppThread, run: &Run, has_claude_history: bool) -> ModelBackendRef {
    match run.model_selection.model_service.as_ref() {
        Some(service) if service.is_native() => crate::model_services::claude::anthropic_binding(),
        Some(service) => {
            crate::model_services::claude::service_binding(&service.id, service.revision)
        }
        None => crate::model_services::claude::binding_for_thread(
            thread.id.as_str(),
            thread.model_backend.as_ref(),
            has_claude_history,
        ),
    }
}

/// The predicted prompt, or `None` when the provider has nothing to suggest.
async fn generate(
    asked: Candidate,
) -> Result<Option<String>, crate::text_gen::TextGenerationError> {
    #[derive(serde::Deserialize)]
    struct Answer {
        suggestion: String,
    }
    let prompt = crate::text_gen::Prompt::<Answer>::new(
        asked.request,
        crate::text_gen::object(&[("suggestion", crate::text_gen::string())]),
    );
    let answer = crate::text_gen::generate_on(
        crate::text_gen::Request {
            operation: OPERATION,
            cwd: None,
            prompt,
            model: asked.selection,
            model_backend: asked.backend,
            investigate: false,
            attended: asked.attended,
            plan_allowed: false,
        },
        asked.service,
    )
    .await?;
    Ok(clean(&answer.suggestion))
}

fn clean(text: &str) -> Option<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_TEXT_CHARS {
        return None;
    }
    Some(trimmed.to_owned())
}

fn tail(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    text.chars().skip(count - max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_records::{message, run, thread, with};
    use serde_json::{Value, json};

    fn thread_record(id: &str, fields: Value) -> AppThread {
        serde_json::from_value(with(thread(id, "project"), fields)).expect("a thread")
    }

    fn run_record(thread_id: &str, id: &str, status: &str, fields: Value) -> Run {
        serde_json::from_value(with(run(thread_id, id, status), fields)).expect("a run")
    }

    fn message_record(
        thread_id: &str,
        id: &str,
        role: &str,
        text: &str,
        streaming: bool,
        fields: Value,
    ) -> ConversationMessage {
        serde_json::from_value(with(message(thread_id, id, role, text, streaming), fields))
            .expect("a message")
    }

    #[test]
    fn cleans_provider_text_without_rewriting_it() {
        assert_eq!(
            clean("  Run the checks.\r\nThen explain failures.\r"),
            Some("Run the checks.\nThen explain failures.".into())
        );
        assert_eq!(clean("  \n "), None);
        assert_eq!(clean(&"x".repeat(MAX_TEXT_CHARS + 1)), None);
    }

    #[test]
    fn keeps_only_a_bounded_message_tail() {
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(tail("aβc", 3), "aβc");
        assert_eq!(tail("aβc", 2), "βc");
    }

    #[test]
    fn latest_executed_run_uses_completion_order_and_skips_unrun_records() {
        let runs = vec![
            run_record(
                "t",
                "r1",
                "completed",
                json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:03.000Z" }),
            ),
            run_record(
                "t",
                "r2",
                "completed",
                json!({ "ordinal": 2, "completedAt": "2026-11-16T00:00:02.000Z" }),
            ),
            run_record("t", "r3", "queued", json!({ "ordinal": 3 })),
            run_record("t", "r4", "cancelled", json!({ "ordinal": 4 })),
        ];
        assert_eq!(
            latest_executed_run(runs.iter()).map(|run| run.id.as_str()),
            Some("r1")
        );

        let tied = vec![
            run_record(
                "t",
                "r1",
                "completed",
                json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:03.000Z" }),
            ),
            run_record(
                "t",
                "r2",
                "completed",
                json!({ "ordinal": 2, "completedAt": "2026-11-16T00:00:03.000Z" }),
            ),
        ];
        assert_eq!(
            latest_executed_run(tied.iter()).map(|run| run.id.as_str()),
            Some("r2")
        );

        let active = vec![
            run_record(
                "t",
                "r1",
                "completed",
                json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:03.000Z" }),
            ),
            run_record(
                "t",
                "r2",
                "running",
                json!({ "ordinal": 2, "startedAt": "2026-11-16T00:00:04.000Z" }),
            ),
        ];
        assert_eq!(
            latest_executed_run(active.iter()).map(|run| run.id.as_str()),
            Some("r2")
        );
    }

    #[test]
    fn candidate_matches_the_latest_completed_run_and_latest_user_message() {
        let thread = thread_record("t", json!({}));
        let runs = vec![
            run_record(
                "t",
                "r1",
                "completed",
                json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:01.000Z" }),
            ),
            run_record(
                "t",
                "r2",
                "completed",
                json!({ "ordinal": 2, "completedAt": "2026-11-16T00:00:03.000Z" }),
            ),
            run_record("t", "r3", "queued", json!({ "ordinal": 3 })),
        ];
        let messages = vec![
            message_record(
                "t",
                "m1",
                "user",
                "first",
                false,
                json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:00.500Z" }),
            ),
            message_record(
                "t",
                "m2",
                "user",
                "second",
                false,
                json!({ "runId": "r2", "createdAt": "2026-11-16T00:00:02.000Z" }),
            ),
            message_record(
                "t",
                "m3",
                "assistant",
                "done",
                false,
                json!({ "runId": "r2", "createdAt": "2026-11-16T00:00:02.500Z" }),
            ),
        ];

        let candidate = candidate_from_records(&thread, runs.iter(), messages.iter(), false)
            .expect("the latest completed run");
        assert_eq!(candidate.run_id, "r2");
        assert!(candidate.request.contains("USER: second"));

        let mut unrun_user = messages;
        unrun_user.push(message_record(
            "t",
            "m4",
            "user",
            "third",
            false,
            json!({ "runId": "r3", "createdAt": "2026-11-16T00:00:04.000Z" }),
        ));
        assert!(candidate_from_records(&thread, runs.iter(), unrun_user.iter(), false).is_none());
    }

    #[test]
    fn candidate_excludes_a_streaming_assistant_message() {
        let thread = thread_record("t", json!({}));
        let runs = [run_record(
            "t",
            "r1",
            "completed",
            json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:03.000Z" }),
        )];
        let user = message_record(
            "t",
            "m1",
            "user",
            "Run the tests",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:01.000Z" }),
        );
        let streaming = message_record(
            "t",
            "m2",
            "assistant",
            "Working",
            true,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:02.000Z" }),
        );
        assert!(
            candidate_from_records(&thread, runs.iter(), [&user, &streaming].into_iter(), false)
                .is_none()
        );

        let finished = message_record(
            "t",
            "m2",
            "assistant",
            "Done",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:02.000Z" }),
        );
        assert!(
            candidate_from_records(&thread, runs.iter(), [&user, &finished].into_iter(), false)
                .is_some()
        );
    }

    #[test]
    fn candidate_excludes_a_deleted_thread() {
        let runs = [run_record(
            "t",
            "r1",
            "completed",
            json!({ "ordinal": 1, "completedAt": "2026-11-16T00:00:03.000Z" }),
        )];
        let messages = [message_record(
            "t",
            "m1",
            "user",
            "Run the tests",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:01.000Z" }),
        )];
        let live = thread_record("t", json!({}));
        let deleted = thread_record("t", json!({ "deletedAt": "2026-11-16T00:00:04.000Z" }));

        assert!(candidate_from_records(&live, runs.iter(), messages.iter(), false).is_some());
        assert!(candidate_from_records(&deleted, runs.iter(), messages.iter(), false).is_none());
    }

    #[test]
    fn candidate_excludes_unsupported_providers_and_drivers() {
        let thread = thread_record("t", json!({}));
        let messages = [message_record(
            "t",
            "m1",
            "user",
            "Run the tests",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:01.000Z" }),
        )];
        let run_for = |provider: &str| {
            run_record(
                "t",
                "r1",
                "completed",
                json!({
                    "providerInstanceId": provider,
                    "completedAt": "2026-11-16T00:00:03.000Z",
                }),
            )
        };

        assert!(
            candidate_from_records(
                &thread,
                [run_for("opencode")].iter(),
                messages.iter(),
                false
            )
            .is_none()
        );
        assert!(
            candidate_from_records(
                &thread,
                [run_for("unknown-provider")].iter(),
                messages.iter(),
                false
            )
            .is_none()
        );
        assert!(
            candidate_from_records(
                &thread,
                [run_for("claudeAgent")].iter(),
                messages.iter(),
                false
            )
            .is_some()
        );
    }

    #[test]
    fn candidate_resolves_a_missing_legacy_backend_binding() {
        let thread = thread_record("legacy-prompt-suggestions", json!({}));
        assert!(thread.model_backend.is_none());
        let runs = [run_record(
            "legacy-prompt-suggestions",
            "r1",
            "completed",
            json!({ "completedAt": "2026-11-16T00:00:03.000Z" }),
        )];
        let messages = [message_record(
            "legacy-prompt-suggestions",
            "m1",
            "user",
            "Run the tests",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:01.000Z" }),
        )];

        let candidate = candidate_from_records(&thread, runs.iter(), messages.iter(), true)
            .expect("a legacy thread still has a suggestion candidate");
        assert_eq!(
            candidate.backend,
            crate::model_services::claude::anthropic_binding()
        );
    }

    #[test]
    fn a_cleared_cache_is_still_bounded() {
        let mut inner = Inner::default();
        for index in 0..(MAX_CACHED_THREADS + 3) {
            inner.slots.insert(
                format!("t{index}"),
                Slot {
                    touched: index as u64,
                    ..Default::default()
                },
            );
        }
        trim_cache(&mut inner);
        assert_eq!(inner.slots.len(), MAX_CACHED_THREADS);
        assert!(!inner.slots.contains_key("t0"));
    }

    #[test]
    fn disabling_cancels_predictions_and_publishes_null() {
        let service = Service::new();
        let mut updates = service.updates.subscribe();
        let cancel = CancellationToken::new();
        service.lock().slots.insert(
            "t".into(),
            Slot {
                subscribers: 1,
                value: Some(PromptSuggestion {
                    run_id: "r".into(),
                    text: "Run the tests".into(),
                }),
                generation: Some(Generation {
                    id: 1,
                    run_id: "r".into(),
                    cancel: cancel.clone(),
                }),
                ..Default::default()
            },
        );

        service.setting_changed(false);

        assert!(cancel.is_cancelled());
        let update = updates.try_recv().expect("null update");
        assert_eq!(update.thread_id, "t");
        assert!(update.value.is_none());
    }

    #[test]
    fn the_last_subscriber_cancels_only_the_pending_prediction() {
        let service = Service::new();
        let cancel = CancellationToken::new();
        service.join("t");
        service.lock().slots.get_mut("t").unwrap().generation = Some(Generation {
            id: 1,
            run_id: "r".into(),
            cancel: cancel.clone(),
        });

        service.release("t");

        assert!(cancel.is_cancelled());
        let slot = service.lock().slots.remove("t").unwrap();
        assert!(slot.generation.is_none());
        assert_eq!(slot.subscribers, 0);
    }

    #[test]
    fn a_failed_prediction_is_not_restarted_for_the_same_run() {
        let service = Service::new();
        service.join("t");
        service.lock().slots.get_mut("t").expect("slot").generation = Some(Generation {
            id: 1,
            run_id: "r1".into(),
            cancel: CancellationToken::new(),
        });

        service.finish("t", 1, Outcome::Failed);

        let mut inner = service.lock();
        let slot = inner.slots.get_mut("t").expect("slot");
        assert_eq!(slot.failed_run.as_deref(), Some("r1"));
        assert!(slot.generation.is_none());
        assert!(!reconcile(slot, Some("r1")).start);
        assert!(!reconcile(slot, Some("r1")).start);
        assert!(!reconcile(slot, None).start);
        assert_eq!(slot.failed_run.as_deref(), Some("r1"));
        assert!(!reconcile(slot, Some("r1")).start);
        assert!(reconcile(slot, Some("r2")).start);
        assert!(slot.failed_run.is_none());
    }

    #[test]
    fn a_run_with_nothing_to_suggest_is_not_asked_about_again() {
        let service = Service::new();
        service.join("t");
        service.lock().slots.get_mut("t").expect("slot").generation = Some(Generation {
            id: 1,
            run_id: "r1".into(),
            cancel: CancellationToken::new(),
        });

        service.finish("t", 1, Outcome::Nothing);
        service.release("t");
        service.join("t");

        let mut inner = service.lock();
        let slot = inner.slots.get_mut("t").expect("slot");
        assert!(!reconcile(slot, Some("r1")).start);
        assert!(reconcile(slot, Some("r2")).start);
    }

    #[test]
    fn a_prediction_is_paid_for_as_its_run_was() {
        let messages = [message_record(
            "t",
            "m1",
            "user",
            "Run the tests",
            false,
            json!({ "runId": "r1", "createdAt": "2026-11-16T00:00:01.000Z" }),
        )];
        let asked = |fields: Value| {
            let run = run_record(
                "t",
                "r1",
                "completed",
                with(json!({ "completedAt": "2026-11-16T00:00:03.000Z" }), fields),
            );
            candidate_from_records(
                &thread_record("t", json!({})),
                [&run],
                messages.iter(),
                false,
            )
            .expect("a candidate")
        };

        // Work nobody sent (a schedule, a watcher) is not called attended.
        assert!(!asked(json!({})).attended);
        assert!(asked(json!({ "attended": true })).attended);

        // Codex on a service: that service is asked, not the ChatGPT account.
        let on_service = asked(json!({
            "providerInstanceId": "codex",
            "modelSelection": {
                "instanceId": "codex",
                "model": "glm-5",
                "modelService": { "id": "zai", "revision": 3 },
                "options": [{ "id": "reasoningEffort", "value": "max" }],
            },
        }));
        let service = on_service.service.expect("the run's service");
        assert_eq!((service.id.as_str(), service.revision), ("zai", 3));
        assert!(on_service.selection.options.is_none());
        assert!(asked(json!({})).service.is_none());
    }

    #[test]
    fn only_a_new_subscriber_clears_a_failed_run() {
        let service = Service::new();
        service.join("t");
        service.lock().slots.get_mut("t").expect("slot").generation = Some(Generation {
            id: 1,
            run_id: "r1".into(),
            cancel: CancellationToken::new(),
        });
        service.finish("t", 1, Outcome::Failed);

        service.join("t");
        assert_eq!(
            service
                .lock()
                .slots
                .get("t")
                .and_then(|slot| slot.failed_run.as_deref()),
            Some("r1")
        );
        service.release("t");
        service.release("t");
        assert_eq!(
            service
                .lock()
                .slots
                .get("t")
                .and_then(|slot| slot.failed_run.as_deref()),
            Some("r1")
        );

        service.join("t");
        let mut inner = service.lock();
        let slot = inner.slots.get_mut("t").expect("slot");
        assert!(slot.failed_run.is_none());
        assert!(reconcile(slot, Some("r1")).start);
    }

    #[test]
    fn a_stale_completion_cannot_replace_the_current_generation() {
        let service = Service::new();
        let mut updates = service.updates.subscribe();
        service.lock().slots.insert(
            "t".into(),
            Slot {
                subscribers: 1,
                generation: Some(Generation {
                    id: 2,
                    run_id: "new".into(),
                    cancel: CancellationToken::new(),
                }),
                ..Default::default()
            },
        );

        service.finish(
            "t",
            1,
            Outcome::Suggested(PromptSuggestion {
                run_id: "old".into(),
                text: "stale".into(),
            }),
        );

        assert!(service.current("t").is_none());
        assert!(updates.try_recv().is_err());
    }

    #[test]
    fn a_stale_failure_cannot_mark_the_current_run_failed() {
        let service = Service::new();
        service.lock().slots.insert(
            "t".into(),
            Slot {
                subscribers: 1,
                generation: Some(Generation {
                    id: 2,
                    run_id: "new".into(),
                    cancel: CancellationToken::new(),
                }),
                ..Default::default()
            },
        );

        service.finish("t", 1, Outcome::Failed);

        let inner = service.lock();
        let slot = inner.slots.get("t").expect("slot");
        assert!(slot.failed_run.is_none());
        assert_eq!(
            slot.generation.as_ref().map(|generation| generation.id),
            Some(2)
        );
    }
}
