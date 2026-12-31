//! The draft, and sending it.

use super::*;

pub(super) fn set_draft(model: &mut Model, text: String) -> Cmd {
    // Only the composer shows a draft.
    model.changes.composer();
    model.drafts_dirty = true;
    let key = model.draft_key();
    // What the composer derives from the draft: whether it can be sent, and the slash menu.
    let before = model
        .composer
        .drafts
        .get(&key)
        .map(String::as_str)
        .unwrap_or_default();
    let derived_moved = before.trim().is_empty() != text.trim().is_empty()
        || crate::issues::issue_reference(before).is_some()
            != crate::issues::issue_reference(&text).is_some()
        || slash_typed(before)
        || slash_typed(&text)
        || skill_query(before).is_some()
        || skill_query(&text).is_some();
    model.composer.drafts.insert(key, text.clone());
    let at = text.rfind('@');
    if model.composer.mention_dismissed_at.is_some() && model.composer.mention_dismissed_at != at {
        model.composer.mention_dismissed_at = None;
    }
    let dismissed = at.is_some() && model.composer.mention_dismissed_at == at;
    match mention_query(&text) {
        Some(q) if model.active_cwd().is_some() && !dismissed => {
            let unchanged = model
                .composer
                .mention
                .as_ref()
                .is_some_and(|m| m.query == q);
            if unchanged {
                return render();
            }
            let rev = model.composer.mention.as_ref().map_or(0, |m| m.revision) + 1;
            // The files found for the last query stay until the new ones come.
            let results = model
                .composer
                .mention
                .take()
                .map(|m| m.results)
                .unwrap_or_default();
            model.composer.mention = Some(Mention {
                picks: mention_picks(model, &q),
                query: q.clone(),
                revision: rev,
                results,
                highlighted: 0,
            });
            let cwd = model.active_cwd().unwrap_or_default();
            let machines = refresh_linked_machines(model, &q);
            call(
                model,
                requests::projects_search_entries(&cwd, &q, 8),
                Route::Mention(rev),
            )
            .and(machines)
            .and(render())
        }
        _ => {
            let had = model.composer.mention.take().is_some();
            if had || derived_moved {
                render()
            } else {
                Command::done()
            }
        }
    }
}

pub(super) fn replace_draft(model: &mut Model, text: String) {
    let key = model.draft_key();
    model.composer.drafts.insert(key, text);
    model.composer.draft_revision += 1;
}

/// Sends the draft: persists attachments first, then dispatches or launches.
pub(super) fn send_message(model: &mut Model) -> Cmd {
    if model
        .selected_thread
        .as_deref()
        .is_some_and(|id| crate::handoff::locked(model, id))
    {
        return Command::done();
    }
    if model.composer.issue_picker.is_some() {
        return Command::done();
    }
    let text = model.draft().trim().to_owned();
    model.composer.recall = None;
    // `/model x`, `/plan`, `/fork`, `/clear …` are the app's own, not the agent's.
    if model.composer.attachments.is_empty()
        && let Some((name, arg)) = builtin_in(&text)
    {
        let (name, arg) = (name.to_owned(), arg.to_owned());
        return run_builtin(model, &name, &arg);
    }
    let issue = crate::issues::draft(model);
    if let Some(id) = issue
        .and_then(|draft| crate::issues::linked_thread(model, &draft.issue))
        .map(|thread| thread.id.as_str().to_owned())
    {
        return select_thread(model, id);
    }
    if issue.is_some_and(|draft| draft.workspace.is_none())
        || (text.is_empty() && model.composer.attachments.is_empty() && issue.is_none())
        || model.composer.sending
    {
        return Command::done();
    }
    let thread_id = model.selected_thread.clone().unwrap_or_else(uuid);
    let message_id = uuid();
    let new_thread = model.selected_thread.is_none();
    if new_thread && model.selected_project.is_none() {
        model.toast("error", "Pick a project first.");
        return render();
    }
    if new_thread && current_model(model).is_none() {
        model.toast("error", "No provider is ready. Check Settings → Providers.");
        return render();
    }
    if let Some(blocked) = current_model(model)
        .map(|m| provider_blocked(model, &m.instance_id))
        .filter(|b| !b.is_empty())
    {
        model.toast("error", blocked);
        return render();
    }
    // Only now: a Send that did nothing (an empty draft, no provider ready)
    // must not take the hint away.
    crate::prompt_suggestions::supersede(model);
    model.composer.sending = true;
    let target = SendTarget::now(model, thread_id, message_id, new_thread);
    // Each picked image is uploaded as it is, over HTTP; the message goes
    // once every one is (`attachment_uploaded`).
    let pending: Vec<(String, Request)> = model
        .composer
        .attachments
        .iter()
        .filter(|a| a.id.is_none())
        .map(|a| {
            (
                a.local_id.clone(),
                requests::attachments_create_upload_url(a),
            )
        })
        .collect();
    if !pending.is_empty() {
        for a in model
            .composer
            .attachments
            .iter_mut()
            .filter(|a| a.id.is_none())
        {
            a.uploading = true;
            a.upload_id = None;
        }
        model.composer.pending_send = Some(text);
        model.composer.upload_target = Some(target);
        let cmds: Vec<Cmd> = pending
            .into_iter()
            .map(|(local_id, request)| call(model, request, Route::UploadUrl(local_id)))
            .collect();
        return Command::all(cmds).and(render());
    }
    finish_send(model, text, vec![], target)
}

