//! Pull Requests page: split master-detail view with checks, markdown description,
//! worktree thread launch, merge/close/reopen/draft actions, reviews, and comments.

use domovoi_core::Event;
use domovoi_core::view::{PrReviewView, PullRequestDetailView};
use iced::widget::{Column, Space, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::app::{App, Message, Overlay, SettingsSection};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::tokens::*;
use crate::ui::widgets as w;
use super::issues::{pick_project, provider_label, work_comments, work_markdown, work_panes};

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

pub fn view(app: &App) -> Element<'_, Message> {
    let prs = &app.vm.pull_requests;
    let filter = |project_id: String, state: &str, involvement: &str, query: &str| core(Event::FilterPullRequests {
        project_id, state: state.into(), query: query.into(), involvement: involvement.into(),
    });
    let project = prs.project_id.as_deref().unwrap_or_default();
    let search = filter(project.into(), &prs.state_filter, &prs.involvement, &app.pr_search);
    let mut list = column![
        pick_project(app, Some(project), true, move |project_id| filter(project_id, &prs.state_filter, &prs.involvement, &prs.query)),
        row![
            w::input("Search pull requests", &app.pr_search).on_input(Message::PullRequestSearch).on_submit(search.clone()).width(Length::Fill),
            w::small_button("Search", w::secondary_style, Some(search)),
        ].spacing(XS),
        w::segmented(&[("open", None, "Open"), ("closed", None, "Closed"), ("merged", None, "Merged"), ("all", None, "All")],
            &prs.state_filter, |state| filter(project.into(), state, &prs.involvement, &prs.query)),
        w::segmented(&[("", None, "Everyone"), ("reviewing", None, "Review Requested"), ("authored", None, "My PRs")],
            &prs.involvement, |involvement| filter(project.into(), &prs.state_filter, involvement, &prs.query)),
    ].spacing(S).padding(L);
    if let Some(notice) = &prs.notice { list = list.push(w::muted(notice, TEXT_SMALL)); }
    if let Some(error) = &prs.error { list = list.push(w::muted(error, TEXT_SMALL)); }
    for error in &prs.project_errors { list = list.push(w::muted(error, TEXT_SMALL)); }
    if prs.truncated { list = list.push(w::muted("Only part of the list is available. Narrow your search or choose a project.", TEXT_SMALL)); }
    if prs.loading { list = list.push(w::muted("Loading pull requests…", TEXT_SMALL)); }
    else if prs.items.is_empty() && prs.error.is_none() && prs.notice.is_none() && prs.project_errors.is_empty() {
        list = list.push(w::muted("No pull requests match this view.", TEXT_UI));
    }
    for pr in &prs.items {
        let selected = prs.selected.as_ref().is_some_and(|d| d.key == pr.key);
        let state = if pr.draft { "Draft" } else { pr.state.as_str() };
        let metadata = [state, &pr.checks, &pr.review_status, &pr.author, &pr.age].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        list = list.push(w::list_row(column![
            text(&pr.title).font(fonts::MEDIUM).width(Length::Fill),
            w::muted(format!("{} #{} · {}", pr.repository, pr.number, metadata), TEXT_SMALL),
        ].spacing(XXS), selected, true).on_press(core(Event::SelectPullRequest { key: pr.key.clone() })));
    }
    let detail = prs.selected.as_ref().map_or_else(
        || w::empty_state(Icon::GitPullRequest, "Select a pull request", "Choose a pull request to inspect its details.", None),
        |request| detail(app, request),
    );
    column![
        row![
            container(w::heading("Pull Requests")).width(Length::Fill),
            w::small_button("Integrations", w::secondary_style, Some(Message::OpenSettings(SettingsSection::Integrations))),
            w::small_button("Refresh", w::secondary_style, (!prs.loading).then(|| core(Event::LoadPullRequests))),
        ].spacing(S).padding(S),
        w::divider(),
        work_panes(app, w::scroll(list).into(), detail, prs.selected.is_some()),
    ].height(Length::Fill).into()
}

