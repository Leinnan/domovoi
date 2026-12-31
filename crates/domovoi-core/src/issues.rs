use crux_core::{Command, render::render};
use std::collections::BTreeMap;

use domovoi_model::typed::{
    IssueCommentInput, IssueCommentsPage, IssueCommentsPageInput, IssueCreateInput,
    IssueCreateResult, IssueDetail, IssueListInput, IssueListResult, IssueListState, IssueRef,
    IssueResolveInput, IssueResolveResult, IssueScopeRef, IssueSetStateInput, IssueStateCategory,
    IssueSummary, IssueTemplate, IssueTemplateList, IssueTrackerBindProjectInput,
    IssueTrackerConnectInput, IssueTrackerProjectBinding, PullRequestState, ThreadShell,
};

use crate::{
    app::Event,
    model::{Connection, Model},
    requests,
    rpc::Route,
    update::{Cmd, call, select_thread, start_new_thread_with_probe},
    view::{
        IssueComposeView, IssueDetailView, IssuePickerView, IssueRelatedPullRequestView,
        IssueRowView, IssueStateChoiceView, IssueTemplateView, IssueWriteView, IssuesView,
        WorkCommentView,
    },
};

/// The project's own issues (not a search/continuation), used to keep the probe cache warm.
pub fn record_probe_list(model: &mut Model, project_id: &str, list: &IssueListResult) {
    let has_errors = !list.errors.is_empty();
    let unconfigured = list.trackers.iter().any(|tracker| !tracker.configured);
    let revision = model
        .composer
        .issue_probes
        .get(project_id)
        .map(|p| p.revision)
        .unwrap_or(0);
    let probe = if list.scopes.as_ref().is_some_and(Vec::is_empty) {
        IssueProbe {
            state: IssueProbeState::Ready,
            has_tracker: false,
            open_refs: vec![],
            has_more: false,
            revision,
        }
    } else if has_errors || unconfigured {
        IssueProbe {
            state: IssueProbeState::Failed,
            has_tracker: true,
            open_refs: vec![],
            has_more: false,
            revision,
        }
    } else {
        IssueProbe {
            state: IssueProbeState::Ready,
            has_tracker: true,
            open_refs: list.entries.iter().map(entry_ref).collect(),
            has_more: !list.next_cursors.is_empty(),
            revision,
        }
    };
    model
        .composer
        .issue_probes
        .insert(project_id.to_owned(), probe);
}

pub fn clear_probes(model: &mut Model) {
    model.composer.issue_probes.clear();
}

pub fn clear_probe(model: &mut Model, project_id: &str) {
    model.composer.issue_probes.remove(project_id);
}

pub(crate) fn project_is_scratch(project: &domovoi_model::typed::ProjectShell) -> bool {
    project.workspace_root.ends_with("/scratch")
}

fn project_lacks_known_tracker(model: &Model, project_id: &str) -> bool {
    model.pages.issue_trackers_loaded
        && !model.pages.issue_trackers.bindings.contains_key(project_id)
        && model
            .project(project_id)
            .is_some_and(|p| matches!(p.repository_identity, Some(None)))
}

pub fn ensure_availability_probe(model: &mut Model) -> Cmd {
    if model.route != "new-thread"
        || model.connection != Connection::Connected
        || model.composer.existing_worktree.is_some()
    {
        return Command::done();
    }
    let Some(project_id) = model.selected_project.clone() else {
        return Command::done();
    };
    let Some(project) = model.project(&project_id) else {
        return Command::done();
    };
    if project_is_scratch(project) || project_lacks_known_tracker(model, &project_id) {
        return Command::done();
    }
    if model
        .composer
        .issue_probes
        .get(&project_id)
        .is_some_and(|p| matches!(p.state, IssueProbeState::Checking | IssueProbeState::Ready))
    {
        return Command::done();
    }
    model.composer.issue_probe_revision += 1;
    let revision = model.composer.issue_probe_revision;
    model.composer.issue_probes.insert(
        project_id.clone(),
        IssueProbe {
            state: IssueProbeState::Checking,
            has_tracker: true,
            open_refs: vec![],
            has_more: false,
            revision,
        },
    );
    let input = IssueListInput {
        state: IssueListState::Open,
        involvement: None,
        project_id: Some(project_id.as_str().into()),
        exclude_project_ids: None,
        host: None,
        limit: Some(20),
        cursors: None,
        refresh: None,
        query: None,
        labels: None,
        assignee: None,
        sort: None,
    };
    call(
        model,
        requests::issue_list(&input),
        Route::IssueAvailabilityProbe(project_id, revision),
    )
}

