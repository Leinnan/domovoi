//! Work under way: the plan, the queue and background tasks.

use super::*;

/// Select from both collections. Older Claude runs can have a plan artifact
/// whose node points at the tool row that replaced the plan row.
pub(super) fn work_progress(
    thread: &Thread,
    shown: &[&Arc<TurnItem>],
    rows: &[Arc<ItemView>],
    working: bool,
    active_run: Option<&RunId>,
) -> (Option<PlanProgressView>, Option<TaskProgressView>) {
    let run = |id: Option<&RunId>| id.and_then(|id| thread.runs.get(id));
    let rank = |id: Option<&RunId>, ordinal: u64| (run(id).map_or(0, |r| r.ordinal), ordinal);
    let plan_nodes: FxHashSet<_> = thread
        .plans
        .iter()
        .map(|plan| match plan {
            PlanArtifact::ProposedPlan(p) => &p.node_id,
            PlanArtifact::TodoList(t) => &t.node_id,
        })
        .collect();
    let mut by_node = FxHashMap::default();
    if !plan_nodes.is_empty() {
        by_node.extend(shown.iter().zip(rows).filter_map(|(item, row)| {
            let node = item.node_id().filter(|node| plan_nodes.contains(node))?;
            Some((node, (*item, row)))
        }));
    }
    let row_rank = |item: &TurnItem| rank(item.run_id(), item.ordinal());
    let plan_row = shown
        .iter()
        .zip(rows)
        .rev()
        .find(|(_, row)| row.kind == "plan" && !row.text.trim().is_empty());
    let task_row = shown.iter().zip(rows).rev().find(|(item, row)| {
        row.kind == "todo"
            && !matches!(&****item, TurnItem::DynamicTool(t) if t.status == TurnItemStatus::Failed)
    });
    let artifact_rank = |id: Option<&RunId>, node: &domovoi_model::typed::NodeId| {
        rank(id, by_node.get(node).map_or(0, |(item, _)| item.ordinal()))
    };
    let is_rolled_back = |id| run(id).is_some_and(|run| run.status == RunStatus::RolledBack);
    let stored_plan = thread
        .plans
        .iter()
        .filter_map(|plan| match plan {
            PlanArtifact::ProposedPlan(p)
                if !p.markdown.trim().is_empty() && !is_rolled_back(p.run_id.as_ref()) =>
            {
                Some(p)
            }
            _ => None,
        })
        .max_by_key(|p| artifact_rank(p.run_id.as_ref(), &p.node_id));
    let plan = if let Some(p) = stored_plan.filter(|p| {
        plan_row.is_none_or(|(item, row)| {
            row.plan_id == p.id.as_str()
                || artifact_rank(p.run_id.as_ref(), &p.node_id) >= row_rank(item)
        })
    }) {
        let row = plan_row
            .map(|(_, row)| row)
            .filter(|row| row.plan_id == p.id.as_str());
        let streaming = row.is_some_and(|r| r.streaming);
        Some(PlanProgressView {
            plan_id: p.id.as_str().to_owned(),
            label: plan_label(Some(&p.status), streaming).to_owned(),
            can_implement: p.status == PlanStatus::Active && !streaming && !working,
            blocks: row
                .filter(|r| r.text == p.markdown)
                .map(|r| r.blocks.clone())
                .unwrap_or_else(|| markdown::parse(&p.markdown).into()),
        })
    } else {
        plan_row.map(|(_, row)| {
            let status = match thread.plans.get(row.plan_id.as_str()) {
                Some(PlanArtifact::ProposedPlan(p)) => Some(&p.status),
                _ => None,
            };
            PlanProgressView {
                plan_id: row.plan_id.clone(),
                label: plan_label(status, row.streaming).to_owned(),
                blocks: row.blocks.clone(),
                can_implement: row.can_implement,
            }
        })
    };

    let stored_tasks = thread
        .plans
        .iter()
        .filter_map(|plan| match plan {
            PlanArtifact::TodoList(t) if !is_rolled_back(t.run_id.as_ref()) => Some(t),
            _ => None,
        })
        .max_by_key(|t| artifact_rank(t.run_id.as_ref(), &t.node_id));
    let checklist = if let Some(t) = stored_tasks.filter(|t| {
        task_row
            .is_none_or(|(item, _)| artifact_rank(t.run_id.as_ref(), &t.node_id) >= row_rank(item))
    }) {
        Some((
            t.run_id.as_ref(),
            t.explanation.clone(),
            by_node
                .get(&t.node_id)
                .filter(|(_, row)| row.kind == "todo")
                .map(|(_, row)| row.todos.clone())
                .unwrap_or_else(|| todo_views(&t.steps)),
        ))
    } else {
        task_row.map(|(item, row)| {
            let explanation = match &***item {
                TurnItem::TodoList(t) => t.explanation.clone(),
                _ => None,
            };
            (item.run_id(), explanation, row.todos.clone())
        })
    };
    let tasks =
        checklist
            .filter(|(_, _, todos)| !todos.is_empty())
            .map(|(run_id, explanation, todos)| {
                let done = todos.iter().filter(|t| t.status == "completed").count() as u32;
                let current = todos
                    .iter()
                    .find(|t| t.status == "in_progress")
                    .or_else(|| todos.iter().find(|t| t.status != "completed"));
                let total = todos.len() as u32;
                let current = current.map(|step| step.text.clone()).unwrap_or_default();
                let previous_run = working && (active_run.is_none() || active_run != run_id);
                let label = if previous_run {
                    format!("Tasks {done}/{total} · Previous run")
                } else if current.is_empty() {
                    format!("Tasks {done}/{total}")
                } else {
                    format!("Tasks {done}/{total} · {current}")
                };
                TaskProgressView {
                    done,
                    total,
                    current,
                    label,
                    previous_run,
                    explanation,
                    todos,
                }
            });
    (plan, tasks)
}

