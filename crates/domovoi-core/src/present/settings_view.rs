//! The settings pages.

use super::*;

pub(super) fn field_bool(model: &Model, key: &str, label: &str, help: &str) -> SettingFieldView {
    SettingFieldView {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        kind: "bool".into(),
        bool_value: settings::switch(model, key),
        ..Default::default()
    }
}

pub(super) fn field_text(model: &Model, key: &str, label: &str, help: &str) -> SettingFieldView {
    SettingFieldView {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        kind: "text".into(),
        text_value: settings::text(model, key),
        ..Default::default()
    }
}

pub(super) fn field_choice(
    model: &Model,
    key: &str,
    label: &str,
    help: &str,
    choices: &[(&str, &str)],
) -> SettingFieldView {
    SettingFieldView {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        kind: "choice".into(),
        text_value: settings::choice(model, key),
        choices: choices
            .iter()
            .map(|(v, l)| ChoiceView {
                value: (*v).into(),
                label: (*l).into(),
            })
            .collect(),
        ..Default::default()
    }
}

/// The Claude account that takes background work its own account may not pay for.
pub(super) fn background_account(model: &Model) -> SettingFieldView {
    let accounts: Vec<(&str, String)> = model
        .providers
        .iter()
        .filter(|p| p.driver.as_str() == "claudeAgent")
        .map(|p| (p.instance_id.as_str(), provider_name(p)))
        .collect();
    let mut choices = vec![("", "None")];
    choices.extend(accounts.iter().map(|(id, name)| (*id, name.as_str())));
    field_choice(
        model,
        "claudeBackgroundInstance",
        "Claude account for background work",
        "Scheduled tasks, webhooks, watchers and bots run on this account when their own is a Claude plan that may not pay for them. It has to be billed by use (an API key or a Console account), such as one your plan's monthly API credits are linked to.",
        &choices,
    )
}

/// Whether a Claude instance is signed in with a claude.ai plan the server
/// does not let pay: named by its account, and not authenticated.
pub(super) fn held_back_plan(p: &domovoi_model::typed::ServerProvider) -> bool {
    p.enabled
        && p.driver.as_str() == "claudeAgent"
        && p.auth.status == domovoi_model::typed::ServerProviderAuthStatus::Unauthenticated
        && p.auth.r#type.as_deref() == Some("claude.ai")
}

pub(super) fn untrusted_folder(
    path: &str,
    held: &domovoi_model::typed::VcsUntrustedFolder,
) -> UntrustedFolderView {
    UntrustedFolderView {
        folder_path: path.to_owned(),
        title: format!("Pull request #{} is from another repository", held.pull_request),
        detail: "Claude works here without the hooks, skills, MCP servers and CLAUDE.md that came with it. Read them before you trust this folder.".into(),
        confirmation: "Hooks and MCP servers in this folder can run programs on your machine without asking. Trust it only if you know who wrote them.".into(),
        url: held.url.clone(),
    }
}

/// The question who a claude.ai plan may pay for, until it is answered.
pub(super) fn subscription_choice(model: &Model) -> Option<SubscriptionChoiceView> {
    let settings = model.settings.as_ref()?;
    if settings.claude_subscription_use.is_some() {
        return None;
    }
    let choice = |value: &str, label: &str| ChoiceView {
        value: value.into(),
        label: label.into(),
    };
    Some(SubscriptionChoiceView {
        key: "claudeSubscriptionUse".into(),
        title: "May Domovoi use your Claude plan?".into(),
        detail: "Claude Code is signed in with a claude.ai plan. Domovoi would run Claude Code with it and share its usage limits. Anthropic's terms ask for an API key in some cases, so check that your use is covered. You can change this in Settings.".into(),
        url: "https://code.claude.com/docs/en/legal-and-compliance".into(),
        choices: vec![
            choice("attended", "Only turns I send"),
            choice("always", "Background work too"),
            choice("never", "Never"),
        ],
    })
}

