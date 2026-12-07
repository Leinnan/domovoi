use domovoi_core::{
    Event,
    view::{IssuePickerView, PullRequestSheetView, ThreadPageView},
};
use iced::{
    Alignment, Element, Length,
    widget::{Column, column, container, row, text},
};

use crate::{
    app::{App, Message},
    ui::{fonts, icons::Icon, tokens::*, widgets as w},
};

fn core(event: Event) -> Message {
    Message::Core(Box::new(event))
}

pub fn view(app: &App) -> Element<'_, Message> {
    use crate::app::SettingsSection;
    let page = &app.vm.issues;
    let project = page.issue_project.as_deref();
    let mut list = column![
        pick_project(app, project, false, |project_id| core(Event::LoadIssues { project_id })),
    ].spacing(S).padding(M);
    if project.is_some() {
        let search = Event::SearchIssues { query: app.issue_search.clone() };
        list = list
            .push(row![
                w::input("Search issues, #123, or a URL", &app.issue_search)
                    .on_input(Message::IssueBrowserSearch).on_submit(core(search.clone())).width(Length::Fill),
                w::small_button("Search", w::secondary_style, Some(core(search))),
            ].spacing(XS))
            .push(w::segmented(
                &[("open", None, "Open"), ("closed", None, "Closed"), ("all", None, "All")],
                &page.issue_filter,
                |filter| core(Event::SetIssueFilter { filter: filter.into() }),
            ));
    } else {
        list = list.push(w::muted("Choose a project to browse its issues.", TEXT_UI));
    }
    if let Some(notice) = &page.issues_notice {
        list = list.push(iced::widget::container(w::muted(notice, TEXT_SMALL)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.info)));
    }
    let list_placeholder: Option<Element<'_, Message>> = (page.issues_loading && page.issue_rows.is_empty() && project.is_some()).then(|| w::loading_state("Loading issues…"));
    for issue in &page.issue_rows {
        let selected = page.issue_selected.as_ref().is_some_and(|current| current.issue_id == issue.issue_id);
        let metadata = [&issue.issue_source, &issue.issue_state, &issue.issue_assignees]
            .into_iter().filter(|value| !value.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · ");
        list = list.push(w::list_row(column![
            text(&issue.issue_label).width(Length::Fill),
            w::muted(metadata, TEXT_SMALL),
            if issue.linked_thread_id.is_some() { w::muted("Linked thread", TEXT_CAPTION) } else { w::muted("", TEXT_CAPTION) },
        ].spacing(XXS), selected, true)
            .on_press(core(Event::SelectIssue { issue_id: issue.issue_id.clone() })));
    }
    if page.more_issues {
        list = list.push(w::small_button("Load More", w::secondary_style, (!page.issues_loading).then(|| core(Event::LoadMoreIssues))));
    }
    let mut detail = Column::new().spacing(M).padding(L);
    if let Some(issue) = &page.issue_selected {
        let (title, action) = match &issue.linked_thread_id {
            Some(thread_id) => ("Open Thread", Event::SelectThread { thread_id: thread_id.clone() }),
            None => ("Start Thread", Event::StartIssueThread { issue_id: issue.issue_id.clone() }),
        };
        detail = detail.push(text(&issue.issue_label).size(TEXT_TITLE))
            .push(w::muted(format!("{} · {}", issue.issue_source, issue.issue_state), TEXT_SMALL))
            .push(row![
                w::small_button(title, w::primary_style, Some(core(action))),
                w::small_button(provider_label("", &issue.issue_url), w::secondary_style, Some(Message::OpenUrl(issue.issue_url.clone()))),
            ].spacing(S).wrap());
        if page.issue_detail_loading { detail = detail.push(w::loading_state("Loading issue…")); }
        if let Some(error) = &page.issue_detail_error {
            detail = detail.push(iced::widget::container(row![
                w::colored(error, TEXT_SMALL, |c| c.danger).width(Length::Fill),
                w::small_button("Retry", w::secondary_style, Some(core(Event::SelectIssue { issue_id: issue.issue_id.clone() }))),
            ].spacing(S).align_y(iced::Alignment::Center)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.danger)));
        }
    }
    if let Some(issue) = &page.issue_detail {
        detail = detail.push(if issue.description.is_empty() { w::muted("No description", TEXT_UI).into() } else { work_markdown(app, &issue.description) });
        if !issue.related.is_empty() { detail = detail.push(w::heading("Related Pull Requests")); }
        for pr in &issue.related {
            detail = detail.push(w::label_button(format!("{} · {}", pr.title, pr.state), w::ghost_style,
                Some(if let Some(key) = &pr.key { Message::OpenRelatedPullRequest(key.clone()) } else { Message::OpenUrl(pr.url.clone()) })));
        }
        detail = detail.push(w::heading("Conversation"));
        if issue.older_comments {
            detail = detail.push(w::small_button("Load Older Comments", w::secondary_style,
                (!issue.loading_comments).then(|| core(Event::LoadOlderIssueComments))));
        }
        if let Some(error) = &issue.comments_error {
            detail = detail.push(iced::widget::container(w::colored(error, TEXT_SMALL, |c| c.danger)).padding(BANNER_PAD).width(Length::Fill).style(w::banner_style(|c| c.danger)));
        }
        detail = detail.push(work_comments(app, &issue.comments));
    }
    let list_pane: Element<'_, Message> = match list_placeholder {
        Some(p) => column![list, p].height(Length::Fill).into(),
        None => w::scroll(list).height(Length::Fill).into(),
    };
    let detail_pane: Element<'_, Message> = if page.issue_selected.is_some() {
        w::scroll(detail).height(Length::Fill).into()
    } else {
        w::empty_state(Icon::CircleDot, "Select an issue", "Read its description and conversation, or start a thread to work on it.", None)
    };
    column![
        w::page_header(
            row![w::themed_icon(Icon::CircleDot, ICON, |c| c.muted), w::page_title("Issues")].spacing(S).align_y(iced::Alignment::Center),
            row![
                w::small_button("Integrations", w::secondary_style, Some(Message::OpenSettings(SettingsSection::Integrations))),
                w::small_button("Refresh", w::secondary_style, project.filter(|_| !page.issues_loading).map(|project_id| core(Event::LoadIssues { project_id: project_id.into() }))),
            ].spacing(XS).align_y(iced::Alignment::Center),
        ),
        w::divider(),
        work_panes(app, list_pane, detail_pane, page.issue_selected.is_some()),
    ].height(Length::Fill).into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProjectChoice { id: String, title: String }

