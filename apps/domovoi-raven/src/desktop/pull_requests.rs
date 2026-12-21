//! The Pull Requests page: the filtered list, or one pull request.

use std::collections::{HashMap, HashSet};

use domovoi_core::Event;
use domovoi_core::view::{PullRequestRowView, PullRequestsView, SidebarProjectView};
use raven::*;

use super::dialog::{Field, Prompt, given};
use super::pull_request::{Section, draw};
use super::ui::Action;
use super::widgets::*;
use super::work::{checks_badge, review_badge, state_badge};

/// What a comment or review is about: a verdict, `discussion`, or a thread.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Note {
    Discussion,
    Verdict(String),
    Reply(String),
}

impl Note {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Discussion => "Comment",
            Self::Reply(_) => "Reply to thread",
            Self::Verdict(verdict) => match verdict.as_str() {
                "approve" => "Approve",
                "request-changes" => "Request changes",
                _ => "Comment as review",
            },
        }
    }
}

#[derive(Clone)]
pub enum PullRequestOp {
    /// Back to the list.
    Close,
    Section(Section),
    ToggleFile(String),
    Write(Note),
}

pub struct PullRequestsPane {
    pub root: Rid,
    back: Rid,
    filters: Rid,
    search: Rid,
    status: Rid,
    scroll: Rid,
    list: Rid,
    detail_scroll: Rid,
    detail: Rid,
    last: Option<PullRequestsView>,
    projects: Vec<(String, String)>,
    /// The selected pull request takes the page.
    showing: bool,
    section: Section,
    open_files: HashSet<String>,
    /// Text that was sent, until the server took it: a refused comment is
    /// offered again instead of being lost.
    sent: HashMap<(String, Note), String>,
    last_sent: Option<(String, Note)>,
}

