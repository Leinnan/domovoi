//! Pull Requests workstation: pinned filter bar, rich list rows, full 6-tab detail
//! (Overview, Conversation with review threads, Checks, Files with viewed marks,
//! Review Guide, AI Code Review), and a compact `inspector` view for the right side panel.

use domovoi_core::Event;
use domovoi_core::view::{PrReviewView, PullRequestDetailView, PullRequestGuideView, PullRequestReviewThreadView};
use iced::widget::{Column, Space, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::issues::{pick_project, provider_label, work_comments, work_markdown, work_panes};
use crate::app::{App, Message, Overlay, SettingsSection};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::tokens::*;
use crate::ui::widgets as w;

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

fn state_tone(state: &str, draft: bool) -> w::Tone {
    if draft || state == "draft" {
        |c| c.muted
    } else {
        match state {
            "merged" => |c| c.violet,
            "closed" => |c| c.danger,
            _ => |c| c.success,
        }
    }
}

fn state_icon(state: &str, draft: bool) -> Icon {
    if draft || state == "draft" {
        Icon::GitPullRequest
    } else {
        match state {
            "merged" => Icon::GitMerge,
            "closed" => Icon::CircleX,
            _ => Icon::GitPullRequest,
        }
    }
}

fn state_label(state: &str, draft: bool) -> &'static str {
    if draft || state == "draft" {
        "Draft"
    } else {
        match state {
            "merged" => "Merged",
            "closed" => "Closed",
            _ => "Open",
        }
    }
}

fn checks_tone(status: &str) -> w::Tone {
    match status {
        "passing" | "success" => |c| c.success,
        "failing" | "failure" => |c| c.danger,
        "pending" | "action-required" => |c| c.warning,
        _ => |c| c.muted,
    }
}

fn review_badge(decision: &str, requested: bool) -> Option<(&'static str, w::Tone)> {
    if requested {
        return Some(("Review requested", |c| c.info));
    }
    match decision {
        "approved" => Some(("Approved", |c| c.success)),
        "changes-requested" => Some(("Changes requested", |c| c.danger)),
        "review-required" => Some(("Review needed", |c| c.warning)),
        _ => None,
    }
}

