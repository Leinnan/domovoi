//! The usage page.

use super::*;

pub(super) fn usage_provider_label(key: &str) -> String {
    match key {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        "pi" => "Pi".into(),
        "antigravity" => "Antigravity".into(),
        "cursor" => "Cursor".into(),
        "grok" => "Grok".into(),
        "opencode" => "OpenCode".into(),
        "muse" => "Muse".into(),
        other => other.to_owned(),
    }
}

pub(super) fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.split('-');
    let y = parts.next()?.parse::<i32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let d = parts.next()?.parse::<u32>().ok()?;
    if (1..=12).contains(&m) && (1..=31).contains(&d) {
        Some((y, m, d))
    } else {
        None
    }
}

pub(super) fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

pub(super) fn enumerate_days(since: &str, until: &str) -> Vec<String> {
    let (Some(mut cur), Some(end)) = (parse_ymd(since), parse_ymd(until)) else {
        return vec![];
    };
    let mut out = vec![];
    while cur <= end && out.len() < 400 {
        out.push(format!("{:04}-{:02}-{:02}", cur.0, cur.1, cur.2));
        cur.2 += 1;
        if cur.2 > days_in_month(cur.0, cur.1) {
            cur.2 = 1;
            cur.1 += 1;
            if cur.1 > 12 {
                cur.1 = 1;
                cur.0 += 1;
            }
        }
    }
    out
}

pub(super) fn short_day_label(day: &str) -> (String, String) {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Some((y, m, d)) = parse_ymd(day) else {
        return (day.to_owned(), day.to_owned());
    };
    let mon = MONTHS.get((m - 1) as usize).copied().unwrap_or("");
    (format!("{mon} {d}"), format!("{mon} {d}, {y}"))
}

/// Local hour `0..24` for an RFC 3339 `hourStart` string, shifted by `utc_offset_secs`.
pub(super) fn local_hour_of(hour_start: &str, utc_offset_secs: i32) -> Option<u32> {
    let ms = crate::app::millis_from_iso(hour_start);
    if ms == 0 {
        return None;
    }
    let shifted = ms.saturating_add(i64::from(utc_offset_secs) * 1_000);
    let secs = shifted.div_euclid(1_000);
    Some((secs.div_euclid(3_600).rem_euclid(24)) as u32)
}

pub(super) fn share_pct(part: u64, whole: u64) -> u32 {
    if whole == 0 || part == 0 {
        0
    } else {
        ((part as f64 / whole as f64) * 100.0).round().min(100.0) as u32
    }
}

