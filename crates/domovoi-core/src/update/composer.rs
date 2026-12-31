//! `update`: The message being written.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::SetDraft { text } => set_draft(model, text),
        Event::SelectModel {
            instance_id,
            model: slug,
        } => {
            let Some((_, opt)) = model_record(model, &instance_id, &slug) else {
                return Command::done();
            };
            select_model_option(model, opt)
        }
        Event::SelectModelService {
            instance_id,
            model: slug,
            service_id,
            service_revision,
        } => {
            let Some((_, opt)) = model_options(model).into_iter().find(|(m, o)| {
                o.instance_id == instance_id
                    && m.answers_to(&slug)
                    && o.model_service_id.as_deref() == Some(service_id.as_str())
                    && o.model_service_revision == Some(service_revision)
            }) else {
                return Command::done();
            };
            select_model_option(model, opt)
        }
        Event::SetModelQuery { query } => {
            if model.composer.model_query == query {
                return Command::done();
            }
            model.composer.model_query = query;
            render()
        }
        Event::SetShowHiddenModels { show } => {
            model.composer.show_hidden_models = show;
            render()
        }
        Event::SetModelFavorite {
            instance_id,
            service_id,
            model: slug,
            favorite,
        } => model_prefs::set_favorite(
            model,
            Section::new(&instance_id, &service_id),
            slug,
            favorite,
        ),
        Event::SetModelHidden {
            instance_id,
            service_id,
            model: slug,
            hidden,
        } => model_prefs::set_hidden(model, Section::new(&instance_id, &service_id), slug, hidden),
        Event::SetModelGroupHidden {
            instance_id,
            service_id,
            hidden,
        } => {
            model_prefs::set_section_hidden(model, &Section::new(&instance_id, &service_id), hidden)
        }
        Event::MoveModel {
            instance_id,
            service_id,
            model: slug,
            to,
        } => model_prefs::move_model(model, Section::new(&instance_id, &service_id), &slug, to),
        Event::ResetModelOrder {
            instance_id,
            service_id,
        } => model_prefs::reset_order(model, Section::new(&instance_id, &service_id)),
        Event::MoveModelGroup {
            instance_id,
            service_id,
            to,
        } => model_prefs::move_group(model, &Section::new(&instance_id, &service_id), to),
        Event::ResetModelGroupOrder => model_prefs::set_group_order(model, None),
        Event::MoveFavoriteModel {
            instance_id,
            service_id,
            model: slug,
            to,
        } => model_prefs::move_favorite(model, Section::new(&instance_id, &service_id), slug, to),
        Event::SetModelsSettingsQuery { query } => {
            if model.pages.models_query == query {
                return Command::done();
            }
            model.pages.models_query = query;
            render()
        }
        Event::SelectEffort { value } => {
            let Some(opt) = current_model(model) else {
                return Command::done();
            };
            let Some(id) = effort_descriptor(model, &opt)
                .and_then(ProviderOptionDescriptor::id)
                .map(str::to_owned)
            else {
                return Command::done();
            };
            edit_model_option(model, &opt, id, value);
            match model.selected_thread.clone() {
                Some(tid) => {
                    let set = ThreadModelSelectionSet {
                        command_id: command_id(),
                        thread_id: tid.into(),
                        model_selection: model_selection(model, &opt),
                    };
                    crate::bots::model_picked(model, set.thread_id.as_str());
                    dispatch(model, set, "Change effort").and(render())
                }
                None => render(),
            }
        }
        Event::SetModelOption { id, value } => {
            let Some(opt) = current_model(model) else {
                return Command::done();
            };
            if !trait_descriptors(model, &opt).iter().any(|d| {
                d.id() == Some(id.as_str())
                    && (opt.instance_id != "opencode"
                        || id != "agent"
                        || d.options().iter().any(|option| option.id == value))
            }) {
                return Command::done();
            }
            edit_model_option(model, &opt, id, value);
            match model.selected_thread.clone() {
                Some(tid) => {
                    let set = ThreadModelSelectionSet {
                        command_id: command_id(),
                        thread_id: tid.into(),
                        model_selection: model_selection(model, &opt),
                    };
                    crate::bots::model_picked(model, set.thread_id.as_str());
                    dispatch(model, set, "Change model options").and(render())
                }
                None => render(),
            }
        }
        Event::SetWorkspaceMode { mode } => {
            if model.composer.sending
                || !matches!(mode.as_str(), "local" | "worktree" | "existing_worktree")
            {
                return Command::done();
            }
            let key = model.draft_key();
            if let Some(draft) = model.composer.issue_drafts.get_mut(&key) {
                draft.workspace = Some(mode.clone());
            }
            if mode != "existing_worktree" {
                model.composer.existing_worktree = None;
            }
            model.composer.workspace_mode = mode;
            if model.composer.base_branch.is_none() {
                model.composer.base_branch = model
                    .panel
                    .git
                    .local
                    .as_ref()
                    .and_then(|local| local.ref_name.clone());
            }
            render()
        }
        Event::SetBaseBranch { branch } => {
            model.composer.base_branch = Some(branch);
            render()
        }
        Event::SetExistingWorktree { path, branch } => {
            if model.composer.sending {
                return Command::done();
            }
            let label = crate::present::worktree_short_label(&path, branch.as_deref());
            model.composer.workspace_mode = "existing_worktree".into();
            model.composer.existing_worktree =
                Some((path, branch.unwrap_or_default(), label));
            render()
        }
        Event::NewThreadInWorktree {
            project_id,
            path,
            branch,
        } => {
            let mut cmd = crate::update::start_new_thread(model, Some(project_id));
            let label = crate::present::worktree_short_label(&path, branch.as_deref());
            model.composer.workspace_mode = "existing_worktree".into();
            model.composer.existing_worktree =
                Some((path, branch.unwrap_or_default(), label));
            cmd = cmd.and(render());
            cmd
        }
        Event::MoveThreadToWorktree { thread_id, path }
        | Event::SwitchToDetectedWorkspace { thread_id, path } => {
            let input = domovoi_model::typed::ThreadMoveWorkspaceInput {
                thread_id: thread_id.as_str().into(),
                target: domovoi_model::typed::ThreadWorkspaceDestination::Directory { path },
            };
            call(
                model,
                requests::thread_move_workspace(&input),
                Route::ThreadMoved(thread_id),
            )
            .and(render())
        }
        Event::DismissDetectedWorkspace { thread_id } => {
            call(
                model,
                requests::thread_dismiss_detected_workspace(&thread_id),
                Route::DismissDetectedWorkspace(thread_id),
            )
            .and(render())
        }
        Event::AddAttachment {
            name,
            mime_type,
            size_bytes,
            bytes,
        } => {
            if !mime_type.starts_with("image/") {
                model.toast("error", format!("{name} is not an image."));
                return render();
            }
            let limit = crate::view::UploadPolicyView::MAX_BYTES;
            if bytes.len() as u64 > limit {
                model.toast(
                    "error",
                    format!("{name} is larger than {} MB.", limit / (1024 * 1024)),
                );
                return render();
            }
            let size_bytes = if size_bytes == bytes.len() as u64 {
                size_bytes
            } else {
                bytes.len() as u64
            };
            model.composer.attachments.push(Attachment {
                local_id: uuid(),
                name,
                mime_type,
                size_bytes,
                bytes,
                ..Default::default()
            });
            render()
        }
        Event::AttachmentUploaded {
            local_id,
            attachment_id,
            res,
        } => crate::replies::attachment_uploaded(model, &local_id, attachment_id, res),
        Event::RemoveAttachment { id } => {
            model.composer.attachments.retain(|a| a.local_id != id);
            render()
        }
        Event::MoveMention { delta } => {
            if let Some(m) = model.composer.mention.as_mut() {
                let n = m.len().max(1) as i32;
                m.highlighted =
                    ((m.highlighted as i64 + i64::from(delta)).rem_euclid(i64::from(n))) as usize;
            }
            render()
        }
        Event::PickSlashCommand { name } => {
            model.composer.draft_revision += 1;
            let name = name.trim_start_matches('/');
            // The app's own commands that take nothing run as soon as picked.
            if matches!(name, "plan" | "fork") || (name == "model" && !model.draft().contains(' '))
            {
                return run_builtin(model, name, "");
            }
            set_draft(model, format!("/{name} "))
        }
        Event::PickSkill { name } => {
            let draft = model.draft();
            let Some(start) = skill_query(&draft).map(|(start, _)| start) else {
                return Command::done();
            };
            model.composer.draft_revision += 1;
            set_draft(
                model,
                format!("{}${} ", &draft[..start], name.trim_start_matches('$')),
            )
        }
        Event::AcceptPromptSuggestion => crate::prompt_suggestions::accept(model),
        Event::DismissPromptSuggestion => crate::prompt_suggestions::dismiss(model),
        Event::RecallPrompt { delta } => {
            let Some(thread) = model.thread.as_ref() else {
                return Command::done();
            };
            // The thread's own messages, latest first.
            let sent: Vec<String> = thread
                .messages
                .iter()
                .rev()
                .filter(|m| m.role == MessageRole::User && !m.text.trim().is_empty())
                .map(|m| m.text.clone())
                .collect();
            let (at, before) = model.composer.recall.clone().unwrap_or((0, model.draft()));
            // Typing over a recalled message makes it the draft.
            if at > 0
                && sent
                    .get(at - 1)
                    .is_some_and(|recalled| *recalled != model.draft())
            {
                model.composer.recall = None;
                return Command::done();
            }
            let next = if delta < 0 {
                (at + 1).min(sent.len())
            } else {
                at.saturating_sub(1)
            };
            if next == at {
                return Command::done();
            }
            let text = if next == 0 {
                before.clone()
            } else {
                sent[next - 1].clone()
            };
            model.composer.recall = (next > 0).then_some((next, before));
            replace_draft(model, text);
            model.changes.composer();
            render()
        }
        Event::StashDraft => {
            let text = model.draft();
            if text.trim().is_empty() {
                return Command::done();
            }
            model.composer.stash.retain(|s| *s != text);
            model.composer.stash.insert(0, text);
            model.composer.stash.truncate(20);
            replace_draft(model, String::new());
            model.drafts_dirty = true;
            model.toast("success", "Draft put aside. Find it under Stash.");
            render()
        }
        Event::RestoreStash { index } => {
            if (index as usize) >= model.composer.stash.len() {
                return Command::done();
            }
            let text = model.composer.stash.remove(index as usize);
            // What was typed goes aside in its place.
            let current = model.draft();
            if !current.trim().is_empty() {
                model.composer.stash.insert(0, current);
            }
            replace_draft(model, text);
            model.drafts_dirty = true;
            render()
        }
        Event::DropStash { index } => {
            if (index as usize) < model.composer.stash.len() {
                model.composer.stash.remove(index as usize);
                model.drafts_dirty = true;
            }
            render()
        }
        Event::ForceStop => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            model.composer.stop_asked_run.clear();
            call(
                model,
                requests::orchestration_force_stop_thread(&tid.as_str().into()),
                Route::Command("Force stop".into()),
            )
            .and(render())
        }
        Event::DismissMention => {
            model.composer.mention_dismissed_at = model.draft().rfind('@');
            if model.composer.mention.take().is_some() {
                render()
            } else {
                Command::done()
            }
        }
        Event::PickMention { id } => {
            let draft = model.draft();
            let id = if id.is_empty() {
                match model
                    .composer
                    .mention
                    .as_ref()
                    .and_then(|m| mention_item_id(m, m.highlighted))
                {
                    Some(id) => id,
                    None => return Command::done(),
                }
            } else {
                id
            };
            // A file is written `@path`; a thread, machine or model as its mention.
            let written = match id.strip_prefix("file:") {
                Some(path) => format!("@{path}"),
                None => id,
            };
            if let Some(at) = draft.rfind('@') {
                replace_draft(model, format!("{}{written} ", &draft[..at]));
            }
            model.composer.mention = None;
            render()
        }
        Event::Send => send_message(model),
        Event::Retry => {
            let last = model
                .thread
                .as_ref()
                .and_then(|t| {
                    t.messages
                        .iter()
                        .rev()
                        .find(|m| m.role == MessageRole::User)
                })
                .map(|m| m.text.clone());
            match last.filter(|t| !t.trim().is_empty()) {
                Some(text) if model.selected_thread.is_some() => {
                    let key = model.draft_key();
                    model.composer.drafts.insert(key, text);
                    send_message(model)
                }
                _ => Command::done(),
            }
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

fn edit_model_option(model: &mut Model, opt: &ModelOption, id: String, value: String) {
    let key = model_edit_key(model, &opt.instance_id, &opt.model);
    model.composer.model_edit_revision += 1;
    model.composer.model_edits.entry(key).or_default().insert(
        id,
        ModelOptionEdit {
            value,
            revision: model.composer.model_edit_revision,
        },
    );
}

/// The run a message can join now: the thread's running turn, when its
/// provider takes messages mid-turn (Claude, Codex, Pi).
fn select_model_option(model: &mut Model, opt: ModelOption) -> Command<crate::Effect, Event> {
    let instance_id = opt.instance_id.clone();
    model.composer.model_query.clear();
    model.composer.show_hidden_models = false;
    if instance_id == "opencode"
        && let Some(previous) =
            current_model(model).filter(|previous| previous.instance_id == "opencode")
        && let Some(agent) = open_code_agent(model, &previous)
    {
        edit_model_option(model, &opt, "agent".into(), agent);
    }
    match model.selected_thread.clone() {
        Some(tid) => {
            if let Some(project_id) = model
                .thread_shell(&tid)
                .map(|thread| thread.project_id.as_str().to_owned())
            {
                let environment_id = model.active_env.clone().unwrap_or_default();
                remember_project_model(model, &environment_id, &project_id, &opt);
            }
            let set = ThreadModelSelectionSet {
                command_id: command_id(),
                thread_id: tid.into(),
                model_selection: model_selection(model, &opt),
            };
            crate::bots::model_picked(model, set.thread_id.as_str());
            dispatch(model, set, "Change model")
        }
        None => {
            if let Some(project_id) = model.selected_project.clone() {
                let environment_id = model.active_env.clone().unwrap_or_default();
                remember_project_model(model, &environment_id, &project_id, &opt);
            }
            model.composer.model = Some(opt);
            crate::opencode::load_agents(model).and(render())
        }
    }
}
