//! The Usage page (tokens, cost, limits and balances), and the dialog that
//! shows how full the open thread's context and its provider's limits are.

use domovoi_core::Event;
use domovoi_core::view::{
    ContextUsageView, LimitWindowView, ProviderBalanceView, ProviderLimitsView,
    ProviderPlanUsageView, SessionUsageView, UsageRowView, UsageSeriesPointView, UsageView,
};
use raven::*;

use super::schedule::local_time;
use super::ui::Action;
use super::widgets::*;
use super::workspace::Pane;

const SPANS: [(u32, &str); 4] = [
    (1, "Today"),
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
];
const CHART_HEIGHT: f32 = 160.0;

pub struct UsagePane {
    pub root: Rid,
    refresh: Rid,
    scroll: Rid,
    page: Rid,
    last: Option<UsageView>,
}

impl UsagePane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "usage-pane");
        let header = row(root, 8.0);
        fill(header, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let refresh = chip(
            header,
            "Refresh limits",
            actions,
            Action::core(Event::RefreshUsageLimits),
        );
        name(refresh, "usage-refresh-limits");
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        name(scroll, "usage-scroll");
        let page = add(scroll, panel(R_WIDGET_VBOX, 10.0));
        visible(root, false);
        Self {
            root,
            refresh,
            scroll,
            page,
            last: None,
        }
    }

    pub fn update(&mut self, view: &UsageView, actions: &Actions) {
        if self.last.as_ref() == Some(view) {
            return;
        }
        unsafe {
            Rbutton_set_text(
                self.refresh,
                if view.limits_refreshing {
                    c"Refreshing…"
                } else {
                    c"Refresh limits"
                }
                .as_ptr(),
            )
        };
        enabled(self.refresh, !view.limits_refreshing);
        redraw(self.page, self.scroll, || draw(self.page, view, actions));
        self.last = Some(view.clone());
    }
}

fn draw(page: Rid, view: &UsageView, actions: &Actions) {
    let spans = wrap_row(page);
    let days = if view.days == 0 { 7 } else { view.days };
    for (span, title) in SPANS {
        let pick = add(
            spans,
            button(
                title,
                if span == days {
                    R_BUTTON_PRIMARY
                } else {
                    R_BUTTON_FLAT
                },
                actions,
                Action::core(Event::LoadUsage { days: span }),
            ),
        );
        name(pick, &format!("usage-days:{span}"));
    }
    if let Some(error) = &view.error {
        note(page, error, "error-text");
    }
    for notice in &view.source_notices {
        note(page, notice, "usage-warn-text");
    }
    if !view.providers.is_empty() {
        providers(page, view, actions);
    }
    if !view.balances.is_empty() {
        let card = card_column(page, 10.0);
        heading(card, "Account balances");
        for balance in &view.balances {
            account_balance(card, balance, actions);
        }
    }
    if !view.account_usage.is_empty() {
        let card = card_column(page, 10.0);
        heading(card, "Account usage");
        for usage in &view.account_usage {
            plan_usage(card, usage, actions);
        }
    }
    if view.rows.is_empty() {
        note(
            page,
            if view.loading {
                "Loading usage…"
            } else {
                "No usage yet. Turns run in this range show up here."
            },
            "muted",
        );
    } else {
        figures(page, view);
        if !view.series.is_empty() {
            let card = card_column(page, 8.0);
            chart(card, view);
        }
        if !view.token_mix.is_empty() {
            let card = card_column(page, 8.0);
            heading(card, "Token composition");
            mix(card, view);
        }
        let priced =
            !view.total_cost.is_empty() || view.rows.iter().any(|row| !row.cost.is_empty());
        if !view.by_model.is_empty() {
            let card = card_column(page, 8.0);
            heading(card, "By model");
            table(card, &view.by_model, None, priced, 280.0);
        }
        let card = card_column(page, 8.0);
        heading(card, if view.hourly { "By hour" } else { "By day" });
        table(card, &view.rows, Some(view.hourly), priced, 360.0);
    }
    if !view.limits.is_empty() {
        let card = card_column(page, 12.0);
        heading(card, "Limits");
        for limits in &view.limits {
            provider_limits(card, limits, actions);
        }
    }
    if !view.notice.is_empty() {
        note(page, &view.notice, "muted");
    }
}

