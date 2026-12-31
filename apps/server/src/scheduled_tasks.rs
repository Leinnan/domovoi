//! Scheduled tasks, after t3code's `ScheduledTaskService` and `Schedule.ts`:
//! stored in SQLite, listed live, fired by a timer task through the
//! orchestrator (a new thread per run, or a message to the bound thread).
//!
//! Differences from t3code:
//! - webhook deliveries (`crate::webhooks`) have no T3 Connect relay;
//! - no runtime-mode ceilings (the managed policy refuses `maxRuntimeMode`)
//!   and no scratch projects.
//!
//! Under a managed policy with `limits.webhookTasks: false` (`crate::policy`),
//! webhook tasks stay stored but carry `blockedByPolicy`, cannot be saved or
//! switched on enabled, and their URLs answer 403 `blocked_by_policy`.
//!
//! A webhook's `signature.secretRef` (from the agent tool `request_secret`)
//! is spent by the save that names it (`crate::secrets::requests::consume`).
//!
//! A fresh-session run sends `freshContext`: the occurrence starts a provider
//! session of its own, a side conversation the thread's own continues past.
//!
//! A task is the record clients read ([`ScheduledTask`]). Its row holds the
//! schedule, the workspace strategy and the model selection as the JSON those
//! records encode to, which is also what the server wrote before a task was a
//! record: rows of then are read as they were sent.

#![expect(
    clippy::disallowed_types,
    reason = "request fields read leniently inside their readers; a schedule's `type` read before its record is chosen"
)]

use crate::state::SharedState;
use crate::store::Store;
use crate::time_fmt::iso_from_millis;
use domovoi_model::typed::command::{MessageDispatch, ThreadVisit};
use domovoi_model::typed::{
    Actor, Bot, BotItemStatus, CreationSource, EventSchedule, FixedTimeSchedule, InitialMessage,
    InteractionMode, ModelSelection, OnceSchedule, ProviderThread, Run, RunStatus, RuntimeMode,
    ScheduledTask, ScheduledTaskList, ScheduledTaskResultsTo, ScheduledTaskRunStatus,
    ScheduledTaskSchedule, ScheduledTaskThreadMode, ScheduledTaskWebhookEndpoint,
    ThreadLaunchInput, TurnItem, WebhookDedupe, WebhookFilter, WebhookSchedule, WebhookSignature,
    WebhookSignatureEncoding, WorkspaceStrategy,
};
use jiff::{SignedDuration, Timestamp, ToSpan, Zoned, tz::TimeZone};
use rusqlite::{OptionalExtension, Row, params};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{Notify, broadcast};

/// A time as a task's record holds it: the ISO string clients read.
type WireTime = domovoi_model::typed::Timestamp;

pub const MIN_INTERVAL_MS: i64 = 60_000;
const MISSED_FIXED_TIME_GRACE_MS: i64 = 10 * 60_000;
const MAX_PRECHECK_SECS: u64 = 600;
const RUN_OUTCOME_WAIT: Duration = Duration::from_secs(24 * 60 * 60);
/// The timer re-checks at least this often (clock changes, sleep/wake).
const MAX_IDLE_WAIT: Duration = Duration::from_secs(60);
const WEBHOOK_ROUTE_PREFIX: &str = "/api/hooks";

// ---- schedule computation (Schedule.ts) ----

fn parse_time_of_day(value: &str) -> Option<(i8, i8)> {
    let (h, m) = value.trim().split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || h.len() > 2 || !digits(m) || m.len() != 2 {
        return None;
    }
    let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 23 && m <= 59).then_some((h, m))
}

/// The moment a one-time schedule names, when its `runAt` is a time.
fn run_at(once: &OnceSchedule) -> Option<Timestamp> {
    once.run_at.as_str().trim().parse().ok()
}

/// `from` in the zone a schedule names, or as it is when it names none (or
/// one this machine no longer knows: the upsert checked it).
fn in_zone(from: &Zoned, name: Option<&str>) -> Zoned {
    match name.map(|n| crate::cron::zone(Some(n))) {
        Some(Ok(zone)) => from.with_time_zone(zone),
        _ => from.clone(),
    }
}

/// `nextScheduledRunAt`: the first occurrence strictly after `from`.
/// Fixed times and cron fields are wall-clock times in the schedule's zone,
/// or `from`'s when it names none.
pub fn next_scheduled_run(schedule: &ScheduledTaskSchedule, from: &Zoned) -> Option<Timestamp> {
    match schedule {
        ScheduledTaskSchedule::Cron(cron) => {
            let from = in_zone(from, cron.time_zone.as_deref());
            crate::cron::Cron::parse(&cron.expression)
                .ok()?
                .next_after(from.timestamp(), from.time_zone())
        }
        ScheduledTaskSchedule::Once(once) => run_at(once).filter(|at| *at > from.timestamp()),
        // Intervals advance elapsed time, including across daylight-saving changes.
        ScheduledTaskSchedule::Interval(interval) => {
            let every = i64::try_from(interval.every_ms).ok()?.max(MIN_INTERVAL_MS);
            from.timestamp()
                .checked_add(SignedDuration::from_millis(every))
                .ok()
        }
        ScheduledTaskSchedule::FixedTime(fixed) => {
            let (hour, minute) = parse_time_of_day(&fixed.time_of_day)?;
            let from = &in_zone(from, fixed.time_zone.as_deref());
            let weekdays = fixed.weekdays.as_deref().unwrap_or_default();
            for offset in 0..=7 {
                let date = from.date().checked_add(offset.days()).ok()?;
                let candidate = date
                    .at(hour, minute, 0, 0)
                    .to_zoned(from.time_zone().clone())
                    .ok()?;
                if candidate.timestamp() <= from.timestamp() {
                    continue;
                }
                if !weekdays.is_empty()
                    && !weekdays.contains(&u64::from(
                        candidate.weekday().to_sunday_zero_offset().unsigned_abs(),
                    ))
                {
                    continue;
                }
                return Some(candidate.timestamp());
            }
            None
        }
        ScheduledTaskSchedule::Webhook(_)
        | ScheduledTaskSchedule::Event(_)
        | ScheduledTaskSchedule::Other(_) => None,
    }
}

fn weekday_key(fixed: &FixedTimeSchedule) -> String {
    let mut days = fixed.weekdays.clone().unwrap_or_default();
    days.sort_unstable();
    days.dedup();
    if days.is_empty() || days.len() == 7 {
        return "daily".into();
    }
    days.iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// `isSameSchedule`: whether an edit leaves the pending run where it is.
pub fn is_same_schedule(a: &ScheduledTaskSchedule, b: &ScheduledTaskSchedule) -> bool {
    use ScheduledTaskSchedule::{Cron, Event, FixedTime, Interval, Once, Webhook};
    let zone = |name: &Option<String>| {
        name.as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned()
    };
    match (a, b) {
        // As it runs: anything under a minute is a minute.
        (Interval(a), Interval(b)) => {
            let floor = MIN_INTERVAL_MS.unsigned_abs();
            a.every_ms.max(floor) == b.every_ms.max(floor)
        }
        (Webhook(_), Webhook(_)) => true,
        (Event(a), Event(b)) => a == b,
        (Once(a), Once(b)) => matches!((run_at(a), run_at(b)), (Some(x), Some(y)) if x == y),
        (FixedTime(a), FixedTime(b)) => {
            let time = |fixed: &FixedTimeSchedule| parse_time_of_day(&fixed.time_of_day);
            matches!((time(a), time(b)), (Some(x), Some(y)) if x == y)
                && weekday_key(a) == weekday_key(b)
                && zone(&a.time_zone) == zone(&b.time_zone)
        }
        (Cron(a), Cron(b)) => {
            let fields = |e: &str| e.split_whitespace().collect::<Vec<_>>().join(" ");
            fields(&a.expression) == fields(&b.expression)
                && zone(&a.time_zone) == zone(&b.time_zone)
        }
        _ => false,
    }
}

/// `isMissedFixedTimeRun`: a fixed-time (or cron) run more than ten minutes late is skipped.
pub fn is_missed_fixed_time_run(
    grace_minutes: Option<u64>,
    schedule: &ScheduledTaskSchedule,
    due: Timestamp,
    now: Timestamp,
) -> bool {
    matches!(
        schedule,
        ScheduledTaskSchedule::FixedTime(_) | ScheduledTaskSchedule::Cron(_)
    ) && now.as_millisecond() - due.as_millisecond()
        > grace_minutes.map_or(MISSED_FIXED_TIME_GRACE_MS, |minutes| {
            i64::try_from(minutes.saturating_mul(60_000)).unwrap_or(i64::MAX)
        })
}

fn iso(ts: Timestamp) -> String {
    iso_from_millis(ts.as_millisecond())
}

/// A time of a task's record as the moment it names.
fn moment(time: Option<&WireTime>) -> Option<Timestamp> {
    time?.as_str().parse().ok()
}

/// `nextRunAt`: none while disabled.
fn next_run_at(enabled: bool, schedule: &ScheduledTaskSchedule, from: &Zoned) -> Option<String> {
    if !enabled {
        return None;
    }
    next_scheduled_run(schedule, from).map(iso)
}

/// `nextRunAfterRun`: the run after the one that started at `last_run_at`.
///
/// A one-time task counts from that start, so a run by hand before its time
/// does not use it up. No other task counts from before it: a clock that
/// steps back during a run would hand out the slot that just ran again.
fn next_run_after_run(task: &ScheduledTask, now: &Zoned) -> Option<String> {
    let now_at = now.timestamp();
    let from = match moment(task.last_run_at.as_ref()) {
        Some(started) if matches!(task.schedule, ScheduledTaskSchedule::Once(_)) => started,
        Some(started) => started.max(now_at),
        None => now_at,
    };
    let from = from.to_zoned(now.time_zone().clone());
    next_run_at(task.enabled, &task.schedule, &from)
}

fn local_now() -> Zoned {
    Zoned::now()
}

/// The server's IANA zone, which fixed times are read in.
pub fn time_zone_name() -> Option<String> {
    TimeZone::system().iana_name().map(str::to_owned)
}

// ---- failures ----

/// Why a call of the scheduled-task group failed, as the client is told:
/// what to show, the task it was about when
/// there was one, and what the storage said when it was the storage that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[error("{message}")]
#[serde(tag = "_tag", rename = "ScheduledTaskError", rename_all = "camelCase")]
pub struct ScheduledTaskError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

impl ScheduledTaskError {
    /// The failure as the client gets it, for the log (its cause included).
    fn written(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.message.clone())
    }
}

/// Why the managed policy keeps a task of `schedule` from running (`blockedByPolicy`).
fn policy_block(schedule: &ScheduledTaskSchedule) -> Option<String> {
    matches!(schedule, ScheduledTaskSchedule::Webhook(_))
        .then(|| crate::policy::current().webhook_block())
        .flatten()
}

pub fn task_error(message: &str, task_id: Option<&str>) -> ScheduledTaskError {
    ScheduledTaskError {
        message: message.to_owned(),
        task_id: task_id.map(str::to_owned),
        cause: None,
    }
}

pub(crate) fn task_error_cause(
    message: &str,
    task_id: Option<&str>,
    cause: impl std::fmt::Display,
) -> ScheduledTaskError {
    ScheduledTaskError {
        cause: Some(cause.to_string()),
        ..task_error(message, task_id)
    }
}

// ---- what an upsert is sent ----

/// Reads a field as the handler did before its payload was a record: a value
/// that is not of the field's type counts as not sent.
fn lenient<'de, T: DeserializeOwned, D: Deserializer<'de>>(sent: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(sent)?).ok())
}

/// Reads a field that may be left out or sent as `null`: `Some(None)` for
/// `null`, so a field sent empty is told from one not sent.
fn sent_or_null<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    sent: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(sent).map(Some)
}

/// What `scheduledTasks.upsert` is sent (`ScheduledTaskUpsertInput`), and
/// what the `schedule_task` tool makes of its arguments.
///
/// The schedule and the model selection must be what the schema says; a
/// payload where one is not is not decoded. The other fields are read as
/// leniently as before this was a record: one left out, or of another type,
/// takes its default, or is refused by the table when it has none.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertInput {
    #[serde(default, deserialize_with = "lenient")]
    pub id: Option<String>,
    /// Without an id, the task's id is made from this.
    #[serde(default, deserialize_with = "lenient")]
    pub command_id: Option<String>,
    /// Refuse the save when the task is no longer there (an edit from a form).
    #[serde(default, deserialize_with = "lenient")]
    pub require_existing: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub prompt: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub enabled: Option<bool>,
    pub schedule: UpsertSchedule,
    #[serde(default, deserialize_with = "lenient")]
    pub project_id: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub thread_id: Option<String>,
    /// Left out: the stored mode, or the one a thread id implies.
    #[serde(default, deserialize_with = "lenient")]
    pub thread_mode: Option<ScheduledTaskThreadMode>,
    /// A task saved without one works in the project's folder.
    #[serde(default)]
    pub workspace_strategy: Option<WorkspaceStrategy>,
    pub model_selection: ModelSelection,
    #[serde(default, deserialize_with = "lenient")]
    pub runtime_mode: Option<RuntimeMode>,
    #[serde(default, deserialize_with = "lenient")]
    pub interaction_mode: Option<InteractionMode>,
    #[serde(default, deserialize_with = "lenient")]
    pub created_by: Option<Actor>,
    #[serde(default, deserialize_with = "lenient")]
    pub creation_source: Option<CreationSource>,
    // Of these, one left out keeps the stored value (a client that does not
    // know it must not wipe it) and `null` clears it.
    #[serde(default, deserialize_with = "sent_or_null")]
    pub bot_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent_or_null")]
    pub precheck_command: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent_or_null")]
    pub precheck_timeout_secs: Option<Option<u64>>,
    #[serde(default, deserialize_with = "sent_or_null")]
    pub missed_run_grace_minutes: Option<Option<u64>>,
    #[serde(default, deserialize_with = "sent_or_null")]
    pub results_to: Option<Option<ScheduledTaskResultsTo>>,
    /// Left out keeps the stored value. Only a person sets it.
    #[serde(default, deserialize_with = "lenient")]
    pub may_use_plan: Option<bool>,
    /// An agent saves it: what it changes of a task that may use the plan
    /// takes that back.
    #[serde(skip)]
    pub by_agent: bool,
}

/// The schedule an upsert is sent (`ScheduledTaskUpsertSchedule`): a schedule
/// as a task holds it, except that a webhook's comes with its secret and may
/// leave out what the stored one keeps.
#[derive(Debug, Clone)]
pub enum UpsertSchedule {
    Webhook(WebhookUpsert),
    /// Every other kind, a kind this build does not know among them.
    Other(ScheduledTaskSchedule),
}

impl<'de> Deserialize<'de> for UpsertSchedule {
    fn deserialize<D: Deserializer<'de>>(sent: D) -> Result<Self, D::Error> {
        // Read into a JSON map once: the type may follow the fields it selects.
        let fields = serde_json::Map::<String, serde_json::Value>::deserialize(sent)?;
        let webhook = fields.get("type").and_then(serde_json::Value::as_str) == Some("webhook");
        let fields = serde_json::Value::Object(fields);
        if webhook {
            WebhookUpsert::deserialize(fields)
                .map(Self::Webhook)
                .map_err(D::Error::custom)
        } else {
            ScheduledTaskSchedule::deserialize(fields)
                .map(Self::Other)
                .map_err(D::Error::custom)
        }
    }
}

/// A webhook schedule as an upsert sends it (`ScheduledTaskUpsertWebhookSchedule`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookUpsert {
    /// Left out or `null`: the URL token alone admits requests.
    #[serde(default)]
    signature: Option<WebhookSignatureUpsert>,
    #[serde(default)]
    max_delivery_age_minutes: Option<u64>,
    /// Left out keeps the stored templates.
    #[serde(default, deserialize_with = "sent_or_null")]
    dedupe: Option<Option<WebhookDedupe>>,
    /// Left out keeps the stored filters; an empty list clears them.
    #[serde(default)]
    filters: Option<Vec<WebhookFilter>>,
}

/// The signature check of a webhook upsert, with the secret it is made with.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebhookSignatureUpsert {
    #[serde(default, deserialize_with = "lenient")]
    header: Option<String>,
    encoding: WebhookSignatureEncoding,
    prefix: String,
    /// Left out: the stored secret.
    #[serde(default, deserialize_with = "lenient")]
    secret: Option<String>,
    /// A secret the user entered for an agent (`request_secret`), spent by this save.
    #[serde(default, deserialize_with = "lenient")]
    secret_ref: Option<String>,
}

// ---- storage ----

fn webhook_path(task_id: &str, token: &str) -> String {
    format!(
        "{WEBHOOK_ROUTE_PREFIX}/{}/{token}",
        crate::util::encode_uri_component(task_id)
    )
}

const COLUMNS: &str = "task_id, title, prompt, enabled, schedule_json, project_id, thread_id, thread_mode, \
    workspace_strategy_json, model_selection_json, runtime_mode, interaction_mode, created_by, creation_source, \
    created_at, updated_at, next_run_at, last_run_at, last_run_status, last_run_error, run_count, webhook_token, webhook_secret, webhook_secret_key, \
    precheck_command, precheck_timeout_secs, missed_run_grace_minutes, results_to, bot_id, may_use_plan";

/// A task as its row holds it.
#[derive(Debug, Clone)]
struct StoredTask {
    task: ScheduledTask,
    /// `schedule_json` as the row spells it: the save of an edit that keeps
    /// the schedule is told this spelling, the one the row is compared by.
    schedule_json: String,
}

