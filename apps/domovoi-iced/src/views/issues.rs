use domovoi_core::{
    Event,
    view::{IssuePickerView, PullRequestSheetView, ThreadPageView},
};
use iced::{
    Element, Length,
    widget::{Column, column, row, scrollable, text, text_editor},
};

use crate::{
    app::{App, Message},
    ui::{tokens::*, widgets as w},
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
    ].spacing(S).padding(L);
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
    if let Some(notice) = &page.issues_notice { list = list.push(w::muted(notice, TEXT_SMALL)); }
    if page.issues_loading { list = list.push(w::muted("Loading issues…", TEXT_SMALL)); }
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
        if page.issue_detail_loading { detail = detail.push(w::muted("Loading issue…", TEXT_UI)); }
        if let Some(error) = &page.issue_detail_error {
            detail = detail.push(w::muted(error, TEXT_UI)).push(w::small_button(
                "Retry", w::secondary_style, Some(core(Event::SelectIssue { issue_id: issue.issue_id.clone() }))
            ));
        }
    } else {
        detail = detail.push(w::heading("Select an issue"));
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
        if let Some(error) = &issue.comments_error { detail = detail.push(w::muted(error, TEXT_UI)); }
        detail = detail.push(work_comments(app, &issue.comments));
    }
    column![
        row![
            iced::widget::container(w::heading("Issues")).width(Length::Fill),
            w::small_button("Integrations", w::secondary_style, Some(Message::OpenSettings(SettingsSection::Integrations))),
            w::small_button("Refresh", w::secondary_style, project.filter(|_| !page.issues_loading).map(|project_id| core(Event::LoadIssues { project_id: project_id.into() }))),
        ].spacing(S).padding(S),
        w::divider(),
        work_panes(app, w::scroll(list).into(), w::scroll(detail).into(), page.issue_selected.is_some()),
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
    iced::widget::pick_list(choices, current, move |choice| choose(choice.id))
        .placeholder("Choose a project").width(Length::Fill).into()
}

pub(super) fn work_panes<'a>(app: &'a App, list: Element<'a, Message>, detail: Element<'a, Message>, selected: bool) -> Element<'a, Message> {
    if app.window_size.width < 1050.0 {
        if selected && app.work_show_detail {
            return column![
                w::small_button("Back to List", w::secondary_style, Some(Message::WorkShowList)),
                detail,
            ].height(Length::Fill).into();
        }
        return list;
    }
    row![
        iced::widget::container(list).width(Length::Fixed(340.0)).height(Length::Fill),
        w::vdivider(),
        iced::widget::container(detail).width(Length::Fill).height(Length::Fill),
    ].height(Length::Fill).into()
}

pub(super) fn work_markdown<'a>(app: &'a App, blocks: &'a [domovoi_core::view::MarkdownBlock]) -> Element<'a, Message> {
    super::markdown::render_blocks(blocks, app.prefs.text_size, app.is_dark(), &app.vm.diagrams, &app.images, Message::Markdown)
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
    ].spacing(M).padding(L);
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
                iced::widget::checkbox(composer.issue_assign_to_me)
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
            rows = rows.push(row![info.width(Length::Fill), action].spacing(S));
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
        text("Attach issue").size(TEXT_TITLE),
        w::muted(&picker.issue_picker_project, TEXT_BODY),
        row![
            w::input("Search issues, #123, or a URL", query)
                .on_input(Message::IssuePickerQuery)
                .on_submit(Message::SubmitIssueSearch),
            w::small_button("Search", w::secondary_style, Some(Message::SubmitIssueSearch)),
        ]
        .spacing(XS),
        scrollable(rows).height(Length::Fill),
        w::small_button("Close", w::ghost_style, Some(core(Event::CloseIssuePicker))),
    ]
    .spacing(S)
    .width(560)
    .height(440);
    w::modal(form, core(Event::CloseIssuePicker), w::Placement::Center)
}

pub fn status(thread: &ThreadPageView) -> Element<'_, Message> {
    let mut controls = row![].spacing(XS);
    if let Some(pr) = &thread.pull_request_status {
        controls = controls.push(w::small_button(
            &pr.pr_status_label,
            w::secondary_style,
            Some(Message::OpenUrl(pr.pr_status_url.clone())),
        ));
        for label in [&pr.pr_status_checks, &pr.pr_status_review].into_iter().flatten() {
            controls = controls.push(w::badge_capsule(label, None));
        }
        if pr.pr_status_has_comments {
            controls = controls.push(w::small_button(
                "Send review to agent",
                w::ghost_style,
                Some(core(Event::HandReviewCommentsToAgent)),
            ));
        }
        if pr.pr_status_following {
            controls = controls.push(w::small_button("Stop following", w::ghost_style, Some(core(Event::StopFollowingPullRequest))));
        }
    } else if thread.can_create_pull_request {
        controls = controls.push(w::small_button(
            "Create pull request",
            w::secondary_style,
            Some(core(Event::PreparePullRequest)),
        ));
    }
    controls.wrap().into()
}

