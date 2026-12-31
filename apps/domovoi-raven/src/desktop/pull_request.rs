//! One pull request: what it is, what can be done with it, and its sections.

use std::collections::HashSet;

use domovoi_core::Event;
use domovoi_core::view::{
    CheckView, DiffFileView, PrReviewFindingView, PrReviewView, PullRequestDetailView,
    PullRequestGuideView, PullRequestReviewThreadView, WorkCommentView,
};
use raven::*;

use super::pull_requests::{Note, PullRequestOp};
use super::ui::Action;
use super::widgets::*;
use super::work::{check_status, review_badge, state_badge};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Overview,
    Conversation,
    Checks,
    Files,
    Guide,
    AiReview,
}

pub fn draw(
    page: Rid,
    pr: &PullRequestDetailView,
    busy: bool,
    section: Section,
    open_files: &HashSet<String>,
    actions: &Actions,
) {
    header(page, pr, busy, actions);
    if let Some(result) = pr
        .submission_result
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        note(page, result, "error-text");
    }
    if pr.loading {
        note(page, "Loading pull request…", "muted");
        return;
    }
    let reload = || {
        Action::core(Event::SelectPullRequest {
            key: pr.key.clone(),
        })
    };
    if let Some(error) = &pr.error {
        failed(page, error, actions, reload());
        return;
    }
    tabs(page, pr, section, actions);
    match section {
        Section::Overview => overview(page, pr, actions),
        Section::Conversation => {
            if pr.conversation_loading {
                note(page, "Loading conversation…", "muted");
            } else if let Some(error) = &pr.conversation_error {
                failed(page, error, actions, reload());
            } else {
                conversation(page, pr, busy, actions);
            }
        }
        Section::Checks => checks(page, &pr.checks, actions),
        Section::Files => files(page, pr, open_files, actions),
        Section::Guide => guide(page, pr, busy, actions),
        Section::AiReview => ai_review(page, pr, busy, actions),
    }
}

fn failed(page: Rid, error: &str, actions: &Actions, retry: Action) {
    let line = row(page, 8.0);
    wide(line, error, 12.5, "error-text");
    chip(line, "Retry", actions, retry);
}

fn header(page: Rid, pr: &PullRequestDetailView, busy: bool, actions: &Actions) {
    let column = card_column(page, 6.0);
    let top = row(column, 8.0);
    state_badge(top, &pr.state, pr.draft, pr.number);
    wide(top, &pr.repository, 12.0, "muted");
    if pr.auto_merge_enabled {
        word(top, "Auto-merge", 11.5, "diff-add");
    }
    if busy {
        word(top, "Working…", 11.5, "muted");
    }
    named_button(
        top,
        "pull-request-refresh",
        "refresh-cw",
        "Refresh pull request",
        actions,
        Action::core(Event::SelectPullRequest {
            key: pr.key.clone(),
        }),
    );
    let title = add(column, label(&pr.title, 16.0, true));
    unsafe { Rlabel_set_selectable(title, 1) };
    let branches = row(column, 8.0);
    wide(
        branches,
        &format!("{} → {}", pr.head, pr.base),
        12.0,
        "muted",
    );
    word(
        branches,
        &count(pr.changed_files as usize, "file"),
        11.5,
        "muted",
    );
    word(branches, &format!("+{}", pr.additions), 11.5, "diff-add");
    word(branches, &format!("−{}", pr.deletions), 11.5, "diff-del");
    let people = row(column, 8.0);
    let mut who = Vec::new();
    if !pr.author.is_empty() {
        who.push(format!("@{}", pr.author));
    }
    if !pr.reviewers.is_empty() {
        let names: Vec<_> = pr.reviewers.iter().map(|name| format!("@{name}")).collect();
        who.push(format!("Reviewers: {}", names.join(", ")));
    }
    if !pr.labels.is_empty() {
        who.push(format!("Labels: {}", pr.labels.join(", ")));
    }
    wide(people, &who.join(" · "), 12.0, "muted");
    review_badge(people, &pr.review_status, false);
    if conflicts(pr) {
        note(
            column,
            if pr.merge_status == "blocked" {
                "A repository rule is blocking merge."
            } else {
                "Resolve merge conflicts before merging."
            },
            "error-text",
        );
    }
    if pr.behind_by > 0 && !pr.update_methods.is_empty() {
        let line = row(column, 8.0);
        wide(
            line,
            &format!(
                "Branch is {} behind {}.",
                count(pr.behind_by as usize, "commit"),
                pr.base
            ),
            12.5,
            "usage-warn-text",
        );
        for method in &pr.update_methods {
            let title = if method == "rebase" {
                format!("Rebase on {}", pr.base)
            } else {
                format!("Merge {} into branch", pr.base)
            };
            let update = chip(line, &title, actions, act(pr, "update-branch", method));
            enabled(update, !busy);
        }
    }
    buttons(column, pr, busy, actions);
}