pub fn disabled_reason(model: &Model) -> Option<String> {
    if model.route != "new-thread" || model.composer.existing_worktree.is_some() {
        return None;
    }
    let Some(project_id) = model.selected_project.as_deref() else {
        return Some("Choose a project to attach an issue.".into());
    };
    let Some(project) = model.project(project_id) else {
        return Some("Choose a project to attach an issue.".into());
    };
    if project_is_scratch(project) {
        return Some("Threads without a project can't attach issues.".into());
    }
    if draft(model).is_none() && issue_reference(&model.draft()).is_some() {
        return None;
    }
    if project_lacks_known_tracker(model, project_id) {
        return Some("This project has no issue tracker configured.".into());
    }
    let probe = model.composer.issue_probes.get(project_id)?;
    if probe.state != IssueProbeState::Ready {
        return None;
    }
    if !probe.has_tracker {
        return Some("This project has no issue tracker configured.".into());
    }
    if !probe.has_more
        && probe
            .open_refs
            .iter()
            .all(|r| linked_thread(model, r).is_some())
    {
        return Some("No open issues available to attach in this project.".into());
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueProbeState {
    Checking,
    Failed,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueProbe {
    pub state: IssueProbeState,
    pub has_tracker: bool,
    pub open_refs: Vec<IssueRef>,
    pub has_more: bool,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueDraft {
    pub issue: IssueRef,
    pub label: String,
    pub assign: bool,
    pub can_assign: bool,
    pub workspace: Option<String>,
}

#[derive(Default)]
pub struct Issues {
    project: Option<String>,
    filter: String,
    list: IssueListResult,
    detail: Option<IssueDetail>,
    selected: Option<(IssueRef, IssueSummary)>,
    query: String,
    detail_loading: bool,
    detail_error: Option<String>,
    comments_loading: bool,
    comments_error: Option<String>,
    list_revision: u32,
    detail_revision: u32,
    loading: bool,
    notice: Option<String>,
    writes: Writes,
}

/// Filing an issue, and writing to the one that is open. The text stays in
/// the client's fields until the write lands.
#[derive(Default)]
struct Writes {
    /// Where the project browsed files its issues.
    targets: Vec<IssueScopeRef>,
    /// The targets whose tracker takes new ones.
    creatable: Vec<String>,
    /// Which target the new issue's form is for.
    scope: String,
    templates: Vec<IssueTemplate>,
    loading_templates: bool,
    /// Moves with each form opened, so a late template list is ignored.
    form: u32,
    filing: bool,
    filing_error: String,
    filed: u32,
    /// The issue a comment or a state change is on its way to.
    writing: Option<IssueRef>,
    error: String,
    commented: (Option<IssueRef>, u32),
    /// Tells a write's answer from one that was given up on.
    serial: u32,
}

impl Writes {
    /// Where a new issue of the project may go.
    fn listed(&mut self, list: &IssueListResult) {
        let Some(scopes) = &list.scopes else {
            return;
        };
        self.creatable = scopes
            .iter()
            .filter(|scope| {
                list.trackers.iter().any(|tracker| {
                    tracker.tracker == scope.tracker
                        && Some(&tracker.host) == scope.host.as_ref()
                        && tracker.configured
                        && tracker.capabilities.is_some_and(|can| can.create)
                })
            })
            .map(|scope| scope.scope.clone())
            .collect();
        self.targets = scopes.clone();
    }

    fn target(&self, scope: &str) -> Option<&IssueScopeRef> {
        let wanted = if scope.is_empty() {
            self.creatable.first()?.as_str()
        } else {
            self.creatable.iter().find(|known| *known == scope)?
        };
        self.targets.iter().find(|target| target.scope == wanted)
    }

    /// Another project's issues: nothing of this one carries over.
    fn leave_project(&mut self) {
        *self = Self {
            form: self.form + 1,
            serial: self.serial,
            filed: self.filed,
            writing: self.writing.take(),
            commented: self.commented.clone(),
            ..Self::default()
        };
    }
}

fn new_issue(model: &mut Model, scope: &str) -> Cmd {
    let writes = &mut model.pages.issues.writes;
    writes.form += 1;
    writes.filing_error.clear();
    writes.templates.clear();
    writes.loading_templates = false;
    let Some(target) = writes.target(scope).cloned() else {
        return render();
    };
    writes.scope = target.scope.clone();
    let takes_templates = model.connection == Connection::Connected;
    writes.loading_templates = takes_templates;
    let route = Route::IssueTemplates(writes.form);
    call(model, requests::issue_templates(&target), route).and(render())
}

fn create_issue(model: &mut Model, title: &str, body: String, scope: &str, template: &str) -> Cmd {
    let connected = model.connection == Connection::Connected;
    let writes = &mut model.pages.issues.writes;
    if writes.filing {
        return Command::done();
    }
    let title = title.trim();
    let refusal = if title.is_empty() {
        "Give the issue a title."
    } else if !connected {
        "Connect to the server to file the issue."
    } else {
        ""
    };
    let target = writes.target(scope).cloned();
    let Some(target) = target.filter(|_| refusal.is_empty()) else {
        writes.filing_error = if refusal.is_empty() {
            "This project's tracker does not take new issues.".into()
        } else {
            refusal.into()
        };
        return render();
    };
    let template = writes.templates.iter().find(|known| known.key == template);
    let input = IssueCreateInput {
        scope: target,
        title: title.to_owned(),
        body,
        labels: template.map(|t| t.labels.clone()).unwrap_or_default(),
        assignees: template.map(|t| t.assignees.clone()).unwrap_or_default(),
    };
    writes.filing = true;
    writes.filing_error.clear();
    writes.serial += 1;
    let route = Route::IssueCreated(writes.serial);
    call(model, requests::issue_create(&input), route).and(render())
}

/// The open issue, if `id` still names it and nothing is on its way.
fn writable_issue(model: &Model, id: &str) -> Option<IssueRef> {
    let page = &model.pages.issues;
    let (issue, _) = page.selected.as_ref()?;
    (issue_id(issue) == id && page.writes.writing.is_none()).then(|| issue.clone())
}

fn write_issue(
    model: &mut Model,
    issue: IssueRef,
    request: requests::Request,
    comment: bool,
) -> Cmd {
    let connected = model.connection == Connection::Connected;
    let writes = &mut model.pages.issues.writes;
    if !connected {
        writes.error = "Connect to the server to write to the issue.".into();
        return render();
    }
    writes.writing = Some(issue);
    writes.error.clear();
    writes.serial += 1;
    let route = if comment {
        Route::IssueCommented(writes.serial)
    } else {
        Route::IssueStateSet(writes.serial)
    };
    call(model, request, route).and(render())
}

/// Reads the open issue again, keeping what is shown until it arrives.
fn refresh_detail(model: &mut Model) -> Cmd {
    let page = &mut model.pages.issues;
    let Some((issue, _)) = &page.selected else {
        return Command::done();
    };
    page.detail_revision += 1;
    page.detail_loading = model.connection == Connection::Connected;
    page.detail_error = None;
    page.comments_loading = false;
    let route = Route::IssueDetail(page.detail_revision);
    let request = requests::issue_detail(issue);
    call(model, request, route)
}

pub fn templates_listed(
    model: &mut Model,
    form: u32,
    result: Result<IssueTemplateList, String>,
) -> Vec<Cmd> {
    let writes = &mut model.pages.issues.writes;
    if writes.form != form {
        return vec![];
    }
    writes.loading_templates = false;
    // A blank issue can still be filed without them.
    writes.templates = result.map(|list| list.templates).unwrap_or_default();
    vec![render()]
}

pub fn created(
    model: &mut Model,
    serial: u32,
    filed: Result<IssueCreateResult, String>,
) -> Vec<Cmd> {
    let writes = &mut model.pages.issues.writes;
    if writes.serial != serial && !writes.filing {
        return vec![];
    }
    writes.filing = false;
    match filed {
        Ok(issue) => {
            writes.filed += 1;
            model.toast("success", format!("Created {}.", issue.display_key));
            vec![list(model, false), render()]
        }
        Err(error) => {
            writes.filing_error = error;
            vec![render()]
        }
    }
}

pub fn written(model: &mut Model, comment: bool, result: Result<(), String>) -> Vec<Cmd> {
    let page = &mut model.pages.issues;
    let Some(issue) = page.writes.writing.take() else {
        return vec![];
    };
    let open = page
        .selected
        .as_ref()
        .is_some_and(|(open, _)| *open == issue);
    match result {
        Ok(()) if comment => {
            let count = page.writes.commented.1 + 1;
            page.writes.commented = (Some(issue), count);
            if open {
                return vec![refresh_detail(model), render()];
            }
            model.toast("success", "Comment posted.");
        }
        Ok(()) => {
            let refresh = if open {
                refresh_detail(model)
            } else {
                Command::done()
            };
            return vec![refresh, list(model, false), render()];
        }
        Err(error) if open => page.writes.error = error,
        Err(error) => model.toast("error", error),
    }
    vec![render()]
}

/// The states the open issue can be moved to, as a person would say it.
fn state_choices(issue: &IssueDetail) -> Vec<IssueStateChoiceView> {
    if !issue.writable || !issue.viewer_permissions.set_state {
        return vec![];
    }
    let closed = |category: &IssueStateCategory| *category == IssueStateCategory::Closed;
    let now = &issue.summary.state;
    issue
        .states
        .iter()
        .filter(|state| state.name != now.name)
        // GitHub cannot change why an issue was closed, only reopen it.
        .filter(|state| {
            !(issue.summary.tracker == "github" && closed(&now.category) && closed(&state.category))
        })
        .map(|state| IssueStateChoiceView {
            name: state.name.clone(),
            label: match (closed(&now.category), closed(&state.category)) {
                (true, false) if state.name == "Open" => "Reopen".into(),
                (false, true) if state.name == "Closed" => "Close".into(),
                (false, true) => format!("Close as {}", state.name.to_lowercase()),
                _ => format!("Move to {}", state.name),
            },
        })
        .collect()
}

fn write_view(page: &Issues) -> IssueWriteView {
    let writes = &page.writes;
    let detail = page.detail.as_ref();
    IssueWriteView {
        can_comment: detail.is_some_and(|issue| {
            issue.writable && issue.capabilities.comment && issue.viewer_permissions.comment
        }),
        states: detail.map(state_choices).unwrap_or_default(),
        sending: writes.writing.is_some(),
        error: writes.error.clone(),
        commented: writes.commented.1,
        commented_issue: writes
            .commented
            .0
            .as_ref()
            .map(issue_id)
            .unwrap_or_default(),
    }
}

fn compose_view(writes: &Writes) -> IssueComposeView {
    IssueComposeView {
        available: !writes.creatable.is_empty(),
        scopes: writes.creatable.clone(),
        scope: writes
            .target(&writes.scope)
            .or_else(|| writes.target(""))
            .map(|target| target.scope.clone())
            .unwrap_or_default(),
        templates: writes
            .templates
            .iter()
            .map(|template| IssueTemplateView {
                key: template.key.clone(),
                name: template.name.clone(),
                about: template.about.clone(),
                title: template.title.clone(),
                body: template.body.clone(),
            })
            .collect(),
        loading_templates: writes.loading_templates,
        sending: writes.filing,
        error: writes.filing_error.clone(),
        filed: writes.filed,
    }
}

pub fn draft(model: &Model) -> Option<&IssueDraft> {
    model
        .selected_thread
        .is_none()
        .then(|| model.composer.issue_drafts.get(&model.draft_key()))
        .flatten()
}

fn issue_ref(project: &str, summary: &IssueSummary) -> IssueRef {
    IssueRef {
        project_id: project.into(),
        tracker: summary.tracker.clone(),
        host: Some(summary.host.clone()),
        scope: summary.scope.clone(),
        key: summary.key.clone(),
    }
}

fn label(summary: &IssueSummary) -> String {
    format!("{} {}", summary.display_key, summary.title)
}

pub fn linked_thread<'a>(model: &'a Model, issue: &IssueRef) -> Option<&'a ThreadShell> {
    let key = domovoi_model::typed::ThreadIssueKey {
        tracker: issue.tracker.clone(),
        host: issue.host.clone()?,
        scope: issue.scope.clone(),
        key: issue.key.clone(),
    };
    crate::sidebar::live_threads(model).find(|thread| {
        thread
            .issues
            .iter()
            .flatten()
            .any(|link| link.is_focus() && link.key.same_issue(&key))
    })
}

fn attach(model: &mut Model, issue: IssueRef, summary: &IssueSummary, can_assign: bool) -> Cmd {
    if let Some(id) = linked_thread(model, &issue).map(|thread| thread.id.as_str().to_owned()) {
        model.composer.issue_picker = None;
        return select_thread(model, id);
    }
    let key = model.draft_key();
    model.composer.issue_drafts.insert(
        key,
        IssueDraft {
            issue,
            label: label(summary),
            assign: false,
            can_assign,
            workspace: None,
        },
    );
    model.composer.issue_picker = None;
    model.composer.existing_worktree = None;
    render()
}

impl Issues {
    fn reset_results(&mut self) {
        self.list = IssueListResult::default();
        self.detail = None;
        self.selected = None;
        self.detail_loading = false;
        self.detail_error = None;
        self.comments_loading = false;
        self.comments_error = None;
        self.writes.error.clear();
        self.detail_revision += 1;
    }
}

fn list(model: &mut Model, append: bool) -> Cmd {
    let page = &mut model.pages.issues;
    let Some(project) = page.project.as_ref() else {
        return render();
    };
    page.list_revision += 1;
    let connected = model.connection == Connection::Connected;
    if !append
        && (issue_reference(&page.query).is_some()
            || (!page.query.is_empty() && page.query.bytes().all(|b| b.is_ascii_digit())))
    {
        page.loading = connected;
        page.notice = (!connected).then(|| "Connect to the server to load issues.".into());
        let input = IssueResolveInput {
            project_id: project.as_str().into(),
            reference: page.query.clone(),
        };
        let route = Route::IssueBrowserResolve(page.list_revision);
        return call(model, requests::issue_resolve(&input), route).and(render());
    }
    let state = if page.filter.is_empty() {
        IssueListState::Open
    } else {
        page.filter.as_str().into()
    };
    let input = list_input(
        project,
        state,
        &page.query,
        append.then_some(&page.list.next_cursors),
    );
    let route = Route::Issues(page.list_revision, append);
    page.loading = model.connection == Connection::Connected;
    page.notice = (!page.loading).then(|| "Connect to the server to load issues.".into());
    call(model, requests::issue_list(&input), route).and(render())
}

/// A page of a project's issues: 40 rows a scope, past `cursors` when given.
fn list_input(
    project: &str,
    state: IssueListState,
    query: &str,
    cursors: Option<&BTreeMap<String, String>>,
) -> IssueListInput {
    IssueListInput {
        state,
        involvement: None,
        project_id: Some(project.into()),
        exclude_project_ids: None,
        host: None,
        limit: Some(40),
        cursors: cursors.cloned(),
        refresh: None,
        query: (!query.is_empty()).then(|| query.to_owned()),
        labels: None,
        assignee: None,
        sort: None,
    }
}

pub fn update(model: &mut Model, event: Event) -> Cmd {
    match event {
        Event::ConnectIssueTracker { token } => {
            if token.as_ref().is_some_and(|token| token.trim().is_empty())
                || model.rpc.has(&Route::IssueTrackerMutation)
            {
                return Command::done();
            }
            call(
                model,
                requests::issue_tracker_connect(&IssueTrackerConnectInput {
                    tracker: "linear".into(),
                    token,
                }),
                Route::IssueTrackerMutation,
            )
        }
        Event::BindProjectIssueTracker { project_id, scope } => {
            if model.project(&project_id).is_none()
                || model.rpc.has(&Route::IssueTrackerMutation)
                || scope.as_ref().is_some_and(|key| {
                    !linear_settings(model).is_some_and(|linear| {
                        linear
                            .linear_teams
                            .iter()
                            .any(|scope| &scope.linear_team_key == key)
                    })
                })
            {
                return Command::done();
            }
            let binding = scope.map(|scope| IssueTrackerProjectBinding {
                tracker: "linear".into(),
                scope,
            });
            call(
                model,
                requests::issue_tracker_bind(&IssueTrackerBindProjectInput {
                    project_id: project_id.into(),
                    binding,
                }),
                Route::IssueTrackerMutation,
            )
        }
        Event::LoadIssues { project_id } => {
            model.composer.issue_picker = None;
            model.route = "issues".into();
            if !project_id.is_empty() && model.pages.prs_project.as_ref() != Some(&project_id) {
                model.pages.prs_project = Some(project_id.clone());
                model.pages.prs_revision += 1;
                model.pages.prs_loading = false;
                model.pages.prs.clear();
                model.pages.prs_error = None;
                model.pages.prs_notice = None;
                model.pages.prs_project_errors.clear();
                model.pages.prs_truncated = false;
            }
            if model.pages.issues.project.as_ref() != Some(&project_id) {
                model.pages.issues.query.clear();
                model.pages.issues.reset_results();
                model.pages.issues.writes.leave_project();
            }
            model.pages.issues.project = Some(project_id);
            list(model, false)
        }
        Event::SetIssueFilter { filter }
            if matches!(filter.as_str(), "open" | "closed" | "all") =>
        {
            if model.pages.issues.filter != filter {
                model.pages.issues.reset_results();
            }
            model.pages.issues.filter = filter;
            list(model, false)
        }
        Event::LoadMoreIssues
            if !model.pages.issues.loading && !model.pages.issues.list.next_cursors.is_empty() =>
        {
            list(model, true)
        }
        Event::SearchIssues { query } => {
            let query = query.trim().to_owned();
            if model.pages.issues.query != query {
                model.pages.issues.reset_results();
            }
            model.pages.issues.query = query;
            list(model, false)
        }
        Event::SelectIssue { issue_id: selected } => {
            let page = &mut model.pages.issues;
            let Some(entry) = page
                .list
                .entries
                .iter()
                .find(|entry| issue_id(&entry_ref(entry)) == selected)
            else {
                return Command::done();
            };
            let issue = entry_ref(entry);
            page.selected = Some((issue.clone(), entry.summary.clone()));
            page.detail = None;
            page.detail_loading = model.connection == Connection::Connected;
            page.detail_error =
                (!page.detail_loading).then(|| "Connect to the server to load the issue.".into());
            page.comments_error = None;
            page.comments_loading = false;
            page.writes.error.clear();
            page.detail_revision += 1;
            let route = Route::IssueDetail(page.detail_revision);
            call(model, requests::issue_detail(&issue), route).and(render())
        }
        Event::LoadOlderIssueComments => {
            let page = &mut model.pages.issues;
            let Some((issue, _)) = &page.selected else {
                return Command::done();
            };
            let Some(cursor) = page
                .detail
                .as_ref()
                .and_then(|detail| detail.comments_cursor.as_ref())
            else {
                return Command::done();
            };
            if page.comments_loading {
                return Command::done();
            }
            page.comments_loading = model.connection == Connection::Connected;
            page.comments_error =
                (!page.comments_loading).then(|| "Connect to the server to load comments.".into());
            let input = IssueCommentsPageInput {
                issue: issue.clone(),
                cursor: cursor.clone(),
            };
            let route = Route::OlderIssueComments(page.detail_revision);
            call(model, requests::issue_comments(&input), route).and(render())
        }
        Event::NewIssue { scope } => new_issue(model, &scope),
        Event::CreateIssue {
            title,
            body,
            scope,
            template,
        } => create_issue(model, &title, body, &scope, &template),
        Event::CommentOnIssue { issue_id: id, body } if !body.trim().is_empty() => {
            let Some(issue) = writable_issue(model, &id) else {
                return Command::done();
            };
            let request = requests::issue_comment(&IssueCommentInput {
                issue: issue.clone(),
                body,
            });
            write_issue(model, issue, request, true)
        }
        Event::SetIssueState {
            issue_id: id,
            state,
        } => {
            let Some(issue) = writable_issue(model, &id) else {
                return Command::done();
            };
            let request = requests::issue_set_state(&IssueSetStateInput {
                issue: issue.clone(),
                state,
            });
            write_issue(model, issue, request, false)
        }
        Event::StartIssueThread { issue_id: selected } if !model.composer.sending => {
            let Some(entry) = model
                .pages
                .issues
                .list
                .entries
                .iter()
                .find(|entry| issue_id(&entry_ref(entry)) == selected)
                .cloned()
            else {
                return Command::done();
            };
            let project = entry.project_id.as_str();
            let cmd = start_new_thread_with_probe(model, Some(project.to_owned()), false);
            model.composer.issue_handoff = model.composer.issue_handoff.wrapping_add(1);
            cmd.and(attach(
                model,
                issue_ref(project, &entry.summary),
                &entry.summary,
                true,
            ))
        }
        Event::OpenIssuePicker {
            project_id,
            from_draft,
        } if !model.composer.sending => {
            let has_explicit_project = project_id.is_some();
            let launch = match project_id {
                Some(project) if model.project(&project).is_some() => {
                    model.composer.issue_handoff = model.composer.issue_handoff.wrapping_add(1);
                    start_new_thread_with_probe(model, Some(project), false)
                }
                Some(_) => return Command::done(),
                None => Command::done(),
            };
            if model.route != "new-thread" || !available(model) {
                return launch;
            }
            if !has_explicit_project && !from_draft && disabled_reason(model).is_some() {
                return launch;
            }
            let Some(project) = model.selected_project.clone() else {
                return launch;
            };
            let draft = model.draft();
            let reference = from_draft.then(|| issue_reference(&draft)).flatten();
            model.composer.issue_picker = Some(Picker {
                project,
                query: reference.unwrap_or_default().to_owned(),
                submitted: String::new(),
                draft_reference: reference.map(|_| draft.clone()),
                list: IssueListResult::default(),
                resolved: None,
                confirming: false,
                loading: false,
                notice: None,
                retry: false,
            });
            launch.and(search_picker(model, false))
        }
        Event::SetIssuePickerQuery { query } if model.composer.issue_picker.is_some() => {
            if let Some(picker) = model.composer.issue_picker.as_mut() {
                picker.query = query;
                picker.confirming = false;
            }
            render()
        }
        Event::SearchIssuePicker => search_picker(model, false),
        Event::LoadMoreIssuePicker => search_picker(model, true),
        Event::CloseIssuePicker => {
            model.composer.issue_picker = None;
            render()
        }
        Event::SelectIssuePickerResult { issue_id: selected } if !model.composer.sending => {
            let Some(picker) = model
                .composer
                .issue_picker
                .as_ref()
                .filter(|picker| picker_current(model, picker) && !picker.loading)
            else {
                return Command::done();
            };
            if let Some(resolved) = picker
                .resolved
                .as_ref()
                .filter(|resolved| issue_id(&resolved.issue) == selected)
                .cloned()
            {
                if resolved.issue.project_id.as_str() != picker.project || !resolved.writable {
                    if let Some(picker) = model.composer.issue_picker.as_mut() {
                        picker.confirming = true;
                    }
                    return render();
                }
                return attach_picker_result(model, resolved.issue, &resolved.summary, true);
            }
            let Some(entry) = picker
                .list
                .entries
                .iter()
                .find(|entry| issue_id(&entry_ref(entry)) == selected)
                .cloned()
            else {
                return Command::done();
            };
            attach_picker_result(model, entry_ref(&entry), &entry.summary, true)
        }
        Event::ConfirmOutsideIssue if !model.composer.sending => {
            let Some(resolved) = model
                .composer
                .issue_picker
                .as_ref()
                .filter(|picker| {
                    picker_current(model, picker) && picker.confirming && !picker.loading
                })
                .and_then(|picker| picker.resolved.clone())
            else {
                return Command::done();
            };
            attach_picker_result(model, resolved.issue, &resolved.summary, false)
        }
        Event::DetachIssue if !model.composer.sending => {
            model.composer.issue_picker = None;
            model.composer.issue_drafts.remove(&model.draft_key());
            render()
        }
        Event::SetAssignIssueToMe { assign } => {
            if let Some(draft) = model.composer.issue_drafts.get_mut(&model.draft_key()) {
                draft.assign = assign && draft.can_assign;
            }
            render()
        }
        _ => Command::done(),
    }
}

/// What an issues call answers, read by `replies` as the record its route asks for.
pub enum Answer {
    List(IssueListResult),
    Resolve(Box<IssueResolveResult>),
    Comments(IssueCommentsPage),
    Detail(Box<IssueDetail>),
}

impl Answer {
    fn list(self) -> Result<IssueListResult, String> {
        match self {
            Self::List(list) => Ok(list),
            _ => Err(MISMATCH.into()),
        }
    }

    fn resolve(self) -> Result<IssueResolveResult, String> {
        match self {
            Self::Resolve(resolved) => Ok(*resolved),
            _ => Err(MISMATCH.into()),
        }
    }

    fn comments(self) -> Result<IssueCommentsPage, String> {
        match self {
            Self::Comments(page) => Ok(page),
            _ => Err(MISMATCH.into()),
        }
    }

    fn detail(self) -> Result<IssueDetail, String> {
        match self {
            Self::Detail(detail) => Ok(*detail),
            _ => Err(MISMATCH.into()),
        }
    }
}

const MISMATCH: &str = "The server answered with something other than what was asked for.";

pub fn reply(model: &mut Model, route: Route, result: Result<Answer, String>) -> Vec<Cmd> {
    let page = &mut model.pages.issues;
    match route {
        Route::Issues(revision, append) if revision == page.list_revision => {
            page.loading = false;
            match result.and_then(Answer::list) {
                Ok(list) => {
                    let probe_project = (!append
                        && page.query.is_empty()
                        && (page.filter.is_empty() || page.filter == "open"))
                        .then(|| page.project.clone())
                        .flatten();
                    if !append {
                        page.writes.listed(&list);
                    }
                    add_list_page(&mut page.list, list, append);
                    page.notice = list_notice(&page.list, false);
                    if let Some(project_id) = probe_project {
                        record_probe_list(model, &project_id, &model.pages.issues.list.clone());
                    }
                }
                Err(error) => page.notice = Some(error),
            }
        }
        Route::IssueBrowserResolve(revision) if revision == page.list_revision => {
            page.loading = false;
            match result.and_then(Answer::resolve) {
                Ok(resolved) if !resolved.writable => {
                    page.notice = Some(
                        "This issue belongs to another project. Switch projects to open it here."
                            .into(),
                    )
                }
                Ok(resolved) => {
                    let project_id = resolved.issue.project_id;
                    let project_title = model
                        .projects
                        .iter()
                        .find(|project| project.id == project_id)
                        .map(|project| project.title.clone())
                        .unwrap_or_default();
                    page.list.entries = vec![domovoi_model::typed::IssueListEntry {
                        summary: resolved.summary,
                        project_id,
                        project_title,
                    }];
                    page.notice = None;
                }
                Err(error) => page.notice = Some(error),
            }
        }
        Route::OlderIssueComments(revision) if revision == page.detail_revision => {
            page.comments_loading = false;
            match result.and_then(Answer::comments) {
                Ok(mut older) => {
                    if let Some(detail) = page.detail.as_mut() {
                        let seen: std::collections::HashSet<_> =
                            detail.comments.iter().map(|comment| &comment.id).collect();
                        older.comments.retain(|comment| !seen.contains(&comment.id));
                        older.comments.append(&mut detail.comments);
                        detail.comments = older.comments;
                        detail.comments_cursor = older.next_cursor;
                    }
                }
                Err(error) => page.comments_error = Some(error),
            }
        }
        Route::IssueDetail(revision) if revision == page.detail_revision => {
            page.detail_loading = false;
            match result.and_then(Answer::detail) {
                Ok(detail) => {
                    if let Some((_, summary)) = &mut page.selected {
                        *summary = detail.summary.clone();
                    }
                    page.detail = Some(detail);
                }
                Err(error) => page.detail_error = Some(error),
            }
        }
        Route::IssuePickerList(revision, append)
            if revision == model.composer.issue_picker_revision =>
        {
            let Some(picker) = model.composer.issue_picker.as_mut() else {
                return vec![];
            };
            picker.loading = false;
            match result.and_then(Answer::list) {
                Ok(list) => {
                    picker.retry = !list.errors.is_empty()
                        || list.trackers.iter().any(|tracker| !tracker.configured)
                        || list.scopes.as_ref().is_some_and(Vec::is_empty);
                    let probe_project =
                        (!append && picker.submitted.is_empty()).then(|| picker.project.clone());
                    add_list_page(&mut picker.list, list, append);
                    picker.notice = list_notice(&picker.list, !picker.submitted.is_empty());
                    if let Some(project_id) = probe_project {
                        let list_copy =
                            model.composer.issue_picker.as_ref().map(|p| p.list.clone());
                        if let Some(list_copy) = list_copy {
                            record_probe_list(model, &project_id, &list_copy);
                        }
                    }
                }
                Err(error) => {
                    picker.retry = true;
                    picker.notice = Some(error);
                }
            }
        }
        Route::IssueAvailabilityProbe(project_id, revision) => {
            let current = model
                .composer
                .issue_probes
                .get(&project_id)
                .is_some_and(|p| p.revision == revision);
            if !current {
                return vec![];
            }
            match result.and_then(Answer::list) {
                Ok(list) => record_probe_list(model, &project_id, &list),
                Err(_) => {
                    if let Some(probe) = model.composer.issue_probes.get_mut(&project_id) {
                        probe.state = IssueProbeState::Failed;
                    }
                }
            }
        }
        Route::IssueResolve(revision) if revision == model.composer.issue_picker_revision => {
            let Some(picker) = model.composer.issue_picker.as_mut() else {
                return vec![];
            };
            picker.loading = false;
            match result.and_then(Answer::resolve) {
                Ok(resolved) => picker.resolved = Some(resolved),
                Err(error) => {
                    picker.retry = true;
                    picker.notice = Some(error);
                }
            }
        }
        _ => {}
    }
    vec![render()]
}

fn related_entry(
    model: &Model,
    issue: &IssueDetail,
    pr: &domovoi_model::typed::IssueLinkedPullRequest,
) -> Option<domovoi_model::typed::PullRequestListEntry> {
    let (host, _) = pr.url.split_once("://")?.1.split_once('/')?;
    let canonical = format!("{host}/{}", pr.repository);
    let project = model
        .projects
        .iter()
        .find(|project| {
            project
                .repository_identity
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|identity| identity.canonical_key.eq_ignore_ascii_case(&canonical))
        })
        .or_else(|| {
            (issue.summary.host.eq_ignore_ascii_case(host)
                && issue.summary.scope.eq_ignore_ascii_case(&pr.repository))
            .then(|| model.project(issue.project_id.as_str()))
            .flatten()
        })?;
    let provider = if pr.url.contains("/-/merge_requests/") {
        "gitlab"
    } else if pr.url.contains("/pull/") {
        "github"
    } else {
        return None;
    };
    Some(domovoi_model::typed::PullRequestListEntry {
        stack: None,
        provider: provider.into(),
        host: host.to_owned(),
        project_id: project.id.clone(),
        project_title: project.title.clone(),
        repository: pr.repository.clone(),
        number: pr.number,
        title: pr.title.clone(),
        url: pr.url.clone(),
        author: None,
        head_branch: String::new(),
        base_branch: String::new(),
        state: pr.state.clone(),
        is_draft: pr.is_draft,
        mergeability: "unknown".into(),
        additions: 0,
        deletions: 0,
        created_at: issue.summary.created_at.clone(),
        updated_at: issue.summary.updated_at.clone(),
        observed_at: None,
        viewer_review_requested: false,
        labels: vec![],
        review_decision: None,
        checks_state: None,
    })
}

pub(crate) fn related_pull_request(
    model: &Model,
    key: &str,
) -> Option<domovoi_model::typed::PullRequestListEntry> {
    let issue = model.pages.issues.detail.as_ref()?;
    issue
        .linked_pull_requests
        .iter()
        .filter_map(|pr| related_entry(model, issue, pr))
        .find(|entry| crate::present::pr_key(entry) == key)
}

pub(crate) fn project(model: &Model) -> Option<String> {
    model.pages.issues.project.clone()
}

pub fn view(model: &Model) -> IssuesView {
    let page = &model.pages.issues;
    IssuesView {
        issue_project: page.project.clone(),
        issue_filter: if page.filter.is_empty() {
            "open".into()
        } else {
            page.filter.clone()
        },
        issue_rows: page
            .list
            .entries
            .iter()
            .map(|entry| row(model, &entry_ref(entry), &entry.summary))
            .collect(),
        issue_query: page.query.clone(),
        issue_selected: page
            .selected
            .as_ref()
            .map(|(issue, summary)| row(model, issue, summary)),
        issue_detail_loading: page.detail_loading,
        issue_detail_error: page.detail_error.clone(),
        issue_detail: page.detail.as_ref().map(|detail| IssueDetailView {
            description: crate::markdown::parse(&detail.body),
            comments: detail
                .comments
                .iter()
                .map(|comment| WorkCommentView {
                    author: comment
                        .author
                        .as_ref()
                        .map(|a| a.login.clone())
                        .unwrap_or_default(),
                    time: comment.created_at.as_str().to_owned(),
                    body: crate::markdown::parse(&comment.body),
                    url: comment.url.clone().unwrap_or_default(),
                })
                .collect(),
            related: detail
                .linked_pull_requests
                .iter()
                .map(|pr| IssueRelatedPullRequestView {
                    title: format!("{} #{} · {}", pr.repository, pr.number, pr.title),
                    state: if pr.is_draft {
                        "draft".into()
                    } else {
                        pr.state.as_str().to_owned()
                    },
                    url: pr.url.clone(),
                    key: model
                        .pages
                        .prs
                        .iter()
                        .find(|entry| entry.url == pr.url)
                        .map(crate::present::pr_key)
                        .or_else(|| {
                            related_entry(model, detail, pr)
                                .as_ref()
                                .map(crate::present::pr_key)
                        }),
                })
                .collect(),
            older_comments: detail.comments_cursor.is_some(),
            loading_comments: page.comments_loading,
            comments_error: page.comments_error.clone(),
            issue_body: detail.body.clone(),
            issue_comments: detail
                .comments
                .iter()
                .map(|comment| comment.body.clone())
                .collect(),
            closing_pull_request_url: detail
                .linked_pull_requests
                .iter()
                .find(|pr| pr.closes_issue && pr.state == PullRequestState::Open)
                .map(|pr| pr.url.clone()),
        }),
        issue_compose: compose_view(&page.writes),
        issue_write: write_view(page),
        issues_loading: page.loading,
        issues_notice: page.notice.clone(),
        more_issues: !page.list.next_cursors.is_empty(),
    }
}

pub fn available(model: &Model) -> bool {
    model
        .selected_project
        .as_deref()
        .and_then(|id| model.project(id))
        .is_some()
        && model.composer.existing_worktree.is_none()
}

pub fn load_trackers(model: &mut Model) -> Cmd {
    if model.rpc.has(&Route::IssueTrackers) {
        return Command::done();
    }
    call(model, requests::issue_trackers_list(), Route::IssueTrackers)
}

pub fn linear_settings(model: &Model) -> Option<crate::view::LinearSettingsView> {
    use crate::view::{LinearSettingsView, LinearTeamView};
    let tracker = model
        .pages
        .issue_trackers
        .trackers
        .iter()
        .find(|tracker| tracker.descriptor.tracker == "linear")?;
    Some(LinearSettingsView {
        linear_account: tracker.account.clone(),
        linear_notice: tracker.detail.clone(),
        linear_connected: tracker.connected,
        linear_teams: tracker
            .scopes
            .iter()
            .map(|scope| LinearTeamView {
                linear_team_key: scope.key.clone(),
                linear_team_name: scope.name.clone(),
            })
            .collect(),
    })
}

/// A whole draft that identifies an issue. A number by itself could be an ordinary prompt.
pub fn issue_reference(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let numbered = text
        .strip_prefix('#')
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()));
    let linear = text.rsplit_once('-').is_some_and(|(team, number)| {
        !team.is_empty()
            && team
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && !number.is_empty()
            && number.bytes().all(|c| c.is_ascii_digit())
    });
    let url = (text.starts_with("https://") || text.starts_with("http://"))
        && ["/issues/", "/issue/"]
            .iter()
            .any(|segment| text.contains(segment));
    (numbered || linear || url).then_some(text)
}

