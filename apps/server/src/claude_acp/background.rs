//! Who pays for the work nobody attends (scheduled tasks, webhooks, watchers,
//! bots, continuations).
//!
//! It runs on its own account where that is billed by use, or where
//! `claudeSubscriptionUse` is `always`. Else a person may let one task or bot
//! use the plan (`mayUsePlan`), and `claudeBackgroundInstance` names an
//! account billed by use that takes the rest. What a plan does pay for in the
//! background stops at a share of its weekly limits
//! (`claudePlanReservePercent`), so that the owner's own turns keep some.

use super::account::{self, Verdict};
use crate::orchestration::commands::Orchestrator;
use crate::store::Store;
use domovoi_model::typed::command::MessageDispatch;
use domovoi_model::typed::{ModelSelection, Run, ServerSettings};

/// Where the plan's background work stops, unless settings say.
const RESERVE_PERCENT: u64 = 70;
/// How long a reading of the limits is good for work with no session to ask.
const READING_KEPT_MS: i64 = 6 * 60 * 60 * 1000;

/// Who is behind a run (`Run::attended`, `Run::plan_allowed`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Behind {
    /// A person sent it.
    pub attended: bool,
    /// Nobody did, but a person let what sent it use their plan.
    pub plan_allowed: bool,
}

impl From<bool> for Behind {
    fn from(attended: bool) -> Self {
        Self {
            attended,
            plan_allowed: false,
        }
    }
}

struct Chosen {
    instance: Option<String>,
    reserve: u64,
}

static CHOSEN: std::sync::RwLock<Chosen> = std::sync::RwLock::new(Chosen {
    instance: None,
    reserve: RESERVE_PERCENT,
});

pub(super) fn remember_settings(settings: &ServerSettings) {
    *CHOSEN.write().unwrap_or_else(|e| e.into_inner()) = Chosen {
        instance: settings
            .claude_background_instance
            .clone()
            .filter(|id| !id.trim().is_empty()),
        reserve: settings
            .claude_plan_reserve_percent
            .as_ref()
            .and_then(serde_json::Number::as_u64)
            .unwrap_or(RESERVE_PERCENT)
            .clamp(1, 100),
    };
}

/// The share of the plan's weekly limits background work may use up to.
pub fn reserve_percent() -> u64 {
    CHOSEN.read().unwrap_or_else(|e| e.into_inner()).reserve
}

/// The account for background work, where one is set that can take it: Claude
/// Code, switched on, and billed by use.
async fn background_instance(other_than: &str) -> Option<String> {
    let id = CHOSEN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .instance
        .clone()
        .filter(|id| id != other_than && super::runs(id))?;
    let on = crate::provider_switch::of(&id)
        .message(&crate::provider_switch::label(&id))
        .is_none();
    (on && billed_by_use(&id).await).then_some(id)
}

async fn billed_by_use(id: &str) -> bool {
    account::read(id, false)
        .await
        .is_ok_and(|account| account.verdict == Verdict::Allowed)
}

/// Whether the plan has room for background work with `model`, by the limits
/// as last read. `needed`: with no fresh reading it has none.
fn room(id: &str, model: &str, needed: bool) -> Result<(), String> {
    let now = crate::time_fmt::now_millis();
    let millis = |at: &str| crate::time_fmt::millis_from_iso(at);
    let limits = crate::usage_limits::get(id);
    let fresh = limits.as_ref().is_some_and(|limits| {
        millis(limits.checked_at.as_str()).is_some_and(|at| now - at < READING_KEPT_MS)
    });
    let windows: Vec<_> = limits
        .iter()
        .flat_map(|limits| limits.windows.iter())
        // One that started over since says nothing of now.
        .filter(|w| match &w.resets_at {
            Some(at) => millis(at.as_str()).is_none_or(|at| at > now),
            None => fresh,
        })
        .cloned()
        .collect();
    crate::usage_limits::claude_week_room(&windows, model, reserve_percent(), needed && !fresh)
}