pub(super) fn setting_groups(model: &Model) -> Vec<SettingGroupView> {
    if model.settings.is_none() {
        return vec![];
    }
    let mut groups = vec![
        SettingGroupView {
            title: "New threads".into(),
            fields: vec![
                field_choice(
                    model,
                    "defaultRuntimeMode",
                    "Permissions",
                    "Default permissions for new threads.",
                    &[
                        ("approval-required", "Ask for approval"),
                        ("auto-accept-edits", "Auto-accept edits"),
                        ("full-access", "Full access"),
                    ],
                ),
                // `responseStreamingMode` is left out: neither the server nor these
                // apps act on it yet, and a switch that does nothing misleads.
                field_bool(
                    model,
                    "newWorktreesStartFromOrigin",
                    "Worktrees start from origin",
                    "New worktrees branch from the remote's latest commit.",
                ),
                field_bool(
                    model,
                    "fastWorktreeCheckout",
                    "Fast worktree checkout",
                    "Reuse checked-out files when creating worktrees.",
                ),
                field_text(
                    model,
                    "worktreesDirectory",
                    "Worktrees folder",
                    "Where new worktrees are created. Empty uses the server's default.",
                ),
                field_choice(
                    model,
                    "branchNamingMode",
                    "Branch names",
                    "How branches for new worktrees are named.",
                    &[
                        ("static", "Prefix and id"),
                        ("semantic", "From the request"),
                        ("custom", "Custom instructions"),
                    ],
                ),
                field_text(
                    model,
                    "branchNamePrefix",
                    "Branch prefix",
                    "Prefix for generated branch names.",
                ),
            ],
        },
        SettingGroupView {
            title: "Threads".into(),
            fields: vec![
                field_bool(
                    model,
                    "autoResumeLimitedThreads",
                    "Resume after usage limits",
                    "A thread stopped by a usage limit continues on its own when the limit resets.",
                ),
                field_bool(
                    model,
                    "snoozeLimitedThreads",
                    "Snooze threads stopped by limits",
                    "Hide a limited thread until its limit resets.",
                ),
                field_bool(
                    model,
                    "linkedEnvironmentsEnabled",
                    "Linked environments",
                    "Let this server move threads to or from another Domovoi server.",
                ),
                field_text(
                    model,
                    "threadTitleInstructions",
                    "Title instructions",
                    "How the server should name new threads. Empty uses its default.",
                ),
            ],
        },
        SettingGroupView {
            title: "Auto-settle".into(),
            fields: vec![
                field_text(
                    model,
                    "sidebarAutoSettleAfterDays",
                    "Settle after days",
                    "Threads with no activity move to Settled after this many days.",
                ),
                field_bool(
                    model,
                    "sidebarAutoSettleOnMerge",
                    "Settle when the pull request merges",
                    "Automatically settle a thread once its pull request merges.",
                ),
                field_bool(
                    model,
                    "sidebarAutoSettleKeepPullRequests",
                    "Keep threads with open pull requests",
                    "Do not auto-settle threads that still have an open pull request.",
                ),
            ],
        },
        SettingGroupView {
            title: "Projects".into(),
            fields: vec![
                field_text(
                    model,
                    "addProjectBaseDirectory",
                    "Add project starts in",
                    "The folder the Add Project dialog opens.",
                ),
                field_bool(
                    model,
                    "defaultAutoPull",
                    "Pull automatically",
                    "Keep the default branch current when the checkout is clean.",
                ),
                field_bool(
                    model,
                    "ghqCloneLayout",
                    "Clone into host folders",
                    "Clones go to github.com/owner/repo under the folder above.",
                ),
            ],
        },
        SettingGroupView {
            title: "Agents".into(),
            fields: vec![
                field_bool(
                    model,
                    "keepAwakeWhileAgentsWork",
                    "Keep the machine awake while agents work",
                    "",
                ),
                field_bool(
                    model,
                    "enableAgentBrowserAccess",
                    "Agents can use the browser",
                    "",
                ),
                field_bool(
                    model,
                    "enableProviderUpdateChecks",
                    "Check for provider updates",
                    "",
                ),
                field_bool(
                    model,
                    "continueThreadsAfterServerUpdate",
                    "Continue threads after a server update",
                    "",
                ),
                field_choice(
                    model,
                    "claudeSubscriptionUse",
                    "Claude subscription use",
                    "Whether a claude.ai subscription (Pro, Max, Team) may pay for Claude's work. An API key, a Console account and an Enterprise plan always may. Until you choose, a subscription is not used and you are asked.",
                    &[
                        ("never", "Never"),
                        ("attended", "Only turns I send"),
                        ("always", "Scheduled and background work too"),
                    ],
                ),
                background_account(model),
                field_text(
                    model,
                    "claudePlanReservePercent",
                    "Background share of a Claude plan (%)",
                    "Background work that may use your Claude plan stops when this much of a weekly limit is used (70 unless set), so the rest is yours.",
                ),
                field_choice(
                    model,
                    "codexSubscriptionUse",
                    "Codex subscription use",
                    "Whether a ChatGPT plan may pay for Codex's work. An API key always may. Only turns I send unless set: scheduled and background work then needs an API key.",
                    &[
                        ("never", "Never"),
                        ("attended", "Only turns I send"),
                        ("always", "Scheduled and background work too"),
                    ],
                ),
            ],
        },
        SettingGroupView {
            title: "Source control".into(),
            fields: vec![
                field_bool(
                    model,
                    "removeAgentCreditsOnMerge",
                    "Remove agent credits when merging",
                    "Strip co-author lines added by agents from merge commits.",
                ),
                field_bool(
                    model,
                    "reviewGuidesEnabled",
                    "Review guides",
                    "Generate a guide for reviewing pull requests.",
                ),
                field_bool(
                    model,
                    "aiReviewEnabled",
                    "AI code reviews",
                    "Run evidence-checked AI code reviews on pull requests in a read-only snapshot.",
                ),
                field_choice(
                    model,
                    "aiReviewDepthMode",
                    "AI review depth",
                    "auto splits large PRs by import graph; economic uses a single pass; deep always chunks.",
                    &[("auto", "Auto"), ("economic", "Economic"), ("deep", "Deep")],
                ),
                field_bool(
                    model,
                    "aiReviewLensEnabled",
                    "Second-pass Lens review",
                    "Run a focused adversarial second pass over primary findings.",
                ),
                field_bool(
                    model,
                    "prWatcherEnabled",
                    "Background PR watcher",
                    "Poll watched pull requests and wake threads when checks settle or PRs merge.",
                ),
                field_bool(
                    model,
                    "prWatchWakeOnFailedChecks",
                    "Agents fix failed checks",
                    "When checks fail on a pull request made from a thread, wake its agent to fix them. On unless turned off.",
                ),
                field_text(
                    model,
                    "prWatchMaxFixAttempts",
                    "Fix attempts in a row",
                    "How many times in a row an agent is woken for one pull request's failed checks (3 unless set; 0 is no limit). Writing in the thread starts the count again.",
                ),
                field_bool(
                    model,
                    "failoverLimitedThreads",
                    "Fail over rate-limited threads",
                    "Hand off interactive threads to a healthy fallback provider instance when a usage limit hits.",
                ),
            ],
        },
    ];
    if let Some(group) = groups.iter_mut().find(|g| g.title == "Source control") {
        group
            .fields
            .splice(0..0, crate::commit_draft::setting_fields(model));
    }
    if model.panel.terminal_details_available {
        groups.push(SettingGroupView {
            title: "Terminal".into(),
            fields: vec![field_bool(model, "saveTerminalScreens", "Save the last terminal screen",
                "Stores the last visible screen on the server, where it can be viewed after a restart.")],
        });
    }
    if crate::prompt_suggestions::supported(model) {
        groups.push(SettingGroupView {
            title: "Labs".into(),
            fields: vec![field_bool(
                model,
                "promptSuggestionsEnabled",
                "Prompt suggestions",
                "After Claude Code or Codex replies, ask the same model for the message you are likely to send next and offer it in the composer. Each suggestion is one more request to the provider, which may charge for it.",
            )],
        });
    }
    groups
}