/// Compact inspector for the thread's right-hand side panel `"pr"` tab.
pub fn inspector(app: &App) -> Element<'_, Message> {
    if let Some(pr) = &app.vm.pull_requests.selected {
        return detail(app, pr, true);
    }
    let can_create = app.vm.thread.as_ref().is_some_and(|t| t.can_create_pull_request);
    let mut actions = row![].spacing(S);
    if can_create {
        actions = actions.push(w::small_button("Create Pull Request…", w::primary_style, Some(core(Event::PreparePullRequest))));
    }
    actions = actions.push(w::small_button(
        "Browse Pull Requests",
        w::secondary_style,
        Some(core(Event::ShowRoute { route: "pull-requests".into() })),
    ));
    let link_row = row![
        w::input("Link PR URL or #123", &app.pr_link_ref)
            .on_input(Message::PrLinkRefChanged)
            .on_submit(Message::SubmitPrLink)
            .width(Length::Fill),
        w::small_button("Link", w::secondary_style, (!app.pr_link_ref.trim().is_empty()).then_some(Message::SubmitPrLink)),
    ]
    .spacing(XS);

    container(
        column![
            w::themed_icon(Icon::GitPullRequest, EMPTY_ICON, |c| c.faint),
            text("No Pull Request Linked").size(TEXT_TITLE).font(fonts::semibold()),
            w::muted(
                "Create a PR from this thread or link an existing one to inspect checks, review threads, diffs, and AI reviews beside the chat.",
                TEXT_UI,
            )
            .align_x(Alignment::Center),
            link_row,
            actions.wrap(),
        ]
        .spacing(M)
        .align_x(Alignment::Center)
        .padding(L),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let prs = &app.vm.pull_requests;
    let project = prs.project_id.as_deref().unwrap_or_default();
    let filter = |project_id: String, state: &str, involvement: &str, query: &str, checks: &str, review: &str, draft: &str| {
        core(Event::FilterPullRequests {
            project_id,
            state: state.into(),
            query: query.into(),
            involvement: involvement.into(),
            checks: checks.into(),
            review: review.into(),
            draft: draft.into(),
        })
    };
    let search = filter(project.into(), &prs.state_filter, &prs.involvement, &app.pr_search, &prs.checks_filter, &prs.review_filter, &prs.draft_filter);

    let filters = column![
        pick_project(app, Some(project), true, move |project_id| filter(
            project_id,
            &prs.state_filter,
            &prs.involvement,
            &prs.query,
            &prs.checks_filter,
            &prs.review_filter,
            &prs.draft_filter,
        )),
        row![
            w::input("Search pull requests…", &app.pr_search)
                .on_input(Message::PullRequestSearch)
                .on_submit(search.clone())
                .width(Length::Fill),
            w::small_button("Search", w::secondary_style, Some(search)),
        ]
        .spacing(XS),
        w::segmented(
            &[("open", None, "Open"), ("merged", None, "Merged"), ("closed", None, "Closed"), ("all", None, "All")],
            &prs.state_filter,
            |state| filter(project.into(), state, &prs.involvement, &prs.query, &prs.checks_filter, &prs.review_filter, &prs.draft_filter),
        ),
        w::segmented(
            &[("", None, "Everyone"), ("reviewing", None, "Reviewing"), ("authored", None, "My PRs")],
            &prs.involvement,
            |involvement| filter(project.into(), &prs.state_filter, involvement, &prs.query, &prs.checks_filter, &prs.review_filter, &prs.draft_filter),
        ),
        row![
            w::segmented(
                &[("", None, "Checks"), ("passing", None, "Pass"), ("failing", None, "Fail"), ("pending", None, "Wait")],
                &prs.checks_filter,
                |checks| filter(project.into(), &prs.state_filter, &prs.involvement, &prs.query, checks, &prs.review_filter, &prs.draft_filter),
            ),
        ]
        .spacing(XS)
        .wrap(),
        row![
            w::segmented(
                &[("", None, "Review"), ("approved", None, "Approved"), ("changes-requested", None, "Changes"), ("review-required", None, "Needed")],
                &prs.review_filter,
                |review| filter(project.into(), &prs.state_filter, &prs.involvement, &prs.query, &prs.checks_filter, review, &prs.draft_filter),
            ),
        ]
        .spacing(XS)
        .wrap(),
        w::segmented(
            &[("", None, "All drafts"), ("hide", None, "Ready only"), ("only", None, "Drafts only")],
            &prs.draft_filter,
            |draft| filter(project.into(), &prs.state_filter, &prs.involvement, &prs.query, &prs.checks_filter, &prs.review_filter, draft),
        ),
    ]
    .spacing(XS)
    .padding(M);

    let mut list = Column::new().spacing(XS).padding([S, M]);
    if let Some(notice) = &prs.notice {
        list = list.push(container(w::muted(notice, TEXT_SMALL)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.info)));
    }
    if let Some(error) = &prs.error {
        list = list.push(
            container(
                row![
                    w::colored(error, TEXT_SMALL, |c| c.danger).width(Length::Fill),
                    w::small_button("Retry", w::secondary_style, Some(core(Event::LoadPullRequests))),
                ]
                .spacing(S)
                .align_y(Alignment::Center),
            )
            .padding(S)
            .width(Length::Fill)
            .style(w::banner_style(|c| c.danger)),
        );
    }
    for error in &prs.project_errors {
        list = list.push(container(w::colored(error, TEXT_SMALL, |c| c.warning)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.warning)));
    }
    if prs.truncated {
        list = list.push(w::muted("Only part of the list is available. Narrow your search or choose a project.", TEXT_CAPTION));
    }
    // Loading and empty states fill the list area rather than sitting at
    // the top of a scrollable.
    let placeholder: Option<Element<'_, Message>> = if !prs.items.is_empty() {
        None
    } else if prs.loading {
        Some(w::loading_state("Loading pull requests…"))
    } else if prs.error.is_none() && prs.notice.is_none() && prs.project_errors.is_empty() {
        Some(w::empty_state(Icon::GitPullRequest, "No Pull Requests", "No pull requests match the current filters.", None))
    } else {
        None
    };
    for pr in &prs.items {
        let selected = prs.selected.as_ref().is_some_and(|d| d.key == pr.key);
        let tone = state_tone(&pr.state, pr.draft);
        let mut sub_row = row![
            w::faint(format!("{} #{}", pr.repository, pr.number), TEXT_CAPTION),
        ]
        .spacing(XS)
        .align_y(Alignment::Center);
        if !pr.author.is_empty() {
            sub_row = sub_row.push(w::faint(format!("· @{}", pr.author), TEXT_CAPTION));
        }
        if !pr.age.is_empty() {
            sub_row = sub_row.push(w::faint(format!("· {}", pr.age), TEXT_CAPTION));
        }
        sub_row = sub_row.push(Space::new().width(Length::Fill));
        if pr.additions > 0 {
            sub_row = sub_row.push(w::colored(format!("+{}", pr.additions), TEXT_CAPTION, |c| c.success).font(fonts::MONO));
        }
        if pr.deletions > 0 {
            sub_row = sub_row.push(w::colored(format!("−{}", pr.deletions), TEXT_CAPTION, |c| c.danger).font(fonts::MONO));
        }

        let mut badges = row![
            w::icon_capsule(state_icon(&pr.state, pr.draft), state_label(&pr.state, pr.draft), tone),
        ]
        .spacing(XS)
        .align_y(Alignment::Center);
        if !pr.checks.is_empty() {
            badges = badges.push(w::badge_capsule(&pr.checks, Some(checks_tone(&pr.checks))));
        }
        if let Some((lbl, rtone)) = review_badge(&pr.review_status, pr.review_requested) {
            badges = badges.push(w::badge_capsule(lbl, Some(rtone)));
        }

        let mut row_col = column![
            text(&pr.title).size(TEXT_UI).font(fonts::medium()).width(Length::Fill),
            sub_row,
        ]
        .spacing(XXS);
        if !pr.head.is_empty() {
            row_col = row_col.push(w::faint(format!("{} → {}", pr.head, pr.base), TEXT_CAPTION).font(fonts::MONO));
        }
        row_col = row_col.push(badges.wrap());
        list = list.push(w::list_row(row_col, selected, true).on_press(core(Event::SelectPullRequest { key: pr.key.clone() })));
    }

    let list_area: Element<'_, Message> = match placeholder {
        Some(p) => column![list, p].height(Length::Fill).into(),
        None => w::scroll(list).height(Length::Fill).into(),
    };
    let left_pane = column![filters, w::divider(), list_area].height(Length::Fill);

    let detail_pane = prs.selected.as_ref().map_or_else(
        || w::empty_state(Icon::GitPullRequest, "Select a pull request", "Inspect checks, diffs, review threads, guides, and AI reviews.", None),
        |request| detail(app, request, false),
    );
    column![
        w::page_header(
            row![w::themed_icon(Icon::GitPullRequest, ICON, |c| c.muted), w::page_title("Pull Requests")].spacing(S).align_y(Alignment::Center),
            row![
                w::small_button("Integrations", w::secondary_style, Some(Message::OpenSettings(SettingsSection::Integrations))),
                w::small_button("Refresh", w::secondary_style, (!prs.loading).then(|| core(Event::LoadPullRequests))),
            ]
            .spacing(XS)
            .align_y(Alignment::Center),
        ),
        w::divider(),
        work_panes(app, left_pane.into(), detail_pane, prs.selected.is_some()),
    ]
    .height(Length::Fill)
    .into()
}