impl std::fmt::Display for ProjectChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.title) }
}

pub(super) fn pick_project<'a>(
    app: &'a App, selected: Option<&str>, include_all: bool, choose: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let mut choices = Vec::new();
    if include_all { choices.push(ProjectChoice { id: String::new(), title: "All Projects".into() }); }
    choices.extend(app.vm.sidebar.projects.iter().map(|p| ProjectChoice { id: p.id.clone(), title: p.title.clone() }));
    let current = choices.iter().find(|choice| Some(choice.id.as_str()) == selected).cloned();
    w::pick_list(choices, current, move |choice| choose(choice.id))
        .placeholder("Choose a project").width(Length::Fill).into()
}

pub(super) fn work_panes<'a>(app: &'a App, list: Element<'a, Message>, detail: Element<'a, Message>, selected: bool) -> Element<'a, Message> {
    if app.window_size.width < NARROW_BREAKPOINT {
        if selected && app.work_show_detail {
            return column![
                iced::widget::container(w::icon_label_button(Icon::ArrowLeft, "Back to List", w::Kind::Secondary, Some(Message::WorkShowList))).padding([S, M]),
                detail,
            ].height(Length::Fill).into();
        }
        return list;
    }
    row![
        iced::widget::container(list).width(Length::Fixed(LIST_PANE_WIDTH)).height(Length::Fill),
        w::vdivider(),
        iced::widget::container(detail).width(Length::Fill).height(Length::Fill),
    ].height(Length::Fill).into()
}