fn conflicts(pr: &PullRequestDetailView) -> bool {
    matches!(
        pr.merge_status.as_str(),
        "conflicting" | "blocked" | "dirty"
    )
}

fn act(pr: &PullRequestDetailView, action: &str, merge_method: &str) -> Action {
    Action::core(Event::PullRequestAction {
        key: pr.key.clone(),
        action: action.into(),
        merge_method: merge_method.into(),
    })
}

/// An action that others see or that can't be undone, after a yes.
fn ask(pr: &PullRequestDetailView, title: &'static str, detail: String, action: Action) -> Action {
    let Action::Core(event) = action else {
        return action;
    };
    Action::Confirm {
        title: title.into(),
        detail: format!("{} #{}: {detail}", pr.repository, pr.number),
        event,
    }
}

fn method_title(method: &str) -> &'static str {
    match method {
        "squash" => "Squash and merge",
        "rebase" => "Rebase and merge",
        _ => "Create a merge commit",
    }
}

fn buttons(column: Rid, pr: &PullRequestDetailView, busy: bool, actions: &Actions) {
    let line = wrap_row(column);
    let open = pr.state == "open";
    let allows = |action: &str| pr.allowed_actions.iter().any(|allowed| allowed == action);
    let start = || {
        Action::core(Event::StartPullRequestThread {
            key: pr.key.clone(),
        })
    };
    let conversations: Vec<(String, Action)> = pr
        .linked_threads
        .iter()
        .map(|thread| {
            (
                thread_title(&thread.title).to_owned(),
                Action::core(Event::SelectThread {
                    thread_id: thread.id.clone(),
                }),
            )
        })
        .collect();
    match &conversations[..] {
        [] => {
            chip(line, "Start conversation in worktree", actions, start());
        }
        [(_, action)] => {
            chip(line, "Open conversation", actions, action.clone());
        }
        many => {
            menu_chip(
                line,
                &format!("Open conversation ({})", many.len()),
                actions,
                many.to_vec(),
            );
        }
    }
    if open && !pr.review_verdicts.is_empty() {
        menu_chip(
            line,
            "Review",
            actions,
            pr.review_verdicts
                .iter()
                .map(|verdict| {
                    let about = Note::Verdict(verdict.clone());
                    (
                        format!("{}…", about.title()),
                        Action::PullRequest(PullRequestOp::Write(about)),
                    )
                })
                .collect(),
        );
    }
    if pr.can_comment {
        chip(
            line,
            "Comment…",
            actions,
            Action::PullRequest(PullRequestOp::Write(Note::Discussion)),
        );
    }
    if open && !pr.draft && !conflicts(pr) && allows("merge") && !pr.merge_methods.is_empty() {
        let mut entries: Vec<_> = pr
            .merge_methods
            .iter()
            .map(|method| {
                let title = method_title(method);
                (
                    format!("{title}…"),
                    ask(
                        pr,
                        "Merge this pull request?",
                        format!("{title} into {}.", pr.base),
                        act(pr, "merge", method),
                    ),
                )
            })
            .collect();
        if allows("enable-auto-merge") {
            entries.extend(pr.merge_methods.iter().map(|method| {
                (
                    format!("Enable auto-merge ({method})"),
                    act(pr, "enable-auto-merge", method),
                )
            }));
        }
        menu_chip(line, "Merge", actions, entries);
    }
    let mut more = Vec::new();
    if !pr.linked_threads.is_empty() {
        more.push(("Start new conversation in worktree".into(), start()));
    }
    for (shown, action, title) in [
        (
            pr.auto_merge_enabled,
            "disable-auto-merge",
            "Disable auto-merge",
        ),
        (open && pr.draft, "ready", "Ready for review"),
        (open && !pr.draft, "draft", "Convert to draft"),
        (true, "approve-workflows", "Approve workflows"),
    ] {
        if shown && allows(action) {
            more.push((title.to_owned(), act(pr, action, "")));
        }
    }
    if allows("delete-branch") {
        more.push((
            "Delete branch…".into(),
            ask(
                pr,
                "Delete this branch?",
                format!("{} goes from the remote.", pr.head),
                act(pr, "delete-branch", ""),
            ),
        ));
    }
    if allows("revert") {
        more.push((
            "Revert pull request…".into(),
            ask(
                pr,
                "Revert this pull request?",
                "A new pull request that undoes it is opened.".into(),
                act(pr, "revert", ""),
            ),
        ));
    }
    if open && allows("close") {
        more.push((
            "Close pull request…".into(),
            ask(
                pr,
                "Close this pull request?",
                "It closes without merging.".into(),
                act(pr, "close", ""),
            ),
        ));
    }
    if pr.state == "closed" && allows("reopen") {
        more.push(("Reopen".into(), act(pr, "reopen", "")));
    }
    if !pr.url.is_empty() {
        let host = match pr.provider.as_str() {
            "github" => "GitHub",
            "gitlab" => "GitLab",
            _ => "the browser",
        };
        more.push((format!("Open in {host}"), Action::OpenUrl(pr.url.clone())));
        more.push(("Copy link".into(), Action::CopyText(pr.url.clone())));
    }
    if !more.is_empty() {
        menu_chip(line, "More", actions, more);
    }
    enabled(line, !busy);
}