/// Where a send goes, fixed when it is asked for: an upload that finishes
/// later still sends there, whatever is selected by then.
#[derive(Clone, Debug)]
pub struct SendTarget {
    thread_id: String,
    message_id: String,
    new_thread: bool,
    draft_key: String,
    project: Option<String>,
    environment_id: String,
    model: Option<ModelOption>,
    selection: Option<ModelSelection>,
    model_edits: Option<UsedModelEdits>,
}

impl SendTarget {
    fn now(model: &Model, thread_id: String, message_id: String, new_thread: bool) -> Self {
        let option = current_model(model);
        Self {
            thread_id,
            message_id,
            new_thread,
            draft_key: model.draft_key(),
            project: model.selected_project.clone(),
            environment_id: model.active_env.clone().unwrap_or_default(),
            model: option.clone(),
            selection: option.as_ref().map(|option| model_selection(model, option)),
            model_edits: option
                .as_ref()
                .and_then(|option| used_model_edits(model, &option.instance_id, &option.model)),
        }
    }
}

pub fn finish_send(
    model: &mut Model,
    text: String,
    attachments: Vec<ChatAttachment>,
    target: SendTarget,
) -> Cmd {
    let SendTarget {
        thread_id,
        message_id,
        new_thread,
        draft_key: key,
        project,
        environment_id,
        model: model_option,
        selection,
        model_edits,
    } = target;
    let (thread_id, message_id) = (thread_id.as_str(), message_id.as_str());
    let project_model = model_option.and_then(|option| {
        let project_id = if new_thread {
            project.clone().unwrap_or_default()
        } else {
            model
                .thread_shell(thread_id)
                .map(|thread| thread.project_id.to_string())
                .unwrap_or_default()
        };
        (!project_id.is_empty()).then_some(UsedProjectModel {
            environment_id: environment_id.clone(),
            project_id,
            model: option,
        })
    });
    model.composer.drafts.remove(&key);
    model.composer.draft_revision += 1;
    model.composer.attachments.clear();
    model.composer.mention = None;
    model.composer.pending_send = None;
    let steer = std::mem::take(&mut model.composer.steer_next);
    if !new_thread {
        model.composer.sending = false;
        let command_id = uuid();
        // Into the turn under way, or after it (the server queues a steer the
        // turn can't take any more).
        let dispatch_mode = match model
            .thread_shell(thread_id)
            .filter(|_| steer)
            .and_then(|t| steerable_run(model, t))
        {
            Some(run) => DispatchMode::SteerActive {
                target_run_id: run.into(),
            },
            None => DispatchMode::QueueAfterActive,
        };
        let model_edits = matches!(dispatch_mode, DispatchMode::QueueAfterActive)
            .then_some(model_edits)
            .flatten();
        let command = MessageDispatch {
            attachments,
            model_selection: selection,
            dispatch_mode,
            ..MessageDispatch::new(
                command_id.as_str(),
                thread_id,
                message_id,
                text.as_str(),
                Actor::User,
                CreationSource::Web,
            )
        };
        let request = requests::orchestration_dispatch_command(command.into());
        let out = Outgoing {
            request,
            message_id: Some(message_id.to_owned()),
            route: Route::Send(command_id),
            label: "Send message".into(),
            draft_key: key,
            text,
            sent_ms: model.now_ms,
            model_edits,
            project_model,
        };
        return send_outgoing(model, out).and(render());
    }
    let project = project.unwrap_or_default();
    // Checked before sending, but an upload can outlast the providers that
    // were ready then.
    let Some(selection) = selection.filter(|selection| {
        model_record(model, selection.instance_id.as_str(), &selection.model).is_some()
    }) else {
        model.composer.sending = false;
        model.toast("error", "No provider is ready. Check Settings → Providers.");
        return render();
    };
    let title: String = text
        .lines()
        .next()
        .unwrap_or("New thread")
        .chars()
        .take(60)
        .collect();
    let issue = model.composer.issue_drafts.remove(&key);
    let workspace_mode = issue
        .as_ref()
        .and_then(|draft| draft.workspace.as_deref())
        .unwrap_or(&model.composer.workspace_mode);
    let workspace_strategy =
        if let Some((worktree_path, branch, _)) = model.composer.existing_worktree.take() {
            WorkspaceStrategy::ExistingWorktree {
                worktree_path,
                branch: (!branch.is_empty()).then_some(branch),
            }
        } else if workspace_mode == "worktree" {
            WorkspaceStrategy::Worktree {
                base_ref: model
                    .composer
                    .base_branch
                    .clone()
                    .unwrap_or_else(|| "HEAD".into()),
                branch: None,
                start_from_origin: None,
            }
        } else {
            WorkspaceStrategy::Root { branch: None }
        };
    let launch = ThreadLaunchInput {
        command_id: command_id(),
        creation_source: Some(CreationSource::Web),
        thread_id: Some(thread_id.into()),
        reuse_existing_thread: None,
        project_id: project.clone().into(),
        title: if title.is_empty() {
            "New thread".to_owned()
        } else {
            title
        },
        generate_title: Some(true),
        model_selection: selection,
        runtime_mode: composer_runtime_mode(model).as_str().into(),
        interaction_mode: composer_interaction_mode(model).as_str().into(),
        workspace_strategy,
        initial_message: Some(InitialMessage {
            message_id: Some(message_id.into()),
            text: text.clone(),
            context: None,
            attachments,
            output_schema: None,
        }),
        issue: issue
            .as_ref()
            .map(|draft| domovoi_model::typed::ThreadLaunchIssue {
                issue: draft.issue.clone(),
                assign_to_me: Some(draft.assign),
            }),
        created_by: None,
        delegated_from: None,
    };
    let request = requests::orchestration_launch_thread(launch);
    let shown_title = issue
        .as_ref()
        .map_or_else(|| launch_title(&text), |draft| draft.label.clone());
    let out = Outgoing {
        request,
        message_id: None,
        route: Route::Launch(thread_id.to_owned()),
        label: "Start thread".into(),
        draft_key: key,
        text: text.clone(),
        sent_ms: model.now_ms,
        model_edits,
        project_model,
    };
    let sent = send_outgoing(model, out);
    let pr_link = model.composer.pending_pr_link.take();
    // Shown at once, as the server will have it: the thread open, listed,
    // with its first message on its way.
    model.starting_thread = Some(Launching {
        issue,
        pr_link,
        id: thread_id.to_owned(),
        project_id: project.clone(),
        title: shown_title,
        message_id: message_id.to_owned(),
        text,
    });
    open_launching(model, thread_id);
    sent.and(render())
}