fn detail<'a>(app: &'a App, pr: &'a PullRequestDetailView, compact: bool) -> Element<'a, Message> {
    let busy = app.vm.pull_requests.busy;
    let open = pr.state == "open";
    let identity = format!("{} #{}", pr.repository, pr.number);
    let tone = state_tone(&pr.state, pr.draft);

    let (thread_label, thread_action) = match pr.linked_threads.first() {
        Some(t) => ("Open Thread", Event::SelectThread { thread_id: t.id.clone() }),
        None => ("Start Thread in Worktree", Event::StartPullRequestThread { key: pr.key.clone() }),
    };
    let mut actions = row![
        w::small_button(thread_label, w::primary_style, (!busy).then(|| core(thread_action))),
        w::small_button(provider_label(&pr.provider, &pr.url), w::secondary_style, (!pr.url.is_empty()).then(|| Message::OpenUrl(pr.url.clone()))),
    ]
    .spacing(S);
    if compact {
        actions = actions.push(w::small_button(
            "Expand",
            w::secondary_style,
            Some(core(Event::ShowRoute { route: "pull-requests".into() })),
        ));
    }
    if !pr.linked_threads.is_empty() {
        actions = actions.push(w::small_button(
            "New Worktree Thread",
            w::secondary_style,
            (!busy).then(|| core(Event::StartPullRequestThread { key: pr.key.clone() })),
        ));
    }

    let mut header_meta = row![
        w::icon_capsule(state_icon(&pr.state, pr.draft), state_label(&pr.state, pr.draft), tone),
        w::faint(format!("{} → {}", pr.head, pr.base), TEXT_SMALL).font(fonts::MONO),
        w::colored(format!("+{}", pr.additions), TEXT_SMALL, |c| c.success).font(fonts::MONO),
        w::colored(format!("−{}", pr.deletions), TEXT_SMALL, |c| c.danger).font(fonts::MONO),
        w::muted(format!("{} files", pr.changed_files), TEXT_SMALL),
    ]
    .spacing(S)
    .align_y(Alignment::Center);
    if !pr.author.is_empty() {
        header_meta = header_meta.push(w::muted(format!("@{}", pr.author), TEXT_SMALL));
    }
    if let Some((lbl, rtone)) = review_badge(&pr.review_status, false) {
        header_meta = header_meta.push(w::badge_capsule(lbl, Some(rtone)));
    }
    if pr.auto_merge_enabled {
        header_meta = header_meta.push(w::badge_capsule("Auto-merge", Some(|c| c.success)));
    }

    let mut header_col = column![
        row![
            w::muted(identity.clone(), TEXT_SMALL).width(Length::Fill),
            w::small_button("Refresh", w::ghost_style, Some(core(Event::SelectPullRequest { key: pr.key.clone() }))),
        ]
        .align_y(Alignment::Center),
        text(&pr.title).size(if compact { TEXT_UI + 2.0 } else { TEXT_TITLE }).font(fonts::semibold()),
        header_meta.wrap(),
    ]
    .spacing(XS);

    if !pr.reviewers.is_empty() || !pr.labels.is_empty() {
        let mut extra = Vec::new();
        if !pr.reviewers.is_empty() {
            extra.push(format!("Reviewers: {}", pr.reviewers.iter().map(|r| format!("@{r}")).collect::<Vec<_>>().join(", ")));
        }
        if !pr.labels.is_empty() {
            extra.push(format!("Labels: {}", pr.labels.join(", ")));
        }
        header_col = header_col.push(w::faint(extra.join(" · "), TEXT_CAPTION));
    }
    header_col = header_col.push(actions.wrap());

    let mut content = column![w::card(header_col).width(Length::Fill)].spacing(M).padding(if compact { M } else { L });

    if pr.loading {
        return w::scroll(content.push(w::muted("Loading pull request…", TEXT_UI))).into();
    }
    if let Some(error) = &pr.error {
        return w::scroll(
            content.push(
                container(
                    row![
                        w::colored(error, TEXT_UI, |c| c.danger).width(Length::Fill),
                        w::small_button("Retry", w::secondary_style, Some(core(Event::SelectPullRequest { key: pr.key.clone() }))),
                    ]
                    .spacing(S),
                )
                .padding(S)
                .width(Length::Fill)
                .style(w::banner_style(|c| c.danger)),
            ),
        )
        .into();
    }

    let draft = app.pr_review_drafts.get(&pr.key);
    let blocked = matches!(pr.merge_status.as_str(), "conflicting" | "blocked" | "dirty");
    if blocked {
        content = content.push(
            container(w::colored(
                if pr.merge_status == "blocked" { "A repository rule is blocking the merge." } else { "Resolve conflicts before merging." },
                TEXT_SMALL,
                |c| c.danger,
            ))
            .padding(S)
            .width(Length::Fill)
            .style(w::banner_style(|c| c.danger)),
        );
    }
    if pr.behind_by > 0 && !pr.update_methods.is_empty() {
        let method = pr.update_methods.first().cloned().unwrap_or_else(|| "merge".into());
        content = content.push(
            container(
                row![
                    w::colored(
                        format!("Branch is {} commit{} behind {}.", pr.behind_by, if pr.behind_by == 1 { "" } else { "s" }, pr.base),
                        TEXT_SMALL,
                        |c| c.warning,
                    )
                    .width(Length::Fill),
                    w::small_button(
                        "Update Branch",
                        w::secondary_style,
                        (!busy).then(|| core(Event::PullRequestAction { key: pr.key.clone(), action: "update-branch".into(), merge_method: method })),
                    ),
                ]
                .spacing(S)
                .align_y(Alignment::Center),
            )
            .padding(S)
            .width(Length::Fill)
            .style(w::banner_style(|c| c.warning)),
        );
    }
    if let Some(error) = pr.submission_result.as_ref().filter(|s| !s.is_empty()) {
        content = content.push(container(w::colored(error, TEXT_SMALL, |c| c.danger)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.danger)));
    }

    let conv_count = pr.conversation.len() + pr.review_threads.len();
    let pass_checks = pr.checks.iter().filter(|c| c.status == "success").count();
    let guide_count = pr.review_guide.as_ref().map_or(0, |g| g.stops.len());
    let ai_count = pr.ai_review.as_ref().map_or(0, |r| r.findings.len());
    let tabs: [(&str, String); 6] = [
        ("overview", "Overview".into()),
        ("conversation", if conv_count > 0 { format!("Conversation ({conv_count})") } else { "Conversation".into() }),
        ("checks", if !pr.checks.is_empty() { format!("Checks ({pass_checks}/{})", pr.checks.len()) } else { "Checks".into() }),
        ("files", if pr.changed_files > 0 { format!("Files ({})", pr.changed_files) } else { "Files".into() }),
        ("guide", if guide_count > 0 { format!("Guide ({guide_count})") } else { "Guide".into() }),
        ("ai-review", if ai_count > 0 { format!("AI Review ({ai_count})") } else { "AI Review".into() }),
    ];
    let mut tab_row = row![].spacing(XXS).align_y(Alignment::Center);
    for (id, label) in tabs {
        let active = app.pr_section == id;
        tab_row = tab_row.push(w::small_button(
            label,
            if active { w::primary_style } else { w::secondary_style },
            Some(Message::PullRequestSection(id.into())),
        ));
    }
    content = content.push(tab_row);

    match app.pr_section.as_str() {
        "conversation" => {
            if pr.conversation_loading {
                content = content.push(w::muted("Loading conversation…", TEXT_UI));
            } else if let Some(error) = &pr.conversation_error {
                content = content
                    .push(w::colored(error, TEXT_UI, |c| c.danger))
                    .push(w::small_button("Retry", w::secondary_style, Some(core(Event::SelectPullRequest { key: pr.key.clone() }))));
            } else {
                if pr.conversation_truncated {
                    content = content.push(w::muted("Some comments are available on the provider.", TEXT_SMALL));
                }
                for thread in &pr.review_threads {
                    content = content.push(review_thread_card(app, pr, thread, busy));
                }
                if !pr.conversation.is_empty() {
                    content = content.push(work_comments(app, &pr.conversation));
                } else if pr.review_threads.is_empty() {
                    content = content.push(w::muted("No comments yet.", TEXT_SMALL));
                }
            }
            if open && !pr.review_verdicts.is_empty() {
                let verdicts: Vec<_> = [("approve", None, "Approve"), ("request-changes", None, "Request Changes"), ("comment", None, "Comment as Review")]
                    .into_iter()
                    .filter(|(key, _, _)| pr.review_verdicts.iter().any(|verdict| verdict == key))
                    .collect();
                let verdict = draft
                    .map(|d| d.verdict.as_str())
                    .filter(|key| pr.review_verdicts.iter().any(|v| v == key))
                    .or_else(|| pr.review_verdicts.first().map(String::as_str))
                    .unwrap_or_default();
                let body = draft.map_or("", |d| d.body.as_str());
                content = content.push(w::card(
                    column![
                        w::heading("Review"),
                        w::segmented(&verdicts, verdict, |v| Message::PrReviewVerdictChanged(v.into())),
                        w::editor(&app.pr_review_editor)
                            .placeholder("Write a review summary…")
                            .height(90)
                            .on_action(Message::PrReviewEditorAction),
                        w::small_button(
                            "Submit Review",
                            w::primary_style,
                            (!busy && (verdict == "approve" || !body.trim().is_empty())).then(|| Message::SubmitPrReview(pr.key.clone())),
                        ),
                    ]
                    .spacing(S),
                ));
            }
            if pr.can_comment {
                let body = draft.map_or("", |d| d.comment.as_str());
                content = content.push(w::card(
                    column![
                        w::heading("Comment"),
                        w::editor(&app.pr_comment_editor)
                            .placeholder("Leave a comment…")
                            .height(80)
                            .on_action(Message::PrCommentEditorAction),
                        w::small_button(
                            "Post Comment",
                            w::primary_style,
                            (!busy && !body.trim().is_empty()).then(|| Message::SubmitPrComment(pr.key.clone())),
                        ),
                    ]
                    .spacing(S),
                ));
            }
        }
        "checks" => {
            if pr.checks.is_empty() {
                content = content.push(w::muted("No checks reported.", TEXT_UI));
            }
            for check in &pr.checks {
                let ctone = checks_tone(&check.status);
                let mut left = column![row![
                    text(&check.name).size(TEXT_UI).font(fonts::medium()),
                ].spacing(XS)].spacing(XXS).width(Length::Fill);
                if !check.description.is_empty() {
                    left = left.push(w::faint(&check.description, TEXT_CAPTION));
                }
                let mut r = row![
                    left,
                ]
                .spacing(S)
                .align_y(Alignment::Center);
                if check.required {
                    r = r.push(w::badge_capsule("Required", None));
                }
                r = r.push(w::badge_capsule(&check.status, Some(ctone)));
                if !check.url.is_empty() {
                    r = r.push(w::small_button("Details", w::ghost_style, Some(Message::OpenUrl(check.url.clone()))));
                }
                content = content.push(container(r).padding(S).width(Length::Fill).style(w::inset_surface));
            }
        }
        "files" => {
            if pr.files_loading {
                content = content.push(w::muted("Loading changed files…", TEXT_UI));
            } else if !pr.files_loaded {
                if let Some(error) = &pr.files_error {
                    content = content.push(w::colored(error, TEXT_UI, |c| c.danger));
                }
                content = content.push(w::small_button(
                    "Load Changed Files",
                    w::secondary_style,
                    Some(core(Event::LoadPullRequestFiles { key: pr.key.clone() })),
                ));
            }
            if pr.files_truncated {
                content = content.push(w::muted("More files are available on the provider.", TEXT_SMALL));
            }
            if pr.files_loaded && pr.files.is_empty() {
                content = content.push(w::muted("No changed files.", TEXT_UI));
            }
            for file in &pr.files {
                let expanded = app.pr_expanded_files.contains(&file.path);
                let pr_key = pr.key.clone();
                let fpath = file.path.clone();
                let hdr = row![
                    w::label_button(
                        if expanded { format!("▾ {}", file.path) } else { format!("▸ {}", file.path) },
                        w::ghost_style,
                        Some(Message::TogglePullRequestDiff(file.path.clone())),
                    ),
                    Space::new().width(Length::Fill),
                    w::colored(format!("+{}", file.additions), TEXT_CAPTION, |c| c.success).font(fonts::MONO),
                    w::colored(format!("−{}", file.deletions), TEXT_CAPTION, |c| c.danger).font(fonts::MONO),
                    w::checkbox(file.viewed)
                        .label("Viewed")
                        .on_toggle(move |viewed| core(Event::SetPullRequestFileViewed { key: pr_key.clone(), path: fpath.clone(), viewed })),
                ]
                .spacing(S)
                .align_y(Alignment::Center);
                let mut fcol = Column::new().spacing(XS).push(hdr);
                if expanded {
                    fcol = fcol.push(if file.hunks.is_empty() {
                        w::muted("No text diff available", TEXT_SMALL).into()
                    } else {
                        super::panel::diff::diff_file_body(file, false)
                    });
                }
                content = content.push(w::card(fcol).width(Length::Fill));
            }
        }
        "guide" => content = content.push(guide_card(pr, busy)),
        "ai-review" => content = content.push(ai_review_card(pr, busy)),
        _ => {
            if !pr.breakdown_summary.is_empty() {
                content = content.push(container(w::faint(&pr.breakdown_summary, TEXT_SMALL).font(fonts::MONO)).padding(S).width(Length::Fill).style(w::inset_surface));
            }
            content = content.push(if pr.body.is_empty() {
                w::muted("No description", TEXT_UI).into()
            } else {
                work_markdown(app, &pr.body)
            });
            if !pr.linked_threads.is_empty() {
                let mut tcol = Column::new().spacing(XS).push(w::heading("Linked Threads"));
                for t in &pr.linked_threads {
                    let lbl = if t.settled { format!("{} (Settled)", t.title) } else { t.title.clone() };
                    tcol = tcol.push(w::label_button(lbl, w::ghost_style, Some(core(Event::SelectThread { thread_id: t.id.clone() }))));
                }
                content = content.push(w::card(tcol).width(Length::Fill));
            }
            let allows = |action: &str| pr.allowed_actions.iter().any(|allowed| allowed == action);
            if open && !pr.draft && !blocked && allows("merge") && !pr.merge_methods.is_empty() {
                let methods: Vec<_> = [("squash", None, "Squash"), ("merge", None, "Merge Commit"), ("rebase", None, "Rebase")]
                    .into_iter()
                    .filter(|(key, _, _)| pr.merge_methods.iter().any(|method| method == key))
                    .collect();
                let method = draft
                    .map(|d| d.merge_method.as_str())
                    .filter(|key| pr.merge_methods.iter().any(|m| m == key))
                    .or_else(|| pr.merge_methods.first().map(String::as_str))
                    .unwrap_or_default();
                let method_label = methods.iter().find(|(key, _, _)| *key == method).map(|(_, _, label)| *label).unwrap_or(method);
                let mut merge_row = row![
                    w::segmented(&methods, method, |method| Message::PrMergeMethodChanged(method.into())),
                    w::small_button(
                        "Merge…",
                        w::primary_style,
                        (!busy).then(|| Message::Overlay(Some(Overlay::ConfirmPullRequest {
                            key: pr.key.clone(),
                            action: "merge".into(),
                            method: method.into(),
                            title: format!("Merge {identity}?"),
                            message: format!("{method_label} into {}.", pr.base),
                        }))),
                    ),
                ]
                .spacing(S);
                if allows("enable-auto-merge") && !pr.auto_merge_enabled {
                    merge_row = merge_row.push(w::small_button(
                        "Auto-Merge",
                        w::secondary_style,
                        (!busy).then(|| core(Event::PullRequestAction { key: pr.key.clone(), action: "enable-auto-merge".into(), merge_method: method.into() })),
                    ));
                }
                content = content.push(merge_row.wrap());
            }
            let mut state_actions = Vec::new();
            for (action, label, available) in [
                ("disable-auto-merge", "Disable Auto-Merge", pr.auto_merge_enabled),
                ("ready", "Ready for Review", open && pr.draft),
                ("draft", "Convert to Draft", open && !pr.draft),
                ("reopen", "Reopen", pr.state == "closed"),
                ("approve-workflows", "Approve Workflows", true),
                ("delete-branch", "Delete Branch", true),
                ("revert", "Revert", true),
            ] {
                if available && allows(action) {
                    state_actions.push(
                        w::small_button(
                            label,
                            w::secondary_style,
                            (!busy).then(|| core(Event::PullRequestAction { key: pr.key.clone(), action: action.into(), merge_method: String::new() })),
                        )
                        .into(),
                    );
                }
            }
            if open && allows("close") {
                state_actions.push(
                    w::small_button(
                        "Close…",
                        w::secondary_style,
                        (!busy).then(|| Message::Overlay(Some(Overlay::ConfirmPullRequest {
                            key: pr.key.clone(),
                            action: "close".into(),
                            method: String::new(),
                            title: format!("Close {identity}?"),
                            message: "Close this pull request without merging.".into(),
                        }))),
                    )
                    .into(),
                );
            }
            if !state_actions.is_empty() {
                content = content.push(row(state_actions).spacing(S).wrap());
            }
        }
    }
    w::scroll(content).height(Length::Fill).into()
}

