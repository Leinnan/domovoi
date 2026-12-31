//! Provider accounts' usage limits: read when a provider is checked and,
//! while a client watches, every few minutes from what already runs (Codex's
//! `account/rateLimits/read` on the app-server of its turns, Antigravity's
//! quota service), and as the providers report them while they run (Claude's
//! `rate_limit_event` and the quota its adapter reads through an open
//! session, Codex's `account/rateLimits/updated`, what pi's requests
//! bring back for the accounts it is signed in to). Each update
//! replaces the windows it names; the provider list shows the latest. Kept in
//! a file, so a restarted server shows them (with when they were checked)
//! before a provider reports again.
//!
//! A turn a limit stopped fails as `usage_limit` with the time the limit
//! resets, which the thread's limit recovery (`usage_recovery`) waits for.

#![expect(
    clippy::disallowed_types,
    reason = "the providers' rate limit messages, read as each sends them"
)]

use domovoi_model::typed::{
    ForwardList, ServerProviderUsageLimits, ServerProviderUsageWindow,
    ServerProviderUsageWindowKind, Timestamp,
};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

static LIMITS: RwLock<Option<HashMap<String, ServerProviderUsageLimits>>> = RwLock::new(None);
static FILE: OnceLock<PathBuf> = OnceLock::new();

const SESSION_MINS: u64 = 5 * 60;
const WEEK_MINS: u64 = 7 * 24 * 60;
const MONTH_MINS: u64 = 30 * 24 * 60;

/// Loads the limits remembered in `dir` and remembers new ones there.
pub fn init(dir: &std::path::Path) {
    let file = dir.join("provider-usage-limits.json");
    if let Some(saved) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, ServerProviderUsageLimits>>(&t).ok())
    {
        let mut all = LIMITS.write().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        for (instance, limits) in saved {
            all.entry(instance).or_insert(limits);
        }
    }
    let _ = FILE.set(file);
}

/// Writes the limits to the file and tells clients (something changed).
fn changed() {
    if let Some(file) = FILE.get() {
        let text = LIMITS
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|all| serde_json::to_string(all).unwrap_or_default())
            .unwrap_or_else(|| "{}".into());
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
    crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
}

/// Whether the instance's limits were checked more than `age` ago (or never).
pub fn stale(instance: &str, age: std::time::Duration) -> bool {
    let Some(limits) = get(instance) else {
        return true;
    };
    if limits.windows.is_empty()
        && limits
            .unavailable
            .as_ref()
            .and_then(|u| u.message.as_deref())
            .is_some_and(|m| m == crate::antigravity::limits::NO_AGENT)
    {
        return true;
    }
    crate::time_fmt::millis_from_iso(limits.checked_at.as_str())
        .is_none_or(|checked| crate::time_fmt::now_millis() - checked > age.as_millis() as i64)
}

static ATTEMPTS: std::sync::Mutex<Option<HashMap<String, std::time::Instant>>> =
    std::sync::Mutex::new(None);

/// Whether the instance's limits may be asked for now by the periodic
/// refresh: not if they were asked for less than `age` ago, whatever came of
/// it. Saying yes counts as asking. (Limits a read does not bring, because it
/// failed or the account has no windows, stay [`stale`]; without this they
/// would be asked for at every tick.)
pub fn claim_attempt(instance: &str, age: std::time::Duration) -> bool {
    claim_attempt_at(instance, age, std::time::Instant::now())
}

fn claim_attempt_at(instance: &str, age: std::time::Duration, now: std::time::Instant) -> bool {
    let mut attempts = crate::util::locked(&ATTEMPTS);
    let attempts = attempts.get_or_insert_with(HashMap::new);
    if attempts
        .get(instance)
        .is_some_and(|last| now.saturating_duration_since(*last) < age)
    {
        return false;
    }
    attempts.insert(instance.to_owned(), now);
    true
}

/// The instance's limits as last reported.
pub fn get(instance: &str) -> Option<ServerProviderUsageLimits> {
    LIMITS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .get(instance)
        .cloned()
}

/// Replaces the windows `windows` names; the provider list is sent again when anything changed.
pub fn merge(instance: &str, windows: Vec<ServerProviderUsageWindow>) {
    merge_with(instance, windows, true);
}

/// As [`merge`], for windows that are only shown. A pi instance signs in to
/// several accounts: one of them at its limit must not take the instance, and
/// its models on the other accounts, out of failover.
pub fn merge_shown(instance: &str, windows: Vec<ServerProviderUsageWindow>) {
    merge_with(instance, windows, false);
}