/// A JSON column as the record it holds.
fn json_column<T: DeserializeOwned>(r: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&r.get::<_, String>(column)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn task_from_row(r: &Row<'_>) -> rusqlite::Result<StoredTask> {
    let text = |column: usize| r.get::<_, String>(column);
    let time = |column: usize| {
        r.get::<_, Option<String>>(column)
            .map(|time| time.map(WireTime::from))
    };
    let id = text(0)?;
    let schedule_json = text(4)?;
    let schedule: ScheduledTaskSchedule = json_column(r, 4)?;
    let blocked_by_policy = policy_block(&schedule);
    let token: Option<String> = r.get(21)?;
    // In the column (a test's store) or in the secret store, which the next column names.
    let secret: Option<String> = r.get(22)?;
    let secret_key: Option<String> = r.get(23)?;
    let webhook = match (&schedule, token) {
        (ScheduledTaskSchedule::Webhook(_), Some(token)) => {
            let path = webhook_path(&id, &token);
            Some(ScheduledTaskWebhookEndpoint {
                url: crate::webhooks::public_url(&path),
                path,
                has_secret: secret.is_some() || secret_key.is_some(),
            })
        }
        _ => None,
    };
    let task = ScheduledTask {
        title: text(1)?,
        prompt: text(2)?,
        enabled: r.get::<_, i64>(3)? == 1,
        schedule,
        project_id: text(5)?.into(),
        thread_id: r.get::<_, Option<String>>(6)?.map(Into::into),
        thread_mode: Some(text(7)?.as_str().into()),
        // A task saved without one works in the project's folder.
        workspace_strategy: json_column::<Option<WorkspaceStrategy>>(r, 8)?
            .unwrap_or(WorkspaceStrategy::Root { branch: None }),
        model_selection: json_column(r, 9)?,
        runtime_mode: text(10)?.as_str().into(),
        interaction_mode: text(11)?.as_str().into(),
        created_by: text(12)?.as_str().into(),
        creation_source: text(13)?.as_str().into(),
        created_at: text(14)?.into(),
        updated_at: text(15)?.into(),
        next_run_at: time(16)?,
        last_run_at: time(17)?,
        last_run_status: text(18)?.as_str().into(),
        last_run_error: r.get(19)?,
        run_count: u64::try_from(r.get::<_, i64>(20)?).unwrap_or(0),
        webhook,
        blocked_by_policy,
        precheck_command: r.get(24)?,
        precheck_timeout_secs: r
            .get::<_, Option<i64>>(25)?
            .and_then(|n| u64::try_from(n).ok()),
        missed_run_grace_minutes: r
            .get::<_, Option<i64>>(26)?
            .and_then(|n| u64::try_from(n).ok()),
        results_to: r.get::<_, Option<String>>(27)?.map(|to| to.as_str().into()),
        bot_id: r.get(28)?,
        may_use_plan: (r.get::<_, i64>(29)? == 1).then_some(true),
        id: id.into(),
    };
    Ok(StoredTask {
        task,
        schedule_json,
    })
}

fn find_stored(store: &Store, id: &str) -> Result<Option<StoredTask>, ScheduledTaskError> {
    store
        .db()
        .with(|c| {
            c.query_row(
                &format!("SELECT {COLUMNS} FROM scheduled_tasks WHERE task_id = ?1"),
                params![id],
                task_from_row,
            )
            .optional()
        })
        .map_err(|e| task_error_cause("Could not load schedule task.", Some(id), e))
}

pub fn find(store: &Store, id: &str) -> Result<Option<ScheduledTask>, ScheduledTaskError> {
    Ok(find_stored(store, id)?.map(|stored| stored.task))
}

fn load(store: &Store, id: &str) -> Result<ScheduledTask, ScheduledTaskError> {
    find(store, id)?.ok_or_else(|| task_error("Schedule task not found.", Some(id)))
}

/// A row of a listing: the task's id, and the task when its row can be read.
type ListedRow = (String, rusqlite::Result<StoredTask>);

fn listed_row(r: &Row<'_>) -> rusqlite::Result<ListedRow> {
    Ok((r.get(0)?, task_from_row(r)))
}

/// The tasks of a listing. A row that cannot be read (a schedule or a model
/// selection that is not one) is left out and logged, as a client leaves out
/// a task it cannot read: one such row does not hide the others, nor stop
/// the timer.
fn readable(rows: Vec<ListedRow>) -> Vec<ScheduledTask> {
    let mut tasks = Vec::with_capacity(rows.len());
    for (id, row) in rows {
        match row {
            Ok(stored) => tasks.push(stored.task),
            Err(error) => {
                tracing::warn!(task = %id, %error, "a scheduled task's row cannot be read; it is left out")
            }
        }
    }
    tasks
}

/// Oldest-created last; toggles and runs must not reorder rows under the pointer.
pub fn list(store: &Store) -> Result<Vec<ScheduledTask>, ScheduledTaskError> {
    store
        .db()
        .with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM scheduled_tasks ORDER BY created_at DESC, task_id ASC"
            ))?;
            let rows = st.query_map([], listed_row)?;
            rows.collect()
        })
        .map(readable)
        .map_err(|e| task_error_cause("Could not list schedule tasks.", None, e))
}

pub fn list_result(store: &Store) -> Result<ScheduledTaskList, ScheduledTaskError> {
    Ok(ScheduledTaskList {
        tasks: list(store)?.into(),
        time_zone: Some(time_zone_name()),
    })
}