fn review_thread_card<'a>(app: &'a App, pr: &'a PullRequestDetailView, thread: &'a PullRequestReviewThreadView, busy: bool) -> Element<'a, Message> {
    let loc = if thread.path.is_empty() {
        "Overview thread".to_owned()
    } else if thread.line > 0 {
        format!("{}:{} ({})", thread.path, thread.line, thread.side)
    } else {
        thread.path.clone()
    };
    let mut hdr = row![w::faint(loc, TEXT_CAPTION).font(fonts::MONO).width(Length::Fill)].spacing(XS).align_y(Alignment::Center);
    if thread.outdated {
        hdr = hdr.push(w::badge_capsule("Outdated", None));
    }
    if thread.resolved {
        hdr = hdr.push(w::badge_capsule("Resolved", Some(|c| c.success)));
    }
    if thread.can_resolve && !thread.id.is_empty() {
        hdr = hdr.push(w::small_button(
            if thread.resolved { "Reopen" } else { "Resolve" },
            w::secondary_style,
            (!busy).then(|| core(Event::SetPullRequestThreadResolved {
                key: pr.key.clone(),
                thread_id: thread.id.clone(),
                resolved: !thread.resolved,
            })),
        ));
    }
    let mut col = Column::new().spacing(S).push(hdr).push(work_comments(app, &thread.comments));
    if pr.can_comment && !thread.id.is_empty() {
        let reply_val = app.pr_reply_drafts.get(&thread.id).map(String::as_str).unwrap_or("");
        let tid = thread.id.clone();
        col = col.push(
            row![
                w::input("Reply to thread…", reply_val)
                    .on_input(move |v| Message::PrThreadReplyChanged(tid.clone(), v))
                    .on_submit(Message::SubmitPrThreadReply(pr.key.clone(), thread.id.clone()))
                    .width(Length::Fill),
                w::small_button(
                    "Reply",
                    w::secondary_style,
                    (!busy && !reply_val.trim().is_empty()).then(|| Message::SubmitPrThreadReply(pr.key.clone(), thread.id.clone())),
                ),
            ]
            .spacing(XS),
        );
    }
    w::card(col).width(Length::Fill).into()
}

