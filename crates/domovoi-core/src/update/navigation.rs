//! `update`: Routes, the sidebar and what is listed in it.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::SelectThread { thread_id } => select_thread(model, thread_id),
        Event::SelectThreadForPresentation { thread_id } => {
            select_thread_for_presentation(model, thread_id)
        }
        Event::ThreadTranscriptPresented { thread_id } => {
            if model.route == "thread" && model.selected_thread.as_deref() == Some(&thread_id) {
                let mut cmds = Vec::new();
                if model.defer_artifact_presence {
                    model.defer_artifact_presence = false;
                    cmds.push(crate::gallery::ensure_presence(model));
                }
                if model.pending_thread_visit.as_deref() == Some(&thread_id) {
                    model.pending_thread_visit = None;
                    cmds.push(dispatch_thread_visit(model, &thread_id));
                }
                if model.defer_artifact_history {
                    model.defer_artifact_history = false;
                    cmds.push(load_panel_tab(model).and(render()));
                }
                Command::all(cmds)
            } else {
                Command::done()
            }
        }
        Event::NewThread { project_id } => start_new_thread(model, project_id),
        Event::ShowRoute { route } => {
            model.composer.issue_picker = None;
            let folder = crate::bots::page_folder(model);
            model.route = route.as_str().into();
            // Away from a bot's page, the tools are the open thread's again.
            let returned = if folder.is_some() && route != "bots" {
                refresh_context(model)
            } else {
                Command::done()
            };
            if route != "thread" {
                model.defer_artifact_history = false;
                model.defer_artifact_presence = false;
                model.pending_thread_visit = None;
            }
            let navigated = match route.as_str() {
                "issues" => {
                    let current = crate::issues::project(model);
                    let project = model
                        .pages
                        .prs_project
                        .clone()
                        .filter(|id| !id.is_empty())
                        .or_else(|| current.clone())
                        .or_else(|| model.selected_project.clone());
                    match project {
                        Some(project_id) if current.as_ref() != Some(&project_id) => {
                            update(Event::LoadIssues { project_id }, model)
                        }
                        _ => render(),
                    }
                }
                "pull-requests" => update(Event::LoadPullRequests, model),
                "bots" => crate::bots::act(model, crate::bots::BotAction::Show),
                "limits" => update(Event::LoadLimits, model),
                "usage" => update(
                    Event::LoadUsage {
                        days: if model.pages.usage_days == 0 {
                            7
                        } else {
                            model.pages.usage_days
                        },
                    },
                    model,
                ),
                _ => render(),
            };
            navigated
                .and(returned)
                .and(crate::prompt_suggestions::ensure(model))
        }
        Event::ToggleProject { project_id } => {
            let collapsed = &mut model.sidebar_layout.collapsed_projects;
            if !collapsed.remove(&project_id) {
                collapsed.insert(project_id);
            }
            save_sidebar_layout(model).and(render())
        }
        Event::SetSidebarGrouping { grouping } => {
            let Some(grouping) = crate::sidebar::Grouping::parse(&grouping) else {
                return Command::done();
            };
            model.sidebar_layout.grouping = grouping;
            save_sidebar_layout(model).and(render())
        }
        Event::ToggleSection { section } => {
            let Some(section) = crate::sidebar::Section::parse(&section) else {
                return Command::done();
            };
            let collapsed = &mut model.sidebar_layout.collapsed_sections;
            if !collapsed.remove(&section) {
                collapsed.insert(section);
            }
            save_sidebar_layout(model).and(render())
        }
        Event::ShowAllInSection { section } => {
            let Some(section) = crate::sidebar::Section::parse(&section) else {
                return Command::done();
            };
            if !model.show_all_sections.remove(&section) {
                model.show_all_sections.insert(section);
            }
            render()
        }
        Event::SidebarLayoutLoaded { value } => {
            // A layout saved by another version that does not read keeps the default.
            if let Some(layout) = value.and_then(|v| serde_json::from_str(&v).ok()) {
                model.sidebar_layout = layout;
            }
            render()
        }
        Event::SideThreadOpenTargetLoaded { value } => {
            if let Some(target) = value.filter(|t| t == "panel" || t == "main") {
                model.subagents.side_thread_open_target = target;
            }
            render()
        }
        Event::DismissedTasksLoaded { value } => {
            if let Some(map) = value.and_then(|v| serde_json::from_str(&v).ok()) {
                model.subagents.dismissed_before = map;
            }
            render()
        }
        Event::SetNotificationPreference { key, value } => {
            crate::notification_prefs::set(model, &key, &value)
        }
        Event::HideMachineWarning => {
            model.hidden_pressure = model.host_pressure.severe_since.clone();
            Cmd::done()
        }
        Event::MuteThread { thread_id, muted } => {
            crate::notification_prefs::mute_thread(model, thread_id, muted)
        }
        Event::NotificationPrefsLoaded { value } => crate::notification_prefs::loaded(model, value),
        Event::ShowAllThreads { project_id } => {
            if !model.show_all_projects.remove(&project_id) {
                model.show_all_projects.insert(project_id);
            }
            render()
        }
        Event::RenameThread { thread_id, title } => {
            let title = title.trim().to_owned();
            if title.is_empty() {
                return Command::done();
            }
            if let Some(id) = crate::bots::named_by(model, &thread_id) {
                let name = title;
                return crate::bots::act(model, crate::bots::BotAction::Rename { id, name });
            }
            let rename = ThreadMetadataUpdate {
                command_id: command_id(),
                thread_id: thread_id.into(),
                title: Some(title),
                regenerate_title: None,
                branch: None,
                worktree_path: None,
                expected_worktree_path: None,
                expected_branch: None,
                expected_empty: None,
                limit_recovery: None,
                linked_pull_request: None,
            };
            dispatch(model, rename, "Rename thread")
        }
        Event::PlanForLimitReset { snooze } => {
            let Some(tid) = model.selected_thread.clone() else {
                return render();
            };
            let Some(shell) = model.thread_shell(&tid) else {
                return render();
            };
            let (Some(run), Some(reset)) = (
                shell.latest_run_id.clone(),
                shell.usage_limit_reset_at.clone().flatten(),
            ) else {
                model.toast("error", "The limit's reset time is not known.");
                return render();
            };
            let plan = ThreadMetadataUpdate {
                command_id: command_id(),
                thread_id: tid.as_str().into(),
                title: None,
                regenerate_title: None,
                branch: None,
                worktree_path: None,
                expected_worktree_path: None,
                expected_branch: None,
                expected_empty: None,
                limit_recovery: Some(Some(domovoi_model::typed::command::LimitRecoveryUpdate {
                    run_id: run,
                    reset_at: reset,
                    auto_resume: Some(!snooze),
                    snooze: Some(snooze),
                })),
                linked_pull_request: None,
            };
            dispatch(
                model,
                plan,
                if snooze {
                    "Snooze until reset"
                } else {
                    "Resume at reset"
                },
            )
        }
        Event::CancelLimitPlan => {
            let Some(tid) = model.selected_thread.clone() else {
                return render();
            };
            let cancel = ThreadMetadataUpdate {
                command_id: command_id(),
                thread_id: tid.as_str().into(),
                title: None,
                regenerate_title: None,
                branch: None,
                worktree_path: None,
                expected_worktree_path: None,
                expected_branch: None,
                expected_empty: None,
                limit_recovery: Some(None),
                linked_pull_request: None,
            };
            dispatch(model, cancel, "Cancel")
        }
        Event::PinThread { thread_id, pinned } => {
            if pinned {
                dispatch(
                    model,
                    ThreadPin {
                        command_id: command_id(),
                        thread_id: thread_id.into(),
                        order_key: None,
                    },
                    "Pin thread",
                )
            } else {
                dispatch(
                    model,
                    ThreadUnpin {
                        command_id: command_id(),
                        thread_id: thread_id.into(),
                    },
                    "Pin thread",
                )
            }
        }
        Event::SettleThread { thread_id, settled } => {
            if settled {
                let settle = ThreadSettle {
                    command_id: command_id(),
                    thread_id: thread_id.into(),
                    expected_latest_run_id: None,
                    settled_at: Some(now(model)),
                };
                dispatch(model, settle, "Settle thread")
            } else {
                dispatch(
                    model,
                    ThreadUnsettle {
                        command_id: command_id(),
                        thread_id: thread_id.into(),
                        reason: Some(ByUser::User),
                    },
                    "Settle thread",
                )
            }
        }
        Event::SnoozeThread {
            thread_id,
            until_ms,
        } => {
            if until_ms <= 0 {
                return dispatch(
                    model,
                    ThreadUnsnooze {
                        command_id: command_id(),
                        thread_id: thread_id.into(),
                        reason: Some(ByUser::User),
                    },
                    "Wake thread",
                );
            }
            let snooze = ThreadSnooze {
                command_id: command_id(),
                thread_id: thread_id.as_str().into(),
                snoozed_until: iso_from_millis(until_ms).into(),
            };
            let c = dispatch(model, snooze, "Snooze thread");
            let title = model
                .thread_shell(&thread_id)
                .map_or("Thread", |t| t.title.as_str())
                .to_owned();
            model.toast_with_action(
                "info",
                format!("Snoozed “{title}”."),
                "Undo",
                &format!("unsnooze:{thread_id}"),
            );
            c.and(render())
        }
        Event::MarkThreadUnread { thread_id } => dispatch(
            model,
            ThreadMarkUnread {
                command_id: command_id(),
                thread_id: thread_id.into(),
            },
            "Mark unread",
        ),
        Event::SetUnreadOnly { on } => {
            model.unread_only = on;
            render()
        }
        Event::ArchiveThread {
            thread_id,
            archived,
        } => {
            let c = if archived {
                dispatch(
                    model,
                    ThreadArchive {
                        command_id: command_id(),
                        thread_id: thread_id.as_str().into(),
                    },
                    "Archive thread",
                )
            } else {
                dispatch(
                    model,
                    ThreadUnarchive {
                        command_id: command_id(),
                        thread_id: thread_id.as_str().into(),
                    },
                    "Archive thread",
                )
            };
            let refresh = call(
                model,
                requests::orchestration_get_archived_shell_snapshot(),
                Route::Archived,
            );
            if archived {
                let title = model
                    .thread_shell(&thread_id)
                    .map_or("Thread", |t| t.title.as_str())
                    .to_owned();
                model.toast_with_action(
                    "info",
                    format!("Archived “{title}”."),
                    "Undo",
                    &format!("unarchive:{thread_id}"),
                );
            }
            if archived && model.selected_thread.as_deref() == Some(thread_id.as_str()) {
                return c.and(refresh).and(start_new_thread(model, None));
            }
            c.and(refresh).and(render())
        }
        Event::DeleteThread { thread_id } => {
            let c = dispatch(
                model,
                ThreadDelete {
                    command_id: command_id(),
                    thread_id: thread_id.as_str().into(),
                    only_if_unused: None,
                },
                "Delete thread",
            );
            if model.selected_thread.as_deref() == Some(thread_id.as_str()) {
                return c.and(start_new_thread(model, None));
            }
            c
        }
        Event::AddProject { path } => {
            let path = path.trim().trim_end_matches(['/', '\\']).to_owned();
            if path.is_empty() {
                return Command::done();
            }
            let title = crate::tools::file_name(&path).to_owned();
            let create = ProjectChange::Create {
                project: &ProjectId::from(uuid()),
                title: &title,
                workspace_root: &path,
            };
            call(
                model,
                requests::projects_mutate(&uuid(), create),
                Route::ProjectCreated,
            )
        }
        Event::CreateProject { name } => {
            if name.trim().is_empty() {
                return Command::done();
            }
            call(
                model,
                requests::projects_create_new(name.trim()),
                Route::ProjectCreated,
            )
        }
        Event::LoadProjectIcon { project_id } => crate::project_icons::load(model, project_id),
        Event::LoadDiagram { key, source, dark } => crate::diagrams::load(model, key, source, dark),
        Event::SearchProjectIconFiles { project_id, query } => {
            crate::project_icons::search(model, project_id, query)
        }
        Event::LoadProjectIconThumbnail { project_id, path } => {
            crate::project_icons::thumbnail(model, project_id, path)
        }
        Event::CloseProjectIconFiles { project_id } => {
            crate::project_icons::close(model, &project_id)
        }
        Event::SetProjectIconFile { project_id, path } => {
            crate::project_icons::save(model, project_id, None, Some(path))
        }
        Event::SetProjectIcon {
            project_id,
            kind,
            text,
            symbol,
            color,
        } => {
            use domovoi_model::typed::{
                EmojiProjectIcon, LucideProjectIcon, MonogramProjectIcon, ProjectIcon,
            };
            use unicode_segmentation::UnicodeSegmentation;
            let text = text.trim();
            let color = if crate::present::PROJECT_COLORS.contains(&color.as_str()) {
                color.as_str().into()
            } else {
                return Command::done();
            };
            let icon = match kind.as_str() {
                "" => None,
                "monogram"
                    if !text.is_empty()
                        && text.graphemes(true).count() <= 2
                        && text.chars().next().is_some_and(char::is_alphanumeric)
                        && text.encode_utf16().count() <= 32
                        && text.chars().all(|c| {
                            c.is_alphanumeric()
                                || unicode_normalization::char::is_combining_mark(c)
                                || matches!(c, '\u{200c}' | '\u{200d}')
                        }) =>
                {
                    Some(ProjectIcon::Monogram(MonogramProjectIcon {
                        text: text.into(),
                        color,
                    }))
                }
                "emoji"
                    if text.graphemes(true).count() == 1 && text.encode_utf16().count() <= 32 =>
                {
                    Some(ProjectIcon::Emoji(EmojiProjectIcon { emoji: text.into() }))
                }
                "symbol"
                    if !symbol.is_empty()
                        && symbol.len() <= 64
                        && symbol.split('-').all(|part| {
                            !part.is_empty()
                                && part
                                    .chars()
                                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                        }) =>
                {
                    Some(ProjectIcon::Lucide(LucideProjectIcon {
                        name: symbol,
                        color,
                        monogram: None,
                        monogram_text: None,
                    }))
                }
                _ => return Command::done(),
            };
            crate::project_icons::save(model, project_id, icon, None)
        }
        Event::RenameProject { project_id, title } => {
            let rename = ProjectChange::Rename {
                project: &project_id.into(),
                title: title.trim(),
            };
            call(
                model,
                requests::projects_mutate(&uuid(), rename),
                Route::Command("Rename project".into()),
            )
        }
        Event::RemoveProject { project_id } => {
            if model.selected_project.as_deref() == Some(project_id.as_str()) {
                model.selected_project = None;
            }
            let remove_cmd = call(
                model,
                requests::projects_mutate(
                    &uuid(),
                    ProjectChange::Delete {
                        project: &project_id.clone().into(),
                    },
                ),
                Route::Command("Remove project".into()),
            );
            let is_hidden = model
                .settings
                .as_ref()
                .and_then(|s| s.hidden_projects.as_deref())
                .is_some_and(|ids| ids.iter().any(|id| id.as_str() == project_id));
            if is_hidden {
                let unhide_cmd = set_projects_hidden(model, vec![(project_id, false)]);
                remove_cmd.and(unhide_cmd)
            } else {
                remove_cmd
            }
        }
        Event::SetProjectHidden { project_id, hidden } => {
            set_projects_hidden(model, vec![(project_id, hidden)])
        }
        Event::SetProjectsHidden {
            project_ids,
            hidden,
        } => {
            let changes = project_ids.into_iter().map(|id| (id, hidden)).collect();
            set_projects_hidden(model, changes)
        }
        Event::SetProjectPinned { project_id, pinned } => {
            let action = if pinned {
                "Pin project"
            } else {
                "Unpin project"
            };
            call(
                model,
                requests::projects_mutate(
                    &uuid(),
                    ProjectChange::SetPinned {
                        project: &project_id.into(),
                        pinned,
                    },
                ),
                Route::Command(action.into()),
            )
        }
        Event::SetShowHiddenProjects { show } => {
            model.show_hidden_projects = show;
            render()
        }
        Event::OpenScratch => call(
            model,
            requests::projects_ensure_scratch(),
            Route::ProjectCreated,
        ),
        Event::PromoteScratchThread { thread_id } => call(
            model,
            requests::projects_create_from_thread(&thread_id.into()),
            Route::Command("Make project".into()),
        ),
        Event::ScanAgentSessions => {
            if model.sessions.scanning {
                return Command::done();
            }
            model.sessions.scanning = true;
            model.sessions.error = None;
            call(model, requests::agent_sessions_scan(), Route::AgentScan)
        }
        Event::ImportAgentSessions { paths } => {
            if model.sessions.importing() || paths.is_empty() {
                return Command::done();
            }
            let queue: Vec<(String, Option<String>)> = paths
                .into_iter()
                .map(|path| {
                    let existing = model
                        .sessions
                        .candidates
                        .iter()
                        .find(|c| c.path == path)
                        .and_then(|c| c.project_id.as_ref())
                        .map(|id| id.as_str().to_owned());
                    let existing = existing.or_else(|| {
                        model
                            .projects
                            .iter()
                            .find(|p| p.workspace_root == path)
                            .map(|p| p.id.as_str().to_owned())
                    });
                    (path, existing)
                })
                .collect();
            let s = &mut model.sessions;
            s.total = queue.len() as u32;
            s.done = 0;
            s.imported_sessions = 0;
            s.new_projects = 0;
            s.failures.clear();
            s.queue = queue;
            import_next(model)
        }
        Event::ProjectClone { action, value } => crate::project_clone::act(model, &action, value),
        Event::BrowseFolders { path } => {
            let b = &mut model.browser;
            b.revision += 1;
            b.loading = true;
            b.error = None;
            // A trailing separator lists the folder's children (`\` on a
            // Windows server's paths).
            let path = match path.trim() {
                "" => "~".to_owned(),
                p => crate::tools::trim_separators(p).to_owned(),
            };
            b.path = path.clone();
            let rev = b.revision;
            let partial = if path.ends_with(crate::tools::SEPARATORS) {
                path
            } else {
                let sep = if crate::tools::is_windows_path(&path) {
                    '\\'
                } else {
                    '/'
                };
                format!("{path}{sep}")
            };
            call(
                model,
                requests::filesystem_browse(&partial),
                Route::Browse(rev),
            )
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

/// Saves how this device lays out the thread list.
pub(super) fn save_sidebar_layout(model: &Model) -> Cmd {
    let value = serde_json::to_string(&model.sidebar_layout).expect("plain data serializes");
    crate::environments::store(crate::store::StoreOperation::Save {
        key: crate::sidebar::KEY_SIDEBAR_LAYOUT.into(),
        value,
    })
}

fn set_projects_hidden(model: &mut Model, changes: Vec<(String, bool)>) -> Cmd {
    let mut seen = std::collections::HashSet::new();
    let deduped: Vec<(String, bool)> = changes
        .into_iter()
        .filter(|(id, _)| !id.is_empty() && seen.insert(id.clone()))
        .collect();
    if deduped.is_empty() {
        return Command::done();
    }
    let current = model
        .settings
        .as_ref()
        .and_then(|s| s.hidden_projects.as_deref())
        .unwrap_or(&[]);
    let effective: Vec<(String, bool)> = deduped
        .into_iter()
        .filter(|(id, hide)| {
            let is_hidden = current.iter().any(|existing| existing.as_str() == id);
            is_hidden != *hide
        })
        .collect();
    if effective.is_empty() {
        return Command::done();
    }
    let patch = requests::server_update_settings(SettingsPatch::ProjectsHidden {
        changes: &effective,
    });
    settings_change(model, patch, |model| {
        let settings = model.settings.get_or_insert_default();
        let list = settings.hidden_projects.get_or_insert_with(Vec::new);
        for (id, hide) in &effective {
            if *hide {
                if !list.iter().any(|existing| existing.as_str() == id) {
                    list.push(id.clone().into());
                }
            } else {
                list.retain(|existing| existing.as_str() != id);
            }
        }
    })
}