/// A webhook task's URL token and signing secret, the secret read from the
/// secret store when the row names an entry there.
pub(crate) fn webhook_credentials(
    store: &Store,
    id: &str,
) -> Result<Option<(Option<String>, Option<String>)>, ScheduledTaskError> {
    let row: Option<(Option<String>, Option<String>, Option<String>)> = store
        .db()
        .with(|c| {
            c.query_row(
                "SELECT webhook_token, webhook_secret, webhook_secret_key FROM scheduled_tasks WHERE task_id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
        .map_err(|e| task_error_cause("Could not load schedule task.", Some(id), e))?;
    let Some((token, inline, key)) = row else {
        return Ok(None);
    };
    let secret = match (inline, key, store.userdata()) {
        (Some(inline), _, _) => Some(inline),
        (None, Some(key), Some(userdata)) => crate::secrets::server_secret(userdata, &key)
            .map_err(|e| task_error_cause("Could not read the webhook secret.", Some(id), e))?,
        _ => None,
    };
    Ok(Some((token, secret)))
}

/// Where a save puts a webhook task's signing secret: in the secret store,
/// written before the row that names it, for a store on a userdata folder;
/// in the row for a test's. Returns the row's `(webhook_secret, webhook_secret_key)`.
fn place_webhook_secret(
    store: &Store,
    id: &str,
    secret: Option<&str>,
) -> Result<(Option<String>, Option<String>), ScheduledTaskError> {
    let Some(userdata) = store.userdata() else {
        return Ok((secret.map(str::to_owned), None));
    };
    let name = crate::secrets::webhook_secret_name(id);
    let failed = |e| task_error_cause("Could not store the webhook secret.", Some(id), e);
    match secret {
        Some(secret) => {
            crate::secrets::set_server_secret(userdata, &name, secret).map_err(failed)?;
            Ok((None, Some(name)))
        }
        None => {
            crate::secrets::remove_server_secret(userdata, &name).map_err(failed)?;
            Ok((None, None))
        }
    }
}

/// Forgets the signing secrets of deleted tasks.
fn forget_webhook_secrets(store: &Store, ids: &[String]) {
    let Some(userdata) = store.userdata() else {
        return;
    };
    for id in ids {
        let name = crate::secrets::webhook_secret_name(id);
        if let Err(e) = crate::secrets::remove_server_secret(userdata, &name) {
            tracing::warn!(task = %id, "could not remove a deleted webhook task's secret: {e}");
        }
    }
}

/// Moves signing secrets that rows still hold in plain text (saved by an
/// older server) into the secret store; returns how many moved. Run at every
/// start: a secret that cannot be written stays in its row, and is moved next time.
fn move_webhook_secrets(store: &Store) -> usize {
    if store.userdata().is_none() {
        return 0;
    }
    let rows: Vec<(String, String)> = store
        .db()
        .with(|c| {
            let mut st = c.prepare(
                "SELECT task_id, webhook_secret FROM scheduled_tasks WHERE webhook_secret IS NOT NULL",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
        .unwrap_or_default();
    let mut moved = 0;
    for (id, secret) in rows {
        let placed = place_webhook_secret(store, &id, Some(&secret)).and_then(|(_, key)| {
            store
                .db()
                .with(|c| {
                    c.execute(
                        "UPDATE scheduled_tasks SET webhook_secret = NULL, webhook_secret_key = ?2
                         WHERE task_id = ?1 AND webhook_secret = ?3",
                        params![id, key, secret],
                    )
                })
                .map_err(|e| task_error_cause("Could not save schedule task.", Some(&id), e))
        });
        match placed {
            Ok(_) => moved += 1,
            Err(e) => {
                tracing::warn!(task = %id, "a webhook secret stays in its row: {}", e.written())
            }
        }
    }
    if moved > 0 {
        tracing::info!(moved, "moved webhook signing secrets into the secret store");
    }
    moved
}

fn new_webhook_token() -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(crate::util::random_bytes::<32>())
}

struct WebhookSave {
    token: Option<String>,
    secret: Option<String>,
    secret_changed: bool,
}

/// What a task has beyond its schedule and destination.
#[derive(Default)]
struct Extra {
    bot_id: Option<String>,
    precheck_command: Option<String>,
    precheck_timeout_secs: Option<u64>,
    missed_run_grace_minutes: Option<u64>,
    results_to: Option<ScheduledTaskResultsTo>,
    may_use_plan: bool,
}

/// What an upsert writes to a task's row. The table refuses a row without a
/// title, a prompt, a runtime mode or an interaction mode, which is how a
/// payload that leaves one out is turned down.
struct Draft {
    extra: Extra,
    id: String,
    title: Option<String>,
    prompt: Option<String>,
    enabled: bool,
    schedule: ScheduledTaskSchedule,
    project_id: String,
    thread_id: Option<String>,
    thread_mode: ScheduledTaskThreadMode,
    workspace_strategy: Option<WorkspaceStrategy>,
    model_selection: ModelSelection,
    runtime_mode: Option<RuntimeMode>,
    interaction_mode: Option<InteractionMode>,
    created_by: Actor,
    creation_source: CreationSource,
    created_at: WireTime,
    updated_at: WireTime,
    next_run_at: Option<WireTime>,
    last_run_at: Option<WireTime>,
    last_run_status: ScheduledTaskRunStatus,
    last_run_error: Option<String>,
    run_count: u64,
}

impl Draft {
    /// The task as saved, for a save whose row is gone again before it is
    /// read back; `None` for a draft the table would have refused.
    fn into_task(self) -> Option<ScheduledTask> {
        let blocked_by_policy = policy_block(&self.schedule);
        Some(ScheduledTask {
            id: self.id.into(),
            title: self.title?,
            prompt: self.prompt?,
            enabled: self.enabled,
            schedule: self.schedule,
            project_id: self.project_id.into(),
            thread_id: self.thread_id.map(Into::into),
            thread_mode: Some(self.thread_mode),
            workspace_strategy: self
                .workspace_strategy
                .unwrap_or(WorkspaceStrategy::Root { branch: None }),
            model_selection: self.model_selection,
            runtime_mode: self.runtime_mode?,
            interaction_mode: self.interaction_mode?,
            created_by: self.created_by,
            creation_source: self.creation_source,
            created_at: self.created_at,
            updated_at: self.updated_at,
            next_run_at: self.next_run_at,
            last_run_at: self.last_run_at,
            last_run_status: self.last_run_status,
            last_run_error: self.last_run_error,
            run_count: self.run_count,
            blocked_by_policy,
            webhook: None,
            bot_id: self.extra.bot_id,
            precheck_command: self.extra.precheck_command,
            precheck_timeout_secs: self.extra.precheck_timeout_secs,
            missed_run_grace_minutes: self.extra.missed_run_grace_minutes,
            results_to: self.extra.results_to,
            may_use_plan: self.extra.may_use_plan.then_some(true),
        })
    }
}

/// A record as the JSON text a column holds.
fn json_text(record: &impl Serialize) -> rusqlite::Result<String> {
    serde_json::to_string(record).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// `saveTask`: settings saves never touch run-state columns, and an edit that
/// keeps the schedule keeps a `next_run_at` a finishing run moved meanwhile.
/// `kept_schedule` is the stored schedule's JSON when the edit keeps it.
fn save(
    store: &Store,
    task: &Draft,
    require_existing: bool,
    kept_schedule: Option<&str>,
    webhook: &WebhookSave,
) -> Result<(), ScheduledTaskError> {
    let id = task.id.as_str();
    let (column_secret, secret_key) = if webhook.secret_changed {
        place_webhook_secret(store, id, webhook.secret.as_deref())?
    } else {
        (None, None)
    };
    let saved = store
        .db()
        .with(|c| {
            c.query_row(
                "INSERT INTO scheduled_tasks (task_id, title, prompt, enabled, schedule_json, project_id, thread_id, thread_mode,
                    workspace_strategy_json, model_selection_json, runtime_mode, interaction_mode, created_by, creation_source,
                    created_at, updated_at, next_run_at, last_run_at, last_run_status, last_run_error, run_count,
                    webhook_token, webhook_secret, webhook_secret_key,
                    precheck_command, precheck_timeout_secs, missed_run_grace_minutes, results_to, bot_id, may_use_plan)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?27, ?28, ?29, ?30, ?31, ?32, ?33
                 WHERE ?24 = 0 OR EXISTS (SELECT 1 FROM scheduled_tasks WHERE task_id = ?1)
                 ON CONFLICT (task_id) DO UPDATE SET
                    title = excluded.title, prompt = excluded.prompt, enabled = excluded.enabled,
                    schedule_json = excluded.schedule_json, project_id = excluded.project_id,
                    thread_id = CASE
                      WHEN excluded.thread_mode = 'new_thread' THEN NULL
                      WHEN excluded.project_id != scheduled_tasks.project_id THEN excluded.thread_id
                      ELSE COALESCE(excluded.thread_id, scheduled_tasks.thread_id) END,
                    thread_mode = excluded.thread_mode,
                    workspace_strategy_json = excluded.workspace_strategy_json,
                    model_selection_json = excluded.model_selection_json,
                    runtime_mode = excluded.runtime_mode, interaction_mode = excluded.interaction_mode,
                    creation_source = excluded.creation_source, updated_at = excluded.updated_at,
                    next_run_at = CASE
                      WHEN ?25 IS NOT NULL AND scheduled_tasks.schedule_json IN (excluded.schedule_json, ?25)
                        AND scheduled_tasks.enabled = excluded.enabled
                      THEN scheduled_tasks.next_run_at ELSE excluded.next_run_at END,
                    webhook_token = CASE
                      WHEN excluded.webhook_token IS NULL THEN NULL
                      ELSE COALESCE(scheduled_tasks.webhook_token, excluded.webhook_token) END,
                    webhook_secret = CASE WHEN ?26 = 1 THEN excluded.webhook_secret ELSE scheduled_tasks.webhook_secret END,
                    webhook_secret_key = CASE WHEN ?26 = 1 THEN excluded.webhook_secret_key ELSE scheduled_tasks.webhook_secret_key END,
                    precheck_command = excluded.precheck_command,
                    precheck_timeout_secs = excluded.precheck_timeout_secs,
                    missed_run_grace_minutes = excluded.missed_run_grace_minutes,
                    results_to = excluded.results_to, bot_id = excluded.bot_id,
                    may_use_plan = excluded.may_use_plan
                 RETURNING task_id",
                params![
                    id,
                    task.title,
                    task.prompt,
                    task.enabled,
                    json_text(&task.schedule)?,
                    task.project_id,
                    task.thread_id,
                    task.thread_mode.as_str(),
                    json_text(&task.workspace_strategy)?,
                    json_text(&task.model_selection)?,
                    task.runtime_mode.as_ref().map(RuntimeMode::as_str),
                    task.interaction_mode.as_ref().map(InteractionMode::as_str),
                    task.created_by.as_str(),
                    task.creation_source.as_str(),
                    task.created_at.as_str(),
                    task.updated_at.as_str(),
                    task.next_run_at.as_ref().map(WireTime::as_str),
                    task.last_run_at.as_ref().map(WireTime::as_str),
                    task.last_run_status.as_str(),
                    task.last_run_error,
                    i64::try_from(task.run_count).unwrap_or(i64::MAX),
                    webhook.token,
                    column_secret,
                    require_existing,
                    kept_schedule,
                    webhook.secret_changed,
                    secret_key,
                    task.extra.precheck_command,
                    task.extra.precheck_timeout_secs.and_then(|n| i64::try_from(n).ok()),
                    task.extra.missed_run_grace_minutes.and_then(|n| i64::try_from(n).ok()),
                    task.extra.results_to.as_ref().map(ScheduledTaskResultsTo::as_str),
                    task.extra.bot_id,
                    task.extra.may_use_plan,
                ],
                |r| r.get::<_, String>(0),
            )
            .optional()
        })
        .map_err(|e| task_error_cause("Could not save schedule task.", Some(id), e))?;
    if saved.is_none() && webhook.secret_changed && webhook.secret.is_some() {
        // No row names the secret just written.
        forget_webhook_secrets(store, &[id.to_owned()]);
    }
    saved
        .map(|_| ())
        .ok_or_else(|| task_error("Schedule task not found.", Some(id)))
}

/// A setting as sent, else as stored.
fn kept<T>(
    sent: Option<Option<T>>,
    prior: Option<&ScheduledTask>,
    stored: impl Fn(&ScheduledTask) -> Option<T>,
) -> Option<T> {
    sent.unwrap_or_else(|| prior.and_then(stored))
}

/// The pull request events a task can run on.
pub const PR_EVENTS: [&str; 7] = [
    "pr_opened",
    "pr_merged",
    "ci_failed",
    "ci_passed",
    "changes_requested",
    "approved",
    "review_requested",
];

fn checked_event(event: EventSchedule, id: &str) -> Result<EventSchedule, ScheduledTaskError> {
    if event.source != "pr" {
        return Err(task_error(
            "Only pull request events (`pr`) can start a task; use a webhook for anything else.",
            Some(id),
        ));
    }
    if event.events.is_empty()
        || event
            .events
            .iter()
            .any(|e| !PR_EVENTS.contains(&e.as_str()))
    {
        return Err(task_error(
            &format!("Pick at least one event of: {}.", PR_EVENTS.join(", ")),
            Some(id),
        ));
    }
    Ok(event)
}

/// `resolveThreadMode`: clients that predate thread modes send none.
fn resolve_thread_mode(
    sent: Option<ScheduledTaskThreadMode>,
    thread_sent: bool,
    existing: Option<&ScheduledTask>,
) -> ScheduledTaskThreadMode {
    if let Some(mode) = sent {
        return mode;
    }
    let stored = existing
        .map(thread_mode)
        .unwrap_or(ScheduledTaskThreadMode::NewThread);
    if stored == ScheduledTaskThreadMode::NewThread && thread_sent {
        ScheduledTaskThreadMode::Continue
    } else {
        stored
    }
}

/// The launch of the thread an occurrence of `task` starts.
fn occurrence_launch(
    task: &ScheduledTask,
    command_id: &str,
    message_id: &str,
) -> ThreadLaunchInput {
    ThreadLaunchInput {
        command_id: command_id.into(),
        creation_source: Some(task.creation_source.clone()),
        thread_id: None,
        reuse_existing_thread: None,
        project_id: task.project_id.clone(),
        title: task.title.clone(),
        generate_title: None,
        model_selection: task.model_selection.clone(),
        runtime_mode: task.runtime_mode.clone(),
        interaction_mode: task.interaction_mode.clone(),
        workspace_strategy: task.workspace_strategy.clone(),
        initial_message: Some(InitialMessage {
            message_id: Some(message_id.into()),
            text: task.prompt.clone(),
            context: None,
            attachments: vec![],
            output_schema: None,
        }),
        issue: None,
        created_by: Some(task.created_by.clone()),
        delegated_from: None,
    }
}

/// The message an occurrence of `task` sends to the thread it is bound to.
fn occurrence_message(
    task: &ScheduledTask,
    command_id: &str,
    thread_id: &str,
    message_id: &str,
) -> MessageDispatch {
    MessageDispatch::new(
        command_id,
        thread_id,
        message_id,
        task.prompt.clone(),
        task.created_by.clone(),
        task.creation_source.clone(),
    )
}

/// `scheduledTaskThreadMode`.
fn thread_mode(task: &ScheduledTask) -> ScheduledTaskThreadMode {
    let bound = if task.thread_id.is_none() {
        ScheduledTaskThreadMode::NewThread
    } else {
        ScheduledTaskThreadMode::Continue
    };
    task.thread_mode.clone().unwrap_or(bound)
}

fn require_destination_thread(
    store: &Store,
    thread_id: &str,
    project_id: &str,
    task_id: &str,
) -> Result<(), ScheduledTaskError> {
    let thread = store.app_thread(thread_id).map_err(|e| {
        task_error_cause("Could not read the destination thread.", Some(task_id), e)
    })?;
    let Some(thread) = thread.filter(|t| t.deleted_at.is_none()) else {
        return Err(task_error("That thread no longer exists.", Some(task_id)));
    };
    if thread.archived_at.is_some() {
        return Err(task_error(
            "That thread is archived. Unarchive it or pick another destination.",
            Some(task_id),
        ));
    }
    if thread.project_id.as_str() != project_id {
        return Err(task_error(
            "That thread belongs to a different project.",
            Some(task_id),
        ));
    }
    Ok(())
}

/// A webhook schedule as stored: the header lower-cased, the secret left
/// out, and what the upsert did not send taken from the stored schedule.
fn normalize_webhook(sent: WebhookUpsert, prior: Option<&WebhookSchedule>) -> WebhookSchedule {
    let signature = sent.signature.map(|s| WebhookSignature {
        header: s.header.unwrap_or_default().to_lowercase(),
        encoding: s.encoding,
        prefix: s.prefix,
    });
    let dedupe = match sent.dedupe {
        Some(dedupe) => dedupe,
        None => prior.and_then(|p| p.dedupe.clone()),
    };
    // Omitted keeps the stored filters.
    let filters = sent
        .filters
        .or_else(|| prior.and_then(|p| p.filters.clone()))
        .filter(|f| !f.is_empty());
    WebhookSchedule {
        signature,
        max_delivery_age_minutes: Some(sent.max_delivery_age_minutes),
        dedupe,
        filters,
    }
}

/// A one-time schedule as stored: its run in UTC (a `runAt` that is no time stays as sent).
fn normalize_once(sent: OnceSchedule) -> OnceSchedule {
    match run_at(&sent) {
        Some(at) => OnceSchedule {
            run_at: iso(at).into(),
        },
        None => sent,
    }
}

/// A zone as stored: trimmed, left out when empty, refused when unknown.
fn checked_zone(name: Option<String>, id: &str) -> Result<Option<String>, ScheduledTaskError> {
    let Some(name) = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    crate::cron::zone(Some(&name)).map_err(|e| task_error(&e, Some(id)))?;
    Ok(Some(name))
}

/// A cron schedule as stored: its fields one space apart, checked, its zone known.
fn normalize_cron(
    sent: domovoi_model::typed::CronSchedule,
    id: &str,
) -> Result<domovoi_model::typed::CronSchedule, ScheduledTaskError> {
    let expression = sent
        .expression
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cron = crate::cron::Cron::parse(&expression).map_err(|e| {
        task_error(
            &format!("That cron expression is not valid: {e}."),
            Some(id),
        )
    })?;
    let time_zone = checked_zone(sent.time_zone, id)?;
    let zone = crate::cron::zone(time_zone.as_deref()).map_err(|e| task_error(&e, Some(id)))?;
    if cron.next_after(Timestamp::now(), &zone).is_none() {
        return Err(task_error(
            "That cron expression never runs (no matching day in the next four years).",
            Some(id),
        ));
    }
    Ok(domovoi_model::typed::CronSchedule {
        expression,
        time_zone,
    })
}

/// `upsert`.
pub fn upsert(
    store: &Store,
    input: UpsertInput,
    now: &Zoned,
) -> Result<ScheduledTask, ScheduledTaskError> {
    let id = match (input.id, input.command_id) {
        (Some(id), _) => id,
        (None, Some(c)) => format!("scheduled-task:{c}"),
        (None, None) => format!("scheduled-task:{}", crate::util::new_uuid()),
    };
    let existing = find_stored(store, &id)?;
    let prior = existing.as_ref().map(|stored| &stored.task);
    let prior_thread = prior
        .and_then(|t| t.thread_id.as_ref())
        .map(|thread| thread.as_str());
    let mode = resolve_thread_mode(input.thread_mode, input.thread_id.is_some(), prior);
    let bot_id = kept(input.bot_id, prior, |t| t.bot_id.clone());
    // A bot's task lives in the bot's workspace, whatever project was sent.
    let workspace = match &bot_id {
        Some(bot) => Some(
            crate::bots::get(store, bot)
                .and_then(|bot| crate::bots::workspace::ensure(store, &bot))
                .map_err(|e| task_error(&e.message, Some(&id)))?,
        ),
        None => None,
    };
    let in_workspace = workspace.is_some();
    let project_id = workspace.or(input.project_id).unwrap_or_default();
    // Taken off its bot, a task needs a project of the person's own.
    if !in_workspace
        && store
            .get_project(&project_id)
            .is_ok_and(|p| p.is_some_and(|p| p.bot_id.is_some()))
    {
        return Err(task_error("Choose a project.", Some(&id)));
    }
    let kept_thread = input.thread_id.or_else(|| prior_thread.map(str::to_owned));
    // A bound thread belongs to its project, so moving the task leaves it for a new one.
    let moved_off_thread = prior.is_some_and(|t| {
        t.project_id.as_str() != project_id && kept_thread.as_deref() == prior_thread
    });
    let thread_id = if mode == ScheduledTaskThreadMode::NewThread || moved_off_thread {
        None
    } else {
        kept_thread
    };
    if let Some(tid) = &thread_id {
        if prior_thread != Some(tid.as_str()) {
            require_destination_thread(store, tid, &project_id, &id)?;
        }
    }
    let enabled = input.enabled == Some(true);
    // A webhook task the policy blocks can still be saved while it is off.
    if let (UpsertSchedule::Webhook(_), true, Some(block)) = (
        &input.schedule,
        enabled,
        crate::policy::current().webhook_block(),
    ) {
        return Err(task_error(
            &block,
            existing.is_some().then_some(id.as_str()),
        ));
    }
    let (schedule, webhook) = match input.schedule {
        UpsertSchedule::Webhook(sent) => {
            let creds = if existing.is_some() {
                webhook_credentials(store, &id)?
            } else {
                None
            };
            let (old_token, old_secret) = creds.unwrap_or((None, None));
            let spent = match sent
                .signature
                .as_ref()
                .and_then(|s| s.secret_ref.as_deref())
            {
                None => None,
                Some(secret_ref) => {
                    let gone = || {
                        task_error(
                            "That secret request is no longer available. Ask for the secret again.",
                            Some(&id),
                        )
                    };
                    let userdata = crate::state::STATE
                        .get()
                        .map(|state| state.paths.userdata.clone())
                        .ok_or_else(gone)?;
                    let value =
                        crate::secrets::requests::consume(&userdata, secret_ref, &project_id)
                            .map_err(|refused| task_error(refused.message(), Some(&id)))?;
                    Some(value)
                }
            };
            let provided = spent.or_else(|| sent.signature.as_ref().and_then(|s| s.secret.clone()));
            let has_signature = sent.signature.is_some();
            let secret = if has_signature {
                provided.clone().or(old_secret)
            } else {
                None
            };
            if has_signature && secret.is_none() {
                return Err(task_error(
                    "A webhook signature check needs a signing secret.",
                    Some(&id),
                ));
            }
            let save = WebhookSave {
                token: Some(old_token.unwrap_or_else(new_webhook_token)),
                secret,
                secret_changed: !has_signature || provided.is_some() || existing.is_none(),
            };
            let stored = prior.and_then(|t| match &t.schedule {
                ScheduledTaskSchedule::Webhook(stored) => Some(stored),
                _ => None,
            });
            (
                ScheduledTaskSchedule::Webhook(normalize_webhook(sent, stored)),
                save,
            )
        }
        UpsertSchedule::Other(sent) => {
            let schedule = match sent {
                ScheduledTaskSchedule::Once(once) => {
                    ScheduledTaskSchedule::Once(normalize_once(once))
                }
                ScheduledTaskSchedule::Cron(cron) => {
                    ScheduledTaskSchedule::Cron(normalize_cron(cron, &id)?)
                }
                ScheduledTaskSchedule::Event(event) => {
                    if let Some(bot) = bot_id.as_deref().filter(|_| enabled)
                        && crate::bots::get(store, bot).is_ok_and(|bot| bot.project_id.is_none())
                    {
                        return Err(task_error(
                            "Link the bot to a project first: its pull requests are what this waits for.",
                            Some(&id),
                        ));
                    }
                    ScheduledTaskSchedule::Event(checked_event(event, &id)?)
                }
                ScheduledTaskSchedule::FixedTime(mut fixed) => {
                    fixed.time_zone = checked_zone(fixed.time_zone, &id)?;
                    ScheduledTaskSchedule::FixedTime(fixed)
                }
                other => other,
            };
            (
                schedule,
                WebhookSave {
                    token: None,
                    secret: None,
                    secret_changed: true,
                },
            )
        }
    };
    let unchanged = existing.as_ref().filter(|stored| {
        stored.task.enabled == enabled && is_same_schedule(&stored.task.schedule, &schedule)
    });
    if unchanged.is_none()
        && enabled
        && matches!(schedule, ScheduledTaskSchedule::Once(_))
        && next_run_at(true, &schedule, now).is_none()
    {
        return Err(task_error(
            "The run time has passed. Pick a time in the future.",
            Some(&id),
        ));
    }
    let extra = Extra {
        bot_id,
        precheck_command: kept(input.precheck_command, prior, |t| {
            t.precheck_command.clone()
        })
        .filter(|command| !command.trim().is_empty()),
        precheck_timeout_secs: kept(input.precheck_timeout_secs, prior, |t| {
            t.precheck_timeout_secs
        })
        .map(|secs| secs.clamp(1, MAX_PRECHECK_SECS)),
        missed_run_grace_minutes: kept(input.missed_run_grace_minutes, prior, |t| {
            t.missed_run_grace_minutes
        }),
        results_to: kept(input.results_to, prior, |t| t.results_to.clone()),
        may_use_plan: if input.by_agent {
            // The person let the task as it was use their plan.
            prior.is_some_and(|t| {
                t.may_use_plan == Some(true)
                    && input.prompt.as_deref() == Some(t.prompt.as_str())
                    && is_same_schedule(&t.schedule, &schedule)
                    && input.model_selection == t.model_selection
            })
        } else {
            input
                .may_use_plan
                .unwrap_or_else(|| prior.is_some_and(|t| t.may_use_plan == Some(true)))
        },
    };
    if extra.bot_id.is_none()
        && matches!(
            extra.results_to,
            Some(ScheduledTaskResultsTo::BotChat | ScheduledTaskResultsTo::OwnerInbox)
        )
    {
        return Err(task_error(
            "Only a bot's task can send its results there.",
            Some(&id),
        ));
    }
    let ts = WireTime::from(iso(now.timestamp()));
    let draft = Draft {
        extra,
        title: input.title,
        prompt: input.prompt,
        enabled,
        next_run_at: match unchanged {
            Some(stored) => stored.task.next_run_at.clone(),
            None => next_run_at(enabled, &schedule, now).map(WireTime::from),
        },
        schedule,
        project_id,
        thread_id,
        thread_mode: mode,
        workspace_strategy: if in_workspace {
            Some(WorkspaceStrategy::Root { branch: None })
        } else {
            input.workspace_strategy
        },
        model_selection: input.model_selection,
        runtime_mode: input.runtime_mode,
        interaction_mode: input.interaction_mode,
        created_by: prior
            .map(|t| t.created_by.clone())
            .unwrap_or_else(|| input.created_by.unwrap_or(Actor::User)),
        creation_source: prior
            .map(|t| t.creation_source.clone())
            .unwrap_or_else(|| input.creation_source.unwrap_or(CreationSource::Web)),
        created_at: prior.map_or_else(|| ts.clone(), |t| t.created_at.clone()),
        updated_at: ts,
        last_run_at: prior.and_then(|t| t.last_run_at.clone()),
        last_run_status: prior.map_or(ScheduledTaskRunStatus::Never, |t| t.last_run_status.clone()),
        last_run_error: prior.and_then(|t| t.last_run_error.clone()),
        run_count: prior.map_or(0, |t| t.run_count),
        id,
    };
    save(
        store,
        &draft,
        input.require_existing == Some(true),
        unchanged.map(|stored| stored.schedule_json.as_str()),
        &webhook,
    )?;
    match find(store, &draft.id)? {
        Some(saved) => Ok(saved),
        None => {
            let id = draft.id.clone();
            draft
                .into_task()
                .ok_or_else(|| task_error("Schedule task not found.", Some(&id)))
        }
    }
}

/// `setEnabled`.
pub fn set_enabled(
    store: &Store,
    id: &str,
    enabled: bool,
    now: &Zoned,
) -> Result<(ScheduledTask, bool), ScheduledTaskError> {
    let existing = load(store, id)?;
    if existing.enabled == enabled {
        return Ok((existing, false));
    }
    // A webhook task the policy blocks can still be edited while it is off.
    if let Some(block) = existing.blocked_by_policy.as_deref().filter(|_| enabled) {
        return Err(task_error(block, Some(id)));
    }
    let next = next_run_at(enabled, &existing.schedule, now);
    if enabled && matches!(existing.schedule, ScheduledTaskSchedule::Once(_)) && next.is_none() {
        return Err(task_error(
            "The run time has passed. Pick a time in the future.",
            Some(id),
        ));
    }
    let ts = iso(now.timestamp());
    let updated = store
        .db()
        .with(|c| {
            c.query_row(
                "UPDATE scheduled_tasks SET enabled = ?2, next_run_at = ?3, updated_at = ?4 WHERE task_id = ?1 RETURNING task_id",
                params![id, enabled, next, ts],
                |r| r.get::<_, String>(0),
            )
            .optional()
        })
        .map_err(|e| task_error_cause("Could not update schedule task.", Some(id), e))?;
    if updated.is_none() {
        return Err(task_error("Schedule task not found.", Some(id)));
    }
    let task = ScheduledTask {
        enabled,
        next_run_at: next.map(WireTime::from),
        updated_at: ts.into(),
        ..existing
    };
    Ok((task, true))
}

/// The tables that keep a task's run history and a webhook task's
/// deliveries, replay keys and open coalesce windows, by `task_id`.
const TASK_TABLES: [&str; 4] = [
    "scheduled_task_runs",
    "scheduled_task_webhook_deliveries",
    "scheduled_task_webhook_replay_keys",
    "scheduled_task_webhook_pending",
];

/// Deletes the tasks `which` selects (a `WHERE` on `scheduled_tasks`, with
/// `?1`), their webhook rows with them; returns their ids.
fn delete_where(
    c: &mut rusqlite::Connection,
    which: &str,
    arg: &str,
) -> rusqlite::Result<Vec<String>> {
    let tx = c.transaction()?;
    for table in TASK_TABLES {
        tx.execute(&format!("DELETE FROM {table} WHERE task_id IN (SELECT task_id FROM scheduled_tasks WHERE {which})"), params![arg])?;
    }
    let ids = {
        let mut st = tx.prepare(&format!(
            "DELETE FROM scheduled_tasks WHERE {which} RETURNING task_id"
        ))?;
        st.query_map(params![arg], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.commit()?;
    Ok(ids)
}

pub fn delete(store: &Store, id: &str) -> Result<(), ScheduledTaskError> {
    store
        .db()
        .with(|c| delete_where(c, "task_id = ?1", id))
        .map(|ids| forget_webhook_secrets(store, &ids))
        .map_err(|e| task_error_cause("Could not delete schedule task.", Some(id), e))
}

/// `deleteForThread`: a deleted thread takes the tasks still bound to it
/// along, as t3code's thread deletion does; returns how many went.
pub fn delete_for_thread(store: &Store, thread_id: &str) -> usize {
    match store
        .db()
        .with(|c| delete_where(c, "thread_id = ?1", thread_id))
    {
        Ok(ids) => {
            forget_webhook_secrets(store, &ids);
            if !ids.is_empty() {
                tracing::info!(%thread_id, tasks = ?ids, "deleted the scheduled tasks of a deleted thread");
                notify_service();
            }
            ids.len()
        }
        Err(e) => {
            tracing::warn!(%thread_id, "could not delete the scheduled tasks of a deleted thread: {e}");
            0
        }
    }
}

/// `moveThreadTasks`: a thread that moved to another project (scratch
/// promotion) takes the tasks bound to it along.
pub fn move_thread_tasks(store: &Store, thread_id: &str, project_id: &str) {
    let moved = store.db().with(|c| {
        c.execute(
            "UPDATE scheduled_tasks SET project_id = ?2, updated_at = ?3 WHERE thread_id = ?1 AND project_id != ?2",
            params![thread_id, project_id, iso(local_now().timestamp())],
        )
    });
    match moved {
        Ok(0) => {}
        Ok(_) => notify_service(),
        Err(e) => {
            tracing::warn!(%thread_id, %project_id, "could not move a thread's scheduled tasks: {e}")
        }
    }
}

/// Moves a bot's tasks into its workspace. One bound to a thread elsewhere
/// starts new threads from here on.
pub fn move_bot_tasks(store: &Store, bot: &str, project_id: &str) {
    let stays = |thread: &str| {
        store
            .app_thread(thread)
            .ok()
            .flatten()
            .is_some_and(|t| t.project_id.as_str() == project_id)
    };
    let outside: rusqlite::Result<Vec<(String, Option<String>)>> = store.db().with(|c| {
        c.prepare(
            "SELECT task_id, thread_id FROM scheduled_tasks WHERE bot_id = ?1 AND project_id != ?2",
        )?
        .query_map(params![bot, project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    });
    let moved = outside.and_then(|tasks| {
        let tasks: Vec<_> = tasks
            .into_iter()
            .map(|(task, thread)| (task, thread.filter(|thread| stays(thread))))
            .collect();
        store.db().with(|c| {
            for (task, thread) in &tasks {
                c.execute(
                    "UPDATE scheduled_tasks SET project_id = ?2, workspace_strategy_json = '{\"type\":\"root\"}',
                       thread_id = ?3, updated_at = ?4 WHERE task_id = ?1",
                    params![task, project_id, thread, iso(local_now().timestamp())],
                )?;
            }
            Ok(tasks.len())
        })
    });
    match moved {
        Ok(0) => {}
        Ok(count) => {
            tracing::info!(%bot, count, "moved a bot's automations to its workspace");
            notify_service();
        }
        Err(e) => tracing::warn!(%bot, "could not move a bot's scheduled tasks: {e}"),
    }
}

/// Tells the service (when it runs) that the stored tasks changed.
fn notify_service() {
    if let Some(service) = SERVICE.get() {
        service.notify_changed();
    }
}

/// Tasks bound to threads deleted before their tasks went along with them
/// (by a server older than that) are deleted at startup; returns how many.
fn sweep_deleted_threads(store: &Store) -> usize {
    let threads: Vec<String> = store
        .db()
        .with(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT thread_id FROM scheduled_tasks WHERE thread_id IS NOT NULL",
            )?;
            st.query_map([], |r| r.get::<_, String>(0))?.collect()
        })
        .unwrap_or_default();
    threads
        .iter()
        .filter(|tid| {
            matches!(store.app_thread(tid), Ok(None))
                || store
                    .app_thread(tid)
                    .ok()
                    .flatten()
                    .is_some_and(|t| t.deleted_at.is_some())
        })
        .map(|tid| delete_for_thread(store, tid))
        .sum()
}

// ---- run history (Domovoi's own: t3code keeps only a task's last run) ----

/// How many runs each task keeps.
const RUNS_KEPT: i64 = 50;

/// A task's run as `scheduledTasks.listRuns` answers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRun {
    pub task_id: String,
    pub started_at: String,
    /// `scheduled`, `manual` or `webhook`.
    pub trigger: String,
    pub thread_id: Option<String>,
    /// `queued`, `running`, `waiting` (on an approval or a question),
    /// `completed`, `stopped` or `failed` as the run in its thread is now;
    /// `sent` when that run is not found; `failed` when it did not start;
    /// `skipped` when the last one still waited in its thread.
    pub status: String,
    pub error: Option<String>,
}

/// A run as the history keeps it: `key` is its message id (or, for a run
/// refused before it started, one of its own).
struct HistoryEntry<'a> {
    key: &'a str,
    /// `sent`, `failed` or `skipped`; a sent run's state is read from its thread.
    status: &'a str,
    task_id: &'a str,
    started_iso: &'a str,
    trigger: Trigger,
    thread_id: Option<&'a str>,
    message_id: Option<&'a str>,
    error: Option<&'a str>,
}

/// Keeps a run in the task's history (and only the last `RUNS_KEPT`).
fn record_history(store: &Store, run: &HistoryEntry<'_>) {
    let task_id = run.task_id;
    let status = run.status;
    let written = store.db().with(|c| {
        c.execute(
            "INSERT OR REPLACE INTO scheduled_task_runs VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![run.key, task_id, run.started_iso, run.trigger.as_str(), run.thread_id, run.message_id, status, run.error],
        )?;
        c.execute(
            "DELETE FROM scheduled_task_runs WHERE task_id = ?1 AND run_key NOT IN
               (SELECT run_key FROM scheduled_task_runs WHERE task_id = ?1 ORDER BY started_at DESC LIMIT ?2)",
            params![task_id, RUNS_KEPT],
        )
    });
    if let Err(e) = written {
        tracing::warn!(task = task_id, "could not keep a scheduled task's run: {e}");
    }
}

/// What a run in a thread is doing, as the history names it.
fn run_state(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Preparing | RunStatus::Queued => "queued",
        RunStatus::Starting | RunStatus::Running => "running",
        // On an approval or a question: someone has to answer.
        RunStatus::Waiting => "waiting",
        RunStatus::Completed => "completed",
        RunStatus::Failed => "failed",
        RunStatus::Interrupted | RunStatus::Cancelled | RunStatus::RolledBack => "stopped",
        RunStatus::Other(_) => "sent",
    }
}

/// `scheduledTasks.listRuns`: a task's runs, newest first; without a task,
/// every task's latest run. A run sent to a thread says what it is doing now.
pub fn list_runs(
    store: &Store,
    task_id: Option<&str>,
    limit: u32,
) -> Result<Vec<TaskRun>, ScheduledTaskError> {
    let rows: Vec<(TaskRun, Option<String>)> = store
        .db()
        .with(|c| {
            let read = |r: &Row<'_>| {
                Ok((
                    TaskRun { task_id: r.get(0)?, started_at: r.get(1)?, trigger: r.get(2)?, thread_id: r.get(3)?, status: r.get(5)?, error: r.get(6)? },
                    r.get::<_, Option<String>>(4)?,
                ))
            };
            const FIELDS: &str = "task_id, started_at, trigger, thread_id, message_id, status, error";
            match task_id {
                Some(id) => {
                    let mut st = c.prepare(&format!("SELECT {FIELDS} FROM scheduled_task_runs WHERE task_id = ?1 ORDER BY started_at DESC LIMIT ?2"))?;
                    st.query_map(params![id, limit], read)?.collect()
                }
                None => {
                    let mut st = c.prepare(&format!(
                        "SELECT {FIELDS} FROM scheduled_task_runs r WHERE started_at = (SELECT MAX(started_at) FROM scheduled_task_runs WHERE task_id = r.task_id)
                         ORDER BY started_at DESC"
                    ))?;
                    st.query_map([], read)?.collect()
                }
            }
        })
        .map_err(|e| task_error_cause("Could not read the task's runs.", task_id, e))?;
    // Each thread's runs are read once.
    let mut threads: std::collections::HashMap<String, Vec<Run>> = std::collections::HashMap::new();
    Ok(rows
        .into_iter()
        .map(|(mut run, message_id)| {
            if let (Some(tid), Some(message), "sent") =
                (run.thread_id.clone(), message_id, run.status.as_str())
            {
                let runs = threads.entry(tid.clone()).or_insert_with(|| {
                    store
                        .records::<Run>(&tid)
                        .map(|runs| runs.into_iter().map(|r| (*r).clone()).collect())
                        .unwrap_or_default()
                });
                if let Some(found) = runs.iter().find(|r| r.user_message_id.as_str() == message) {
                    run.status = run_state(&found.status).to_owned();
                }
            }
            run
        })
        .collect())
}

/// `rotateWebhookToken`.
pub fn rotate_webhook_token(
    store: &Store,
    id: &str,
    now: &Zoned,
) -> Result<ScheduledTask, ScheduledTaskError> {
    let task = load(store, id)?;
    if !matches!(task.schedule, ScheduledTaskSchedule::Webhook(_)) {
        return Err(task_error("Only webhook tasks have a URL token.", Some(id)));
    }
    let updated = store
        .db()
        .with(|c| {
            c.query_row(
                "UPDATE scheduled_tasks SET webhook_token = ?3, updated_at = ?4 WHERE task_id = ?1 AND created_at = ?2 RETURNING task_id",
                params![id, task.created_at.as_str(), new_webhook_token(), iso(now.timestamp())],
                |r| r.get::<_, String>(0),
            )
            .optional()
        })
        .map_err(|e| task_error_cause("Could not rotate webhook token.", Some(id), e))?;
    if updated.is_none() {
        return Err(task_error(
            "Schedule task was deleted or replaced.",
            Some(id),
        ));
    }
    load(store, id)
}

/// Enabled tasks whose run is due and not already running, soonest first.
///
/// A due row that cannot be read is taken off the timer: it can never run,
/// and left due it would have the timer look again at once, without end.
fn due_tasks(store: &Store, now: &Zoned) -> Result<Vec<ScheduledTask>, ScheduledTaskError> {
    let now_iso = iso(now.timestamp());
    let rows: Vec<ListedRow> = store
        .db()
        .with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM scheduled_tasks WHERE enabled = 1 AND next_run_at IS NOT NULL
                   AND next_run_at <= ?1 AND last_run_status <> 'running' ORDER BY next_run_at ASC, task_id ASC"
            ))?;
            let rows = st.query_map(params![now_iso], listed_row)?;
            rows.collect()
        })
        .map_err(|e| task_error_cause("Could not list schedule tasks.", None, e))?;
    for (id, _) in rows.iter().filter(|(_, row)| row.is_err()) {
        let _ = store.db().with(|c| {
            c.execute(
                "UPDATE scheduled_tasks SET next_run_at = NULL WHERE task_id = ?1",
                params![id],
            )
        });
    }
    Ok(readable(rows))
}