fn merge_with(instance: &str, windows: Vec<ServerProviderUsageWindow>, limits_the_instance: bool) {
    if windows.is_empty() {
        return;
    }
    let changed = {
        let mut all = LIMITS.write().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        let checked_at = Timestamp::from(crate::time_fmt::iso_now());
        let entry = all
            .entry(instance.to_owned())
            .or_insert_with(|| ServerProviderUsageLimits {
                checked_at: checked_at.clone(),
                windows: ForwardList::default(),
                credential_fingerprint: None,
                reset_credits: None,
                external_usage: None,
                unavailable: None,
            });
        let mut list: Vec<ServerProviderUsageWindow> = entry.windows.iter().cloned().collect();
        let before = list.clone();
        for w in windows {
            match list.iter_mut().find(|old| old.id == w.id) {
                Some(old) => *old = w,
                None => list.push(w),
            }
        }
        entry.checked_at = checked_at;
        // Windows reported: they can be read after all.
        let changed = list != before || entry.unavailable.is_some();
        entry.unavailable = None;
        entry.windows = list.clone().into();
        if limits_the_instance {
            crate::failover::global().sync_from_usage_limits(instance, &list);
        }
        changed
    };
    if changed {
        self::changed();
    }
}

/// Forgets the instance's limits (its account signed out: another may sign in).
pub fn clear(instance: &str) {
    crate::failover::global().clear(instance);
    let removed = LIMITS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|all| all.remove(instance))
        .is_some();
    if removed {
        changed();
    }
}

/// Replaces all of the instance's limits with a read of them (a quota
/// service's answer, not a stream of updates).
pub fn set(instance: &str, limits: ServerProviderUsageLimits) {
    let windows: Vec<ServerProviderUsageWindow> = limits.windows.iter().cloned().collect();
    crate::failover::global().sync_from_usage_limits(instance, &windows);
    let changed = {
        let mut all = LIMITS.write().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        let same = all.get(instance).is_some_and(|old| {
            old.windows == limits.windows
                && old.unavailable == limits.unavailable
                && old.credential_fingerprint == limits.credential_fingerprint
        });
        all.insert(instance.to_owned(), limits);
        !same
    };
    if changed {
        self::changed();
    }
}

fn iso_from_epoch_seconds(v: &Value) -> Option<Timestamp> {
    iso_from_seconds(v.as_f64()?)
}

fn iso_from_seconds(secs: f64) -> Option<Timestamp> {
    (secs.is_finite() && secs > 0.0)
        .then(|| Timestamp::from(crate::time_fmt::iso_from_millis((secs * 1000.0) as i64)))
}

fn percent(v: f64) -> serde_json::Number {
    serde_json::Number::from_f64(v.clamp(0.0, 100.0)).unwrap_or_else(|| serde_json::Number::from(0))
}

fn window(
    id: &str,
    kind: ServerProviderUsageWindowKind,
    label: &str,
    used: f64,
    resets_at: Option<Timestamp>,
    mins: u64,
) -> ServerProviderUsageWindow {
    ServerProviderUsageWindow {
        id: id.to_owned(),
        kind,
        label: label.to_owned(),
        model_ids: None,
        provider_ids: None,
        used_percent: percent(used),
        resets_at,
        window_duration_mins: Some(mins),
    }
}

fn claude_period(rate_limit_type: &str) -> Option<(ServerProviderUsageWindowKind, String, u64)> {
    use ServerProviderUsageWindowKind::{Session, Weekly};
    match rate_limit_type {
        "five_hour" => Some((Session, "Session".into(), SESSION_MINS)),
        "seven_day" => Some((Weekly, "Weekly".into(), WEEK_MINS)),
        CLAUDE_WITH_EXTRA => Some((
            Weekly,
            "Weekly \u{b7} extra usage included".into(),
            WEEK_MINS,
        )),
        id => {
            let model: Vec<String> = claude_window_model(id)?
                .split('-')
                .map(|word| {
                    let mut letters = word.chars();
                    letters
                        .next()
                        .map(|first| first.to_uppercase().chain(letters).collect())
                        .unwrap_or_default()
                })
                .collect();
            Some((
                Weekly,
                format!("Weekly \u{b7} {}", model.join(" ")),
                WEEK_MINS,
            ))
        }
    }
}

/// Claude's weekly window counted with extra usage. What it means for work
/// still allowed is not said, so it is shown and holds nothing back.
const CLAUDE_WITH_EXTRA: &str = "seven_day_overage_included";
/// Claude's monthly spend limit for use past the plan's limits. Used up, the
/// plan's own windows still count.
const CLAUDE_EXTRA: &str = "extra_usage";

/// The model a Claude weekly window is for (`seven_day_opus`: `opus`), as
/// model ids write it; none for a window of all models.
pub fn claude_window_model(window_id: &str) -> Option<String> {
    window_id
        .strip_prefix("seven_day_")
        .filter(|model| !model.is_empty() && window_id != CLAUDE_WITH_EXTRA)
        .map(|model| model.to_ascii_lowercase().replace('_', "-"))
}

/// Whether a full window stops work at all.
pub fn holds_back(window_id: &str) -> bool {
    window_id != CLAUDE_EXTRA && window_id != CLAUDE_WITH_EXTRA
}

/// Whether a window limits work with `model`.
pub fn applies_to_model(window_id: &str, model: &str) -> bool {
    match claude_window_model(window_id) {
        Some(of) => model.to_ascii_lowercase().contains(&of),
        None => antigravity_pool_matches(window_id, model),
    }
}