pub(super) fn work_markdown<'a>(app: &'a App, blocks: &'a [domovoi_core::view::MarkdownBlock]) -> Element<'a, Message> {
    super::markdown::render_blocks(blocks, app.prefs.text_size, app.colors(), &app.vm.diagrams, &app.images, &app.failed_images, Message::Markdown)
}

pub(super) fn work_comments<'a>(app: &'a App, comments: &'a [domovoi_core::view::WorkCommentView]) -> Element<'a, Message> {
    let mut out = Column::new().spacing(S);
    if comments.is_empty() { out = out.push(w::muted("No comments", TEXT_UI)); }
    for comment in comments {
        out = out.push(w::divider())
            .push(w::muted(format!("{} · {}", comment.author, comment.time), TEXT_SMALL))
            .push(work_markdown(app, &comment.body));
        if !comment.url.is_empty() {
            out = out.push(w::small_button("Open Comment", w::ghost_style, Some(Message::OpenUrl(comment.url.clone()))));
        }
    }
    out.into()
}

pub(super) fn provider_label(provider: &str, url: &str) -> &'static str {
    if provider == "github" || url.starts_with("https://github.com/") { "Open on GitHub" }
    else if provider == "gitlab" || url.starts_with("https://gitlab.com/") { "Open on GitLab" }
    else if url.starts_with("https://linear.app/") { "Open in Linear" }
    else { "Open in Browser" }
}

pub(super) fn integrations(app: &App) -> Element<'_, Message> {
    let status = app.vm.pull_requests.integration.as_ref();
    let project = status.map(|s| s.project_id.as_str()).or(app.vm.sidebar.selected_project_id.as_deref());
    let mut rows = column![
        text(format!("Domovoi Server · {}", app.vm.connection.environment_label)),
        pick_project(app, project, false, |project_id| core(Event::CheckProjectIntegration { project_id })),
    ].spacing(M);
    if project.is_none() {
        for viewer in &app.vm.pull_requests.viewers { rows = rows.push(w::muted(viewer, TEXT_SMALL)); }
    }
    if let Some(status) = status {
        if !status.provider.is_empty() {
            rows = rows.push(text(if status.provider == "github" { "GitHub" } else { "GitLab" }));
        }
        if status.status == "checking" { rows = rows.push(w::muted("Checking the server…", TEXT_UI)); }
        if !status.repository.is_empty() { rows = rows.push(text(format!("{} · {}", status.host, status.repository))); }
        if !status.account.is_empty() { rows = rows.push(text(format!("Server account · @{}", status.account))); }
        if !status.message.is_empty() { rows = rows.push(w::muted(&status.message, TEXT_UI)); }
    }
    rows.push(w::small_button("Check Connection Again", w::primary_style,
        project.filter(|_| !status.is_some_and(|s| s.status == "checking"))
            .map(|id| core(Event::CheckProjectIntegration { project_id: id.into() }))))
        .into()
}

pub fn chip(app: &App) -> Element<'_, Message> {
    let composer = &app.vm.composer;
    let open = |from_draft| core(Event::OpenIssuePicker { project_id: None, from_draft });
    if let Some(issue) = &composer.issue_chip {
        let mut actions = row![
            w::badge_capsule(issue, None),
            w::small_button("Change issue", w::secondary_style, Some(open(false))),
            w::small_button("Remove issue", w::ghost_style, Some(core(Event::DetachIssue))),
        ]
        .spacing(XS);
        if composer.issue_can_assign {
            actions = actions.push(
                w::checkbox(composer.issue_assign_to_me)
                    .label("Assign to me")
                    .on_toggle(|assign| core(Event::SetAssignIssueToMe { assign })),
            );
        }
        actions.wrap().into()
    } else if composer.issue_available {
        w::small_button(
            if composer.issue_reference_in_draft {
                "Attach issue from draft"
            } else {
                "Attach issue"
            },
            w::secondary_style,
            Some(open(composer.issue_reference_in_draft)),
        )
        .into()
    } else {
        Column::new().into()
    }
}