/// `42%`, `<1%` for a share that rounds to nothing, `—` with no tokens.
fn share(percent: u32, tokens: u64) -> String {
    match (tokens, percent) {
        (0, _) => "—".into(),
        (_, 0) => "<1%".into(),
        _ => format!("{percent}%"),
    }
}

fn compact(tokens: u64) -> String {
    match tokens {
        1_000_000_000.. => format!("{:.1}B", tokens as f64 / 1e9),
        1_000_000.. => format!("{:.1}M", tokens as f64 / 1e6),
        1_000.. => format!("{:.0}k", tokens as f64 / 1e3),
        _ => tokens.to_string(),
    }
}

fn ago(checked: &str, word: &str) -> String {
    match checked {
        "" => String::new(),
        "now" => format!("{word} now"),
        _ => format!("{word} {checked} ago"),
    }
}

type Tint = (f32, f32, f32);

/// The same color for a provider wherever it shows.
fn provider_tint(key: &str) -> Tint {
    const OTHERS: [Tint; 4] = [
        (0.90, 0.45, 0.62),
        (0.35, 0.70, 0.75),
        (0.75, 0.62, 0.25),
        (0.50, 0.58, 0.68),
    ];
    match key {
        "claude" => (0.85, 0.47, 0.34),
        "codex" => (0.13, 0.64, 0.50),
        "pi" => (0.58, 0.44, 0.90),
        "antigravity" => (0.26, 0.52, 0.96),
        _ => OTHERS[key.chars().map(|c| c as usize).sum::<usize>() % OTHERS.len()],
    }
}

fn slice_tint(kind: &str) -> Tint {
    match kind {
        "input" => (0.25, 0.52, 0.96),
        "cached" => (0.28, 0.75, 0.63),
        "cache_write" => (0.25, 0.70, 0.88),
        "output" => (0.42, 0.40, 0.87),
        "reasoning" => (0.67, 0.42, 0.85),
        _ => (0.55, 0.55, 0.60),
    }
}

fn block(parent: Rid, tint: Tint, radius: f32) -> Rid {
    let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    unsafe {
        Rborder_set_background(widget, tint.0, tint.1, tint.2, 1.0);
        Rborder_set_corner_radius(widget, radius, radius, radius, radius);
    }
    widget
}

fn dot(parent: Rid, tint: Tint) {
    let widget = block(parent, tint, 4.0);
    unsafe {
        Rwidget_set_size(widget, 8.0, 8.0);
        Rslot_set_valign(widget, R_VALIGN_CENTER);
    }
}

/// Parts of a whole as one bar.
fn parts(parent: Rid, values: impl Iterator<Item = (Tint, u64)>) {
    let line = row(parent, 2.0);
    unsafe { Rwidget_set_accessible_hidden(line, 1) };
    for (tint, tokens) in values.filter(|(_, tokens)| *tokens > 0) {
        let part = block(line, tint, 3.0);
        unsafe {
            Rwidget_set_size(part, -1.0, 7.0);
            Rwidget_set_min_size(part, 2.0, 7.0);
            Rslot_set_fill(part, tokens as f32);
        }
    }
}

fn bar(parent: Rid, percent: u32, classes: &str, title: &str) {
    let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_PROGRESSBAR) });
    class(widget, classes);
    unsafe {
        Rwidget_set_size(widget, -1.0, 6.0);
        Rwidget_set_metric(widget, R_METRIC_CORNER_RADIUS, 999.0);
        Rprogress_bar_set_value(widget, percent.min(100) as f32 / 100.0);
        Rwidget_set_accessible_name(widget, string(title).as_ptr());
    }
}

fn level(percent: u32) -> (&'static str, &'static str) {
    match percent {
        90.. => ("usage-high", "usage-high-text"),
        75.. => ("usage-warn", "usage-warn-text"),
        _ => ("usage-ok", "usage-ok-text"),
    }
}

