//! The Issues page: a project's issues, or one issue.

use domovoi_core::Event;
use domovoi_core::view::{IssueRowView, IssuesView, SidebarProjectView};
use raven::*;

use super::pull_request::comment;
use super::ui::Action;
use super::widgets::*;
use super::work::state_title;

pub struct IssuesPane {
    pub root: Rid,
    back: Rid,
    filters: Rid,
    search: Rid,
    scroll: Rid,
    list: Rid,
    last: Option<IssuesView>,
    projects: Vec<(String, String)>,
    /// The selected issue takes the page.
    showing: bool,
}

impl IssuesPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "issues-pane");
        let header = row(root, 8.0);
        let back = name(
            chip(header, "All issues", actions, Action::IssueList),
            "issue-back",
        );
        visible(back, false);
        fill(header, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let integrations = add(
            header,
            menu_button("Integrations", actions, Action::IntegrationMenu),
        );
        class(integrations, "chip");
        unsafe { Rslot_set_valign(integrations, R_VALIGN_CENTER) };
        name(
            chip(header, "Refresh", actions, Action::RefreshIssues),
            "issues-refresh",
        );
        let search = add(root, input("Search issues, #123, or a URL", ""));
        name(search, "issues-search");
        on_commit_value(search, actions, |query| {
            Action::core(Event::SearchIssues { query })
        });
        let filters = wrap_row(root);
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let list = add(scroll, panel(R_WIDGET_VBOX, 6.0));
        visible(root, false);
        Self {
            root,
            back,
            filters,
            search,
            scroll,
            list,
            last: None,
            projects: Vec::new(),
            showing: false,
        }
    }

    pub fn update(
        &mut self,
        view: &IssuesView,
        projects: &[SidebarProjectView],
        actions: &Actions,
    ) {
        let projects: Vec<_> = projects
            .iter()
            .filter(|project| !project.is_scratch)
            .map(|project| (project.id.clone(), project.title.clone()))
            .collect();
        if self.last.as_ref() == Some(view) && self.projects == projects {
            return;
        }
        self.projects = projects;
        let last = self.last.replace(view.clone());
        let id = |view: &IssuesView| {
            view.issue_selected
                .as_ref()
                .map(|issue| issue.issue_id.clone())
        };
        if last.as_ref().and_then(id) != id(view) {
            self.showing = view.issue_selected.is_some();
            unsafe { Rscroll_box_set_offset(self.scroll, 0.0, 0.0) };
        }
        if last.is_none_or(|last| last.issue_query != view.issue_query)
            && input_text(self.search) != view.issue_query
        {
            set_input(self.search, &view.issue_query);
        }
        self.draw(actions);
    }

    /// Shows the list again, or the selected issue after a visit to the list.
    pub fn show(&mut self, detail: bool, actions: &Actions) {
        self.showing = detail
            && self
                .last
                .as_ref()
                .is_some_and(|view| view.issue_selected.is_some());
        unsafe { Rscroll_box_set_offset(self.scroll, 0.0, 0.0) };
        self.draw(actions);
    }

    fn draw(&self, actions: &Actions) {
        let Some(view) = &self.last else {
            return;
        };
        let selected = view.issue_selected.as_ref().filter(|_| self.showing);
        visible(self.back, selected.is_some());
        visible(self.filters, selected.is_none());
        visible(
            self.search,
            selected.is_none() && view.issue_project.is_some(),
        );
        unsafe { Rwidget_clear_children(self.filters) };
        self.draw_filters(view, actions);
        redraw(self.list, self.scroll, || match selected {
            Some(issue) => detail(self.list, view, issue, actions),
            None => self.draw_list(view, actions),
        });
    }

    fn draw_filters(&self, view: &IssuesView, actions: &Actions) {
        let project = self
            .projects
            .iter()
            .find(|(id, _)| Some(id) == view.issue_project.as_ref())
            .map_or("Choose a project", |(_, title)| title);
        let choices = self
            .projects
            .iter()
            .map(|(id, title)| {
                (
                    title.clone(),
                    Action::core(Event::LoadIssues {
                        project_id: id.clone(),
                    }),
                )
            })
            .collect();
        menu_chip(self.filters, project, actions, choices);
        if view.issue_project.is_none() {
            return;
        }
        for (filter, title) in [("open", "Open"), ("closed", "Closed"), ("all", "All")] {
            let pick = add(
                self.filters,
                button(
                    title,
                    if view.issue_filter == filter {
                        R_BUTTON_PRIMARY
                    } else {
                        R_BUTTON_FLAT
                    },
                    actions,
                    Action::core(Event::SetIssueFilter {
                        filter: filter.into(),
                    }),
                ),
            );
            name(pick, &format!("issues-filter:{filter}"));
        }
    }

    fn draw_list(&self, view: &IssuesView, actions: &Actions) {
        let status = if view.issues_loading {
            "Loading issues…"
        } else if let Some(notice) = &view.issues_notice {
            notice
        } else if view.issue_project.is_none() {
            "Choose a project to browse its issues."
        } else if view.issue_rows.is_empty() {
            "No issues found."
        } else {
            ""
        };
        if !status.is_empty() {
            note(self.list, status, "muted");
        }
        for issue in &view.issue_rows {
            let column = card_column(self.list, SPACE_XS);
            let line = row(column, 8.0);
            let open = title_button(
                line,
                &issue.issue_label,
                actions,
                Action::OpenIssue(issue.issue_id.clone()),
            );
            name(open, &format!("issue:{}", issue.issue_id));
            thread_button(line, issue, actions);
            note(column, &about(issue), "meta");
        }
        if view.more_issues {
            let more = chip(
                row(self.list, 0.0),
                "Load more",
                actions,
                Action::core(Event::LoadMoreIssues),
            );
            enabled(more, !view.issues_loading);
        }
    }
}

