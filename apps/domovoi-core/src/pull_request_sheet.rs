use std::collections::HashSet;

use crux_core::{Command, render::render};
use domovoi_model::typed::{
    Actor, CreationSource, GitResolvePullRequestResult, PullRequestLink, PullRequestLinkSource,
    PullRequestPrepareInput, PullRequestPrepareResult, PullRequestState, PullRequestWatchPolicy,
    PullRequestWatchUntil, StackedPullRequest, ThreadShell,
    command::{
        MessageDispatch, ThreadPullRequestLink, ThreadPullRequestUnlink, ThreadPullRequestWatch,
    },
};

use crate::{
    app::Event,
    commit_draft,
    model::{Connection, Model},
    requests,
    rpc::Route,
    update::{Cmd, call, dispatch, uuid},
    view::{PullRequestFileView, PullRequestSheetView, PullRequestStatusView},
};

pub struct Sheet {
    id: String,
    thread: String,
    cwd: String,
    prepared: Option<PullRequestPrepareResult>,
    title: Option<String>,
    body: Option<String>,
    base: Option<String>,
    ticket: String,
    template: Option<String>,
    draft: bool,
    /// Opened from the Git view: its commit takes the message drafted there.
    from_git: bool,
    selected: HashSet<String>,
    loading: bool,
    generation: Option<Generation>,
    notice: Option<String>,
    action: Option<String>,
}

#[derive(Default)]
struct Generation {
    title_edited: bool,
    body_edited: bool,
}

impl Sheet {
    fn cancel_generation(&mut self) {
        if self.generation.take().is_some() {
            self.id = uuid();
        }
    }
}

/// Parses `(host, repository)` from a GitHub or GitLab pull/merge request URL.
pub fn parse_pr_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if let Some((repo, _)) = path.split_once("/-/merge_requests/") {
        let repo = repo.trim_matches('/');
        if !host.is_empty() && !repo.is_empty() {
            return Some((host.to_owned(), repo.to_owned()));
        }
    }
    if let Some((repo, _)) = path.split_once("/pull/") {
        let repo = repo.trim_matches('/');
        if !host.is_empty() && !repo.is_empty() {
            return Some((host.to_owned(), repo.to_owned()));
        }
    }
    None
}

pub fn link_key(shell: &ThreadShell, link: &PullRequestLink) -> String {
    format!("{}#{}#{}", shell.project_id, link.repository, link.number)
}

pub fn link_state(link: &PullRequestLink) -> &str {
    link.snapshot
        .as_ref()
        .map(|s| {
            if s.is_draft && s.state == PullRequestState::Open {
                "draft"
            } else {
                s.state.as_str()
            }
        })
        .unwrap_or_default()
}

pub fn active_link(shell: &ThreadShell) -> Option<&PullRequestLink> {
    let links = || {
        shell
            .pull_requests
            .iter()
            .flatten()
            .filter(|link| link.source != PullRequestLinkSource::StackDismissed)
    };
    links()
        .find(|link| link.watch.is_some())
        .or_else(|| {
            links().find(|link| {
                link.snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.state == PullRequestState::Open)
            })
        })
        .or_else(|| links().next())
}

pub fn available(model: &Model) -> bool {
    model.connection == Connection::Connected
        && model.selected_thread.as_deref().is_some_and(|id| {
            let Some(shell) = model.thread_shell(id) else {
                return false;
            };
            if shell.archived_at.is_some() {
                return false;
            }
            let Some(cwd) = model.thread_cwd(id) else {
                return false;
            };
            // When git status for this folder is known, require a git repo
            // whose remote is on a host this flow supports (GitHub or GitLab).
            if model.panel.git.cwd == cwd
                && let Some(local) = &model.panel.git.local
                && (!local.is_repo
                    || !local.has_primary_remote
                    || model.pull_request_tab_availability()
                        == crate::client::TabAvailability::Absent)
            {
                return false;
            }
            // Don't offer "Create PR" if this thread already has an open PR on its branch.
            let has_open_pr = shell.pull_requests.iter().flatten().any(|link| {
                link.source != PullRequestLinkSource::StackDismissed
                    && link
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.state == PullRequestState::Open)
            });
            !has_open_pr
        })
}

