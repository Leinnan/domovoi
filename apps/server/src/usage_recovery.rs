//! Threads a usage limit stopped.
//!
//! A thread whose latest run failed on a usage limit can be told what to do
//! when the limit resets (`thread.metadata.update` `limitRecovery`): resume
//! (a "Continue where you left off." message once the reset passes) and/or
//! snooze until then. With `autoResumeLimitedThreads` or
//! `snoozeLimitedThreads` on, the server arms that by itself for each
//! limited thread (not for a reset more than a day past). The worker looks
//! every 30 seconds.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "commands sent as their wire JSON, and turn items read as the projection writes them"
)]

use crate::state::SharedState;
use crate::store::Store;
use domovoi_model::typed::{Run, RunStatus, Timestamp, TurnItem};
use serde_json::{Value, json};
use std::time::Duration;

const LOOK_EVERY: Duration = Duration::from_secs(30);
/// A reset longer ago than this is not acted on by itself.
const STALE_MS: i64 = 24 * 60 * 60 * 1000;
pub const CONTINUE: &str = "Continue where you left off.";

/// Whether a usage limit failed `run`, and when it resets if known.
pub fn usage_limit_failure(store: &Store, thread_id: &str, run: &Run) -> Option<Option<Timestamp>> {
    if run.status != RunStatus::Failed {
        return None;
    }
    let items = store.records::<TurnItem>(thread_id).ok()?;
    items
        .iter()
        .filter_map(|i| serde_json::to_value(&**i).ok())
        .filter(|i| {
            i["type"] == "error"
                && i["runId"] == json!(run.id)
                && i["failure"]["class"] == "usage_limit"
        })
        .map(|i| {
            i["failure"]["resetAt"]
                .as_str()
                .map(|r| Timestamp::from(r.to_owned()))
        })
        .last()
}

/// When the limit that failed `run` resets, if a usage limit failed it.
pub fn usage_limit_reset(store: &Store, thread_id: &str, run: &Run) -> Option<Timestamp> {
    usage_limit_failure(store, thread_id, run).flatten()
}

fn millis(t: &str) -> Option<i64> {
    t.parse::<jiff::Timestamp>()
        .ok()
        .map(|t| t.as_millisecond())
}