/// Whether a Claude plan's weekly limits leave room for background work with
/// `model`, which stops at `percent` of any of them. `unread`: nothing is
/// known of them, which leaves none.
pub fn claude_week_room(
    windows: &[ServerProviderUsageWindow],
    model: &str,
    percent: u64,
    unread: bool,
) -> Result<(), String> {
    let weeks: Vec<&ServerProviderUsageWindow> = windows
        .iter()
        .filter(|w| w.kind == ServerProviderUsageWindowKind::Weekly)
        .filter(|w| holds_back(&w.id) && applies_to_model(&w.id, model))
        .collect();
    if unread && weeks.is_empty() {
        return Err("Domovoi could not read how much of your Claude plan's week is left, so background work did not start on it.".into());
    }
    let used = |w: &ServerProviderUsageWindow| w.used_percent.as_f64().unwrap_or(0.0);
    let Some(over) = weeks
        .into_iter()
        .filter(|w| used(w) >= percent as f64)
        .max_by(|a, b| used(a).total_cmp(&used(b)))
    else {
        return Ok(());
    };
    let resets = over
        .resets_at
        .as_ref()
        .map(|at| format!(" It resets at {}.", at.as_str()))
        .unwrap_or_default();
    Err(format!(
        "{:.0}% of your Claude plan's \"{}\" allowance is used, and background work stops at {percent}% to leave you the rest.{resets} Set an account for background work, or change the share, under Settings.",
        used(over).floor(),
        over.label
    ))
}

/// The windows of a Claude adapter's quota (`quota/status` and
/// `quota/status_update`): the plan's, each model's week, and extra usage. A
/// meter without a percentage says nothing to show.
pub fn claude_quota_windows(status: &Value) -> Vec<ServerProviderUsageWindow> {
    let mut out = vec![];
    for pool in status["pools"].as_array().into_iter().flatten() {
        let pool_id = pool["poolId"].as_str().unwrap_or_default();
        for meter in pool["meters"].as_array().into_iter().flatten() {
            let Some(used) = meter["usedPercent"].as_f64() else {
                continue;
            };
            let resets_at = meter["resetsAt"]
                .as_str()
                .and_then(crate::time_fmt::millis_from_iso)
                .map(|at| Timestamp::from(crate::time_fmt::iso_from_millis(at)));
            // A model's week is a pool of its own, its meter `seven_day`.
            let id = match pool_id {
                "plan" => meter["meterId"].as_str().unwrap_or_default(),
                other => other,
            };
            if id == CLAUDE_EXTRA {
                let mut extra = window(
                    id,
                    ServerProviderUsageWindowKind::Monthly,
                    "Extra usage",
                    used,
                    resets_at,
                    MONTH_MINS,
                );
                extra.window_duration_mins = None;
                out.push(extra);
            } else if let Some((kind, label, mins)) = claude_period(id) {
                out.push(window(id, kind, &label, used, resets_at, mins));
            }
        }
    }
    out
}

/// The windows a Claude `rate_limit_info` reports (utilization 0-1). Claude
/// Code sends the top-level `utilization` only past a warning threshold; every
/// event names its windows' use in `unifiedWindows`.
pub fn claude_windows(info: &Value) -> Vec<ServerProviderUsageWindow> {
    let mut out: Vec<ServerProviderUsageWindow> = vec![];
    for (id, w) in info["unifiedWindows"].as_object().into_iter().flatten() {
        let (Some((kind, label, mins)), Some(used)) =
            (claude_period(id), w["utilization"].as_f64())
        else {
            continue;
        };
        out.push(window(
            id,
            kind,
            &label,
            used * 100.0,
            iso_from_epoch_seconds(&w["resetsAt"]),
            mins,
        ));
    }
    // A limit that blocks is full, whether or not its use is given.
    let used = info["utilization"]
        .as_f64()
        .or_else(|| claude_blocked(info).then_some(1.0));
    if let (Some(id), Some(used)) = (info["rateLimitType"].as_str(), used)
        && let Some((kind, label, mins)) = claude_period(id)
        && !out.iter().any(|w| w.id == id)
    {
        out.push(window(
            id,
            kind,
            &label,
            used * 100.0,
            iso_from_epoch_seconds(&info["resetsAt"]),
            mins,
        ));
    }
    out
}

/// Whether a Claude `rate_limit_info` says the turn is blocked: rejected,
/// with no overage to carry on in.
pub fn claude_blocked(info: &Value) -> bool {
    let overage = matches!(
        info["overageStatus"].as_str(),
        Some("allowed" | "allowed_warning")
    ) || info["isUsingOverage"] == true
        || info["overageInUse"] == true;
    info["status"] == "rejected" && !overage
}

/// When a blocked Claude limit resets.
pub fn claude_reset_at(info: &Value) -> Option<Timestamp> {
    iso_from_epoch_seconds(&info["resetsAt"])
}