pub fn disconnected(model: &mut Model) {
    clear_probes(model);
    if let Some(picker) = model.composer.issue_picker.as_mut() {
        picker.loading = false;
        picker.notice = Some("The connection dropped while loading issues.".into());
        picker.retry = true;
    }
    let page = &mut model.pages.issues;
    let writes = &mut page.writes;
    writes.loading_templates = false;
    if std::mem::take(&mut writes.filing) {
        writes.filing_error =
            "The connection dropped. Check whether the issue was filed before trying again.".into();
    }
    if writes.writing.take().is_some() {
        writes.error =
            "The connection dropped. Check whether it was written before trying again.".into();
    }
    if std::mem::take(&mut page.detail_loading) {
        page.detail_error = Some("The connection dropped while loading the issue.".into());
    }
    if std::mem::take(&mut page.comments_loading) {
        page.comments_error = Some("The connection dropped while loading comments.".into());
    }
    if model.pages.issues.loading {
        model.pages.issues.loading = false;
        model.pages.issues.notice = Some("The connection dropped while loading issues.".into());
    }
}

#[derive(Default)]
pub struct Picker {
    project: String,
    query: String,
    submitted: String,
    draft_reference: Option<String>,
    list: IssueListResult,
    resolved: Option<IssueResolveResult>,
    confirming: bool,
    loading: bool,
    notice: Option<String>,
    retry: bool,
}

