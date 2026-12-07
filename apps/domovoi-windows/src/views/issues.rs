use std::rc::Rc;

use domovoi_core::{
    Event,
    view::{ComposerView, IssuePickerView, IssuesView, PullRequestSheetView, SidebarView, ThreadPageView},
};
use windows_reactor::{
    Border, Button, ButtonStyle, Callback, CheckBox, ComboBox, FontWeight, Grid, GridLength, HorizontalAlignment, InfoBar, InfoBarSeverity, Orientation,
    ScrollBarVisibility, ScrollViewer, StackPanel, TextBlock, TextBox, TextTrimming, TextWrapping, Thickness, VerticalAlignment, View,
};

use super::transcript::{Act, Draw};
use crate::{core_link::CoreLink, theme};

fn caption(text: &str) -> TextBlock {
    TextBlock::new().text(text).font_size(theme::CAPTION).opacity(0.65)
}

fn card(lines: Vec<View>) -> View {
    Border::new()
        .padding(Thickness::uniform(12.0))
        .background(theme::code())
        .corner_radius(6.0)
        .content(StackPanel::new().orientation(Orientation::Vertical).spacing(8.0).children(lines))
        .into()
}

fn tell(core: &CoreLink, label: &str, event: Event) -> Button {
    let core = core.clone();
    Button::new()
        .content(TextBlock::new().text(label).font_size(theme::CAPTION + 1.0))
        .on_click(move || core.send(event.clone()))
}

pub fn page(core: &CoreLink, page: &IssuesView, sidebar: &SidebarView, open: &Callback<String>) -> View {
    let mut lines = vec![TextBlock::new().text("Issues").font_size(22.0).into()];
    for project in &sidebar.projects {
        let label = if page.issue_project.as_ref() == Some(&project.id) {
            format!("✓ {}", project.title)
        } else {
            project.title.clone()
        };
        lines.push(
            tell(
                core,
                &label,
                Event::LoadIssues {
                    project_id: project.id.clone(),
                },
            )
            .into(),
        );
    }
    if page.issue_project.is_some() {
        let filters = [("Open", "open"), ("Closed", "closed"), ("All", "all")].map(|(label, filter)| {
            tell(core, label, Event::SetIssueFilter { filter: filter.into() })
                .is_enabled(page.issue_filter != filter)
                .into()
        });
        lines.push(
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(6.0)
                .children(Vec::<View>::from(filters))
                .into(),
        );
    }
    if page.issues_loading {
        lines.push(caption("Loading issues…").into());
    }
    if let Some(notice) = &page.issues_notice {
        lines.push(caption(notice).into());
        if let Some(project_id) = &page.issue_project {
            lines.push(
                tell(
                    core,
                    "Reload issues",
                    Event::LoadIssues {
                        project_id: project_id.clone(),
                    },
                )
                .into(),
            );
        }
    }
    for issue in &page.issue_rows {
        let action = if let Some(id) = &issue.linked_thread_id {
            tell(
                core,
                issue.linked_thread_title.as_deref().unwrap_or("Open thread"),
                Event::SelectThread { thread_id: id.clone() },
            )
        } else {
            tell(
                core,
                "Start thread",
                Event::StartIssueThread {
                    issue_id: issue.issue_id.clone(),
                },
            )
        };
        lines.push(
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(6.0)
                .children(vec![
                    StackPanel::new()
                        .orientation(Orientation::Vertical)
                        .children(vec![
                            tell(
                                core,
                                &issue.issue_label,
                                Event::SelectIssue {
                                    issue_id: issue.issue_id.clone(),
                                },
                            )
                            .into(),
                            caption(&issue.issue_source).into(),
                        ])
                        .into(),
                    action.into(),
                    url_button(open, "Open issue", &issue.issue_url).into(),
                ])
                .into(),
        );
    }
    if page.more_issues {
        lines.push(tell(core, "Load more", Event::LoadMoreIssues).is_enabled(!page.issues_loading).into());
    }
    if let Some(issue) = &page.issue_detail {
        lines.push(TextBlock::new().text(&issue.issue_body).text_wrapping(TextWrapping::Wrap).into());
        if let Some(url) = &issue.closing_pull_request_url {
            lines.push(url_button(open, "Open closing pull request", url).into());
        }
        for comment in &issue.issue_comments {
            lines.push(TextBlock::new().text(comment).text_wrapping(TextWrapping::Wrap).into());
        }
    }
    ScrollViewer::new()
        .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
        .content(card(lines))
        .into()
}

