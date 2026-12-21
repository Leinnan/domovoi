//! Pull requests outside their own page: the open conversation's, its links,
//! and the dialog that creates one.

use domovoi_core::Event;
use domovoi_core::view::{
    PullRequestSheetView, PullRequestStatusView, ThreadPageView, WorkLinkView,
};
use raven::*;

use super::dialog::{Field, Prompt, given};
use super::ui::Action;
use super::widgets::*;

pub fn state_title(state: &str) -> &str {
    match state {
        "open" => "Open",
        "draft" => "Draft",
        "merged" => "Merged",
        "closed" => "Closed",
        other => other,
    }
}

pub fn state_class(state: &str) -> &'static str {
    match state {
        "open" => "diff-add",
        "merged" => "issue-number",
        "closed" => "diff-del",
        _ => "muted",
    }
}

/// "Open #12", coloured by its state.
pub fn state_badge(parent: Rid, state: &str, draft: bool, number: u32) {
    let state = if draft && state == "open" {
        "draft"
    } else {
        state
    };
    word(
        parent,
        &format!("{} #{number}", state_title(state)),
        12.0,
        state_class(state),
    );
}

/// A check's status in words and its colour; None for one it doesn't know.
pub fn check_status(status: &str) -> Option<(&'static str, &'static str)> {
    Some(match status {
        "passing" | "success" => ("Passing", "diff-add"),
        "failing" | "failure" => ("Failing", "diff-del"),
        "pending" => ("Pending", "usage-warn-text"),
        "action-required" => ("Action needed", "usage-warn-text"),
        "cancelled" => ("Cancelled", "muted"),
        "skipped" => ("Skipped", "muted"),
        "neutral" => ("Neutral", "muted"),
        _ => return None,
    })
}

pub fn checks_badge(parent: Rid, checks: &str) {
    if let Some((text, classes)) = check_status(checks) {
        word(
            parent,
            &format!("Checks: {}", text.to_lowercase()),
            11.5,
            classes,
        );
    }
}

pub fn review_badge(parent: Rid, review: &str, requested: bool) {
    let (text, classes) = match review {
        _ if requested => ("Review requested", "issue-number"),
        "approved" => ("Approved", "diff-add"),
        "changes-requested" => ("Changes requested", "diff-del"),
        "review-required" => ("Review needed", "usage-warn-text"),
        _ => return,
    };
    word(parent, text, 11.5, classes);
}

pub fn link_prompt() -> Action {
    Action::Prompt(Box::new(
        Prompt::new(
            "Link pull request",
            "Link",
            vec![Field::text("PR URL or #123", "")],
            |answers| {
                Some(Event::LinkPullRequest {
                    reference: given(answers.first()?)?,
                })
            },
        )
        .detail("Enter a pull request URL or number from this repository."),
    ))
}

/// The conversation's pull request, what can be done with it, and its links.
pub struct WorkCard {
    pub root: Rid,
    body: Rid,
    last: Option<(
        bool,
        bool,
        Option<PullRequestStatusView>,
        Vec<WorkLinkView>,
    )>,
}

impl WorkCard {
    pub fn new(parent: Rid) -> Self {
        let root = card(parent, "card", 10.0, 6.0);
        name(root, "work-strip");
        let body = add(root, panel(R_WIDGET_VBOX, 6.0));
        visible(root, false);
        Self {
            root,
            body,
            last: None,
        }
    }

    pub fn update(&mut self, thread: &ThreadPageView, inspect_pr: bool, actions: &Actions) {
        let next = (
            inspect_pr,
            thread.can_create_pull_request,
            thread.pull_request_status.clone(),
            thread.links.clone(),
        );
        if self.last.as_ref() == Some(&next) {
            return;
        }
        unsafe { Rwidget_clear_children(self.body) };
        if let Some(status) = &next.2 {
            self.status(status, next.1, inspect_pr, actions);
        }
        for link in &next.3 {
            let line = row(self.body, 8.0);
            let glyph = icon(
                line,
                if link.kind == "pull_request" {
                    "git-pull-request"
                } else {
                    "circle-dot"
                },
                13.0,
            );
            unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
            let open = add(
                line,
                button(
                    &link.label,
                    R_BUTTON_FLAT,
                    actions,
                    if link.pr_key.is_empty() || !inspect_pr {
                        Action::OpenUrl(link.url.clone())
                    } else {
                        Action::core(Event::InspectPullRequest {
                            key: link.pr_key.clone(),
                        })
                    },
                ),
            );
            class(open, "link-action");
            unsafe { Rslot_set_valign(open, R_VALIGN_CENTER) };
            wide(line, &link.title, 12.0, "muted");
            if !link.state.is_empty() {
                word(
                    line,
                    state_title(&link.state),
                    11.5,
                    state_class(&link.state),
                );
            }
        }
        visible(self.root, next.2.is_some() || !next.3.is_empty());
        self.last = Some(next);
    }