pub(super) fn usage(model: &Model) -> UsageView {
    let summary = model.pages.usage.as_ref();
    let priced =
        summary.is_some_and(|summary| summary.pricing.status != UsagePricingStatus::Unavailable);
    let cost_of = |usd: f64| {
        if priced {
            money_label(usd, "USD")
        } else {
            String::new()
        }
    };
    let days = if model.pages.usage_days == 0 {
        7
    } else {
        model.pages.usage_days
    };
    let selected_provider = model.pages.usage_provider_filter.clone();

    // First pass across every bucket: provider totals (unfiltered, so filter chips stay visible).
    let mut provider_totals: Vec<(String, u64, f64)> = vec![];
    let mut unfiltered_total = 0u64;
    let mut has_hour_buckets = false;
    for b in summary.into_iter().flat_map(|s| &s.buckets) {
        let t = &b.totals;
        let sum = t.uncached_input_tokens
            + t.cached_input_tokens
            + t.cache_creation_tokens
            + t.output_tokens
            + t.reasoning_tokens;
        let usd = b.cost_usd.as_f64().unwrap_or(0.0);
        unfiltered_total += sum;
        if b.hour_start.as_ref().and_then(|h| h.as_deref()).is_some() {
            has_hour_buckets = true;
        }
        let key = b.provider.as_str();
        match provider_totals.iter_mut().find(|(k, _, _)| k == key) {
            Some((_, tok, cost)) => {
                *tok += sum;
                *cost += usd;
            }
            None => provider_totals.push((key.to_owned(), sum, usd)),
        }
    }
    provider_totals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let providers: Vec<UsageProviderSummaryView> = provider_totals
        .into_iter()
        .map(|(key, tokens, usd)| UsageProviderSummaryView {
            label: usage_provider_label(&key),
            key,
            tokens,
            tokens_label: token_label(tokens),
            share_percent: share_pct(tokens, unfiltered_total),
            cost: cost_of(usd),
        })
        .collect();

    let hourly = days == 1 && has_hour_buckets;

    // Second pass: filtered totals, by-model, series accumulators, and rows.
    let mut total_uncached = 0u64;
    let mut total_cached = 0u64;
    let mut total_cache_write = 0u64;
    let mut total_output = 0u64;
    let mut total_reasoning = 0u64;
    let mut total = 0u64;
    let mut total_usd = 0.0f64;
    let mut total_turns = 0u64;
    let mut active_day_set: FxHashSet<String> = FxHashSet::default();
    let mut active_hour_set: FxHashSet<u32> = FxHashSet::default();
    // (provider_key, model) -> ([uncached, cached, cache_write, output, reasoning, sum], sessions, usd)
    let mut by_model_acc: Vec<((String, String), [u64; 6], u64, f64)> = vec![];
    // slot_key -> (total_tokens, cost_usd, provider_key -> tokens)
    let mut slot_totals: HashMap<String, (u64, f64, Vec<(String, u64)>)> = HashMap::new();
    // Raw rows for sorting newest-first before converting to UsageRowView.
    let mut raw_rows: Vec<(String, String, String, String, [u64; 6], u64, f64)> = vec![];

    for b in summary.into_iter().flat_map(|s| &s.buckets) {
        let pkey = b.provider.as_str();
        if !selected_provider.is_empty() && pkey != selected_provider {
            continue;
        }
        let t = &b.totals;
        let sum = t.uncached_input_tokens
            + t.cached_input_tokens
            + t.cache_creation_tokens
            + t.output_tokens
            + t.reasoning_tokens;
        let usd = b.cost_usd.as_f64().unwrap_or(0.0);
        total_uncached += t.uncached_input_tokens;
        total_cached += t.cached_input_tokens;
        total_cache_write += t.cache_creation_tokens;
        total_output += t.output_tokens;
        total_reasoning += t.reasoning_tokens;
        total += sum;
        total_usd += usd;
        total_turns += b.records;
        if sum > 0 {
            active_day_set.insert(b.day.clone());
        }

        let hour_label = b
            .hour_start
            .as_ref()
            .and_then(|h| h.as_deref())
            .and_then(|hs| local_hour_of(hs, model.utc_offset_secs))
            .map(|h| {
                if sum > 0 {
                    active_hour_set.insert(h);
                }
                format!("{h:02}:00")
            })
            .unwrap_or_default();

        let slot_key = if hourly && !hour_label.is_empty() {
            hour_label.clone()
        } else {
            b.day.clone()
        };
        let entry = slot_totals
            .entry(slot_key)
            .or_insert_with(|| (0, 0.0, vec![]));
        entry.0 += sum;
        entry.1 += usd;
        match entry.2.iter_mut().find(|(k, _)| k == pkey) {
            Some((_, tok)) => *tok += sum,
            None => entry.2.push((pkey.to_owned(), sum)),
        }

        let counts = [
            t.uncached_input_tokens,
            t.cached_input_tokens,
            t.cache_creation_tokens,
            t.output_tokens,
            t.reasoning_tokens,
            sum,
        ];
        let mkey = (pkey.to_owned(), b.model.clone());
        match by_model_acc.iter_mut().find(|(k, _, _, _)| *k == mkey) {
            Some((_, acc, sess, acc_usd)) => {
                acc.iter_mut().zip(counts).for_each(|(a, n)| *a += n);
                *sess += b.sessions;
                *acc_usd += usd;
            }
            None => by_model_acc.push((mkey, counts, b.sessions, usd)),
        }
        raw_rows.push((
            b.day.clone(),
            hour_label,
            pkey.to_owned(),
            b.model.clone(),
            counts,
            b.sessions,
            usd,
        ));
    }

    // Newest day/hour first, then highest token volume within the same day/hour.
    raw_rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.4[5].cmp(&a.4[5]))
    });

    let make_row = |day: String,
                    hour_label: String,
                    provider_key: String,
                    model_name: String,
                    c: [u64; 6],
                    sessions: u64,
                    usd: f64|
     -> UsageRowView {
        let total_in = c[0] + c[1] + c[2];
        UsageRowView {
            day,
            hour_label,
            provider: usage_provider_label(&provider_key),
            provider_key,
            model: model_name,
            input: token_label(c[0] + c[2]),
            cached: token_label(c[1]),
            cache_write: token_label(c[2]),
            output: token_label(c[3] + c[4]),
            reasoning: token_label(c[4]),
            total: token_label(c[5]),
            total_tokens: c[5],
            share_percent: share_pct(c[5], total),
            cache_hit_percent: share_pct(c[1], total_in),
            sessions,
            cost: cost_of(usd),
        }
    };

    let rows: Vec<UsageRowView> = raw_rows
        .into_iter()
        .map(|(d, h, p, m, c, s, u)| make_row(d, h, p, m, c, s, u))
        .collect();
    by_model_acc.sort_by(|a, b| b.1[5].cmp(&a.1[5]));
    let by_model: Vec<UsageRowView> = by_model_acc
        .into_iter()
        .map(|((p, m), c, s, u)| make_row(String::new(), String::new(), p, m, c, s, u))
        .collect();

    // Chronological, zero-filled time-series for charts.
    let series: Vec<UsageSeriesPointView> = if let Some(summary) = summary {
        if hourly {
            (0..24u32)
                .map(|h| {
                    let key = format!("{h:02}:00");
                    let detail_label = format!("{h:02}:00–{:02}:00", (h + 1) % 24);
                    let (tok, usd, mut by_p) = slot_totals.remove(&key).unwrap_or_default();
                    by_p.sort_by(|a, b| a.0.cmp(&b.0));
                    UsageSeriesPointView {
                        label: key.clone(),
                        key,
                        detail_label,
                        total_tokens: tok,
                        total_label: token_label(tok),
                        cost: cost_of(usd),
                        by_provider: by_p
                            .into_iter()
                            .filter(|(_, t)| *t > 0)
                            .map(|(pk, t)| UsageProviderPointView {
                                provider: usage_provider_label(&pk),
                                provider_key: pk,
                                tokens: t,
                            })
                            .collect(),
                    }
                })
                .collect()
        } else {
            enumerate_days(&summary.since_day, &summary.until_day)
                .into_iter()
                .map(|day| {
                    let (label, detail_label) = short_day_label(&day);
                    let (tok, usd, mut by_p) = slot_totals.remove(&day).unwrap_or_default();
                    by_p.sort_by(|a, b| a.0.cmp(&b.0));
                    UsageSeriesPointView {
                        key: day,
                        label,
                        detail_label,
                        total_tokens: tok,
                        total_label: token_label(tok),
                        cost: cost_of(usd),
                        by_provider: by_p
                            .into_iter()
                            .filter(|(_, t)| *t > 0)
                            .map(|(pk, t)| UsageProviderPointView {
                                provider: usage_provider_label(&pk),
                                provider_key: pk,
                                tokens: t,
                            })
                            .collect(),
                    }
                })
                .collect()
        }
    } else {
        vec![]
    };

    // Token mix slices.
    let token_mix: Vec<UsageSliceView> = [
        ("input", "Input", total_uncached),
        ("cached", "Cache read", total_cached),
        ("cache_write", "Cache write", total_cache_write),
        ("output", "Output", total_output),
        ("reasoning", "Reasoning", total_reasoning),
    ]
    .into_iter()
    .filter(|(_, _, n)| *n > 0)
    .map(|(kind, label, tokens)| UsageSliceView {
        kind: kind.into(),
        label: label.into(),
        tokens,
        tokens_label: token_label(tokens),
        percent: share_pct(tokens, total),
    })
    .collect();

    let total_input = total_uncached + total_cached + total_cache_write;
    let cache_hit_percent = share_pct(total_cached, total_input);
    let cache_hit_label = if total_input > 0 {
        format!("{cache_hit_percent}%")
    } else {
        String::new()
    };
    let active_days = active_day_set.len() as u32;
    let daily_avg_tokens = if total == 0 {
        String::new()
    } else if hourly {
        format!(
            "{}/hr",
            token_label(total / (active_hour_set.len() as u64).max(1))
        )
    } else {
        format!("{}/day", token_label(total / u64::from(active_days.max(1))))
    };

    // Distinct sessions from sources (deduped across days/models), filtered when a provider is picked.
    let sessions: u64 = summary
        .map(|s| {
            let from_sources: u64 = s
                .sources
                .iter()
                .filter(|src| {
                    selected_provider.is_empty()
                        || src.fingerprint.provider.as_str() == selected_provider
                })
                .map(|src| src.distinct_sessions)
                .sum();
            if from_sources > 0 {
                from_sources
            } else {
                rows.iter().map(|r| r.sessions).max().unwrap_or(0)
            }
        })
        .unwrap_or(0);

    // Partial/failed source scan notices.
    let mut source_notices: Vec<String> = vec![];
    for src in summary.into_iter().flat_map(|s| &s.sources) {
        if matches!(
            src.status,
            UsageSourceStatus::Partial | UsageSourceStatus::Failed
        ) {
            let msg = src
                .message
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| {
                    format!(
                        "{} history could not be fully scanned.",
                        usage_provider_label(src.fingerprint.provider.as_str())
                    )
                });
            if !source_notices.contains(&msg) {
                source_notices.push(msg);
            }
        }
    }

    let range_label = summary
        .map(|s| {
            if s.since_day == s.until_day {
                short_day_label(&s.since_day).1
            } else {
                format!(
                    "{} – {}",
                    short_day_label(&s.since_day).0,
                    short_day_label(&s.until_day).1
                )
            }
        })
        .unwrap_or_default();

    UsageView {
        loading: model.pages.usage_loading,
        error: model.pages.usage_error.clone(),
        range_label,
        days,
        hourly,
        total_tokens: token_label(total),
        total_tokens_exact: count_label(total as i64),
        total_cost: if summary.is_some() {
            cost_of(total_usd)
        } else {
            String::new()
        },
        cache_hit_percent,
        cache_hit_label,
        daily_avg_tokens,
        active_days,
        sessions,
        turns: total_turns,
        token_mix,
        selected_provider,
        providers,
        series,
        rows,
        by_model,
        source_notices,
        notice: String::new(),
    }
}