fn thread_title(title: &str) -> &str {
    if title.is_empty() {
        "Untitled conversation"
    } else {
        title
    }
}

fn tabs(page: Rid, pr: &PullRequestDetailView, section: Section, actions: &Actions) {
    let line = wrap_row(page);
    let passing = pr
        .checks
        .iter()
        .filter(|check| check.status == "success")
        .count();
    let number = |count: usize| (count > 0).then(|| count.to_string());
    for (tab, title, badge) in [
        (Section::Overview, "Overview", None),
        (
            Section::Conversation,
            "Conversation",
            number(pr.conversation.len() + pr.review_threads.len()),
        ),
        (
            Section::Checks,
            "Checks",
            (!pr.checks.is_empty()).then(|| format!("{passing}/{}", pr.checks.len())),
        ),
        (Section::Files, "Files", number(pr.changed_files as usize)),
        (
            Section::Guide,
            "Guide",
            number(
                pr.review_guide
                    .as_ref()
                    .map_or(0, |guide| guide.stops.len()),
            ),
        ),
        (
            Section::AiReview,
            "AI review",
            number(
                pr.ai_review
                    .as_ref()
                    .map_or(0, |review| review.findings.len()),
            ),
        ),
    ] {
        let text = badge.map_or_else(|| title.to_owned(), |badge| format!("{title} {badge}"));
        let button = chip(
            line,
            &text,
            actions,
            Action::PullRequest(PullRequestOp::Section(tab)),
        );
        name(button, &format!("pull-request-tab:{title}"));
        if tab == section {
            class(button, "");
            unsafe { Rbutton_set_style(button, R_BUTTON_PRIMARY) };
        }
    }
}