pub fn sheet<'a>(app: &'a App, sheet: &'a PullRequestSheetView) -> Element<'a, Message> {
    let field = |field: &str, value| core(Event::SetPullRequestSheetField { field: field.into(), value });
    let mut form = column![text("Create pull request").size(TEXT_TITLE)].spacing(S);
    if let Some(repo) = &sheet.pr_sheet_repository { form = form.push(w::muted(repo, TEXT_SMALL)); }
    if let Some(branch) = &sheet.pr_sheet_branch {
        form = form.push(w::muted(format!("{branch} → {}", sheet.pr_sheet_base), TEXT_SMALL));
    }
    if let Some(notice) = &sheet.pr_sheet_notice {
        form = form.push(w::muted(notice, TEXT_SMALL));
    }
    if let Some(url) = &sheet.pr_sheet_existing_url {
        form = form.push(w::small_button(
            "Open existing pull request",
            w::primary_style,
            Some(Message::OpenUrl(url.clone())),
        ));
    } else {
        form = form.push(w::input("Title", &sheet.pr_sheet_title).on_input(move |value| field("title", value)));
        form = form.push(
            text_editor(&app.pr_body)
                .placeholder("Description")
                .height(130)
                .on_action(Message::EditPullRequestBody),
        );
        if let Some(ticket) = &sheet.pr_sheet_linked_ticket {
            form = form.push(w::muted(format!("Ticket {ticket}"), TEXT_SMALL));
        } else if let Some(ticket) = &sheet.pr_sheet_ticket {
            form = form.push(w::input("Ticket number (optional)", ticket).on_input(move |value| field("ticket", value)));
        }
        if sheet.pr_sheet_templates.len() > 1 {
            form = form.push(iced::widget::pick_list(
                sheet.pr_sheet_templates.as_slice(),
                sheet.pr_sheet_template.as_ref(),
                move |value| field("template", value),
            ).placeholder("Choose a PR template"));
        }
        if sheet.pr_sheet_ticket.is_some() || sheet.pr_sheet_linked_ticket.is_some() {
            form = form.push(w::small_button(
                if sheet.pr_sheet_generating { "Generating…" } else { "Generate with AI" },
                w::secondary_style,
                sheet.pr_sheet_can_generate.then(|| core(Event::GeneratePullRequestDraft)),
            ));
        }
        if !sheet.pr_sheet_bases.is_empty() {
            form = form.push(iced::widget::pick_list(
                sheet.pr_sheet_bases.as_slice(),
                Some(&sheet.pr_sheet_base),
                move |value| field("base", value),
            ));
        }
        if sheet.pr_sheet_supports_draft {
            form = form.push(
                iced::widget::checkbox(sheet.pr_sheet_draft)
                    .label("Draft")
                    .on_toggle(move |draft| field("draft", draft.to_string())),
            );
        }
        for file in &sheet.pr_sheet_files {
            form = form.push(iced::widget::checkbox(file.pr_file_selected).label(&file.pr_file_path).on_toggle(|_| {
                core(Event::TogglePullRequestFile {
                    path: file.pr_file_path.clone(),
                })
            }));
        }
    }
    let footer = row![
        w::small_button("Close", w::ghost_style, Some(core(Event::ClosePullRequestSheet))),
        w::muted(sheet.pr_sheet_progress.as_deref().unwrap_or_default(), TEXT_SMALL),
        w::small_button(
            if sheet.pr_sheet_loading { "Working…" } else if sheet.pr_sheet_files.iter().any(|file| file.pr_file_selected) { "Commit, Push & Create PR" } else { "Create Pull Request" },
            w::primary_style,
            sheet.pr_sheet_can_create.then(|| core(Event::CreatePullRequest))
        ),
    ]
    .spacing(S);
    w::modal(
        column![scrollable(form).height(Length::Fill), footer].spacing(M).width(580).height(500),
        core(Event::ClosePullRequestSheet),
        w::Placement::Center,
    )
}