fn detail<'a>(app: &'a App, pr: &'a PullRequestDetailView) -> Element<'a, Message> {
    let busy = app.vm.pull_requests.busy;
    let open = pr.state == "open";
    let identity = format!("{} #{}", pr.repository, pr.number);
    let (thread_label, thread_action) = match &pr.linked_thread_id {
        Some(thread_id) => ("Open Thread", Event::SelectThread { thread_id: thread_id.clone() }),
        None => ("Start Thread in Worktree", Event::StartPullRequestThread { key: pr.key.clone() }),
    };
    let mut actions = row![
        w::small_button(thread_label, w::primary_style, (!busy).then(|| core(thread_action))),
        w::small_button(provider_label(&pr.provider, &pr.url), w::secondary_style, (!pr.url.is_empty()).then(|| Message::OpenUrl(pr.url.clone()))),
    ].spacing(S);
    if pr.linked_thread_id.is_some() {
        actions = actions.push(w::small_button("New Worktree Thread", w::secondary_style,
            (!busy).then(|| core(Event::StartPullRequestThread { key: pr.key.clone() }))));
    }
    let mut content = column![
        w::muted(identity.clone(), TEXT_SMALL),
        text(&pr.title).size(TEXT_TITLE),
        w::muted(format!("{} · {} → {}", if pr.draft { "Draft" } else { &pr.state }, pr.head, pr.base), TEXT_UI),
        actions.wrap(),
    ].spacing(M).padding(L);
    if !pr.author.is_empty() || !pr.review_status.is_empty() {
        content = content.push(w::muted([&pr.author, &pr.review_status].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · "), TEXT_SMALL));
    }
    if pr.loading { return w::scroll(content.push(w::muted("Loading pull request…", TEXT_UI))).into(); }
    if let Some(error) = &pr.error {
        return w::scroll(content.push(w::muted(error, TEXT_UI)).push(w::small_button("Retry", w::secondary_style,
            Some(core(Event::SelectPullRequest { key: pr.key.clone() }))))).into();
    }
    let draft = app.pr_review_drafts.get(&pr.key);
    let blocked = matches!(pr.merge_status.as_str(), "conflicting" | "blocked" | "dirty");
    if blocked { content = content.push(w::muted(if pr.merge_status == "blocked" { "A repository rule is blocking the merge." } else { "Resolve conflicts before merging." }, TEXT_UI)); }
    if let Some(error) = pr.submission_result.as_ref().filter(|s| !s.is_empty()) { content = content.push(w::muted(error, TEXT_UI)); }
    content = content.push(w::segmented(
        &[("overview", None, "Overview"), ("conversation", None, "Conversation"), ("checks", None, "Checks"), ("files", None, "Files"), ("ai-review", None, "AI Review")],
        &app.pr_section, |section| Message::PullRequestSection(section.into())
    ));
    match app.pr_section.as_str() {
        "conversation" => {
            if pr.conversation_loading { content = content.push(w::muted("Loading conversation…", TEXT_UI)); }
            else if let Some(error) = &pr.conversation_error {
                content = content.push(w::muted(error, TEXT_UI)).push(w::small_button("Retry", w::secondary_style,
                    Some(core(Event::SelectPullRequest { key: pr.key.clone() }))));
            } else {
                if pr.conversation_truncated { content = content.push(w::muted("Some comments are available on the provider.", TEXT_UI)); }
                content = content.push(work_comments(app, &pr.conversation));
            }
            if open && !pr.review_verdicts.is_empty() {
                let verdicts: Vec<_> = [("approve", None, "Approve"), ("request-changes", None, "Request Changes"), ("comment", None, "Comment as Review")]
                    .into_iter().filter(|(key, _, _)| pr.review_verdicts.iter().any(|verdict| verdict == key)).collect();
                let verdict = draft.map(|d| d.verdict.as_str()).filter(|key| pr.review_verdicts.iter().any(|v| v == key))
                    .or_else(|| pr.review_verdicts.first().map(String::as_str)).unwrap_or_default();
                let body = draft.map_or("", |d| d.body.as_str());
                content = content.push(w::card(column![
                    w::heading("Review"),
                    w::segmented(&verdicts, verdict, |v| Message::PrReviewVerdictChanged(v.into())),
                    w::input("Review summary", body).on_input(Message::PrReviewBodyChanged),
                    w::small_button("Submit Review", w::primary_style,
                        (!busy && (verdict == "approve" || !body.trim().is_empty())).then(|| Message::SubmitPrReview(pr.key.clone()))),
                ].spacing(S)));
            }
            if pr.can_comment {
                let body = draft.map_or("", |d| d.comment.as_str());
                content = content.push(w::card(column![
                    w::heading("Comment"),
                    w::input("Leave a comment", body).on_input(Message::PrCommentChanged),
                    w::small_button("Post Comment", w::primary_style,
                        (!busy && !body.trim().is_empty()).then(|| Message::SubmitPrComment(pr.key.clone()))),
                ].spacing(S)));
            }
        }
        "checks" => {
            if pr.checks.is_empty() { content = content.push(w::muted("No checks reported", TEXT_UI)); }
            for check in &pr.checks {
                content = content.push(row![
                    text(&check.name).width(Length::Fill),
                    w::muted(&check.status, TEXT_SMALL),
                    w::small_button("Details", w::ghost_style, (!check.url.is_empty()).then(|| Message::OpenUrl(check.url.clone()))),
                ].spacing(S));
            }
        }
        "files" => {
            if pr.files_loading {
                content = content.push(w::muted("Loading changed files…", TEXT_UI));
            } else if !pr.files_loaded {
                if let Some(error) = &pr.files_error { content = content.push(w::muted(error, TEXT_UI)); }
                content = content.push(w::small_button("Load Changed Files", w::secondary_style,
                    Some(core(Event::LoadPullRequestFiles { key: pr.key.clone() }))));
            }
            if pr.files_truncated { content = content.push(w::muted("More files are available on the provider.", TEXT_UI)); }
            if pr.files_loaded && pr.files.is_empty() { content = content.push(w::muted("No changed files", TEXT_UI)); }
            for file in &pr.files {
                content = content.push(w::label_button(&file.path, w::ghost_style, Some(Message::TogglePullRequestDiff(file.path.clone()))));
                if app.pr_expanded_file.as_ref() == Some(&file.path) {
                    content = content.push(if file.hunks.is_empty() { w::muted("No text diff available", TEXT_UI).into() } else {
                        super::panel::diff::diff_file_body(file, false)
                    });
                }
            }
        }
        "ai-review" => content = content.push(ai_review_card(pr, busy)),
        _ => {
            content = content.push(w::muted(format!("+{} −{} · {} files", pr.additions, pr.deletions, pr.changed_files), TEXT_SMALL))
                .push(if pr.body.is_empty() { w::muted("No description", TEXT_UI).into() } else { work_markdown(app, &pr.body) });
            if !pr.url.is_empty() {
                let suffix = if pr.provider == "gitlab" { "/diffs" } else { "/files" };
                content = content.push(w::small_button("View Changed Files", w::secondary_style, Some(Message::OpenUrl(format!("{}{suffix}", pr.url)))));
            }
            let allows = |action: &str| pr.allowed_actions.iter().any(|allowed| allowed == action);
            if open && !pr.draft && !blocked && allows("merge") && !pr.merge_methods.is_empty() {
                let methods: Vec<_> = [("squash", None, "Squash"), ("merge", None, "Merge Commit"), ("rebase", None, "Rebase")]
                    .into_iter().filter(|(key, _, _)| pr.merge_methods.iter().any(|method| method == key)).collect();
                let method = draft.map(|d| d.merge_method.as_str()).filter(|key| pr.merge_methods.iter().any(|m| m == key))
                    .or_else(|| pr.merge_methods.first().map(String::as_str)).unwrap_or_default();
                let method_label = methods.iter().find(|(key, _, _)| *key == method).map(|(_, _, label)| *label).unwrap_or(method);
                content = content.push(row![
                    w::segmented(&methods, method, |method| Message::PrMergeMethodChanged(method.into())),
                    w::small_button("Merge…", w::primary_style, (!busy).then(|| Message::Overlay(Some(Overlay::ConfirmPullRequest {
                        key: pr.key.clone(), action: "merge".into(), method: method.into(),
                        title: format!("Merge {identity}?"), message: format!("{method_label} into {}.", pr.base),
                    })))),
                ].spacing(S).wrap());
            }
            let mut state_actions = row![].spacing(S);
            for (action, label, available) in [
                ("ready", "Ready for Review", open && pr.draft),
                ("draft", "Convert to Draft", open && !pr.draft),
                ("reopen", "Reopen", pr.state == "closed"),
            ] {
                if available && allows(action) {
                    state_actions = state_actions.push(w::small_button(label, w::secondary_style, (!busy).then(|| core(Event::PullRequestAction {
                        key: pr.key.clone(), action: action.into(), merge_method: String::new(),
                    }))));
                }
            }
            if open && allows("close") {
                state_actions = state_actions.push(w::small_button("Close…", w::secondary_style, (!busy).then(|| Message::Overlay(Some(Overlay::ConfirmPullRequest {
                    key: pr.key.clone(), action: "close".into(), method: String::new(), title: format!("Close {identity}?"),
                    message: "Close this pull request without merging.".into(),
                })))));
            }
            content = content.push(state_actions.wrap());
        }
    }
    w::scroll(content).height(Length::Fill).into()
}

fn ai_review_card<'a>(d: &'a PullRequestDetailView, pr_busy: bool) -> Element<'a, Message> {
    let mut card_col = Column::new().spacing(S);
    let busy = pr_busy || d.ai_review.as_ref().is_some_and(|r| r.busy);
    let mut hdr = row![
        w::heading("AI Code Review"),
        Space::new().width(Length::Fill),
    ]
    .spacing(XS)
    .align_y(Alignment::Center);

    if let Some(rev) = &d.ai_review {
        if rev.busy && !rev.run_id.is_empty() {
            hdr = hdr.push(w::small_button(
                "Cancel",
                w::danger_style,
                Some(core(Event::CancelPrReview { run_id: rev.run_id.clone() })),
            ));
        } else {
            hdr = hdr
                .push(w::small_button(
                    "Run AI Review",
                    w::primary_style,
                    (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: false })),
                ))
                .push(w::small_button(
                    "Full Review",
                    w::secondary_style,
                    (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: true })),
                ));
        }
    } else {
        hdr = hdr
            .push(w::small_button(
                "Run AI Review",
                w::primary_style,
                (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: false })),
            ))
            .push(w::small_button(
                "Full Review",
                w::secondary_style,
                (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: true })),
            ));
    }
    card_col = card_col.push(hdr);

    if let Some(rev) = &d.ai_review {
        card_col = card_col.push(ai_review_body(d, rev));
    } else {
        card_col = card_col.push(w::muted(
            "Runs an evidence-checked review in a read-only snapshot. Findings stay local until you publish selected items; never auto-approves.",
            TEXT_SMALL,
        ));
    }

    w::card(card_col).width(Length::Fill).into()
}