/// The instance work goes on: `id` where its account may pay for it, else the
/// background account; else why neither does. `needs_reading`: work that
/// cannot ask for the plan's limits itself goes on the plan only by a fresh reading.
pub async fn instance_for(
    id: &str,
    model: &str,
    behind: Behind,
    needs_reading: bool,
) -> Result<String, String> {
    let own = account::allows(id, behind.attended || behind.plan_allowed).await;
    if behind.attended {
        return own.map(|()| id.to_owned());
    }
    let why = match own {
        Err(why) => why,
        Ok(()) if billed_by_use(id).await => return Ok(id.to_owned()),
        Ok(()) => match room(id, model, needs_reading) {
            Ok(()) => return Ok(id.to_owned()),
            Err(why) => why,
        },
    };
    background_instance(id).await.ok_or(why)
}

/// `selection` on the background account, where its own may not pay for this
/// work; `None` leaves it (a refusal is then the turn's to say).
pub async fn selection_for(
    selection: &ModelSelection,
    backend: &domovoi_model::typed::ModelBackendRef,
    plan_allowed: bool,
) -> Option<ModelSelection> {
    let id = selection.instance_id.as_str();
    let on_service = selection
        .model_service
        .as_ref()
        .is_some_and(|service| !service.is_native())
        || crate::model_services::claude::is_direct_api(backend);
    if on_service || !super::runs(id) {
        return None;
    }
    let behind = Behind {
        attended: false,
        plan_allowed,
    };
    let other = instance_for(id, &selection.model, behind, false)
        .await
        .ok()
        .filter(|other| other != id)?;
    Some(ModelSelection {
        instance_id: other.into(),
        ..selection.clone()
    })
}

/// Gives a message nobody attends the account that pays for it, for its own
/// run only: the thread stays on the one its owner chose. What goes on with
/// an earlier run may use the plan if that run might.
pub async fn prepare(store: &Store, message: &mut MessageDispatch) {
    if message.attended == Some(true) {
        return;
    }
    let tid = message.thread_id.as_str().to_owned();
    let continued = message
        .usage_limit_continuation_of_run_id
        .as_ref()
        .or(message.restart_continuation_of_run_id.as_ref());
    if message.plan_allowed.is_none()
        && let Some(run) = continued
        && let Ok(Some(run)) = store.record::<Run>(&tid, run.as_str())
    {
        message.plan_allowed = run.plan_allowed;
    }
    let Ok(Some(thread)) = store.app_thread(&tid) else {
        return;
    };
    let backend = crate::model_services::claude::binding_for_thread(
        &tid,
        thread.model_backend.as_ref(),
        thread.active_provider_thread_id.is_some(),
    );
    let selection = message
        .model_selection
        .as_ref()
        .unwrap_or(&thread.model_selection);
    message.run_on = selection_for(selection, &backend, message.plan_allowed == Some(true)).await;
}

/// Sends a message the server makes by itself ([`prepare`]).
pub async fn send(orch: &Orchestrator, mut message: MessageDispatch) -> Result<(), String> {
    prepare(orch.store(), &mut message).await;
    orch.dispatch(message.into())
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// [`send`], for a message given as its wire JSON.
#[expect(clippy::disallowed_types, reason = "commands sent as their wire JSON")]
pub async fn send_json(orch: &Orchestrator, message: serde_json::Value) -> Result<(), String> {
    let message = serde_json::from_value::<MessageDispatch>(message).map_err(|e| e.to_string())?;
    send(orch, message).await
}

/// Whether background work with `model` may go on, by limits just read
/// through its session.
pub fn has_room(
    windows: &[domovoi_model::typed::ServerProviderUsageWindow],
    model: &str,
) -> Result<(), String> {
    crate::usage_limits::claude_week_room(windows, model, reserve_percent(), true)
}