    fn status(
        &self,
        pr: &PullRequestStatusView,
        can_create: bool,
        inspect_pr: bool,
        actions: &Actions,
    ) {
        let open = matches!(pr.pr_status_state.as_str(), "open" | "draft");
        let key = || pr.pr_status_key.clone();
        let line = row(self.body, 8.0);
        let inspect = if pr.pr_status_key.is_empty() || !inspect_pr {
            Action::OpenUrl(pr.pr_status_url.clone())
        } else {
            Action::core(Event::InspectPullRequest { key: key() })
        };
        state_badge(line, &pr.pr_status_state, false, pr.pr_status_number);
        let title = fill(
            line,
            button(&pr.pr_status_title, R_BUTTON_FLAT, actions, inspect.clone()),
        );
        class(title, "link-action");
        unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
        checks_badge(line, pr.pr_status_checks.as_deref().unwrap_or_default());
        review_badge(
            line,
            pr.pr_status_review.as_deref().unwrap_or_default(),
            false,
        );
        if pr.pr_status_following {
            word(line, "Watching", 11.5, "muted");
        }
        let hand_over = Action::core(Event::HandReviewCommentsToAgent);
        if pr.pr_status_unresolved_count > 0 {
            word(
                line,
                &format!("{} unresolved", pr.pr_status_unresolved_count),
                11.5,
                "usage-warn-text",
            );
            chip(line, "Fix review", actions, hand_over.clone());
        }
        let mut entries = vec![("Inspect pull request".into(), inspect)];
        if pr.pr_status_unresolved_count > 0 {
            entries.push(("Send review to agent".into(), hand_over));
        }
        if open {
            let watch = |until: &str| {
                Action::core(Event::WatchPullRequest {
                    key: key(),
                    until: until.into(),
                })
            };
            if pr.pr_status_following {
                entries.push(("Stop watching".into(), watch("")));
            } else {
                entries.push(("Watch until checks finish".into(), watch("checks")));
                entries.push(("Watch until merged".into(), watch("merged")));
            }
        }
        if !pr.pr_status_url.is_empty() {
            entries.push((
                "Open in browser".into(),
                Action::OpenUrl(pr.pr_status_url.clone()),
            ));
            entries.push((
                "Copy link".into(),
                Action::CopyText(pr.pr_status_url.clone()),
            ));
        }
        if can_create {
            entries.push((
                "Create pull request…".into(),
                Action::core(Event::PreparePullRequest),
            ));
        }
        entries.push(("Link another pull request…".into(), link_prompt()));
        entries.push((
            "Unlink from conversation…".into(),
            Action::Confirm {
                title: "Unlink this pull request?".into(),
                detail: format!("#{} {}", pr.pr_status_number, pr.pr_status_title),
                event: Box::new(Event::UnlinkPullRequest { key: key() }),
            },
        ));
        more_button(line, "Pull request actions", actions, entries);
    }
}

struct Sheet {
    root: Rid,
    title: Rid,
    body: Rid,
    ticket: Rid,
    scroll: Rid,
    extra: Rid,
    footer: Rid,
    last: PullRequestSheetView,
}

/// The dialog that creates a pull request. The core holds every value; the
/// title and description keep their widgets so typing isn't interrupted.
#[derive(Default)]
pub struct PullRequestSheet {
    sheet: Option<Sheet>,
    /// The user closed it and the core hasn't yet.
    closing: bool,
}

impl PullRequestSheet {
    /// The open dialog, to look up its widgets (the UI fixture).
    #[cfg(debug_assertions)]
    pub fn root(&self) -> Option<Rid> {
        self.sheet.as_ref().map(|sheet| sheet.root)
    }

    /// True once when the user closed the dialog themself.
    pub fn dismissed(&mut self) -> bool {
        let dismissed = self.sheet.take_if(|sheet| !valid(sheet.root)).is_some();
        self.closing |= dismissed;
        dismissed
    }