pub fn pr_key(e: &PullRequestListEntry) -> String {
    format!("{}#{}#{}", e.project_id, e.repository, e.number)
}

pub(super) fn settings(model: &Model) -> SettingsView {
    let pages = &model.pages;
    let access = pages.access.as_ref();
    let mut access_rows: Vec<AccessEntryView> = access
        .into_iter()
        .flat_map(|access| &access.client_sessions)
        .map(|c| AccessEntryView {
            id: c.session_id.clone(),
            kind: "session".into(),
            label: c
                .client
                .label
                .clone()
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| {
                    if c.method == ServerAuthSessionMethod::BrowserSessionCookie {
                        "Browser".into()
                    } else {
                        c.subject.clone()
                    }
                }),
            detail: {
                let os = c
                    .client
                    .os
                    .as_deref()
                    .filter(|os| !os.is_empty())
                    .map(|o| format!("{o} · "))
                    .unwrap_or_default();
                format!(
                    "{os}Signed in {}",
                    age_label(model.shown_ms, c.issued_at.as_str())
                )
            },
            current: c.current,
            device_type: Some(c.client.device_type.as_str())
                .filter(|kind| !kind.is_empty())
                .unwrap_or(AuthClientDeviceType::Unknown.as_str())
                .to_owned(),
            connected: c.connected,
        })
        .collect();
    access_rows.extend(
        access
            .into_iter()
            .flat_map(|access| &access.pairing_links)
            .map(|l| AccessEntryView {
                id: l.id.clone(),
                kind: "pairing".into(),
                label: l
                    .label
                    .clone()
                    .filter(|label| !label.is_empty())
                    .unwrap_or_else(|| "Pairing code".into()),
                detail: format!("Expires {}", l.expires_at),
                current: false,
                device_type: String::new(),
                connected: false,
            }),
    );
    let remote = pages.remote.as_ref();
    let link = pages.remote_link.as_ref();
    let remote_view = RemoteAccessView {
        available: remote.is_some(),
        enabled: remote.is_some_and(|remote| remote.enabled),
        running: remote.is_some_and(|remote| remote.running),
        endpoint_id: remote
            .map(|remote| remote.endpoint_id.clone())
            .unwrap_or_default(),
        home_relay: remote
            .and_then(|remote| remote.home_relay.clone())
            .unwrap_or_default(),
        relays: remote
            .map(|remote| remote.relays.clone())
            .unwrap_or_default(),
        link: link.map(|link| link.link.clone()).unwrap_or_default(),
        code: link.map(|link| link.code.clone()).unwrap_or_default(),
        link_expires_at: link
            .map(|link| link.expires_at.as_str().to_owned())
            .unwrap_or_default(),
        busy: pages.remote_busy,
        error: pages
            .remote_error
            .clone()
            .or_else(|| remote.and_then(|remote| remote.error.clone())),
        state: remote
            .map(|remote| remote.state.as_str().to_owned())
            .unwrap_or_default(),
        push_configured: remote.is_some_and(|remote| remote.push.configured)
            || model.push_configured == Some(true),
    };
    SettingsView {
        notifications: crate::notification_prefs::view(model),
        linear_settings: crate::issues::linear_settings(model),
        services: crate::services::view(model),
        tools: crate::agent_tools::view(model),
        models: crate::model_prefs::view(model),

        groups: setting_groups(model),
        providers: model
            .providers
            .iter()
            .map(|p| ProviderView {
                instance_id: p.instance_id.as_str().to_owned(),
                name: p.display_name.clone().unwrap_or_default(),
                driver: p.driver.as_str().to_owned(),
                status: p.status.as_str().to_owned(),
                version: p.version.clone().unwrap_or_default(),
                auth: p
                    .auth
                    .label
                    .as_deref()
                    .unwrap_or(p.auth.status.as_str())
                    .to_owned(),
                message: p.message.clone().unwrap_or_default(),
                model_count: p
                    .models
                    .iter()
                    .filter(|m| m.model_service.is_none())
                    .count() as u32,
                enabled: p.enabled,
                limits: limits_label(model.shown_ms, p.usage_limits.as_ref()),
                can_authenticate: p.setup.as_ref().is_some_and(|s| s.can_authenticate),
                can_install: p.setup.as_ref().is_some_and(|s| s.can_install),
                signed_in: p.auth.status
                    == domovoi_model::typed::ServerProviderAuthStatus::Authenticated,
                sign_in_methods: p
                    .setup
                    .iter()
                    .filter_map(|s| s.sign_in_methods.as_ref())
                    .flatten()
                    .map(|m| ChoiceView {
                        value: m.id.clone(),
                        label: m.label.clone(),
                    })
                    .collect(),
                sign_out: p
                    .setup
                    .as_ref()
                    .and_then(|s| s.sign_out.clone())
                    .unwrap_or_default(),
                sign_in: sign_in_view(pages.provider_auth.get(p.instance_id.as_str())),
                install: install_view(pages.provider_install.get(p.instance_id.as_str())),
                config: provider_config_view(model, p),
                can_switch: p.availability
                    != Some(domovoi_model::typed::ServerProviderAvailability::Unavailable),
                has_session_import: matches!(
                    p.instance_id.as_str(),
                    "claudeAgent" | "codex" | "pi"
                ) || p.driver.as_str() == "claudeAgent"
                    || (p.instance_id.as_str() == "opencode" && crate::opencode::supported(model)),
                imports_sessions: p.enabled
                    && model
                        .settings
                        .as_ref()
                        .and_then(|s| s.provider_instances.as_ref())
                        .and_then(|i| i.get(&p.instance_id))
                        .and_then(|c| c.import_sessions)
                        .unwrap_or(true),
                imported: pages
                    .provider_imported
                    .get(p.instance_id.as_str())
                    .map(|i| ImportedSessionsView {
                        busy: i.busy,
                        counted: i.counted.is_some(),
                        removable: i.counted.map_or(0, |(removable, _)| narrow(removable)),
                        continued: i.counted.map_or(0, |(_, continued)| narrow(continued)),
                        notice: i.notice.clone(),
                    })
                    .unwrap_or_default(),
                subscription_choice: held_back_plan(p)
                    .then(|| subscription_choice(model))
                    .flatten(),
            })
            .collect(),
        can_add_antigravity: model
            .providers
            .iter()
            .any(|p| p.driver.as_str() == "antigravity"),
        can_add_claude: model
            .providers
            .iter()
            .any(|p| p.instance_id.as_str() == "claudeAgent" && p.enabled),
        keybindings: model.keybindings.iter().map(keybinding_view).collect(),
        scheduled_tasks: pages
            .scheduled
            .iter()
            .map(|t| {
                let last_run_age = t
                    .last_run_at
                    .as_ref()
                    .map(|at| age_label(model.shown_ms, at.as_str()))
                    .unwrap_or_default();
                let thread_mode = t.thread_mode.as_ref().map_or_else(
                    || {
                        if t.thread_id.is_some() {
                            "continue".into()
                        } else {
                            "new_thread".into()
                        }
                    },
                    |m| m.as_str().to_owned(),
                );
                let bound_shell = (thread_mode != "new_thread")
                    .then(|| {
                        t.thread_id
                            .as_ref()
                            .and_then(|id| model.thread_shell(id.as_str()))
                    })
                    .flatten();
                let model_label = if let Some(shell) = bound_shell {
                    resolve_model_label(
                        model,
                        shell.model_selection.instance_id.as_str(),
                        shell.model_selection.model.as_str(),
                        "The thread's model",
                    )
                } else {
                    resolve_model_label(
                        model,
                        t.model_selection.instance_id.as_str(),
                        t.model_selection.model.as_str(),
                        "Composer default",
                    )
                };
                ScheduledTaskView {
                    id: t.id.as_str().to_owned(),
                    name: t.title.clone(),
                    prompt: t.prompt.clone(),
                    schedule: schedule_label(&t.schedule),
                    enabled: t.enabled,
                    bot_id: t.bot_id.clone().unwrap_or_default(),
                    precheck_command: t.precheck_command.clone().unwrap_or_default(),
                    results_to: t
                        .results_to
                        .as_ref()
                        .map(|r| r.as_str().to_owned())
                        .unwrap_or_default(),
                    next_run: next_run_label(
                        model.shown_ms,
                        t.enabled,
                        &t.schedule,
                        t.next_run_at.as_ref(),
                    ),
                    next_run_at: t
                        .next_run_at
                        .as_ref()
                        .map(|n| n.as_str().to_owned())
                        .unwrap_or_default(),
                    last_run: last_run_label(&t.last_run_status, &last_run_age),
                    last_run_status: t.last_run_status.as_str().to_owned(),
                    last_run_age,
                    run_count: narrow(t.run_count),
                    project_title: model
                        .project(t.project_id.as_str())
                        .map(|p| p.title.clone())
                        .unwrap_or_default(),
                    project_id: t.project_id.as_str().to_owned(),
                    schedule_kind: match &t.schedule {
                        ScheduledTaskSchedule::Interval(_) => "interval",
                        ScheduledTaskSchedule::FixedTime(_) => "fixed_time",
                        ScheduledTaskSchedule::Once(_) => "once",
                        ScheduledTaskSchedule::Webhook(_) => "webhook",
                        ScheduledTaskSchedule::Cron(_) => "cron",
                        ScheduledTaskSchedule::Event(_) => "event",
                        ScheduledTaskSchedule::Other(_) => "",
                    }
                    .to_owned(),
                    interval_minutes: match &t.schedule {
                        ScheduledTaskSchedule::Interval(i) => {
                            u32::try_from(i.every_ms / 60_000).unwrap_or(u32::MAX)
                        }
                        _ => 60,
                    },
                    time_of_day: match &t.schedule {
                        ScheduledTaskSchedule::FixedTime(f) => f.time_of_day.clone(),
                        _ => String::new(),
                    },
                    weekdays: match &t.schedule {
                        ScheduledTaskSchedule::FixedTime(f) => f
                            .weekdays
                            .iter()
                            .flatten()
                            .filter_map(|d| u8::try_from(*d).ok())
                            .collect(),
                        _ => vec![],
                    },
                    run_at: match &t.schedule {
                        ScheduledTaskSchedule::Once(o) => o.run_at.as_str().to_owned(),
                        _ => String::new(),
                    },
                    cron_expression: match &t.schedule {
                        ScheduledTaskSchedule::Cron(c) => c.expression.clone(),
                        _ => String::new(),
                    },
                    time_zone: match &t.schedule {
                        ScheduledTaskSchedule::FixedTime(f) => f.time_zone.clone(),
                        ScheduledTaskSchedule::Cron(c) => c.time_zone.clone(),
                        _ => None,
                    }
                    .unwrap_or_default(),
                    thread_mode,
                    thread_id: t
                        .thread_id
                        .as_ref()
                        .map(|id| id.as_str().to_owned())
                        .unwrap_or_default(),
                    thread_title: t
                        .thread_id
                        .as_ref()
                        .and_then(|id| model.thread_shell(id.as_str()))
                        .map(|shell| shell.title.clone())
                        .unwrap_or_default(),
                    run_state: task_run_state(pages, t.id.as_str()),
                    last_thread_id: pages
                        .scheduled_latest_runs
                        .iter()
                        .find(|r| r.task_id == t.id.as_str())
                        .and_then(|r| r.thread_id.clone())
                        .unwrap_or_default(),
                    workspace: if matches!(
                        t.workspace_strategy,
                        domovoi_model::typed::WorkspaceStrategy::Worktree { .. }
                    ) {
                        "worktree".into()
                    } else {
                        "root".into()
                    },
                    base_branch: match &t.workspace_strategy {
                        domovoi_model::typed::WorkspaceStrategy::Worktree { base_ref, .. } => {
                            base_ref.clone()
                        }
                        _ => String::new(),
                    },
                    model_instance: t.model_selection.instance_id.as_str().to_owned(),
                    model: t.model_selection.model.clone(),
                    model_label,
                    runtime_mode: t.runtime_mode.as_str().to_owned(),
                    interaction_mode: t.interaction_mode.as_str().to_owned(),
                    may_use_plan: t.may_use_plan == Some(true),
                    last_error: t.last_run_error.clone().unwrap_or_default(),
                    blocked_by_policy: t.blocked_by_policy.clone().unwrap_or_default(),
                    webhook_url: t
                        .webhook
                        .as_ref()
                        .map(|w| w.url.clone().unwrap_or_else(|| w.path.clone()))
                        .unwrap_or_default(),
                }
            })
            .collect(),
        // Read through every thread: only once the scheduled tasks screen or editor has loaded.
        scheduled_thread_choices: if pages.scheduled_choices_loaded {
            scheduled_thread_choices(model)
        } else {
            vec![]
        },
        scheduled_time_zone: pages.scheduled_time_zone.clone(),
        scheduled_runs_task: pages
            .scheduled_runs
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_default(),
        scheduled_runs: pages
            .scheduled_runs
            .iter()
            .flat_map(|(_, runs)| runs)
            .map(|r| scheduled_run_view(model, r))
            .collect(),
        webhook_deliveries_task: pages
            .webhook_deliveries
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_default(),
        webhook_delivery_id: pages
            .webhook_delivery
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_default(),
        webhook_delivery_text: pages
            .webhook_delivery
            .as_ref()
            .map(|(_, text)| text.clone())
            .unwrap_or_default(),
        webhook_deliveries: pages
            .webhook_deliveries
            .iter()
            .flat_map(|(_, list)| list.iter())
            .map(|d| WebhookDeliveryView {
                id: d.id.clone(),
                received: age_label(model.shown_ms, &d.received_at),
                method: d.method.clone(),
                outcome: d.outcome.replace('_', " "),
                detail: d.error.clone().unwrap_or_else(|| {
                    if d.missing_fields.is_empty() {
                        String::new()
                    } else {
                        format!("Missing: {}", d.missing_fields.join(", "))
                    }
                }),
            })
            .collect(),
        archived: crate::sidebar::thread_rows(model, &model.archived),
        storage: StorageView {
            database_size: pages
                .database
                .as_ref()
                .and_then(|db| db.database_bytes.as_f64())
                .map(bytes_label)
                .unwrap_or_default(),
            reclaimable: pages
                .database
                .as_ref()
                .and_then(|db| db.reclaimable_bytes.as_f64())
                .map(bytes_label)
                .unwrap_or_default(),
            last_cleanup: match &pages.cleanup {
                Some(cleanup) => format!(
                    "{} removed, {} kept, {} freed, {}",
                    cleanup.counts.removed,
                    cleanup.counts.kept,
                    bytes_label(
                        cleanup
                            .bytes_freed
                            .as_ref()
                            .and_then(serde_json::Number::as_f64)
                            .unwrap_or(0.0)
                    ),
                    age_label(model.shown_ms, cleanup.finished_at.as_str())
                ),
                None => "Not run yet".into(),
            },
            busy: pages.storage_busy,
        },
        diagnostics: DiagnosticsView {
            cpu: pages
                .host
                .as_ref()
                .and_then(|host| Some((host.cpu_utilization.as_ref()?.as_f64()?, host.cpu_count)))
                .map(|(c, cores)| format!("{:.0}% of {cores} cores", c * 100.0))
                .unwrap_or_default(),
            memory: match &pages.host {
                Some(host) => format!(
                    "{} free of {}",
                    bytes_label(host.available_memory_bytes as f64),
                    bytes_label(host.total_memory_bytes as f64)
                ),
                None => String::new(),
            },
            processes: pages
                .diagnostics
                .iter()
                .flat_map(|diagnostics| &diagnostics.processes)
                .map(|p| ProcessView {
                    pid: narrow(p.pid),
                    command: p.command.chars().take(160).collect(),
                    cpu: format!("{:.1}%", p.cpu_percent.as_f64().unwrap_or(0.0)),
                    memory: bytes_label(p.rss_bytes as f64),
                    depth: narrow(p.depth),
                })
                .collect(),
        },
        access: access_rows,
        remote: remote_view,
        project_icon_files: crate::project_icons::files_view(model),
        projects: project_settings(model),
        tags: crate::tags::tag_settings(model),
        tag_palette: crate::tags::palette(model),
        default_thread_query: crate::tags::effective_default_query(model),
        failover_pools: pages
            .failover_status
            .as_ref()
            .map(|st| &st.pools)
            .or_else(|| {
                model
                    .settings
                    .as_ref()
                    .and_then(|s| s.failover_pools.as_ref())
            })
            .into_iter()
            .flatten()
            .map(|pool| FailoverPoolView {
                id: pool.id.clone(),
                name: pool.name.clone(),
                instance_ids: pool
                    .instance_ids
                    .iter()
                    .map(|id| id.as_str().to_owned())
                    .collect(),
                same_driver_first: pool.same_driver_first,
                allow_cross_provider: pool.allow_cross_provider,
            })
            .collect(),
        failover_instances: pages
            .failover_status
            .iter()
            .flat_map(|st| &st.instances)
            .map(|inst| FailoverInstanceView {
                instance_id: inst.instance_id.clone(),
                driver: inst.driver.clone(),
                display_name: inst.display_name.clone(),
                available: inst.available,
                limited_until: inst.limited_until.clone(),
                last_error: inst.last_error.clone(),
                active_jobs: inst.active_jobs,
            })
            .collect(),
        side_thread_open_target: model.subagents.open_target().to_owned(),
    }
}