fn url_button(open: &Callback<String>, label: &str, url: &str) -> Button {
    let (open, url) = (open.clone(), url.to_owned());
    Button::new().content(TextBlock::new().text(label)).on_click(move || open.call(url.clone()))
}

pub fn issue_chip(core: &CoreLink, composer: &ComposerView) -> Option<View> {
    let lines = if let Some(issue) = &composer.issue_chip {
        let mut actions = vec![
            tell(
                core,
                "Change issue",
                Event::OpenIssuePicker {
                    project_id: None,
                    from_draft: false,
                },
            )
            .into(),
            tell(core, "Remove issue", Event::DetachIssue).into(),
        ];
        if composer.issue_can_assign {
            actions.push(
                tell(
                    core,
                    if composer.issue_assign_to_me { "✓ Assign to me" } else { "Assign to me" },
                    Event::SetAssignIssueToMe {
                        assign: !composer.issue_assign_to_me,
                    },
                )
                .into(),
            );
        }
        vec![
            TextBlock::new().text(issue).text_wrapping(TextWrapping::Wrap).into(),
            StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(actions).into(),
        ]
    } else if composer.issue_available {
        let from_draft = composer.issue_reference_in_draft;
        vec![
            tell(
                core,
                if from_draft { "Attach issue from draft" } else { "Attach issue" },
                Event::OpenIssuePicker { project_id: None, from_draft },
            )
            .into(),
        ]
    } else {
        return None;
    };
    Some(StackPanel::new().orientation(Orientation::Vertical).spacing(6.0).children(lines).into())
}

pub fn picker_sheet(core: &CoreLink, picker: &IssuePickerView, query: &str, on_query: Callback<Rc<str>>, on_search: Callback<()>) -> View {
    let search = |label: &str| {
        let submit = on_search.clone();
        Button::new().content(TextBlock::new().text(label)).on_click(move || submit.call(()))
    };
    let mut lines = vec![
        TextBlock::new().text("Attach issue").font_size(22.0).into(),
        caption(&picker.issue_picker_project).into(),
        TextBox::new()
            .placeholder_text("Search issues, #123, or a URL")
            .text(query)
            .on_text_changed(on_query)
            .into(),
        search("Search").into(),
    ];
    if picker.issue_picker_loading {
        lines.push(caption("Loading issues…").into());
    }
    if let Some(notice) = &picker.issue_picker_notice {
        lines.push(TextBlock::new().text(notice).text_wrapping(TextWrapping::Wrap).into());
    }
    if picker.issue_picker_retry {
        lines.push(search("Retry").into());
    }
    if let Some(confirmation) = &picker.issue_picker_confirmation {
        lines.push(TextBlock::new().text(confirmation).text_wrapping(TextWrapping::Wrap).into());
        lines.push(tell(core, "Attach to this thread", Event::ConfirmOutsideIssue).into());
    } else {
        for issue in &picker.issue_picker_rows {
            let mut fields = vec![
                TextBlock::new().text(&issue.issue_label).text_wrapping(TextWrapping::Wrap).into(),
                caption(&issue.issue_source).into(),
            ];
            if let Some(thread_id) = &issue.linked_thread_id {
                if let Some(title) = &issue.linked_thread_title {
                    fields.push(caption(title).into());
                }
                fields.push(tell(core, "Open thread", Event::SelectThread { thread_id: thread_id.clone() }).into());
            } else {
                fields.push(
                    tell(
                        core,
                        "Attach",
                        Event::SelectIssuePickerResult {
                            issue_id: issue.issue_id.clone(),
                        },
                    )
                    .is_enabled(!picker.issue_picker_loading)
                    .into(),
                );
            }
            lines.push(card(fields));
        }
        if picker.issue_picker_more {
            lines.push(
                tell(core, "Load more", Event::LoadMoreIssuePicker)
                    .is_enabled(!picker.issue_picker_loading)
                    .into(),
            );
        }
    }
    lines.push(tell(core, "Close", Event::CloseIssuePicker).into());
    let panel = Border::new()
        .background(theme::card())
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center)
        .width(560.0)
        .max_height(560.0)
        .content(
            ScrollViewer::new()
                .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
                .content(card(lines)),
        );
    Border::new().grid_row_span(2).background(theme::scrim()).content(panel).into()
}