fn search_picker(model: &mut Model, append: bool) -> Cmd {
    let connected = model.connection == Connection::Connected;
    let Some(picker) = model.composer.issue_picker.as_mut() else {
        return Command::done();
    };
    if append && (picker.loading || picker.list.next_cursors.is_empty()) {
        return Command::done();
    }
    if !append {
        picker.submitted = picker.query.trim().to_owned();
        picker.list = IssueListResult::default();
        picker.resolved = None;
        picker.confirming = false;
    }
    picker.loading = connected;
    picker.retry = !connected;
    picker.notice = (!connected).then(|| "Connect to the server to load issues.".into());
    model.composer.issue_picker_revision += 1;
    let revision = model.composer.issue_picker_revision;
    let number =
        !picker.submitted.is_empty() && picker.submitted.bytes().all(|c| c.is_ascii_digit());
    let request = if number || issue_reference(&picker.submitted).is_some() {
        let input = IssueResolveInput {
            project_id: picker.project.as_str().into(),
            reference: picker.submitted.clone(),
        };
        let request = requests::issue_resolve(&input);
        (request, Route::IssueResolve(revision))
    } else {
        let input = list_input(
            &picker.project,
            IssueListState::Open,
            &picker.submitted,
            append.then_some(&picker.list.next_cursors),
        );
        let request = requests::issue_list(&input);
        (request, Route::IssuePickerList(revision, append))
    };
    call(model, request.0, request.1).and(render())
}

