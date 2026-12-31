//! Context, usage limits and what a session has used.

use super::*;

/// The context window of the thread's provider conversation, as last reported.
pub(super) fn context_usage(thread: &Thread) -> Option<ContextUsageView> {
    let reported = |t: &&ProviderThread| matches!(t.context_usage, Some(Some(_)));
    let active = thread.record.active_provider_thread_id.as_ref();
    let pt = active
        .and_then(|id| thread.provider_threads.get(id))
        .filter(reported)
        .or_else(|| {
            thread
                .provider_threads
                .iter()
                .filter(reported)
                .max_by(|a, b| a.updated_at.cmp(&b.updated_at))
        })?;
    let usage = pt.context_usage.as_ref()?.as_ref()?;
    let used = Some(usage.used_tokens).filter(|n| *n > 0)?;
    let max = usage.max_tokens.unwrap_or(0);
    let percent = if max > 0 {
        ((used as f64 / max as f64) * 100.0).round().min(100.0) as u32
    } else {
        0
    };
    let label = if max > 0 {
        format!("{} of {} tokens", token_label(used), token_label(max))
    } else {
        format!("{} tokens", token_label(used))
    };
    let remaining_label = if max > 0 {
        if used >= max {
            "Full".into()
        } else {
            format!("{} left", token_label(max - used))
        }
    } else {
        String::new()
    };
    let cache_hit_percent = match (usage.input_tokens, usage.cached_input_tokens) {
        (Some(inp), Some(cached)) if inp > 0 && cached > 0 => {
            ((cached.min(inp) as f64 / inp as f64) * 100.0)
                .round()
                .min(100.0) as u32
        }
        _ => 0,
    };
    let cache_hit_label = if cache_hit_percent > 0 {
        format!("{cache_hit_percent}%")
    } else {
        String::new()
    };
    let compact_at_percent = match (usage.auto_compact_threshold, max) {
        (Some(at), max) if max > 0 && at > 0 => {
            ((at as f64 / max as f64) * 100.0).round().min(100.0) as u32
        }
        _ => 0,
    };
    let breakdown = [
        ("Input", usage.input_tokens),
        ("Cached", usage.cached_input_tokens),
        ("Output", usage.output_tokens),
        ("Reasoning", usage.reasoning_output_tokens),
    ]
    .into_iter()
    .filter_map(|(label, n)| {
        n.filter(|n| *n > 0).map(|n| StatLineView {
            label: label.into(),
            value: token_label(n),
        })
    })
    .collect();
    let cost = usage
        .cost
        .as_ref()
        .and_then(|c| Some((c.amount.as_f64()?, c.currency.as_str())))
        .filter(|(amount, _)| *amount > 0.0)
        .map(|(amount, currency)| money_label(amount, currency))
        .unwrap_or_default();
    Some(ContextUsageView {
        used_tokens: used,
        max_tokens: max,
        percent,
        label,
        remaining_label,
        cache_hit_percent,
        cache_hit_label,
        high: percent >= 80,
        critical: percent >= 90,
        compact_at_percent,
        breakdown,
        cost,
        can_compact: false,
    })
}

/// The provider lists this slash command (`compact`, without its `/`).
pub(crate) fn provider_has_command(model: &Model, instance_id: &str, name: &str) -> bool {
    model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance_id)
        .and_then(|p| p.slash_commands.as_ref())
        .is_some_and(|commands| {
            commands
                .iter()
                .any(|c| c.name.trim_start_matches('/') == name)
        })
}

/// `$1.24`, `€0.08`, `12.00 PLN`.
pub(crate) fn money_label(amount: f64, currency: &str) -> String {
    match currency.to_ascii_uppercase().as_str() {
        "USD" | "" => format!("${amount:.2}"),
        "EUR" => format!("€{amount:.2}"),
        "GBP" => format!("£{amount:.2}"),
        other => format!("{amount:.2} {other}"),
    }
}

/// The usage windows of a provider's account in a stable semantic order:
/// Session, Weekly (overall before model-scoped), Monthly, then other.
/// Where a thread shows its limits (header meter, composer), the fullest
/// window leads; a tie keeps `limit_windows`'s order by kind.
pub(super) fn fullest_first(windows: &mut [LimitWindowView]) {
    windows.sort_by(|a, b| b.percent.cmp(&a.percent));
}

