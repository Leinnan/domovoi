//! `update`: The open thread and what is done to it.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::Respond {
            request_id,
            decision,
        } => {
            let Some(tid) = request_thread(model, &request_id) else {
                return Command::done();
            };
            dispatch(
                model,
                respond(&tid, &request_id, &decision, None),
                "Respond",
            )
        }
        Event::RespondUserInput {
            request_id,
            answers,
        } => {
            let Some(tid) = request_thread(model, &request_id) else {
                return Command::done();
            };
            let answers = answers
                .into_iter()
                .filter(|a| !a.values.is_empty())
                .map(|a| (a.question_id, a.values))
                .collect();
            dispatch(
                model,
                respond(&tid, &request_id, "accept", Some(answers)),
                "Answer",
            )
        }
        Event::DismissUserInput { request_id } => {
            let Some(tid) = request_thread(model, &request_id) else {
                return Command::done();
            };
            dispatch(
                model,
                ThreadUserInputDismiss {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    request_id: request_id.into(),
                },
                "Skip question",
            )
        }
        Event::AnswerSecret { item_id, value } => {
            if value.trim().is_empty() {
                return Command::done();
            }
            answer_secret(model, item_id, requests::SecretAnswer::Save(&value))
        }
        Event::DeclineSecret { item_id } => {
            answer_secret(model, item_id, requests::SecretAnswer::Decline)
        }
        Event::Interrupt => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            model.composer.stop_asked_ms = model.now_ms;
            model.composer.stop_asked_run = model
                .thread_shell(&tid)
                .and_then(|t| t.active_run_id.as_ref())
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default();
            dispatch(
                model,
                ThreadStop {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    reason: None,
                    stop_delegated_tasks: None,
                },
                "Stop",
            )
        }
        Event::Steer => {
            model.composer.steer_next = true;
            let cmd = send_message(model);
            if !model.composer.sending && model.composer.pending_send.is_none() {
                model.composer.steer_next = false;
            }
            cmd
        }
        Event::CancelQueued { run_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            dispatch(
                model,
                QueuedRunCancel {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    run_id: run_id.into(),
                },
                "Remove queued message",
            )
        }
        Event::EditQueued { run_id, text } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            if text.trim().is_empty() {
                return dispatch(
                    model,
                    QueuedRunCancel {
                        command_id: command_id(),
                        thread_id: tid.into(),
                        run_id: run_id.into(),
                    },
                    "Remove queued message",
                );
            }
            let edit = QueuedRunEdit {
                context: None,
                command_id: command_id(),
                thread_id: tid.into(),
                run_id: run_id.into(),
                text: text.trim().to_owned(),
                attachments: None,
            };
            dispatch(model, edit, "Edit queued message")
        }
        Event::SteerQueued { run_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(target) = model
                .thread_shell(&tid)
                .and_then(|t| steerable_run(model, t))
            else {
                return Command::done();
            };
            let promote = QueuedMessagePromoteToSteer {
                command_id: command_id(),
                thread_id: tid.into(),
                queued_run_id: run_id.into(),
                target_run_id: target.into(),
            };
            dispatch(model, promote, "Send now")
        }
        Event::MoveQueued { run_id, delta } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(page) = crate::present::queued_order(model) else {
                return Command::done();
            };
            let Some(at) = page.iter().position(|r| *r == run_id) else {
                return Command::done();
            };
            let rest: Vec<&String> = page.iter().filter(|r| **r != run_id).collect();
            let to = (at as i64 + delta as i64).clamp(0, rest.len() as i64) as usize;
            if to == at {
                return Command::done();
            }
            let before_run_id = rest.get(to).map(|r| RunId::from(r.as_str()));
            dispatch(
                model,
                QueuedRunReorder {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    run_id: run_id.into(),
                    before_run_id,
                },
                "Move queued message",
            )
        }
        Event::ResumeQueue => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            dispatch(
                model,
                QueueResume {
                    command_id: command_id(),
                    thread_id: tid.into(),
                },
                "Resume queue",
            )
        }
        Event::ContinueInClaudeCode => {
            let Some(thread) = model.selected_thread.clone() else {
                return Command::done();
            };
            model.panel.opening_claude_code = true;
            call(
                model,
                requests::continue_in_claude_code(&thread),
                Route::ClaudeCodeOpened(thread),
            )
        }
        Event::ForkThread { thread_id } => {
            let target = uuid();
            model.open_when_created = Some(target.clone());
            let title = model
                .thread_shell(&thread_id)
                .map(|t| format!("{} (fork)", t.title));
            let fork = ThreadFork {
                created_by: Actor::User,
                creation_source: CreationSource::Web,
                command_id: command_id(),
                source_thread_id: thread_id.into(),
                target_thread_id: target.into(),
                source_point: ForkSourcePoint::LatestStable,
                title,
                side_chat: None,
                interaction_mode: None,
                created_at: Some(now(model)),
            };
            dispatch(model, fork, "Fork thread")
        }
        Event::ForkFromItem { item_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(run_id) = model
                .thread
                .as_ref()
                .and_then(|t| t.turn_items.get(item_id.as_str()))
                .and_then(|item| item.run_id().cloned())
            else {
                return Command::done();
            };
            let target = uuid();
            model.open_when_created = Some(target.clone());
            let title = model
                .thread_shell(&tid)
                .map(|t| format!("{} (fork)", t.title));
            let fork = ThreadFork {
                created_by: Actor::User,
                creation_source: CreationSource::Web,
                command_id: command_id(),
                source_thread_id: tid.into(),
                target_thread_id: target.into(),
                source_point: ForkSourcePoint::Run { run_id },
                title,
                side_chat: None,
                interaction_mode: None,
                created_at: Some(now(model)),
            };
            dispatch(model, fork, "Fork thread")
        }
        Event::AskInSideChat {
            item_id,
            quote,
            question,
        } => crate::side_chat::ask(model, item_id, quote, question),
        Event::OpenSideChat { thread_id } => crate::side_chat::open(model, thread_id),
        Event::CloseSideChat => crate::side_chat::close(model),
        Event::DeleteSideChat => crate::side_chat::delete(model),
        Event::SetSideChatDraft { text } => crate::side_chat::set_draft(model, text),
        Event::ClearSideChatQuote => crate::side_chat::clear_quote(model),
        Event::SendSideChat => crate::side_chat::send(model),
        Event::StopSideChat => crate::side_chat::stop(model),
        Event::SetSideChatInteractionMode { mode } => {
            crate::side_chat::set_interaction_mode(model, mode)
        }
        Event::AddSideChatToChat => crate::side_chat::add_to_chat(model),
        Event::LoadEarlierSideChat => crate::side_chat::load_earlier(model),
        Event::MergeBack => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(parent) = model
                .thread_shell(&tid)
                .and_then(|t| t.lineage.parent_thread_id.as_ref())
                .map(|parent| parent.as_str().to_owned())
            else {
                return Command::done();
            };
            let merge = ThreadMergeBack {
                created_by: Actor::User,
                creation_source: CreationSource::Web,
                command_id: command_id(),
                source_thread_id: tid.into(),
                target_thread_id: parent.into(),
                source_point: ForkSourcePoint::LatestStable,
                created_at: Some(now(model)),
            };
            model.toast(
                "success",
                "The fork's work goes to the original thread with your next message there.",
            );
            dispatch(model, merge, "Merge back")
        }
        Event::StopDelegate { thread_id } => dispatch(
            model,
            ThreadStop {
                command_id: command_id(),
                thread_id: thread_id.into(),
                reason: Some("Stopped from the thread that delegated it.".into()),
                stop_delegated_tasks: None,
            },
            "Stop delegated task",
        ),
        Event::StopAllDelegates => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let targets: Vec<String> = model
                .threads
                .iter()
                .filter(|t| {
                    t.delegated_from
                        .as_ref()
                        .and_then(Option::as_ref)
                        .is_some_and(|from| from.thread_id.as_str() == tid.as_str())
                        && matches!(
                            crate::replies::shell_status(t),
                            domovoi_model::typed::ShellStatus::Working
                                | domovoi_model::typed::ShellStatus::Approval
                        )
                })
                .map(|t| t.id.as_str().to_owned())
                .collect();
            let mut cmds = Vec::new();
            for target in targets {
                cmds.push(dispatch(
                    model,
                    ThreadStop {
                        command_id: command_id(),
                        thread_id: target.into(),
                        reason: Some("Stopped all delegated tasks.".into()),
                        stop_delegated_tasks: None,
                    },
                    "Stop delegated task",
                ));
            }
            if cmds.is_empty() {
                Command::done()
            } else {
                Command::all(cmds)
            }
        }
        Event::LoadThreadFamily => crate::subagents::load_family(model).and(render()),
        Event::LoadNativeChildWork => crate::subagents::load_native_child_work(model).and(render()),
        Event::QuoteSubagentResult { title, text } => {
            let snippet: String = text.trim().chars().take(400).collect();
            let quote = format!("> **{title}**\n> {}\n\n", snippet.replace('\n', "\n> "));
            let key = model.draft_key();
            let entry = model.composer.drafts.entry(key).or_default();
            let existing = entry.trim_end();
            *entry = if existing.is_empty() {
                quote
            } else {
                format!("{existing}\n\n{quote}")
            };
            render()
        }
        Event::SetSideThreadOpenTarget { target } => {
            let target = if target == "main" { "main" } else { "panel" };
            model.subagents.side_thread_open_target = target.to_owned();
            let save = crate::environments::store(crate::store::StoreOperation::Save {
                key: crate::subagents::KEY_SIDE_THREAD_OPEN_TARGET.into(),
                value: target.to_owned(),
            });
            save.and(render())
        }
        Event::RespondChildRequest {
            thread_id,
            request_id,
            decision,
        } => {
            let cmd = respond(&thread_id, &request_id, &decision, None);
            dispatch(model, cmd, "Answer child request")
        }
        Event::StopSubagent { subagent_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            // A row's id is its turn item's; the subagent is the item's.
            let item = model
                .thread
                .as_ref()
                .and_then(|thread| thread.turn_items.get(subagent_id.as_str()));
            // A delegated task's row stops its child thread.
            if let Some(TurnItem::DynamicTool(tool)) = item
                && let Some(child) = crate::present::delegated_child(tool)
            {
                return update(Event::StopDelegate { thread_id: child }, model);
            }
            let run = item.and_then(TurnItem::run_id).cloned();
            let id = match item {
                Some(TurnItem::Subagent(of)) => of.subagent_id.as_str().to_owned(),
                _ => subagent_id,
            };
            // The run is the row's, where the row is held and names one.
            dispatch(
                model,
                SubagentStop {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    run_id: run,
                    subagent_id: id.into(),
                },
                "Stop subagent",
            )
        }
        Event::OpenTasksPanel => {
            if model.tasks_tab_availability() == crate::client::TabAvailability::Absent {
                return render();
            }
            model.panel.open = true;
            model.panel.tab = crate::client::PanelTab::Agents;
            render()
        }
        Event::InspectBackgroundTask { task_id, thread_id } => {
            crate::task_inspector::open(model, task_id, thread_id)
        }
        Event::CloseTaskInspector => crate::task_inspector::close(model),
        Event::SetTaskInspectorDraft { text } => crate::task_inspector::set_draft(model, text),
        Event::SendTaskInspectorMessage => crate::task_inspector::send(model),
        Event::StopBackgroundTask {
            id,
            kind,
            child_thread_id,
        } => {
            if kind == "delegated"
                && let Some(thread_id) = child_thread_id.filter(|s| !s.is_empty())
            {
                return update(Event::StopDelegate { thread_id }, model);
            }
            if matches!(kind.as_str(), "subagent" | "delegated") {
                return update(Event::StopSubagent { subagent_id: id }, model);
            }
            Command::done()
        }
        Event::ClearFinishedBackgroundTasks => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let max_ms = model
                .held_thread(&tid)
                .map(|thread| {
                    let (tasks, _) = crate::present::background_tasks(model, &tid, thread);
                    tasks
                        .iter()
                        .filter(|t| !t.running)
                        .map(|t| t.completed_ms.max(t.started_ms))
                        .max()
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            let watermark = max_ms.max(model.page_ms).max(1);
            model.subagents.dismissed_before.insert(tid, watermark);
            let saved = serde_json::to_string(&model.subagents.dismissed_before)
                .unwrap_or_else(|_| "{}".into());
            crate::environments::store(crate::store::StoreOperation::Save {
                key: crate::subagents::KEY_DISMISSED_TASKS.into(),
                value: saved,
            })
            .and(render())
        }
        Event::RestoreDismissedBackgroundTasks => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            model.subagents.dismissed_before.remove(&tid);
            let saved = serde_json::to_string(&model.subagents.dismissed_before)
                .unwrap_or_else(|_| "{}".into());
            crate::environments::store(crate::store::StoreOperation::Save {
                key: crate::subagents::KEY_DISMISSED_TASKS.into(),
                value: saved,
            })
            .and(render())
        }
        Event::ImplementPlan { plan_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let mut cmds = vec![];
            // Out of plan mode, or the agent would only plan again.
            if composer_interaction_mode(model) == "plan" {
                let leave = ThreadInteractionModeSet {
                    command_id: command_id(),
                    thread_id: tid.as_str().into(),
                    interaction_mode: InteractionMode::Default,
                };
                cmds.push(dispatch(model, leave, "Change mode"));
            }
            let implement = MessageDispatch {
                model_selection: current_model(model).map(|opt| model_selection(model, &opt)),
                source_plan_ref: Some(SourcePlanRef {
                    thread_id: tid.as_str().into(),
                    plan_id: plan_id.into(),
                }),
                ..MessageDispatch::new(
                    command_id(),
                    tid.as_str(),
                    uuid(),
                    "Implement the plan.",
                    Actor::User,
                    CreationSource::Web,
                )
            };
            cmds.push(dispatch(model, implement, "Implement plan"));
            Command::all(cmds).and(render())
        }
        Event::SavePlan { item_id, path } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(cwd) = model.thread_cwd(&tid) else {
                model.toast("error", "This thread has no folder to save to.");
                return render();
            };
            let markdown = model
                .thread
                .as_ref()
                .and_then(|t| t.turn_items.get(item_id.as_str()))
                .and_then(|item| match item {
                    TurnItem::ProposedPlan(plan) => Some(plan.markdown.clone()),
                    _ => None,
                });
            let Some(markdown) = markdown else {
                return Command::done();
            };
            let path = match path.trim().trim_start_matches('/') {
                "" => plan_file_name(&markdown),
                given => given.to_owned(),
            };
            let request = requests::projects_write_file(&cwd, &path, &markdown, None);
            call(model, request, Route::Command("Save plan".into()))
        }
        Event::Compact => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let compact = MessageDispatch {
                model_selection: current_model(model).map(|opt| model_selection(model, &opt)),
                ..MessageDispatch::new(
                    command_id(),
                    tid.as_str(),
                    uuid(),
                    "/compact",
                    Actor::User,
                    CreationSource::Web,
                )
            };
            dispatch(model, compact, "Compact context").and(render())
        }
        Event::InspectOpenCodeContext => crate::opencode::inspect(model).and(render()),
        Event::CloseOpenCodeContext => {
            crate::opencode::close_inspector(model);
            render()
        }
        Event::RegenerateTitle { thread_id } => {
            let regenerate = ThreadMetadataUpdate {
                command_id: command_id(),
                thread_id: thread_id.into(),
                title: None,
                regenerate_title: Some(true),
                branch: None,
                worktree_path: None,
                expected_worktree_path: None,
                expected_branch: None,
                expected_empty: None,
                limit_recovery: None,
                linked_pull_request: None,
            };
            dispatch(model, regenerate, "Rename thread")
        }
        Event::Revert { checkpoint_id } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let scope = model
                .thread
                .as_ref()
                .and_then(|s| {
                    crate::present::checkpoints(s)
                        .into_iter()
                        .find(|c| c.id == checkpoint_id)
                })
                .map(|c| c.scope_id)
                .unwrap_or_default();
            let rollback = CheckpointRollback {
                restore_files: Some(true),
                command_id: command_id(),
                thread_id: tid.into(),
                scope_id: scope.into(),
                checkpoint_id: checkpoint_id.into(),
            };
            dispatch(model, rollback, "Revert")
        }
        Event::ForgetThreadPermissions { thread_id } => call(
            model,
            requests::orchestration_forget_thread_permissions(&thread_id),
            Route::ThreadPermissionsForgotten,
        ),
        Event::SetThreadRuntimeMode { thread_id, mode } => dispatch(
            model,
            ThreadRuntimeModeSet {
                command_id: command_id(),
                thread_id: thread_id.into(),
                runtime_mode: mode.as_str().into(),
            },
            "Change permissions",
        ),
        Event::SetRuntimeMode { mode } => match model.selected_thread.clone() {
            Some(tid) => dispatch(
                model,
                ThreadRuntimeModeSet {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    runtime_mode: mode.as_str().into(),
                },
                "Change permissions",
            ),
            None => {
                model.composer.runtime_mode = mode.into();
                render()
            }
        },
        Event::SetInteractionMode { mode } => match model.selected_thread.clone() {
            Some(tid) => dispatch(
                model,
                ThreadInteractionModeSet {
                    command_id: command_id(),
                    thread_id: tid.into(),
                    interaction_mode: mode.as_str().into(),
                },
                "Change mode",
            ),
            None => {
                model.composer.interaction_mode = mode.into();
                render()
            }
        },
        Event::FindInThread { query } => {
            model.find.open = true;
            model.find.query = query.clone();
            model.find.revision += 1;
            if query.trim().is_empty() {
                model.find.result = None;
                return render();
            }
            let Some(tid) = model.selected_thread.clone() else {
                return render();
            };
            let rev = model.find.revision;
            call(
                model,
                requests::orchestration_search_thread(&tid.into(), &query, None),
                Route::FindInThread(rev),
            )
            .and(render())
        }
        Event::FindNext { forward } => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let Some(found) = model
                .find
                .result
                .as_ref()
                .filter(|found| found.total_matches > 0)
            else {
                return Command::done();
            };
            let step = FindStep {
                forward,
                from: found.active_match.as_ref(),
            };
            let request =
                requests::orchestration_search_thread(&tid.into(), &model.find.query, Some(step));
            model.find.revision += 1;
            let rev = model.find.revision;
            call(model, request, Route::FindInThread(rev))
        }
        Event::CloseFind => {
            model.find = Default::default();
            render()
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

/// The thread that asked `request_id`: the open one, when what it holds is
/// its own and has the request. An answer goes to no other: a card tapped as
/// the page moved to another thread is not that thread's to answer.
fn request_thread(model: &Model, request_id: &str) -> Option<String> {
    let tid = model.selected_thread.as_deref()?;
    if model
        .held_thread(tid)
        .is_some_and(|t| t.runtime_requests.get(request_id).is_some())
    {
        return Some(tid.to_owned());
    }
    // Or the side chat beside it, when it holds the request.
    let side = model.side_chat.as_ref().filter(|s| s.parent_id == tid)?;
    let thread = side
        .thread
        .as_ref()
        .filter(|t| side.thread_id.as_deref() == Some(t.record.id.as_str()))?;
    thread.runtime_requests.get(request_id)?;
    Some(thread.record.id.as_str().to_owned())
}

/// Answers a secret request of the open thread, once: unlike a command it
/// waits in no outbox (that would keep the value), so with no connection it
/// is not sent and the card stays to answer again.
fn answer_secret(model: &mut Model, item_id: String, answer: requests::SecretAnswer) -> Cmd {
    let Some(tid) = model.selected_thread.clone() else {
        return Command::done();
    };
    let pending = model.held_thread(&tid).and_then(|t| t.turn_items.get(item_id.as_str())).is_some_and(|item| {
        matches!(item, TurnItem::SecretRequest(asked) if asked.secret_status == typed::SecretRequestStatus::Pending)
    });
    if !pending || model.secrets_answering.contains(&item_id) {
        return Command::done();
    }
    if model.connection != Connection::Connected {
        model.toast(
            "error",
            "Secret: not connected to the server. Try again once it's back.",
        );
        return render();
    }
    let saved = matches!(answer, requests::SecretAnswer::Save(_));
    let request = requests::secrets_answer_request(&ThreadId::from(tid), &item_id, answer);
    model.secrets_answering.insert(item_id.clone());
    Command::all([
        call(model, request, Route::SecretAnswer { item_id, saved }),
        render(),
    ])
}