impl PullRequestsPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "pull-requests-pane");
        let header = row(root, 8.0);
        let back = chip(
            header,
            "All pull requests",
            actions,
            Action::PullRequest(PullRequestOp::Close),
        );
        name(back, "pull-request-back");
        visible(back, false);
        fill(header, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let integrations = add(
            header,
            menu_button("Integrations", actions, Action::IntegrationMenu),
        );
        class(integrations, "chip");
        unsafe { Rslot_set_valign(integrations, R_VALIGN_CENTER) };
        chip(
            header,
            "Refresh",
            actions,
            Action::core(Event::LoadPullRequests),
        );
        let search = add(root, input("Search pull requests…", ""));
        name(search, "pull-requests-search");
        on_commit_value(search, actions, Action::SearchPullRequests);
        let filters = wrap_row(root);
        let status = add(root, panel(R_WIDGET_VBOX, 4.0));
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let list = add(scroll, panel(R_WIDGET_VBOX, 6.0));
        let detail_scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let detail = add(detail_scroll, panel(R_WIDGET_VBOX, 10.0));
        visible(detail_scroll, false);
        visible(root, false);
        Self {
            root,
            back,
            filters,
            search,
            status,
            scroll,
            list,
            detail_scroll,
            detail,
            last: None,
            projects: Vec::new(),
            showing: false,
            section: Section::Overview,
            open_files: HashSet::new(),
            sent: HashMap::new(),
            last_sent: None,
        }
    }

    pub fn update(
        &mut self,
        view: &PullRequestsView,
        projects: &[SidebarProjectView],
        actions: &Actions,
    ) {
        let projects: Vec<_> = projects
            .iter()
            .map(|project| (project.id.clone(), project.title.clone()))
            .collect();
        if self.last.as_ref() == Some(view) && self.projects == projects {
            return;
        }
        self.projects = projects;
        let last = self.last.replace(view.clone());
        let selected = view.selected.as_ref();
        let was = last.as_ref().and_then(|last| last.selected.as_ref());
        if selected.map(|pr| &pr.key) != was.map(|pr| &pr.key) {
            self.showing = selected.is_some();
            self.section = Section::Overview;
            self.open_files.clear();
            unsafe { Rscroll_box_set_offset(self.detail_scroll, 0.0, 0.0) };
        }
        if let Some(pr) = selected {
            if pr.submission_result.as_deref() == Some("")
                && let Some(sent) = self.last_sent.take()
            {
                self.sent.remove(&sent);
            }
            // A new commit drops the files; the open list wants the new ones.
            if self.section == Section::Files
                && !pr.files_loaded
                && !pr.files_loading
                && was.is_some_and(|was| was.files_loaded)
            {
                actions
                    .borrow_mut()
                    .push(Action::core(Event::LoadPullRequestFiles {
                        key: pr.key.clone(),
                    }));
            }
        }
        if last.is_none_or(|last| last.query != view.query) && input_text(self.search) != view.query
        {
            set_input(self.search, &view.query);
        }
        self.draw(actions);
    }

    /// Shows the selected pull request again after a visit to the list.
    pub fn show_detail(&mut self, actions: &Actions) {
        self.showing = self
            .last
            .as_ref()
            .is_some_and(|view| view.selected.is_some());
        self.draw(actions);
    }

    pub fn op(&mut self, op: PullRequestOp, window: Rid, actions: &Actions) {
        match op {
            PullRequestOp::Close => self.showing = false,
            PullRequestOp::Section(section) => {
                self.section = section;
                let pr = self.last.as_ref().and_then(|view| view.selected.as_ref());
                if section == Section::Files
                    && let Some(pr) = pr.filter(|pr| !pr.files_loaded && !pr.files_loading)
                {
                    actions
                        .borrow_mut()
                        .push(Action::core(Event::LoadPullRequestFiles {
                            key: pr.key.clone(),
                        }));
                }
            }
            PullRequestOp::ToggleFile(path) => {
                if !self.open_files.remove(&path) {
                    self.open_files.insert(path);
                }
            }
            PullRequestOp::Write(note) => {
                self.write(note, window, actions);
                return;
            }
        }
        self.draw(actions);
    }

    fn write(&self, note: Note, window: Rid, actions: &Actions) {
        let Some(pr) = self.last.as_ref().and_then(|view| view.selected.as_ref()) else {
            return;
        };
        let key = pr.key.clone();
        let draft = self
            .sent
            .get(&(key.clone(), note.clone()))
            .map_or("", String::as_str);
        let (label, commit) = match &note {
            Note::Discussion => ("Comment", "Post comment"),
            Note::Reply(_) => ("Reply", "Reply"),
            Note::Verdict(_) => ("Review summary", "Submit review"),
        };
        Prompt::new(
            format!("{} · {} #{}", note.title(), pr.repository, pr.number),
            commit,
            vec![Field::lines(label, draft)],
            move |answers| {
                let key = key.clone();
                let body = answers.first()?.clone();
                let wordless = matches!(&note, Note::Verdict(verdict) if verdict == "approve");
                if !wordless {
                    given(&body)?;
                }
                Some(match &note {
                    Note::Discussion => Event::CommentOnPullRequest { key, body },
                    Note::Reply(thread_id) => Event::ReplyToPullRequestThread {
                        key,
                        thread_id: thread_id.clone(),
                        body,
                    },
                    Note::Verdict(verdict) => Event::ReviewPullRequest {
                        key,
                        verdict: verdict.clone(),
                        body,
                    },
                })
            },
        )
        .open(window, actions);
    }

    /// Keeps the text of a comment on its way to the server.
    pub fn sending(&mut self, event: &Event) {
        let (key, note, body) = match event {
            Event::CommentOnPullRequest { key, body } => (key, Note::Discussion, body),
            Event::ReplyToPullRequestThread {
                key,
                thread_id,
                body,
            } => (key, Note::Reply(thread_id.clone()), body),
            Event::ReviewPullRequest { key, verdict, body } => {
                (key, Note::Verdict(verdict.clone()), body)
            }
            _ => return,
        };
        let about = (key.clone(), note);
        self.sent.insert(about.clone(), body.clone());
        self.last_sent = Some(about);
    }

    fn draw(&mut self, actions: &Actions) {
        let Some(view) = &self.last else {
            return;
        };
        let selected = view.selected.as_ref().filter(|_| self.showing);
        let browsing = selected.is_none();
        visible(self.back, !browsing);
        for widget in [self.search, self.filters, self.status, self.scroll] {
            visible(widget, browsing);
        }
        visible(self.detail_scroll, !browsing);
        if let Some(pr) = selected {
            redraw(self.detail, self.detail_scroll, || {
                draw(
                    self.detail,
                    pr,
                    view.busy,
                    self.section,
                    &self.open_files,
                    actions,
                );
            });
            return;
        }
        unsafe { Rwidget_clear_children(self.filters) };
        self.draw_filters(view, actions);
        unsafe { Rwidget_clear_children(self.status) };
        self.draw_status(view, actions);
        redraw(self.list, self.scroll, || {
            for pr in &view.items {
                list_row(self.list, pr, actions);
            }
        });
    }

    fn draw_filters(&self, view: &PullRequestsView, actions: &Actions) {
        let menu = |title: &str, choices: &[(&str, &str)], change: &dyn Fn(&str) -> Event| {
            menu_chip(
                self.filters,
                title,
                actions,
                choices
                    .iter()
                    .map(|(value, label)| ((*label).to_owned(), Action::core(change(value))))
                    .collect(),
            );
        };
        let projects: Vec<(&str, &str)> = std::iter::once(("", "All projects"))
            .chain(
                self.projects
                    .iter()
                    .map(|(id, title)| (id.as_str(), title.as_str())),
            )
            .collect();
        let project = view.project_id.as_deref().unwrap_or_default();
        menu(chosen(&projects, project), &projects, &|value| {
            filter(view, |f| f.project = value.into())
        });
        let states = [
            ("open", "Open"),
            ("merged", "Merged"),
            ("closed", "Closed"),
            ("all", "All"),
        ];
        menu(chosen(&states, &view.state_filter), &states, &|value| {
            filter(view, |f| f.state = value.into())
        });
        let involvement = [
            ("", "Everyone"),
            ("reviewing", "Review requested"),
            ("authored", "My PRs"),
        ];
        menu(
            chosen(&involvement, &view.involvement),
            &involvement,
            &|value| filter(view, |f| f.involvement = value.into()),
        );
        let checks = [
            ("", "Any checks"),
            ("passing", "Checks passing"),
            ("failing", "Checks failing"),
            ("pending", "Checks pending"),
        ];
        menu(chosen(&checks, &view.checks_filter), &checks, &|value| {
            filter(view, |f| f.checks = value.into())
        });
        let reviews = [
            ("", "Any review"),
            ("approved", "Approved"),
            ("changes-requested", "Changes requested"),
            ("review-required", "Review required"),
        ];
        menu(chosen(&reviews, &view.review_filter), &reviews, &|value| {
            filter(view, |f| f.review = value.into())
        });
        let drafts = [
            ("", "Drafts & ready"),
            ("hide", "Hide drafts"),
            ("only", "Drafts only"),
        ];
        menu(chosen(&drafts, &view.draft_filter), &drafts, &|value| {
            filter(view, |f| f.draft = value.into())
        });
        if [
            &view.involvement,
            &view.checks_filter,
            &view.review_filter,
            &view.draft_filter,
            &view.query,
        ]
        .iter()
        .any(|value| !value.is_empty())
        {
            chip(
                self.filters,
                "Clear",
                actions,
                Action::core(filter(view, |f| {
                    *f = Filter {
                        project: std::mem::take(&mut f.project),
                        state: std::mem::take(&mut f.state),
                        ..Default::default()
                    };
                })),
            );
        }
    }

    fn draw_status(&self, view: &PullRequestsView, actions: &Actions) {
        if !view.viewers.is_empty() {
            let viewers: Vec<_> = view.viewers.iter().map(|name| format!("@{name}")).collect();
            note(
                self.status,
                &format!("Signed in as {}", viewers.join(", ")),
                "muted",
            );
        }
        if view.loading {
            note(self.status, "Loading pull requests…", "muted");
        }
        if let Some(error) = &view.error {
            let line = row(self.status, 8.0);
            wide(line, error, 12.5, "error-text");
            chip(
                line,
                "Retry",
                actions,
                Action::core(Event::LoadPullRequests),
            );
        }
        if let Some(notice) = &view.notice {
            note(self.status, notice, "muted");
        }
        for error in &view.project_errors {
            note(self.status, error, "usage-warn-text");
        }
        if view.truncated {
            note(
                self.status,
                "Only part of the list is shown. Narrow your search or choose a project.",
                "muted",
            );
        }
        if let Some(found) = &view.integration {
            let project = self
                .projects
                .iter()
                .find(|(id, _)| *id == found.project_id)
                .map_or("This project", |(_, title)| title);
            let about: Vec<&str> = [
                match found.provider.as_str() {
                    "github" => "GitHub",
                    "gitlab" => "GitLab",
                    other => other,
                },
                &found.host,
                &found.repository,
                &found.account,
                &found.message,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
            let text = if found.status == "checking" {
                format!("{project}: checking the server…")
            } else {
                format!("{project}: {}", about.join(" · "))
            };
            let line = note(self.status, &text, "muted");
            name(line, "pull-request-integration");
        }
        if view.items.is_empty()
            && !view.loading
            && view.error.is_none()
            && view.notice.is_none()
            && view.project_errors.is_empty()
        {
            note(
                self.status,
                "No pull requests match the current filters.",
                "muted",
            );
        }
    }

    /// The projects whose repository connection can be checked, and what the
    /// last check found.
    pub fn integration_menu(&self) -> Vec<(String, Action)> {
        self.projects
            .iter()
            .map(|(id, title)| {
                (
                    format!("Check {title}"),
                    Action::core(Event::CheckProjectIntegration {
                        project_id: id.clone(),
                    }),
                )
            })
            .collect()
    }

    /// The search field's text, with the filters as they are.
    pub fn search(&self, query: String) -> Option<Event> {
        self.last
            .as_ref()
            .map(|view| filter(view, |f| f.query = query))
    }
}

