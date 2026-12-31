//! The Limits & Credits page (remaining balances, subscription rate limits,
//! and coding-plan quotas), plus shared window/balance widgets reused by the
//! thread header's usage details dialog.

use domovoi_core::Event;
use domovoi_core::view::{
    LimitWindowView, LimitsView, ProviderBalanceAmountView, ProviderBalanceView,
    ProviderLimitsView,
};
use raven::*;

use super::schedule::local_time;
use super::ui::Action;
use super::widgets::*;
use super::workspace::Pane;

pub struct LimitsPane {
    pub root: Rid,
    refresh: Rid,
    scroll: Rid,
    page: Rid,
    last: Option<LimitsView>,
}

impl LimitsPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "limits-pane");
        let header = row(root, 8.0);
        let titles = fill(header, panel(R_WIDGET_VBOX, 2.0));
        add(titles, label("Limits & Credits", 18.0, true));
        note(
            titles,
            "Current quotas, remaining credits, and rate limits across providers",
            "muted",
        );
        let open_usage = chip(
            header,
            "Usage",
            actions,
            Action::OpenPane(Pane::Usage),
        );
        name(open_usage, "limits-open-usage");
        let refresh = chip(
            header,
            "Refresh",
            actions,
            Action::core(Event::RefreshLimits),
        );
        name(refresh, "limits-refresh");
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        name(scroll, "limits-scroll");
        let page = add(scroll, panel(R_WIDGET_VBOX, 12.0));
        visible(root, false);
        Self {
            root,
            refresh,
            scroll,
            page,
            last: None,
        }
    }

    pub fn update(&mut self, view: &LimitsView, actions: &Actions) {
        if self.last.as_ref() == Some(view) {
            return;
        }
        unsafe {
            Rbutton_set_text(
                self.refresh,
                if view.refreshing {
                    c"Refreshing…"
                } else {
                    c"Refresh"
                }
                .as_ptr(),
            )
        };
        enabled(self.refresh, !view.refreshing);
        redraw(self.page, self.scroll, || draw(self.page, view, actions));
        self.last = Some(view.clone());
    }
}