pub fn picker_sheet<'a>(picker: &'a IssuePickerView, query: &str) -> Element<'a, Message> {
    let mut rows = Column::new().spacing(S);
    if picker.issue_picker_loading {
        rows = rows.push(w::muted("Loading issues…", TEXT_SMALL));
    }
    if let Some(notice) = &picker.issue_picker_notice {
        rows = rows.push(w::muted(notice, TEXT_SMALL));
    }
    if picker.issue_picker_retry {
        rows = rows.push(w::small_button("Retry", w::secondary_style, Some(Message::SubmitIssueSearch)));
    }
    if let Some(confirmation) = &picker.issue_picker_confirmation {
        rows = rows.push(text(confirmation)).push(w::small_button(
            "Attach to this thread",
            w::primary_style,
            Some(core(Event::ConfirmOutsideIssue)),
        ));
    } else {
        for issue in &picker.issue_picker_rows {
            let action = if let Some(thread_id) = &issue.linked_thread_id {
                w::small_button(
                    "Open thread",
                    w::secondary_style,
                    Some(core(Event::SelectThread { thread_id: thread_id.clone() })),
                )
            } else {
                w::small_button(
                    "Attach",
                    w::primary_style,
                    (!picker.issue_picker_loading).then(|| {
                        core(Event::SelectIssuePickerResult {
                            issue_id: issue.issue_id.clone(),
                        })
                    }),
                )
            };
            let mut info = column![text(&issue.issue_label).size(TEXT_BODY), w::muted(&issue.issue_source, TEXT_SMALL)];
            if let Some(title) = &issue.linked_thread_title {
                info = info.push(w::muted(title, TEXT_SMALL));
            }
            rows = rows.push(row![info.width(Length::Fill), action].spacing(S).align_y(iced::Alignment::Center));
        }
        if picker.issue_picker_more {
            rows = rows.push(w::small_button(
                "Load more",
                w::secondary_style,
                (!picker.issue_picker_loading).then(|| core(Event::LoadMoreIssuePicker)),
            ));
        }
    }
    let form = column![
        w::dialog_header(Some((Icon::CircleDot, |c| c.accent)), "Attach issue", Some(core(Event::CloseIssuePicker))),
        w::muted(&picker.issue_picker_project, TEXT_UI),
        row![
            w::input("Search issues, #123, or a URL", query)
                .on_input(Message::IssuePickerQuery)
                .on_submit(Message::SubmitIssueSearch),
            w::small_button("Search", w::secondary_style, Some(Message::SubmitIssueSearch)),
        ]
        .spacing(XS)
        .align_y(iced::Alignment::Center),
        w::scroll(rows).height(Length::Fill),
        w::dialog_actions(vec![w::label_button("Close", w::secondary_style, Some(core(Event::CloseIssuePicker))).into()]),
    ]
    .spacing(M);
    w::modal(w::dialog(form, DIALOG_L).height(Length::Fill).max_height(SHEET_MAX_HEIGHT), core(Event::CloseIssuePicker), w::Placement::Center)
}