pub(super) fn limit_windows(
    now_ms: i64,
    limits: Option<&domovoi_model::typed::ServerProviderUsageLimits>,
) -> Vec<LimitWindowView> {
    let mut ordered: Vec<_> = limits.into_iter().flat_map(|l| l.windows.iter()).collect();
    fn window_sort_key(w: &domovoi_model::typed::ServerProviderUsageWindow) -> (u8, bool, &str) {
        let kind_rank: u8 = match w.kind {
            ServerProviderUsageWindowKind::Session => 0,
            ServerProviderUsageWindowKind::Weekly => 1,
            ServerProviderUsageWindowKind::Monthly => 2,
            _ => 3,
        };
        let scoped = w.model_ids.as_ref().is_some_and(|m| !m.is_empty()) || w.label.contains('·');
        (kind_rank, scoped, w.label.as_str())
    }
    ordered.sort_by(|a, b| window_sort_key(a).cmp(&window_sort_key(b)));
    ordered
        .into_iter()
        .enumerate()
        .map(|(index, w)| {
            // Past its reset the window is open again, whatever was last read of it.
            let reset_passed = w
                .resets_at
                .as_ref()
                .map(|r| crate::app::millis_from_iso(r.as_str()))
                .is_some_and(|at| at > 0 && now_ms > 0 && at <= now_ms);
            let used = if reset_passed {
                0.0
            } else {
                w.used_percent.as_f64().unwrap_or(0.0).clamp(0.0, 100.0)
            };
            let percent = used.round() as u32;
            let remaining_percent = 100u32.saturating_sub(percent);
            let resets = w
                .resets_at
                .as_ref()
                .filter(|_| !reset_passed)
                .map(|r| crate::app::until_label(now_ms, r.as_str()))
                .unwrap_or_default();
            let elapsed = if reset_passed {
                None
            } else {
                elapsed_share(now_ms, w)
            };
            let id = if !w.id.is_empty() {
                w.id.clone()
            } else {
                format!("{:?}:{}:{}", w.kind, w.label, index)
            };
            LimitWindowView {
                id,
                label: w.label.clone(),
                percent,
                remaining_percent,
                resets,
                high: percent >= 75,
                elapsed_percent: elapsed.map_or(0, |e| (e * 100.0).round() as u32),
                pace: elapsed.map(|e| pace_of(used, e)).unwrap_or_default().into(),
                resets_at: w
                    .resets_at
                    .as_ref()
                    .filter(|_| !reset_passed)
                    .map(|r| r.as_str().to_owned())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

/// How far through its period a window is, 0–1:
/// known only with both its length and when it refills.
pub(super) fn elapsed_share(
    now_ms: i64,
    w: &domovoi_model::typed::ServerProviderUsageWindow,
) -> Option<f64> {
    let length = w.window_duration_mins.filter(|m| *m > 0)? as f64 * 60_000.0;
    let resets = crate::app::millis_from_iso(w.resets_at.as_ref()?.as_str());
    if resets == 0 || now_ms == 0 {
        return None;
    }
    Some(((length - (resets - now_ms) as f64) / length).clamp(0.0, 1.0))
}

/// Used against time gone, within 5 points of each other `on`.
pub(super) fn pace_of(used_percent: f64, elapsed: f64) -> &'static str {
    let gap = used_percent - elapsed * 100.0;
    if gap > 5.0 {
        "ahead"
    } else if gap < -5.0 {
        "under"
    } else {
        "on"
    }
}

/// Why a provider's limits can't be shown; empty when they can.
pub(super) fn limits_notice(limits: &domovoi_model::typed::ServerProviderUsageLimits) -> String {
    use domovoi_model::typed::ServerProviderUsageUnavailableReason as Reason;
    let message = |fallback: &str| {
        limits
            .unavailable
            .as_ref()
            .and_then(|u| u.message.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| fallback.to_owned())
    };
    match limits.unavailable.as_ref().map(|u| &u.reason) {
        Some(Reason::Unsupported) => message("This account has no subscription limits."),
        Some(Reason::ProbeFailed) => message("Could not read limits."),
        _ if limits.windows.is_empty() => "No limits reported.".into(),
        _ => String::new(),
    }
}

/// The windows that count for a thread's model. A provider signed in to
/// several accounts (pi, OpenCode) names the account of a window in
/// `provider_ids`, and a model is `<account>/<id>`: such a window counts only
/// for that account's models. Antigravity meters `gemini-*` and `3p-*`
/// (Claude & GPT) separately, so a thread header meter shows only its family.
pub(super) fn limits_for_model(
    provider: &domovoi_model::typed::ServerProvider,
    limits: &domovoi_model::typed::ServerProviderUsageLimits,
    model: &str,
) -> domovoi_model::typed::ServerProviderUsageLimits {
    let mut limits = limits.clone();
    if model.contains('/') {
        let of_the_account = |id: &String| {
            model
                .strip_prefix(id.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        };
        let kept: Vec<_> = limits
            .windows
            .iter()
            .filter(|w| {
                w.provider_ids
                    .as_ref()
                    .is_none_or(|ids| ids.iter().any(of_the_account))
            })
            .cloned()
            .collect();
        limits.windows = kept.into();
    } else if provider.driver.as_str() == "antigravity" {
        let slug = provider
            .models
            .iter()
            .find(|m| {
                m.aliases
                    .as_ref()
                    .is_some_and(|a| a.iter().any(|x| x == model))
            })
            .map(|m| m.slug.as_str())
            .unwrap_or(model);
        let lower = slug.trim().to_ascii_lowercase();
        let model_pool = if lower.starts_with("gemini-") {
            Some("gemini")
        } else if lower.starts_with("claude-") || lower.starts_with("gpt-") {
            Some("3p")
        } else {
            None
        };
        if let Some(m_pool) = model_pool {
            let kept: Vec<_> = limits
                .windows
                .iter()
                .filter(|w| {
                    let w_pool = if w.id.starts_with("gemini-") {
                        Some("gemini")
                    } else if w.id.starts_with("3p-") {
                        Some("3p")
                    } else {
                        None
                    };
                    w_pool.is_none_or(|p| p == m_pool)
                })
                .cloned()
                .collect();
            limits.windows = kept.into();
        }
    }
    limits
}

pub(crate) fn provider_limit_status(
    windows: &[LimitWindowView],
    notice: &str,
    unavailable: bool,
) -> &'static str {
    if windows.iter().any(|w| w.percent >= 90) {
        "danger"
    } else if windows.iter().any(|w| w.percent >= 75)
        || (!windows.is_empty() && !notice.is_empty())
    {
        "caution"
    } else if windows.is_empty() && (unavailable || !notice.is_empty()) {
        "unavailable"
    } else {
        "ok"
    }
}

pub(super) fn limits_view(
    now_ms: i64,
    p: &domovoi_model::typed::ServerProvider,
    limits: &domovoi_model::typed::ServerProviderUsageLimits,
    refreshing: bool,
) -> Option<ProviderLimitsView> {
    let windows = limit_windows(now_ms, Some(limits));
    let external = limits.external_usage.as_ref();
    let probe_failed = limits
        .unavailable
        .as_ref()
        .is_some_and(|u| u.reason == ServerProviderUsageUnavailableReason::ProbeFailed);
    (!windows.is_empty() || external.is_some() || probe_failed).then(|| {
        let notice = if windows.is_empty() {
            limits_notice(limits)
        } else {
            String::new()
        };
        let status = provider_limit_status(&windows, &notice, probe_failed).to_owned();
        ProviderLimitsView {
            instance_id: p.instance_id.as_str().to_owned(),
            service_id: String::new(),
            provider_key: p.driver.as_str().to_owned(),
            kind: "provider".into(),
            provider: provider_name(p),
            plan: String::new(),
            status,
            refreshing,
            notice,
            windows,
            external_label: external.map(|e| e.label.clone()).unwrap_or_default(),
            external_url: external.map(|e| e.url.clone()).unwrap_or_default(),
            checked: age_label(now_ms, limits.checked_at.as_str()),
        }
    })
}

pub(super) fn provider_name(p: &domovoi_model::typed::ServerProvider) -> String {
    p.display_name
        .clone()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| p.instance_id.as_str().to_owned())
}

/// Every provider's account windows (the ones that report any).
pub(super) fn provider_limits(model: &Model) -> Vec<ProviderLimitsView> {
    let refreshing = model.pages.usage_limits_refreshing;
    model
        .providers
        .iter()
        .filter_map(|p| {
            let limits = p.usage_limits.as_ref()?;
            limits_view(model.shown_ms, p, limits, refreshing)
        })
        .collect()
}

/// Unified Limits & Credits page view: native provider limits, coding-plan
/// quotas, and prepaid account balances.
pub(super) fn limits(model: &Model) -> LimitsView {
    let mut providers = provider_limits(model);
    let mut freshest: Option<(i64, String)> = None;
    let mut record_checked = |iso: &str| {
        let ms = crate::app::millis_from_iso(iso);
        if ms > 0 && freshest.as_ref().is_none_or(|(best, _)| ms > *best) {
            freshest = Some((ms, iso.to_owned()));
        }
    };
    for p in &model.providers {
        if let Some(l) = p.usage_limits.as_ref()
            && limits_view(model.shown_ms, p, l, false).is_some()
        {
            record_checked(l.checked_at.as_str());
        }
    }
    for service in &model.model_services {
        if let Some((plan, _, _)) = crate::services::plan_usage_as_limits(model, service) {
            providers.push(plan);
        }
        if let Some(iso) = service
            .usage
            .as_ref()
            .and_then(|u| u.usage.as_ref())
            .map(|u| u.checked_at.as_str())
        {
            record_checked(iso);
        }
        if let Some(iso) = service
            .balance
            .as_ref()
            .and_then(|b| b.balance.as_ref())
            .map(|b| b.checked_at.as_str())
        {
            record_checked(iso);
        }
    }
    let balances = crate::services::balances(model);
    let total_accounts = (providers.len() + balances.len()) as u32;
    let attention_providers = providers
        .iter()
        .filter(|p| p.status == "danger" || p.status == "caution" || p.status == "unavailable")
        .count();
    let attention_balances = balances
        .iter()
        .filter(|b| (b.observed && !b.usable) || !b.issue.is_empty())
        .count();
    let attention_count = (attention_providers + attention_balances) as u32;
    let any_danger = providers.iter().any(|p| p.status == "danger")
        || balances.iter().any(|b| b.observed && !b.usable);
    let any_caution = providers
        .iter()
        .any(|p| p.status == "caution" || p.status == "unavailable")
        || balances.iter().any(|b| !b.issue.is_empty());
    let overall_status = if total_accounts == 0 {
        "empty"
    } else if any_danger {
        "danger"
    } else if any_caution {
        "caution"
    } else {
        "ok"
    };
    let status_label = match overall_status {
        "empty" => String::new(),
        "danger" => {
            if providers.iter().any(|p| p.status == "danger") {
                "Limit reached".into()
            } else {
                "Balance unavailable".into()
            }
        }
        "caution" => {
            let near = providers.iter().filter(|p| p.status == "caution").count();
            if near == 1 {
                "1 near limit".into()
            } else if near > 1 {
                format!("{near} near limit")
            } else {
                "Needs attention".into()
            }
        }
        _ => "All healthy".into(),
    };
    let mut tightest_pair: Option<(String, LimitWindowView)> = None;
    for p in &providers {
        for w in &p.windows {
            if tightest_pair
                .as_ref()
                .is_none_or(|(_, best)| w.percent > best.percent)
            {
                tightest_pair = Some((p.provider.clone(), w.clone()));
            }
        }
    }
    let (tightest_provider, tightest) = match tightest_pair {
        Some((provider, window)) => (provider, Some(window)),
        None => (String::new(), None),
    };
    let last_checked = freshest
        .as_ref()
        .map(|(_, iso)| age_label(model.shown_ms, iso.as_str()))
        .unwrap_or_default();
    let refreshing = model.pages.usage_limits_refreshing
        || providers.iter().any(|p| p.refreshing)
        || balances.iter().any(|b| b.refreshing);
    LimitsView {
        refreshing,
        overall_status: overall_status.into(),
        status_label,
        total_accounts,
        attention_count,
        last_checked,
        tightest_provider,
        tightest,
        providers,
        balances,
    }
}

/// The open thread's context window and the limits of the provider (or model
/// service) it runs on, for the meter in its header; `None` when none is known.
pub(super) fn session_usage(model: &Model, page: &ThreadPageView) -> Option<SessionUsageView> {
    let service_id = model
        .thread_shell(&page.id)
        .and_then(|s| s.model_selection.model_service.as_ref())
        .filter(|ms| !ms.is_native())
        .map(|ms| ms.id.as_str());
    let (mut limits, limits_notice, limits_checked, balance) = if let Some(service_id) = service_id
    {
        // A thread on a custom model service must never show the harness
        // provider's (Claude/Codex) subscription limits.
        let service = crate::services::find(model, service_id);
        let (limits, notice, checked) = service
            .and_then(|s| crate::services::plan_usage_as_limits(model, s))
            .map(|(l, n, c)| (Some(l), n, c))
            .unwrap_or_default();
        let balance = service.and_then(|s| crate::services::balance(model, s));
        (limits, notice, checked, balance)
    } else {
        let provider = model.providers.iter().find(|p| {
            !page.provider_instance_id.is_empty()
                && p.instance_id.as_str() == page.provider_instance_id
        });
        let reported = provider
            .and_then(|p| Some((p, p.usage_limits.as_ref()?)))
            .map(|(p, l)| limits_for_model(p, l, &page.model));
        let reported = reported.as_ref();
        let mut limits = provider
            .zip(reported)
            .and_then(|(p, l)| limits_view(model.shown_ms, p, l, model.pages.usage_limits_refreshing));
        let limits_notice = reported.map(limits_notice).unwrap_or_default();
        if limits.is_none()
            && !limits_notice.is_empty()
            && reported.is_some_and(|l| l.unavailable.is_some())
        {
            // Unreadable: say so under the provider's name.
            limits = provider.map(|p| ProviderLimitsView {
                instance_id: p.instance_id.as_str().to_owned(),
                service_id: String::new(),
                provider_key: p.driver.as_str().to_owned(),
                kind: "provider".into(),
                provider: provider_name(p),
                plan: String::new(),
                status: "unavailable".into(),
                refreshing: model.pages.usage_limits_refreshing,
                checked: reported
                    .map(|l| age_label(model.shown_ms, l.checked_at.as_str()))
                    .unwrap_or_default(),
                notice: limits_notice.clone(),
                ..Default::default()
            });
        }
        let limits_notice = if limits.is_some() {
            limits_notice
        } else {
            String::new()
        };
        let limits_checked = reported
            .filter(|_| limits.is_some())
            .map(|l| age_label(model.shown_ms, l.checked_at.as_str()))
            .unwrap_or_default();
        (limits, limits_notice, limits_checked, None)
    };
    let has_windows = limits.as_ref().is_some_and(|l| !l.windows.is_empty());
    if page.context.is_none() && !has_windows && balance.is_none() {
        return None;
    }
    if let Some(limits) = limits.as_mut() {
        fullest_first(&mut limits.windows);
    }
    let fullest = limits
        .as_ref()
        .and_then(|l| l.windows.iter().max_by_key(|w| w.percent).cloned());
    let limit_alert = match fullest.as_ref().map(|w| w.percent) {
        Some(90..) => "danger",
        Some(75..) => "caution",
        _ if balance.as_ref().is_some_and(|b| b.observed && !b.usable) => "danger",
        _ => "",
    };
    let can_inspect_context = crate::opencode::can_inspect(model);
    Some(SessionUsageView {
        context: page.context.clone(),
        limits,
        balance,
        fullest,
        limit_alert: limit_alert.into(),
        limits_notice,
        limits_checked,
        can_inspect_context,
        context_inspection: can_inspect_context
            .then(|| crate::opencode::inspection(model))
            .flatten(),
    })
}

pub(super) fn limits_chip_from(windows: &[LimitWindowView]) -> String {
    windows
        .iter()
        .max_by_key(|w| w.percent)
        .filter(|w| w.high)
        .map(|w| {
            if w.resets.is_empty() {
                format!("{} {}%", w.label, w.percent)
            } else {
                format!("{} {}% · resets {}", w.label, w.percent, w.resets)
            }
        })
        .unwrap_or_default()
}

/// `950`, `48k`, `1.2M`.
pub(super) fn token_label(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{}k", (n as f64 / 1000.0).round() as u64),
        _ => {
            let m = n as f64 / 1_000_000.0;
            if m >= 10.0 {
                format!("{}M", m.round() as u64)
            } else {
                format!("{:.1}M", m).replace(".0M", "M")
            }
        }
    }
}
