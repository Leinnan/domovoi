//! The page of the open thread.

use super::*;

pub(super) fn thread_page(
    model: &Model,
) -> Option<(ThreadPageView, Vec<crate::artifacts::CollectedArtifact>)> {
    let (mut page, collected) = thread_page_body(model)?;
    let shell = model.thread_shell(&page.id);
    page.can_create_pull_request = crate::pull_request_sheet::available(model);
    page.pull_request_sheet = crate::pull_request_sheet::view(model, &page.id);
    page.pull_request_status = shell.and_then(crate::pull_request_sheet::status);
    page.usage = session_usage(model, &page);
    if let Some(bot) = crate::bots::of_thread(model, &page.id) {
        if crate::bots::is_chat(bot, &page.id) {
            page.title.clone_from(&bot.name);
        }
        let view = crate::bots::page_view(model, bot, &page);
        if view.welcome.is_some() {
            // What it was asked to say hello with, and what stopped it, are
            // the first-run screen's to tell.
            page.items.clear();
        }
        page.bot = Some(view);
        // Its own place is no project to name.
        page.project_title.clear();
        page.branch = None;
    } else if let Some(shell) = shell {
        page.from_bot = crate::bots::origin(&crate::bots::by_thread(model), shell);
    }
    Some((page, collected))
}

