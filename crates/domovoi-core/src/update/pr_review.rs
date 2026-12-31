//! Pull requests opened from the composer and the panel.

use super::*;

/// A call about one pull request, which `request` makes of its entry in
/// the list; `done` shows once it worked.
pub(crate) fn reload_pr_review(
    model: &mut Model,
    entry: &PullRequestListEntry,
    key: String,
) -> Cmd {
    call(
        model,
        requests::pull_requests_reviews_get(entry),
        Route::PrReview(key),
    )
}

/// Resolves a pull request entry by canonical key (`project#repo#number`),
/// searching the PR list, current selection, issue links, thread PR links, and
/// the Git panel's branch PR.
pub(crate) fn resolve_pr_entry(model: &Model, key: &str) -> Option<PullRequestListEntry> {
    let find = |e: &&PullRequestListEntry| crate::present::pr_key(e) == key;
    if let Some(entry) = model
        .pages
        .prs
        .iter()
        .find(find)
        .or_else(|| model.pages.pr_entry.as_ref().filter(find))
        .cloned()
    {
        return Some(entry);
    }
    if let Some(entry) = crate::issues::related_pull_request(model, key) {
        return Some(entry);
    }
    for shell in &model.threads {
        for link in shell.pull_requests.iter().flatten() {
            if link.source == PullRequestLinkSource::StackDismissed {
                continue;
            }
            if crate::pull_request_sheet::link_key(shell, link) == key {
                let snap = link.snapshot.as_ref();
                let provider = if link.host.to_ascii_lowercase().contains("gitlab") {
                    "gitlab"
                } else {
                    "github"
                };
                let project_title = model
                    .project(shell.project_id.as_str())
                    .map(|p| p.title.clone())
                    .unwrap_or_default();
                return Some(PullRequestListEntry {
                    stack: None,
                    provider: provider.into(),
                    host: link.host.clone(),
                    project_id: shell.project_id.clone(),
                    project_title,
                    repository: link.repository.clone(),
                    number: link.number,
                    title: snap
                        .map(|s| s.title.clone())
                        .unwrap_or_else(|| format!("#{}", link.number)),
                    url: link.url.clone(),
                    author: None,
                    head_branch: snap.map(|s| s.head_branch.clone()).unwrap_or_default(),
                    base_branch: snap.map(|s| s.base_branch.clone()).unwrap_or_default(),
                    state: snap.map_or(PullRequestState::Open, |s| s.state.clone()),
                    is_draft: snap.is_some_and(|s| s.is_draft),
                    mergeability: snap
                        .and_then(|s| s.mergeability.clone())
                        .unwrap_or(PullRequestMergeability::Unknown),
                    additions: snap.and_then(|s| s.additions).unwrap_or(0),
                    deletions: snap.and_then(|s| s.deletions).unwrap_or(0),
                    created_at: Timestamp::from(link.linked_at.as_str()),
                    updated_at: snap
                        .and_then(|s| s.updated_at.clone())
                        .unwrap_or_else(|| Timestamp::from(link.linked_at.as_str())),
                    observed_at: None,
                    viewer_review_requested: false,
                    labels: vec![],
                    review_decision: snap.and_then(|s| s.review_decision.clone().flatten()),
                    checks_state: snap.and_then(|s| s.checks_state.clone().flatten()),
                });
            }
        }
    }
    if let Some(pr) = model.panel.git.remote.as_ref().and_then(|r| r.pr.as_ref())
        && let Some((host, repository)) = crate::pull_request_sheet::parse_pr_url(&pr.url)
    {
        let pid = model
            .selected_thread
            .as_deref()
            .and_then(|id| model.thread_shell(id))
            .map(|s| s.project_id.clone())
            .or_else(|| model.selected_project.as_deref().map(ProjectId::from))?;
        if format!("{pid}#{repository}#{}", pr.number) == key {
            let provider = if host.to_ascii_lowercase().contains("gitlab") {
                "gitlab"
            } else {
                "github"
            };
            let project_title = model
                .project(pid.as_str())
                .map(|p| p.title.clone())
                .unwrap_or_default();
            return Some(PullRequestListEntry {
                stack: None,
                provider: provider.into(),
                host,
                project_id: pid,
                project_title,
                repository,
                number: pr.number,
                title: pr.title.clone(),
                url: pr.url.clone(),
                author: None,
                head_branch: pr.head_ref.clone(),
                base_branch: pr.base_ref.clone(),
                state: PullRequestState::from(pr.state.as_str()),
                is_draft: pr.is_draft == Some(true),
                mergeability: PullRequestMergeability::Unknown,
                additions: 0,
                deletions: 0,
                created_at: Timestamp::from(""),
                updated_at: Timestamp::from(""),
                observed_at: None,
                viewer_review_requested: false,
                labels: vec![],
                review_decision: None,
                checks_state: None,
            });
        }
    }
    None
}

pub(super) fn select_pull_request(model: &mut Model, key: String) -> Cmd {
    let Some(entry) = resolve_pr_entry(model, &key) else {
        return Command::done();
    };
    let previous = model
        .pages
        .pr_selected
        .clone()
        .filter(|previous| previous != &key);
    let stopped = if let Some(previous) = previous {
        unsubscribe(model, &Route::PrReviewStream(previous))
    } else {
        Command::done()
    };
    let p = &mut model.pages;
    if p.pr_selected.as_ref() != Some(&key) {
        p.pr_detail = None;
        p.pr_summary = None;
        p.pr_conversation = None;
        p.pr_linked_threads.clear();
        p.pr_review = None;
        p.pr_review_busy = false;
        p.pr_review_phase_message = None;
        p.pr_breakdown = None;
        p.pr_guide = None;
        p.pr_guide_loading = false;
        p.pr_guide_error = None;
        p.pr_files_viewed.clear();
    }
    p.pr_entry = Some(entry.clone());
    p.pr_selected = Some(key.clone());
    let offline = model.connection != Connection::Connected;
    p.pr_detail_error = offline.then(|| "Connect to the server to load the pull request.".into());
    p.pr_conversation_error = p.pr_detail_error.clone();
    p.pr_detail_revision += 1;
    p.pr_files = None;
    p.pr_files_loading = false;
    p.pr_files_error = None;
    let revision = p.pr_detail_revision;
    let detail = call(
        model,
        requests::pull_request_detail(&entry),
        Route::PullRequestDetail(key.clone(), revision),
    );
    let activity = call(
        model,
        requests::pull_request_conversation(&entry),
        Route::PullRequestConversation(key.clone(), revision),
    );
    let linked = call(
        model,
        requests::pull_request_linked_threads(&entry),
        Route::PullRequestLinkedThreads(key.clone(), revision),
    );
    let breakdown = call(
        model,
        requests::pull_request_change_breakdown(&entry),
        Route::PullRequestBreakdown(key.clone(), revision),
    );
    let guide = call(
        model,
        requests::pull_request_review_guide(&entry),
        Route::PullRequestGuide(key.clone(), revision),
    );
    let review = reload_pr_review(model, &entry, key.clone());
    let changes = subscribe(
        model,
        requests::pull_requests_reviews_subscribe(&entry),
        Route::PrReviewStream(key),
    );
    stopped
        .and(detail)
        .and(activity)
        .and(linked)
        .and(breakdown)
        .and(guide)
        .and(review)
        .and(changes)
        .and(render())
}