fn overview(page: Rid, pr: &PullRequestDetailView, actions: &Actions) {
    if !pr.breakdown_summary.is_empty() {
        note(page, &pr.breakdown_summary, "muted");
    }
    if pr.body.is_empty() {
        note(page, "No description provided.", "muted");
    } else {
        markdown(page, &pr.body, actions);
    }
    if !pr.linked_threads.is_empty() {
        heading(page, "Linked conversations");
    }
    for thread in &pr.linked_threads {
        let line = row(page, 8.0);
        title_button(
            line,
            thread_title(&thread.title),
            actions,
            Action::core(Event::SelectThread {
                thread_id: thread.id.clone(),
            }),
        );
        if thread.settled {
            word(line, "Settled", 11.5, "muted");
        }
    }
}

pub fn comment(parent: Rid, comment: &WorkCommentView, actions: &Actions) {
    let line = row(parent, 8.0);
    wide(
        line,
        &format!("@{} · {}", comment.author, comment.time),
        12.0,
        "muted",
    );
    if !comment.url.is_empty() {
        let open = add(
            line,
            button(
                "Open",
                R_BUTTON_FLAT,
                actions,
                Action::OpenUrl(comment.url.clone()),
            ),
        );
        class(open, "link-action");
    }
    markdown(parent, &comment.body, actions);
}

fn conversation(page: Rid, pr: &PullRequestDetailView, busy: bool, actions: &Actions) {
    if pr.conversation_truncated {
        note(
            page,
            "Some older comments are available on the provider.",
            "muted",
        );
    }
    if !pr.review_threads.is_empty() {
        let open = pr
            .review_threads
            .iter()
            .filter(|thread| !thread.resolved)
            .count();
        heading(page, &format!("Review threads ({open} open)"));
    }
    for thread in &pr.review_threads {
        review_thread(page, pr, thread, busy, actions);
    }
    if !pr.conversation.is_empty() {
        heading(page, "Discussion");
    } else if pr.review_threads.is_empty() {
        note(page, "No comments yet.", "muted");
    }
    for entry in &pr.conversation {
        comment(card_column(page, 6.0), entry, actions);
    }
}

fn review_thread(
    page: Rid,
    pr: &PullRequestDetailView,
    thread: &PullRequestReviewThreadView,
    busy: bool,
    actions: &Actions,
) {
    let column = card_column(page, 6.0);
    let line = row(column, 8.0);
    let place = match (thread.path.as_str(), thread.line) {
        ("", _) => "Overview thread".to_owned(),
        (path, 0) => path.to_owned(),
        (path, at) => format!("{path}:{at}"),
    };
    wide(line, &place, 12.5, "row-title");
    if thread.outdated {
        word(line, "Outdated", 11.5, "muted");
    }
    if thread.resolved {
        word(line, "Resolved", 11.5, "diff-add");
    }
    if thread.id.is_empty() {
        for entry in &thread.comments {
            comment(column, entry, actions);
        }
        return;
    }
    if thread.can_resolve {
        let resolve = chip(
            line,
            if thread.resolved { "Reopen" } else { "Resolve" },
            actions,
            Action::core(Event::SetPullRequestThreadResolved {
                key: pr.key.clone(),
                thread_id: thread.id.clone(),
                resolved: !thread.resolved,
            }),
        );
        name(resolve, &format!("review-thread:{}", thread.id));
        enabled(resolve, !busy);
    }
    for entry in &thread.comments {
        comment(column, entry, actions);
    }
    if pr.can_comment {
        let reply = chip(
            column,
            "Reply…",
            actions,
            Action::PullRequest(PullRequestOp::Write(Note::Reply(thread.id.clone()))),
        );
        unsafe { Rslot_set_halign(reply, R_HALIGN_LEFT) };
        enabled(reply, !busy);
    }
}