pub fn start(state: SharedState) {
    tokio::spawn(async move {
        loop {
            look(&state).await;
            // `DOMOVOI_USAGE_RECOVERY_EVERY_MS` looks more often (for tests).
            let every = std::env::var("DOMOVOI_USAGE_RECOVERY_EVERY_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(LOOK_EVERY, Duration::from_millis);
            tokio::time::sleep(every).await;
        }
    });
}

async fn dispatch(state: &SharedState, command: Value) {
    let sent = if command["type"] == "message.dispatch" {
        crate::claude_acp::background::send_json(&state.orchestrator, command).await
    } else {
        crate::rpc::shell::dispatch_command(&state.orchestrator, command)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    if let Err(e) = sent {
        tracing::info!("usage limit recovery: {e}");
    }
}

/// One pass over the threads: arm recovery where the settings say to, and
/// resume the threads whose reset has passed.
pub async fn look(state: &SharedState) {
    crate::failover::global().sweep_expired();
    let (auto_resume, auto_snooze, failover_threads, settings_snapshot) = {
        let s = state.settings.read().await;
        (
            s.auto_resume_limited_threads == Some(true),
            s.snooze_limited_threads == Some(true),
            s.failover_limited_threads == Some(true),
            (**s).clone(),
        )
    };
    let providers_snapshot = if failover_threads {
        state.providers.snapshot().await
    } else {
        Vec::new()
    };
    let now = crate::time_fmt::now_millis();
    let Ok(threads) = state.store.app_threads() else {
        return;
    };
    for t in threads
        .into_iter()
        .filter(|t| t.deleted_at.is_none() && t.archived_at.is_none())
    {
        let tid = t.id.as_str().to_owned();
        let Ok(runs) = state.store.records::<Run>(&tid) else {
            continue;
        };
        let Some(latest) = runs.iter().max_by_key(|r| r.ordinal) else {
            continue;
        };
        let Some(reset_opt) = usage_limit_failure(&state.store, &tid, latest) else {
            continue;
        };
        let reset_ms = reset_opt.as_ref().and_then(|r| millis(r.as_str()));
        // Feed the rate-limit window into the global failover coordinator
        // (even when the provider omitted a reset time, using default backoff).
        // The run's own: another account may have paid for it than the thread's.
        let primary_instance = latest.provider_instance_id.as_str().to_owned();
        let primary_model = latest.model_selection.model.clone();
        let still_limited = reset_ms.is_none_or(|ms| ms > now);
        if still_limited {
            crate::failover::global().mark_limited_for_model(
                &primary_instance,
                Some(&primary_model),
                reset_opt.as_ref().map(|r| r.as_str()),
                "Thread run hit usage limit.",
            );
        }
        let recovery = t.limit_recovery.clone().flatten();
        // Opt-in interactive thread failover: switch to a healthy fallback instance instead of waiting.
        if failover_threads && recovery.is_none() && still_limited {
            let candidates = crate::failover::global().candidates(
                &primary_instance,
                &t.model_selection.model,
                &settings_snapshot,
                &providers_snapshot,
            );
            // A handoff is the server's own doing, attended by no one: Claude
            // takes it only on an account that may pay for such work, unless
            // this thread is pinned to a direct API (a model service), which
            // bills its own key.
            let thread_direct_api = crate::model_services::claude::is_direct_api(
                &crate::model_services::claude::binding_for_thread(
                    t.id.as_str(),
                    t.model_backend.as_ref(),
                    t.active_provider_thread_id.is_some(),
                ),
            ) || t
                .model_selection
                .model_service
                .as_ref()
                .is_some_and(|service| !service.is_native());
            let mut claude_refuses = vec![];
            if !thread_direct_api {
                for c in candidates.iter().filter(|c| {
                    c.driver == crate::providers::CLAUDE && c.instance_id != primary_instance
                }) {
                    if crate::claude_acp::account::allows(&c.instance_id, false)
                        .await
                        .is_err()
                    {
                        claude_refuses.push(c.instance_id.clone());
                    }
                }
            }
            // The same for a Codex on a ChatGPT plan.
            let codex_refuses = candidates
                .iter()
                .any(|c| c.driver == crate::providers::CODEX && c.instance_id != primary_instance)
                && crate::codex_account::allows_now(false).await.is_err();
            let refused = |c: &crate::failover::FailoverCandidate| {
                claude_refuses.contains(&c.instance_id)
                    || (codex_refuses && c.driver == crate::providers::CODEX)
            };
            if let Some(fallback) = candidates
                .into_iter()
                .find(|c| c.instance_id != primary_instance && !refused(c))
            {
                let command_id = format!("usage-limit-failover:{}", latest.id);
                let msg = format!(
                    "Continue where you left off. (Automatically failed over from `{primary_instance}` to `{}` after hitting a usage limit.)",
                    fallback.instance_id
                );
                let send = json!({
                    "type": "message.dispatch",
                    "commandId": command_id,
                    "threadId": tid,
                    "messageId": format!("message:{command_id}"),
                    "text": msg,
                    "attachments": [],
                    "createdBy": "system",
                    "creationSource": "server",
                    "modelSelection": fallback.to_model_selection(),
                    "dispatchMode": { "type": "queue_after_active" },
                    "usageLimitContinuationOfRunId": latest.id,
                });
                dispatch(state, send).await;
                continue;
            }
        }
        let (Some(reset), Some(reset_ms)) = (reset_opt, reset_ms) else {
            // Without a known reset timestamp, auto-resume/snooze cannot be armed.
            continue;
        };
        match recovery {
            None if (auto_resume || auto_snooze) && now - reset_ms < STALE_MS => {
                dispatch(state, json!({ "type": "thread.metadata.update", "commandId": format!("usage-limit-arm:{}", latest.id), "threadId": tid,
                    "limitRecovery": { "runId": latest.id, "resetAt": reset, "autoResume": auto_resume, "snooze": auto_snooze } }))
                .await;
            }
            Some(r)
                if r.run_id == latest.id
                    && r.auto_resume
                    && millis(r.reset_at.as_str()).is_some_and(|at| at <= now) =>
            {
                let snoozed = t
                    .snoozed_until
                    .clone()
                    .flatten()
                    .and_then(|s| millis(s.as_str()))
                    .is_some_and(|until| until > now);
                if snoozed {
                    continue;
                }
                let command_id = format!("usage-limit-continue:{}", latest.id);
                let mut send = json!({ "type": "message.dispatch", "commandId": command_id, "threadId": tid, "messageId": format!("message:{command_id}"),
                    "text": CONTINUE, "attachments": [], "createdBy": "system", "creationSource": "server", "dispatchMode": { "type": "queue_after_active" },
                    "usageLimitContinuationOfRunId": latest.id });
                if let Some(request) = &r.request_id {
                    send["usageLimitRecoveryRequestId"] = json!(request);
                }
                dispatch(state, send).await;
                dispatch(state, json!({ "type": "thread.metadata.update", "commandId": format!("usage-limit-done:{}", latest.id), "threadId": tid, "limitRecovery": null })).await;
            }
            _ => {}
        }
    }
}