/// `GitHub · Open · ada`.
fn about(issue: &IssueRowView) -> String {
    [
        issue.issue_source.as_str(),
        state_title(&issue.issue_state),
        &issue.issue_assignees,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn site(url: &str) -> &'static str {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split('/')
        .next()
        .unwrap_or_default();
    if host == "github.com" {
        "Open on GitHub"
    } else if host.contains("gitlab") {
        "Open on GitLab"
    } else if host == "linear.app" {
        "Open in Linear"
    } else {
        "Open in browser"
    }
}

/// Opens the thread that works on the issue, or starts one.
fn thread_button(line: Rid, issue: &IssueRowView, actions: &Actions) {
    let widget = if let Some(thread_id) = &issue.linked_thread_id {
        let widget = chip(
            line,
            "Open thread",
            actions,
            Action::core(Event::SelectThread {
                thread_id: thread_id.clone(),
            }),
        );
        if let Some(title) = &issue.linked_thread_title {
            unsafe { Rwidget_set_tooltip(widget, string(title).as_ptr()) };
        }
        widget
    } else {
        chip(
            line,
            "Start thread",
            actions,
            Action::core(Event::StartIssueThread {
                issue_id: issue.issue_id.clone(),
            }),
        )
    };
    name(widget, &format!("issue-thread:{}", issue.issue_id));
}

fn detail(page: Rid, view: &IssuesView, issue: &IssueRowView, actions: &Actions) {
    add(page, label(&issue.issue_label, 17.0, true));
    note(page, &about(issue), "muted");
    let buttons = wrap_row(page);
    thread_button(buttons, issue, actions);
    if !issue.issue_url.is_empty() {
        chip(
            buttons,
            site(&issue.issue_url),
            actions,
            Action::OpenUrl(issue.issue_url.clone()),
        );
    }
    if view.issue_detail_loading {
        note(page, "Loading issue…", "muted");
    }
    if let Some(error) = &view.issue_detail_error {
        let line = row(page, 8.0);
        wide(line, error, 12.5, "error-text");
        chip(
            line,
            "Retry",
            actions,
            Action::core(Event::SelectIssue {
                issue_id: issue.issue_id.clone(),
            }),
        );
    }
    let Some(detail) = &view.issue_detail else {
        return;
    };
    if detail.description.is_empty() {
        note(page, "No description", "muted");
    } else {
        markdown(page, &detail.description, actions);
    }
    if !detail.related.is_empty() {
        heading(page, "Related pull requests");
    }
    for pr in &detail.related {
        let open = match &pr.key {
            Some(key) => Action::core(Event::InspectPullRequest { key: key.clone() }),
            None => Action::OpenUrl(pr.url.clone()),
        };
        title_button(
            row(page, 8.0),
            &format!("{} · {}", pr.title, state_title(&pr.state)),
            actions,
            open,
        );
    }
    heading(page, "Conversation");
    if detail.older_comments {
        let older = chip(
            row(page, 0.0),
            "Load older comments",
            actions,
            Action::core(Event::LoadOlderIssueComments),
        );
        enabled(older, !detail.loading_comments);
    }
    if let Some(error) = &detail.comments_error {
        note(page, error, "error-text");
    }
    if detail.comments.is_empty() {
        note(page, "No comments", "muted");
    }
    for entry in &detail.comments {
        comment(page, entry, actions);
    }
}