/// A scheduled task's run as its history shows it.
pub(super) fn scheduled_run_view(
    model: &Model,
    r: &crate::model::ScheduledRun,
) -> ScheduledRunView {
    let at = r
        .started_at
        .replace('T', " ")
        .chars()
        .take(16)
        .collect::<String>();
    let ago = age_label(model.shown_ms, &r.started_at);
    let thread_id = r.thread_id.clone().unwrap_or_default();
    ScheduledRunView {
        started: if ago.is_empty() {
            at
        } else {
            format!("{ago} · {at}")
        },
        trigger: match r.trigger.as_str() {
            "manual" => "Run now",
            "webhook" => "Webhook",
            "event" => "Event",
            _ => "On schedule",
        }
        .into(),
        status: match r.status.as_str() {
            "queued" => "Waiting in its thread",
            "running" => "Running",
            "waiting" => "Needs you",
            "skipped" => "Skipped",
            "completed" => "Finished",
            "stopped" => "Stopped",
            "failed" => "Failed",
            _ => "Sent",
        }
        .into(),
        failed: r.status == "failed",
        error: r.error.clone().unwrap_or_default(),
        thread_title: model
            .thread_shell(&thread_id)
            .map(|t| t.title.clone())
            .unwrap_or_default(),
        thread_id,
    }
}