fn earliest_next_run(store: &Store) -> Option<Timestamp> {
    let next: Option<String> = store
        .db()
        .with(|c| {
            c.query_row(
                "SELECT MIN(next_run_at) FROM scheduled_tasks WHERE enabled = 1 AND next_run_at IS NOT NULL AND last_run_status <> 'running'",
                [],
                |r| r.get(0),
            )
        })
        .ok()
        .flatten();
    next.and_then(|s| s.parse().ok())
}

/// Moves a skipped occurrence on; a stale snapshot (the row moved since) is left alone.
fn reschedule_missed(
    store: &Store,
    task: &ScheduledTask,
    now: &Zoned,
    run_error: Option<&str>,
) -> Result<bool, ScheduledTaskError> {
    let next = next_run_at(task.enabled, &task.schedule, now);
    let id = task.id.as_str();
    let n = store
        .db()
        .with(|c| {
            c.execute(
                "UPDATE scheduled_tasks SET next_run_at = ?2, updated_at = ?3,
                   last_run_status = CASE WHEN ?6 IS NULL THEN last_run_status ELSE 'failed' END,
                   last_run_error = CASE WHEN ?6 IS NULL THEN last_run_error ELSE ?6 END
                 WHERE task_id = ?1 AND next_run_at IS ?4 AND last_run_at IS ?5",
                params![
                    id,
                    next,
                    iso(now.timestamp()),
                    task.next_run_at.as_ref().map(WireTime::as_str),
                    task.last_run_at.as_ref().map(WireTime::as_str),
                    run_error
                ],
            )
        })
        .map_err(|e| {
            task_error_cause(
                "Could not reschedule missed schedule task run.",
                Some(id),
                e,
            )
        })?;
    Ok(n > 0)
}

/// Names a run that no webhook started, in the ids of its command and message.
fn fire_key(task_id: &str, started: Timestamp, trigger: Trigger) -> String {
    format!(
        "{task_id}:{}:{}",
        started.as_millisecond(),
        trigger.as_str()
    )
}

/// What the id of every message a scheduled task sends begins with; the task's id follows.
pub const MESSAGE_ID_PREFIX: &str = "scheduled-task-message:";

/// The id of the command that sends the run `fire_key`.
fn run_command_id(fire_key: &str) -> String {
    format!("scheduled-task:{fire_key}")
}

/// Whether the run a crash interrupted was certainly never sent: what sends
/// it is committed with a receipt. A webhook's run is named by its delivery,
/// which `webhooks::recover` sends again by itself.
fn was_never_sent(store: &Store, task: &ScheduledTask, now: Timestamp) -> bool {
    let Some(started) = moment(task.last_run_at.as_ref()) else {
        return false;
    };
    // The receipt of an older run can be gone already.
    let kept_ms = (crate::control::RECEIPT_RETENTION_DAYS - 1) * 86_400_000;
    if matches!(task.schedule, ScheduledTaskSchedule::Webhook(_))
        || now.as_millisecond() - started.as_millisecond() > kept_ms
    {
        return false;
    }
    [Trigger::Scheduled, Trigger::Manual]
        .into_iter()
        .all(|trigger| {
            let command = run_command_id(&fire_key(task.id.as_str(), started, trigger));
            // A receipt that cannot be read may be there: the run is not repeated.
            matches!(
                store.command_receipt::<serde::de::IgnoredAny>(&command),
                Ok(None)
            )
        })
}

/// When a task runs next after a restart interrupted its run. The row still
/// holds the slot that was due, as a run moves it on only when it ends.
fn next_after_interruption(task: &ScheduledTask, unsent: bool, now: &Zoned) -> Option<String> {
    if task.enabled {
        match &task.schedule {
            ScheduledTaskSchedule::Once(once) if unsent => {
                if let Some(run_at) = run_at(once) {
                    return Some(iso(run_at));
                }
            }
            ScheduledTaskSchedule::FixedTime(_) => {
                if let (Some(slot), Some(started)) = (
                    moment(task.next_run_at.as_ref()),
                    moment(task.last_run_at.as_ref()),
                ) {
                    // A slot after the run's start was not what it ran for.
                    if (unsent || slot > started)
                        && !is_missed_fixed_time_run(
                            task.missed_run_grace_minutes,
                            &task.schedule,
                            slot,
                            now.timestamp(),
                        )
                    {
                        return Some(iso(slot));
                    }
                }
            }
            _ => {}
        }
    }
    next_run_after_run(task, now)
}

/// Rows a crash left `running` would never be picked up again. A run that
/// was never sent is not counted, and its slot is not used up.
fn recover_interrupted(store: &Store, now: &Zoned) -> usize {
    let Ok(tasks) = list(store) else { return 0 };
    let mut n = 0;
    for task in tasks
        .iter()
        .filter(|t| t.last_run_status == ScheduledTaskRunStatus::Running)
    {
        let unsent = was_never_sent(store, task, now.timestamp());
        let next = next_after_interruption(task, unsent, now);
        let _ = store.db().with(|c| {
            c.execute(
                "UPDATE scheduled_tasks SET last_run_status = 'failed', last_run_error = 'Run was interrupted by a server restart.',
                   next_run_at = ?2, updated_at = ?3, run_count = run_count + ?4
                 WHERE task_id = ?1 AND last_run_status = 'running'",
                params![task.id.as_str(), next, iso(now.timestamp()), u8::from(!unsent)],
            )
        });
        n += 1;
    }
    n
}

/// A run that was sent: what `follow_run` needs to tell how it ends.
#[derive(Debug, PartialEq, Eq)]
struct SentRun {
    task_id: String,
    started_iso: String,
    thread_id: String,
    message_id: String,
}

/// Each task's last run, where it was sent and nothing has said since that it
/// failed. A run rolled back by now is left out: it can have ended well first.
fn runs_to_follow(store: &Store) -> Vec<SentRun> {
    let read = store.db().with(|c| {
        let mut st = c.prepare(
            "SELECT r.task_id, r.started_at, r.thread_id, r.message_id FROM scheduled_task_runs r
               JOIN scheduled_tasks t ON t.task_id = r.task_id AND t.last_run_at = r.started_at
             WHERE r.status = 'sent' AND t.last_run_status = 'succeeded'
               AND r.thread_id IS NOT NULL AND r.message_id IS NOT NULL",
        )?;
        let rows = st.query_map([], |r| {
            Ok(SentRun {
                task_id: r.get(0)?,
                started_iso: r.get(1)?,
                thread_id: r.get(2)?,
                message_id: r.get(3)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    });
    let sent = read.unwrap_or_else(|e| {
        tracing::warn!("could not read the scheduled runs to follow: {e}");
        vec![]
    });
    sent.into_iter()
        .filter(|sent| {
            store.records::<Run>(&sent.thread_id).is_ok_and(|runs| {
                runs.iter().any(|run| {
                    run.user_message_id.as_str() == sent.message_id
                        && !matches!(run.status, RunStatus::Completed | RunStatus::RolledBack)
                })
            })
        })
        .collect()
}

/// Why a bound thread is not ready for a task's next occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unfinished {
    /// An earlier occurrence waits in the thread's queue.
    Queued,
    /// An earlier fresh-session occurrence replied, and its run stays open for
    /// the background work it started (t3code #49490).
    AwaitingBackground,
}

impl Unfinished {
    fn why(self) -> &'static str {
        match self {
            Unfinished::Queued => "Skipped: the last run still waits in its thread.",
            Unfinished::AwaitingBackground => {
                "Skipped: the last run still waits for its background work."
            }
        }
    }
}

/// The earlier occurrence a bound thread is not done with (run message ids
/// carry the task id, so messages need not be read). Background work only
/// counts while its run is open: adapters clear it when a run ends, and what
/// a killed server left behind must not hold the task back forever.
fn unfinished_occurrence(
    store: &Store,
    task_id: &str,
    thread_id: &str,
    fresh_session: bool,
) -> Option<Unfinished> {
    let prefix = format!("{MESSAGE_ID_PREFIX}{task_id}:");
    let mut runs = store.records::<Run>(thread_id).ok()?;
    runs.retain(|run| run.user_message_id.as_str().starts_with(&prefix));
    if runs.iter().any(|run| run.status == RunStatus::Queued) {
        return Some(Unfinished::Queued);
    }
    runs.retain(|run| matches!(run.status, RunStatus::Running | RunStatus::Waiting));
    if !fresh_session || runs.is_empty() {
        return None;
    }
    let awaiting = store
        .records::<ProviderThread>(thread_id)
        .ok()?
        .into_iter()
        .filter(|provider| {
            provider
                .pending_background_tasks
                .iter()
                .flatten()
                .any(|task| task.awaited == Some(true))
        })
        .any(|provider| {
            runs.iter()
                .any(|run| run.provider_thread_id.as_ref() == Some(&provider.id))
        });
    awaiting.then_some(Unfinished::AwaitingBackground)
}

// ---- the service: change notifications, the timer, runs ----

pub struct ScheduledTasks {
    state: SharedState,
    changes: broadcast::Sender<()>,
    wake: Notify,
    /// Tasks with a run in progress (`Reservation`).
    active: Arc<Mutex<HashSet<String>>>,
}

/// What starts a run: the timer, or `runNow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trigger {
    Scheduled,
    Manual,
    /// A webhook delivery (or a coalesced window of them).
    Webhook,
    /// Something that happened in the task's project.
    Event,
}

impl Trigger {
    /// As the ids of a run's command and message spell it.
    fn as_str(self) -> &'static str {
        match self {
            Trigger::Scheduled => "scheduled",
            Trigger::Manual => "manual",
            Trigger::Webhook => "webhook",
            Trigger::Event => "event",
        }
    }
}

/// What starts a run, and what it sends when that is not the task's prompt.
struct Occurrence {
    /// A person is behind the run.
    attended: bool,
    trigger: Trigger,
    prompt: Option<String>,
    /// Names the run's command and message; by default the start time and trigger.
    key: Option<String>,
}

/// A task's run in progress: while held, the task does not start again.
/// Dropped when the run ends, however it ends: a run that did not record
/// its outcome (a panic) is failed so the row does not stay `running`.
struct Reservation {
    active: Arc<Mutex<HashSet<String>>>,
    store: Store,
    task: ScheduledTask,
    recorded: bool,
}

impl Reservation {
    /// `None` when the task is already running.
    fn take(
        active: &Arc<Mutex<HashSet<String>>>,
        store: &Store,
        task: &ScheduledTask,
    ) -> Option<Self> {
        let id = task.id.as_str().to_owned();
        crate::util::locked(active).insert(id).then(|| Reservation {
            active: active.clone(),
            store: store.clone(),
            task: task.clone(),
            recorded: false,
        })
    }

    fn id(&self) -> &str {
        self.task.id.as_str()
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.recorded {
            let now = local_now();
            // As stored: the copy taken before the run has an earlier start.
            let stored = find(&self.store, self.id()).ok().flatten();
            let next = next_run_after_run(stored.as_ref().unwrap_or(&self.task), &now);
            let _ = self.store.db().with(|c| {
                c.execute(
                    "UPDATE scheduled_tasks SET last_run_status = 'failed', last_run_error = 'Run stopped unexpectedly.',
                       next_run_at = ?2, updated_at = ?3, run_count = run_count + 1
                     WHERE task_id = ?1 AND last_run_status = 'running'",
                    params![self.id(), next, iso(now.timestamp())],
                )
            });
        }
        crate::util::locked(&self.active).remove(self.id());
    }
}

static SERVICE: OnceLock<Arc<ScheduledTasks>> = OnceLock::new();

/// How many due tasks the timer starts at once.
const DUE_AT_ONCE: usize = 3;

/// The process-wide service; the first call recovers interrupted runs and
/// starts the timer (call it from inside the tokio runtime).
pub fn service(state: &SharedState) -> Arc<ScheduledTasks> {
    SERVICE
        .get_or_init(|| {
            let (changes, _) = broadcast::channel(16);
            let s = Arc::new(ScheduledTasks {
                state: state.clone(),
                changes,
                wake: Notify::new(),
                active: Arc::default(),
            });
            move_webhook_secrets(&s.state.store);
            recover_interrupted(&s.state.store, &local_now());
            sweep_deleted_threads(&s.state.store);
            for sent in runs_to_follow(&s.state.store) {
                tokio::spawn(s.clone().follow_run(sent));
            }
            let timer = s.clone();
            tokio::spawn(async move { timer.run_timer().await });
            s
        })
        .clone()
}

impl ScheduledTasks {
    pub fn store(&self) -> &Store {
        &self.state.store
    }

    pub fn subscribe(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }

    /// Every write that can change the list or the next due time.
    pub fn notify_changed(&self) {
        let _ = self.changes.send(());
        self.wake.notify_one();
    }