fn ai_review_body<'a>(d: &'a PullRequestDetailView, rev: &'a PrReviewView) -> Element<'a, Message> {
    let mut col = Column::new().spacing(S);
    let status_tone: w::Tone = match rev.status.as_str() {
        "validated" | "published" => |c| c.success,
        "failed" => |c| c.danger,
        "running" | "queued" => |c| c.info,
        _ => |c| c.muted,
    };
    let mut meta = row![w::badge_capsule(&rev.status, Some(status_tone))].spacing(XS).align_y(Alignment::Center);
    if !rev.phase.is_empty() {
        meta = meta.push(w::muted(&rev.phase, TEXT_CAPTION));
    }
    if !rev.scope_mode.is_empty() {
        meta = meta.push(w::badge_capsule(&rev.scope_mode, None));
    }
    if !rev.head_sha.is_empty() {
        let short = &rev.head_sha[..rev.head_sha.len().min(8)];
        meta = meta.push(w::faint(short, TEXT_CAPTION).font(fonts::MONO));
    }
    if rev.risk_score > 0 {
        let risk_tone: w::Tone = if rev.risk_score >= 70 {
            |c| c.danger
        } else if rev.risk_score >= 40 {
            |c| c.warning
        } else {
            |c| c.success
        };
        meta = meta.push(w::badge_capsule(format!("Risk {}/100", rev.risk_score), Some(risk_tone)));
    }
    col = col.push(meta);

    if let Some(msg) = &rev.phase_message {
        col = col.push(w::muted(msg, TEXT_SMALL));
    }
    if rev.is_stale {
        col = col.push(
            container(w::colored("PR head changed since this review; re-run before publishing.", TEXT_SMALL, |c| c.warning))
                .padding(S)
                .width(Length::Fill)
                .style(w::banner_style(|c| c.warning)),
        );
    }
    if let Some(err) = &rev.error {
        col = col.push(
            container(w::colored(err, TEXT_SMALL, |c| c.danger))
                .padding(S)
                .width(Length::Fill)
                .style(w::banner_style(|c| c.danger)),
        );
    }
    if let Some(pub_id) = &rev.published_review_id {
        col = col.push(
            container(w::colored(format!("Published to remote review ({pub_id})"), TEXT_SMALL, |c| c.success))
                .padding(S)
                .width(Length::Fill)
                .style(w::banner_style(|c| c.success)),
        );
    }
    if !rev.risk_drivers.is_empty() {
        let mut drivers = Column::new().spacing(XXS);
        for drv in &rev.risk_drivers {
            drivers = drivers.push(w::faint(format!("+{} {} — {}", drv.points, drv.label, drv.detail), TEXT_CAPTION));
        }
        col = col.push(drivers);
    }
    if !rev.summary.is_empty() {
        col = col.push(text(&rev.summary).size(TEXT_SMALL));
    }
    for f in &rev.findings {
        let sev_tone: w::Tone = match f.severity.as_str() {
            "high" => |c| c.danger,
            "medium" => |c| c.warning,
            _ => |c| c.info,
        };
        let mut f_hdr = row![
            w::small_button(
                if f.selected { "✓" } else { "○" },
                if f.selected { w::primary_style } else { w::secondary_style },
                (!rev.busy).then(|| core(Event::TogglePrFinding {
                    run_id: rev.run_id.clone(),
                    finding_id: f.id.clone(),
                    selected: !f.selected,
                })),
            ),
            w::badge_capsule(&f.severity, Some(sev_tone)),
            w::badge_capsule(&f.kind, None),
            text(&f.title).size(TEXT_UI).font(fonts::MEDIUM).width(Length::Fill),
        ]
        .spacing(XS)
        .align_y(Alignment::Center);
        if !f.source_stage.is_empty() {
            f_hdr = f_hdr.push(w::faint(&f.source_stage, TEXT_CAPTION));
        }
        let mut f_col = Column::new().spacing(XXS).push(f_hdr);
        if !f.path.is_empty() {
            f_col = f_col.push(w::faint(format!("{}:{} ({})", f.path, f.line, f.side), TEXT_CAPTION).font(fonts::MONO));
        }
        if !f.detail.is_empty() {
            f_col = f_col.push(text(&f.detail).size(TEXT_SMALL));
        }
        if !f.action.is_empty() {
            f_col = f_col.push(w::muted(format!("Suggested fix: {}", f.action), TEXT_SMALL));
        }
        for q in &f.evidence_quotes {
            f_col = f_col.push(
                container(text(q).size(TEXT_CAPTION).font(fonts::MONO))
                    .padding(XS)
                    .width(Length::Fill)
                    .style(w::inset_sunken),
            );
        }
        col = col.push(container(f_col).padding(S).width(Length::Fill).style(w::inset_surface));
    }
    if !rev.findings.is_empty() || rev.can_publish {
        col = col.push(
            row![
                w::muted(format!("{} of {} selected for publication", rev.selected_count, rev.findings.len()), TEXT_CAPTION).width(Length::Fill),
                w::small_button(
                    "Publish Selected",
                    w::primary_style,
                    (rev.can_publish && !rev.busy).then(|| core(Event::PublishPrReview {
                        key: d.key.clone(),
                        run_id: rev.run_id.clone(),
                    })),
                ),
            ]
            .spacing(S)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}