fn checks(page: Rid, checks: &[CheckView], actions: &Actions) {
    if checks.is_empty() {
        note(page, "No checks reported.", "muted");
    }
    let mut sorted: Vec<_> = checks.iter().collect();
    sorted.sort_by_key(|check| match check.status.as_str() {
        "failure" | "action-required" => 0,
        "pending" => 1,
        "cancelled" => 2,
        "success" => 3,
        _ => 4,
    });
    for check in sorted {
        let line = row(card(page, "card", 10.0, 7.0), 8.0);
        let text = fill(line, panel(R_WIDGET_VBOX, 2.0));
        let title = if check.required {
            format!("{} · Required", check.name)
        } else {
            check.name.clone()
        };
        note(text, &title, "row-title");
        if !check.description.is_empty() {
            note(text, &check.description, "muted");
        }
        let (status, colour) = check_status(&check.status).unwrap_or((&check.status, "muted"));
        word(line, status, 11.5, colour);
        if !check.url.is_empty() {
            chip(line, "Details", actions, Action::OpenUrl(check.url.clone()));
        }
    }
}

fn files(page: Rid, pr: &PullRequestDetailView, open: &HashSet<String>, actions: &Actions) {
    if pr.files_loading {
        note(page, "Loading changed files…", "muted");
    }
    if let Some(error) = &pr.files_error {
        failed(
            page,
            error,
            actions,
            Action::core(Event::LoadPullRequestFiles {
                key: pr.key.clone(),
            }),
        );
    }
    if pr.files_truncated {
        note(
            page,
            "More changed files are available on the provider.",
            "usage-warn-text",
        );
    }
    if pr.files_loaded && pr.files.is_empty() {
        note(page, "No changed files.", "muted");
    }
    for file in &pr.files {
        changed_file(page, pr, file, open.contains(&file.path), actions);
    }
}

