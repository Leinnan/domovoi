//! The Issues page: a project's issues, or one issue.

use std::collections::HashMap;

use domovoi_core::Event;
use domovoi_core::view::{IssueComposeView, IssueRowView, IssuesView, SidebarProjectView};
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
    new_issue: Rid,
    form: NewIssueForm,
    reply: Rid,
    comment: Rid,
    post: Rid,
    /// Whose comment the editor holds, and what was left under the others.
    commenting: String,
    comments: HashMap<String, String>,
}

/// The new issue's fields. They keep their text while the form is closed.
struct NewIssueForm {
    root: Rid,
    choices: Rid,
    title: Rid,
    body: Rid,
    error: Rid,
    create: Rid,
    template: String,
    open: bool,
}

impl NewIssueForm {
    fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "issue-form");
        heading(root, "New issue");
        let choices = wrap_row(root);
        let title = add(root, input("Title", ""));
        name(title, "issue-title");
        let body = add(root, unsafe { Rtext_editor_create(c"".as_ptr()) });
        name(body, "issue-body");
        unsafe {
            Rtext_editor_set_word_wrap(body, 1);
            Rtext_editor_set_placeholder(body, c"Description".as_ptr());
            Rwidget_set_accessible_name(body, c"Description".as_ptr());
            Rwidget_set_size(body, 0.0, 200.0);
        }
        let error = note(root, "", "error-text");
        let buttons = row(root, 8.0);
        fill(buttons, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        chip(buttons, "Cancel", actions, Action::CancelIssue);
        let create = add(
            buttons,
            button("Create", R_BUTTON_PRIMARY, actions, Action::CreateIssue),
        );
        name(create, "issue-create");
        visible(root, false);
        Self {
            root,
            choices,
            title,
            body,
            error,
            create,
            template: String::new(),
            open: false,
        }
    }

    fn clear(&mut self) {
        set_input(self.title, "");
        unsafe { Rtext_editor_set_text(self.body, c"".as_ptr()) };
        self.template.clear();
        self.open = false;
    }

    fn update(&self, view: &IssueComposeView, actions: &Actions) {
        unsafe { Rwidget_clear_children(self.choices) };
        if view.scopes.len() > 1 {
            let scopes = view
                .scopes
                .iter()
                .map(|scope| (scope.clone(), Action::IssueScope(scope.clone())))
                .collect();
            menu_chip(self.choices, &view.scope, actions, scopes);
        }
        if view.loading_templates {
            note(self.choices, "Loading templates…", "muted");
        } else if !view.templates.is_empty() {
            let chosen = view
                .templates
                .iter()
                .find(|template| template.key == self.template)
                .map_or("Template", |template| &template.name);
            let templates = view
                .templates
                .iter()
                .map(|template| {
                    let about = if template.about.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", template.about)
                    };
                    (
                        format!("{}{about}", template.name),
                        Action::IssueTemplate(template.key.clone()),
                    )
                })
                .collect();
            menu_chip(self.choices, chosen, actions, templates);
        }
        set_label(self.error, &view.error);
        visible(self.error, !view.error.is_empty());
        enabled(self.create, !view.sending);
    }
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
        let new_issue = name(
            chip(header, "New issue", actions, Action::NewIssue),
            "issue-new",
        );
        visible(new_issue, false);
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
        let form = NewIssueForm::new(root, actions);
        let reply = add(root, panel(R_WIDGET_VBOX, 6.0));
        let comment = add(reply, unsafe { Rtext_editor_create(c"".as_ptr()) });
        name(comment, "issue-comment");
        unsafe {
            Rtext_editor_set_word_wrap(comment, 1);
            Rtext_editor_set_placeholder(comment, c"Leave a comment".as_ptr());
            Rwidget_set_accessible_name(comment, c"Comment".as_ptr());
            Rwidget_set_size(comment, 0.0, 76.0);
        }
        let buttons = row(reply, 8.0);
        fill(buttons, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let post = add(
            buttons,
            button(
                "Comment",
                R_BUTTON_PRIMARY,
                actions,
                Action::PostIssueComment,
            ),
        );
        name(post, "issue-comment-post");
        visible(reply, false);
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
            new_issue,
            form,
            reply,
            comment,
            post,
            commenting: String::new(),
            comments: HashMap::new(),
        }
    }

    /// Opens or closes the new issue's form.
    pub fn compose(&mut self, open: bool, actions: &Actions) {
        self.form.open = open;
        self.draw(actions);
    }

    pub fn scope_picked(&mut self) {
        self.form.template.clear();
    }

    /// Starts the form's text from a template.
    pub fn use_template(&mut self, key: &str, actions: &Actions) {
        let Some(template) = self
            .last
            .as_ref()
            .and_then(|view| view.issue_compose.templates.iter().find(|t| t.key == key))
        else {
            return;
        };
        set_input(self.form.title, &template.title);
        unsafe { Rtext_editor_set_text(self.form.body, string(&template.body).as_ptr()) };
        self.form.template = key.to_owned();
        self.draw(actions);
    }

    /// What the form's Create button files.
    pub fn new_issue(&self) -> Option<Event> {
        let view = self.last.as_ref()?;
        Some(Event::CreateIssue {
            title: input_text(self.form.title),
            body: editor_text(self.form.body),
            scope: view.issue_compose.scope.clone(),
            template: self.form.template.clone(),
        })
    }

    /// What the Comment button posts.
    pub fn new_comment(&self) -> Option<Event> {
        let body = editor_text(self.comment);
        (!self.commenting.is_empty() && !body.trim().is_empty()).then(|| Event::CommentOnIssue {
            issue_id: self.commenting.clone(),
            body,
        })
    }

    /// Puts the open issue's own unsent comment in the editor.
    fn follow_comment(&mut self, view: &IssuesView) {
        let id = view
            .issue_selected
            .as_ref()
            .map(|issue| issue.issue_id.clone())
            .unwrap_or_default();
        if id == self.commenting {
            return;
        }
        let left = std::mem::take(&mut self.commenting);
        if !left.is_empty() {
            self.comments.insert(left, editor_text(self.comment));
        }
        let text = self.comments.get(&id).map_or("", String::as_str);
        unsafe { Rtext_editor_set_text(self.comment, string(text).as_ptr()) };
        self.commenting = id;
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
        if let Some(last) = &last {
            if last.issue_project != view.issue_project
                || last.issue_compose.filed != view.issue_compose.filed
            {
                self.form.clear();
            }
        }
        self.follow_comment(view);
        let write = &view.issue_write;
        if last
            .as_ref()
            .is_some_and(|last| last.issue_write.commented != write.commented)
        {
            self.comments.remove(&write.commented_issue);
            if write.commented_issue == self.commenting {
                unsafe { Rtext_editor_set_text(self.comment, c"".as_ptr()) };
            }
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
        let composing = self.form.open;
        visible(self.new_issue, !composing && view.issue_compose.available);
        visible(self.form.root, composing);
        self.form.update(&view.issue_compose, actions);
        visible(self.scroll, !composing);
        visible(
            self.reply,
            !composing && selected.is_some() && view.issue_write.can_comment,
        );
        enabled(self.post, !view.issue_write.sending);
        visible(self.back, !composing && selected.is_some());
        visible(self.filters, !composing && selected.is_none());
        visible(
            self.search,
            !composing && selected.is_none() && view.issue_project.is_some(),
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
    if !view.issue_write.states.is_empty() {
        let states = view
            .issue_write
            .states
            .iter()
            .map(|state| {
                (
                    state.label.clone(),
                    Action::core(Event::SetIssueState {
                        issue_id: issue.issue_id.clone(),
                        state: state.name.clone(),
                    }),
                )
            })
            .collect();
        let change = menu_chip(buttons, "Change state", actions, states);
        name(change, "issue-state");
        enabled(change, !view.issue_write.sending);
    }
    if !view.issue_write.error.is_empty() {
        note(page, &view.issue_write.error, "error-text");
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