fn prepare(model: &mut Model, generate: bool) -> Cmd {
    let Some(sheet) = model.pages.pull_request_sheet.as_ref() else {
        return Command::done();
    };
    let request = requests::git_prepare_pull_request(&PullRequestPrepareInput {
        thread_id: Some(sheet.thread.as_str().into()),
        cwd: sheet.cwd.clone(),
        base_branch: sheet.base.clone(),
        generate: Some(generate),
        ticket_reference: generate
            .then(|| sheet.ticket.trim().to_owned())
            .filter(|key| !key.is_empty()),
        template_path: sheet.template.clone(),
        file_paths: generate.then(|| selected_paths(sheet).map(str::to_owned).collect()),
    });
    call(
        model,
        request,
        Route::PreparePullRequest(sheet.id.clone(), generate),
    )
    .and(render())
}

pub fn update(model: &mut Model, event: Event) -> Cmd {
    let Some(thread) = model.selected_thread.clone() else {
        return Command::done();
    };
    match event {
        Event::PreparePullRequest if available(model) => {
            if model
                .pages
                .pull_request_sheet
                .as_ref()
                .is_some_and(|sheet| sheet.action.is_some())
            {
                return Command::done();
            }
            let Some(cwd) = model.thread_cwd(&thread) else {
                return Command::done();
            };
            model.pages.pull_request_sheet = Some(Sheet {
                id: uuid(),
                thread,
                cwd,
                prepared: None,
                title: None,
                body: None,
                base: None,
                ticket: String::new(),
                template: None,
                draft: false,
                from_git: false,
                selected: HashSet::new(),
                loading: true,
                generation: None,
                notice: None,
                action: None,
            });
            prepare(model, false)
        }
        Event::ClosePullRequestSheet => {
            if model
                .pages
                .pull_request_sheet
                .as_ref()
                .is_some_and(|sheet| sheet.action.is_none())
            {
                model.pages.pull_request_sheet = None;
            }
            render()
        }
        Event::WatchPullRequest { key, until } => {
            let Some(shell) = model.thread_shell(&thread) else {
                return Command::done();
            };
            let link = shell
                .pull_requests
                .iter()
                .flatten()
                .filter(|link| link.source != PullRequestLinkSource::StackDismissed)
                .find(|link| key.is_empty() || link_key(shell, link) == key)
                .or_else(|| active_link(shell));
            let Some(link) = link else {
                return Command::done();
            };
            let watching = !until.is_empty();
            let watch_until = match until.as_str() {
                "checks" => Some(PullRequestWatchUntil::Checks),
                "merged" => Some(PullRequestWatchUntil::Merged),
                _ => None,
            };
            let command = ThreadPullRequestWatch {
                command_id: uuid().into(),
                thread_id: thread.into(),
                host: link.host.clone(),
                repository: link.repository.clone(),
                number: link.number,
                watching,
                until: watch_until,
                checks_pending: watching.then_some(true),
                link: None,
                policy: watching.then_some(PullRequestWatchPolicy {
                    wake_on_failed_checks: true,
                    wake_on_passed: true,
                    wake_on_merged: false,
                    max_fix_attempts: 3,
                }),
            };
            let label = if watching {
                "Watch pull request"
            } else {
                "Stop following pull request"
            };
            dispatch(model, command, label)
        }
        Event::UnlinkPullRequest { key } => {
            let Some(shell) = model.thread_shell(&thread) else {
                return Command::done();
            };
            let Some(link) = shell
                .pull_requests
                .iter()
                .flatten()
                .filter(|link| link.source != PullRequestLinkSource::StackDismissed)
                .find(|link| link_key(shell, link) == key)
                .or_else(|| active_link(shell))
            else {
                return Command::done();
            };
            let command = ThreadPullRequestUnlink {
                command_id: uuid().into(),
                thread_id: thread.into(),
                host: link.host.clone(),
                repository: link.repository.clone(),
                number: link.number,
            };
            dispatch(model, command, "Unlink pull request")
        }
        Event::LinkPullRequest { reference } => {
            let trimmed = reference.trim();
            if trimmed.is_empty() {
                return Command::done();
            }
            let Some(cwd) = model.thread_cwd(&thread) else {
                model.toast(
                    "error",
                    "This thread has no working folder to resolve a pull request.",
                );
                return render();
            };
            call(
                model,
                requests::git_resolve_pull_request(&cwd, trimmed),
                Route::PullRequestResolveLink(thread),
            )
            .and(render())
        }
        Event::HandReviewCommentsToAgent => {
            let Some(link) = model.thread_shell(&thread).and_then(active_link) else {
                return Command::done();
            };
            let text = format!(
                "Read the review comments for pull request #{} in {} on {} using the reviews section of pull_request_read. Address the feedback you agree with in the code. Leave replies and review-thread resolution to me.",
                link.number, link.repository, link.host
            );
            let id = uuid();
            let message_id = uuid();
            let command = MessageDispatch::new(
                id.as_str(),
                thread.as_str(),
                message_id.as_str(),
                text.as_str(),
                Actor::User,
                CreationSource::Web,
            );
            dispatch(model, command, "Hand review comments to agent")
        }
        event => {
            let Some((cwd, writing)) = model
                .pages
                .pull_request_sheet
                .as_ref()
                .map(|sheet| (sheet.cwd.clone(), commits_while_writing(model, sheet)))
            else {
                return Command::done();
            };
            let busy = commit_draft::busy(model, &cwd);
            let (drafted_subject, drafted_description) = commit_draft::message(model, &cwd);
            let Some(sheet) = model
                .pages
                .pull_request_sheet
                .as_mut()
                .filter(|sheet| sheet.thread == thread && sheet.action.is_none())
            else {
                return Command::done();
            };
            match event {
                Event::SetPullRequestSheetField { field, value } => match field.as_str() {
                    "title" => {
                        sheet.title = Some(value);
                        if let Some(generation) = &mut sheet.generation {
                            generation.title_edited = true;
                        }
                    }
                    "body" => {
                        sheet.body = Some(value);
                        if let Some(generation) = &mut sheet.generation {
                            generation.body_edited = true;
                        }
                    }
                    "ticket"
                        if sheet.ticket != value
                            && sheet
                                .prepared
                                .as_ref()
                                .is_some_and(|pr| pr.closing.is_empty()) =>
                    {
                        sheet.ticket = value;
                        sheet.cancel_generation();
                    }
                    "base"
                        if sheet.base.as_ref() != Some(&value)
                            && sheet
                                .prepared
                                .as_ref()
                                .is_some_and(|pr| pr.base_branches.contains(&value)) =>
                    {
                        sheet.base = Some(value);
                        sheet.generation = None;
                        sheet.id = uuid();
                        sheet.loading = true;
                        sheet.notice = None;
                        return prepare(model, false);
                    }
                    "template"
                        if sheet.template.as_ref() != Some(&value)
                            && sheet
                                .prepared
                                .as_ref()
                                .is_some_and(|pr| pr.template_paths.contains(&value)) =>
                    {
                        sheet.template = Some(value);
                        sheet.generation = None;
                        sheet.id = uuid();
                        sheet.loading = true;
                        sheet.notice = None;
                        return prepare(model, false);
                    }
                    "draft" => sheet.draft = value == "true",
                    _ => {}
                },
                Event::TogglePullRequestFile { path }
                    if sheet
                        .prepared
                        .as_ref()
                        .is_some_and(|pr| pr.dirty_files.iter().any(|file| file.path == path)) =>
                {
                    if !sheet.selected.remove(&path) {
                        sheet.selected.insert(path);
                    }
                    sheet.cancel_generation();
                }
                Event::GeneratePullRequestDraft
                    if model.connection == Connection::Connected
                        && !busy
                        && sheet
                            .prepared
                            .as_ref()
                            .is_some_and(|pr| can_generate(sheet, pr)) =>
                {
                    sheet.id = uuid();
                    sheet.generation = Some(Generation::default());
                    sheet.notice = None;
                    return prepare(model, true);
                }
                Event::CreatePullRequest
                    if model.connection == Connection::Connected && !busy && !writing =>
                {
                    let Some(pr) = sheet.prepared.as_ref().filter(|pr| can_create(sheet, pr))
                    else {
                        return Command::done();
                    };
                    let action_id = uuid();
                    let paths: Vec<_> = selected_paths(sheet).collect();
                    let pull_request = StackedPullRequest {
                        title: title(sheet, pr).trim().to_owned(),
                        body: body(sheet, pr),
                        draft: Some(sheet.draft && pr.supports_draft),
                        base_branch: Some(pr.base_branch.clone()),
                    };
                    let message = match (sheet.from_git, drafted_subject.is_empty()) {
                        (true, false) => (drafted_subject.as_str(), drafted_description.as_str()),
                        (true, true) => (pull_request.title.as_str(), drafted_description.as_str()),
                        (false, _) => (pull_request.title.as_str(), ""),
                    };
                    let request = requests::git_create_reviewed_pull_request(
                        &action_id,
                        &sheet.cwd,
                        &sheet.thread,
                        pr.on_default_branch,
                        &paths,
                        &pull_request,
                        message,
                    );
                    let (sends_draft, commits) = (sheet.from_git, !paths.is_empty());
                    sheet.action = Some(action_id.clone());
                    sheet.notice = None;
                    commit_draft::action_started(model, &cwd, &action_id, sends_draft, commits);
                    return call(model, request, Route::GitAction(action_id)).and(render());
                }
                _ => {}
            }
            render()
        }
    }
}