fn providers(page: Rid, view: &UsageView, actions: &Actions) {
    let chips = wrap_row(page);
    let pick = |title: &str, key: &str, tip: &str| {
        let widget = add(
            chips,
            button(
                title,
                if view.selected_provider == key {
                    R_BUTTON_PRIMARY
                } else {
                    R_BUTTON_FLAT
                },
                actions,
                Action::core(Event::FilterUsageProvider {
                    provider: key.into(),
                }),
            ),
        );
        name(widget, &format!("usage-provider:{key}"));
        unsafe { Rwidget_set_tooltip(widget, string(tip).as_ptr()) };
    };
    pick("All providers", "", "Every provider");
    for provider in &view.providers {
        let tip = if provider.cost.is_empty() {
            provider.label.clone()
        } else {
            format!("{}: {}", provider.label, provider.cost)
        };
        pick(
            &format!(
                "{} · {} · {}",
                provider.label,
                provider.tokens_label,
                share(provider.share_percent, provider.tokens)
            ),
            &provider.key,
            &tip,
        );
    }
    if view.providers.len() > 1 {
        parts(
            page,
            view.providers
                .iter()
                .map(|provider| (provider_tint(&provider.key), provider.tokens)),
        );
    }
}

/// The span's headline figures.
fn figures(page: Rid, view: &UsageView) {
    // Two by two: the pane can be narrow.
    let top = row(page, 8.0);
    let bottom = row(page, 8.0);
    let figure = |cards: Rid, title: &str, value: &str, detail: &str| {
        let border = card(cards, "card", CARD_PAD_X, CARD_PAD_Y);
        unsafe { Rslot_set_fill(border, 1.0) };
        let column = add(border, panel(R_WIDGET_VBOX, 2.0));
        note(column, title, "meta");
        let value = if value.is_empty() { "—" } else { value };
        let value = add(column, label(value, 19.0, true));
        unsafe { Rlabel_set_wrap(value, 0) };
        note(column, detail, "muted");
        border
    };
    let total = figure(top, "Total tokens", &view.total_tokens, &view.range_label);
    if !view.total_tokens_exact.is_empty() {
        let exact = format!("{} tokens", view.total_tokens_exact);
        unsafe { Rwidget_set_tooltip(total, string(&exact).as_ptr()) };
    }
    figure(top, "Cost", &view.total_cost, "Estimated");
    let cache = figure(
        bottom,
        "Cache hit",
        &view.cache_hit_label,
        "Input read from cache",
    );
    if !view.cache_hit_label.is_empty() {
        let column = unsafe { Rwidget_get_child(cache, 0) };
        bar(column, view.cache_hit_percent, "usage-ok", "Cache hit");
    }
    let counts = format!(
        "{} · {}",
        count(view.sessions as usize, "session"),
        count(view.turns as usize, "turn")
    );
    let activity = if view.hourly || view.active_days == 0 {
        counts
    } else {
        format!(
            "{} · {counts}",
            count(view.active_days as usize, "active day")
        )
    };
    figure(
        bottom,
        if view.hourly {
            "Per active hour"
        } else {
            "Per active day"
        },
        &view.daily_avg_tokens,
        &activity,
    );
}

/// What a bar of the chart says when it is pointed at.
fn slot_text(point: &UsageSeriesPointView) -> String {
    let mut lines = vec![if point.cost.is_empty() {
        format!("{}: {}", point.detail_label, point.total_label)
    } else {
        format!(
            "{}: {} ({})",
            point.detail_label, point.total_label, point.cost
        )
    }];
    if point.by_provider.len() > 1 {
        lines.extend(
            point
                .by_provider
                .iter()
                .map(|part| format!("{} {}", part.provider, compact(part.tokens))),
        );
    }
    lines.join("\n")
}