pub fn status(thread: &ThreadPageView) -> Element<'_, Message> {
    let Some(pr) = &thread.pull_request_status else {
        return iced::widget::Space::new().height(0).into();
    };
    let is_open = matches!(pr.pr_status_state.as_str(), "open" | "draft");
    let state_tone: w::Tone = match pr.pr_status_state.as_str() {
        "merged" => |c| c.violet,
        "closed" => |c| c.danger,
        "draft" => |c| c.muted,
        _ => |c| c.success,
    };
    let state_icon = match pr.pr_status_state.as_str() {
        "merged" => Icon::GitMerge,
        "closed" => Icon::CircleX,
        _ => Icon::GitPullRequest,
    };
    let state_label = match pr.pr_status_state.as_str() {
        "draft" => format!("#{} Draft", pr.pr_status_number),
        "merged" => format!("#{} Merged", pr.pr_status_number),
        "closed" => format!("#{} Closed", pr.pr_status_number),
        "open" => format!("#{} Open", pr.pr_status_number),
        _ => format!("#{}", pr.pr_status_number),
    };
    let mut left = row![w::icon_capsule(state_icon, state_label, state_tone)]
        .spacing(S)
        .align_y(Alignment::Center);
    if !pr.pr_status_title.is_empty() {
        left = left.push(text(&pr.pr_status_title).size(TEXT_SMALL).font(fonts::medium()));
    }
    if let Some(checks) = &pr.pr_status_checks && !checks.is_empty() {
        let ctone: w::Tone = match checks.as_str() {
            "passing" => |c| c.success,
            "failing" => |c| c.danger,
            "pending" => |c| c.warning,
            _ => |c| c.muted,
        };
        left = left.push(w::badge_capsule(checks, Some(ctone)));
    }
    if let Some(review) = &pr.pr_status_review && !review.is_empty() {
        let rtone: w::Tone = match review.as_str() {
            "approved" => |c| c.success,
            "changes-requested" => |c| c.danger,
            _ => |c| c.warning,
        };
        left = left.push(w::badge_capsule(review, Some(rtone)));
    }
    if pr.pr_status_unresolved_count > 0 {
        left = left.push(w::badge_capsule(
            format!("{} review comment{}", pr.pr_status_unresolved_count, if pr.pr_status_unresolved_count == 1 { "" } else { "s" }),
            Some(|c| c.warning),
        ));
    }
    let inspect_msg = if !pr.pr_status_key.is_empty() {
        core(Event::InspectPullRequest { key: pr.pr_status_key.clone() })
    } else {
        Message::OpenUrl(pr.pr_status_url.clone())
    };
    let mut bar = row![
        iced::widget::button(left)
            .padding([XXS, XS])
            .style(w::ghost_style)
            .on_press(inspect_msg),
        iced::widget::Space::new().width(Length::Fill),
    ]
    .spacing(XS)
    .align_y(Alignment::Center);

    if pr.pr_status_unresolved_count > 0 {
        bar = bar.push(w::small_button("Fix Review", w::primary_style, Some(core(Event::HandReviewCommentsToAgent))));
    }
    if is_open {
        if pr.pr_status_following {
            bar = bar.push(w::small_button(
                "Stop Watching",
                w::ghost_style,
                Some(core(Event::WatchPullRequest { key: pr.pr_status_key.clone(), until: String::new() })),
            ));
        } else {
            bar = bar.push(w::small_button(
                "Watch",
                w::ghost_style,
                Some(core(Event::WatchPullRequest { key: pr.pr_status_key.clone(), until: "checks".into() })),
            ));
        }
    }
    if thread.can_create_pull_request {
        bar = bar.push(w::small_button("Create PR…", w::ghost_style, Some(core(Event::PreparePullRequest))));
    }
    if !pr.pr_status_key.is_empty() {
        bar = bar.push(w::small_button(
            "Unlink",
            w::ghost_style,
            Some(core(Event::UnlinkPullRequest { key: pr.pr_status_key.clone() })),
        ));
    }
    let banner_tone: w::Tone = if is_open && pr.pr_status_checks.as_deref() == Some("failing") {
        |c| c.danger
    } else if is_open && pr.pr_status_unresolved_count > 0 {
        |c| c.warning
    } else {
        |c| c.muted
    };
    container(bar).padding([TIGHT, M]).width(Length::Fill).style(w::banner_style(banner_tone)).into()
}

