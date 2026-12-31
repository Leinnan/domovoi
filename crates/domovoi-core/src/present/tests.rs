use super::*;

#[test]
fn panel_view_carries_session_tab_availability() {
    let view = view(&Model::default());
    assert_eq!(view.panel.git_tab, crate::client::TabAvailability::Absent);
    assert_eq!(
        view.panel.pull_request_tab,
        crate::client::TabAvailability::Absent
    );

    let mut model = Model::default();
    model.palette = Some(Default::default());
    assert!(
        palette_items(&model)
            .iter()
            .all(|item| item.id != "action:git")
    );
}

#[test]
fn system_notices_keep_their_words_and_name_their_author() {
    let message = "**Warning:** We're changing auto mode to no longer charge for classifier requests. This session uses api.deepseek.com. https://code.claude.com/docs/en/auto-mode-classifier-billing";
    let mut row = ItemView::default();
    system_notice_row(&mut row, message, Some("Claude Code"), true);
    assert_eq!(row.kind, "notice");
    assert_eq!(row.title.as_ref(), "Warning from Claude Code");
    assert_eq!(
        row.text,
        "We're changing auto mode to no longer charge for classifier requests. This session uses api.deepseek.com. https://code.claude.com/docs/en/auto-mode-classifier-billing"
    );
    let notice = row.notice.as_deref().unwrap();
    assert_eq!(notice.source, "Claude Code");
    assert_eq!(notice.tone, "warning");
    assert!(!row.blocks.is_empty());
    assert!(
        row.blocks
            .iter()
            .flat_map(|block| &block.runs)
            .any(|run| run.link.as_deref()
                == Some("https://code.claude.com/docs/en/auto-mode-classifier-billing"))
    );

    let unlabelled = "The provider is working in a restricted mode.";
    let mut row = ItemView::default();
    system_notice_row(&mut row, unlabelled, Some("Claude Code"), true);
    assert_eq!(row.title.as_ref(), "Notice from Claude Code");
    assert_eq!(row.text, unlabelled);
    assert_eq!(row.notice.as_deref().unwrap().tone, "info");

    let mut row = ItemView::default();
    system_notice_row(&mut row, "Earlier messages were not imported.", None, true);
    assert_eq!(row.title.as_ref(), "Notice");
    assert_eq!(row.text, "Earlier messages were not imported.");
}

#[test]
fn long_notices_show_their_first_paragraph_until_expanded() {
    let message = format!("{}\n\n{}", "a".repeat(700), "b".repeat(400));
    let mut preview = ItemView::default();
    system_notice_row(&mut preview, &message, None, false);
    assert!(preview.truncated);
    assert_eq!(preview.blocks.len(), 1);
    assert!(!preview.text.is_empty());

    let mut full = ItemView::default();
    system_notice_row(&mut full, &message, None, true);
    assert!(!full.truncated);
    assert_eq!(full.blocks.len(), 2);
}

#[test]
fn project_identity_matches_web() {
    assert_eq!(project_identity("my cool app"), ("MA".into(), "green"));
    assert_eq!(project_identity("api-v2"), ("AV".into(), "rose"));
    assert_eq!(project_identity("api2"), ("A2".into(), "sky"));
    assert_eq!(project_identity("Project"), ("PT".into(), "fuchsia"));
    assert_eq!(project_identity(""), ("PR".into(), "fuchsia"));
    assert_eq!(monogram("🚀"), "PR");
    assert_eq!(monogram("東京 工具"), "東工");
    assert_eq!(monogram("  ＡＰＩ２  "), "A2");
    assert_eq!(monogram("ß"), "SS");
    assert_eq!(monogram("\u{05b0}"), "PR");
}