/// Tokens over the span, a bar per hour or day, stacked by provider.
fn chart(card: Rid, view: &UsageView) {
    let peak = view
        .series
        .iter()
        .map(|point| point.total_tokens)
        .max()
        .unwrap_or(0)
        .max(1);
    let title = row(card, 8.0);
    heading(
        title,
        if view.hourly {
            "Today by hour"
        } else {
            "Daily activity"
        },
    );
    fill(title, unsafe { Rwidget_create(R_WIDGET_SPACER) });
    word(title, &format!("Peak {}", compact(peak)), 11.5, "muted");
    let bars = name(row(card, 2.0), "usage-chart");
    unsafe { Rwidget_set_size(bars, -1.0, CHART_HEIGHT) };
    for point in &view.series {
        let slot = fill(bars, panel(R_WIDGET_VBOX, 1.0));
        let text = slot_text(point);
        unsafe {
            Rwidget_set_tooltip(slot, string(&text).as_ptr());
            Rwidget_set_accessible_name(slot, string(&text).as_ptr());
        }
        fill(slot, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let whole = [("", point.total_tokens)];
        let stack: Vec<(&str, u64)> = if point.by_provider.is_empty() {
            whole.to_vec()
        } else {
            point
                .by_provider
                .iter()
                .map(|part| (part.provider_key.as_str(), part.tokens))
                .collect()
        };
        for (key, tokens) in stack.into_iter().filter(|(_, tokens)| *tokens > 0) {
            let tint = if key.is_empty() {
                (0.25, 0.52, 0.96)
            } else {
                provider_tint(key)
            };
            let part = block(slot, tint, 2.0);
            let height = (CHART_HEIGHT - 12.0) * tokens as f32 / peak as f32;
            unsafe { Rwidget_set_size(part, -1.0, height.max(1.0)) };
        }
    }
    // A label every few slots, so they don't crowd.
    let step = view.series.len().div_ceil(7).max(1);
    let axis = row(card, 0.0);
    for slots in view.series.chunks(step) {
        let label = fill(axis, label(&slots[0].label, 11.0, false));
        class(label, "muted");
        unsafe {
            Rlabel_set_wrap(label, 0);
            Rslot_set_fill(label, slots.len() as f32);
        }
    }
    let mut seen = Vec::new();
    for part in view.series.iter().flat_map(|point| &point.by_provider) {
        if !seen.contains(&(&part.provider_key, &part.provider)) {
            seen.push((&part.provider_key, &part.provider));
        }
    }
    if seen.len() > 1 {
        let legend = wrap_row(card);
        for (key, provider) in seen {
            let entry = row(legend, 4.0);
            dot(entry, provider_tint(key));
            word(entry, provider, 11.5, "muted");
        }
    }
}

/// What the tokens were: input, cache reads and writes, output, reasoning.
fn mix(card: Rid, view: &UsageView) {
    parts(
        card,
        view.token_mix
            .iter()
            .map(|slice| (slice_tint(&slice.kind), slice.tokens)),
    );
    let entries = wrap_row(card);
    for slice in &view.token_mix {
        let entry = row(entries, 5.0);
        dot(entry, slice_tint(&slice.kind));
        word(
            entry,
            &format!(
                "{} {} · {}%",
                slice.label, slice.tokens_label, slice.percent
            ),
            12.0,
            "meta",
        );
    }
}

/// `hourly` is set for the rows over time, which start with when they were.
fn table(card: Rid, rows: &[UsageRowView], hourly: Option<bool>, priced: bool, tallest: f32) {
    type Cell = fn(&UsageRowView) -> String;
    let mut columns: Vec<(&str, f32, bool, Cell)> = Vec::new();
    match hourly {
        Some(true) => columns.push(("Hour", 70.0, false, |row| {
            if row.hour_label.is_empty() {
                row.day.clone()
            } else {
                row.hour_label.clone()
            }
        })),
        Some(false) => columns.push(("When", 130.0, false, |row| {
            format!("{} {}", row.day, row.hour_label).trim().to_owned()
        })),
        None => {}
    }
    columns.extend::<[(&str, f32, bool, Cell); 10]>([
        ("Provider", 96.0, false, |row| row.provider.clone()),
        ("Model", 170.0, false, |row| row.model.clone()),
        ("Total", 72.0, true, |row| row.total.clone()),
        ("Share", 58.0, true, |row| {
            share(row.share_percent, row.total_tokens)
        }),
        ("Input", 72.0, true, |row| row.input.clone()),
        ("Cache read", 84.0, true, |row| row.cached.clone()),
        ("Cache write", 84.0, true, |row| row.cache_write.clone()),
        ("Output", 72.0, true, |row| row.output.clone()),
        ("Reasoning", 80.0, true, |row| row.reasoning.clone()),
        ("Cache hit", 76.0, true, |row| {
            format!("{}%", row.cache_hit_percent)
        }),
    ]);
    columns.push(("Sessions", 72.0, true, |row| row.sessions.to_string()));
    if priced {
        columns.push(("Cost", 72.0, true, |row| row.cost.clone()));
    }
    let widget = add(card, unsafe { Rwidget_create(R_WIDGET_TABLE) });
    for (index, (title, width, number, _)) in columns.iter().enumerate() {
        unsafe {
            Rtable_add_column(widget, string(title).as_ptr(), *width);
            // The figures are shortened ("1.2M"): sorting their text would mislead.
            Rtable_set_column_sortable(widget, index as i32, 0);
            if *number {
                Rtable_set_column_align(widget, index as i32, 1.0);
            }
        }
    }
    for row in rows {
        unsafe {
            let index = Rtable_add_row(widget, std::ptr::null());
            for (column, (_, _, _, cell)) in columns.iter().enumerate() {
                Rtable_set_cell(widget, index, column as i32, string(&cell(row)).as_ptr());
            }
        }
    }
    let height = ((rows.len() + 1) as f32 * 28.0 + 14.0).min(tallest);
    unsafe { Rwidget_set_size(widget, -1.0, height) };
}

fn web_link(parent: Rid, limits: &ProviderLimitsView, actions: &Actions) {
    if limits.external_url.is_empty() {
        return;
    }
    let text = if limits.external_label.is_empty() {
        "Usage on the web"
    } else {
        &limits.external_label
    };
    chip(
        parent,
        text,
        actions,
        Action::OpenUrl(limits.external_url.clone()),
    );
}

fn provider_limits(card: Rid, limits: &ProviderLimitsView, actions: &Actions) {
    let column = add(card, panel(R_WIDGET_VBOX, 6.0));
    let line = row(column, 8.0);
    word(line, &limits.provider, 13.0, "row-title");
    word(line, &ago(&limits.checked, "Updated"), 11.5, "muted");
    fill(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
    web_link(line, limits, actions);
    if !limits.notice.is_empty() {
        note(column, &limits.notice, "muted");
    } else if limits.windows.is_empty() {
        note(column, "No usage windows reported.", "muted");
    }
    for window in &limits.windows {
        limit_window(column, window);
    }
}

/// How much of a window is used, against how much of its time has passed.
fn limit_window(parent: Rid, window: &LimitWindowView) {
    let (fill_class, text_class) = level(window.percent);
    let line = row(parent, 8.0);
    wide(line, &window.label, 12.5, "row-title");
    word(line, &format!("{}%", window.percent), 12.0, text_class);
    bar(parent, window.percent, fill_class, &window.label);
    let resets = match (window.resets.as_str(), local_time(&window.resets_at)) {
        ("", _) => String::new(),
        ("now", _) => "Resets now".into(),
        (resets, Some(at)) => format!("Resets {resets} · {at}"),
        (resets, None) => format!("Resets {resets}"),
    };
    let pace = match window.pace.as_str() {
        "ahead" => "Ahead of pace",
        "on" => "On pace",
        "under" => "Under pace",
        _ => "",
    };
    let passed = if window.elapsed_percent > 0 {
        format!("{}% of the time has passed", window.elapsed_percent)
    } else {
        String::new()
    };
    let detail = [resets.as_str(), pace, &passed]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    if !detail.is_empty() {
        note(parent, &detail, "muted");
    }
}

fn account_line(
    parent: Rid,
    title: &str,
    detail: &str,
    refreshing: bool,
    refresh: Event,
    actions: &Actions,
) -> Rid {
    let column = add(parent, panel(R_WIDGET_VBOX, 4.0));
    let line = row(column, 8.0);
    word(line, title, 13.0, "row-title");
    wide(line, detail, 11.5, "muted");
    let again = chip(
        line,
        if refreshing {
            "Refreshing…"
        } else {
            "Refresh"
        },
        actions,
        Action::core(refresh),
    );
    enabled(again, !refreshing);
    column
}

fn account_balance(card: Rid, balance: &ProviderBalanceView, actions: &Actions) {
    let column = account_line(
        card,
        &balance.provider,
        &ago(&balance.checked, "Checked"),
        balance.refreshing,
        Event::RefreshServiceBalance {
            id: balance.service_id.clone(),
        },
        actions,
    );
    for amount in &balance.amounts {
        add(
            column,
            label(&format!("{} {}", amount.currency, amount.total), 17.0, true),
        );
        let parts = [
            (&amount.granted, "granted"),
            (&amount.topped_up, "topped up"),
        ]
        .into_iter()
        .filter(|(value, _)| !value.is_empty())
        .map(|(value, word)| format!("{value} {word}"))
        .collect::<Vec<_>>();
        if !parts.is_empty() {
            note(column, &parts.join(" · "), "muted");
        }
    }
    if balance.observed && balance.amounts.is_empty() {
        note(column, "No balance reported.", "muted");
    } else if !balance.observed && balance.issue.is_empty() {
        note(column, "Not checked yet.", "muted");
    }
    if balance.observed && !balance.usable {
        note(
            column,
            &format!(
                "{} says this account cannot currently make requests.",
                balance.provider
            ),
            "usage-warn-text",
        );
    }
    if !balance.issue.is_empty() {
        note(column, &balance.issue, "muted");
    }
}

/// A plan's quotas are the provider's own percentages: never an alert color.
fn plan_usage(card: Rid, usage: &ProviderPlanUsageView, actions: &Actions) {
    let plan = if usage.plan.is_empty() {
        String::new()
    } else {
        format!("Plan: {}", usage.plan)
    };
    let detail = [plan, ago(&usage.checked, "Checked")]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let column = account_line(
        card,
        &usage.provider,
        &detail,
        usage.refreshing,
        Event::RefreshServiceUsage {
            id: usage.service_id.clone(),
        },
        actions,
    );
    let quota = |title: &str, percent: &str, filled: u32, resets: &str| {
        let line = row(column, 8.0);
        wide(line, title, 12.5, "meta");
        word(line, percent, 12.0, "meta");
        bar(column, filled, "usage-ok", title);
        match resets {
            "" => {}
            "now" => {
                note(column, "Resets now", "muted");
            }
            _ => {
                note(column, &format!("Resets {resets}"), "muted");
            }
        }
    };
    for window in &usage.windows {
        quota(
            &window.label,
            &window.percent,
            window.bar_percent,
            &window.resets,
        );
    }
    if let Some(tools) = &usage.mcp_tools {
        quota(&tools.label, &tools.percent, tools.bar_percent, "");
    }
    if usage.observed && usage.windows.is_empty() {
        note(column, "No plan usage was reported for this key.", "muted");
    } else if !usage.observed && usage.issue.is_empty() {
        note(column, "Not checked yet.", "muted");
    }
    if !usage.issue.is_empty() {
        note(column, &usage.issue, "usage-warn-text");
    }
}

/// The dialog behind the header's usage pill. It follows the view while open:
/// OpenCode's context arrives after it is asked for.
#[derive(Default)]
pub struct UsageDetails {
    sheet: Option<(Rid, Rid, Rid)>,
    last: Option<SessionUsageView>,
}

impl UsageDetails {
    pub fn open(&mut self, window: Rid, view: &SessionUsageView, actions: &Actions) {
        if self.sheet.is_some_and(|(root, ..)| valid(root)) {
            return;
        }
        let root = name(panel(R_WIDGET_VBOX, 10.0), "usage-details");
        padding(root, 16.0, 14.0);
        unsafe { Rwidget_set_min_size(root, 400.0, 0.0) };
        let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe { Rwidget_set_size(scroll, -1.0, 420.0) };
        let body = add(scroll, panel(R_WIDGET_VBOX, 8.0));
        let buttons = row(root, 8.0);
        chip(
            buttons,
            "All usage",
            actions,
            Action::UsageDetailsDone(Some(Box::new(Action::OpenPane(Pane::Usage)))),
        );
        fill(buttons, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let done = name(
            add(
                buttons,
                button(
                    "Done",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::UsageDetailsDone(None),
                ),
            ),
            "usage-details-done",
        );
        self.sheet = Some((root, scroll, body));
        self.last = None;
        self.update(Some(view), actions);
        unsafe {
            Rdialog_open(window, root, None, std::ptr::null_mut());
            Rwidget_focus(done);
        }
    }

    pub fn close(&mut self) {
        if let Some((root, ..)) = self.sheet.take()
            && valid(root)
        {
            unsafe { Rdialog_close(root, 0) };
        }
    }

    /// The open dialog, to look up its widgets (the UI fixture).
    pub fn root(&self) -> Option<Rid> {
        self.sheet
            .map(|(root, ..)| root)
            .filter(|root| valid(*root))
    }

    /// True once when the user closed the dialog themself.
    pub fn dismissed(&mut self) -> bool {
        self.sheet.take_if(|(root, ..)| !valid(*root)).is_some()
    }

    pub fn update(&mut self, view: Option<&SessionUsageView>, actions: &Actions) {
        if self.root().is_none() {
            return;
        }
        let Some((_, scroll, body)) = self.sheet else {
            return;
        };
        let Some(view) = view else {
            self.close();
            return;
        };
        if self.last.as_ref() == Some(view) {
            return;
        }
        redraw(body, scroll, || session(body, view, actions));
        self.last = Some(view.clone());
    }
}

fn session(body: Rid, view: &SessionUsageView, actions: &Actions) {
    if let Some(context) = &view.context {
        context_usage(body, context, actions);
    }
    if view.can_inspect_context {
        if let Some(inspection) = &view.context_inspection {
            if inspection.loading {
                note(body, "Reading active context…", "muted");
            }
            if !inspection.error.is_empty() {
                note(body, &inspection.error, "error-text");
            }
            for line in &inspection.usage {
                stat(body, &line.label, &line.value);
            }
            if !inspection.history.is_empty() {
                heading(body, "Active history");
            } else if !inspection.loading && inspection.error.is_empty() {
                note(
                    body,
                    "No conversation entries in the active context.",
                    "muted",
                );
            }
            for entry in &inspection.history {
                note(body, &entry.label, "muted");
                let text = note(body, &entry.value, "meta");
                unsafe { Rlabel_set_selectable(text, 1) };
            }
            if inspection.truncated {
                note(body, "Some context previews were shortened.", "muted");
            }
        }
        let inspect = chip(
            row(body, 0.0),
            if view.context_inspection.is_some() {
                "Refresh context"
            } else {
                "Inspect OpenCode context"
            },
            actions,
            Action::core(Event::InspectOpenCodeContext),
        );
        name(inspect, "usage-inspect-context");
        enabled(
            inspect,
            !view
                .context_inspection
                .as_ref()
                .is_some_and(|inspection| inspection.loading),
        );
    }
    if let Some(limits) = &view.limits {
        let line = row(body, 8.0);
        heading(line, &format!("{} limits", limits.provider));
        wide(line, &ago(&view.limits_checked, "Updated"), 11.5, "muted");
        web_link(line, limits, actions);
        if !view.limits_notice.is_empty() {
            note(body, &view.limits_notice, "muted");
        }
        for window in &limits.windows {
            limit_window(body, window);
        }
    }
    if let Some(balance) = &view.balance {
        account_balance(body, balance, actions);
    }
}

fn stat(parent: Rid, title: &str, value: &str) {
    let line = row(parent, 8.0);
    wide(line, title, 12.5, "meta");
    word(line, value, 12.5, "meta");
}

fn context_usage(body: Rid, context: &ContextUsageView, actions: &Actions) {
    heading(body, "Context");
    let headline = [&context.label, &context.remaining_label]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
    note(body, &headline, "meta");
    if context.max_tokens > 0 {
        let level = if context.critical {
            "usage-high"
        } else if context.high {
            "usage-warn"
        } else {
            "usage-ok"
        };
        bar(body, context.percent, level, "Context used");
        if context.compact_at_percent > 0 {
            note(
                body,
                &format!("Compacts at {}%", context.compact_at_percent),
                "muted",
            );
        }
    }
    if context.critical || context.high {
        note(
            body,
            if context.critical {
                "Nearly full: the agent will compact the conversation soon."
            } else {
                "Getting full: the agent will compact the conversation soon."
            },
            "usage-warn-text",
        );
    }
    for line in &context.breakdown {
        stat(body, &line.label, &line.value);
    }
    if context.cache_hit_percent > 0 || !context.cache_hit_label.is_empty() {
        stat(
            body,
            "Input read from the prompt cache",
            &format!("{}%", context.cache_hit_percent),
        );
    }
    if !context.cost.is_empty() {
        stat(body, "Cost so far", &context.cost);
    }
    if context.can_compact {
        chip(
            row(body, 0.0),
            "Compact now",
            actions,
            Action::UsageDetailsDone(Some(Box::new(Action::core(Event::Compact)))),
        );
    }
}
