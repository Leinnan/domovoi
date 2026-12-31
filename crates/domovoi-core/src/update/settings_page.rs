//! `update`: The settings pages.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::LoadSettings { section } => match section.as_str() {
            "providers" => {
                let a = call(
                    model,
                    requests::server_refresh_providers(false),
                    Route::Command("Refresh providers".into()),
                );
                let b = call(
                    model,
                    requests::providers_failover_status(),
                    Route::FailoverStatus,
                );
                a.and(b).and(provider_setup_streams(model))
            }
            "projects" => {
                let ids: Vec<String> = model
                    .projects
                    .iter()
                    .filter(|p| !p.workspace_root.ends_with("/scratch"))
                    .map(|p| p.id.as_str().to_owned())
                    .collect();
                let mut cmd = crate::issues::load_trackers(model);
                for pid in ids {
                    cmd = cmd.and(call(
                        model,
                        requests::projects_index_status(&pid),
                        Route::ProjectIndex(pid),
                    ));
                }
                cmd.and(render())
            }
            "tools" => crate::agent_tools::load(model),
            "models" => {
                model.pages.models_loaded = true;
                model.pages.models_query.clear();
                call(
                    model,
                    requests::server_refresh_providers(false),
                    Route::Command("Refresh providers".into()),
                )
                .and(render())
            }
            "general" => call(
                model,
                requests::server_refresh_providers(false),
                Route::Command("Refresh providers".into()),
            ),
            "scheduled" => {
                model.pages.scheduled_choices_loaded = true;
                let sub = subscribe(
                    model,
                    requests::scheduled_tasks_subscribe(),
                    Route::ScheduledTasks,
                );
                let runs = call(
                    model,
                    requests::scheduled_tasks_list_runs(None, None),
                    Route::ScheduledRuns(None),
                );
                sub.and(runs).and(render())
            }
            "archived" => call(
                model,
                requests::orchestration_get_archived_shell_snapshot(),
                Route::Archived,
            ),
            "storage" => {
                let a = subscribe(
                    model,
                    requests::server_get_database_storage(),
                    Route::DatabaseStorage,
                );
                let b = subscribe(
                    model,
                    requests::server_get_storage_cleanup_report(),
                    Route::CleanupReport,
                );
                a.and(b)
            }
            "diagnostics" => {
                let a = call(
                    model,
                    requests::server_get_process_diagnostics(),
                    Route::Diagnostics,
                );
                let b = call(
                    model,
                    requests::server_get_host_resources(),
                    Route::HostResources,
                );
                a.and(b)
            }
            "access" => subscribe(model, requests::subscribe_auth_access(), Route::AuthAccess)
                .and(crate::environments::load_remote_access(model)),
            _ => render(),
        },
        Event::LoadModelServices => crate::services::load(model),
        ev @ (Event::DetectLocalModelServices
        | Event::StartDetectedServiceDraft { .. }
        | Event::StartServiceDraft { .. }
        | Event::EditServiceDraft { .. }
        | Event::SetServiceDraftModels { .. }
        | Event::AddDiscoveredServiceModels { .. }
        | Event::CancelServiceDraft
        | Event::SaveServiceDraft { .. }
        | Event::TestServiceDraft { .. }
        | Event::DiscoverServiceModels { .. }
        | Event::TestModelService { .. }
        | Event::SetDefaultModelService { .. }
        | Event::RefreshServiceBalance { .. }
        | Event::RefreshServiceUsage { .. }) => crate::services::event(model, ev),
        Event::RemoveModelService { id } => call(
            model,
            requests::model_service_remove(&id),
            Route::ModelServiceRemoved,
        ),
        Event::SetSettingBool { key, value } => setting_patch(model, &key, Typed::Switch(value)),
        Event::SetSettingText { key, value }
            if matches!(
                key.as_str(),
                crate::commit_draft::AGENT | crate::commit_draft::MODEL
            ) =>
        {
            crate::commit_draft::choose(model, &key, &value)
        }
        Event::SetSettingText { key, value } => {
            // A setting that shows a number takes one, if that is what was typed.
            let number = if settings::is_number(model, &key) {
                value.trim().parse::<i64>().ok()
            } else {
                None
            };
            setting_patch(
                model,
                &key,
                number.map_or(Typed::Text(value), Typed::Number),
            )
        }
        Event::RefreshProviders => call(
            model,
            requests::server_refresh_providers(true),
            Route::Command("Refresh providers".into()),
        ),
        Event::StartProviderSignIn {
            instance_id,
            method,
        } => {
            let watch = subscribe(
                model,
                requests::provider_auth_subscribe(&instance_id),
                Route::ProviderAuth(instance_id.clone()),
            );
            watch.and(call(
                model,
                requests::provider_auth_start(&instance_id, &method),
                Route::Command("Sign in".into()),
            ))
        }
        Event::OpenProviderSignInTerminal { instance_id } => {
            let Some(terminal) = model
                .pages
                .provider_auth
                .get(&instance_id)
                .and_then(|a| a.terminal_id.clone())
            else {
                return render();
            };
            model.route = "host-terminals".into();
            let catalog = crate::host_terminals::opened(model);
            catalog.and(crate::host_terminals::open_controlled(model, &terminal))
        }
        Event::SignOutProvider { instance_id } => call(
            model,
            requests::provider_auth_logout(&instance_id),
            Route::Command("Sign out".into()),
        ),
        Event::CompleteProviderSignIn {
            instance_id,
            callback_url,
        } => {
            let Some(flow) = model
                .pages
                .provider_auth
                .get(&instance_id)
                .filter(|a| a.busy())
                .and_then(|a| a.flow_id.clone())
            else {
                model.toast("error", "No sign-in is under way here. Start it again.");
                return render();
            };
            call(
                model,
                requests::provider_auth_complete(&instance_id, &flow, callback_url.trim()),
                Route::Command("Sign in".into()),
            )
        }
        Event::CancelProviderSignIn { instance_id } => {
            let Some(flow) = model
                .pages
                .provider_auth
                .get(&instance_id)
                .and_then(|a| a.flow_id.clone())
            else {
                return render();
            };
            call(
                model,
                requests::provider_auth_cancel(&instance_id, &flow),
                Route::Command("Cancel sign-in".into()),
            )
        }
        Event::InstallProvider { instance_id } => {
            let watch = subscribe(
                model,
                requests::provider_install_subscribe(&instance_id),
                Route::ProviderInstall(instance_id.clone()),
            );
            watch.and(call(
                model,
                requests::provider_install_start(&instance_id),
                Route::Command("Install".into()),
            ))
        }
        Event::CancelProviderInstall { instance_id } => {
            let Some(op) = model
                .pages
                .provider_install
                .get(&instance_id)
                .and_then(|i| i.operation_id.clone())
            else {
                return render();
            };
            call(
                model,
                requests::provider_install_cancel(&instance_id, &op),
                Route::Command("Cancel install".into()),
            )
        }
        Event::RemoveProviderInstall { instance_id } => call(
            model,
            requests::provider_install_remove(&instance_id),
            Route::Command("Remove runtime".into()),
        ),
        Event::SaveProviderInstance { edit } => {
            // A new instance is named after its driver, numbered past the ones there are.
            let id = if edit.instance_id.trim().is_empty() {
                let taken = |id: &str| {
                    model.providers.iter().any(|p| p.instance_id.as_str() == id)
                        || model
                            .settings
                            .as_ref()
                            .and_then(|s| s.provider_instances.as_ref())
                            .is_some_and(|i| i.contains_key(&ProviderInstanceId::from(id)))
                };
                (2..)
                    .map(|n| format!("{}-{n}", edit.driver))
                    .find(|id| !taken(id))
                    .unwrap_or_default()
            } else {
                edit.instance_id.clone()
            };
            let existing = model
                .settings
                .as_ref()
                .and_then(|s| s.provider_instances.as_ref())
                .and_then(|i| i.get(&ProviderInstanceId::from(id.as_str())));
            let request = requests::server_upsert_provider_instance(&id, &edit, existing);
            call(model, request, Route::Settings).and(call(
                model,
                requests::server_refresh_providers(true),
                Route::Command("Refresh providers".into()),
            ))
        }
        Event::RemoveProviderInstance { instance_id } => call(
            model,
            requests::server_remove_provider_instance(&instance_id),
            Route::Settings,
        ),
        // The server reads the instance's status again itself and sends it.
        Event::SetProviderEnabled {
            instance_id,
            enabled,
        } => set_provider_switch(model, &instance_id, "enabled", enabled),
        Event::SetProviderSessionImport {
            instance_id,
            enabled,
        } => set_provider_switch(model, &instance_id, "importSessions", enabled),
        Event::CountImportedSessions { instance_id } => {
            let imported = model
                .pages
                .provider_imported
                .entry(instance_id.clone())
                .or_default();
            *imported = crate::model::ImportedSessions {
                busy: true,
                ..Default::default()
            };
            call(
                model,
                requests::agent_sessions_remove_imported(&instance_id, false, true),
                Route::ImportedCounted(instance_id),
            )
            .and(render())
        }
        Event::DismissImportedSessions { instance_id } => {
            model.pages.provider_imported.remove(&instance_id);
            render()
        }
        Event::RemoveImportedSessions {
            instance_id,
            include_continued,
        } => {
            model
                .pages
                .provider_imported
                .entry(instance_id.clone())
                .or_default()
                .busy = true;
            call(
                model,
                requests::agent_sessions_remove_imported(&instance_id, include_continued, false),
                Route::ImportedRemoved(instance_id),
            )
            .and(render())
        }
        Event::RunStorageCleanup => {
            model.pages.storage_busy = true;
            call(
                model,
                requests::server_run_storage_cleanup(),
                Route::Command("Storage cleanup".into()),
            )
            .and(render())
        }
        Event::ReclaimDatabase => {
            model.pages.storage_busy = true;
            call(
                model,
                requests::server_reclaim_database_space(),
                Route::Command("Reclaim space".into()),
            )
            .and(render())
        }
        Event::SetScheduledEnabled { id, enabled } => call(
            model,
            requests::scheduled_tasks_set_enabled(&id.into(), enabled),
            Route::Command("Scheduled task".into()),
        ),
        Event::RunScheduledNow { id } => call(
            model,
            requests::scheduled_tasks_run_now(&id.as_str().into()),
            Route::ScheduledRunNow(id),
        ),
        Event::DeleteScheduled { id } => call(
            model,
            requests::scheduled_tasks_delete(&id.into()),
            Route::Command("Delete task".into()),
        ),
        Event::CreateScheduled {
            name,
            prompt,
            project_id,
            interval_minutes,
        } => {
            let Some(opt) = current_model(model) else {
                model.toast("error", "No provider is ready.");
                return render();
            };
            let task = NewScheduledTask {
                title: &name,
                prompt: &prompt,
                schedule: &ScheduledTaskSchedule::Interval(IntervalSchedule {
                    every_ms: interval_minutes.max(1) as u64 * 60_000,
                }),
                project: &project_id.into(),
                model_selection: &model_selection(model, &opt),
                runtime_mode: &RuntimeMode::from(composer_runtime_mode(model).as_str()),
            };
            call(
                model,
                requests::scheduled_tasks_upsert(task),
                Route::Command("Create task".into()),
            )
        }
        Event::Bots { action } => crate::bots::act(model, action),
        Event::SaveScheduled { task } => {
            // No editor has fields for an event's settings: an edit of one
            // keeps its schedule.
            let event = model
                .pages
                .scheduled
                .iter()
                .filter(|_| task.schedule_kind == "event")
                .find(|t| t.id.as_str() == task.id)
                .map(|t| t.schedule.clone())
                .filter(|s| matches!(s, ScheduledTaskSchedule::Event(_)));
            let Some(schedule) = event.or_else(|| edited_schedule(&task)) else {
                model.toast("error", "That schedule is not complete.");
                return render();
            };
            // The editor has no webhook fields: an edit keeps the stored
            // signature (the server keeps its secret), delivery age, dedupe and filters.
            let schedule = kept_webhook(schedule, &task.id, &model.pages.scheduled);
            let bot = crate::bots::find(model, &task.bot_id);
            let selection = if let (true, Some(bot)) = (task.model.is_empty(), bot) {
                bot.model_selection.clone()
            } else if task.model.is_empty() {
                let Some(opt) = current_model(model) else {
                    model.toast("error", "No provider is ready.");
                    return render();
                };
                model_selection(model, &opt)
            } else {
                ModelSelection {
                    instance_id: task.model_instance.as_str().into(),
                    model: task.model.clone(),
                    options: None,
                    model_service: None,
                }
            };
            let runtime = if task.runtime_mode.is_empty() {
                bot.map_or_else(
                    || composer_runtime_mode(model),
                    |bot| bot.runtime_mode.as_str().to_owned(),
                )
            } else {
                task.runtime_mode.clone()
            };
            let interaction = if task.interaction_mode == "plan" {
                InteractionMode::Plan
            } else {
                InteractionMode::Default
            };
            let workspace = if task.workspace == "worktree" && !task.base_branch.is_empty() {
                WorkspaceStrategy::Worktree {
                    base_ref: task.base_branch.clone(),
                    branch: None,
                    start_from_origin: None,
                }
            } else {
                WorkspaceStrategy::Root { branch: None }
            };
            // One thread without one chosen: the server binds the thread its first run starts.
            let one_thread = matches!(task.thread_mode.as_str(), "continue" | "fresh_session");
            let bound = one_thread && !task.thread_id.is_empty();
            let edited = EditedScheduledTask {
                id: (!task.id.is_empty()).then_some(task.id.as_str()),
                title: &task.name,
                prompt: &task.prompt,
                enabled: task.enabled,
                schedule: &schedule,
                project: &task.project_id.as_str().into(),
                thread_mode: if one_thread {
                    &task.thread_mode
                } else {
                    "new_thread"
                },
                thread_id: bound.then_some(task.thread_id.as_str()),
                workspace: &workspace,
                model_selection: &selection,
                runtime_mode: &RuntimeMode::from(runtime.as_str()),
                interaction_mode: &interaction,
                may_use_plan: task.may_use_plan,
                bot_id: &task.bot_id,
                precheck_command: &task.precheck_command,
                results_to: &task.results_to,
            };
            let label = if task.id.is_empty() {
                "Create task"
            } else {
                "Save task"
            };
            call(
                model,
                requests::scheduled_tasks_save(edited),
                Route::Command(label.into()),
            )
        }
        Event::TrustFolder { path } => call(
            model,
            requests::git_trust_folder(&path),
            Route::TrustFolder(path),
        ),
        Event::RotateWebhookToken { id } => call(
            model,
            requests::scheduled_tasks_rotate_webhook_token(&id.into()),
            Route::Command("New webhook URL".into()),
        ),
        // No task: the open runs close.
        Event::LoadScheduledRuns { id } if id.is_empty() => {
            model.pages.scheduled_runs = None;
            render()
        }
        Event::LoadScheduledRuns { id } => {
            model.pages.scheduled_runs = Some((id.clone(), vec![]));
            call(
                model,
                requests::scheduled_tasks_list_runs(Some(&id), None),
                Route::ScheduledRuns(Some(id)),
            )
            .and(render())
        }
        Event::LoadWebhookDeliveries { id } => {
            model.pages.webhook_deliveries = Some((id.clone(), vec![]));
            call(
                model,
                requests::scheduled_tasks_list_webhook_deliveries(&id.as_str().into()),
                Route::WebhookDeliveries(id),
            )
            .and(render())
        }
        Event::LoadWebhookDelivery { delivery_id, .. } if delivery_id.is_empty() => {
            model.pages.webhook_delivery = None;
            render()
        }
        Event::LoadWebhookDelivery { id, delivery_id } => {
            model.pages.webhook_delivery = Some((delivery_id.clone(), String::new()));
            call(
                model,
                requests::scheduled_tasks_get_webhook_delivery(&id, &delivery_id),
                Route::WebhookDelivery(delivery_id),
            )
            .and(render())
        }
        Event::RemoveKeybinding {
            command,
            shortcut,
            condition,
        } => {
            let when = (!condition.is_empty()).then_some(condition.as_str());
            call(
                model,
                requests::server_remove_keybinding(&shortcut, &command, when),
                Route::Keybindings,
            )
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

/// `SetProviderEnabled` / `SetProviderSessionImport`: one switch of a
/// provider instance, written to the server's settings.
fn set_provider_switch(model: &mut Model, instance_id: &str, switch: &str, on: bool) -> Cmd {
    let id = ProviderInstanceId::from(instance_id);
    let driver = model
        .providers
        .iter()
        .find(|p| p.instance_id == id)
        .map_or(instance_id, |p| p.driver.as_str())
        .to_owned();
    let existing = model
        .settings
        .as_ref()
        .and_then(|s| s.provider_instances.as_ref())
        .and_then(|i| i.get(&id));
    let request = requests::server_set_provider_switch(instance_id, &driver, switch, on, existing);
    let saved = call(model, request, Route::Settings);
    // Switched on: the server looks at its CLI when asked, and sends what it finds.
    if switch == "enabled" && on {
        return saved.and(call(
            model,
            requests::server_refresh_provider(instance_id),
            Route::Command("Refresh providers".into()),
        ));
    }
    saved
}

/// The sign-in and install streams of the providers that offer them (the
/// providers page shows them).
fn provider_setup_streams(model: &mut Model) -> Command<Effect, Event> {
    let mut cmds = vec![];
    let setups: Vec<(String, bool, bool)> = model
        .providers
        .iter()
        .filter_map(|p| {
            p.setup.as_ref().map(|s| {
                (
                    p.instance_id.as_str().to_owned(),
                    s.can_authenticate,
                    s.can_install,
                )
            })
        })
        .collect();
    for (id, auth, install) in setups {
        if auth {
            cmds.push(subscribe(
                model,
                requests::provider_auth_subscribe(&id),
                Route::ProviderAuth(id.clone()),
            ));
        }
        if install {
            cmds.push(subscribe(
                model,
                requests::provider_install_subscribe(&id),
                Route::ProviderInstall(id.clone()),
            ));
        }
    }
    Command::all(cmds)
}

/// Shown at once, confirmed by the server's answer, undone if it refuses.
fn setting_patch(model: &mut Model, key: &str, typed: Typed) -> Cmd {
    // As the settings record holds it, where it can.
    let patch = match settings::patch(key, &typed) {
        Some(settings) => requests::server_update_settings(SettingsPatch::Settings(&settings)),
        None => requests::server_update_settings(SettingsPatch::AsTyped { key, value: &typed }),
    };
    settings_change(model, patch, |model| settings::show(model, key, typed))
}