/// What the sidebar and the page call a thread being started.
pub(super) fn launch_title(text: &str) -> String {
    let title: String = text
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect();
    if title.trim().is_empty() {
        "New thread".to_owned()
    } else {
        title
    }
}

/// Opens the thread being started, before the server has it: nothing to
/// subscribe to yet (`opened_launched` does once it is made).
pub(super) fn open_launching(model: &mut Model, thread_id: &str) {
    model.route = "thread".into();
    model.open_thread(Some(thread_id.to_owned()));
    // Nothing of it to load yet: it shows the message on its way.
    model.thread = None;
    model.thread_sequence = 0;
    model.thread_loading = false;
}

/// The server made the thread being started: its stream, and the visit an
/// opened thread gets, if it is still the one open.
pub fn opened_launched(model: &mut Model, thread_id: &str) -> Cmd {
    if model.selected_thread.as_deref() != Some(thread_id) || model.route != "thread" {
        return Command::done();
    }
    if model.rpc.has(&Route::Thread(thread_id.into())) {
        return render();
    }
    let visit = ThreadVisit {
        command_id: command_id(),
        thread_id: thread_id.into(),
        visited_at: now(model),
        opened: Some(true),
        search_query: None,
    };
    let mut cmds = vec![
        subscribe_thread(model, thread_id),
        dispatch(model, visit, "Open thread"),
        refresh_context(model),
        adopt_terminals(model),
    ];
    if let Some(link) = model
        .starting_thread
        .as_mut()
        .filter(|l| l.id == thread_id)
        .and_then(|l| l.pr_link.take())
    {
        let cmd = ThreadPullRequestLink {
            command_id: command_id(),
            thread_id: thread_id.into(),
            host: link.host,
            repository: link.repository,
            number: link.number,
            url: link.url,
            source: PullRequestLinkSource::Manual,
            repository_web_url: None,
        };
        cmds.push(dispatch(model, cmd, "Link pull request"));
    }
    Command::all(cmds).and(render())
}