/// Whether the strip with the plan and the tasks has something to say. What
/// waits for the person has the place above the composer first.
pub(super) fn shows_work(page: &ThreadPageView) -> bool {
    let waits = !page.pending_requests.is_empty()
        || !page.secret_requests.is_empty()
        || !page.bubbled_requests.is_empty();
    let plan_open = page
        .plan
        .as_ref()
        .is_some_and(|plan| plan.can_implement || plan.label == PLAN_DRAFT);
    let steps_left = page
        .tasks
        .as_ref()
        .is_some_and(|tasks| tasks.done < tasks.total && !tasks.previous_run);
    !waits && (plan_open || steps_left)
}

pub(super) const PLAN_DRAFT: &str = "Plan draft";

pub(super) fn plan_label(status: Option<&PlanStatus>, streaming: bool) -> &'static str {
    match status {
        Some(PlanStatus::Draft) => PLAN_DRAFT,
        _ if streaming => PLAN_DRAFT,
        Some(PlanStatus::Active) => "Plan ready",
        Some(PlanStatus::Completed) => "Plan accepted",
        Some(PlanStatus::Superseded) => "Plan superseded",
        _ => "Plan",
    }
}

/// The open thread's queued runs, in the order they run.
pub fn queued_order(model: &Model) -> Option<Vec<String>> {
    Some(
        queued_runs(model.held_thread(model.selected_thread.as_deref()?)?)
            .iter()
            .map(|r| r.id.as_str().to_owned())
            .collect(),
    )
}

/// The background work the provider still does after its reply.
pub(super) fn background_label(thread: &Thread) -> String {
    let tasks: Vec<&PendingBackgroundTask> = thread
        .provider_threads
        .iter()
        .flat_map(|t| t.pending_background_tasks.iter().flatten())
        .collect();
    // What goes on after its run: nothing waits for it.
    if !tasks.is_empty() && tasks.iter().all(|t| t.awaited == Some(false)) {
        return match tasks.len() {
            1 => "Running in the background".into(),
            n => format!("{n} tasks running in the background"),
        };
    }
    let agents = tasks
        .iter()
        .filter(|t| t.kind == Some(BackgroundTaskKind::Subagent))
        .count();
    match (agents, tasks.len() - agents) {
        (0, 0) => String::new(),
        (1, 0) => "Waiting for a background agent".into(),
        (n, 0) => format!("Waiting for {n} background agents"),
        (0, 1) => "Waiting for background work".into(),
        (a, w) => format!("Waiting for {} background tasks", a + w),
    }
}

const INLINE_OUTPUT_MAX: usize = 8 * 1024;

fn bound_output(raw: &str) -> (String, bool) {
    if raw.len() <= INLINE_OUTPUT_MAX {
        return (raw.to_owned(), false);
    }
    let start = raw.ceil_char_boundary(raw.len() - INLINE_OUTPUT_MAX);
    (raw[start..].to_owned(), true)
}