/// The Projects page's rows, with how many threads each has and when one last worked.
pub(crate) fn project_settings(model: &Model) -> Vec<ProjectSettingsView> {
    let pages = &model.pages;
    let hidden_projects = crate::sidebar::hidden_project_ids(model);
    let stats = crate::sidebar::project_stats(model);
    model
        .projects
        .iter()
        .map(|p| {
            let idx = pages.project_indexes.get(p.id.as_str());
            let stat = stats.get(p.id.as_str());
            ProjectSettingsView {
                linear_scope: model
                    .pages
                    .issue_trackers
                    .bindings
                    .get(p.id.as_str())
                    .filter(|binding| binding.tracker == "linear")
                    .map(|binding| binding.scope.clone()),
                id: p.id.as_str().to_owned(),
                title: p.title.clone(),
                workspace_root: p.workspace_root.clone(),
                icon: crate::project_icons::view(model, p, false),
                automatic_icon: crate::project_icons::view(model, p, true),
                thread_count: stat.map_or(0, |s| s.thread_count),
                is_scratch: p.workspace_root.ends_with("/scratch"),
                hidden: hidden_projects.contains(p.id.as_str()),
                pinned: matches!(p.pinned_at, Some(Some(_))),
                last_active: stat.map(|s| s.last_active.clone()).unwrap_or_default(),
                last_active_ms: stat.map_or(0, |s| s.last_active_ms),
                index: ProjectIndexView {
                    status: idx
                        .map(|s| s.status.clone())
                        .unwrap_or_else(|| "idle".into()),
                    commit_sha: idx.and_then(|s| s.commit_sha.clone()).unwrap_or_default(),
                    indexed_at: idx.and_then(|s| s.indexed_at.clone()).unwrap_or_default(),
                    file_count: idx.map_or(0, |s| narrow(s.file_count)),
                    package_count: idx.map_or(0, |s| narrow(s.package_count)),
                    edge_count: idx.map_or(0, |s| narrow(s.edge_count)),
                    symbol_count: idx.map_or(0, |s| narrow(s.symbol_count)),
                    convention_paths: idx.map(|s| s.convention_paths.clone()).unwrap_or_default(),
                    error: idx.and_then(|s| s.error.clone()),
                },
            }
        })
        .collect()
}