/// The thread being started was not: it leaves the list, and its page goes
/// back to a new thread's, where the text is given back.
pub fn launch_failed(model: &mut Model, thread_id: &str) -> Cmd {
    let Some(launching) = model.starting_thread.take_if(|l| l.id == thread_id) else {
        return Command::done();
    };
    if model.selected_thread.as_deref() == Some(thread_id) {
        let cmd = start_new_thread(model, Some(launching.project_id));
        if let Some(issue) = launching.issue {
            model.composer.issue_drafts.insert(model.draft_key(), issue);
            model.composer.issue_handoff = model.composer.issue_handoff.wrapping_add(1);
        }
        return cmd;
    }
    Command::done()
}

/// A server that doesn't answer a send within this long (while connected)
/// gets the text back into the composer.
pub const SEND_TIMEOUT_MS: i64 = 90_000;

pub(crate) fn send_outgoing(model: &mut Model, out: Outgoing) -> Cmd {
    let cmd = call(model, out.request.clone(), out.route.clone());
    model.composer.outbox.push(out);
    cmd
}

/// Takes a send off the outbox once the server answered it.
pub fn outbox_done(model: &mut Model, route: &Route) -> Option<Outgoing> {
    let i = model
        .composer
        .outbox
        .iter()
        .position(|o| &o.route == route)?;
    let out = model.composer.outbox.remove(i);
    if matches!(route, Route::Launch(_)) {
        model.composer.sending = false;
    }
    Some(out)
}

pub fn model_send_accepted(model: &mut Model, out: Option<Outgoing>, sequence: Option<u64>) {
    let Some(out) = out else {
        return;
    };
    if let Some(used) = &out.project_model {
        remember_project_model(model, &used.environment_id, &used.project_id, &used.model);
    }
    if model.last_used_model_selections.is_some()
        && let (Some(edits), Some(sequence)) = (out.model_edits, sequence)
    {
        model.composer.accepted_model_edits.push((sequence, edits));
        retire_accepted_model_edits(model);
    }
}

pub fn receive_last_used_model_selections(
    model: &mut Model,
    selections: Option<Vec<LastUsedModelSelection>>,
) {
    model.last_used_model_selections = selections;
    retire_accepted_model_edits(model);
}

pub(super) fn retire_accepted_model_edits(model: &mut Model) {
    let Some(sequence) = model
        .last_used_model_selections
        .iter()
        .flatten()
        .map(|entry| entry.sequence)
        .max()
    else {
        return;
    };
    let edits = &mut model.composer.model_edits;
    model
        .composer
        .accepted_model_edits
        .retain(|(accepted_at, used)| {
            if *accepted_at > sequence {
                return true;
            }
            if let Some(options) = edits.get_mut(&used.key) {
                options.retain(|_, option| option.revision > used.revision);
                if options.is_empty() {
                    edits.remove(&used.key);
                }
            }
            false
        });
}

/// A send that didn't arrive: its text goes back where it was typed, unless
/// something new was typed there since.
pub fn give_back(model: &mut Model, out: &Outgoing) {
    let draft = model
        .composer
        .drafts
        .entry(out.draft_key.clone())
        .or_default();
    if draft.trim().is_empty() && !out.text.is_empty() {
        *draft = out.text.clone();
        model.composer.draft_revision += 1;
    }
}

pub fn select_thread(model: &mut Model, thread_id: String) -> Cmd {
    select_thread_with_defer(model, thread_id, false)
}

pub(super) fn select_thread_for_presentation(model: &mut Model, thread_id: String) -> Cmd {
    select_thread_with_defer(model, thread_id, true)
}