    pub fn update(&mut self, window: Rid, view: Option<&PullRequestSheetView>, actions: &Actions) {
        let Some(view) = view else {
            self.closing = false;
            if let Some(sheet) = self.sheet.take()
                && valid(sheet.root)
            {
                unsafe { Rdialog_close(sheet.root, 0) };
            }
            return;
        };
        if self.closing {
            return;
        }
        match &mut self.sheet {
            Some(sheet) if sheet.last == *view => return,
            Some(_) => {}
            none => *none = Some(Sheet::open(window, view, actions)),
        }
        if let Some(sheet) = &mut self.sheet {
            sheet.draw(view, actions);
        }
    }
}

fn set_field(field: &'static str, value: String) -> Action {
    Action::core(Event::SetPullRequestSheetField {
        field: field.into(),
        value,
    })
}

impl Sheet {
    fn open(window: Rid, view: &PullRequestSheetView, actions: &Actions) -> Self {
        let root = panel(R_WIDGET_VBOX, 10.0);
        padding(root, 18.0, 16.0);
        unsafe { Rwidget_set_min_size(root, 600.0, 0.0) };
        name(root, "pull-request-sheet");
        add(root, label("Create pull request", 17.0, true));
        let scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe { Rwidget_set_max_size(scroll, -1.0, 360.0) };
        let content = add(scroll, panel(R_WIDGET_VBOX, 8.0));
        let title = add(content, input("Pull request title", &view.pr_sheet_title));
        name(title, "pull-request-title");
        on_text(title, actions, |text| set_field("title", text));
        let body = add(content, unsafe {
            Rtext_editor_create(string(&view.pr_sheet_body).as_ptr())
        });
        unsafe {
            Rtext_editor_set_word_wrap(body, 1);
            Rtext_editor_set_placeholder(body, c"Description".as_ptr());
            Rwidget_set_accessible_name(body, c"Description".as_ptr());
            Rwidget_set_size(body, 0.0, 130.0);
        }
        on_editor_text(body, actions, |text| set_field("body", text));
        let ticket = add(
            content,
            input(
                "Ticket reference (optional)",
                view.pr_sheet_ticket.as_deref().unwrap_or_default(),
            ),
        );
        on_text(ticket, actions, |text| set_field("ticket", text));
        let extra = add(content, panel(R_WIDGET_VBOX, 8.0));
        let footer = add(root, panel(R_WIDGET_HBOX, 8.0));
        unsafe {
            Rdialog_open(window, root, None, std::ptr::null_mut());
            Rwidget_focus(title);
        }
        Self {
            root,
            title,
            body,
            ticket,
            scroll,
            extra,
            footer,
            last: PullRequestSheetView {
                // Never what the core sends, so the first draw happens.
                pr_sheet_progress: Some("\0".into()),
                ..Default::default()
            },
        }
    }