/// The windows of a Codex rate limit snapshot:
/// `primary` and `secondary` positions, and a monthly credit limit.
pub fn codex_windows(snapshot: &Value) -> Vec<ServerProviderUsageWindow> {
    if snapshot["limitId"].as_str().is_some_and(|id| id != "codex") {
        return vec![];
    }
    let monthly_plan = matches!(snapshot["planType"].as_str(), Some("free" | "go"));
    let mut out = vec![];
    for (id, fallback) in [
        (
            "primary",
            if monthly_plan {
                MONTH_MINS
            } else {
                SESSION_MINS
            },
        ),
        ("secondary", WEEK_MINS),
    ] {
        let w = &snapshot[id];
        let Some(used) = w["usedPercent"].as_f64() else {
            continue;
        };
        let mins = w["windowDurationMins"].as_u64().unwrap_or(fallback);
        let (kind, label) = codex_period(mins);
        out.push(window(
            id,
            kind,
            label,
            used,
            iso_from_epoch_seconds(&w["resetsAt"]),
            mins,
        ));
    }
    if let Some(remaining) = snapshot["individualLimit"]["remainingPercent"].as_f64() {
        let mut w = window(
            "individual",
            ServerProviderUsageWindowKind::Monthly,
            "Monthly credit limit",
            100.0 - remaining,
            iso_from_epoch_seconds(&snapshot["individualLimit"]["resetsAt"]),
            MONTH_MINS,
        );
        w.window_duration_mins = None;
        out.push(w);
    }
    out
}

/// A Codex window by its length: the plan decides what `primary` and `secondary` are.
fn codex_period(mins: u64) -> (ServerProviderUsageWindowKind, &'static str) {
    if mins >= MONTH_MINS {
        (ServerProviderUsageWindowKind::Monthly, "Monthly")
    } else if mins >= WEEK_MINS {
        (ServerProviderUsageWindowKind::Weekly, "Weekly")
    } else {
        (ServerProviderUsageWindowKind::Session, "Session")
    }
}

/// The status Domovoi's pi extension sets to pass on an account's limits.
pub const PI_LIMITS_STATUS: &str = "domovoi-limits";

/// The windows of the account one of pi's providers is signed in to, from
/// what Domovoi's pi extension passes on of a request pi made anyway:
/// `{ provider, headers }` with the limit headers of the response (Anthropic's
/// `anthropic-ratelimit-unified-*` of a Claude subscription, the
/// `x-codex-*` of a ChatGPT plan over HTTP), or `{ provider, event }` with
/// the `codex.rate_limits` event a ChatGPT plan sends over a WebSocket.
/// Each window is named for its account, so two accounts show side by side.
pub fn pi_windows(status: &Value) -> Vec<ServerProviderUsageWindow> {
    let Some(provider) = status["provider"]
        .as_str()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    else {
        return vec![];
    };
    let number = |v: &Value| {
        v.as_f64()
            .or_else(|| v.as_str()?.trim().parse().ok())
            .filter(|n: &f64| n.is_finite())
    };
    let headers = &status["headers"];
    let mut out = vec![];
    for (short, id) in [("5h", "five_hour"), ("7d", "seven_day")] {
        let header =
            |name: &str| number(&headers[format!("anthropic-ratelimit-unified-{short}-{name}")]);
        let (Some((kind, label, mins)), Some(used)) = (claude_period(id), header("utilization"))
        else {
            continue;
        };
        out.push(window(
            id,
            kind,
            &label,
            used * 100.0,
            header("reset").and_then(iso_from_seconds),
            mins,
        ));
    }
    let event = &status["event"];
    let monthly_plan = matches!(
        headers["x-codex-plan-type"]
            .as_str()
            .or(event["plan_type"].as_str()),
        Some("free" | "go")
    );
    for (id, fallback) in [
        (
            "primary",
            if monthly_plan {
                MONTH_MINS
            } else {
                SESSION_MINS
            },
        ),
        ("secondary", WEEK_MINS),
    ] {
        let field = |header: &str, key: &str| {
            number(&headers[format!("x-codex-{id}-{header}")])
                .or_else(|| number(&event["rate_limits"][id][key]))
        };
        let Some(used) = field("used-percent", "used_percent") else {
            continue;
        };
        let mins = field("window-minutes", "window_minutes")
            .filter(|m| *m >= 1.0)
            .map_or(fallback, |m| m as u64);
        let (kind, label) = codex_period(mins);
        out.push(window(
            id,
            kind,
            label,
            used,
            field("reset-at", "reset_at").and_then(iso_from_seconds),
            mins,
        ));
    }
    let account = match provider {
        "anthropic" => "Claude",
        "openai-codex" => "ChatGPT",
        other => other,
    };
    for w in &mut out {
        w.id = format!("{provider}:{}", w.id);
        w.label = format!("{account} \u{b7} {}", w.label);
        w.provider_ids = Some(vec![provider.to_owned()]);
    }
    out
}

/// Whether a Codex error (`codexErrorInfo`) is a usage or rate limit.
pub fn codex_usage_error(info: &Value) -> bool {
    let code = match info {
        Value::String(s) => Some(s.as_str()),
        Value::Object(m) => m.keys().next().map(String::as_str),
        _ => None,
    };
    let exhausted_429 = info["responseTooManyFailedAttempts"]["httpStatusCode"] == 429;
    matches!(code, Some("usageLimitExceeded" | "rateLimitExceeded")) || exhausted_429
}