fn find_command_item<'a>(
    thread: &'a Thread,
    item_id: Option<&str>,
    native_id: Option<&str>,
) -> Option<&'a domovoi_model::typed::CommandExecutionItem> {
    thread.turn_items.iter().find_map(|item| match item {
        TurnItem::CommandExecution(cmd) => {
            let matches_item = item_id.is_some_and(|id| cmd.id.as_str() == id);
            let matches_native = native_id.is_some_and(|nid| {
                cmd.native_item_ref
                    .as_ref()
                    .and_then(|r| r.native_id.as_deref())
                    == Some(nid)
            });
            (matches_item || matches_native).then_some(cmd.as_ref())
        }
        _ => None,
    })
}

fn iso_ms(ts: Option<&Timestamp>) -> i64 {
    ts.map_or(0, |t| crate::app::millis_from_iso(t.as_str()))
}

/// Unified **Tasks** list (both Running and Finished subagents, delegates,
/// background commands, monitors, and schedules) plus count of dismissed rows.
pub(crate) fn background_tasks(
    model: &Model,
    tid: &str,
    thread: &Thread,
) -> (Vec<BackgroundTaskView>, u32) {
    let nonblank =
        |text: Option<&String>| text.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let mut seen_ids = FxHashSet::default();
    let mut seen_children: FxHashSet<String> = FxHashSet::default();
    let mut seen_items: FxHashSet<String> = FxHashSet::default();
    let mut seen_subagents: FxHashSet<String> = FxHashSet::default();
    let mut tasks: Vec<BackgroundTaskView> = Vec::new();
    let page_ms = model.page_ms;

    // 1. Live provider-reported pending background tasks.
    for provider in thread.provider_threads.iter() {
        for task in provider.pending_background_tasks.iter().flatten() {
            let agent = if task.kind == Some(BackgroundTaskKind::Subagent) {
                let by_child = task.child_thread_id.as_ref().and_then(|id| {
                    thread
                        .subagents
                        .iter()
                        .find(|agent| agent.child_thread_id.as_ref() == Some(id))
                });
                by_child.or_else(|| {
                    let native = task.native_item_id.as_ref().unwrap_or(&task.task_id);
                    thread.subagents.iter().find(|agent| {
                        agent.provider_thread_id.as_ref() == Some(&provider.id)
                            && agent
                                .native_task_ref
                                .as_ref()
                                .and_then(|r| r.native_id.as_ref())
                                == Some(native)
                    })
                })
            } else {
                None
            };
            if let Some(agent) = agent {
                seen_subagents.insert(agent.id.as_str().to_owned());
            }
            let status = match agent.map(|agent| &agent.status) {
                Some(
                    SubagentStatus::Completed
                    | SubagentStatus::Failed
                    | SubagentStatus::Cancelled
                    | SubagentStatus::Interrupted,
                ) => continue,
                Some(SubagentStatus::Idle | SubagentStatus::Pending) => "pending",
                Some(SubagentStatus::Waiting) => "waiting",
                _ => "running",
            };
            let child = task
                .child_thread_id
                .as_ref()
                .or_else(|| agent.and_then(|agent| agent.child_thread_id.as_ref()));
            let id = if let Some(native) = &task.native_item_id {
                format!("{}:item:{native}", provider.id.as_str())
            } else {
                format!("{}:task:{}", provider.id.as_str(), task.task_id)
            };
            if !seen_ids.insert(id.clone())
                || child.is_some_and(|c| !seen_children.insert(c.as_str().to_owned()))
            {
                continue;
            }
            let cmd_item = find_command_item(
                thread,
                task.item_id.as_ref().map(|i| i.as_str()),
                task.native_item_id.as_deref().or(Some(&task.task_id)),
            );
            if let Some(cmd) = cmd_item {
                seen_items.insert(cmd.id.as_str().to_owned());
            }
            let origin = agent
                .map(|a| {
                    if a.remote_child.is_some() {
                        "remote"
                    } else if a.origin == domovoi_model::typed::SubagentOrigin::AppOwned {
                        "delegated"
                    } else {
                        "native"
                    }
                })
                .unwrap_or("");
            let (kind, fallback) = match task.kind {
                Some(BackgroundTaskKind::Subagent) if origin == "delegated" => {
                    ("delegated", "Delegated task")
                }
                Some(BackgroundTaskKind::Subagent) => ("subagent", "Background agent"),
                Some(BackgroundTaskKind::Command) => ("command", "Background command"),
                Some(BackgroundTaskKind::Monitor) => ("monitor", "Background monitor"),
                _ => ("task", "Background task"),
            };
            let label = nonblank(agent.and_then(|agent| agent.title.as_ref()))
                .or_else(|| nonblank(task.description.as_ref()))
                .or_else(|| nonblank(task.command.as_ref()))
                .or_else(|| cmd_item.and_then(|c| nonblank(Some(&c.input))))
                .unwrap_or_else(|| fallback.into());
            let started_ms = agent
                .and_then(|a| a.started_at.as_ref())
                .or_else(|| cmd_item.and_then(|c| c.started_at.as_ref()))
                .map_or(0, |t| crate::app::millis_from_iso(t.as_str()));
            let updated_ms = agent
                .map(|a| iso_ms(Some(&a.updated_at)))
                .or_else(|| cmd_item.map(|c| iso_ms(Some(&c.updated_at))))
                .unwrap_or(0);
            let dur_ms = if started_ms > 0 && page_ms.max(updated_ms) > started_ms {
                page_ms.max(updated_ms) - started_ms
            } else {
                0
            };
            let (output, output_truncated) = cmd_item
                .and_then(|c| c.output.as_deref())
                .filter(|o| !o.is_empty())
                .map(bound_output)
                .map_or((None, false), |(s, t)| (Some(s), t));
            let has_native_id = agent
                .and_then(|a| a.native_task_ref.as_ref())
                .is_some_and(|r| r.native_id.is_some());
            let can_stop = agent.is_some_and(|a| {
                crate::subagents::can_stop_subagent(a.driver.as_str(), &a.status, has_native_id)
            }) || (origin == "delegated" && child.is_some());
            let child_str = child.map(|c| c.as_str().to_owned());
            let can_message = origin == "delegated"
                && child_str.as_deref().is_some_and(|cid| {
                    model
                        .thread_shell(cid)
                        .is_some_and(|s| !crate::subagents::is_read_only_subagent(s))
                });
            let tool_calls = agent.and_then(|a| a.tool_call_count).unwrap_or(0);
            let tokens = agent.map_or(0, |a| {
                a.input_tokens.unwrap_or(0)
                    + a.output_tokens.unwrap_or(0)
                    + a.cached_tokens.unwrap_or(0)
            });
            let stats_label = agent
                .map(|a| {
                    crate::subagents::subagent_meta_line(
                        a.model.as_deref().unwrap_or(""),
                        a.executed_model.as_deref(),
                        0,
                        tool_calls,
                        tokens,
                        a.estimated_cost_usd,
                    )
                })
                .unwrap_or_default();
            tasks.push(BackgroundTaskView {
                id,
                kind: kind.into(),
                label,
                status: status.into(),
                progress: nonblank(agent.and_then(|agent| agent.progress.as_ref()))
                    .or_else(|| nonblank(agent.and_then(|agent| agent.last_tool_label.as_ref()))),
                child_thread_id: child_str,
                item_id: cmd_item
                    .map(|c| c.id.as_str().to_owned())
                    .or_else(|| task.item_id.as_ref().map(|i| i.as_str().to_owned())),
                command: nonblank(task.command.as_ref())
                    .or_else(|| cmd_item.and_then(|c| nonblank(Some(&c.input)))),
                output,
                output_truncated,
                exit_code: cmd_item.and_then(|c| c.exit_code),
                started_ms,
                completed_ms: 0,
                duration_label: crate::subagents::format_duration(dur_ms),
                tool_calls,
                failed_steps: 0,
                stats_label,
                origin: origin.into(),
                can_stop,
                can_message,
                running: true,
                detached: task.awaited == Some(false),
            });
        }
    }

    // 2. All subagents on the thread (both running not in pending_background_tasks and finished).
    for agent in &thread.subagents {
        let aid = agent.id.as_str().to_owned();
        let child_id = agent
            .child_thread_id
            .as_ref()
            .map(|id| id.as_str().to_owned());
        if seen_subagents.contains(&aid)
            || child_id
                .as_deref()
                .is_some_and(|cid| seen_children.contains(cid))
        {
            continue;
        }
        seen_subagents.insert(aid.clone());
        if let Some(cid) = &child_id {
            seen_children.insert(cid.clone());
        }
        let running = matches!(
            agent.status,
            SubagentStatus::Running | SubagentStatus::Pending | SubagentStatus::Waiting
        );
        let started_ms = iso_ms(agent.started_at.as_ref());
        let completed_ms = if running {
            0
        } else {
            iso_ms(agent.completed_at.as_ref()).max(iso_ms(Some(&agent.updated_at)))
        };
        let end_ms = if running {
            page_ms.max(iso_ms(Some(&agent.updated_at)))
        } else {
            completed_ms
        };
        let dur_ms = if started_ms > 0 && end_ms > started_ms {
            end_ms - started_ms
        } else {
            0
        };
        let origin = if agent.remote_child.is_some() {
            "remote"
        } else if agent.origin == domovoi_model::typed::SubagentOrigin::AppOwned {
            "delegated"
        } else {
            "native"
        };
        let kind = if origin == "delegated" {
            "delegated"
        } else {
            "subagent"
        };
        let has_native_id = agent
            .native_task_ref
            .as_ref()
            .is_some_and(|r| r.native_id.is_some());
        let can_stop = running
            && (crate::subagents::can_stop_subagent(
                agent.driver.as_str(),
                &agent.status,
                has_native_id,
            ) || origin == "delegated");
        let can_message = origin == "delegated"
            && child_id.as_deref().is_some_and(|cid| {
                model
                    .thread_shell(cid)
                    .is_some_and(|s| !crate::subagents::is_read_only_subagent(s))
            });
        let tool_calls = agent.tool_call_count.unwrap_or(0);
        let tokens = agent.input_tokens.unwrap_or(0)
            + agent.output_tokens.unwrap_or(0)
            + agent.cached_tokens.unwrap_or(0);
        let stats_label = crate::subagents::subagent_meta_line(
            agent.model.as_deref().unwrap_or(""),
            agent.executed_model.as_deref(),
            0,
            tool_calls,
            tokens,
            agent.estimated_cost_usd,
        );
        let (output, output_truncated) = agent
            .result
            .as_deref()
            .filter(|r| !r.trim().is_empty())
            .map(bound_output)
            .map_or((None, false), |(s, t)| (Some(s), t));
        tasks.push(BackgroundTaskView {
            id: aid,
            kind: kind.into(),
            label: nonblank(agent.title.as_ref()).unwrap_or_else(|| {
                if origin == "delegated" {
                    "Delegated task".into()
                } else {
                    "Subagent".into()
                }
            }),
            status: agent.status.as_str().to_owned(),
            progress: if running {
                nonblank(agent.progress.as_ref())
                    .or_else(|| nonblank(agent.last_tool_label.as_ref()))
            } else {
                None
            },
            child_thread_id: child_id,
            item_id: None,
            command: None,
            output,
            output_truncated,
            exit_code: None,
            started_ms,
            completed_ms,
            duration_label: crate::subagents::format_duration(dur_ms),
            tool_calls,
            failed_steps: u32::from(agent.status == SubagentStatus::Failed),
            stats_label,
            origin: origin.into(),
            can_stop,
            can_message,
            running,
            detached: false,
        });
    }

    // 3. Delegated child shells not already represented by a `Subagent` entity.
    for shell in &model.threads {
        let is_delegate = shell
            .delegated_from
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|from| from.thread_id.as_str() == tid);
        let cid = shell.id.as_str().to_owned();
        if !is_delegate || !seen_children.insert(cid.clone()) {
            continue;
        }
        let sh_status = crate::replies::shell_status(shell);
        let running = matches!(sh_status, ShellStatus::Working | ShellStatus::Approval);
        let started_ms = crate::app::millis_from_iso(shell.created_at.as_str());
        let updated_ms = crate::app::millis_from_iso(shell.updated_at.as_str());
        let completed_ms = if running { 0 } else { updated_ms };
        let end_ms = if running {
            page_ms.max(updated_ms)
        } else {
            updated_ms
        };
        let dur_ms = if started_ms > 0 && end_ms > started_ms {
            end_ms - started_ms
        } else {
            0
        };
        let status = match sh_status {
            ShellStatus::Working => "running",
            ShellStatus::Approval => "waiting",
            ShellStatus::Failed => "failed",
            ShellStatus::Interrupted => "interrupted",
            _ => "completed",
        };
        let model_label =
            crate::present::model_label_of(model, &shell.model_selection).unwrap_or_default();
        tasks.push(BackgroundTaskView {
            id: cid.clone(),
            kind: "delegated".into(),
            label: if shell.title.trim().is_empty() {
                "Delegated task".into()
            } else {
                shell.title.clone()
            },
            status: status.into(),
            progress: if sh_status == ShellStatus::Approval {
                Some("Waiting for an answer".into())
            } else {
                None
            },
            child_thread_id: Some(cid),
            item_id: None,
            command: None,
            output: None,
            output_truncated: false,
            exit_code: None,
            started_ms,
            completed_ms,
            duration_label: crate::subagents::format_duration(dur_ms),
            tool_calls: 0,
            failed_steps: u32::from(status == "failed"),
            stats_label: model_label,
            origin: "delegated".into(),
            can_stop: running,
            can_message: true,
            running,
            detached: false,
        });
    }

    // 4. Finished background commands & monitors observed on this thread.
    let seen_bg = model.subagents.seen_background_items.get(tid);
    for item in &thread.turn_items {
        let TurnItem::CommandExecution(cmd) = item else {
            continue;
        };
        if seen_items.contains(cmd.id.as_str()) {
            continue;
        }
        let observed = cmd.monitor == Some(true)
            || seen_bg.is_some_and(|set| {
                set.contains(cmd.id.as_str())
                    || cmd
                        .native_item_ref
                        .as_ref()
                        .and_then(|r| r.native_id.as_deref())
                        .is_some_and(|nid| set.contains(nid))
            });
        if !observed {
            continue;
        }
        seen_items.insert(cmd.id.as_str().to_owned());
        let running = matches!(
            cmd.status,
            TurnItemStatus::Pending | TurnItemStatus::Running
        );
        let started_ms = iso_ms(cmd.started_at.as_ref());
        let completed_ms = if running {
            0
        } else {
            iso_ms(cmd.completed_at.as_ref()).max(iso_ms(Some(&cmd.updated_at)))
        };
        let end_ms = if running {
            page_ms.max(iso_ms(Some(&cmd.updated_at)))
        } else {
            completed_ms
        };
        let dur_ms = if started_ms > 0 && end_ms > started_ms {
            end_ms - started_ms
        } else {
            0
        };
        let status = match cmd.status {
            TurnItemStatus::Pending => "pending",
            TurnItemStatus::Running => "running",
            TurnItemStatus::Failed => "failed",
            TurnItemStatus::Interrupted => "interrupted",
            _ => {
                if cmd.exit_code.is_some_and(|c| c != 0) {
                    "failed"
                } else {
                    "completed"
                }
            }
        };
        let (output, output_truncated) = cmd
            .output
            .as_deref()
            .filter(|o| !o.is_empty())
            .map(bound_output)
            .map_or((None, false), |(s, t)| (Some(s), t));
        let kind = if cmd.monitor == Some(true) {
            "monitor"
        } else {
            "command"
        };
        let label = nonblank(cmd.title.as_ref())
            .or_else(|| {
                cmd.input
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| {
                if kind == "monitor" {
                    "Background monitor".into()
                } else {
                    "Background command".into()
                }
            });
        tasks.push(BackgroundTaskView {
            id: format!("cmd:{}", cmd.id.as_str()),
            kind: kind.into(),
            label,
            status: status.into(),
            progress: None,
            child_thread_id: None,
            item_id: Some(cmd.id.as_str().to_owned()),
            command: nonblank(Some(&cmd.input)),
            output,
            output_truncated,
            exit_code: cmd.exit_code,
            started_ms,
            completed_ms,
            duration_label: crate::subagents::format_duration(dur_ms),
            tool_calls: 0,
            failed_steps: u32::from(status == "failed"),
            stats_label: String::new(),
            origin: String::new(),
            can_stop: false,
            can_message: false,
            running,
            detached: true,
        });
    }

    // Apply non-destructive dismiss watermark ONLY to finished tasks.
    let mut dismissed_count = 0u32;
    if let Some(&before_ms) = model.subagents.dismissed_before.get(tid) {
        tasks.retain(|t| {
            if t.running {
                return true;
            }
            let ts = t.completed_ms.max(t.started_ms);
            if ts <= before_ms {
                dismissed_count += 1;
                false
            } else {
                true
            }
        });
    }

    // Running/waiting first, then finished newest-first.
    tasks.sort_by(|a, b| {
        let rank = |t: &BackgroundTaskView| match (t.running, t.status.as_str()) {
            (true, "waiting") => 0,
            (true, _) => 1,
            (false, "failed") => 2,
            (false, _) => 3,
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| {
                if a.running {
                    b.started_ms.cmp(&a.started_ms)
                } else {
                    b.completed_ms
                        .max(b.started_ms)
                        .cmp(&a.completed_ms.max(a.started_ms))
                }
            })
            .then_with(|| a.id.cmp(&b.id))
    });

    (tasks, dismissed_count)
}