/// The threads a scheduled task can post into: every live thread (snoozed and
/// settled ones too), newest first, then the threads tasks are bound to that
/// are no longer live, so an edit still names its thread.
pub(crate) fn scheduled_thread_choices(model: &Model) -> Vec<ScheduledThreadChoiceView> {
    let labels = crate::sidebar::Labels::new(model);
    let mut live: Vec<&ThreadShell> = crate::sidebar::live_threads(model).collect();
    live.sort_by(|a, b| b.updated_at.as_str().cmp(a.updated_at.as_str()));
    let mut choices: Vec<ScheduledThreadChoiceView> = live
        .iter()
        .map(|t| {
            let age = age_label(model.shown_ms, t.updated_at.as_str());
            let status = crate::sidebar::status_label(model, t);
            ScheduledThreadChoiceView {
                id: t.id.as_str().to_owned(),
                project_id: t.project_id.as_str().to_owned(),
                title: t.title.clone(),
                detail: [status, age]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                model_label: labels.model_label(t),
                runtime_mode: t.runtime_mode.as_str().to_owned(),
            }
        })
        .collect();
    for task in &model.pages.scheduled {
        let Some(id) = task.thread_id.as_ref().map(|id| id.as_str()) else {
            continue;
        };
        if choices.iter().any(|c| c.id == id) {
            continue;
        }
        let shell = model.thread_shell(id);
        choices.push(ScheduledThreadChoiceView {
            id: id.to_owned(),
            project_id: shell.map_or_else(
                || task.project_id.as_str().to_owned(),
                |t| t.project_id.as_str().to_owned(),
            ),
            title: shell.map_or_else(|| "A thread not on this device".into(), |t| t.title.clone()),
            detail: if shell.is_some_and(|t| t.archived_at.is_some()) {
                "archived".into()
            } else {
                String::new()
            },
            model_label: shell.map(|t| labels.model_label(t)).unwrap_or_default(),
            runtime_mode: shell
                .map(|t| t.runtime_mode.as_str().to_owned())
                .unwrap_or_default(),
        });
    }
    choices
}