    fn draw(&mut self, view: &PullRequestSheetView, actions: &Actions) {
        // What the core wrote (a template, a generated draft) replaces the
        // text; what it only echoes back leaves the cursor alone.
        if input_text(self.title) != view.pr_sheet_title
            && self.last.pr_sheet_title != view.pr_sheet_title
        {
            set_input(self.title, &view.pr_sheet_title);
        }
        if !editor_text_matches(self.body, &view.pr_sheet_body)
            && self.last.pr_sheet_body != view.pr_sheet_body
        {
            unsafe { Rtext_editor_set_text(self.body, string(&view.pr_sheet_body).as_ptr()) };
        }
        let exists = view.pr_sheet_existing_url.is_some();
        visible(self.title, !exists);
        visible(self.body, !exists);
        visible(
            self.ticket,
            !exists && view.pr_sheet_linked_ticket.is_none() && view.pr_sheet_ticket.is_some(),
        );
        redraw(self.extra, self.scroll, || self.options(view, actions));
        unsafe { Rwidget_clear_children(self.footer) };
        wide(
            self.footer,
            view.pr_sheet_progress
                .as_deref()
                .unwrap_or(if view.pr_sheet_loading {
                    "Loading…"
                } else {
                    ""
                }),
            12.0,
            "muted",
        );
        let close = add(
            self.footer,
            button(
                "Close",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::ClosePullRequestSheet),
            ),
        );
        class(close, "btn-secondary");
        if !exists {
            let create = add(
                self.footer,
                button(
                    if view.pr_sheet_files.iter().any(|file| file.pr_file_selected) {
                        "Commit, push & create PR"
                    } else {
                        "Create pull request"
                    },
                    R_BUTTON_PRIMARY,
                    actions,
                    Action::core(Event::CreatePullRequest),
                ),
            );
            class(create, "btn-primary");
            name(create, "pull-request-create");
            enabled(create, view.pr_sheet_can_create);
        }
        self.last = view.clone();
    }

    fn options(&self, view: &PullRequestSheetView, actions: &Actions) {
        let repository = view.pr_sheet_repository.as_deref().unwrap_or_default();
        if let Some(branch) = &view.pr_sheet_branch {
            let into = if view.pr_sheet_base.is_empty() {
                String::new()
            } else {
                format!(" → {}", view.pr_sheet_base)
            };
            note(
                self.extra,
                format!("{repository}  {branch}{into}").trim(),
                "muted",
            );
        }
        if let Some(notice) = &view.pr_sheet_notice {
            note(self.extra, notice, "usage-warn-text");
        }
        if let Some(url) = &view.pr_sheet_existing_url {
            note(
                self.extra,
                "A pull request already exists for this branch.",
                "row-title",
            );
            chip(
                self.extra,
                "Open in browser",
                actions,
                Action::OpenUrl(url.clone()),
            );
            return;
        }
        if view.pr_sheet_ticket.is_some() || view.pr_sheet_linked_ticket.is_some() {
            let generate = chip(
                self.extra,
                if view.pr_sheet_generating {
                    "Generating…"
                } else {
                    "Generate with AI"
                },
                actions,
                Action::core(Event::GeneratePullRequestDraft),
            );
            unsafe { Rslot_set_halign(generate, R_HALIGN_LEFT) };
            enabled(generate, view.pr_sheet_can_generate);
        }
        let choice = |caption: &str, values: &[String], chosen: &str, field: &'static str| {
            let line = row(self.extra, 8.0);
            wide(line, caption, 12.5, "row-title");
            let combo = add(line, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
            unsafe {
                Rwidget_set_min_size(combo, 220.0, 0.0);
                Rwidget_set_accessible_name(combo, string(caption).as_ptr());
            }
            combo_items(
                combo,
                values,
                values.iter().position(|value| value == chosen),
            );
            let values = values.to_vec();
            on_combo(combo, actions, move |index| {
                usize::try_from(index)
                    .ok()
                    .and_then(|index| values.get(index))
                    .map_or(Action::Noop, |value| set_field(field, value.clone()))
            });
        };
        if !view.pr_sheet_bases.is_empty() {
            choice(
                "Base branch",
                &view.pr_sheet_bases,
                &view.pr_sheet_base,
                "base",
            );
        }
        if view.pr_sheet_templates.len() > 1 {
            choice(
                "PR template",
                &view.pr_sheet_templates,
                view.pr_sheet_template.as_deref().unwrap_or_default(),
                "template",
            );
        }
        if let Some(ticket) = &view.pr_sheet_linked_ticket {
            note(self.extra, &format!("Linked issue: {ticket}"), "row-title");
        }
        if view.pr_sheet_supports_draft {
            let draft = add(
                self.extra,
                checkbox(
                    "Create as draft pull request",
                    actions,
                    set_field("draft", (!view.pr_sheet_draft).to_string()),
                ),
            );
            name(draft, "pull-request-draft");
            unsafe { Rcheckbox_set_checked(draft, view.pr_sheet_draft.into()) };
        }
        if !view.pr_sheet_files.is_empty() {
            let chosen = view
                .pr_sheet_files
                .iter()
                .filter(|file| file.pr_file_selected)
                .count();
            heading(
                self.extra,
                &format!("Uncommitted files ({chosen}/{})", view.pr_sheet_files.len()),
            );
        }
        for file in &view.pr_sheet_files {
            let toggle = add(
                self.extra,
                checkbox(
                    &file.pr_file_path,
                    actions,
                    Action::core(Event::TogglePullRequestFile {
                        path: file.pr_file_path.clone(),
                    }),
                ),
            );
            name(toggle, &format!("pull-request-file:{}", file.pr_file_path));
            unsafe { Rcheckbox_set_checked(toggle, file.pr_file_selected.into()) };
        }
    }
}