/// The sheet would commit files a message is being written for.
fn commits_while_writing(model: &Model, sheet: &Sheet) -> bool {
    !sheet.selected.is_empty() && commit_draft::generating(model, &sheet.cwd)
}

fn title<'a>(sheet: &'a Sheet, pr: &'a PullRequestPrepareResult) -> &'a str {
    sheet.title.as_deref().or(pr.title.as_deref()).unwrap_or("")
}

fn body(sheet: &Sheet, pr: &PullRequestPrepareResult) -> String {
    sheet
        .body
        .clone()
        .or_else(|| pr.body.clone())
        .unwrap_or_else(|| {
            pr.closing
                .iter()
                .map(|closing| closing.reference.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
}

fn selected_paths(sheet: &Sheet) -> impl Iterator<Item = &str> {
    sheet
        .prepared
        .iter()
        .flat_map(|pr| &pr.dirty_files)
        .filter(|file| sheet.selected.contains(&file.path))
        .map(|file| file.path.as_str())
}

fn ready(sheet: &Sheet, pr: &PullRequestPrepareResult) -> bool {
    sheet.action.is_none()
        && !sheet.loading
        && sheet.generation.is_none()
        && pr.unavailable.is_none()
        && pr.existing.is_none()
        && (!sheet.selected.is_empty() || (!pr.on_default_branch && pr.commits_ahead_of_base > 0))
}

fn can_create(sheet: &Sheet, pr: &PullRequestPrepareResult) -> bool {
    ready(sheet, pr) && !title(sheet, pr).trim().is_empty()
}

fn can_generate(sheet: &Sheet, pr: &PullRequestPrepareResult) -> bool {
    ready(sheet, pr) && (pr.template_paths.is_empty() || pr.template_path.is_some())
}

pub fn reply(
    model: &mut Model,
    id: &str,
    generate: bool,
    result: Result<PullRequestPrepareResult, String>,
) -> Vec<Cmd> {
    let worktree = model
        .pages
        .pull_request_sheet
        .as_ref()
        .and_then(|sheet| model.thread_shell(&sheet.thread))
        .is_some_and(|shell| shell.worktree_path.is_some());
    let Some(sheet) = model
        .pages
        .pull_request_sheet
        .as_mut()
        .filter(|sheet| sheet.id == id)
    else {
        return vec![];
    };
    let generation = if generate {
        let Some(generation) = sheet.generation.take() else {
            return vec![];
        };
        Some(generation)
    } else {
        sheet.loading = false;
        None
    };
    match result {
        Ok(mut pr) => {
            if sheet.prepared.is_none() && worktree {
                sheet
                    .selected
                    .extend(pr.dirty_files.iter().map(|file| file.path.clone()));
            }
            sheet.notice = pr
                .unavailable
                .as_ref()
                .map(|reason| reason.detail.clone())
                .or(pr.generation_error.clone());
            sheet
                .selected
                .retain(|path| pr.dirty_files.iter().any(|file| &file.path == path));
            if let Some(generation) = generation {
                if pr.unavailable.is_none()
                    && pr.existing.is_none()
                    && pr.generation_error.is_none()
                {
                    match (pr.title.take(), pr.body.take()) {
                        (Some(title), Some(body)) => {
                            if !generation.title_edited {
                                sheet.title = Some(title);
                            }
                            if !generation.body_edited {
                                sheet.body = Some(body);
                            }
                        }
                        _ => {
                            sheet.notice =
                                Some("The model did not return a title and description.".into())
                        }
                    }
                }
                // Generation replies may carry fallback text. Keep the seed already shown.
                if let Some(previous) = &sheet.prepared {
                    pr.title.clone_from(&previous.title);
                    pr.body.clone_from(&previous.body);
                }
            }
            sheet.base = Some(pr.base_branch.clone());
            sheet.template.clone_from(&pr.template_path);
            sheet.prepared = Some(pr);
        }
        Err(error) => {
            sheet.notice = Some(error);
            if !generate {
                sheet.base = sheet.prepared.as_ref().map(|pr| pr.base_branch.clone());
                sheet.template = sheet
                    .prepared
                    .as_ref()
                    .and_then(|pr| pr.template_path.clone());
            }
        }
    }
    vec![render()]
}

pub fn finish(model: &mut Model, id: &str, error: Option<String>) {
    let Some(sheet) = model
        .pages
        .pull_request_sheet
        .as_mut()
        .filter(|sheet| sheet.action.as_deref() == Some(id))
    else {
        return;
    };
    if let Some(error) = error {
        sheet.action = None;
        sheet.notice = Some(error);
    } else {
        model.pages.pull_request_sheet = None;
    }
}

pub fn view(model: &Model, thread: &str) -> Option<PullRequestSheetView> {
    let sheet = model
        .pages
        .pull_request_sheet
        .as_ref()
        .filter(|sheet| sheet.thread == thread)?;
    let mut view = PullRequestSheetView {
        pr_sheet_loading: sheet.loading || sheet.action.is_some(),
        pr_sheet_progress: sheet
            .action
            .as_ref()
            .and_then(|_| model.panel.git.progress.last().cloned()),
        pr_sheet_generating: sheet.generation.is_some(),
        pr_sheet_notice: sheet.notice.clone(),
        ..Default::default()
    };
    if let Some(pr) = &sheet.prepared {
        view.pr_sheet_title = title(sheet, pr).into();
        view.pr_sheet_body = body(sheet, pr);
        view.pr_sheet_draft = sheet.draft;
        view.pr_sheet_supports_draft = pr.supports_draft;
        view.pr_sheet_repository = pr.repository.clone();
        view.pr_sheet_base = sheet.base.clone().unwrap_or_else(|| pr.base_branch.clone());
        view.pr_sheet_bases = pr.base_branches.clone();
        view.pr_sheet_branch = pr.new_branch.clone().or_else(|| pr.branch.clone());
        view.pr_sheet_existing_url = pr.existing.as_ref().map(|existing| existing.url.clone());
        if pr.unavailable.is_none() && pr.existing.is_none() {
            view.pr_sheet_linked_ticket = pr
                .closing
                .first()
                .map(|closing| closing.display_key.clone());
            view.pr_sheet_ticket = view
                .pr_sheet_linked_ticket
                .is_none()
                .then(|| sheet.ticket.clone());
            view.pr_sheet_templates.clone_from(&pr.template_paths);
            view.pr_sheet_template.clone_from(&sheet.template);
        }
        view.pr_sheet_files = pr
            .dirty_files
            .iter()
            .map(|file| PullRequestFileView {
                pr_file_path: file.path.clone(),
                pr_file_selected: sheet.selected.contains(&file.path),
            })
            .collect();
        view.pr_sheet_can_create = model.connection == Connection::Connected
            && !commit_draft::busy(model, &sheet.cwd)
            && !commits_while_writing(model, sheet)
            && can_create(sheet, pr);
        view.pr_sheet_can_generate = model.connection == Connection::Connected
            && !commit_draft::busy(model, &sheet.cwd)
            && can_generate(sheet, pr);
    }
    Some(view)
}

pub fn resolve_link_reply(
    model: &mut Model,
    thread_id: &str,
    resolved: Result<GitResolvePullRequestResult, String>,
) -> Cmd {
    let pr = match resolved {
        Ok(res) => res.pull_request,
        Err(err) => {
            model.toast("error", format!("Link pull request: {err}"));
            return render();
        }
    };
    let Some((host, repository)) = parse_pr_url(&pr.url) else {
        model.toast(
            "error",
            "Could not determine the repository from the pull request URL.",
        );
        return render();
    };
    let command = ThreadPullRequestLink {
        command_id: uuid().into(),
        thread_id: thread_id.into(),
        host,
        repository,
        number: pr.number,
        url: pr.url,
        source: PullRequestLinkSource::Manual,
        repository_web_url: None,
    };
    dispatch(model, command, "Link pull request")
}

pub fn status(shell: &ThreadShell) -> Option<PullRequestStatusView> {
    let link = active_link(shell)?;
    let snapshot = link.snapshot.as_ref();
    let is_open = snapshot.is_some_and(|s| s.state == PullRequestState::Open);
    let unresolved = if is_open {
        snapshot
            .and_then(|s| s.unresolved_review_threads)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    } else {
        0
    };
    Some(PullRequestStatusView {
        pr_status_key: link_key(shell, link),
        pr_status_number: u32::try_from(link.number).unwrap_or(u32::MAX),
        pr_status_title: snapshot.map(|s| s.title.clone()).unwrap_or_default(),
        pr_status_state: link_state(link).to_owned(),
        pr_status_url: link.url.clone(),
        pr_status_checks: is_open
            .then(|| {
                snapshot
                    .and_then(|s| s.checks_state.as_ref()?.as_ref())
                    .map(|s| s.as_str().into())
            })
            .flatten(),
        pr_status_review: is_open
            .then(|| {
                snapshot
                    .and_then(|s| s.review_decision.as_ref()?.as_ref())
                    .map(|s| s.as_str().into())
            })
            .flatten(),
        pr_status_following: is_open && link.watch.is_some(),
        pr_status_unresolved_count: unresolved,
    })
}

pub fn disconnected(model: &mut Model) {
    if let Some(sheet) = &mut model.pages.pull_request_sheet {
        if sheet.generation.is_some() {
            sheet.cancel_generation();
            sheet.notice = Some(
                "The connection dropped during generation. Try again once reconnected.".into(),
            );
        }
        if sheet.action.is_none() && !sheet.loading {
            return;
        }
        let creating = sheet.action.take().is_some();
        sheet.loading = false;
        sheet.prepared = None;
        sheet.notice = Some(if creating {
            "The connection dropped during creation. Reopen the sheet to check the branch before retrying."
        } else {
            "The connection dropped while preparing the pull request. Reopen the sheet to retry."
        }.into());
    }
}

pub fn open_from_git(model: &mut Model) -> Cmd {
    let cmd = update(model, Event::PreparePullRequest);
    if let Some(sheet) = model
        .pages
        .pull_request_sheet
        .as_mut()
        .filter(|sheet| sheet.action.is_none())
    {
        sheet.from_git = true;
    }
    cmd
}