pub fn thread_status(core: &CoreLink, page: &ThreadPageView, draw: &Draw<'_>) -> Option<View> {
    let pr = page.pull_request_status.as_ref()?;
    let is_open = matches!(pr.pr_status_state.as_str(), "open" | "draft");
    let state_color = match pr.pr_status_state.as_str() {
        "merged" => "violet",
        "closed" => "red",
        "draft" => "gray",
        _ => "green",
    };
    let state_rgb = domovoi_desktop_host::palette::project_rgb(state_color, draw.dark);
    let state_label = match pr.pr_status_state.as_str() {
        "draft" => "Draft",
        "merged" => "Merged",
        "closed" => "Closed",
        "open" => "Open",
        other => other,
    };
    let mut left: Vec<View> = vec![
        Border::new()
            .padding(Thickness::new(7.0, 2.0, 7.0, 2.0))
            .corner_radius(10.0)
            .background(theme::tint(state_rgb, draw.dark))
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                TextBlock::new()
                    .text(if state_label.is_empty() { format!("#{}", pr.pr_status_number) } else { format!("#{} {state_label}", pr.pr_status_number) })
                    .font_size(theme::CAPTION)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .foreground(theme::rgb(state_rgb)),
            )
            .into(),
    ];
    if !pr.pr_status_title.is_empty() {
        left.push(
            TextBlock::new()
                .text(&pr.pr_status_title)
                .font_size(theme::CAPTION + 1.0)
                .font_weight(FontWeight::SEMI_BOLD)
                .max_width(360.0)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
        );
    }
    if let Some(checks) = &pr.pr_status_checks && !checks.is_empty() {
        left.push(caption(checks).vertical_alignment(VerticalAlignment::Center).into());
    }
    if let Some(review) = &pr.pr_status_review && !review.is_empty() {
        left.push(caption(review).vertical_alignment(VerticalAlignment::Center).into());
    }
    if pr.pr_status_unresolved_count > 0 {
        left.push(caption(&format!("{} review thread{}", pr.pr_status_unresolved_count, if pr.pr_status_unresolved_count == 1 { "" } else { "s" })).vertical_alignment(VerticalAlignment::Center).into());
    }
    let inspect_btn: View = if !pr.pr_status_key.is_empty() {
        let (core_c, key) = (core.clone(), pr.pr_status_key.clone());
        Button::new()
            .style(ButtonStyle::Subtle)
            .content(StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(left))
            .on_click(move || core_c.send(Event::InspectPullRequest { key: key.clone() }))
            .into()
    } else {
        let (on_act, url) = (draw.on_act.clone(), pr.pr_status_url.clone());
        Button::new()
            .style(ButtonStyle::Subtle)
            .content(StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(left))
            .on_click(move || on_act.call(Act::Open(url.clone())))
            .into()
    };

    let mut right: Vec<View> = Vec::new();
    if pr.pr_status_unresolved_count > 0 {
        right.push(tell(core, "Fix Review", Event::HandReviewCommentsToAgent).style(ButtonStyle::Accent).into());
    }
    if is_open {
        if pr.pr_status_following {
            right.push(tell(core, "Stop Watching", Event::WatchPullRequest { key: pr.pr_status_key.clone(), until: String::new() }).style(ButtonStyle::Subtle).into());
        } else {
            right.push(tell(core, "Watch", Event::WatchPullRequest { key: pr.pr_status_key.clone(), until: "checks".into() }).style(ButtonStyle::Subtle).into());
        }
    }
    if page.can_create_pull_request {
        right.push(tell(core, "Create PR…", Event::PreparePullRequest).style(ButtonStyle::Subtle).into());
    }
    if !pr.pr_status_key.is_empty() {
        right.push(tell(core, "Unlink", Event::UnlinkPullRequest { key: pr.pr_status_key.clone() }).style(ButtonStyle::Subtle).into());
    }
    Some(
        Border::new()
            .padding(Thickness::new(10.0, 6.0, 10.0, 6.0))
            .corner_radius(6.0)
            .background(theme::code())
            .border_brush(theme::stroke())
            .border_thickness(Thickness::uniform(1.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((
                        inspect_btn,
                        StackPanel::new().grid_column(1).orientation(Orientation::Horizontal).spacing(4.0).vertical_alignment(VerticalAlignment::Center).children(right),
                    )),
            )
            .into(),
    )
}