fn select_thread_with_defer(model: &mut Model, thread_id: String, defer_inspector: bool) -> Cmd {
    model.search.focused = false;
    // A bot with no chat yet: opening it makes one.
    if let Some(bot) = thread_id.strip_prefix(crate::bots::UNOPENED) {
        let id = bot.to_owned();
        return crate::bots::act(model, crate::bots::BotAction::Chat { id });
    }
    // A side chat (from a notification or a link) opens beside its thread.
    if let Some(parent) = crate::side_chat::parent_of(model, &thread_id) {
        let opened = open_selected_thread(model, parent, defer_inspector);
        return opened.and(crate::side_chat::open(model, thread_id));
    }
    open_selected_thread(model, thread_id, defer_inspector)
}

pub(super) fn dispatch_thread_visit(model: &mut Model, thread_id: &str) -> Cmd {
    let visit = ThreadVisit {
        command_id: command_id(),
        thread_id: thread_id.into(),
        visited_at: now(model),
        opened: Some(true),
        search_query: None,
    };
    dispatch(model, visit, "Open thread")
}

pub(super) fn open_selected_thread(
    model: &mut Model,
    thread_id: String,
    defer_inspector: bool,
) -> Cmd {
    model.composer.issue_picker = None;
    if model.selected_thread.as_deref() != Some(thread_id.as_str()) {
        // Mobile tools are temporary screens tied to the thread they were opened on.
        if model.surface == "mobile" {
            model.panel.open = false;
        }
        model.panel.files.artifact_preview = None;
        model.panel.files.preview = None;
        model.panel.artifacts.active_id = None;
        model.panel.artifacts.active_version = None;
        model.panel.artifacts.file_read = None;
        model.panel.artifacts.preview_url = None;
        model.panel.diff.loaded = false;
    }
    if model.selected_thread.as_deref() == Some(thread_id.as_str()) && model.route == "thread" {
        return render();
    }
    let project = model
        .thread_shell(&thread_id)
        .map(|t| t.project_id.as_str().to_owned());
    let mut cmds = vec![
        crate::side_chat::leave_for(model, Some(&thread_id)),
        crate::task_inspector::leave_for(model, Some(&thread_id)),
    ];
    cmds.extend([
        unsubscribe_threads(model, Some(&thread_id)),
        detach_terminals(model),
    ]);
    model.route = "thread".into();
    model.held_section = crate::sidebar::hold_for(model, &thread_id);
    model.drafts_dirty = true;
    if project.is_some() {
        model.selected_project = project;
    }
    // The thread left is kept; one opened lately is shown at once, as it was,
    // and its stream resumes after what it had.
    model.open_thread(Some(thread_id.clone()));
    model.defer_artifact_history =
        defer_inspector && model.panel.open && model.panel.tab == "artifacts";
    model.defer_artifact_presence = defer_inspector;
    let defer_visit = defer_inspector && model.surface != "mobile";
    model.pending_thread_visit = defer_visit.then(|| thread_id.clone());
    model.composer.mention = None;
    model.composer.attachments.clear();
    if model.thread.is_none() && (model.from_cache || model.connection != Connection::Connected) {
        cmds.push(crate::offline::load_thread_cache(model, &thread_id));
    }
    cmds.push(subscribe_thread(model, &thread_id));
    cmds.push(request_asset_urls(model));
    if !defer_visit {
        cmds.push(dispatch_thread_visit(model, &thread_id));
    }
    cmds.push(refresh_context(model));
    cmds.push(adopt_terminals(model));
    Command::all(cmds).and(render())
}

/// The next folder of an import: its project first when it has none, then
/// its sessions. Done when the queue is empty.
pub fn import_next(model: &mut Model) -> Cmd {
    if model.sessions.queue.is_empty() {
        return Command::done();
    }
    let (path, existing) = model.sessions.queue.remove(0);
    match existing {
        Some(project_id) => import_sessions(model, &path, &project_id),
        None => {
            let title = model
                .sessions
                .candidates
                .iter()
                .find(|c| c.path == path)
                .map(|c| c.title.clone())
                .unwrap_or_else(|| crate::tools::file_name(&path).to_owned());
            let project_id = uuid();
            let create = ProjectChange::Create {
                project: &ProjectId::from(project_id.as_str()),
                title: &title,
                workspace_root: &path,
            };
            call(
                model,
                requests::projects_mutate(&uuid(), create),
                Route::ImportProject { path, project_id },
            )
        }
    }
}

pub fn import_sessions(model: &mut Model, path: &str, project_id: &str) -> Cmd {
    call(
        model,
        requests::agent_sessions_import(&project_id.into(), path),
        Route::ImportSessions(path.to_owned()),
    )
}