pub(super) fn thread_page_body(
    model: &Model,
) -> Option<(ThreadPageView, Vec<crate::artifacts::CollectedArtifact>)> {
    let tid = model.selected_thread.as_deref()?;
    let shell = model.thread_shell(tid);
    let status = shell.map_or(ShellStatus::Idle, shell_status);
    let project_title = shell
        .and_then(|shell| model.project(shell.project_id.as_str()))
        .map(|p| p.title.clone())
        .unwrap_or_default();
    let model_label = current_model(model).map(|m| m.label).unwrap_or_default();
    // Being started: shown from what was sent until the server's copy is.
    let launching = model.launching_shown(tid);
    let project_title = if project_title.is_empty() {
        launching
            .and_then(|l| model.project(&l.project_id))
            .map(|p| p.title.clone())
            .unwrap_or_default()
    } else {
        project_title
    };
    let mut page = ThreadPageView {
        id: tid.to_owned(),
        title: shell
            .map(|shell| shell.title.clone())
            .or_else(|| launching.map(|l| l.title.clone()))
            .unwrap_or_default(),
        project_id: shell
            .map(|shell| shell.project_id.as_str().to_owned())
            .or_else(|| launching.map(|l| l.project_id.clone()))
            .unwrap_or_default(),
        project_title,
        branch: shell
            .and_then(|shell| shell.branch.clone())
            .filter(|branch| !branch.is_empty()),
        worktree_path: shell
            .and_then(|shell| shell.worktree_path.clone())
            .filter(|path| !path.is_empty()),
        worktree_label: shell.and_then(|shell| {
            crate::present::worktree_label(
                model,
                shell.worktree_path.as_deref(),
                shell.branch.as_deref(),
            )
        }),
        detected_workspace: shell
            .and_then(|shell| shell.detected_workspace.as_ref())
            .and_then(Option::as_ref)
            .map(|d| DetectedWorkspaceView {
                path: d.path.clone(),
                label: crate::present::worktree_short_label(&d.path, d.branch.as_deref()),
                branch: d.branch.clone(),
            }),
        cwd: model.thread_cwd(tid).unwrap_or_default(),
        model_label,
        provider_instance_id: shell
            .map(|shell| shell.provider_instance_id.as_str().to_owned())
            .unwrap_or_default(),
        model_instance_id: shell
            .map(|shell| shell.model_selection.instance_id.as_str().to_owned())
            .unwrap_or_default(),
        model: shell
            .map(|shell| shell.model_selection.model.clone())
            .unwrap_or_default(),
        runtime_mode: composer_runtime_mode(model),
        interaction_mode: composer_interaction_mode(model),
        status: status.as_str().into(),
        working: launching.is_some()
            || matches!(status, ShellStatus::Working | ShellStatus::Approval),
        // Nothing to wait for while it is being started: its message is shown.
        // Records held for another thread are never shown as this one's.
        loading: launching.is_none() && (model.held_thread(tid).is_none() || model.thread_loading),
        has_earlier: model.history_before.is_some(),
        loading_earlier: model.history_loading,
        pinned: shell.is_some_and(is_pinned),
        settled: shell.is_some_and(is_settled),
        archived: shell.is_some_and(|shell| shell.archived_at.is_some()),
        ..Default::default()
    };
    if let Some(shell) = shell
        && shell.last_error_class.clone().flatten()
            == Some(domovoi_model::typed::ProviderFailureClass::UsageLimit)
        && !page.working
    {
        let reset = shell.usage_limit_reset_at.clone().flatten();
        page.limit_resets = reset.as_ref().map_or_else(
            || "later".to_owned(),
            |r| crate::app::until_label(model.shown_ms, r.as_str()),
        );
        page.limit_plan = match shell.limit_recovery.clone().flatten() {
            Some(r) if r.snooze == Some(true) && !r.auto_resume => "snooze".into(),
            Some(r) if r.auto_resume => "resume".into(),
            _ => String::new(),
        };
    }
    // Asked before a message is refused where the account is known to wait for
    // it, and on the refused turn.
    if !page.working
        && (shell.is_some_and(|shell| {
            shell.last_error_code.clone().flatten().as_deref()
                == Some("claude_subscription_undecided")
        }) || model
            .providers
            .iter()
            .any(|p| p.instance_id.as_str() == page.model_instance_id && held_back_plan(p)))
    {
        page.subscription_choice = subscription_choice(model);
    }
    // Only Claude is held back: the other agents have no such switch.
    if model.providers.iter().any(|p| {
        p.instance_id.as_str() == page.model_instance_id && p.driver.as_str() == "claudeAgent"
    }) {
        page.untrusted_folder = model
            .selected_untrusted_folder()
            .map(|(path, held)| untrusted_folder(path, held));
    }
    page.pending_sends = model
        .composer
        .outbox
        .iter()
        .filter(|o| o.draft_key == tid && !o.text.is_empty())
        // Already in the thread (its echo came before the answer).
        .filter(|o| {
            !o.message_id.as_deref().is_some_and(|m| {
                model
                    .held_thread(tid)
                    .is_some_and(|t| t.messages.contains(m))
            })
        })
        .map(|o| PendingSendView {
            // Unique per row: the shells key rows by it.
            id: match &o.route {
                crate::rpc::Route::Send(id) | crate::rpc::Route::Launch(id) => id.clone(),
                _ => o
                    .message_id
                    .clone()
                    .unwrap_or_else(|| format!("{}-{}", o.label, o.sent_ms)),
            },
            text: o.text.clone(),
            state: if model.connection == Connection::Connected {
                "sending".into()
            } else {
                "waiting".into()
            },
        })
        .collect();
    if let Some(l) = launching {
        let state = if model.connection == Connection::Connected {
            "sending"
        } else {
            "waiting"
        };
        page.pending_sends.insert(
            0,
            PendingSendView {
                id: l.message_id.clone(),
                text: l.text.clone(),
                state: state.into(),
            },
        );
        if model.connection == Connection::Connected && status != ShellStatus::Approval {
            page.working_activity = Some(WorkingActivityView {
                kind: Some("starting".into()),
                step_item_id: None,
            });
        }
    }
    page.machine_handoff = crate::handoff::view(model, tid);
    page.thread_move = crate::thread_move::view(model, tid);
    page.tools = crate::agent_tools::thread_view(model, tid);
    page.links = shell.map(work_links).unwrap_or_default();
    page.scheduled_tasks = thread_scheduled_tasks(model, tid);
    page.parent = shell
        .and_then(|shell| Some((shell, shell.lineage.parent_thread_id.as_ref()?)))
        .map(|(shell, parent)| ThreadLinkView {
            thread_id: parent.as_str().to_owned(),
            title: model
                .thread_shell(parent.as_str())
                .map(|t| t.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Earlier thread".into()),
            relation: relation(shell).to_owned(),
        });
    let Some(thread) = model.held_thread(tid) else {
        return Some((page, Vec::new()));
    };
    let cps = checkpoints(thread);
    let find = model.find.result.as_ref();
    let counts: HashMap<&str, u32> = find
        .and_then(|found| found.navigation.as_ref())
        .into_iter()
        .flatten()
        .map(|n| (n.entry_id.as_str(), narrow(n.count)))
        .collect();
    let active_entry = find
        .and_then(|found| found.active_match.as_ref())
        .map(|active| active.entry_id.as_str());
    let mut active_item = None;
    let shown = shown_rows(thread);
    let last_error = shown
        .last()
        .filter(|i| matches!(&****i, TurnItem::Error(_)))
        .map(|i| i.id());
    let mut cache = model
        .transcript_cache
        .item_cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut prefixes = model
        .transcript_cache
        .markdown_prefixes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Rows of items that are no longer shown stay behind: start over now and then.
    if cache.len() > 4 * shown.len() + 2000 {
        cache.clear();
        prefixes.clear();
    }
    page.items = shown
        .iter()
        .map(|item| {
            let id = item.id();
            let expanded = model.expanded.contains(id.as_str());
            let message = item.message_id().and_then(|m| thread.messages.shared(m));
            let mut row = cached_item_view(
                &mut cache,
                &mut prefixes,
                item,
                message,
                expanded,
                &page.cwd,
            );
            // Context-independent rows can be shared with the cache as they are.
            let images = if let (TurnItem::UserMessage(_), Some(message)) = (&***item, message) {
                images(model, message)
            } else {
                step_images(model, item, &page.cwd)
            };
            let missing_image = row.icon == "image"
                && images.is_empty()
                && row.badge.is_empty()
                && tools::image_sources(item, &page.cwd).iter().any(|source| {
                    model
                        .asset_urls
                        .get(&source.key(id.as_str()))
                        .is_some_and(|url| url.starts_with("/api/assets/none/"))
                });
            let entry = item.message_id().map_or(id.as_str(), |m| m.as_str());
            let find_matches = counts.get(entry).copied().unwrap_or(0);
            let find_active = active_entry == Some(entry);
            let can_retry = !page.working && last_error == Some(id);
            if find_active {
                active_item = Some(row.id.clone());
            }
            let segments = if row.kind == "user" {
                mention_segments(model, &row.text)
            } else {
                vec![]
            };
            if !segments.is_empty() {
                Arc::make_mut(&mut row).segments = segments;
            }
            if !images.is_empty() || missing_image || find_matches != 0 || find_active || can_retry
            {
                let row = Arc::make_mut(&mut row);
                row.images = images;
                row.find_matches = find_matches;
                row.find_active = find_active;
                row.can_retry = can_retry;
                if missing_image {
                    row.badge = "Image no longer available".into();
                }
            }
            row
        })
        .collect();
    drop(cache);
    drop(prefixes);
    group_steps(&mut page.items);
    crate::subagents::group_subagents(&mut page.items);
    gather_group_images(&mut page.items);
    let ms = |at: Option<&Timestamp>| at.map_or(0, |at| crate::app::millis_from_iso(at.as_str()));
    mark_turns(thread, &shown, &mut page.items, &cps);
    if page.working && status != ShellStatus::Approval {
        let run = match shell.and_then(|shell| shell.active_run_id.as_ref()) {
            Some(id) => thread.runs.get(id),
            None => thread
                .runs
                .iter()
                .rev()
                .filter(|run| run.status == RunStatus::Waiting)
                .max_by_key(|run| run.ordinal),
        };
        if let Some(run) = run.filter(|run| {
            matches!(
                run.status,
                RunStatus::Preparing
                    | RunStatus::Starting
                    | RunStatus::Running
                    | RunStatus::Waiting
            )
        }) {
            page.working_since_ms = ms(run.started_at.as_ref());
            page.working_activity =
                if matches!(run.status, RunStatus::Preparing | RunStatus::Starting) {
                    Some(WorkingActivityView {
                        kind: Some("starting".into()),
                        step_item_id: None,
                    })
                } else {
                    working_activity(
                        &run.id,
                        shown
                            .iter()
                            .map(|item| item.run_id())
                            .zip(page.items.iter().map(Arc::as_ref)),
                    )
                };
        }
    }
    for (row, item) in page.items.iter_mut().zip(&shown) {
        match &***item {
            // A question's row shows the answers given (on the request, not the item).
            TurnItem::UserInputRequest(question) => {
                if let Some(answers) = thread
                    .runtime_requests
                    .get(&question.request_id)
                    .and_then(|r| r.answers.as_ref())
                {
                    Arc::make_mut(row).text = question
                        .questions
                        .iter()
                        .filter_map(|question| {
                            answers
                                .get(&question.id)
                                .map(|answer| answer_text(answer, question))
                        })
                        .filter(|answer| !answer.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                }
            }
            // A subagent that can be stopped, and what it is doing.
            TurnItem::Subagent(of) => {
                if let Some(sub) = thread.subagents.get(&of.subagent_id) {
                    let live = matches!(
                        sub.status,
                        SubagentStatus::Running | SubagentStatus::Pending | SubagentStatus::Waiting
                    );
                    let has_native_id = sub
                        .native_task_ref
                        .as_ref()
                        .is_some_and(|task| task.native_id.is_some());
                    let start = sub
                        .started_at
                        .as_ref()
                        .map_or(0, |t| crate::app::millis_from_iso(t.as_str()));
                    let end = if live {
                        model
                            .page_ms
                            .max(crate::app::millis_from_iso(sub.updated_at.as_str()))
                    } else {
                        sub.completed_at.as_ref().map_or_else(
                            || crate::app::millis_from_iso(sub.updated_at.as_str()),
                            |t| crate::app::millis_from_iso(t.as_str()),
                        )
                    };
                    let dur = if start > 0 && end > start {
                        end - start
                    } else {
                        0
                    };
                    let tools = sub.tool_call_count.unwrap_or(0);
                    let tokens = sub.input_tokens.unwrap_or(0)
                        + sub.output_tokens.unwrap_or(0)
                        + sub.cached_tokens.unwrap_or(0);
                    let model_label = sub.model.as_deref().unwrap_or("");
                    let row = Arc::make_mut(row);
                    row.status = sub.status.as_str().to_owned();
                    row.started_ms = start;
                    row.duration_ms = dur;
                    row.progress = (if live {
                        sub.progress
                            .clone()
                            .or_else(|| sub.last_tool_label.clone())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    })
                    .into();
                    row.subagent_meta = crate::subagents::subagent_meta_line(
                        model_label,
                        sub.executed_model.as_deref(),
                        dur,
                        tools,
                        tokens,
                        sub.estimated_cost_usd,
                    );
                    if row.badge.is_empty() && !model_label.is_empty() {
                        row.badge = model_label.to_owned();
                    }
                    row.can_stop = crate::subagents::can_stop_subagent(
                        sub.driver.as_str(),
                        &sub.status,
                        has_native_id,
                    );
                    if let Some(r) = sub.result.as_deref().filter(|r| !r.trim().is_empty()) {
                        row.output = Some(tail(r).0.into());
                    }
                }
            }
            // A delegated task: how its child thread is doing.
            TurnItem::DynamicTool(_)
                if row.kind == "subagent" && !row.child_thread_id.is_empty() =>
            {
                if let Some(delegate) = delegate_view(model, &row.child_thread_id) {
                    let child_shell = model.thread_shell(&row.child_thread_id);
                    let start = child_shell
                        .map_or(0, |s| crate::app::millis_from_iso(s.created_at.as_str()));
                    let updated = child_shell
                        .map_or(0, |s| crate::app::millis_from_iso(s.updated_at.as_str()));
                    let end = if delegate.can_stop {
                        model.page_ms.max(updated)
                    } else {
                        updated
                    };
                    let dur = if start > 0 && end > start {
                        end - start
                    } else {
                        0
                    };
                    let row = Arc::make_mut(row);
                    row.status = match delegate.status.as_str() {
                        "working" => "running",
                        "approval" => "waiting",
                        "failed" => "failed",
                        "interrupted" => "interrupted",
                        _ => "completed",
                    }
                    .into();
                    row.started_ms = start;
                    row.duration_ms = dur;
                    row.progress = if delegate.can_stop {
                        delegate.progress.as_str()
                    } else {
                        ""
                    }
                    .into();
                    row.can_stop = delegate.can_stop;
                    row.subagent_meta = crate::subagents::subagent_meta_line(
                        &delegate.model,
                        None,
                        dur,
                        0,
                        0,
                        None,
                    );
                    row.badge = delegate.model;
                    if !delegate.title.is_empty() {
                        row.title = delegate.title.into();
                    }
                }
            }
            // A plan that can be carried out, or one a later plan replaced.
            TurnItem::ProposedPlan(_) | TurnItem::Other(_) if !row.plan_id.is_empty() => {
                let status = match thread.plans.get(row.plan_id.as_str()) {
                    Some(PlanArtifact::ProposedPlan(plan)) => Some(&plan.status),
                    _ => None,
                };
                let row = Arc::make_mut(row);
                row.can_implement =
                    status == Some(&PlanStatus::Active) && !page.working && !row.streaming;
                row.superseded = status == Some(&PlanStatus::Superseded);
            }
            // A to-do list says how far along it is when folded.
            TurnItem::TodoList(_) | TurnItem::DynamicTool(_)
                if row.kind == "todo" && !row.todos.is_empty() =>
            {
                let done = row.todos.iter().filter(|t| t.status == "completed").count();
                let current = row
                    .todos
                    .iter()
                    .find(|t| t.status == "in_progress")
                    .or_else(|| row.todos.iter().find(|t| t.status != "completed"));
                Arc::make_mut(row).progress = (match current {
                    Some(step) => format!("{done}/{} · {}", row.todos.len(), step.text),
                    None => format!("{done}/{} done", row.todos.len()),
                })
                .into();
            }
            _ => {}
        }
    }
    page.pending_requests = request_views(model, thread);
    page.secret_requests = secret_requests(model, thread);
    let finished = thread.runs.iter().any(|r| match r.status {
        RunStatus::Completed | RunStatus::Failed | RunStatus::Interrupted => true,
        RunStatus::Cancelled => r.started_at.is_some(),
        _ => false,
    });
    page.can_fork = finished;
    page.can_continue_in_claude_code = !page.working
        && model
            .environment
            .as_ref()
            .is_some_and(|env| env.capabilities.claude_continue_in_terminal == Some(true))
        && thread
            .record
            .active_provider_thread_id
            .as_ref()
            .and_then(|id| thread.provider_threads.get(id))
            .is_some_and(|pt| {
                pt.driver.as_str() == "claudeAgent"
                    && pt.model_service.is_native()
                    && pt.native_thread_ref.is_some()
            });
    page.can_ask_side_chat = can_ask_side_chat(model, tid);
    page.side_chats = side_chats_of(model, tid);
    page.delegates = delegates_of(model, tid);
    page.can_merge_back = finished
        && !page.working
        && page
            .parent
            .as_ref()
            .is_some_and(|p| p.relation == "fork" && model.thread_shell(&p.thread_id).is_some());
    page.waiting_children = crate::subagents::waiting_children(model, tid);
    page.bubbled_requests = crate::subagents::bubbled_requests(model, tid);
    if let Some(shell) = shell {
        let (ro, meta, has_native) = crate::subagents::subagent_bar_info(model, shell, thread);
        page.is_read_only_subagent = ro;
        page.subagent_meta = meta;
        page.has_native_child_work = has_native;
    }
    page.agents = crate::subagents::build_agents_view(model, tid, thread);
    page.native_child_work = model
        .subagents
        .native_work
        .get(tid)
        .cloned()
        .unwrap_or_default();
    page.native_child_work_loading = model.subagents.native_work_loading.contains(tid);
    let active_run = shell
        .and_then(|shell| shell.active_run_id.as_ref())
        .or_else(|| {
            thread
                .runs
                .iter()
                .filter(|r| {
                    matches!(
                        r.status,
                        RunStatus::Preparing
                            | RunStatus::Starting
                            | RunStatus::Running
                            | RunStatus::Waiting
                    )
                })
                .max_by_key(|r| r.ordinal)
                .map(|r| &r.id)
        });
    (page.plan, page.tasks) = work_progress(thread, &shown, &page.items, page.working, active_run);
    page.shows_work = shows_work(&page);
    page.context = context_usage(thread);
    let open_code_context = crate::opencode::can_inspect(model);
    if open_code_context && page.context.is_none() {
        page.context = Some(ContextUsageView {
            label: "OpenCode context".into(),
            ..Default::default()
        });
    }
    if let Some(context) = page.context.as_mut() {
        context.can_compact = !page.working
            && (open_code_context
                || provider_has_command(model, &page.provider_instance_id, "compact"));
    }
    page.background = background_label(thread);
    let (bg_tasks, dismissed_count) = background_tasks(model, tid, thread);
    page.background_tasks = bg_tasks;
    page.dismissed_tasks_count = dismissed_count;
    let queued = queued_runs(thread);
    let steerable = shell.is_some_and(|shell| steerable_run(model, shell).is_some());
    let count = queued.len();
    page.queue_held = queued.iter().any(|r| r.queue_held == Some(true));
    page.queued = queued
        .iter()
        .enumerate()
        .map(|(n, r)| {
            let text = thread
                .messages
                .get(&r.user_message_id)
                .map(|m| m.text.clone())
                .unwrap_or_default();
            QueuedMessageView {
                run_id: r.id.as_str().to_owned(),
                text,
                can_steer: steerable,
                first: n == 0,
                last: n + 1 == count,
            }
        })
        .collect();
    page.checkpoints = cps;
    if model.find.open {
        page.find = Some(FindView {
            query: model.find.query.clone(),
            total: find.map_or(0, |found| narrow(found.total_matches)),
            active: find
                .filter(|found| found.total_matches > 0)
                .map_or(0, |found| narrow(found.active_index) + 1),
            active_item_id: active_item,
        });
    }
    let collected =
        collect_and_stamp_artifacts(thread, &mut page.items, page.plan.as_mut(), &page.cwd);
    // After the artifacts: a card of its own is not folded away.
    fold_finished_work(thread, &shown, &mut page.items);
    mark_conversation(model, thread, &shown, &mut page.items);
    page.artifact_count = collected.len() as u32;
    page.artifact_presence = if page.artifact_count > 0 {
        crate::client::ArtifactPresence::Present
    } else {
        let gallery = &model.panel.artifacts.gallery;
        if gallery.current(tid) && (gallery.total > 0 || model.panel.artifacts.active_id.is_some())
        {
            crate::client::ArtifactPresence::Present
        } else {
            model.panel.artifacts.presence.for_thread(tid)
        }
    };
    Some((page, collected))
}