pub(super) fn keybinding_view(k: &ResolvedKeybindingRule) -> KeybindingView {
    let sc = &k.shortcut;
    let mut parts = vec![];
    for (held, sym) in [
        (sc.mod_key, "⌘"),
        (sc.ctrl_key, "⌃"),
        (sc.alt_key, "⌥"),
        (sc.shift_key, "⇧"),
        (sc.meta_key, "⌘"),
    ] {
        if held && !parts.contains(&sym.to_owned()) {
            parts.push(sym.to_owned());
        }
    }
    parts.push(match sc.key.as_str() {
        " " => "Space".into(),
        "enter" => "↩".into(),
        "escape" => "Esc".into(),
        k if k.len() == 1 => k.to_uppercase(),
        k => k.to_owned(),
    });
    KeybindingView {
        command: k.command.as_str().to_owned(),
        shortcut: parts.join(""),
        condition: k.when_ast.as_ref().map(when_text).unwrap_or_default(),
    }
}

pub(super) fn when_text(n: &KeybindingWhenNode) -> String {
    match n {
        KeybindingWhenNode::Identifier { name } => name.clone(),
        KeybindingWhenNode::Not { node } => format!("!{}", when_text(node)),
        KeybindingWhenNode::And { left, right } => {
            format!("{} && {}", when_text(left), when_text(right))
        }
        KeybindingWhenNode::Or { left, right } => {
            format!("({} || {})", when_text(left), when_text(right))
        }
        KeybindingWhenNode::Other(_) => String::new(),
    }
}

/// A provider's usage windows in a line; the fullest window says when it resets.
pub(super) fn limits_label(
    now_ms: i64,
    limits: Option<&domovoi_model::typed::ServerProviderUsageLimits>,
) -> String {
    let Some(limits) = limits else {
        return String::new();
    };
    let windows: Vec<_> = limits.windows.iter().collect();
    if windows.is_empty() {
        return String::new();
    }
    let used = |w: &domovoi_model::typed::ServerProviderUsageWindow| {
        w.used_percent.as_f64().unwrap_or(0.0)
    };
    let mut line = windows
        .iter()
        .map(|w| format!("{} {:.0}%", w.label, used(w)))
        .collect::<Vec<_>>()
        .join(" · ");
    if let Some(fullest) = windows
        .iter()
        .max_by(|a, b| used(a).total_cmp(&used(b)))
        .filter(|w| used(w) >= 50.0)
        && let Some(reset) = &fullest.resets_at
    {
        line.push_str(&format!(
            ", resets {}",
            crate::app::until_label(now_ms, reset.as_str())
        ));
    }
    line
}

pub(crate) fn task_run_state(pages: &crate::model::Pages, task_id: &str) -> String {
    pages
        .scheduled_latest_runs
        .iter()
        .find(|r| r.task_id == task_id)
        .map(|r| match r.status.as_str() {
            "queued" => "Waiting in its thread".to_owned(),
            "running" => "Running".to_owned(),
            "waiting" => "Needs you".to_owned(),
            _ => String::new(),
        })
        .unwrap_or_default()
}

pub(super) fn resolve_model_label(
    model: &Model,
    instance_id: &str,
    slug: &str,
    fallback: &str,
) -> String {
    if slug.is_empty() {
        return fallback.to_owned();
    }
    model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance_id)
        .and_then(|p| p.models.iter().find(|m| m.slug == slug))
        .map(|m| {
            if m.name.is_empty() {
                slug.to_owned()
            } else {
                m.name.clone()
            }
        })
        .unwrap_or_else(|| slug.to_owned())
}

pub(super) fn next_run_label(
    now_ms: i64,
    enabled: bool,
    schedule: &ScheduledTaskSchedule,
    next_run_at: Option<&Timestamp>,
) -> String {
    if !enabled || matches!(schedule, ScheduledTaskSchedule::Webhook(_)) {
        return "—".into();
    }
    let Some(next) = next_run_at else {
        return "—".into();
    };
    let rel = crate::app::until_label(now_ms, next.as_str());
    let hhmm: String = next
        .as_str()
        .split('T')
        .nth(1)
        .map(|t| t.chars().take(5).collect())
        .unwrap_or_default();
    if rel == "now" {
        return "now".into();
    }
    if !rel.is_empty() && !hhmm.is_empty() {
        return format!("{rel} · {hhmm}");
    }
    if !rel.is_empty() {
        return rel;
    }
    next.as_str().replace('T', " ").chars().take(16).collect()
}

pub(super) fn last_run_label(status: &ScheduledTaskRunStatus, age: &str) -> String {
    match status {
        ScheduledTaskRunStatus::Never => "Never run".into(),
        ScheduledTaskRunStatus::Running => "Running".into(),
        ScheduledTaskRunStatus::Succeeded => match age {
            "" => "Succeeded".into(),
            "now" => "Succeeded just now".into(),
            a => format!("Succeeded {a} ago"),
        },
        ScheduledTaskRunStatus::Failed => match age {
            "" => "Failed".into(),
            "now" => "Failed just now".into(),
            a => format!("Failed {a} ago"),
        },
        ScheduledTaskRunStatus::Other(other) => {
            if age.is_empty() {
                other.to_string()
            } else {
                format!("{other} {age}")
            }
        }
    }
}