#[test]
fn labels() {
    assert_eq!(monogram("my cool app"), "MA");
    assert_eq!(bytes_label(1536.0), "1.5 KB");
    assert_eq!(count_label(1234567), "1,234,567");
    let sched = |v: serde_json::Value| schedule_label(&serde_json::from_value(v).unwrap());
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 60_000 })),
        "Every minute"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 300_000 })),
        "Every 5 minutes"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 3_600_000 })),
        "Every hour"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 7_200_000 })),
        "Every 2 hours"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 86_400_000 })),
        "Every day"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "interval", "everyMs": 604_800_000 })),
        "Every week"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "fixed_time", "timeOfDay": "09:00" })),
        "Daily at 09:00"
    );
    assert_eq!(
        sched(
            serde_json::json!({ "type": "fixed_time", "timeOfDay": "09:00", "weekdays": [1, 2, 3, 4, 5] })
        ),
        "Weekdays at 09:00"
    );
    assert_eq!(
        sched(
            serde_json::json!({ "type": "fixed_time", "timeOfDay": "10:30", "weekdays": [0, 6] })
        ),
        "Weekends at 10:30"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "once", "runAt": "2026-11-28T09:00:00+01:00" })),
        "Once · 2026-11-28 09:00"
    );
    assert_eq!(
        sched(serde_json::json!({ "type": "webhook" })),
        "On webhook"
    );
}

#[test]
fn model_search_ranks_the_name_first() {
    let score = |q: &str, name: &str, slug: &str| model_match_score(q, name, slug, "OpenCode");
    assert_eq!(score("", "Anything", "x"), Some(0));
    assert_eq!(score("gpt 5", "GPT 5", "openai/gpt-5"), Some(0), "exact");
    assert!(
        score("son", "Sonnet 4.5", "s") < score("son", "Claude Sonnet 4.5", "s"),
        "the name's start before a word's start"
    );
    assert!(
        score("sonnet", "Claude Sonnet", "s") < score("onnet", "Claude Sonnet", "s"),
        "a word's start before inside a word"
    );
    assert!(
        score("4.5 sonnet", "Claude Sonnet 4.5", "s").is_some(),
        "words in any order"
    );
    assert!(
        score(
            "openrouter sonnet",
            "Claude Sonnet",
            "openrouter/claude-sonnet"
        )
        .is_some(),
        "the slug counts"
    );
    assert!(
        score("opencode haiku", "Haiku", "anthropic/haiku").is_some(),
        "the provider counts"
    );
    assert!(
        score("sonnet", "Claude Sonnet", "s")
            < score("openrouter", "Claude Sonnet", "openrouter/claude-sonnet"),
        "a name match before a slug match"
    );
    assert_eq!(
        score("gpt opus", "GPT 5", "openai/gpt-5"),
        None,
        "every word has to match"
    );
    assert_eq!(
        score("SONNET", "claude sonnet", "s"),
        Some(2),
        "case doesn't matter"
    );
}

#[test]
fn limits_for_model_filters_antigravity_pools() {
    let provider: domovoi_model::typed::ServerProvider = serde_json::from_value(
            serde_json::json!({
                "instanceId": "antigravity",
                "driver": "antigravity",
                "displayName": "Antigravity",
                "enabled": true,
                "installed": true,
                "status": "ready",
                "auth": { "status": "authenticated" },
                "checkedAt": "2026-12-01T00:00:00.000Z",
                "models": [
                    { "slug": "gemini-3.8-flash-high", "name": "Gemini Flash", "aliases": ["antigravity-default"], "isCustom": false, "isDefault": true },
                    { "slug": "claude-sonnet-4-6", "name": "Claude Sonnet", "isCustom": false, "isDefault": false }
                ],
                "slashCommands": [],
                "skills": []
            }),
        )
        .unwrap();
    let limits: domovoi_model::typed::ServerProviderUsageLimits = serde_json::from_value(
            serde_json::json!({
                "checkedAt": "2026-12-01T00:00:00.000Z",
                "windows": [
                    { "id": "gemini-5h", "kind": "session", "label": "Gemini · 5-hour", "usedPercent": 20 },
                    { "id": "3p-5h", "kind": "session", "label": "Claude & GPT · 5-hour", "usedPercent": 80 }
                ]
            }),
        )
        .unwrap();
    let gem: Vec<_> = limits_for_model(&provider, &limits, "gemini-3.8-flash-high")
        .windows
        .into_iter()
        .map(|w| w.id.clone())
        .collect();
    assert_eq!(gem, vec!["gemini-5h"]);
    let alias: Vec<_> = limits_for_model(&provider, &limits, "antigravity-default")
        .windows
        .into_iter()
        .map(|w| w.id.clone())
        .collect();
    assert_eq!(alias, vec!["gemini-5h"]);
    let claude: Vec<_> = limits_for_model(&provider, &limits, "claude-sonnet-4-6")
        .windows
        .into_iter()
        .map(|w| w.id.clone())
        .collect();
    assert_eq!(claude, vec!["3p-5h"]);
}