fn issue_id(issue: &IssueRef) -> String {
    // A JSON array, so no part's text can run into the next.
    serde_json::to_string(&(
        &issue.project_id,
        &issue.tracker,
        &issue.host,
        &issue.scope,
        &issue.key,
    ))
    .expect("strings serialize")
}

fn entry_ref(entry: &domovoi_model::typed::IssueListEntry) -> IssueRef {
    issue_ref(entry.project_id.as_str(), &entry.summary)
}

fn list_notice(list: &IssueListResult, searching: bool) -> Option<String> {
    list.errors
        .first()
        .map(|error| error.message.clone())
        .or_else(|| {
            list.trackers
                .iter()
                .find(|tracker| !tracker.configured)
                .and_then(|tracker| tracker.detail.clone())
        })
        .or_else(|| {
            if list.entries.is_empty() {
                Some(
                    if list.scopes.as_ref().is_some_and(Vec::is_empty) {
                        "This project has no supported issue tracker configured on the server."
                    } else if searching {
                        "No issues match your search."
                    } else {
                        "No issues found."
                    }
                    .into(),
                )
            } else {
                None
            }
        })
}

fn add_list_page(list: &mut IssueListResult, mut next: IssueListResult, append: bool) {
    if append {
        let mut seen: std::collections::HashSet<_> = list
            .entries
            .iter()
            .map(|entry| issue_id(&entry_ref(entry)))
            .collect();
        next.entries
            .retain(|entry| seen.insert(issue_id(&entry_ref(entry))));
        let mut entries = std::mem::take(&mut list.entries);
        entries.append(&mut next.entries);
        next.entries = entries;
    }
    *list = next;
}