/// Scheduled tasks connected to `tid`: first tasks bound to post into it,
/// then any `new_thread` task that created it (detected from message metadata
/// or latest runs).
pub(super) fn thread_scheduled_tasks(model: &Model, tid: &str) -> Vec<ThreadScheduledTaskView> {
    let pages = &model.pages;
    if pages.scheduled.is_empty() {
        return vec![];
    }
    let mut origin_ids: FxHashSet<&str> = FxHashSet::default();
    if let Some(thread) = model.held_thread(tid) {
        for msg in thread.messages.iter() {
            if let Some(task_id) = msg.scheduled_task_id.as_ref() {
                origin_ids.insert(task_id.as_str());
            }
        }
    }
    for run in &pages.scheduled_latest_runs {
        if run.thread_id.as_deref() == Some(tid) {
            origin_ids.insert(run.task_id.as_str());
        }
    }
    let build = |t: &domovoi_model::typed::ScheduledTask, relation: &str| ThreadScheduledTaskView {
        id: t.id.as_str().to_owned(),
        name: t.title.clone(),
        schedule: schedule_label(&t.schedule),
        schedule_kind: match &t.schedule {
            ScheduledTaskSchedule::Interval(_) => "interval",
            ScheduledTaskSchedule::FixedTime(_) => "fixed_time",
            ScheduledTaskSchedule::Once(_) => "once",
            ScheduledTaskSchedule::Webhook(_) => "webhook",
            ScheduledTaskSchedule::Cron(_) => "cron",
            ScheduledTaskSchedule::Event(_) => "event",
            ScheduledTaskSchedule::Other(_) => "",
        }
        .to_owned(),
        next_run: next_run_label(
            model.shown_ms,
            t.enabled,
            &t.schedule,
            t.next_run_at.as_ref(),
        ),
        next_run_at: t
            .next_run_at
            .as_ref()
            .map(|n| n.as_str().to_owned())
            .unwrap_or_default(),
        enabled: t.enabled,
        thread_mode: t.thread_mode.as_ref().map_or_else(
            || {
                if t.thread_id.is_some() {
                    "continue".into()
                } else {
                    "new_thread".into()
                }
            },
            |m| m.as_str().to_owned(),
        ),
        relation: relation.to_owned(),
        run_state: task_run_state(pages, t.id.as_str()),
        last_run_status: t.last_run_status.as_str().to_owned(),
        last_error: t.last_run_error.clone().unwrap_or_default(),
        blocked_by_policy: t.blocked_by_policy.clone().unwrap_or_default(),
    };
    let mut bound: Vec<ThreadScheduledTaskView> = vec![];
    let mut origin: Vec<ThreadScheduledTaskView> = vec![];
    for t in &pages.scheduled {
        if t.thread_id.as_ref().map(|id| id.as_str()) == Some(tid) {
            bound.push(build(t, "bound"));
        } else if origin_ids.contains(t.id.as_str()) {
            origin.push(build(t, "origin"));
        }
    }
    bound.sort_by_key(|t| !t.enabled);
    bound.extend(origin);
    bound
}

/// ` (Europe/Warsaw)` after a schedule read in its own zone; nothing for the server's.
pub(super) fn zone_suffix(zone: Option<&str>) -> String {
    zone.map(|z| format!(" ({z})")).unwrap_or_default()
}

pub(crate) fn schedule_label(s: &ScheduledTaskSchedule) -> String {
    match s {
        ScheduledTaskSchedule::Event(event) => format!(
            "On pull request events: {}",
            event.events.join(", ").replace('_', " ")
        ),
        ScheduledTaskSchedule::Cron(cron) => format!(
            "Cron {}{}",
            cron.expression,
            zone_suffix(cron.time_zone.as_deref())
        ),
        ScheduledTaskSchedule::Interval(interval) => {
            let mins = interval.every_ms / 60_000;
            match mins {
                m if m % 10_080 == 0 && m > 0 => {
                    let w = m / 10_080;
                    if w == 1 {
                        "Every week".into()
                    } else {
                        format!("Every {w} weeks")
                    }
                }
                m if m % 1440 == 0 && m > 0 => {
                    let d = m / 1440;
                    if d == 1 {
                        "Every day".into()
                    } else {
                        format!("Every {d} days")
                    }
                }
                m if m % 60 == 0 && m > 0 => {
                    let h = m / 60;
                    if h == 1 {
                        "Every hour".into()
                    } else {
                        format!("Every {h} hours")
                    }
                }
                1 => "Every minute".into(),
                m => format!("Every {m} minutes"),
            }
        }
        ScheduledTaskSchedule::FixedTime(fixed) => {
            let when = match fixed.weekdays.as_deref() {
                None | Some([]) => format!("Daily at {}", fixed.time_of_day),
                Some(days) if days == [1, 2, 3, 4, 5] => {
                    format!("Weekdays at {}", fixed.time_of_day)
                }
                Some(days) if days == [0, 6] => format!("Weekends at {}", fixed.time_of_day),
                Some(days) => {
                    const NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                    let names: Vec<&str> = days
                        .iter()
                        .filter_map(|d| NAMES.get(*d as usize).copied())
                        .collect();
                    format!("{} at {}", names.join(", "), fixed.time_of_day)
                }
            };
            format!("{when}{}", zone_suffix(fixed.time_zone.as_deref()))
        }
        ScheduledTaskSchedule::Once(once) => {
            let shown: String = once
                .run_at
                .as_str()
                .replace('T', " ")
                .chars()
                .take(16)
                .collect();
            format!("Once · {shown}")
        }
        ScheduledTaskSchedule::Webhook(_) => "On webhook".into(),
        ScheduledTaskSchedule::Other(_) => String::new(),
    }
}