/// Threshold at which a usage window is considered exhausted for failover and
/// fallback reset calculations.
pub const EXHAUSTED_PERCENT: f64 = 99.5;

/// The Antigravity quota pool (`"gemini"` or `"3p"`) a window id belongs to.
pub fn antigravity_window_pool(window_id: &str) -> Option<&'static str> {
    if window_id.starts_with("gemini-") {
        Some("gemini")
    } else if window_id.starts_with("3p-") {
        Some("3p")
    } else {
        None
    }
}

/// The Antigravity quota pool (`"gemini"` or `"3p"`) a model slug belongs to.
pub fn antigravity_model_pool(model: &str) -> Option<&'static str> {
    let lower = model.trim().to_ascii_lowercase();
    if lower.starts_with("gemini-") {
        Some("gemini")
    } else if lower.starts_with("claude-") || lower.starts_with("gpt-") {
        Some("3p")
    } else {
        None
    }
}

/// Whether an Antigravity window applies to `model` (unknown pools or models
/// conservatively match).
pub fn antigravity_pool_matches(window_id: &str, model: &str) -> bool {
    match (
        antigravity_window_pool(window_id),
        antigravity_model_pool(model),
    ) {
        (Some(w_pool), Some(m_pool)) => w_pool == m_pool,
        _ => true,
    }
}

/// When the instance's used-up windows reset: the latest of them (t3code
/// `codexUsageLimitResetAt`), so resuming then finds every one open again.
pub fn exhausted_reset_at(instance: &str) -> Option<Timestamp> {
    exhausted_reset_at_for_model(instance, None)
}

/// What a limit that stopped `model` on `instance` holds back: the model's own
/// quota (Antigravity's pools; a Claude model's week, where that and no limit
/// of all models is full), or none for the whole instance.
pub fn limited_scope(instance: &str, model: &str) -> Option<String> {
    let full: Vec<String> = get(instance)
        .into_iter()
        .flat_map(|limits| limits.windows.iter().cloned().collect::<Vec<_>>())
        .filter(|w| {
            w.used_percent
                .as_f64()
                .is_some_and(|p| p >= EXHAUSTED_PERCENT)
        })
        .filter(|w| holds_back(&w.id))
        .map(|w| w.id)
        .collect();
    let own = full
        .iter()
        .filter(|id| applies_to_model(id, model))
        .find_map(|id| claude_window_model(id));
    let all_models = full
        .iter()
        .any(|id| claude_window_model(id).is_none() && antigravity_window_pool(id).is_none());
    own.filter(|_| !all_models)
        .or_else(|| antigravity_model_pool(model).map(str::to_owned))
}