fn row(model: &Model, issue: &IssueRef, summary: &IssueSummary) -> IssueRowView {
    let thread = linked_thread(model, issue);
    IssueRowView {
        issue_id: issue_id(issue),
        issue_label: label(summary),
        issue_source: format!("{} · {}", summary.host, summary.scope),
        issue_url: summary.url.clone(),
        issue_state: summary.state.name.clone(),
        issue_assignees: summary
            .assignees
            .iter()
            .map(|a| a.login.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        linked_thread_id: thread.map(|thread| thread.id.as_str().to_owned()),
        linked_thread_title: thread.map(|thread| thread.title.clone()),
    }
}

pub fn picker_view(model: &Model) -> Option<IssuePickerView> {
    let picker = model.composer.issue_picker.as_ref()?;
    if !picker_current(model, picker) {
        return None;
    }
    let project = model.project(&picker.project)?.title.clone();
    Some(IssuePickerView {
        issue_picker_project: project.clone(),
        issue_picker_query: picker.query.clone(),
        issue_picker_rows: match &picker.resolved {
            Some(resolved) => vec![row(model, &resolved.issue, &resolved.summary)],
            None => picker
                .list
                .entries
                .iter()
                .map(|entry| row(model, &entry_ref(entry), &entry.summary))
                .collect(),
        },
        issue_picker_loading: picker.loading,
        issue_picker_notice: picker.notice.clone(),
        issue_picker_retry: picker.retry,
        issue_picker_more: !picker.list.next_cursors.is_empty(),
        issue_picker_confirmation: picker.resolved.as_ref().filter(|_| picker.confirming).map(
            |resolved| {
                format!(
                    "{} is in {} on {}. This thread will run in {}.",
                    label(&resolved.summary),
                    resolved.summary.scope,
                    resolved.summary.host,
                    project
                )
            },
        ),
    })
}

fn picker_current(model: &Model, picker: &Picker) -> bool {
    model.route == "new-thread"
        && model.selected_thread.is_none()
        && model.selected_project.as_deref() == Some(picker.project.as_str())
        && model.project(&picker.project).is_some()
}

fn attach_picker_result(
    model: &mut Model,
    issue: IssueRef,
    summary: &IssueSummary,
    can_assign: bool,
) -> Cmd {
    if linked_thread(model, &issue).is_some() {
        if let Some(picker) = model.composer.issue_picker.as_mut() {
            picker.confirming = false;
            picker.notice = Some("This issue already has a thread.".into());
        }
        return render();
    }
    let draft = model.draft();
    if model.composer.issue_picker.as_ref().is_some_and(|picker| {
        picker.draft_reference.as_ref() == Some(&draft)
            && picker
                .resolved
                .as_ref()
                .is_some_and(|resolved| resolved.issue == issue)
            && picker.submitted == draft.trim()
    }) {
        model.composer.drafts.remove(&model.draft_key());
        model.composer.draft_revision += 1;
        model.drafts_dirty = true;
    }
    attach(model, issue, summary, can_assign)
}