fn guide_card<'a>(pr: &'a PullRequestDetailView, busy: bool) -> Element<'a, Message> {
    let guide = pr.review_guide.as_ref();
    let running = guide.is_some_and(|g| g.status == "running");
    let mut col = Column::new().spacing(S).push(
        row![
            w::heading("Review Guide"),
            Space::new().width(Length::Fill),
            w::small_button(
                if running { "Generating…" } else if guide.is_some_and(|g| !g.stops.is_empty()) { "Regenerate Guide" } else { "Generate Guide" },
                w::primary_style,
                (!busy && !running).then(|| core(Event::GeneratePullRequestGuide { key: pr.key.clone() })),
            ),
        ]
        .spacing(S)
        .align_y(Alignment::Center),
    );
    if let Some(g) = guide {
        col = col.push(guide_body(g));
    } else {
        col = col.push(w::muted("Generates a stop-by-stop guided tour of this pull request.", TEXT_SMALL));
    }
    w::card(col).width(Length::Fill).into()
}

fn guide_body<'a>(g: &'a PullRequestGuideView) -> Element<'a, Message> {
    let mut col = Column::new().spacing(S);
    if g.is_stale {
        col = col.push(container(w::colored("PR head changed since this guide was generated.", TEXT_SMALL, |c| c.warning)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.warning)));
    }
    if let Some(err) = &g.error && !err.is_empty() {
        col = col.push(container(w::colored(err, TEXT_SMALL, |c| c.danger)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.danger)));
    }
    for (idx, stop) in g.stops.iter().enumerate() {
        let mut hdr = row![
            w::badge_capsule(format!("{}", idx + 1), Some(|c| c.info)),
            text(&stop.title).size(TEXT_UI).font(fonts::medium()).width(Length::Fill),
        ]
        .spacing(XS)
        .align_y(Alignment::Center);
        if !stop.attention_kind.is_empty() {
            hdr = hdr.push(w::badge_capsule(&stop.attention_kind, Some(|c| c.warning)));
        }
        let mut scol = Column::new().spacing(XXS).push(hdr);
        if !stop.summary.is_empty() {
            scol = scol.push(text(&stop.summary).size(TEXT_SMALL));
        }
        if !stop.attention_note.is_empty() {
            scol = scol.push(w::colored(&stop.attention_note, TEXT_CAPTION, |c| c.warning));
        }
        for file in &stop.files {
            scol = scol.push(w::faint(file, TEXT_CAPTION).font(fonts::MONO));
        }
        for q in &stop.questions {
            scol = scol.push(w::muted(format!("? {q}"), TEXT_CAPTION));
        }
        col = col.push(container(scol).padding(S).width(Length::Fill).style(w::inset_surface));
    }
    col.into()
}