fn draw(page: Rid, view: &LimitsView, actions: &Actions) {
    if view.overall_status != "empty" {
        status_pill(page, view);
    }
    if view.providers.is_empty() && view.balances.is_empty() {
        note(
            page,
            "No limits reported. Connect a subscription provider or balance-reporting service to track quotas here.",
            "muted",
        );
        return;
    }
    if !view.balances.is_empty() {
        heading(page, "Remaining Credits & Balances");
        for chunk in view.balances.chunks(2) {
            let line = row(page, 10.0);
            for balance in chunk {
                let card = card_column(line, 8.0);
                unsafe { Rslot_set_fill(card, 1.0) };
                account_balance(card, balance, actions);
            }
            if chunk.len() == 1 {
                fill(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            }
        }
    }
    if !view.providers.is_empty() {
        heading(page, "Rate Limits & Quota Allowances");
        for chunk in view.providers.chunks(3) {
            let line = row(page, 10.0);
            for limits in chunk {
                let card = card_column(line, 8.0);
                unsafe { Rslot_set_fill(card, 1.0) };
                provider_limits(card, limits, actions);
            }
            for _ in chunk.len()..3 {
                fill(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            }
        }
    }
    if view
        .providers
        .iter()
        .any(|p| p.windows.iter().any(|w| w.elapsed_percent > 0 && w.elapsed_percent < 100))
    {
        note(
            page,
            "Tick mark shows linear remaining pace for elapsed time in each window.",
            "muted",
        );
    }
}

fn status_pill(page: Rid, view: &LimitsView) {
    let line = row(page, 8.0);
    let (_, text_class) = match view.overall_status.as_str() {
        "danger" => ("usage-high", "usage-high-text"),
        "caution" => ("usage-warn", "usage-warn-text"),
        _ => ("usage-ok", "meta"),
    };
    word(line, &view.status_label, 12.0, text_class);
    let mut parts = Vec::new();
    if view.total_accounts > 0 {
        parts.push(if view.total_accounts == 1 {
            "1 account".into()
        } else {
            format!("{} accounts", view.total_accounts)
        });
    }
    if view.attention_count > 0 {
        parts.push(format!("{} needing attention", view.attention_count));
    }
    if !view.last_checked.is_empty() {
        parts.push(ago(&view.last_checked, "Updated"));
    }
    if let Some(tightest) = &view.tightest {
        let owner = if view.tightest_provider.is_empty() {
            &tightest.label
        } else {
            &view.tightest_provider
        };
        parts.push(format!(
            "Tightest: {owner} {} ({}% left)",
            tightest.label, tightest.remaining_percent
        ));
    }
    if !parts.is_empty() {
        word(line, &parts.join(" · "), 11.5, "muted");
    }
}

pub(super) fn ago(checked: &str, word_label: &str) -> String {
    match checked {
        "" => String::new(),
        "now" => format!("{word_label} now"),
        _ => format!("{word_label} {checked} ago"),
    }
}

pub(super) fn format_amount(amount: &ProviderBalanceAmountView) -> String {
    format_part(&amount.total, &amount.currency)
}

fn format_part(value: &str, currency: &str) -> String {
    match currency.to_ascii_uppercase().as_str() {
        "USD" | "" => format!("${value}"),
        "EUR" => format!("€{value}"),
        "GBP" => format!("£{value}"),
        other => format!("{value} {other}"),
    }
}

fn remaining_level(window: &LimitWindowView) -> (&'static str, &'static str) {
    if window.remaining_percent <= 10 {
        ("usage-high", "usage-high-text")
    } else if window.high {
        ("usage-warn", "usage-warn-text")
    } else {
        ("usage-ok", "meta")
    }
}

pub(super) fn web_link(parent: Rid, limits: &ProviderLimitsView, actions: &Actions) {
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
    let line = row(card, 6.0);
    super::usage::provider_dot(line, &limits.provider_key);
    word(line, &limits.provider, 13.5, "row-title");
    if !limits.plan.is_empty() {
        word(line, &limits.plan, 11.0, "muted");
    } else if limits.kind == "plan" {
        word(line, "Plan", 11.0, "muted");
    }
    fill(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
    if matches!(limits.status.as_str(), "danger" | "caution" | "unavailable") {
        let label_text = match limits.status.as_str() {
            "danger" => "Limit reached",
            "caution" => "Near limit",
            _ => "Unavailable",
        };
        let cls = match limits.status.as_str() {
            "danger" => "usage-high-text",
            "caution" => "usage-warn-text",
            _ => "muted",
        };
        word(line, label_text, 11.0, cls);
    }
    if !limits.service_id.is_empty() {
        let refresh = chip(
            line,
            if limits.refreshing { "…" } else { "Refresh" },
            actions,
            Action::core(Event::RefreshServiceUsage {
                id: limits.service_id.clone(),
            }),
        );
        enabled(refresh, !limits.refreshing);
    }
    web_link(line, limits, actions);
    if !limits.notice.is_empty() {
        note(
            card,
            &limits.notice,
            if limits.windows.is_empty() {
                "muted"
            } else {
                "usage-warn-text"
            },
        );
    } else if limits.windows.is_empty() {
        note(card, "No usage windows reported.", "muted");
    }
    for window in &limits.windows {
        limit_window(card, window);
    }
    if !limits.checked.is_empty() && !limits.windows.is_empty() {
        note(card, &ago(&limits.checked, "Updated"), "muted");
    }
}

/// One quota window: remaining headroom first, calm neutral bar when healthy,
/// urgent callout line when critically low or ahead of pace.
pub(super) fn limit_window(parent: Rid, window: &LimitWindowView) {
    let (fill_class, text_class) = remaining_level(window);
    let urgent = window.remaining_percent <= 10 || (window.high && window.pace == "ahead");
    let line = row(parent, 8.0);
    wide(line, &window.label, 12.5, "row-title");
    word(
        line,
        &format!("{}% Remaining", window.remaining_percent),
        12.0,
        text_class,
    );
    let bar = add(parent, unsafe { Rwidget_create(R_WIDGET_PROGRESSBAR) });
    class(bar, fill_class);
    unsafe {
        Rwidget_set_size(bar, -1.0, 6.0);
        Rwidget_set_metric(bar, R_METRIC_CORNER_RADIUS, 999.0);
        Rprogress_bar_set_value(bar, window.remaining_percent.min(100) as f32 / 100.0);
        Rwidget_set_accessible_name(
            bar,
            string(&format!(
                "{}: {}% remaining",
                window.label, window.remaining_percent
            ))
            .as_ptr(),
        );
    }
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
    let used = format!("{}% used", window.percent);
    let detail = [used.as_str(), resets.as_str(), pace, &passed]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    if !detail.is_empty() {
        note(parent, &detail, if urgent { text_class } else { "muted" });
    }
}

pub(super) fn account_balance(card: Rid, balance: &ProviderBalanceView, actions: &Actions) {
    let line = row(card, 8.0);
    super::usage::provider_dot(line, &balance.service_id);
    word(line, &format!("{} Balance", balance.provider), 13.5, "row-title");
    fill(line, unsafe { Rwidget_create(R_WIDGET_SPACER) });
    let again = chip(
        line,
        if balance.refreshing {
            "Refreshing…"
        } else {
            "Refresh"
        },
        actions,
        Action::core(Event::RefreshServiceBalance {
            id: balance.service_id.clone(),
        }),
    );
    enabled(again, !balance.refreshing);
    for (index, amount) in balance.amounts.iter().enumerate() {
        let hero = row(card, 6.0);
        add(hero, label(&format_amount(amount), 20.0, true));
        word(hero, "remaining", 12.0, "muted");
        if index > 0 {
            let parts = [
                (!amount.granted.is_empty())
                    .then(|| format!("{} granted", format_part(&amount.granted, &amount.currency))),
                (!amount.topped_up.is_empty())
                    .then(|| format!("{} topped up", format_part(&amount.topped_up, &amount.currency))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
            if !parts.is_empty() {
                note(card, &parts.join(", "), "muted");
            }
        }
    }
    if balance.observed && balance.amounts.is_empty() {
        note(card, "No balance reported.", "muted");
    } else if !balance.observed && balance.issue.is_empty() {
        note(
            card,
            if balance.refreshing {
                "Checking balance…"
            } else {
                "Not checked yet."
            },
            "muted",
        );
    }
    if balance.observed && !balance.usable {
        note(
            card,
            &format!(
                "{} says this account cannot currently make requests.",
                balance.provider
            ),
            "usage-high-text",
        );
    }
    if !balance.issue.is_empty() {
        note(card, &balance.issue, "usage-warn-text");
    }
    let mut footer = Vec::new();
    if !balance.checked.is_empty() {
        footer.push(ago(&balance.checked, "Checked"));
    }
    if let Some(first) = balance.amounts.first() {
        let parts = [
            (!first.granted.is_empty())
                .then(|| format!("{} granted", format_part(&first.granted, &first.currency))),
            (!first.topped_up.is_empty())
                .then(|| format!("{} topped up", format_part(&first.topped_up, &first.currency))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if !parts.is_empty() {
            footer.push(parts.join(", "));
        }
    }
    if !footer.is_empty() {
        note(card, &footer.join(" · "), "muted");
    }
}