pub fn sheet<'a>(app: &'a App, sheet: &'a PullRequestSheetView) -> Element<'a, Message> {
    let field = |field: &str, value| core(Event::SetPullRequestSheetField { field: field.into(), value });
    let subtitle = [
        sheet.pr_sheet_repository.as_deref().filter(|s| !s.is_empty()).map(str::to_owned),
        sheet.pr_sheet_branch.as_ref().map(|b| format!("{b} → {}", sheet.pr_sheet_base)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let mut form = column![
        w::dialog_header(
            Some((Icon::GitPullRequest, |c| c.accent)),
            "Create Pull Request",
            Some(core(Event::ClosePullRequestSheet)),
        ),
    ]
    .spacing(S);
    if !subtitle.is_empty() {
        form = form.push(w::muted(subtitle, TEXT_SMALL));
    }
    if let Some(notice) = &sheet.pr_sheet_notice && !notice.is_empty() {
        form = form.push(container(w::colored(notice, TEXT_SMALL, |c| c.warning)).padding(S).width(Length::Fill).style(w::banner_style(|c| c.warning)));
    }
    if let Some(url) = &sheet.pr_sheet_existing_url {
        form = form.push(w::small_button("Open existing pull request", w::primary_style, Some(Message::OpenUrl(url.clone()))));
    } else {
        form = form.push(w::input("Pull request title", &sheet.pr_sheet_title).on_input(move |value| field("title", value)));
        form = form.push(
            w::editor(&app.pr_body)
                .placeholder("Description")
                .height(130)
                .on_action(Message::EditPullRequestBody),
        );
        if let Some(ticket) = &sheet.pr_sheet_linked_ticket {
            form = form.push(w::muted(format!("Linked ticket: {ticket}"), TEXT_SMALL));
        } else if let Some(ticket) = &sheet.pr_sheet_ticket {
            form = form.push(w::input("Ticket number (optional)", ticket).on_input(move |value| field("ticket", value)));
        }
        if sheet.pr_sheet_templates.len() > 1 {
            form = form.push(w::faint("PR template", TEXT_CAPTION));
            form = form.push(
                w::pick_list(sheet.pr_sheet_templates.as_slice(), sheet.pr_sheet_template.as_ref(), move |value| field("template", value))
                    .placeholder("Choose a PR template"),
            );
        }
        if sheet.pr_sheet_ticket.is_some() || sheet.pr_sheet_linked_ticket.is_some() {
            form = form.push(w::small_button(
                if sheet.pr_sheet_generating { "Generating…" } else { "Generate with AI" },
                w::secondary_style,
                sheet.pr_sheet_can_generate.then(|| core(Event::GeneratePullRequestDraft)),
            ));
        }
        if !sheet.pr_sheet_bases.is_empty() {
            form = form.push(w::faint("Base branch", TEXT_CAPTION));
            form = form.push(w::pick_list(
                sheet.pr_sheet_bases.as_slice(),
                Some(&sheet.pr_sheet_base),
                move |value| field("base", value),
            ));
        }
        if sheet.pr_sheet_supports_draft {
            form = form.push(
                w::checkbox(sheet.pr_sheet_draft)
                    .label("Create as Draft Pull Request")
                    .on_toggle(move |draft| field("draft", draft.to_string())),
            );
        }
        if !sheet.pr_sheet_files.is_empty() {
            form = form.push(w::faint(
                format!("Uncommitted files ({}/{})", sheet.pr_sheet_files.iter().filter(|f| f.pr_file_selected).count(), sheet.pr_sheet_files.len()),
                TEXT_CAPTION,
            ));
            for file in &sheet.pr_sheet_files {
                form = form.push(w::checkbox(file.pr_file_selected).label(&file.pr_file_path).on_toggle(|_| {
                    core(Event::TogglePullRequestFile { path: file.pr_file_path.clone() })
                }));
            }
        }
    }
    let mut actions: Vec<Element<'_, Message>> = vec![w::label_button("Close", w::secondary_style, Some(core(Event::ClosePullRequestSheet))).into()];
    if sheet.pr_sheet_existing_url.is_none() {
        let label = if sheet.pr_sheet_loading {
            "Working…"
        } else if sheet.pr_sheet_files.iter().any(|file| file.pr_file_selected) {
            "Commit, Push & Create PR"
        } else {
            "Create Pull Request"
        };
        actions.push(w::label_button(label, w::primary_style, sheet.pr_sheet_can_create.then(|| core(Event::CreatePullRequest))).into());
    }
    let mut footer_col = Column::new().spacing(XS);
    if let Some(progress) = &sheet.pr_sheet_progress && !progress.is_empty() {
        footer_col = footer_col.push(w::muted(progress, TEXT_SMALL));
    }
    footer_col = footer_col.push(w::dialog_actions(actions));
    w::modal(
        w::dialog(column![w::scroll(form).height(Length::Fill), footer_col].spacing(M), DIALOG_L).height(Length::Fill).max_height(SHEET_MAX_HEIGHT),
        core(Event::ClosePullRequestSheet),
        w::Placement::Center,
    )
}