fn chosen<'a>(choices: &[(&str, &'a str)], value: &str) -> &'a str {
    choices
        .iter()
        .find(|(choice, _)| *choice == value)
        .or(choices.first())
        .map_or("", |(_, label)| label)
}

#[derive(Default)]
struct Filter {
    project: String,
    state: String,
    query: String,
    involvement: String,
    checks: String,
    review: String,
    draft: String,
}

/// The filters shown now, with a change.
fn filter(view: &PullRequestsView, change: impl FnOnce(&mut Filter)) -> Event {
    let mut filter = Filter {
        project: view.project_id.clone().unwrap_or_default(),
        state: view.state_filter.clone(),
        query: view.query.clone(),
        involvement: view.involvement.clone(),
        checks: view.checks_filter.clone(),
        review: view.review_filter.clone(),
        draft: view.draft_filter.clone(),
    };
    change(&mut filter);
    Event::FilterPullRequests {
        project_id: filter.project,
        state: filter.state,
        query: filter.query,
        involvement: filter.involvement,
        checks: filter.checks,
        review: filter.review,
        draft: filter.draft,
    }
}

fn list_row(list: Rid, pr: &PullRequestRowView, actions: &Actions) {
    let column = card_column(list, 4.0);
    let top = row(column, 8.0);
    state_badge(top, &pr.state, pr.draft, pr.number);
    let title = title_button(
        top,
        &pr.title,
        actions,
        Action::core(Event::SelectPullRequest {
            key: pr.key.clone(),
        }),
    );
    name(title, &format!("pull-request:{}", pr.key));
    word(top, &format!("+{}", pr.additions), 11.5, "diff-add");
    word(top, &format!("−{}", pr.deletions), 11.5, "diff-del");
    let bottom = row(column, 8.0);
    let mut about = vec![pr.repository.clone()];
    if !pr.author.is_empty() {
        about.push(format!("@{}", pr.author));
    }
    if !pr.age.is_empty() {
        about.push(pr.age.clone());
    }
    if !pr.head.is_empty() {
        about.push(format!("{} → {}", pr.head, pr.base));
    }
    wide(bottom, &about.join(" · "), 11.5, "muted");
    checks_badge(bottom, &pr.checks);
    review_badge(bottom, &pr.review_status, pr.review_requested);
}