fn changed_file(
    page: Rid,
    pr: &PullRequestDetailView,
    file: &DiffFileView,
    open: bool,
    actions: &Actions,
) {
    let body = add(card(page, "card", 10.0, 7.0), panel(R_WIDGET_VBOX, 6.0));
    let line = row(body, 8.0);
    named_button(
        line,
        &format!("pull-request-file:{}", file.path),
        if open {
            "chevron-down"
        } else {
            "chevron-right"
        },
        if open { "Hide changes" } else { "Show changes" },
        actions,
        Action::PullRequest(PullRequestOp::ToggleFile(file.path.clone())),
    );
    let title = match &file.old_path {
        Some(old) if *old != file.path => format!("{old} → {}", file.path),
        _ => file.path.clone(),
    };
    wide(line, &title, 12.5, "row-title");
    word(line, &format!("+{}", file.additions), 11.5, "diff-add");
    word(line, &format!("−{}", file.deletions), 11.5, "diff-del");
    let viewed = add(
        line,
        checkbox(
            "Viewed",
            actions,
            Action::core(Event::SetPullRequestFileViewed {
                key: pr.key.clone(),
                path: file.path.clone(),
                viewed: !file.viewed,
            }),
        ),
    );
    name(viewed, &format!("viewed:{}", file.path));
    unsafe {
        Rcheckbox_set_checked(viewed, file.viewed.into());
        Rslot_set_valign(viewed, R_VALIGN_CENTER);
    }
    if open {
        let code = add(body, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(code, "diff-code");
        unsafe { Rborder_set_padding(code, 0.0, 0.0, 0.0, 0.0) };
        outline_from_theme(code, 1.0);
        super::diff_body::file_body_with_actions(
            add(code, panel(R_WIDGET_VBOX, 0.0)),
            file,
            true,
            Some(actions),
        );
    }
}

fn guide(page: Rid, pr: &PullRequestDetailView, busy: bool, actions: &Actions) {
    let guide = pr.review_guide.as_ref();
    if guide.is_some_and(|guide| guide.status == "running") {
        note(page, "Generating review guide…", "muted");
    } else {
        let has_stops = guide.is_some_and(|guide| !guide.stops.is_empty());
        let generate = chip(
            page,
            if has_stops {
                "Regenerate guide"
            } else {
                "Generate review guide"
            },
            actions,
            Action::core(Event::GeneratePullRequestGuide {
                key: pr.key.clone(),
            }),
        );
        unsafe { Rslot_set_halign(generate, R_HALIGN_LEFT) };
        enabled(generate, !busy);
    }
    let Some(guide) = guide else {
        note(
            page,
            "Generate a guided tour of this pull request to review key changes in logical order.",
            "muted",
        );
        return;
    };
    stops(page, guide);
}

fn stops(page: Rid, guide: &PullRequestGuideView) {
    if guide.is_stale {
        note(
            page,
            "The pull request changed since this guide was generated.",
            "usage-warn-text",
        );
    }
    if let Some(error) = guide.error.as_deref().filter(|error| !error.is_empty()) {
        note(page, error, "error-text");
    }
    if guide.stops.is_empty() && matches!(guide.status.as_str(), "idle" | "ready") {
        note(
            page,
            "A review guide walks you stop by stop through the most important parts of this pull request.",
            "muted",
        );
    }
    for (index, stop) in guide.stops.iter().enumerate() {
        let column = card_column(page, 4.0);
        let line = row(column, 8.0);
        wide(
            line,
            &format!("{}. {}", index + 1, stop.title),
            13.0,
            "row-title",
        );
        word(line, &stop.attention_kind, 11.5, "usage-warn-text");
        for (text, classes) in [
            (&stop.summary, "row-title"),
            (&stop.attention_note, "usage-warn-text"),
        ] {
            if !text.is_empty() {
                note(column, text, classes);
            }
        }
        for file in &stop.files {
            note(column, file, "muted");
        }
        for question in &stop.questions {
            note(column, &format!("? {question}"), "muted");
        }
    }
}

fn ai_review(page: Rid, pr: &PullRequestDetailView, busy: bool, actions: &Actions) {
    let review = pr.ai_review.as_ref();
    let running = review.filter(|review| review.busy && !review.run_id.is_empty());
    let line = wrap_row(page);
    if let Some(review) = running {
        let phase = [&*review.status, &*review.phase]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        word(line, &phase, 12.5, "muted");
        chip(
            line,
            "Cancel",
            actions,
            Action::core(Event::CancelPrReview {
                run_id: review.run_id.clone(),
            }),
        );
    } else {
        for (title, full) in [("Run AI review", false), ("Full review", true)] {
            let start = chip(
                line,
                title,
                actions,
                Action::core(Event::StartPrReview {
                    key: pr.key.clone(),
                    full,
                }),
            );
            enabled(start, !busy && review.is_none_or(|review| !review.busy));
        }
    }
    let Some(review) = review else {
        note(
            page,
            "Runs an evidence-checked review in a read-only snapshot. Findings stay local until you publish selected items; never auto-approves.",
            "muted",
        );
        return;
    };
    review_state(page, review);
    for finding in &review.findings {
        self::finding(page, review, finding, actions);
    }
    publish(page, pr, review, actions);
}

fn review_state(page: Rid, review: &PrReviewView) {
    let mut state = vec![review.status.clone()];
    if !review.scope_mode.is_empty() {
        state.push(review.scope_mode.clone());
    }
    if !review.head_sha.is_empty() {
        state.push(review.head_sha.chars().take(8).collect());
    }
    let line = row(page, 8.0);
    wide(line, &state.join(" · "), 12.0, "muted");
    if review.risk_score > 0 {
        word(
            line,
            &format!("Risk {}/100", review.risk_score),
            12.0,
            match review.risk_score {
                70.. => "diff-del",
                40.. => "usage-warn-text",
                _ => "diff-add",
            },
        );
    }
    if let Some(message) = &review.phase_message {
        note(page, message, "muted");
    }
    if review.is_stale {
        note(
            page,
            "The pull request changed since this review; run it again before publishing.",
            "usage-warn-text",
        );
    }
    if let Some(error) = &review.error {
        note(page, error, "error-text");
    }
    if let Some(id) = &review.published_review_id {
        note(page, &format!("Published as review {id}."), "diff-add");
    }
    for driver in &review.risk_drivers {
        note(
            page,
            &format!("+{} {} — {}", driver.points, driver.label, driver.detail),
            "muted",
        );
    }
    if !review.summary.is_empty() {
        note(card_column(page, 4.0), &review.summary, "row-title");
    }
}

fn finding(page: Rid, review: &PrReviewView, finding: &PrReviewFindingView, actions: &Actions) {
    let column = card_column(page, 4.0);
    let line = row(column, 8.0);
    let select = add(
        line,
        checkbox(
            "",
            actions,
            Action::core(Event::TogglePrFinding {
                run_id: review.run_id.clone(),
                finding_id: finding.id.clone(),
                selected: !finding.selected,
            }),
        ),
    );
    name(select, &format!("finding:{}", finding.id));
    unsafe {
        Rcheckbox_set_checked(select, finding.selected.into());
        Rwidget_set_accessible_name(select, string(&finding.title).as_ptr());
        Rslot_set_valign(select, R_VALIGN_CENTER);
    }
    enabled(select, !review.busy);
    word(
        line,
        &finding.severity,
        11.5,
        match finding.severity.as_str() {
            "high" => "diff-del",
            "medium" => "usage-warn-text",
            _ => "muted",
        },
    );
    word(line, &finding.kind, 11.5, "muted");
    wide(line, &finding.title, 13.0, "row-title");
    word(line, &finding.source_stage, 11.0, "muted");
    if !finding.path.is_empty() {
        note(
            column,
            &format!("{}:{} ({})", finding.path, finding.line, finding.side),
            "muted",
        );
    }
    if !finding.detail.is_empty() {
        note(column, &finding.detail, "row-title");
    }
    if !finding.action.is_empty() {
        note(
            column,
            &format!("Suggested fix: {}", finding.action),
            "muted",
        );
    }
    for quote in &finding.evidence_quotes {
        let quote = note(column, quote, "muted");
        unsafe { Rlabel_set_font(quote, Rfont_get_monospace()) };
    }
    if !finding.counter_evidence.is_empty() {
        note(
            column,
            &format!("Counter-evidence: {}", finding.counter_evidence),
            "muted",
        );
    }
}

fn publish(page: Rid, pr: &PullRequestDetailView, review: &PrReviewView, actions: &Actions) {
    if !review.usage_summary.is_empty() {
        note(page, &review.usage_summary, "muted");
    }
    if review.findings.is_empty() && !review.can_publish {
        return;
    }
    let line = row(page, 8.0);
    let total = review.findings.len();
    wide(
        line,
        &format!("{} of {total} selected", review.selected_count),
        12.0,
        "muted",
    );
    for (title, selected, useless) in [("Select all", true, total), ("Clear", false, 0)] {
        let button = chip(
            line,
            title,
            actions,
            Action::core(Event::SetAllPrFindingsSelected {
                run_id: review.run_id.clone(),
                selected,
            }),
        );
        enabled(
            button,
            !review.busy && review.selected_count as usize != useless,
        );
    }
    let publish = chip(
        line,
        "Publish selected…",
        actions,
        ask(
            pr,
            "Publish this review?",
            format!(
                "{} posted to the pull request, where others see them.",
                count(review.selected_count as usize, "finding")
            ),
            Action::core(Event::PublishPrReview {
                key: pr.key.clone(),
                run_id: review.run_id.clone(),
            }),
        ),
    );
    enabled(publish, review.can_publish && !review.busy);
}