/// Like [`exhausted_reset_at`], scoped to the given model's quota where the
/// provider meters model families separately (Antigravity `gemini-*` vs
/// `3p-*`, Claude's week for one model).
pub fn exhausted_reset_at_for_model(instance: &str, model: Option<&str>) -> Option<Timestamp> {
    let limits = get(instance)?;
    limits
        .windows
        .iter()
        .filter(|w| {
            w.used_percent
                .as_f64()
                .is_some_and(|p| p >= EXHAUSTED_PERCENT)
        })
        .filter(|w| holds_back(&w.id))
        .filter(|w| model.is_none_or(|m| applies_to_model(&w.id, m)))
        .filter_map(|w| w.resets_at.clone())
        // A window already past its reset is open again.
        .filter(|r| {
            crate::time_fmt::millis_from_iso(r.as_str())
                .is_some_and(|at| at > crate::time_fmt::now_millis())
        })
        .max_by(|a, b| a.as_str().cmp(b.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn limits_are_asked_for_once_in_a_while_whatever_came_of_it() {
        let five = std::time::Duration::from_secs(300);
        let start = std::time::Instant::now();
        let at = |secs| start + std::time::Duration::from_secs(secs);
        // Nothing was merged in between: the read failed, or named no window.
        assert!(claim_attempt_at("codex-test-attempts", five, at(0)));
        for tick in [60, 120, 180, 240] {
            assert!(
                !claim_attempt_at("codex-test-attempts", five, at(tick)),
                "a tick {tick} s after an attempt asks nothing"
            );
        }
        assert!(claim_attempt_at("codex-test-attempts", five, at(300)));
        assert!(!claim_attempt_at("codex-test-attempts", five, at(360)));
        assert!(
            claim_attempt_at("another-instance", five, at(360)),
            "each instance by its own clock"
        );
    }

    #[test]
    fn claude_events_become_windows_and_say_when_blocked() {
        // As Claude Code 2.1.319 sends one past a warning threshold.
        let info = json!({ "status": "allowed_warning", "resetsAt": 1795186800, "rateLimitType": "seven_day", "utilization": 0.95, "overageStatus": "rejected", "isUsingOverage": false,
            "surpassedThreshold": 0.75, "unifiedWindows": { "seven_day": { "utilization": 0.95, "resetsAt": 1795186800, "status": "allowed_warning" } } });
        let w = claude_windows(&info);
        assert_eq!(
            w.iter()
                .map(|w| (w.id.as_str(), w.label.as_str(), w.used_percent.as_f64()))
                .collect::<Vec<_>>(),
            [("seven_day", "Weekly", Some(95.0))]
        );
        assert_eq!(
            w[0].resets_at.as_ref().unwrap().as_str(),
            "2026-11-20T15:00:00.000Z"
        );
        assert!(!claude_blocked(&info));
        assert!(claude_blocked(
            &json!({ "status": "rejected", "overageStatus": "rejected" })
        ));
        assert!(
            !claude_blocked(&json!({ "status": "rejected", "overageStatus": "allowed" })),
            "overage carries on"
        );
        let opus =
            claude_windows(&json!({ "rateLimitType": "seven_day_opus", "utilization": 0.5 }));
        assert_eq!(opus[0].label, "Weekly \u{b7} Opus");
        // A limit that blocks is full, even where its use is left out.
        let rejected = json!({ "status": "rejected", "rateLimitType": "seven_day_opus", "overageStatus": "rejected" });
        assert_eq!(
            claude_windows(&rejected)[0].used_percent.as_f64(),
            Some(100.0)
        );
        assert!(
            claude_windows(&json!({ "rateLimitType": "overage", "utilization": 0.5 })).is_empty()
        );
    }

    #[test]
    fn a_full_week_of_one_claude_model_leaves_the_others() {
        let soon = crate::time_fmt::iso_from_millis(crate::time_fmt::now_millis() + 3_600_000);
        let meter =
            |id: &str, used: f64| json!({ "meterId": id, "usedPercent": used, "resetsAt": soon });
        let status = |week: f64| {
            json!({ "pools": [
                { "poolId": "plan", "state": "available", "meters": [meter("five_hour", 12.5), meter("seven_day", week), { "meterId": "seven_day_overage_included" }] },
                { "poolId": "seven_day_opus", "state": "exhausted", "meters": [meter("seven_day", 100.0)] },
                { "poolId": "extra_usage", "state": "exhausted", "meters": [{ "meterId": "monthly_cap", "usedPercent": 100, "used": 12.4, "unit": "USD" }] },
                { "poolId": "tomorrow_s", "meters": [meter("odd", 100.0)] },
            ] })
        };
        let id = "claude-test-models";
        merge(id, claude_quota_windows(&status(40.0)));
        let shown: Vec<(String, String)> = get(id)
            .unwrap()
            .windows
            .iter()
            .map(|w| (w.id.clone(), w.label.clone()))
            .collect();
        let pair = |id: &str, label: &str| (id.to_owned(), label.to_owned());
        assert_eq!(
            shown,
            [
                pair("five_hour", "Session"),
                pair("seven_day", "Weekly"),
                pair("seven_day_opus", "Weekly \u{b7} Opus"),
                pair("extra_usage", "Extra usage"),
            ]
        );
        let limited = |model: &str| crate::failover::global().is_limited_for_model(id, model);
        assert!(limited("claude-opus-5-5"));
        assert!(!limited("claude-sonnet-5-5"), "only Opus's week is full");
        assert_eq!(
            limited_scope(id, "claude-opus-5-5").as_deref(),
            Some("opus")
        );
        assert!(exhausted_reset_at_for_model(id, Some("claude-opus-5-5")).is_some());
        assert_eq!(
            exhausted_reset_at_for_model(id, Some("claude-sonnet-5-5")),
            None
        );

        merge(id, claude_quota_windows(&status(100.0)));
        assert!(
            limited("claude-sonnet-5-5"),
            "the week of all models is full"
        );
        merge(
            id,
            claude_quota_windows(&json!({ "pools": [
                { "poolId": "plan", "meters": [meter("seven_day", 1.0)] },
                { "poolId": "seven_day_opus", "meters": [meter("seven_day", 0.0)] },
            ] })),
        );
        assert!(
            !limited("claude-opus-5-5"),
            "a fresh reading opens it again"
        );
        clear(id);
    }

    #[test]
    fn claude_events_below_a_threshold_still_name_their_windows() {
        // Most events: `allowed`, with the use only in `unifiedWindows`.
        let info = json!({ "status": "allowed", "resetsAt": 1795791600, "rateLimitType": "seven_day", "overageStatus": "rejected", "isUsingOverage": false,
            "unifiedWindows": { "seven_day": { "utilization": 0.02, "resetsAt": 1795791600, "status": "allowed" }, "five_hour": { "utilization": 0.4, "resetsAt": 1795320000, "status": "allowed" } } });
        let mut w = claude_windows(&info);
        w.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(
            w.iter()
                .map(|w| (w.id.as_str(), w.label.as_str(), w.used_percent.as_f64()))
                .collect::<Vec<_>>(),
            [
                ("five_hour", "Session", Some(40.0)),
                ("seven_day", "Weekly", Some(2.0))
            ]
        );
    }

    #[test]
    fn what_pi_passes_on_becomes_windows_named_for_their_account() {
        let shown = |status: &Value| {
            pi_windows(status)
                .iter()
                .map(|w| {
                    (
                        w.id.clone(),
                        w.label.clone(),
                        w.used_percent.as_f64().map(f64::round),
                        w.resets_at.as_ref().map(|t| t.as_str().to_owned()),
                    )
                })
                .collect::<Vec<_>>()
        };
        // A Claude subscription, as Anthropic answered pi 1.7.0 on 2026-12-03 (no five-hour window in force).
        let claude = json!({ "provider": "anthropic", "headers": {
            "anthropic-ratelimit-unified-7d-reset": "1796396400", "anthropic-ratelimit-unified-7d-status": "allowed", "anthropic-ratelimit-unified-7d-utilization": "0.63",
            "anthropic-ratelimit-unified-representative-claim": "seven_day", "anthropic-ratelimit-unified-reset": "1796396400", "anthropic-ratelimit-unified-status": "allowed" } });
        assert_eq!(
            shown(&claude),
            [(
                "anthropic:seven_day".to_owned(),
                "Claude \u{b7} Weekly".to_owned(),
                Some(63.0),
                Some("2026-12-04T15:00:00.000Z".to_owned())
            )]
        );
        let both = json!({ "provider": "anthropic", "headers": { "anthropic-ratelimit-unified-5h-utilization": "0.4", "anthropic-ratelimit-unified-5h-reset": "1796330000", "anthropic-ratelimit-unified-7d-utilization": "1.2" } });
        assert_eq!(
            pi_windows(&both)
                .iter()
                .map(|w| (w.label.as_str(), w.used_percent.as_f64()))
                .collect::<Vec<_>>(),
            [
                ("Claude \u{b7} Session", Some(40.0)),
                ("Claude \u{b7} Weekly", Some(100.0))
            ]
        );
        // A ChatGPT plan over HTTP (`transport: sse`): response headers.
        let sse = json!({ "provider": "openai-codex", "headers": { "x-codex-plan-type": "plus",
            "x-codex-primary-used-percent": "0", "x-codex-primary-window-minutes": "300", "x-codex-primary-reset-at": "1796323534",
            "x-codex-secondary-used-percent": "10", "x-codex-secondary-window-minutes": "10080", "x-codex-secondary-reset-at": "1796891317" } });
        let expected = [
            (
                "openai-codex:primary".to_owned(),
                "ChatGPT \u{b7} Session".to_owned(),
                Some(0.0),
                Some("2026-12-03T18:45:34.000Z".to_owned()),
            ),
            (
                "openai-codex:secondary".to_owned(),
                "ChatGPT \u{b7} Weekly".to_owned(),
                Some(10.0),
                Some("2026-12-10T08:28:37.000Z".to_owned()),
            ),
        ];
        assert_eq!(shown(&sse), expected);
        // The same plan over pi's default WebSocket: the `codex.rate_limits` stream event.
        let websocket = json!({ "provider": "openai-codex", "event": { "plan_type": "plus", "rate_limits": {
            "primary": { "used_percent": 0, "window_minutes": 300, "reset_at": 1796323534 }, "secondary": { "used_percent": 10, "window_minutes": 10080, "reset_at": 1796891317 } } } });
        assert_eq!(shown(&websocket), expected);
        let w = &pi_windows(&websocket)[0];
        assert_eq!(
            (w.provider_ids.as_deref(), w.window_duration_mins, &w.kind),
            (
                Some(&["openai-codex".to_owned()][..]),
                Some(300),
                &ServerProviderUsageWindowKind::Session
            )
        );
        // A free plan's one window is the month; nothing to read is no window.
        let free = json!({ "provider": "openai-codex", "event": { "plan_type": "free", "rate_limits": { "primary": { "used_percent": 7 } } } });
        assert_eq!(
            pi_windows(&free)
                .iter()
                .map(|w| w.label.as_str())
                .collect::<Vec<_>>(),
            ["ChatGPT \u{b7} Monthly"]
        );
        for nothing in [
            json!({ "provider": "zai", "headers": { "x-ratelimit-remaining": "9" } }),
            json!({ "headers": { "x-codex-primary-used-percent": "5" } }),
            json!("anthropic"),
            json!({ "provider": "anthropic", "headers": { "anthropic-ratelimit-unified-7d-utilization": "soon" } }),
        ] {
            assert!(pi_windows(&nothing).is_empty(), "{nothing}");
        }
    }

    #[test]
    fn one_account_of_a_pi_instance_at_its_limit_leaves_the_instance_in_failover() {
        let soon = crate::time_fmt::now_millis() / 1000 + 3600;
        let full = json!({ "provider": "openai-codex", "event": { "rate_limits": { "primary": { "used_percent": 100, "window_minutes": 300, "reset_at": soon } } } });
        merge_shown("pi-test-shown", pi_windows(&full));
        assert_eq!(
            get("pi-test-shown")
                .unwrap()
                .windows
                .iter()
                .map(|w| w.id.as_str())
                .collect::<Vec<_>>(),
            ["openai-codex:primary"]
        );
        assert!(!crate::failover::global().is_limited("pi-test-shown"));
        // The other account's windows join them; a later report replaces its own.
        merge_shown(
            "pi-test-shown",
            pi_windows(
                &json!({ "provider": "anthropic", "headers": { "anthropic-ratelimit-unified-7d-utilization": "0.5" } }),
            ),
        );
        merge_shown(
            "pi-test-shown",
            pi_windows(
                &json!({ "provider": "openai-codex", "event": { "rate_limits": { "primary": { "used_percent": 3, "window_minutes": 300, "reset_at": soon } } } }),
            ),
        );
        let got: Vec<_> = get("pi-test-shown")
            .unwrap()
            .windows
            .iter()
            .map(|w| (w.id.clone(), w.used_percent.as_f64()))
            .collect();
        assert_eq!(
            got,
            [
                ("openai-codex:primary".to_owned(), Some(3.0)),
                ("anthropic:seven_day".to_owned(), Some(50.0))
            ]
        );
    }

    #[test]
    fn codex_snapshots_become_windows() {
        // As codex-cli 0.170 sends one.
        let soon = crate::time_fmt::now_millis() / 1000 + 3600;
        let snapshot = json!({ "limitId": "codex", "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": soon },
            "secondary": { "usedPercent": 4, "windowDurationMins": 10080, "resetsAt": soon + 86_400 }, "planType": "plus", "individualLimit": null });
        let w = codex_windows(&snapshot);
        assert_eq!(
            w.iter()
                .map(|w| (w.id.as_str(), w.label.as_str()))
                .collect::<Vec<_>>(),
            [("primary", "Session"), ("secondary", "Weekly")]
        );
        assert!(
            codex_windows(&json!({ "limitId": "gpt-6-sol", "primary": { "usedPercent": 1 } }))
                .is_empty(),
            "model limits are not the account's"
        );
        merge("codex-test", w);
        assert_eq!(
            exhausted_reset_at("codex-test"),
            codex_windows(&snapshot)[0].resets_at
        );
        // A used-up window already past its reset is open again.
        let past = json!({ "limitId": "codex", "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1794601906 } });
        merge("codex-past", codex_windows(&past));
        assert_eq!(exhausted_reset_at("codex-past"), None);
        assert!(codex_usage_error(&json!("usageLimitExceeded")));
        assert!(codex_usage_error(
            &json!({ "responseTooManyFailedAttempts": { "httpStatusCode": 429 } })
        ));
        assert!(!codex_usage_error(
            &json!({ "httpConnectionFailed": { "httpStatusCode": 502 } })
        ));
    }

    #[test]
    fn legacy_no_agent_entry_stays_stale() {
        let id = "ag-legacy-no-agent";
        set(
            id,
            ServerProviderUsageLimits {
                checked_at: Timestamp::from(crate::time_fmt::iso_now()),
                windows: ForwardList::default(),
                credential_fingerprint: None,
                reset_credits: None,
                external_usage: None,
                unavailable: Some(domovoi_model::typed::ServerProviderUsageUnavailable {
                    reason: domovoi_model::typed::ServerProviderUsageUnavailableReason::ProbeFailed,
                    message: Some(crate::antigravity::limits::NO_AGENT.to_owned()),
                }),
            },
        );
        assert!(stale(id, std::time::Duration::from_secs(3600)));
        clear(id);
    }

    #[test]
    fn antigravity_exhausted_reset_scopes_by_model_pool() {
        let id = "ag-test-pools";
        let soon = crate::time_fmt::iso_from_millis(crate::time_fmt::now_millis() + 3_600_000);
        set(
            id,
            ServerProviderUsageLimits {
                checked_at: Timestamp::from(crate::time_fmt::iso_now()),
                windows: vec![
                    ServerProviderUsageWindow {
                        id: "3p-5h".into(),
                        kind: ServerProviderUsageWindowKind::Session,
                        label: "Claude & GPT (shared) · 5-hour".into(),
                        model_ids: None,
                        provider_ids: None,
                        used_percent: serde_json::Number::from(100),
                        resets_at: Some(Timestamp::from(soon.clone())),
                        window_duration_mins: Some(300),
                    },
                    ServerProviderUsageWindow {
                        id: "gemini-5h".into(),
                        kind: ServerProviderUsageWindowKind::Session,
                        label: "Gemini · 5-hour".into(),
                        model_ids: None,
                        provider_ids: None,
                        used_percent: serde_json::Number::from(15),
                        resets_at: Some(Timestamp::from(soon.clone())),
                        window_duration_mins: Some(300),
                    },
                ]
                .into(),
                credential_fingerprint: None,
                reset_credits: None,
                external_usage: None,
                unavailable: None,
            },
        );
        assert_eq!(
            exhausted_reset_at_for_model(id, Some("claude-sonnet-4-6"))
                .as_ref()
                .map(|t| t.as_str()),
            Some(soon.as_str())
        );
        assert_eq!(
            exhausted_reset_at_for_model(id, Some("gemini-3.8-flash-high")),
            None
        );
        assert_eq!(
            exhausted_reset_at(id).as_ref().map(|t| t.as_str()),
            Some(soon.as_str())
        );
        clear(id);
    }
}