    async fn run_timer(self: Arc<Self>) {
        crate::webhooks::recover(self.store());
        loop {
            crate::webhooks::run_closed_windows(&self);
            // Bots' own loops run on this timer too.
            crate::bots::loops::tick(&self.state);
            crate::bots::waits::tick(&self.state).await;
            self.clone().run_due().await;
            let now = Timestamp::now();
            let next = earliest_next_run(self.store()).map(|next| next.as_millisecond());
            let window = crate::webhooks::next_window_close(self.store());
            let wait = next
                .into_iter()
                .chain(window)
                .min()
                .map(|next| {
                    Duration::from_millis(next.saturating_sub(now.as_millisecond()).max(0) as u64)
                })
                .unwrap_or(MAX_IDLE_WAIT)
                .min(MAX_IDLE_WAIT);
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    /// `runDueTasks`: one at a time, oldest due first.
    async fn run_due(self: Arc<Self>) {
        use futures::StreamExt;
        let now = local_now();
        let Ok(due) = due_tasks(self.store(), &now) else {
            return;
        };
        let mut runnable = vec![];
        for task in due {
            let Some(due_at) = moment(task.next_run_at.as_ref()) else {
                continue;
            };
            if is_missed_fixed_time_run(
                task.missed_run_grace_minutes,
                &task.schedule,
                due_at,
                now.timestamp(),
            ) {
                let msg = "Missed a scheduled run because the server was not running at that time.";
                if reschedule_missed(self.store(), &task, &now, Some(msg)).unwrap_or(false) {
                    self.notify_changed();
                }
                continue;
            }
            runnable.push(task);
        }
        // A few at once, soonest first: one slow start (a new worktree) does
        // not hold up every other task that is due.
        futures::stream::iter(runnable)
            .for_each_concurrent(DUE_AT_ONCE, |task| {
                let service = self.clone();
                async move {
                    if let Err(e) = service.run_task(&task, Trigger::Scheduled).await {
                        tracing::warn!(task = task.id.as_str(), error = %e.written(), "scheduled task run failed");
                    }
                }
            })
            .await;
    }

    /// `runNow`.
    /// A person asked for it, who attends the run.
    pub async fn run_now(self: Arc<Self>, id: &str) -> Result<ScheduledTask, ScheduledTaskError> {
        self.run_now_into(id, true).await.map(|(task, _)| task)
    }

    /// `runNow`, with the thread the run went to (none when it did not
    /// start); `attended` when a person is behind it.
    pub async fn run_now_into(
        self: Arc<Self>,
        id: &str,
        attended: bool,
    ) -> Result<(ScheduledTask, Option<String>), ScheduledTaskError> {
        let task = load(self.store(), id)?;
        if matches!(task.schedule, ScheduledTaskSchedule::Webhook(_)) {
            return Err(task_error(
                "Webhook tasks run when their URL receives a request.",
                Some(id),
            ));
        }
        self.run_occurrence(
            &task,
            Occurrence {
                attended,
                trigger: Trigger::Manual,
                prompt: None,
                key: None,
            },
        )
        .await
    }

    /// The run an event in the task's project starts, its prompt saying what
    /// happened; `key` names the event.
    pub(crate) async fn run_event(
        self: Arc<Self>,
        task: &ScheduledTask,
        prompt: String,
        key: &str,
    ) -> Result<(), ScheduledTaskError> {
        self.run_occurrence(
            task,
            Occurrence {
                attended: false,
                trigger: Trigger::Event,
                prompt: Some(prompt),
                key: Some(format!("{}:{key}", task.id.as_str())),
            },
        )
        .await
        .map(|_| ())
    }

    /// `runTask`: reserves the task, launches or sends, records the outcome.
    /// Returns the task as stored afterwards.
    ///
    /// The run is a task of its own: a caller that goes away (an RPC
    /// cancelled when its socket closes) does not stop it half way.
    async fn run_task(
        self: Arc<Self>,
        task: &ScheduledTask,
        trigger: Trigger,
    ) -> Result<ScheduledTask, ScheduledTaskError> {
        self.run_occurrence(
            task,
            Occurrence {
                attended: false,
                trigger,
                prompt: None,
                key: None,
            },
        )
        .await
        .map(|(task, _)| task)
    }

    /// A webhook delivery's run: the task with the prompt its request filled
    /// in, keyed by the delivery so a retry of the dispatch is one run.
    pub(crate) async fn run_webhook(
        self: Arc<Self>,
        task: &ScheduledTask,
        prompt: String,
        delivery_id: &str,
    ) -> Result<ScheduledTask, ScheduledTaskError> {
        let key = format!("{}:{delivery_id}", task.id.as_str());
        self.run_occurrence(
            task,
            Occurrence {
                attended: false,
                trigger: Trigger::Webhook,
                prompt: Some(prompt),
                key: Some(key),
            },
        )
        .await
        .map(|(task, _)| task)
    }

    /// The task as stored after the run, and the thread the run went to.
    async fn run_occurrence(
        self: Arc<Self>,
        task: &ScheduledTask,
        occurrence: Occurrence,
    ) -> Result<(ScheduledTask, Option<String>), ScheduledTaskError> {
        let trigger = occurrence.trigger;
        let id = task.id.as_str().to_owned();
        let Some(reservation) = Reservation::take(&self.active, self.store(), task) else {
            return if trigger == Trigger::Scheduled {
                Ok((task.clone(), None))
            } else {
                Err(task_error("Schedule task is already running.", Some(&id)))
            };
        };
        let task = task.clone();
        let run = tokio::spawn(async move {
            // The whole guard moves in (not just the field set below), so it
            // lives as long as the run, not as long as the caller.
            let mut reservation = reservation;
            let result = self.run_reserved(&task, occurrence).await;
            // `run_reserved` records every outcome it returns.
            reservation.recorded = true;
            result
        });
        run.await.unwrap_or_else(|e| {
            Err(task_error(
                &format!("Schedule task run stopped: {e}"),
                Some(&id),
            ))
        })
    }

    async fn run_reserved(
        self: Arc<Self>,
        task: &ScheduledTask,
        occurrence: Occurrence,
    ) -> Result<(ScheduledTask, Option<String>), ScheduledTaskError> {
        let trigger = occurrence.trigger;
        let store = self.store().clone();
        let id = task.id.as_str().to_owned();
        let started = local_now();
        let started_iso = iso(started.timestamp());
        // Re-read: a stale poll snapshot must not fire a deleted, paused or postponed task.
        let Some(active) = find(&store, &id)? else {
            return if trigger == Trigger::Scheduled {
                Ok((task.clone(), None))
            } else {
                Err(task_error("Schedule task not found.", Some(&id)))
            };
        };
        let mut active = active;
        if trigger == Trigger::Scheduled {
            let due = moment(active.next_run_at.as_ref());
            if !active.enabled || due.is_none_or(|d| d > started.timestamp()) {
                return Ok((active, None));
            }
        }
        let bot = active
            .bot_id
            .as_deref()
            .and_then(|bot| crate::bots::get(&store, bot).ok());
        // A bot's task runs in its chat unless it asks for a thread of its own.
        if let Some(bot) = &bot
            && matches!(
                active.results_to,
                None | Some(ScheduledTaskResultsTo::BotChat)
            )
        {
            let chat = crate::bots::open_chat(&self.state, &bot.id, false)
                .await
                .map_err(|e| task_error(&e.message, Some(&id)))?;
            active.thread_id = Some(chat.into());
        }
        if trigger == Trigger::Scheduled {
            // A busy bound thread would otherwise collect one copy per interval.
            if !matches!(active.schedule, ScheduledTaskSchedule::Once(_)) {
                if let Some(tid) = active.thread_id.as_ref().map(|thread| thread.as_str()) {
                    let fresh = thread_mode(&active) == ScheduledTaskThreadMode::FreshSession;
                    if let Some(unfinished) = unfinished_occurrence(&store, &id, tid, fresh) {
                        let key = format!("skipped:{id}:{started_iso}");
                        let entry = HistoryEntry {
                            key: &key,
                            status: "skipped",
                            task_id: &id,
                            started_iso: &started_iso,
                            trigger,
                            thread_id: Some(tid),
                            message_id: None,
                            error: Some(unfinished.why()),
                        };
                        record_history(&store, &entry);
                        if reschedule_missed(&store, &active, &started, None)? {
                            self.notify_changed();
                        }
                        return Ok((active, None));
                    }
                }
            }
        }
        if let Some(tid) = active.thread_id.as_ref().map(|thread| thread.as_str()) {
            let thread = store
                .app_thread(tid)
                .map_err(|e| task_error_cause("Could not read the task's thread.", Some(&id), e))?;
            // Deleted before its tasks went with it (or by an older server).
            if thread.as_ref().is_none_or(|t| t.deleted_at.is_some()) {
                delete_for_thread(&store, tid);
                return Err(task_error(
                    "Its thread was deleted, so the task was deleted too.",
                    Some(&id),
                ));
            }
            // An archived thread gets no new messages: the run fails and says why.
            if thread.as_ref().is_some_and(|t| t.archived_at.is_some()) {
                return self
                    .record_refused(
                        &active,
                        &started,
                        trigger,
                        "Its thread is archived. Unarchive it or pick another thread.",
                    )
                    .map(|task| (task, None));
            }
            // Asked by hand again while the last copy still waits its turn.
            if trigger == Trigger::Manual
                && unfinished_occurrence(&store, &id, tid, false).is_some()
            {
                return Err(task_error(
                    "A run of this task is already waiting in its thread.",
                    Some(&id),
                ));
            }
        }
        // Asked by hand, a run starts whatever its bot and precheck say.
        if trigger != Trigger::Manual
            && let Some(reason) = self.held_back(&active, bot.as_ref()).await
        {
            let key = format!("skipped:{id}:{started_iso}");
            record_history(
                &store,
                &HistoryEntry {
                    key: &key,
                    status: "skipped",
                    task_id: &id,
                    started_iso: &started_iso,
                    trigger,
                    thread_id: None,
                    message_id: None,
                    error: Some(&reason),
                },
            );
            if trigger == Trigger::Scheduled {
                reschedule_missed(&store, &active, &started, None)?;
            }
            self.notify_changed();
            return Ok((active, None));
        }

        let marked = store
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE scheduled_tasks SET updated_at = ?2, last_run_at = ?2, last_run_status = 'running', last_run_error = NULL
                     WHERE task_id = ?1",
                    params![id, started_iso],
                )
            })
            .map_err(|e| task_error_cause("Could not mark schedule task as running.", Some(&id), e))?;
        if marked == 0 {
            return Err(task_error("Schedule task not found.", Some(&id)));
        }
        self.notify_changed();

        let fire_key = occurrence
            .key
            .clone()
            .unwrap_or_else(|| fire_key(&id, started.timestamp(), trigger));
        // A run of a bot's is never allowed more than the bot.
        let active = match &bot {
            Some(bot)
                if crate::mcp::tasks::runtime_rank(&active.runtime_mode)
                    > crate::mcp::tasks::runtime_rank(&bot.runtime_mode) =>
            {
                ScheduledTask {
                    runtime_mode: bot.runtime_mode.clone(),
                    ..active
                }
            }
            _ => active,
        };
        // A webhook's run says what its request filled in.
        let active = match &occurrence.prompt {
            Some(prompt) => ScheduledTask {
                prompt: prompt.clone(),
                ..active
            },
            None => active,
        };
        let command_id = run_command_id(&fire_key);
        let message_id = format!("{MESSAGE_ID_PREFIX}{fire_key}");
        let mode = thread_mode(&active);
        let orchestrator = self.state.orchestrator.clone();
        let behind = crate::claude_acp::background::Behind {
            attended: occurrence.attended,
            plan_allowed: active.may_use_plan == Some(true)
                || bot
                    .as_ref()
                    .is_some_and(|bot| bot.may_use_plan == Some(true)),
        };
        // Why the occurrence did not start, as the task's last run shows it.
        let dispatched: Result<String, String> =
            match active.thread_id.as_ref().map(|thread| thread.as_str()) {
                None => {
                    let mut launch = occurrence_launch(&active, &command_id, &message_id);
                    if !behind.attended {
                        let backend =
                            crate::model_services::claude::binding_for_thread(&id, None, false);
                        let paid = crate::claude_acp::background::selection_for(
                            &launch.model_selection,
                            &backend,
                            behind.plan_allowed,
                        )
                        .await;
                        launch.model_selection = paid.unwrap_or(launch.model_selection);
                    }
                    let launched = orchestrator.launch_thread_behind(launch, behind).await;
                    launched
                        .map(|launched| launched.thread_id.as_str().to_owned())
                        .map_err(|e| e.to_string())
                        .inspect(|tid| {
                            if mode != ScheduledTaskThreadMode::NewThread {
                                bind_thread(&store, &active, tid);
                            }
                        })
                }
                Some(tid) => {
                    let mut send = occurrence_message(&active, &command_id, tid, &message_id);
                    send.scheduled_task_id = Some(id.as_str().into());
                    send.attended = behind.attended.then_some(true);
                    send.plan_allowed = behind.plan_allowed.then_some(true);
                    crate::claude_acp::background::prepare(&store, &mut send).await;
                    if mode == ScheduledTaskThreadMode::FreshSession {
                        send.fresh_context = Some(true);
                    }
                    orchestrator
                        .dispatch(send.into())
                        .await
                        .map(|_| tid.to_owned())
                        .map_err(|e| e.to_string())
                }
            };
        let completed = local_now();
        let (status, error, thread_id) = match &dispatched {
            Ok(tid) => (ScheduledTaskRunStatus::Succeeded, None, Some(tid.clone())),
            Err(e) => (ScheduledTaskRunStatus::Failed, Some(e.clone()), None),
        };
        let history_thread = thread_id
            .clone()
            .or_else(|| active.thread_id.as_ref().map(|t| t.as_str().to_owned()));
        let sent_message = thread_id.as_ref().map(|_| message_id.as_str());
        let entry = HistoryEntry {
            key: &message_id,
            status: if error.is_some() { "failed" } else { "sent" },
            task_id: &id,
            started_iso: &started_iso,
            trigger,
            thread_id: history_thread.as_deref(),
            message_id: sent_message,
            error: error.as_deref(),
        };
        record_history(&store, &entry);
        // The stored row can have been edited meanwhile; compute the next run from it.
        let recorded = match find(&store, &id) {
            Ok(Some(current)) => {
                let ran = ScheduledTask {
                    last_run_at: Some(started_iso.clone().into()),
                    ..current.clone()
                };
                let next = next_run_after_run(&ran, &completed);
                let written = store
                    .db()
                    .with(|c| {
                        c.execute(
                            "UPDATE scheduled_tasks SET updated_at = ?2, next_run_at = ?3, last_run_status = ?4, last_run_error = ?5,
                               run_count = run_count + 1
                             WHERE task_id = ?1 AND last_run_status = 'running' AND last_run_at = ?6",
                            params![id, iso(completed.timestamp()), next, status.as_str(), error, started_iso],
                        )
                    })
                    .map_err(|e| task_error_cause("Could not record schedule task run.", Some(&id), e));
                match written {
                    Ok(n) => {
                        if n > 0 {
                            self.notify_changed();
                            if let Some(tid) = &thread_id {
                                tokio::spawn(self.clone().follow_run(SentRun {
                                    task_id: id.clone(),
                                    started_iso: started_iso.clone(),
                                    thread_id: tid.clone(),
                                    message_id: message_id.clone(),
                                }));
                            }
                        }
                        find(&store, &id)?.unwrap_or(current)
                    }
                    Err(e) => {
                        self.release_stuck_run(&current, &started_iso, &e.message);
                        return Err(e);
                    }
                }
            }
            Ok(None) => ScheduledTask {
                last_run_at: Some(started_iso.into()),
                last_run_status: status,
                last_run_error: error,
                run_count: active.run_count + 1,
                ..active.clone()
            },
            Err(e) => {
                self.release_stuck_run(&active, &started_iso, &e.message);
                return Err(e);
            }
        };
        Ok((recorded, thread_id))
    }

    /// Why an unattended run of `task` does not start now, if it does not:
    /// its bot is paused or gone, or its precheck did not pass.
    async fn held_back(&self, task: &ScheduledTask, bot: Option<&Bot>) -> Option<String> {
        if task.bot_id.is_some() {
            match bot {
                None => return Some("Its bot was deleted.".into()),
                Some(bot) if bot.paused => return Some("The bot is paused.".into()),
                Some(_) => {}
            }
        }
        let command = task.precheck_command.as_deref()?;
        let folder = match bot {
            Some(bot) => Some(bot.home_path.clone()),
            None => self
                .store()
                .get_project(task.project_id.as_str())
                .ok()
                .flatten()
                .map(|project| project.workspace_root),
        };
        let Some(folder) = folder else {
            return Some("precheck: the task has no folder to run in".into());
        };
        precheck(
            command,
            &folder,
            Duration::from_secs(task.precheck_timeout_secs.unwrap_or(60)),
        )
        .await
        .err()
    }

    /// A run refused before it started: recorded as failed with `reason`,
    /// and the next one scheduled as after any run.
    fn record_refused(
        &self,
        task: &ScheduledTask,
        started: &Zoned,
        trigger: Trigger,
        reason: &str,
    ) -> Result<ScheduledTask, ScheduledTaskError> {
        let id = task.id.as_str();
        let started_iso = iso(started.timestamp());
        let ran = ScheduledTask {
            last_run_at: Some(started_iso.clone().into()),
            ..task.clone()
        };
        let next = next_run_after_run(&ran, started);
        let written = self
            .store()
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE scheduled_tasks SET updated_at = ?2, last_run_at = ?2, next_run_at = ?3, last_run_status = 'failed', last_run_error = ?4,
                       run_count = run_count + 1 WHERE task_id = ?1",
                    params![id, started_iso, next, reason],
                )
            })
            .map_err(|e| task_error_cause("Could not record schedule task run.", Some(id), e))?;
        if written > 0 {
            let key = format!("refused:{id}:{started_iso}");
            let thread_id = task.thread_id.as_ref().map(|t| t.as_str());
            let entry = HistoryEntry {
                key: &key,
                status: "failed",
                task_id: id,
                started_iso: &started_iso,
                trigger,
                thread_id,
                message_id: None,
                error: Some(reason),
            };
            record_history(self.store(), &entry);
            self.notify_changed();
        }
        Ok(find(self.store(), id)?.unwrap_or(ran))
    }

    /// `releaseStuckRun`: a run that failed to record still ends.
    fn release_stuck_run(&self, task: &ScheduledTask, started_iso: &str, message: &str) {
        let now = local_now();
        let started = ScheduledTask {
            last_run_at: Some(started_iso.into()),
            ..task.clone()
        };
        let next = next_run_after_run(&started, &now);
        let _ = self.store().db().with(|c| {
            c.execute(
                "UPDATE scheduled_tasks SET last_run_status = 'failed', last_run_error = ?2, next_run_at = ?3, updated_at = ?4,
                   run_count = run_count + 1 WHERE task_id = ?1 AND last_run_status = 'running'",
                params![task.id.as_str(), message, next, iso(now.timestamp())],
            )
        });
        self.notify_changed();
    }

    /// A run of a task that reports to the owner's inbox leaves an item
    /// there: done, or asking when it failed.
    fn to_inbox(&self, task_id: &str, thread_id: &str, failure: Option<&str>) {
        let Some(task) = find(self.store(), task_id)
            .ok()
            .flatten()
            .filter(|task| task.results_to == Some(ScheduledTaskResultsTo::OwnerInbox))
        else {
            return;
        };
        let Some(bot) = &task.bot_id else {
            return;
        };
        let change = crate::bots::items::ItemChange {
            title: Some(task.title.clone()),
            status: Some(if failure.is_some() {
                BotItemStatus::NeedsYou
            } else {
                BotItemStatus::Done
            }),
            ask: failure.map(|why| format!("The run failed: {why}")),
            ..Default::default()
        };
        let added = crate::bots::items::add(
            self.store(),
            bot,
            Some(thread_id),
            change,
            crate::bots::items::BOT,
        )
        .and_then(|item| {
            crate::bots::items::link(
                self.store(),
                &item.id,
                "thread",
                thread_id,
                crate::bots::items::BOT,
            )
        });
        if let Err(e) = added {
            tracing::warn!(
                task = task_id,
                "a run did not reach the inbox: {}",
                e.message
            );
        }
    }

    /// A run whose results go nowhere leaves nothing unread.
    async fn put_away(&self, task_id: &str, thread_id: &str) {
        let silent = find(self.store(), task_id)
            .ok()
            .flatten()
            .is_some_and(|task| task.results_to == Some(ScheduledTaskResultsTo::None));
        if !silent {
            return;
        }
        let visit = ThreadVisit {
            command_id: format!("scheduled-visit:{}", crate::util::new_uuid()).into(),
            thread_id: thread_id.into(),
            visited_at: iso(Timestamp::now()).into(),
            opened: None,
            search_query: None,
        };
        if let Err(e) = self.state.orchestrator.dispatch(visit.into()).await {
            tracing::warn!(thread = %thread_id, "a silent run was left unread: {e}");
        }
    }

    /// `recordRunFailure`: a dispatch is recorded once the message is accepted;
    /// the provider can still fail the run, which then marks the task failed.
    async fn follow_run(self: Arc<Self>, sent: SentRun) {
        let SentRun {
            task_id,
            started_iso,
            thread_id,
            message_id,
        } = sent;
        let store = self.store().clone();
        let mut live = store.subscribe();
        let deadline = tokio::time::Instant::now() + RUN_OUTCOME_WAIT;
        // What the run was doing when last looked at: a change shows in the task list.
        let mut seen: Option<&'static str> = None;
        loop {
            let Ok(runs) = store.records::<Run>(&thread_id) else {
                return;
            };
            let Some(run) = runs
                .into_iter()
                .find(|run| run.user_message_id.as_str() == message_id)
            else {
                return;
            };
            let state = run_state(&run.status);
            if seen.is_some_and(|was| was != state) {
                self.notify_changed();
            }
            seen = Some(state);
            let generic = match run.status {
                RunStatus::Completed => {
                    self.to_inbox(&task_id, &thread_id, None);
                    self.put_away(&task_id, &thread_id).await;
                    return;
                }
                RunStatus::Failed => Some("The run failed."),
                RunStatus::Interrupted => Some("The run was stopped."),
                RunStatus::Cancelled => Some("The run was cancelled."),
                RunStatus::RolledBack => Some("The run was rolled back."),
                _ => None,
            };
            if let Some(generic) = generic {
                let items = store.records::<TurnItem>(&thread_id).unwrap_or_default();
                let provider_failure = items.iter().rev().find_map(|item| match &**item {
                    TurnItem::Error(error) if error.run_id.as_ref() == Some(&run.id) => {
                        Some(error.failure.message.as_str())
                    }
                    _ => None,
                });
                let message = provider_failure.unwrap_or(generic);
                self.to_inbox(&task_id, &thread_id, Some(message));
                let n = store.db().with(|c| {
                    c.execute(
                        "UPDATE scheduled_task_runs SET error = ?2 WHERE run_key = ?1",
                        params![message_id, message],
                    )?;
                    c.execute(
                        "UPDATE scheduled_tasks SET last_run_status = 'failed', last_run_error = ?3
                         WHERE task_id = ?1 AND last_run_at = ?2 AND last_run_status = 'succeeded'",
                        params![task_id, started_iso, message],
                    )
                });
                if n.unwrap_or(0) > 0 {
                    self.notify_changed();
                }
                return;
            }
            // Wait for this thread's next event.
            loop {
                match tokio::time::timeout_at(deadline, live.recv()).await {
                    Err(_) => return,
                    Ok(Ok(ev)) if ev.aggregate_kind == "thread" && ev.aggregate_id == thread_id => {
                        break;
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => break,
                    Ok(Err(broadcast::error::RecvError::Closed)) => return,
                }
            }
        }
    }
}