fn ai_review_card<'a>(d: &'a PullRequestDetailView, pr_busy: bool) -> Element<'a, Message> {
    let mut card_col = Column::new().spacing(S);
    let busy = pr_busy || d.ai_review.as_ref().is_some_and(|r| r.busy);
    let mut hdr = row![w::heading("AI Code Review"), Space::new().width(Length::Fill)]
        .spacing(XS)
        .align_y(Alignment::Center);

    if let Some(rev) = &d.ai_review && rev.busy && !rev.run_id.is_empty() {
        hdr = hdr.push(w::small_button("Cancel", w::danger_style, Some(core(Event::CancelPrReview { run_id: rev.run_id.clone() }))));
    } else {
        hdr = hdr
            .push(w::small_button("Run AI Review", w::primary_style, (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: false }))))
            .push(w::small_button("Full Review", w::secondary_style, (!busy).then(|| core(Event::StartPrReview { key: d.key.clone(), full: true }))));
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
        col = col.push(container(w::colored("PR head changed since this review; re-run before publishing.", TEXT_SMALL, |c| c.warning)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.warning)));
    }
    if let Some(err) = &rev.error {
        col = col.push(container(w::colored(err, TEXT_SMALL, |c| c.danger)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.danger)));
    }
    if let Some(pub_id) = &rev.published_review_id {
        col = col.push(container(w::colored(format!("Published to remote review ({pub_id})"), TEXT_SMALL, |c| c.success)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.success)));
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
    if !rev.findings.is_empty() {
        col = col.push(
            row![
                w::muted(format!("{} of {} selected", rev.selected_count, rev.findings.len()), TEXT_CAPTION).width(Length::Fill),
                w::small_button(
                    "Select All",
                    w::ghost_style,
                    (!rev.busy && (rev.selected_count as usize) < rev.findings.len())
                        .then(|| core(Event::SetAllPrFindingsSelected { run_id: rev.run_id.clone(), selected: true })),
                ),
                w::small_button(
                    "Clear",
                    w::ghost_style,
                    (!rev.busy && rev.selected_count > 0)
                        .then(|| core(Event::SetAllPrFindingsSelected { run_id: rev.run_id.clone(), selected: false })),
                ),
            ]
            .spacing(XS)
            .align_y(Alignment::Center),
        );
    }
    for f in &rev.findings {
        let sev_tone: w::Tone = match f.severity.as_str() {
            "high" => |c| c.danger,
            "medium" => |c| c.warning,
            _ => |c| c.info,
        };
        let (run_id, fid) = (rev.run_id.clone(), f.id.clone());
        let mut cb = w::checkbox(f.selected);
        if !rev.busy {
            cb = cb.on_toggle(move |selected| core(Event::TogglePrFinding { run_id: run_id.clone(), finding_id: fid.clone(), selected }));
        }
        let mut f_hdr = row![
            cb,
            w::badge_capsule(&f.severity, Some(sev_tone)),
            w::badge_capsule(&f.kind, None),
            text(&f.title).size(TEXT_UI).font(fonts::medium()).width(Length::Fill),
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
            f_col = f_col.push(container(text(q).size(TEXT_CAPTION).font(fonts::MONO)).padding(XS).width(Length::Fill).style(w::inset_sunken));
        }
        if !f.counter_evidence.is_empty() {
            f_col = f_col.push(
                container(w::faint(format!("Counter-evidence: {}", f.counter_evidence), TEXT_CAPTION).font(fonts::MONO))
                    .padding(XS)
                    .width(Length::Fill)
                    .style(w::inset_sunken),
            );
        }
        col = col.push(container(f_col).padding(S).width(Length::Fill).style(w::inset_surface));
    }
    if !rev.findings.is_empty() || rev.can_publish || !rev.usage_summary.is_empty() {
        col = col.push(
            row![
                w::muted(
                    if rev.usage_summary.is_empty() {
                        format!("{} of {} selected for publication", rev.selected_count, rev.findings.len())
                    } else {
                        rev.usage_summary.clone()
                    },
                    TEXT_CAPTION,
                )
                .width(Length::Fill),
                w::small_button(
                    "Publish Selected",
                    w::primary_style,
                    (rev.can_publish && !rev.busy).then(|| core(Event::PublishPrReview { key: d.key.clone(), run_id: rev.run_id.clone() })),
                ),
            ]
            .spacing(S)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}