pub fn review_sheet(core: &CoreLink, sheet: &PullRequestSheetView, open: &Callback<String>) -> View {
    let mut lines: Vec<View> = vec![TextBlock::new().text("Create Pull Request").font_size(20.0).font_weight(FontWeight::SEMI_BOLD).into()];
    let mut subtitle_parts: Vec<String> = Vec::new();
    if let Some(repo) = &sheet.pr_sheet_repository && !repo.is_empty() {
        subtitle_parts.push(repo.clone());
    }
    if let Some(branch) = &sheet.pr_sheet_branch && !branch.is_empty() {
        subtitle_parts.push(format!("{branch} → {}", sheet.pr_sheet_base));
    }
    if !subtitle_parts.is_empty() {
        lines.push(caption(&subtitle_parts.join(" · ")).font_family(theme::MONO).into());
    }
    if let Some(notice) = &sheet.pr_sheet_notice && !notice.is_empty() {
        lines.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Warning).message(notice).into());
    }
    if let Some(url) = &sheet.pr_sheet_existing_url {
        lines.push(url_button(open, "Open existing pull request", url).style(ButtonStyle::Accent).into());
    } else {
        let (core_t, prev_t) = (core.clone(), sheet.pr_sheet_title.clone());
        lines.push(
            TextBox::new()
                .placeholder_text("Pull request title")
                .text(&prev_t)
                .on_text_changed(move |value: Rc<str>| {
                    if &*value != prev_t {
                        core_t.send(Event::SetPullRequestSheetField { field: "title".into(), value: value.to_string() });
                    }
                })
                .into(),
        );
        let (core_b, prev_b) = (core.clone(), sheet.pr_sheet_body.clone());
        lines.push(
            TextBox::new()
                .placeholder_text("Description")
                .text(&prev_b)
                .accepts_return(true)
                .text_wrapping(TextWrapping::Wrap)
                .min_height(110.0)
                .on_text_changed(move |value: Rc<str>| {
                    if &*value != prev_b {
                        core_b.send(Event::SetPullRequestSheetField { field: "body".into(), value: value.to_string() });
                    }
                })
                .into(),
        );
        if let Some(ticket) = &sheet.pr_sheet_linked_ticket {
            lines.push(caption(&format!("Linked ticket: {ticket}")).into());
        } else if let Some(ticket) = &sheet.pr_sheet_ticket {
            let (link, previous) = (core.clone(), ticket.clone());
            lines.push(
                TextBox::new()
                    .placeholder_text("Ticket number (optional)")
                    .text(ticket)
                    .on_text_changed(move |value: Rc<str>| {
                        if &*value != previous {
                            link.send(Event::SetPullRequestSheetField { field: "ticket".into(), value: value.to_string() });
                        }
                    })
                    .into(),
            );
        }
        if sheet.pr_sheet_templates.len() > 1 {
            let chosen = sheet.pr_sheet_templates.iter().position(|path| Some(path) == sheet.pr_sheet_template.as_ref());
            let (link, templates) = (core.clone(), sheet.pr_sheet_templates.clone());
            lines.push(caption("PR template").into());
            lines.push(
                ComboBox::new()
                    .automation_name("PR template")
                    .items_source(templates.clone())
                    .selected_index(chosen)
                    .on_selection_changed(move |index: Option<usize>| {
                        if let Some(path) = index.filter(|index| Some(*index) != chosen).and_then(|index| templates.get(index)) {
                            link.send(Event::SetPullRequestSheetField { field: "template".into(), value: path.clone() });
                        }
                    })
                    .into(),
            );
        }
        if sheet.pr_sheet_ticket.is_some() || sheet.pr_sheet_linked_ticket.is_some() {
            lines.push(
                tell(core, if sheet.pr_sheet_generating { "Generating…" } else { "Generate with AI" }, Event::GeneratePullRequestDraft)
                    .is_enabled(sheet.pr_sheet_can_generate)
                    .into(),
            );
        }
        if !sheet.pr_sheet_bases.is_empty() {
            let chosen = sheet.pr_sheet_bases.iter().position(|base| base == &sheet.pr_sheet_base);
            let (link, bases) = (core.clone(), sheet.pr_sheet_bases.clone());
            lines.push(caption("Base branch").into());
            lines.push(
                ComboBox::new()
                    .automation_name("Base branch")
                    .items_source(bases.clone())
                    .selected_index(chosen)
                    .on_selection_changed(move |index: Option<usize>| {
                        if let Some(base) = index.filter(|index| Some(*index) != chosen).and_then(|index| bases.get(index)) {
                            link.send(Event::SetPullRequestSheetField { field: "base".into(), value: base.clone() });
                        }
                    })
                    .into(),
            );
        }
        if sheet.pr_sheet_supports_draft {
            let (core_d, next_draft) = (core.clone(), !sheet.pr_sheet_draft);
            lines.push(
                CheckBox::new()
                    .automation_name("Draft pull request")
                    .is_checked(sheet.pr_sheet_draft)
                    .content(TextBlock::new().text("Create as Draft Pull Request"))
                    .on_click(move || core_d.send(Event::SetPullRequestSheetField { field: "draft".into(), value: next_draft.to_string() }))
                    .into(),
            );
        }
        if !sheet.pr_sheet_files.is_empty() {
            lines.push(caption(&format!("Uncommitted files ({}/{})", sheet.pr_sheet_files.iter().filter(|f| f.pr_file_selected).count(), sheet.pr_sheet_files.len())).into());
            for file in &sheet.pr_sheet_files {
                let (core_f, path) = (core.clone(), file.pr_file_path.clone());
                lines.push(
                    CheckBox::new()
                        .automation_name(&file.pr_file_path)
                        .is_checked(file.pr_file_selected)
                        .content(TextBlock::new().text(&file.pr_file_path).font_family(theme::MONO).font_size(theme::CAPTION))
                        .on_click(move || core_f.send(Event::TogglePullRequestFile { path: path.clone() }))
                        .into(),
                );
            }
        }
    }
    if let Some(progress) = &sheet.pr_sheet_progress && !progress.is_empty() {
        lines.push(caption(progress).into());
    }
    let has_files = sheet.pr_sheet_files.iter().any(|f| f.pr_file_selected);
    let mut footer: Vec<View> = vec![tell(core, "Close", Event::ClosePullRequestSheet).into()];
    if sheet.pr_sheet_existing_url.is_none() {
        let cta = if sheet.pr_sheet_loading {
            "Working…"
        } else if has_files {
            "Commit, Push & Create PR"
        } else {
            "Create Pull Request"
        };
        footer.push(tell(core, cta, Event::CreatePullRequest).style(ButtonStyle::Accent).is_enabled(sheet.pr_sheet_can_create).into());
    }
    lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).horizontal_alignment(HorizontalAlignment::Right).children(footer).into());
    let panel = Border::new()
        .background(theme::card())
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center)
        .width(580.0)
        .max_height(600.0)
        .content(
            ScrollViewer::new()
                .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
                .content(card(lines)),
        );
    Border::new().grid_row_span(2).background(theme::scrim()).content(panel).into()
}