/// The variables a precheck is given: enough to find programs, and none of
/// the server's own.
const PRECHECK_ENV: [&str; 17] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SystemRoot",
    "ComSpec",
    "PATHEXT",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
];

/// Runs a precheck in `folder`; what it says when the run is not to start.
async fn precheck(command: &str, folder: &str, limit: Duration) -> Result<(), String> {
    let mut run = if cfg!(windows) {
        let mut run = crate::process::command("cmd");
        run.args(["/C", command]);
        run
    } else {
        let mut run = crate::process::command("sh");
        run.args(["-c", command]);
        run
    };
    run.current_dir(folder).env_clear();
    for name in PRECHECK_ENV {
        if let Some(value) = std::env::var_os(name) {
            run.env(name, value);
        }
    }
    match crate::process::output(run, limit).await {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(match out.status.code() {
            Some(code) => format!("precheck exited {code}"),
            None => "precheck was killed".into(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => Err("precheck timed out".into()),
        Err(e) => Err(format!("precheck did not run: {e}")),
    }
}

/// Whether the run now ending in `thread_id` is of a task whose results go
/// nowhere, so nobody is told it finished.
pub fn is_silent_run(store: &Store, thread_id: &str) -> bool {
    let Ok(runs) = store.records::<Run>(thread_id) else {
        return false;
    };
    let Some(run) = runs.iter().max_by_key(|run| run.ordinal) else {
        return false;
    };
    let message = run.user_message_id.as_str();
    message.starts_with(MESSAGE_ID_PREFIX)
        && store
            .db()
            .with(|c| {
                c.query_row(
                    "SELECT 1 FROM scheduled_task_runs r JOIN scheduled_tasks t ON t.task_id = r.task_id
                     WHERE r.run_key = ?1 AND t.results_to = 'none'",
                    params![message],
                    |_| Ok(()),
                )
                .optional()
            })
            .is_ok_and(|found| found.is_some())
}

/// Stops the automations of a deleted bot: they stay, off, to be looked at.
pub fn detach_bot(store: &Store, bot: &str) {
    let detached = store.db().with(|c| {
        c.execute(
            "UPDATE scheduled_tasks SET enabled = 0, next_run_at = NULL, bot_id = NULL, results_to = NULL
             WHERE bot_id = ?1",
            params![bot],
        )
    });
    match detached {
        Ok(0) => {}
        Ok(_) => notify_service(),
        Err(e) => tracing::warn!(%bot, "could not stop a deleted bot's tasks: {e}"),
    }
}

/// `bindThread`: a continue / fresh-session task keeps the thread its first run made.
fn bind_thread(store: &Store, task: &ScheduledTask, thread_id: &str) {
    let bound = store.db().with(|c| {
        c.execute(
            "UPDATE scheduled_tasks SET thread_id = ?2 WHERE task_id = ?1 AND created_at = ?3 AND project_id = ?4
               AND thread_id IS NULL AND thread_mode != 'new_thread'",
            params![task.id.as_str(), thread_id, task.created_at.as_str(), task.project_id.as_str()],
        )
    });
    match bound {
        // A thread deleted before the binding landed already had its tasks
        // deleted, so this one goes the same way.
        Ok(n) if n > 0 => {
            if store
                .app_thread(thread_id)
                .ok()
                .flatten()
                .is_none_or(|t| t.deleted_at.is_some())
            {
                delete_for_thread(store, thread_id);
            }
        }
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(task = task.id.as_str(), %thread_id, "could not bind a scheduled task to its first thread: {e}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use serde_json::{Value, json};

    /// Central European time with its real DST rules, independent of the host's tzdb.
    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    fn at(s: &str) -> Zoned {
        s.parse::<Timestamp>().unwrap().to_zoned(cet())
    }

    fn schedule(sent: Value) -> ScheduledTaskSchedule {
        serde_json::from_value(sent).expect("a schedule")
    }

    fn next(sent: Value, from: &str) -> Option<String> {
        next_scheduled_run(&schedule(sent), &at(from)).map(iso)
    }

    #[test]
    fn interval_adds_elapsed_time_with_a_one_minute_floor() {
        let from = "2026-03-29T00:30:00Z";
        assert_eq!(
            next(json!({ "type": "interval", "everyMs": 3_600_000 }), from).as_deref(),
            Some("2026-03-29T01:30:00.000Z")
        );
        assert_eq!(
            next(json!({ "type": "interval", "everyMs": 5 }), from).as_deref(),
            Some("2026-03-29T00:31:00.000Z")
        );
        assert_eq!(
            next(json!({ "type": "interval", "everyMs": i64::MAX }), from),
            None,
            "unrepresentable"
        );
        assert_eq!(
            next(json!({ "type": "interval", "everyMs": u64::MAX }), from),
            None,
            "unrepresentable"
        );
    }

    #[test]
    fn fixed_time_is_local_wall_clock_across_dst() {
        // 09:00 CET is 08:00Z in winter and 07:00Z after the March switch.
        let s = json!({ "type": "fixed_time", "timeOfDay": "9:00" });
        assert_eq!(
            next(s.clone(), "2026-03-28T07:30:00Z").as_deref(),
            Some("2026-03-28T08:00:00.000Z")
        );
        assert_eq!(
            next(s.clone(), "2026-03-28T08:00:00Z").as_deref(),
            Some("2026-03-29T07:00:00.000Z"),
            "strictly after"
        );
        // 02:30 does not exist on the switch day; it resolves forward (compatible disambiguation).
        let gap = json!({ "type": "fixed_time", "timeOfDay": "02:30" });
        assert_eq!(
            next(gap, "2026-03-28T12:00:00Z").as_deref(),
            Some("2026-03-29T01:30:00.000Z")
        );
    }

    #[test]
    fn fixed_time_honours_weekdays() {
        // 2026-11-13 is a Friday; weekdays use 0 = Sunday.
        let s = json!({ "type": "fixed_time", "timeOfDay": "10:15", "weekdays": [1, 3] });
        assert_eq!(
            next(s, "2026-11-13T12:00:00Z").as_deref(),
            Some("2026-11-16T09:15:00.000Z")
        );
        let every_day = json!({ "type": "fixed_time", "timeOfDay": "23:59", "weekdays": [] });
        assert_eq!(
            next(every_day, "2026-11-13T12:00:00Z").as_deref(),
            Some("2026-11-13T22:59:00.000Z")
        );
        assert_eq!(
            next(
                json!({ "type": "fixed_time", "timeOfDay": "24:00" }),
                "2026-11-13T12:00:00Z"
            ),
            None
        );
        assert_eq!(
            next(
                json!({ "type": "fixed_time", "timeOfDay": "9:5" }),
                "2026-11-13T12:00:00Z"
            ),
            None
        );
    }

    #[test]
    fn once_and_webhook() {
        let s = json!({ "type": "once", "runAt": "2026-11-14T10:00:00+01:00" });
        assert_eq!(
            next(s.clone(), "2026-11-13T12:00:00Z").as_deref(),
            Some("2026-11-14T09:00:00.000Z")
        );
        assert_eq!(next(s, "2026-11-15T00:00:00Z"), None);
        assert_eq!(
            next(
                json!({ "type": "once", "runAt": "soon" }),
                "2026-11-15T00:00:00Z"
            ),
            None
        );
        assert_eq!(
            next(
                json!({ "type": "webhook", "signature": null }),
                "2026-11-13T12:00:00Z"
            ),
            None
        );
        assert_eq!(
            next(
                json!({ "type": "lunar", "expression": "* * * * *" }),
                "2026-11-13T12:00:00Z"
            ),
            None,
            "a kind this build does not know"
        );
    }

    #[test]
    fn same_schedule_compares_meaning() {
        let same = |a: Value, b: Value| is_same_schedule(&schedule(a), &schedule(b));
        let a = json!({ "type": "fixed_time", "timeOfDay": "09:00", "weekdays": [1, 2, 3, 4, 5, 6, 0] });
        let b = json!({ "type": "fixed_time", "timeOfDay": "9:00" });
        assert!(same(a, b.clone()), "padded hour, all weekdays = daily");
        assert!(!same(
            b,
            json!({ "type": "fixed_time", "timeOfDay": "9:00", "weekdays": [1] })
        ));
        assert!(same(
            json!({ "type": "once", "runAt": "2026-11-14T10:00:00+01:00" }),
            json!({ "type": "once", "runAt": "2026-11-14T09:00:00.000Z" })
        ));
        assert!(
            !same(
                json!({ "type": "once", "runAt": "soon" }),
                json!({ "type": "once", "runAt": "soon" })
            ),
            "no time, nothing to keep"
        );
        assert!(!same(
            json!({ "type": "interval", "everyMs": 60000 }),
            json!({ "type": "interval", "everyMs": 60001 })
        ));
        assert!(same(
            json!({ "type": "webhook", "signature": null }),
            json!({ "type": "webhook", "signature": null, "filters": [{ "op": "exists", "path": "body" }] })
        ));
        assert!(!same(
            json!({ "type": "interval", "everyMs": 60000 }),
            json!({ "type": "webhook", "signature": null })
        ));
        assert!(!same(
            json!({ "type": "lunar" }),
            json!({ "type": "lunar" })
        ));
    }

    #[test]
    fn missed_fixed_time_has_a_ten_minute_grace() {
        let due: Timestamp = "2026-11-13T09:00:00Z".parse().unwrap();
        let s = schedule(json!({ "type": "fixed_time", "timeOfDay": "10:00" }));
        assert!(!is_missed_fixed_time_run(
            None,
            &s,
            due,
            "2026-11-13T09:10:00Z".parse().unwrap()
        ));
        assert!(is_missed_fixed_time_run(
            None,
            &s,
            due,
            "2026-11-13T09:10:01Z".parse().unwrap()
        ));
        assert!(!is_missed_fixed_time_run(
            None,
            &schedule(json!({ "type": "interval", "everyMs": 60000 })),
            due,
            "2026-11-14T00:00:00Z".parse().unwrap()
        ));
    }

    #[test]
    fn failures_are_written_as_a_tagged_error() {
        assert_eq!(
            json!(task_error("Could not list.", None)),
            json!({ "_tag": "ScheduledTaskError", "message": "Could not list." })
        );
        assert_eq!(
            json!(task_error("Schedule task not found.", Some("task-1"))),
            json!({ "_tag": "ScheduledTaskError", "message": "Schedule task not found.", "taskId": "task-1" })
        );
        let refused = task_error_cause(
            "Could not save schedule task.",
            Some("task-1"),
            "NOT NULL constraint failed: scheduled_tasks.title",
        );
        assert_eq!(
            json!(refused),
            json!({ "_tag": "ScheduledTaskError", "message": "Could not save schedule task.", "taskId": "task-1", "cause": "NOT NULL constraint failed: scheduled_tasks.title" })
        );
        assert_eq!(
            json!(task_error_cause(
                "Could not list schedule tasks.",
                None,
                "no such table"
            )),
            json!({ "_tag": "ScheduledTaskError", "message": "Could not list schedule tasks.", "cause": "no such table" })
        );
        assert_eq!(refused.to_string(), "Could not save schedule task.");
        // The log gets the failure as the client does, keys in this order.
        assert_eq!(
            refused.written(),
            r#"{"_tag":"ScheduledTaskError","message":"Could not save schedule task.","taskId":"task-1","cause":"NOT NULL constraint failed: scheduled_tasks.title"}"#
        );
    }

    fn input(schedule: Value) -> Value {
        json!({
            "id": "task-1", "title": "Daily", "prompt": "Summarize", "enabled": true, "schedule": schedule,
            "projectId": "p1", "workspaceStrategy": { "type": "root" },
            "modelSelection": { "instanceId": "codex", "model": "gpt-5" },
            "runtimeMode": "full-access", "interactionMode": "default",
        })
    }

    /// An upsert of a payload as a client sends it; the saved task as the client gets it.
    fn save_sent(store: &Store, sent: &Value, now: &Zoned) -> Result<Value, ScheduledTaskError> {
        upsert(
            store,
            serde_json::from_value(sent.clone()).expect("a payload that decodes"),
            now,
        )
        .map(|task| json!(task))
    }

    #[test]
    fn an_agent_neither_lets_a_task_use_the_plan_nor_changes_what_one_does() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        let hourly = json!({ "type": "interval", "everyMs": 3_600_000 });
        let save = |by_agent: bool, more: Value| {
            let mut sent = input(hourly.clone());
            for (key, value) in more.as_object().unwrap() {
                sent[key] = value.clone();
            }
            let mut sent: UpsertInput = serde_json::from_value(sent).unwrap();
            sent.by_agent = by_agent;
            upsert(&store, sent, &now).unwrap().may_use_plan
        };
        let allow = json!({ "mayUsePlan": true });
        assert_eq!(
            save(true, allow.clone()),
            None,
            "an agent's word is not enough"
        );
        assert_eq!(save(false, allow.clone()), Some(true));
        assert_eq!(save(false, json!({})), Some(true), "left out, it stays");
        assert_eq!(save(true, json!({ "title": "Renamed" })), Some(true));
        assert_eq!(save(true, json!({ "prompt": "Mine now" })), None);
        save(false, allow);
        let often = json!({ "schedule": { "type": "interval", "everyMs": 60_000 } });
        assert_eq!(save(true, often), None);
    }

    #[test]
    fn upsert_keeps_the_pending_run_when_the_schedule_is_unchanged() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let t0 = at("2026-11-13T12:00:00Z");
        let task = save_sent(
            &store,
            &input(json!({ "type": "interval", "everyMs": 3_600_000 })),
            &t0,
        )
        .unwrap();
        assert_eq!(task["nextRunAt"], "2026-11-13T13:00:00.000Z");
        assert_eq!(
            (
                task["threadMode"].as_str(),
                task["lastRunStatus"].as_str(),
                task["createdBy"].as_str()
            ),
            (Some("new_thread"), Some("never"), Some("user"))
        );
        // A title edit later does not postpone the run; a schedule edit does.
        let mut edit = input(json!({ "type": "interval", "everyMs": 3_600_000 }));
        edit["title"] = json!("Renamed");
        let t1 = at("2026-11-13T12:30:00Z");
        let task = save_sent(&store, &edit, &t1).unwrap();
        assert_eq!(
            (task["title"].as_str(), task["nextRunAt"].as_str()),
            (Some("Renamed"), Some("2026-11-13T13:00:00.000Z"))
        );
        edit["schedule"] = json!({ "type": "interval", "everyMs": 7_200_000 });
        let task = save_sent(&store, &edit, &t1).unwrap();
        assert_eq!(task["nextRunAt"], "2026-11-13T14:30:00.000Z");
        assert_eq!(task["createdAt"], "2026-11-13T12:00:00.000Z");
        // Disabling clears the next run; enabling restarts the clock.
        let (task, changed) = set_enabled(&store, "task-1", false, &t1).unwrap();
        assert!(changed && task.next_run_at.is_none());
        assert!(!list(&store).unwrap()[0].enabled);
        delete(&store, "task-1").unwrap();
        assert!(find(&store, "task-1").unwrap().is_none());
    }

    #[test]
    fn upsert_validates_once_and_webhook_tasks() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        let past = save_sent(
            &store,
            &input(json!({ "type": "once", "runAt": "2026-11-13T11:00:00Z" })),
            &now,
        )
        .unwrap_err();
        assert_eq!(
            past.message,
            "The run time has passed. Pick a time in the future."
        );
        let mut missing = input(json!({ "type": "webhook" }));
        missing["requireExisting"] = json!(true);
        assert_eq!(
            save_sent(&store, &missing, &now).unwrap_err(),
            task_error("Schedule task not found.", Some("task-1"))
        );

        let hook = input(
            json!({ "type": "webhook", "signature": { "header": "X-Hub-Signature-256", "encoding": "hex", "prefix": "sha256=", "secret": "s" } }),
        );
        let task = save_sent(&store, &hook, &now).unwrap();
        assert_eq!(
            task["schedule"]["signature"]["header"],
            "x-hub-signature-256"
        );
        assert!(
            task["schedule"]["signature"].get("secret").is_none(),
            "secrets never leave the server"
        );
        assert_eq!(task["webhook"]["hasSecret"], true);
        assert!(task["nextRunAt"].is_null());
        let path = task["webhook"]["path"].as_str().unwrap().to_owned();
        assert!(path.starts_with("/api/hooks/task-1/"), "{path}");
        let rotated = json!(rotate_webhook_token(&store, "task-1", &now).unwrap());
        assert_ne!(rotated["webhook"]["path"], json!(path));
        // A re-save keeps the stored secret and token.
        let mut resave = hook.clone();
        resave["schedule"]["signature"]
            .as_object_mut()
            .unwrap()
            .remove("secret");
        let task = save_sent(&store, &resave, &now).unwrap();
        assert_eq!(
            (
                task["webhook"]["hasSecret"].clone(),
                task["webhook"]["path"].clone()
            ),
            (json!(true), rotated["webhook"]["path"].clone())
        );
        let mut interval = input(json!({ "type": "interval", "everyMs": 60000 }));
        interval["id"] = json!("task-2");
        save_sent(&store, &interval, &now).unwrap();
        assert_eq!(
            rotate_webhook_token(&store, "task-2", &now)
                .unwrap_err()
                .message,
            "Only webhook tasks have a URL token."
        );
    }

    #[test]
    fn cron_and_zoned_schedules_run_in_their_zone() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        let task = save_sent(
            &store,
            &input(json!({ "type": "cron", "expression": "  0   7 * * mon-fri ", "timeZone": "Europe/Warsaw" })),
            &now,
        )
        .unwrap();
        assert_eq!(task["schedule"]["expression"], "0 7 * * mon-fri");
        // Friday 13:00 in Warsaw: next on Monday at 07:00 there.
        assert_eq!(task["nextRunAt"], "2026-11-16T06:00:00.000Z");
        let fixed = save_sent(
            &store,
            &input(json!({ "type": "fixed_time", "timeOfDay": "09:00", "timeZone": "Asia/Tokyo" })),
            &now,
        )
        .unwrap();
        assert_eq!(fixed["nextRunAt"], "2026-11-14T00:00:00.000Z");
        for bad in [
            json!({ "type": "cron", "expression": "0 7 * *" }),
            json!({ "type": "cron", "expression": "0 0 31 2 *" }),
            json!({ "type": "cron", "expression": "0 7 * * *", "timeZone": "Mars/Olympus" }),
            json!({ "type": "fixed_time", "timeOfDay": "09:00", "timeZone": "Nowhere" }),
        ] {
            assert!(
                save_sent(&store, &input(bad.clone()), &now).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_save_that_does_not_know_an_automation_setting_keeps_it() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        let mut sent = input(json!({ "type": "interval", "everyMs": 3_600_000 }));
        sent["precheckCommand"] = json!("test -f flag");
        sent["precheckTimeoutSecs"] = json!(5000);
        sent["resultsTo"] = json!("none");
        let task = save_sent(&store, &sent, &now).unwrap();
        assert_eq!(task["precheckTimeoutSecs"], 600, "capped");

        let mut edit = input(json!({ "type": "interval", "everyMs": 7_200_000 }));
        edit["id"] = task["id"].clone();
        let kept = save_sent(&store, &edit, &now).unwrap();
        assert_eq!(kept["precheckCommand"], "test -f flag");
        assert_eq!(kept["resultsTo"], "none");

        edit["precheckCommand"] = json!(null);
        edit["resultsTo"] = json!(null);
        let cleared = save_sent(&store, &edit, &now).unwrap();
        assert!(cleared.get("precheckCommand").is_none() && cleared.get("resultsTo").is_none());

        edit["resultsTo"] = json!("bot_chat");
        assert!(save_sent(&store, &edit, &now).is_err(), "no bot");
        for bad in [
            json!({ "type": "event", "source": "linear", "events": ["assigned"] }),
            json!({ "type": "event", "source": "pr", "events": [] }),
            json!({ "type": "event", "source": "pr", "events": ["ci_broke"] }),
        ] {
            assert!(
                save_sent(&store, &input(bad.clone()), &now).is_err(),
                "{bad}"
            );
        }
        let event = save_sent(
            &store,
            &input(json!({ "type": "event", "source": "pr", "events": ["ci_failed"] })),
            &now,
        )
        .unwrap();
        assert_eq!(event["nextRunAt"], json!(null));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_precheck_holds_a_run_back_unless_it_exits_zero() {
        let dir = std::env::temp_dir();
        let dir = dir.to_str().unwrap();
        let limit = Duration::from_secs(10);
        assert_eq!(precheck("exit 0", dir, limit).await, Ok(()));
        assert_eq!(
            precheck("exit 3", dir, limit).await,
            Err("precheck exited 3".into())
        );
        assert_eq!(
            precheck("sleep 5", dir, Duration::from_millis(100)).await,
            Err("precheck timed out".into())
        );
        // Nothing of the server's own environment reaches it.
        assert_eq!(
            precheck("test -z \"$CARGO_MANIFEST_DIR\"", dir, limit).await,
            Ok(())
        );
    }

    #[test]
    fn webhook_secrets_live_in_the_secret_store() {
        let userdata = std::env::temp_dir().join(format!(
            "domovoi-webhook-secrets-{}",
            crate::util::new_uuid()
        ));
        std::fs::create_dir_all(&userdata).unwrap();
        let store = Store::new(Db::open_in_memory().unwrap()).with_blobs(&userdata);
        let now = at("2026-11-13T12:00:00Z");
        let column = |id: &str| -> (Option<String>, Option<String>) {
            store
                .db()
                .with(|c| {
                    c.query_row(
                        "SELECT webhook_secret, webhook_secret_key FROM scheduled_tasks WHERE task_id = ?1",
                        params![id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                })
                .unwrap()
        };
        let hook = input(
            json!({ "type": "webhook", "signature": { "header": "x-sig", "encoding": "hex", "prefix": "", "secret": "s3cret" } }),
        );
        let task = save_sent(&store, &hook, &now).unwrap();
        assert_eq!(task["webhook"]["hasSecret"], true);
        let name = crate::secrets::webhook_secret_name("task-1");
        assert_eq!(
            column("task-1"),
            (None, Some(name.clone())),
            "no plain text in the row"
        );
        assert_eq!(
            webhook_credentials(&store, "task-1")
                .unwrap()
                .unwrap()
                .1
                .as_deref(),
            Some("s3cret")
        );
        // A re-save without a secret keeps the stored one.
        let mut resave = hook.clone();
        resave["schedule"]["signature"]
            .as_object_mut()
            .unwrap()
            .remove("secret");
        save_sent(&store, &resave, &now).unwrap();
        assert_eq!(
            crate::secrets::server_secret(&userdata, &name)
                .unwrap()
                .as_deref(),
            Some("s3cret")
        );
        // Turning the check off forgets the secret.
        let plain = input(json!({ "type": "webhook" }));
        let task = save_sent(&store, &plain, &now).unwrap();
        assert_eq!(task["webhook"]["hasSecret"], false);
        assert_eq!(
            crate::secrets::server_secret(&userdata, &name).unwrap(),
            None
        );

        // A row an older server wrote moves at start, and its secret still verifies.
        save_sent(&store, &hook, &now).unwrap();
        store
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE scheduled_tasks SET webhook_secret = 'old', webhook_secret_key = NULL WHERE task_id = 'task-1'",
                    [],
                )
            })
            .unwrap();
        crate::secrets::remove_server_secret(&userdata, &name).unwrap();
        assert_eq!(move_webhook_secrets(&store), 1);
        assert_eq!(
            move_webhook_secrets(&store),
            0,
            "moving twice moves nothing"
        );
        assert_eq!(column("task-1"), (None, Some(name.clone())));
        assert_eq!(
            webhook_credentials(&store, "task-1")
                .unwrap()
                .unwrap()
                .1
                .as_deref(),
            Some("old")
        );
        // A deleted task takes its secret along.
        delete(&store, "task-1").unwrap();
        assert_eq!(
            crate::secrets::server_secret(&userdata, &name).unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn a_webhook_upsert_keeps_what_it_does_not_send() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        let dedupe = json!({ "replayKey": "{{headers.x-delivery}}" });
        let filters = json!([{ "path": "body.ref", "op": "equals", "value": "main" }, { "path": "body.kind", "op": "in", "value": ["a"] }, { "path": "query.t", "op": "exists" }]);
        let hook = |more: Value| {
            let mut sent = json!({ "type": "webhook" });
            sent.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            input(sent)
        };
        let task = save_sent(
            &store,
            &hook(json!({ "maxDeliveryAgeMinutes": 60, "dedupe": dedupe, "filters": filters })),
            &now,
        )
        .unwrap();
        assert_eq!(
            task["schedule"],
            json!({ "type": "webhook", "signature": null, "maxDeliveryAgeMinutes": 60, "dedupe": dedupe, "filters": filters })
        );
        // Nothing sent: the age limit is not kept, the templates and filters are.
        let task = save_sent(&store, &hook(json!({})), &now).unwrap();
        assert_eq!(
            task["schedule"],
            json!({ "type": "webhook", "signature": null, "maxDeliveryAgeMinutes": null, "dedupe": dedupe, "filters": filters })
        );
        // `null` filters are filters not sent; `null` templates are no templates.
        let task = save_sent(
            &store,
            &hook(json!({ "filters": null, "dedupe": null })),
            &now,
        )
        .unwrap();
        assert_eq!(
            task["schedule"],
            json!({ "type": "webhook", "signature": null, "maxDeliveryAgeMinutes": null, "filters": filters })
        );
        let task = save_sent(&store, &hook(json!({ "filters": [] })), &now).unwrap();
        assert_eq!(
            task["schedule"],
            json!({ "type": "webhook", "signature": null, "maxDeliveryAgeMinutes": null })
        );
        // A secret request is something Domovoi cannot answer; a signature needs a secret.
        let signature = json!({ "header": "x-sig", "encoding": "base64", "prefix": "" });
        let mut with_ref = signature.clone();
        with_ref["secretRef"] = json!("secret-1");
        assert_eq!(
            save_sent(&store, &hook(json!({ "signature": with_ref })), &now)
                .unwrap_err()
                .message,
            "That secret request is no longer available. Ask for the secret again."
        );
        assert_eq!(
            save_sent(&store, &hook(json!({ "signature": signature })), &now)
                .unwrap_err()
                .message,
            "A webhook signature check needs a signing secret."
        );
    }

    #[test]
    fn an_upsert_reads_its_payload_as_leniently_as_before() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        // Fields of another type count as not sent: the id comes from the
        // command id, the task is disabled, made by the user on the web.
        let mut sent = input(json!({ "type": "interval", "everyMs": 60_000 }));
        for (key, value) in [
            ("id", json!(7)),
            ("commandId", json!("c1")),
            ("enabled", json!("yes")),
            ("createdBy", json!(null)),
            ("creationSource", json!(1)),
            ("threadMode", json!(false)),
            ("threadId", json!(null)),
        ] {
            sent[key] = value;
        }
        sent.as_object_mut().unwrap().remove("workspaceStrategy");
        let task = save_sent(&store, &sent, &now).unwrap();
        assert_eq!(
            (
                task["id"].as_str(),
                task["enabled"].as_bool(),
                task["nextRunAt"].is_null()
            ),
            (Some("scheduled-task:c1"), Some(false), true)
        );
        assert_eq!(
            (
                task["createdBy"].as_str(),
                task["creationSource"].as_str(),
                task["threadMode"].as_str()
            ),
            (Some("user"), Some("web"), Some("new_thread"))
        );
        assert_eq!(
            task["workspaceStrategy"],
            json!({ "type": "root" }),
            "a task saved without one works in the project's folder"
        );
        let stored: String = store
            .db()
            .with(|c| {
                c.query_row(
                    "SELECT workspace_strategy_json FROM scheduled_tasks",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(stored, "null", "and its row says so, as it did");
        // What the table has no default for, it refuses.
        for (key, column) in [
            ("title", "title"),
            ("prompt", "prompt"),
            ("runtimeMode", "runtime_mode"),
            ("interactionMode", "interaction_mode"),
        ] {
            let mut sent = input(json!({ "type": "interval", "everyMs": 60_000 }));
            sent.as_object_mut().unwrap().remove(key);
            let refused = save_sent(&store, &sent, &now).unwrap_err();
            assert_eq!(
                refused,
                task_error_cause(
                    "Could not save schedule task.",
                    Some("task-1"),
                    format!("NOT NULL constraint failed: scheduled_tasks.{column}")
                )
            );
        }
        // A schedule or a model selection that is not one is not a payload.
        for (key, value) in [
            ("schedule", json!({ "type": "interval" })),
            ("schedule", json!("hourly")),
            (
                "schedule",
                json!({ "type": "webhook", "signature": "none" }),
            ),
            ("modelSelection", json!(null)),
        ] {
            let mut sent = input(json!({ "type": "interval", "everyMs": 60_000 }));
            sent[key] = value;
            assert!(
                serde_json::from_value::<UpsertInput>(sent.clone()).is_err(),
                "{sent}"
            );
        }
        // A kind of schedule this build does not know is kept as sent and never due.
        let mut sent = input(json!({ "type": "lunar", "expression": "0 9 * * *" }));
        sent["id"] = json!("task-cron");
        let task = save_sent(&store, &sent, &now).unwrap();
        assert_eq!(
            (task["schedule"].clone(), task["nextRunAt"].clone()),
            (
                json!({ "type": "lunar", "expression": "0 9 * * *" }),
                json!(null)
            )
        );
    }

    /// A row as the server wrote it before its tasks were records: the JSON
    /// columns hold what the client sent, in the client's key order.
    fn insert_row(
        store: &Store,
        id: &str,
        schedule: &str,
        strategy: &str,
        model: &str,
        token: Option<&str>,
    ) {
        store
            .db()
            .with(|c| {
                c.execute(
                    "INSERT INTO scheduled_tasks VALUES (?1, 'Old', 'Summarize', 1, ?2, 'p1', NULL, 'new_thread', ?3, ?4, 'full-access', 'plan', 'agent', 'mcp',
                       '2025-03-01T08:00:00.000Z', '2025-03-02T09:30:00.500Z', '2999-01-01T00:00:00.000Z', NULL, 'never', NULL, 3, ?5, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 0)",
                    params![id, schedule, strategy, model, token],
                )
            })
            .unwrap();
    }

    /// A webhook delivery, replay key and open window of `task`.
    fn insert_webhook_rows(store: &Store, task: &str) {
        store
            .db()
            .with(|c| {
                c.execute(
                    "INSERT INTO scheduled_task_webhook_deliveries VALUES (?2, ?1, '2026-11-13T12:00:00.000Z', 'POST', NULL, 0, 'ran', 0, NULL, '[]', NULL, '', '{}', '', 0, NULL, 'run')",
                    params![task, format!("{task}-d1")],
                )?;
                c.execute("INSERT INTO scheduled_task_webhook_replay_keys VALUES (?1, 'k', ?2, 0)", params![task, format!("{task}-d1")])?;
                c.execute("INSERT INTO scheduled_task_webhook_pending VALUES (?2, ?1, 'k', 0, 'open', '{}', '[]')", params![task, format!("{task}-d2")])
            })
            .unwrap();
    }

    fn webhook_rows(store: &Store, task: &str) -> i64 {
        TASK_TABLES
            .iter()
            .map(|table| {
                store
                    .db()
                    .with(|c| {
                        c.query_row(
                            &format!("SELECT COUNT(*) FROM {table} WHERE task_id = ?1"),
                            params![task],
                            |r| r.get::<_, i64>(0),
                        )
                    })
                    .unwrap()
            })
            .sum()
    }

    fn bind_row(store: &Store, task: &str, thread: &str) {
        store.db().with(|c| c.execute("UPDATE scheduled_tasks SET thread_id = ?2, thread_mode = 'continue' WHERE task_id = ?1", params![task, thread])).unwrap();
    }

    #[test]
    fn startup_deletes_tasks_whose_thread_is_gone() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let (schedule, root, model) = (
            r#"{"type":"interval","everyMs":3600000}"#,
            r#"{"type":"root"}"#,
            r#"{"instanceId":"codex","model":"gpt-5"}"#,
        );
        insert_row(&store, "bound", schedule, root, model, None);
        insert_row(&store, "unbound", schedule, root, model, None);
        bind_row(&store, "bound", "gone");
        assert_eq!(sweep_deleted_threads(&store), 1);
        let left: Vec<String> = list(&store)
            .unwrap()
            .into_iter()
            .map(|t| t.id.as_str().to_owned())
            .collect();
        assert_eq!(left, ["unbound"]);
    }

    #[test]
    fn a_task_keeps_its_last_runs_newest_first() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let (schedule, root, model) = (
            r#"{"type":"interval","everyMs":3600000}"#,
            r#"{"type":"root"}"#,
            r#"{"instanceId":"codex","model":"gpt-5"}"#,
        );
        insert_row(&store, "a", schedule, root, model, None);
        insert_row(&store, "b", schedule, root, model, None);
        for n in 0..55 {
            let (key, at) = (format!("m{n}"), format!("2026-11-13T12:{:02}:00.000Z", n));
            let entry = HistoryEntry {
                key: &key,
                status: "sent",
                task_id: "a",
                started_iso: &at,
                trigger: Trigger::Scheduled,
                thread_id: Some("t1"),
                message_id: Some(&key),
                error: None,
            };
            record_history(&store, &entry);
        }
        let failed = HistoryEntry {
            key: "b1",
            status: "failed",
            task_id: "b",
            started_iso: "2026-11-13T13:00:00.000Z",
            trigger: Trigger::Manual,
            thread_id: None,
            message_id: None,
            error: Some("No provider."),
        };
        record_history(&store, &failed);

        let runs = list_runs(&store, Some("a"), 50).unwrap();
        assert_eq!(runs.len(), 50, "only the last fifty are kept");
        assert_eq!(
            (runs[0].started_at.as_str(), runs[0].status.as_str()),
            ("2026-11-13T12:54:00.000Z", "sent"),
            "a run its thread does not have"
        );
        assert_eq!(list_runs(&store, Some("a"), 3).unwrap().len(), 3);
        let latest: Vec<(String, String, Option<String>)> = list_runs(&store, None, 50)
            .unwrap()
            .into_iter()
            .map(|r| (r.task_id, r.status, r.error))
            .collect();
        assert_eq!(
            latest,
            [
                ("b".into(), "failed".into(), Some("No provider.".into())),
                ("a".into(), "sent".into(), None)
            ]
        );

        delete(&store, "a").unwrap();
        assert!(
            list_runs(&store, Some("a"), 50).unwrap().is_empty(),
            "a deleted task's runs go with it"
        );
    }

    #[test]
    fn a_deleted_task_takes_its_webhook_rows_along() {
        let store = Store::new(Db::open_in_memory().unwrap());
        insert_row(
            &store,
            "hook",
            r#"{"type":"webhook"}"#,
            r#"{"type":"root"}"#,
            r#"{"instanceId":"codex","model":"gpt-5"}"#,
            Some("tok"),
        );
        insert_row(
            &store,
            "other",
            r#"{"type":"webhook"}"#,
            r#"{"type":"root"}"#,
            r#"{"instanceId":"codex","model":"gpt-5"}"#,
            Some("tok2"),
        );
        insert_webhook_rows(&store, "hook");
        insert_webhook_rows(&store, "other");
        delete(&store, "hook").unwrap();
        assert!(find(&store, "hook").unwrap().is_none());
        assert_eq!(
            (webhook_rows(&store, "hook"), webhook_rows(&store, "other")),
            (0, 3)
        );
    }

    #[test]
    fn a_deleted_thread_takes_its_tasks_along_and_a_moved_one_moves_them() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let (schedule, root, model) = (
            r#"{"type":"interval","everyMs":3600000}"#,
            r#"{"type":"root"}"#,
            r#"{"instanceId":"codex","model":"gpt-5"}"#,
        );
        for id in ["bound", "also-bound", "elsewhere", "unbound"] {
            insert_row(&store, id, schedule, root, model, None);
        }
        bind_row(&store, "bound", "t1");
        bind_row(&store, "also-bound", "t1");
        bind_row(&store, "elsewhere", "t2");
        insert_webhook_rows(&store, "bound");

        move_thread_tasks(&store, "t2", "p2");
        let moved = find(&store, "elsewhere").unwrap().unwrap();
        assert_eq!(
            (
                moved.project_id.as_str(),
                moved.thread_id.as_ref().map(|t| t.as_str())
            ),
            ("p2", Some("t2"))
        );
        assert_eq!(
            find(&store, "bound").unwrap().unwrap().project_id.as_str(),
            "p1",
            "other threads' tasks stay"
        );

        assert_eq!(delete_for_thread(&store, "t1"), 2);
        let left: Vec<String> = list(&store)
            .unwrap()
            .into_iter()
            .map(|t| t.id.as_str().to_owned())
            .collect();
        assert_eq!(left.len(), 2);
        assert!(
            left.contains(&"elsewhere".to_owned()) && left.contains(&"unbound".to_owned()),
            "{left:?}"
        );
        assert_eq!(webhook_rows(&store, "bound"), 0);
        assert_eq!(delete_for_thread(&store, "t1"), 0, "nothing left to delete");
    }

    #[test]
    fn rows_of_the_server_before_tasks_were_records_are_read_as_they_were_sent() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let model = r#"{"model":"gpt-5","instanceId":"codex","options":[{"id":"reasoningEffort","value":"high"},{"id":"fastMode","value":true}]}"#;
        let rows = [
            (
                "a",
                r#"{"everyMs":7200000,"type":"interval"}"#,
                r#"{"type":"worktree","baseRef":"main","branch":"nightly","startFromOrigin":true}"#,
            ),
            (
                "b",
                r#"{"type":"fixed_time","timeOfDay":"09:30","weekdays":[1,2,3,4,5]}"#,
                r#"{"type":"existing_worktree","worktreePath":"/w","branch":"main"}"#,
            ),
            (
                "c",
                r#"{"type":"fixed_time","timeOfDay":"7:05"}"#,
                r#"{"type":"root"}"#,
            ),
            (
                "d",
                r#"{"type":"once","runAt":"2999-02-03T04:05:06.000Z"}"#,
                r#"{"type":"root","branch":"main"}"#,
            ),
            (
                "e",
                r#"{"type":"webhook","signature":null,"maxDeliveryAgeMinutes":null}"#,
                r#"{"type":"root"}"#,
            ),
            (
                "f",
                r#"{"type":"webhook","signature":{"header":"x-sig","encoding":"hex","prefix":"sha256="},"maxDeliveryAgeMinutes":60,"dedupe":{"replayKey":"{{request}}","coalesceKey":"{{body.ref}}","coalesceWindowSeconds":30},"filters":[{"path":"body.ref","op":"equals","value":"main"},{"path":"body.a","op":"notEquals","value":"x"},{"path":"headers.e","op":"startsWith","value":"p"},{"path":"body.kind","op":"in","value":["a","b c"]},{"path":"query.t","op":"exists"}]}"#,
                r#"{"type":"root"}"#,
            ),
            (
                "g",
                r#"{"type":"lunar","expression":"0 9 * * *"}"#,
                r#"{"type":"root"}"#,
            ),
        ];
        for (id, schedule, strategy) in rows {
            insert_row(&store, id, schedule, strategy, model, Some("tok"));
        }
        let listed = list(&store).unwrap();
        assert_eq!(listed.len(), rows.len());
        for ((id, schedule, strategy), task) in rows.iter().zip(&listed) {
            let webhook = schedule.contains("\"webhook\"");
            let mut expected = json!({
                "id": id, "title": "Old", "prompt": "Summarize", "enabled": true, "schedule": serde_json::from_str::<Value>(schedule).unwrap(),
                "projectId": "p1", "threadId": null, "threadMode": "new_thread", "workspaceStrategy": serde_json::from_str::<Value>(strategy).unwrap(),
                "modelSelection": serde_json::from_str::<Value>(model).unwrap(), "runtimeMode": "full-access", "interactionMode": "plan",
                "createdBy": "agent", "creationSource": "mcp", "createdAt": "2025-03-01T08:00:00.000Z", "updatedAt": "2025-03-02T09:30:00.500Z",
                "nextRunAt": "2999-01-01T00:00:00.000Z", "lastRunAt": null, "lastRunStatus": "never", "lastRunError": null, "runCount": 3,
            });
            if webhook {
                expected["webhook"] = json!({ "path": format!("/api/hooks/{id}/tok"), "url": null, "hasSecret": false });
            }
            assert_eq!(json!(task), expected, "{id}");
        }
        // An edit that keeps the schedule names the row's own spelling of it,
        // so the pending run stays where the row has it.
        let mut edit = input(json!({ "type": "interval", "everyMs": 7_200_000 }));
        edit["id"] = json!("a");
        let saved = save_sent(&store, &edit, &at("2026-11-13T12:00:00Z")).unwrap();
        assert_eq!(
            (
                saved["nextRunAt"].as_str(),
                saved["createdBy"].as_str(),
                saved["runCount"].as_u64()
            ),
            (Some("2999-01-01T00:00:00.000Z"), Some("agent"), Some(3))
        );
        let text: String = store
            .db()
            .with(|c| {
                c.query_row(
                    "SELECT schedule_json FROM scheduled_tasks WHERE task_id = 'a'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(text, r#"{"type":"interval","everyMs":7200000}"#);
    }

    #[test]
    fn a_row_that_is_no_task_is_left_out_of_lists_and_cannot_be_loaded() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let model = r#"{"instanceId":"codex","model":"gpt-5"}"#;
        insert_row(
            &store,
            "good",
            r#"{"type":"interval","everyMs":60000}"#,
            "null",
            model,
            None,
        );
        insert_row(
            &store,
            "no-schedule",
            "null",
            r#"{"type":"root"}"#,
            model,
            None,
        );
        insert_row(
            &store,
            "half-a-schedule",
            r#"{"type":"interval"}"#,
            r#"{"type":"root"}"#,
            model,
            None,
        );
        insert_row(
            &store,
            "no-model",
            r#"{"type":"interval","everyMs":60000}"#,
            r#"{"type":"root"}"#,
            "null",
            None,
        );
        store
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE scheduled_tasks SET next_run_at = '2020-01-01T00:00:00.000Z'",
                    [],
                )
            })
            .unwrap();
        let listed = list(&store).unwrap();
        assert_eq!(
            listed.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["good"]
        );
        assert_eq!(
            listed[0].workspace_strategy,
            WorkspaceStrategy::Root { branch: None },
            "saved without one: the project's folder"
        );
        let now = at("2026-11-13T12:00:00Z");
        assert_eq!(
            due_tasks(&store, &now).unwrap().len(),
            1,
            "the timer goes on with the others"
        );
        let still_due: i64 = store
            .db()
            .with(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM scheduled_tasks WHERE next_run_at IS NOT NULL",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(
            still_due, 1,
            "and does not look at the unreadable ones again"
        );
        let unreadable = find(&store, "half-a-schedule").unwrap_err();
        assert_eq!(
            (
                unreadable.message.as_str(),
                unreadable.task_id.as_deref(),
                unreadable.cause.is_some()
            ),
            (
                "Could not load schedule task.",
                Some("half-a-schedule"),
                true
            )
        );
        // It can still be deleted, or saved over.
        delete(&store, "no-model").unwrap();
        assert!(find(&store, "no-model").unwrap().is_none());
    }

    #[test]
    fn a_reservation_holds_the_task_until_dropped_and_fails_an_unrecorded_run() {
        let store = Store::new(Db::open_in_memory().unwrap());
        save_sent(
            &store,
            &input(json!({ "type": "interval", "everyMs": 60_000 })),
            &at("2026-11-13T12:00:00Z"),
        )
        .unwrap();
        let task = find(&store, "task-1").unwrap().unwrap();
        let active = Arc::default();
        let held = Reservation::take(&active, &store, &task).expect("free");
        assert!(
            Reservation::take(&active, &store, &task).is_none(),
            "a running task does not start again"
        );
        store
            .db()
            .with(|c| c.execute("UPDATE scheduled_tasks SET last_run_status = 'running'", []))
            .unwrap();
        drop(held); // the run ended without recording (a panic)
        assert_eq!(
            find(&store, "task-1").unwrap().unwrap().last_run_status,
            ScheduledTaskRunStatus::Failed
        );
        let mut again = Reservation::take(&active, &store, &task).expect("free again");
        again.recorded = true;
        drop(again);
        assert!(crate::util::locked(&active).is_empty());
    }

    #[test]
    fn restart_recovery_fails_running_rows_and_moves_them_on() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let now = at("2026-11-13T12:00:00Z");
        save_sent(
            &store,
            &input(json!({ "type": "interval", "everyMs": 60_000 })),
            &now,
        )
        .unwrap();
        store.db().with(|c| c.execute("UPDATE scheduled_tasks SET last_run_status = 'running', last_run_at = '2026-11-13T12:01:00.000Z'", [])).unwrap();
        let later = at("2026-11-13T13:00:00Z");
        assert!(
            due_tasks(&store, &later).unwrap().is_empty(),
            "running rows are never due"
        );
        assert_eq!(recover_interrupted(&store, &later), 1);
        let task = find(&store, "task-1").unwrap().unwrap();
        assert_eq!(
            (task.last_run_status.as_str(), task.run_count),
            ("failed", 0),
            "it was never sent"
        );
        assert_eq!(
            task.last_run_error.as_deref(),
            Some("Run was interrupted by a server restart.")
        );
        assert_eq!(
            task.next_run_at.as_ref().map(WireTime::as_str),
            Some("2026-11-13T13:01:00.000Z")
        );
        assert_eq!(
            due_tasks(&store, &at("2026-11-13T13:01:00Z"))
                .unwrap()
                .len(),
            1
        );
    }

    /// `task-1` with `schedule`, as a crash leaves it: running since `started`.
    fn interrupted(schedule: Value, saved: &str, started: &str) -> Store {
        let store = Store::new(Db::open_in_memory().unwrap());
        save_sent(&store, &input(schedule), &at(saved)).unwrap();
        let sql = "UPDATE scheduled_tasks SET last_run_status = 'running', last_run_at = ?1";
        store
            .db()
            .with(|c| c.execute(sql, params![started]))
            .unwrap();
        store
    }

    /// The next run and the run count once the server is back at `now`.
    fn recovered(store: &Store, now: &str) -> (Option<String>, u64) {
        assert_eq!(recover_interrupted(store, &at(now)), 1);
        let task = find(store, "task-1").unwrap().unwrap();
        let next = task.next_run_at.map(|next| next.as_str().to_owned());
        (next, task.run_count)
    }

    fn receipt_of(store: &Store, started: &str, trigger: Trigger) {
        let key = fire_key("task-1", started.parse().unwrap(), trigger);
        store
            .put_command_receipt(&run_command_id(&key), &json!({ "sequence": 1 }))
            .unwrap();
    }

    const SAVED: &str = "2026-11-13T12:00:00Z";

    #[test]
    fn a_one_time_run_that_was_never_sent_runs_after_a_restart() {
        let once = json!({ "type": "once", "runAt": "2026-11-14T09:00:00.000Z" });
        let started = "2026-11-14T09:00:00.120Z";
        let back = "2026-11-14T15:00:00Z";
        let store = interrupted(once.clone(), SAVED, started);
        let slot = Some("2026-11-14T09:00:00.000Z".to_owned());
        assert_eq!(recovered(&store, back), (slot, 0));
        assert_eq!(due_tasks(&store, &at(back)).unwrap().len(), 1);

        for trigger in [Trigger::Scheduled, Trigger::Manual] {
            let store = interrupted(once.clone(), SAVED, started);
            receipt_of(&store, started, trigger);
            assert_eq!(recovered(&store, back), (None, 1), "it was sent");
        }

        let store = interrupted(once.clone(), SAVED, started);
        store
            .db()
            .with(|c| c.execute_batch("ALTER TABLE command_receipts RENAME TO gone"))
            .unwrap();
        assert_eq!(recovered(&store, back), (None, 1), "nobody can tell");

        let store = interrupted(once, SAVED, started);
        let late = recovered(&store, "2026-11-24T15:00:00Z");
        assert_eq!(late, (None, 1), "its receipt can be gone");
    }

    #[test]
    fn a_fixed_time_slot_that_was_never_sent_is_kept_for_ten_minutes() {
        // 09:00 CET is 08:00Z.
        let daily = json!({ "type": "fixed_time", "timeOfDay": "09:00" });
        let slot = Some("2026-11-14T08:00:00.000Z".to_owned());
        let tomorrow = Some("2026-11-15T08:00:00.000Z".to_owned());
        let started = "2026-11-14T08:00:00.120Z";
        let store = interrupted(daily.clone(), SAVED, started);
        assert_eq!(recovered(&store, "2026-11-14T08:05:00Z"), (slot.clone(), 0));
        let store = interrupted(daily.clone(), SAVED, started);
        assert_eq!(
            recovered(&store, "2026-11-14T08:11:00Z"),
            (tomorrow.clone(), 0)
        );
        let store = interrupted(daily.clone(), SAVED, started);
        receipt_of(&store, started, Trigger::Scheduled);
        assert_eq!(recovered(&store, "2026-11-14T08:05:00Z"), (tomorrow, 1));
        // A run by hand just before the slot does not use it up.
        let by_hand = "2026-11-14T07:59:00.000Z";
        let store = interrupted(daily, SAVED, by_hand);
        receipt_of(&store, by_hand, Trigger::Manual);
        assert_eq!(recovered(&store, "2026-11-14T08:05:00Z"), (slot, 1));
    }

    #[test]
    fn a_clock_that_steps_back_does_not_run_a_slot_twice() {
        let after = |schedule: Value| {
            let started = "2026-11-14T08:00:00.000Z";
            let store = interrupted(schedule, SAVED, started);
            let task = find(&store, "task-1").unwrap().unwrap();
            next_run_after_run(&task, &at("2026-11-14T07:59:30Z")).unwrap()
        };
        assert_eq!(
            after(json!({ "type": "fixed_time", "timeOfDay": "09:00" })),
            "2026-11-15T08:00:00.000Z"
        );
        assert_eq!(
            after(json!({ "type": "interval", "everyMs": 60_000 })),
            "2026-11-14T08:01:00.000Z"
        );
    }

    #[test]
    fn an_edit_keeps_the_pending_run_of_a_floored_interval_and_the_source() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let sent = |every_ms: u64, source: &str| {
            let mut sent = input(json!({ "type": "interval", "everyMs": every_ms }));
            sent["creationSource"] = json!(source);
            sent
        };
        let task = save_sent(&store, &sent(5, "mcp"), &at(SAVED)).unwrap();
        assert_eq!(task["nextRunAt"], "2026-11-13T12:01:00.000Z");
        let edited = save_sent(&store, &sent(60_000, "web"), &at("2026-11-13T12:00:30Z")).unwrap();
        assert_eq!(
            (&edited["nextRunAt"], &edited["creationSource"]),
            (&json!("2026-11-13T12:01:00.000Z"), &json!("mcp"))
        );
    }

    #[tokio::test]
    async fn a_sent_run_is_followed_again_after_a_restart() {
        use crate::orchestration::commands::Orchestrator;
        let store = Store::new(Db::open_in_memory().unwrap());
        let root = std::env::temp_dir();
        let project = json!({
            "id": "p1", "title": "p", "hasCustomTitle": false, "autoPull": false, "workspaceRoot": root,
            "defaultModelSelection": null, "scripts": [], "createdAt": "t", "updatedAt": "t",
        });
        store
            .create_project(serde_json::from_value(project).unwrap(), None)
            .unwrap();
        let (orchestrator, _effects) = Orchestrator::new(store);
        let store = orchestrator.store();
        let every_hour = json!({ "type": "interval", "everyMs": 3_600_000 });
        save_sent(store, &input(every_hour), &at(SAVED)).unwrap();
        let task = find(store, "task-1").unwrap().unwrap();
        let launch = occurrence_launch(&task, "c1", "m1");
        let launched = orchestrator.launch_thread(launch).await.unwrap();
        let sent = |started_iso: &str, message_id: &str| SentRun {
            task_id: "task-1".into(),
            started_iso: started_iso.into(),
            thread_id: launched.thread_id.as_str().into(),
            message_id: message_id.into(),
        };
        let last = "2026-11-13T13:00:00.000Z";
        for run in [sent("2026-11-13T12:30:00.000Z", "m0"), sent(last, "m1")] {
            record_history(
                store,
                &HistoryEntry {
                    key: &run.message_id,
                    status: "sent",
                    task_id: &run.task_id,
                    started_iso: &run.started_iso,
                    trigger: Trigger::Scheduled,
                    thread_id: Some(&run.thread_id),
                    message_id: Some(&run.message_id),
                    error: None,
                },
            );
        }
        let set_status = |status: &str| {
            let sql = "UPDATE scheduled_tasks SET last_run_status = ?1, last_run_at = ?2";
            store
                .db()
                .with(|c| c.execute(sql, params![status, last]))
                .unwrap();
        };
        set_status("succeeded");
        assert_eq!(runs_to_follow(store), [sent(last, "m1")], "only the last");
        set_status("failed");
        assert_eq!(runs_to_follow(store), [], "its end is known");
    }

    #[tokio::test]
    async fn a_fresh_session_waits_for_the_last_runs_background_work() {
        use crate::orchestration::commands::Orchestrator;
        use domovoi_model::typed::EventBody;
        let store = Store::new(Db::open_in_memory().unwrap());
        let project = json!({
            "id": "p1", "title": "p", "hasCustomTitle": false, "autoPull": false, "workspaceRoot": std::env::temp_dir(),
            "defaultModelSelection": null, "scripts": [], "createdAt": "t", "updatedAt": "t",
        });
        store
            .create_project(serde_json::from_value(project).unwrap(), None)
            .unwrap();
        let (orchestrator, _effects) = Orchestrator::new(store);
        let store = orchestrator.store();
        let every_hour = json!({ "type": "interval", "everyMs": 3_600_000 });
        save_sent(store, &input(every_hour), &at(SAVED)).unwrap();
        let task = find(store, "task-1").unwrap().unwrap();
        let message = format!("{MESSAGE_ID_PREFIX}task-1:1:scheduled");
        let launch = occurrence_launch(&task, "c1", &message);
        let launched = orchestrator.launch_thread(launch).await.unwrap();
        let thread = launched.thread_id.as_str();
        let save = |body: EventBody| {
            store
                .append_event(thread, body, &Default::default())
                .unwrap();
        };
        let mut run = (*store.records::<Run>(thread).unwrap()[0]).clone();
        let mut provider = (*store.records::<ProviderThread>(thread).unwrap()[0]).clone();
        run.provider_thread_id = Some(provider.id.clone());
        run.status = RunStatus::Running;
        save(EventBody::RunUpdated(Box::new(run.clone())));
        let check = |fresh| unfinished_occurrence(store, "task-1", thread, fresh);
        assert_eq!(check(true), None, "nothing in the background");

        let mut work = |awaited: bool| {
            let pending = json!([{ "taskId": "build", "awaited": awaited, "kind": "command" }]);
            provider.pending_background_tasks = serde_json::from_value(pending).unwrap();
            save(EventBody::ProviderThreadUpdated(Box::new(provider.clone())));
        };
        work(false);
        assert_eq!(check(true), None, "work nobody waits for");
        work(true);
        assert_eq!(check(true), Some(Unfinished::AwaitingBackground));
        assert_eq!(check(false), None, "the same session goes on");
        assert_eq!(
            unfinished_occurrence(store, "task-2", thread, true),
            None,
            "another task's run"
        );

        run.status = RunStatus::Completed;
        save(EventBody::RunUpdated(Box::new(run.clone())));
        assert_eq!(check(true), None, "left behind by a run that ended");
        run.status = RunStatus::Queued;
        save(EventBody::RunUpdated(Box::new(run)));
        assert_eq!(check(false), Some(Unfinished::Queued));
    }
}
