//! The Pull Requests workstation: filterable list on the left, full tabbed
//! detail on the right (Overview, Conversation, Checks, Files, Guide, AI Review),
//! plus a compact `inspector` view for the thread's right-hand side panel.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use domovoi_core::Event;
use domovoi_core::view::{
    PrReviewView, PullRequestDetailView, PullRequestGuideView, PullRequestReviewThreadView, PullRequestRowView, PullRequestsView, SidebarView, WorkCommentView,
};
use domovoi_desktop_host::palette;
use windows_reactor::{
    Border, Button, ButtonStyle, Callback, CheckBox, ComboBox, FontWeight, Grid, GridLength, HorizontalAlignment, InfoBar, InfoBarSeverity, Orientation,
    ProgressRing, ScrollBarVisibility, ScrollViewer, StackPanel, TextBlock, TextBox, TextTrimming, TextWrapping, Thickness,
    VerticalAlignment, View,
};

use crate::core_link::CoreLink;
use crate::views::markdown;
use crate::views::transcript::Draw;
use crate::{theme, widgets};

const STATES: [(&str, &str); 4] = [("open", "Open"), ("merged", "Merged"), ("closed", "Closed"), ("all", "All")];
const INVOLVEMENTS: [(&str, &str); 3] = [("", "Everyone"), ("reviewing", "Review Requested"), ("authored", "My PRs")];
const CHECK_FILTERS: [(&str, &str); 4] = [("", "Any checks"), ("passing", "Passing"), ("failing", "Failing"), ("pending", "Pending")];
const REVIEW_FILTERS: [(&str, &str); 4] = [
    ("", "Any review"),
    ("approved", "Approved"),
    ("changes-requested", "Changes requested"),
    ("review-required", "Review required"),
];
const DRAFT_FILTERS: [(&str, &str); 3] = [("", "Drafts & ready"), ("hide", "Ready only"), ("only", "Drafts only")];
const TABS: [(&str, &str); 6] = [
    ("overview", "Overview"),
    ("conversation", "Conversation"),
    ("checks", "Checks"),
    ("files", "Files"),
    ("guide", "Guide"),
    ("ai", "AI Review"),
];

#[derive(Default, Clone)]
struct PrDraft {
    merge_method: String,
    verdict: String,
    review: String,
    comment: String,
    replies: HashMap<String, String>,
}

/// What is typed and chosen on the Pull Requests page / inspector, keyed per PR.
#[derive(Default)]
pub struct State {
    drafts: HashMap<String, PrDraft>,
    tab: String,
    search: String,
    expanded_files: HashSet<String>,
    /// Pending destructive/merge confirmation: `(key, action, merge_method)`.
    confirm: Option<(String, String, String)>,
    integrations_open: bool,
    integration_project: String,
    link_ref: String,
}

#[derive(Clone, Debug)]
pub enum Act {
    Tab(&'static str),
    Search(Rc<str>),
    ApplyFilters {
        project_id: String,
        state: String,
        query: String,
        involvement: String,
        checks: String,
        review: String,
        draft: String,
    },
    ToggleIntegrations,
    CheckIntegration(String),
    Method(String, String),
    Verdict(String, String),
    Review(String, Rc<str>),
    Comment(String, Rc<str>),
    ReplyDraft(String, String, Rc<str>),
    SendReply(String, String),
    AskConfirm(String, String, String),
    CancelConfirm,
    ConfirmAction,
    SubmitReview(String),
    SubmitComment(String),
    ToggleFile(String),
    LinkRef(Rc<str>),
    SubmitLink,
    Open(String),
}

impl State {
    fn draft(&self, key: &str) -> PrDraft {
        self.drafts.get(key).cloned().unwrap_or_default()
    }

    fn tab(&self) -> &str {
        if self.tab.is_empty() { "overview" } else { &self.tab }
    }

    fn method_for(&self, key: &str, allowed: &[String]) -> String {
        let current = self.drafts.get(key).map(|d| d.merge_method.as_str()).unwrap_or("");
        if !current.is_empty() && (allowed.is_empty() || allowed.iter().any(|m| m == current)) {
            return current.to_owned();
        }
        if allowed.iter().any(|m| m == "squash") {
            "squash".into()
        } else {
            allowed.first().cloned().unwrap_or_else(|| "squash".into())
        }
    }

    fn verdict_for(&self, key: &str, allowed: &[String]) -> String {
        let current = self.drafts.get(key).map(|d| d.verdict.as_str()).unwrap_or("");
        if !current.is_empty() && (allowed.is_empty() || allowed.iter().any(|v| v == current)) {
            return current.to_owned();
        }
        allowed.first().cloned().unwrap_or_else(|| "comment".into())
    }

    pub fn apply(&mut self, act: Act) -> (Option<Event>, Option<String>) {
        match act {
            Act::Tab(tab) => self.tab = tab.to_owned(),
            Act::Search(text) => self.search = text.to_string(),
            Act::ApplyFilters { project_id, state, query, involvement, checks, review, draft } => {
                self.search = query.clone();
                return (
                    Some(Event::FilterPullRequests { project_id, state, query, involvement, checks, review, draft }),
                    None,
                );
            }
            Act::ToggleIntegrations => self.integrations_open = !self.integrations_open,
            Act::CheckIntegration(project_id) => {
                self.integration_project = project_id.clone();
                if !project_id.is_empty() {
                    return (Some(Event::CheckProjectIntegration { project_id }), None);
                }
            }
            Act::Method(key, method) => self.drafts.entry(key).or_default().merge_method = method,
            Act::Verdict(key, verdict) => self.drafts.entry(key).or_default().verdict = verdict,
            Act::Review(key, text) => self.drafts.entry(key).or_default().review = text.to_string(),
            Act::Comment(key, text) => self.drafts.entry(key).or_default().comment = text.to_string(),
            Act::ReplyDraft(key, thread_id, text) => {
                self.drafts.entry(key).or_default().replies.insert(thread_id, text.to_string());
            }
            Act::SendReply(key, thread_id) => {
                let body = self
                    .drafts
                    .get_mut(&key)
                    .and_then(|d| d.replies.remove(&thread_id))
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if !body.is_empty() {
                    return (Some(Event::ReplyToPullRequestThread { key, thread_id, body }), None);
                }
            }
            Act::AskConfirm(key, action, merge_method) => self.confirm = Some((key, action, merge_method)),
            Act::CancelConfirm => self.confirm = None,
            Act::ConfirmAction => {
                if let Some((key, action, merge_method)) = self.confirm.take() {
                    return (Some(Event::PullRequestAction { key, action, merge_method }), None);
                }
            }
            Act::SubmitReview(key) => {
                let draft = self.drafts.entry(key.clone()).or_default();
                let verdict = if draft.verdict.is_empty() { "comment".into() } else { draft.verdict.clone() };
                let body = std::mem::take(&mut draft.review).trim().to_owned();
                if verdict == "approve" || !body.is_empty() {
                    return (Some(Event::ReviewPullRequest { key, verdict, body }), None);
                }
            }
            Act::SubmitComment(key) => {
                let body = std::mem::take(&mut self.drafts.entry(key.clone()).or_default().comment).trim().to_owned();
                return ((!body.is_empty()).then_some(Event::CommentOnPullRequest { key, body }), None);
            }
            Act::ToggleFile(path) => {
                if !self.expanded_files.remove(&path) {
                    self.expanded_files.insert(path);
                }
            }
            Act::LinkRef(text) => self.link_ref = text.to_string(),
            Act::SubmitLink => {
                let reference = std::mem::take(&mut self.link_ref).trim().to_owned();
                if !reference.is_empty() {
                    return (Some(Event::LinkPullRequest { reference }), None);
                }
            }
            Act::Open(url) => return (None, Some(url)),
        }
        (None, None)
    }
}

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

fn pill(text: &str, colour: &str, dark: bool) -> View {
    let rgb = palette::project_rgb(colour, dark);
    Border::new()
        .padding(Thickness::new(7.0, 2.0, 7.0, 2.0))
        .corner_radius(10.0)
        .background(theme::tint(rgb, dark))
        .vertical_alignment(VerticalAlignment::Center)
        .content(TextBlock::new().text(text).font_size(theme::CAPTION - 0.5).font_weight(FontWeight::SEMI_BOLD).foreground(theme::rgb(rgb)))
        .into()
}

fn tell(core: &CoreLink, label: &str, event: Event) -> Button {
    let core = core.clone();
    Button::new().content(TextBlock::new().text(label).font_size(theme::CAPTION + 1.0)).on_click(move || core.send(event.clone()))
}

fn does(on_act: &Callback<Act>, label: &str, act: Act) -> Button {
    let on_act = on_act.clone();
    Button::new().content(TextBlock::new().text(label).font_size(theme::CAPTION + 1.0)).on_click(move || on_act.call(act.clone()))
}

fn state_pill(state: &str, draft: bool, dark: bool) -> View {
    let (label, colour) = if draft || state == "draft" {
        ("Draft", "gray")
    } else {
        match state {
            "merged" => ("Merged", "violet"),
            "closed" => ("Closed", "red"),
            _ => ("Open", "green"),
        }
    };
    pill(label, colour, dark)
}

fn checks_pill(status: &str, dark: bool) -> Option<View> {
    let (label, colour) = match status {
        "passing" | "success" => ("Passing", "green"),
        "failing" | "failure" => ("Failing", "red"),
        "pending" => ("Pending", "amber"),
        "action-required" => ("Action needed", "amber"),
        _ => return None,
    };
    Some(pill(label, colour, dark))
}

fn review_pill(decision: &str, requested: bool, dark: bool) -> Option<View> {
    if requested {
        return Some(pill("Review requested", "blue", dark));
    }
    let (label, colour) = match decision {
        "approved" => ("Approved", "green"),
        "changes-requested" => ("Changes requested", "red"),
        "review-required" => ("Review needed", "amber"),
        _ => return None,
    };
    Some(pill(label, colour, dark))
}

fn method_label(method: &str) -> &'static str {
    match method {
        "squash" => "Squash and merge",
        "rebase" => "Rebase and merge",
        _ => "Merge commit",
    }
}

fn verdict_label(verdict: &str) -> &'static str {
    match verdict {
        "approve" => "Approve",
        "request-changes" => "Request changes",
        _ => "Comment",
    }
}

fn provider_open_label(provider: &str) -> &'static str {
    match provider {
        "github" => "Open on GitHub",
        "gitlab" => "Open on GitLab",
        _ => "Open in Browser",
    }
}

/// Compact inspector for the thread's right-hand SidePanel `"pr"` tab.
pub fn inspector(core: &CoreLink, requests: &PullRequestsView, can_create_pr: bool, state: &State, draw: &Draw<'_>, on_act: &Callback<Act>) -> View {
    if let Some(selected) = &requests.selected {
        return detail(core, selected, requests.busy, state, draw, on_act, true);
    }
    let on_link_change = on_act.clone();
    let mut children: Vec<View> = vec![
        widgets::line_icon("git-pull-request", 28.0, draw.dark).opacity(0.55).horizontal_alignment(HorizontalAlignment::Center).into(),
        TextBlock::new().text("No pull request linked").font_weight(FontWeight::SEMI_BOLD).horizontal_alignment(HorizontalAlignment::Center).into(),
        caption("Create a PR from this thread or link an existing one to inspect checks, review threads, diffs, and AI reviews beside the chat.")
            .text_wrapping(TextWrapping::WrapWholeWords)
            .horizontal_alignment(HorizontalAlignment::Center)
            .into(),
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(6.0)
            .children((
                TextBox::new()
                    .placeholder_text("Link PR URL or #123")
                    .text(&state.link_ref)
                    .on_text_changed(move |t| on_link_change.call(Act::LinkRef(t))),
                does(on_act, "Link", Act::SubmitLink).grid_column(1).is_enabled(!state.link_ref.trim().is_empty()),
            ))
            .into(),
    ];
    let mut btns: Vec<View> = Vec::new();
    if can_create_pr {
        btns.push(tell(core, "Create Pull Request…", Event::PreparePullRequest).style(ButtonStyle::Accent).into());
    }
    btns.push(tell(core, "Browse Pull Requests", Event::ShowRoute { route: "pull-requests".into() }).into());
    children.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).horizontal_alignment(HorizontalAlignment::Center).children(btns).into());
    StackPanel::new()
        .orientation(Orientation::Vertical)
        .spacing(10.0)
        .margin(Thickness::uniform(20.0))
        .vertical_alignment(VerticalAlignment::Center)
        .children(children)
        .into()
}

pub fn page(core: &CoreLink, requests: &PullRequestsView, sidebar: &SidebarView, state: &State, draw: &Draw<'_>, on_act: &Callback<Act>) -> View {
    let top = Grid::new()
        .columns([GridLength::Auto, GridLength::Auto, GridLength::STAR, GridLength::Auto, GridLength::Auto])
        .column_spacing(8.0)
        .margin(Thickness::new(16.0, 12.0, 12.0, 8.0))
        .children((
            tell(core, "← Threads", Event::ShowRoute { route: "thread".into() }).style(ButtonStyle::Subtle).vertical_alignment(VerticalAlignment::Center),
            widgets::line_icon("git-pull-request", 18.0, draw.dark).grid_column(1).vertical_alignment(VerticalAlignment::Center),
            TextBlock::new().grid_column(2).text("Pull Requests").font_size(theme::TITLE).font_weight(FontWeight::SEMI_BOLD).vertical_alignment(VerticalAlignment::Center),
            does(on_act, if state.integrations_open { "Hide Integrations" } else { "Integrations" }, Act::ToggleIntegrations)
                .grid_column(3)
                .style(ButtonStyle::Subtle)
                .vertical_alignment(VerticalAlignment::Center),
            tell(core, if requests.loading { "Loading…" } else { "Refresh" }, Event::LoadPullRequests)
                .grid_column(4)
                .is_enabled(!requests.loading)
                .vertical_alignment(VerticalAlignment::Center),
        ));

    // Filter controls pinned above the list.
    let mut projects: Vec<(String, String)> = vec![(String::new(), "All Projects".into())];
    projects.extend(sidebar.projects.iter().map(|p| (p.id.clone(), p.title.clone())));
    let cur_proj = requests.project_id.clone().unwrap_or_default();
    let proj_idx = projects.iter().position(|(id, _)| *id == cur_proj).or(Some(0));
    let state_idx = STATES.iter().position(|(v, _)| *v == requests.state_filter).or(Some(0));
    let inv_idx = INVOLVEMENTS.iter().position(|(v, _)| *v == requests.involvement).or(Some(0));
    let chk_idx = CHECK_FILTERS.iter().position(|(v, _)| *v == requests.checks_filter).or(Some(0));
    let rev_idx = REVIEW_FILTERS.iter().position(|(v, _)| *v == requests.review_filter).or(Some(0));
    let drf_idx = DRAFT_FILTERS.iter().position(|(v, _)| *v == requests.draft_filter).or(Some(0));

    let make_filter = |project_id: String, st: String, query: String, involvement: String, checks: String, review: String, draft: String| Act::ApplyFilters {
        project_id,
        state: st,
        query,
        involvement,
        checks,
        review,
        draft,
    };

    let (p_act, p_projects, p_req) = (on_act.clone(), projects.clone(), requests.clone());
    let proj_picker = ComboBox::new()
        .automation_name("Project filter")
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .items_source(projects.iter().map(|(_, title)| title.clone()))
        .selected_index(proj_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((id, _)) = idx.filter(|i| Some(*i) != proj_idx).and_then(|i| p_projects.get(i)) {
                p_act.call(make_filter(id.clone(), p_req.state_filter.clone(), p_req.query.clone(), p_req.involvement.clone(), p_req.checks_filter.clone(), p_req.review_filter.clone(), p_req.draft_filter.clone()));
            }
        });

    let (s_act, s_req) = (on_act.clone(), requests.clone());
    let state_picker = ComboBox::new()
        .automation_name("State filter")
        .items_source(STATES.iter().map(|(_, l)| (*l).to_owned()))
        .selected_index(state_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((val, _)) = idx.filter(|i| Some(*i) != state_idx).and_then(|i| STATES.get(i)) {
                s_act.call(make_filter(s_req.project_id.clone().unwrap_or_default(), (*val).into(), s_req.query.clone(), s_req.involvement.clone(), s_req.checks_filter.clone(), s_req.review_filter.clone(), s_req.draft_filter.clone()));
            }
        });

    let (i_act, i_req) = (on_act.clone(), requests.clone());
    let inv_picker = ComboBox::new()
        .automation_name("Involvement filter")
        .items_source(INVOLVEMENTS.iter().map(|(_, l)| (*l).to_owned()))
        .selected_index(inv_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((val, _)) = idx.filter(|i| Some(*i) != inv_idx).and_then(|i| INVOLVEMENTS.get(i)) {
                i_act.call(make_filter(i_req.project_id.clone().unwrap_or_default(), i_req.state_filter.clone(), i_req.query.clone(), (*val).into(), i_req.checks_filter.clone(), i_req.review_filter.clone(), i_req.draft_filter.clone()));
            }
        });

    let (c_act, c_req) = (on_act.clone(), requests.clone());
    let checks_picker = ComboBox::new()
        .automation_name("Checks filter")
        .items_source(CHECK_FILTERS.iter().map(|(_, l)| (*l).to_owned()))
        .selected_index(chk_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((val, _)) = idx.filter(|i| Some(*i) != chk_idx).and_then(|i| CHECK_FILTERS.get(i)) {
                c_act.call(make_filter(c_req.project_id.clone().unwrap_or_default(), c_req.state_filter.clone(), c_req.query.clone(), c_req.involvement.clone(), (*val).into(), c_req.review_filter.clone(), c_req.draft_filter.clone()));
            }
        });

    let (r_act, r_req) = (on_act.clone(), requests.clone());
    let review_picker = ComboBox::new()
        .automation_name("Review filter")
        .items_source(REVIEW_FILTERS.iter().map(|(_, l)| (*l).to_owned()))
        .selected_index(rev_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((val, _)) = idx.filter(|i| Some(*i) != rev_idx).and_then(|i| REVIEW_FILTERS.get(i)) {
                r_act.call(make_filter(r_req.project_id.clone().unwrap_or_default(), r_req.state_filter.clone(), r_req.query.clone(), r_req.involvement.clone(), r_req.checks_filter.clone(), (*val).into(), r_req.draft_filter.clone()));
            }
        });

    let (d_act, d_req) = (on_act.clone(), requests.clone());
    let draft_picker = ComboBox::new()
        .automation_name("Draft filter")
        .items_source(DRAFT_FILTERS.iter().map(|(_, l)| (*l).to_owned()))
        .selected_index(drf_idx)
        .on_selection_changed(move |idx: Option<usize>| {
            if let Some((val, _)) = idx.filter(|i| Some(*i) != drf_idx).and_then(|i| DRAFT_FILTERS.get(i)) {
                d_act.call(make_filter(d_req.project_id.clone().unwrap_or_default(), d_req.state_filter.clone(), d_req.query.clone(), d_req.involvement.clone(), d_req.checks_filter.clone(), d_req.review_filter.clone(), (*val).into()));
            }
        });

    let q_act = on_act.clone();
    let search_bar = Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(4.0)
        .children((
            TextBox::new()
                .automation_name("Search pull requests")
                .placeholder_text("Search pull requests…")
                .text(&state.search)
                .on_text_changed(move |text| q_act.call(Act::Search(text))),
            does(
                on_act,
                "Search",
                make_filter(
                    cur_proj.clone(),
                    requests.state_filter.clone(),
                    state.search.clone(),
                    requests.involvement.clone(),
                    requests.checks_filter.clone(),
                    requests.review_filter.clone(),
                    requests.draft_filter.clone(),
                ),
            )
            .grid_column(1),
        ));

    let mut filter_rows: Vec<View> = vec![
        proj_picker.into(),
        search_bar.into(),
        StackPanel::new().orientation(Orientation::Horizontal).spacing(4.0).children(vec![state_picker.into(), inv_picker.into()]).into(),
        StackPanel::new().orientation(Orientation::Horizontal).spacing(4.0).children(vec![checks_picker.into(), review_picker.into(), draft_picker.into()]).into(),
    ];

    if state.integrations_open {
        let mut integ_lines: Vec<View> = vec![TextBlock::new().text("Repository Integrations").font_weight(FontWeight::SEMI_BOLD).into()];
        for viewer in &requests.viewers {
            integ_lines.push(caption(viewer).into());
        }
        let iproj = if state.integration_project.is_empty() { cur_proj.clone() } else { state.integration_project.clone() };
        let i_idx = projects.iter().position(|(id, _)| *id == iproj).or(Some(0));
        let (ia, ip) = (on_act.clone(), projects.clone());
        integ_lines.push(
            ComboBox::new()
                .automation_name("Integration project")
                .items_source(projects.iter().map(|(_, title)| title.clone()))
                .selected_index(i_idx)
                .on_selection_changed(move |idx: Option<usize>| {
                    if let Some((id, _)) = idx.and_then(|i| ip.get(i)) {
                        ia.call(Act::CheckIntegration(id.clone()));
                    }
                })
                .into(),
        );
        if let Some(status) = &requests.integration {
            let line = [&status.provider, &status.host, &status.repository, &status.account]
                .into_iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            if !line.is_empty() {
                integ_lines.push(caption(&line).text_wrapping(TextWrapping::WrapWholeWords).into());
            }
            if !status.message.is_empty() {
                integ_lines.push(caption(&status.message).text_wrapping(TextWrapping::WrapWholeWords).into());
            }
        }
        filter_rows.push(card(integ_lines));
    }

    let filters = StackPanel::new()
        .orientation(Orientation::Vertical)
        .spacing(6.0)
        .margin(Thickness::new(10.0, 4.0, 10.0, 8.0))
        .children(filter_rows);

    let mut list: Vec<View> = Vec::new();
    if let Some(notice) = &requests.notice {
        list.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Informational).message(notice).into());
    }
    if let Some(error) = &requests.error {
        list.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(error).into());
    }
    for err in &requests.project_errors {
        list.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Warning).message(err).into());
    }
    if requests.truncated {
        list.push(caption("Only part of the list is shown. Narrow your filters or pick a project.").margin(Thickness::uniform(6.0)).into());
    }
    if requests.items.is_empty() {
        list.push(caption(if requests.loading { "Loading pull requests…" } else { "No pull requests match this view." }).margin(Thickness::uniform(8.0)).into());
    }
    let chosen = requests.selected.as_ref().map(|d| d.key.as_str());
    list.extend(requests.items.iter().map(|request| row(core, request, chosen == Some(request.key.as_str()), draw.dark)));

    let left_pane = Grid::new().rows([GridLength::Auto, GridLength::STAR]).children((
        filters,
        ScrollViewer::new()
            .grid_row(1)
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(StackPanel::new().orientation(Orientation::Vertical).spacing(2.0).margin(Thickness::new(8.0, 0.0, 10.0, 8.0)).children(list)),
    ));

    let detail: View = match &requests.selected {
        Some(selected) => self::detail(core, selected, requests.busy, state, draw, on_act, false),
        None => StackPanel::new()
            .orientation(Orientation::Vertical)
            .spacing(8.0)
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Center)
            .children(vec![
                widgets::line_icon("git-pull-request", 30.0, draw.dark).opacity(0.5).horizontal_alignment(HorizontalAlignment::Center).into(),
                TextBlock::new().text("Select a pull request").font_weight(FontWeight::SEMI_BOLD).horizontal_alignment(HorizontalAlignment::Center).into(),
                caption("Inspect checks, diffs, review threads, guides, and AI reviews here.").into(),
            ])
            .into(),
    };

    Grid::new()
        .rows([GridLength::Auto, GridLength::STAR])
        .columns([GridLength::Pixel(360.0), GridLength::STAR])
        .children((
            Border::new().grid_column_span(2).content(top),
            Border::new().grid_row(1).content(left_pane),
            Border::new().grid_row(1).grid_column(1).border_brush(theme::stroke()).border_thickness(Thickness::new(1.0, 0.0, 0.0, 0.0)).content(detail),
        ))
        .into()
}

fn row(core: &CoreLink, request: &PullRequestRowView, chosen: bool, dark: bool) -> View {
    let (added, removed) = (palette::project_rgb("green", dark), palette::project_rgb("red", dark));
    let about = [request.repository.as_str(), request.author.as_str(), request.age.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut lines: Vec<View> = vec![
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new().text(format!("#{} {}", request.number, request.title)).font_weight(FontWeight::SEMI_BOLD).text_trimming(TextTrimming::CharacterEllipsis),
                Border::new().grid_column(1).content(state_pill(&request.state, request.draft, dark)),
            ))
            .into(),
        caption(&about).text_trimming(TextTrimming::CharacterEllipsis).into(),
    ];
    let mut meta: Vec<View> = Vec::new();
    if !request.head.is_empty() {
        meta.push(caption(&format!("{} → {}", request.head, request.base)).font_family(theme::MONO).text_trimming(TextTrimming::CharacterEllipsis).into());
    }
    if request.additions > 0 || request.deletions > 0 {
        meta.push(TextBlock::new().text(format!("+{}", request.additions)).font_family(theme::MONO).font_size(theme::CAPTION).foreground(theme::rgb(added)).into());
        meta.push(TextBlock::new().text(format!("−{}", request.deletions)).font_family(theme::MONO).font_size(theme::CAPTION).foreground(theme::rgb(removed)).into());
    }
    if !meta.is_empty() {
        lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(meta).into());
    }
    let mut badges: Vec<View> = Vec::new();
    if let Some(p) = checks_pill(&request.checks, dark) {
        badges.push(p);
    }
    if let Some(p) = review_pill(&request.review_status, request.review_requested, dark) {
        badges.push(p);
    }
    if !badges.is_empty() {
        lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(4.0).children(badges).into());
    }
    let (core, key) = (core.clone(), request.key.clone());
    let button = Button::new()
        .style(ButtonStyle::Subtle)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .horizontal_content_alignment(HorizontalAlignment::Stretch)
        .automation_name(format!("Pull request {} {}", request.number, request.title))
        .content(StackPanel::new().orientation(Orientation::Vertical).spacing(2.0).children(lines))
        .on_click(move || core.send(Event::SelectPullRequest { key: key.clone() }));
    if chosen { Border::new().corner_radius(4.0).background(theme::selected()).content(button).into() } else { button.into() }
}

fn detail(core: &CoreLink, request: &PullRequestDetailView, busy: bool, state: &State, draw: &Draw<'_>, on_act: &Callback<Act>, compact: bool) -> View {
    let (added, removed) = (palette::project_rgb("green", draw.dark), palette::project_rgb("red", draw.dark));
    let key = &request.key;
    let draft = state.draft(key);
    let mono = |text: String| TextBlock::new().text(text).font_family(theme::MONO).font_size(theme::CAPTION).vertical_alignment(VerticalAlignment::Center);
    let open = request.state == "open";
    let blocked = matches!(request.merge_status.as_str(), "conflicting" | "blocked" | "dirty");

    let mut facts: Vec<View> = vec![
        state_pill(&request.state, request.draft, draw.dark),
        mono(format!("{} → {}", request.head, request.base)).opacity(0.75).into(),
        mono(format!("+{}", request.additions)).foreground(theme::rgb(added)).into(),
        mono(format!("−{}", request.deletions)).foreground(theme::rgb(removed)).into(),
        caption(&format!("{} file{}", request.changed_files, if request.changed_files == 1 { "" } else { "s" })).vertical_alignment(VerticalAlignment::Center).into(),
    ];
    if !request.author.is_empty() {
        facts.push(caption(&format!("@{}", request.author)).vertical_alignment(VerticalAlignment::Center).into());
    }
    if let Some(p) = review_pill(&request.review_status, false, draw.dark) {
        facts.push(p);
    }
    if request.auto_merge_enabled {
        facts.push(pill("Auto-merge", "green", draw.dark));
    }

    let mut top_buttons: Vec<View> = Vec::new();
    if compact {
        top_buttons.push(tell(core, "Expand", Event::ShowRoute { route: "pull-requests".into() }).style(ButtonStyle::Subtle).into());
    }
    if let Some(first) = request.linked_threads.first() {
        top_buttons.push(tell(core, "Open Thread", Event::SelectThread { thread_id: first.id.clone() }).style(ButtonStyle::Accent).into());
    } else {
        top_buttons.push(tell(core, "Start Thread", Event::StartPullRequestThread { key: key.clone() }).style(ButtonStyle::Accent).is_enabled(!busy).into());
    }
    if !request.url.is_empty() {
        top_buttons.push(does(on_act, provider_open_label(&request.provider), Act::Open(request.url.clone())).into());
    }

    let mut header_lines: Vec<View> = vec![
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(10.0)
            .children((
                StackPanel::new().orientation(Orientation::Vertical).spacing(4.0).children(vec![
                    caption(&format!("{} #{}", request.repository, request.number)).into(),
                    TextBlock::new()
                        .text(&request.title)
                        .font_size(if compact { theme::TITLE - 4.0 } else { theme::TITLE - 2.0 })
                        .font_weight(FontWeight::SEMI_BOLD)
                        .text_wrapping(TextWrapping::WrapWholeWords)
                        .into(),
                ]),
                StackPanel::new().grid_column(1).orientation(Orientation::Horizontal).spacing(4.0).vertical_alignment(VerticalAlignment::Top).children(top_buttons),
            ))
            .into(),
        StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(facts).into(),
    ];

    if !request.reviewers.is_empty() || !request.labels.is_empty() {
        let mut meta_parts: Vec<String> = Vec::new();
        if !request.reviewers.is_empty() {
            meta_parts.push(format!("Reviewers: {}", request.reviewers.iter().map(|r| format!("@{r}")).collect::<Vec<_>>().join(", ")));
        }
        if !request.labels.is_empty() {
            meta_parts.push(format!("Labels: {}", request.labels.join(", ")));
        }
        header_lines.push(caption(&meta_parts.join(" · ")).text_wrapping(TextWrapping::WrapWholeWords).into());
    }

    let mut lines: Vec<View> = vec![card(header_lines)];

    if blocked {
        lines.push(
            InfoBar::new()
                .is_open(true)
                .is_closable(false)
                .severity(InfoBarSeverity::Error)
                .message(if request.merge_status == "blocked" {
                    "A repository rule is blocking the merge."
                } else {
                    "Resolve merge conflicts before merging."
                })
                .into(),
        );
    }
    if request.behind_by > 0 && !request.update_methods.is_empty() {
        let method = request.update_methods.first().cloned().unwrap_or_else(|| "merge".into());
        lines.push(card(vec![
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    caption(&format!("Branch is {} commit{} behind {}.", request.behind_by, if request.behind_by == 1 { "" } else { "s" }, request.base)).vertical_alignment(VerticalAlignment::Center),
                    tell(core, "Update Branch", Event::PullRequestAction { key: key.clone(), action: "update-branch".into(), merge_method: method })
                        .grid_column(1)
                        .is_enabled(!busy),
                ))
                .into(),
        ]));
    }
    if let Some(result) = &request.submission_result && !result.is_empty() {
        lines.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(result).into());
    }
    if let Some(error) = &request.error {
        lines.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(error).into());
    }
    if request.loading {
        lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(vec![
            ProgressRing::new().is_active(true).width(16.0).height(16.0).into(),
            caption("Loading pull request details…").vertical_alignment(VerticalAlignment::Center).into(),
        ]).into());
    }

    // Confirmation bar for Merge / Close.
    if let Some((ckey, caction, cmethod)) = &state.confirm && ckey == key {
        let msg = if caction == "close" {
            format!("Close {} #{} without merging?", request.repository, request.number)
        } else {
            format!("{} for {} #{} into {}?", method_label(cmethod), request.repository, request.number, request.base)
        };
        lines.push(card(vec![
            TextBlock::new().text(msg).font_weight(FontWeight::SEMI_BOLD).text_wrapping(TextWrapping::WrapWholeWords).into(),
            StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(vec![
                does(on_act, if caction == "close" { "Confirm Close" } else { "Confirm Merge" }, Act::ConfirmAction).style(ButtonStyle::Accent).into(),
                does(on_act, "Cancel", Act::CancelConfirm).into(),
            ]).into(),
        ]));
    }

    // Capability-gated actions bar.
    let action_btn = |label: &str, action: &str| {
        tell(core, label, Event::PullRequestAction { key: key.clone(), action: action.into(), merge_method: String::new() }).is_enabled(!busy)
    };
    let mut actions: Vec<View> = Vec::new();
    if open && !request.draft && !blocked && request.allowed_actions.iter().any(|a| a == "merge") && !request.merge_methods.is_empty() {
        let chosen_method = state.method_for(key, &request.merge_methods);
        let chosen_idx = request.merge_methods.iter().position(|m| *m == chosen_method);
        let (on_m, k_m, methods) = (on_act.clone(), key.clone(), request.merge_methods.clone());
        actions.push(
            ComboBox::new()
                .automation_name("Merge method")
                .items_source(request.merge_methods.iter().map(|m| method_label(m).to_owned()))
                .selected_index(chosen_idx)
                .on_selection_changed(move |idx: Option<usize>| {
                    if let Some(m) = idx.filter(|i| Some(*i) != chosen_idx).and_then(|i| methods.get(i)) {
                        on_m.call(Act::Method(k_m.clone(), m.clone()));
                    }
                })
                .into(),
        );
        actions.push(does(on_act, "Merge…", Act::AskConfirm(key.clone(), "merge".into(), chosen_method.clone())).style(ButtonStyle::Accent).is_enabled(!busy).into());
        if request.allowed_actions.iter().any(|a| a == "enable-auto-merge") && !request.auto_merge_enabled {
            actions.push(tell(core, "Auto-Merge", Event::PullRequestAction { key: key.clone(), action: "enable-auto-merge".into(), merge_method: chosen_method }).is_enabled(!busy).into());
        }
    }
    if request.auto_merge_enabled && request.allowed_actions.iter().any(|a| a == "disable-auto-merge") {
        actions.push(action_btn("Disable Auto-Merge", "disable-auto-merge").into());
    }
    if open && request.draft && request.allowed_actions.iter().any(|a| a == "ready") {
        actions.push(action_btn("Ready for Review", "ready").into());
    }
    if open && !request.draft && request.allowed_actions.iter().any(|a| a == "draft") {
        actions.push(action_btn("Convert to Draft", "draft").into());
    }
    if open && request.allowed_actions.iter().any(|a| a == "close") {
        actions.push(does(on_act, "Close…", Act::AskConfirm(key.clone(), "close".into(), String::new())).is_enabled(!busy).into());
    }
    if request.state == "closed" && request.allowed_actions.iter().any(|a| a == "reopen") {
        actions.push(action_btn("Reopen", "reopen").into());
    }
    if request.allowed_actions.iter().any(|a| a == "approve-workflows") {
        actions.push(action_btn("Approve Workflows", "approve-workflows").into());
    }
    if request.allowed_actions.iter().any(|a| a == "delete-branch") {
        actions.push(action_btn("Delete Branch", "delete-branch").into());
    }
    if !actions.is_empty() {
        lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(actions).into());
    }

    // 6-tab bar with live counts.
    let active_tab = state.tab();
    let conv_count = request.conversation.len() + request.review_threads.len();
    let pass_checks = request.checks.iter().filter(|c| c.status == "success").count();
    let guide_stops = request.review_guide.as_ref().map_or(0, |g| g.stops.len());
    let ai_findings = request.ai_review.as_ref().map_or(0, |r| r.findings.len());
    let tab_buttons: Vec<View> = TABS
        .iter()
        .map(|(id, name)| {
            let label = match *id {
                "conversation" if conv_count > 0 => format!("{name} ({conv_count})"),
                "checks" if !request.checks.is_empty() => format!("{name} ({pass_checks}/{})", request.checks.len()),
                "files" if request.changed_files > 0 => format!("{name} ({})", request.changed_files),
                "guide" if guide_stops > 0 => format!("{name} ({guide_stops})"),
                "ai" if ai_findings > 0 => format!("{name} ({ai_findings})"),
                _ => (*name).to_owned(),
            };
            let selected = active_tab == *id;
            let (on_t, core_c, key_c, load_files) = (on_act.clone(), core.clone(), key.clone(), *id == "files" && !request.files_loaded && !request.files_loading);
            Button::new()
                .style(if selected { ButtonStyle::Accent } else { ButtonStyle::Subtle })
                .content(TextBlock::new().text(label).font_size(theme::CAPTION))
                .on_click(move || {
                    on_t.call(Act::Tab(id));
                    if load_files {
                        core_c.send(Event::LoadPullRequestFiles { key: key_c.clone() });
                    }
                })
                .into()
        })
        .collect();
    lines.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(4.0).children(tab_buttons).into());

    // Tab content.
    match active_tab {
        "conversation" => lines.extend(conversation_tab(core, request, busy, &draft, state, draw, on_act)),
        "checks" => lines.push(checks_tab(request, draw.dark, on_act)),
        "files" => lines.extend(files_tab(core, request, state, draw.dark, on_act)),
        "guide" => lines.push(guide_tab(core, request, busy, draw.dark)),
        "ai" => lines.push(ai_review_card(core, request, busy, draw.dark)),
        _ => {
            if !request.breakdown_summary.is_empty() {
                lines.push(card(vec![caption(&request.breakdown_summary).font_family(theme::MONO).into()]));
            }
            if request.body.is_empty() {
                lines.push(card(vec![caption("No description provided.").into()]));
            } else {
                lines.push(card(markdown::blocks(&request.body, draw)));
            }
            if !request.linked_threads.is_empty() {
                let mut t_rows: Vec<View> = vec![TextBlock::new().text("Linked Threads").font_weight(FontWeight::SEMI_BOLD).into()];
                for t in &request.linked_threads {
                    let label = if t.settled { format!("{} (Settled)", t.title) } else { t.title.clone() };
                    t_rows.push(tell(core, &label, Event::SelectThread { thread_id: t.id.clone() }).style(ButtonStyle::Subtle).horizontal_alignment(HorizontalAlignment::Left).into());
                }
                lines.push(card(t_rows));
            }
        }
    }

    ScrollViewer::new()
        .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
        .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
        .content(StackPanel::new().orientation(Orientation::Vertical).spacing(10.0).margin(Thickness::new(12.0, 6.0, 16.0, 16.0)).children(lines))
        .into()
}

fn comment_view(comment: &WorkCommentView, draw: &Draw<'_>, on_act: &Callback<Act>) -> View {
    let mut header: Vec<View> = vec![
        TextBlock::new().text(if comment.author.is_empty() { "Unknown" } else { &comment.author }).font_weight(FontWeight::SEMI_BOLD).font_size(theme::CAPTION + 1.0).into(),
        caption(&comment.time).vertical_alignment(VerticalAlignment::Center).into(),
    ];
    if !comment.url.is_empty() {
        header.push(does(on_act, "Open", Act::Open(comment.url.clone())).style(ButtonStyle::Subtle).into());
    }
    let mut body: Vec<View> = vec![StackPanel::new().orientation(Orientation::Horizontal).spacing(8.0).children(header).into()];
    body.extend(markdown::blocks(&comment.body, draw));
    Border::new()
        .padding(Thickness::uniform(8.0))
        .corner_radius(4.0)
        .border_brush(theme::stroke())
        .border_thickness(Thickness::uniform(1.0))
        .content(StackPanel::new().orientation(Orientation::Vertical).spacing(4.0).children(body))
        .into()
}

fn review_thread_card(core: &CoreLink, pr_key: &str, thread: &PullRequestReviewThreadView, can_comment: bool, busy: bool, reply_draft: &str, draw: &Draw<'_>, on_act: &Callback<Act>) -> View {
    let loc = if thread.path.is_empty() {
        "Overview thread".to_owned()
    } else if thread.line > 0 {
        format!("{}:{} ({})", thread.path, thread.line, thread.side)
    } else {
        thread.path.clone()
    };
    let mut head: Vec<View> = vec![TextBlock::new().text(loc).font_family(theme::MONO).font_size(theme::CAPTION).vertical_alignment(VerticalAlignment::Center).into()];
    if thread.outdated {
        head.push(pill("Outdated", "gray", draw.dark));
    }
    if thread.resolved {
        head.push(pill("Resolved", "green", draw.dark));
    }
    if thread.can_resolve && !thread.id.is_empty() {
        head.push(
            tell(
                core,
                if thread.resolved { "Reopen" } else { "Resolve" },
                Event::SetPullRequestThreadResolved { key: pr_key.to_owned(), thread_id: thread.id.clone(), resolved: !thread.resolved },
            )
            .is_enabled(!busy)
            .into(),
        );
    }
    let mut rows: Vec<View> = vec![StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(head).into()];
    for c in &thread.comments {
        rows.push(comment_view(c, draw, on_act));
    }
    if can_comment && !thread.id.is_empty() {
        let (on_r, k, tid) = (on_act.clone(), pr_key.to_owned(), thread.id.clone());
        rows.push(
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(6.0)
                .children((
                    TextBox::new()
                        .placeholder_text("Reply to thread…")
                        .text(reply_draft)
                        .on_text_changed(move |t| on_r.call(Act::ReplyDraft(k.clone(), tid.clone(), t))),
                    does(on_act, "Reply", Act::SendReply(pr_key.to_owned(), thread.id.clone()))
                        .grid_column(1)
                        .is_enabled(!busy && !reply_draft.trim().is_empty()),
                ))
                .into(),
        );
    }
    card(rows)
}

fn conversation_tab(core: &CoreLink, request: &PullRequestDetailView, busy: bool, draft: &PrDraft, state: &State, draw: &Draw<'_>, on_act: &Callback<Act>) -> Vec<View> {
    let mut out = Vec::new();
    if request.conversation_loading {
        out.push(caption("Loading conversation…").into());
        return out;
    }
    if let Some(error) = &request.conversation_error {
        out.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(error).into());
        return out;
    }
    if request.conversation_truncated {
        out.push(caption("Some older comments are available on the provider.").into());
    }
    for thread in &request.review_threads {
        let rd = draft.replies.get(&thread.id).map(String::as_str).unwrap_or("");
        out.push(review_thread_card(core, &request.key, thread, request.can_comment, busy, rd, draw, on_act));
    }
    if !request.conversation.is_empty() {
        let mut items: Vec<View> = vec![TextBlock::new().text("Discussion").font_weight(FontWeight::SEMI_BOLD).into()];
        items.extend(request.conversation.iter().map(|c| comment_view(c, draw, on_act)));
        out.push(card(items));
    } else if request.review_threads.is_empty() {
        out.push(card(vec![caption("No comments yet.").into()]));
    }
    if request.state == "open" && !request.review_verdicts.is_empty() {
        let verdict = state.verdict_for(&request.key, &request.review_verdicts);
        let chosen = request.review_verdicts.iter().position(|v| *v == verdict);
        let (on_v, on_r, kv, kr, verdicts) = (on_act.clone(), on_act.clone(), request.key.clone(), request.key.clone(), request.review_verdicts.clone());
        let can_send = !busy && (verdict == "approve" || !draft.review.trim().is_empty());
        out.push(card(vec![
            TextBlock::new().text("Submit Review").font_weight(FontWeight::SEMI_BOLD).into(),
            ComboBox::new()
                .automation_name("Verdict")
                .horizontal_alignment(HorizontalAlignment::Left)
                .min_width(200.0)
                .items_source(request.review_verdicts.iter().map(|v| verdict_label(v).to_owned()))
                .selected_index(chosen)
                .on_selection_changed(move |idx: Option<usize>| {
                    if let Some(v) = idx.filter(|i| Some(*i) != chosen).and_then(|i| verdicts.get(i)) {
                        on_v.call(Act::Verdict(kv.clone(), v.clone()));
                    }
                })
                .into(),
            TextBox::new()
                .automation_name("Review summary")
                .placeholder_text("Write your review summary…")
                .accepts_return(true)
                .text_wrapping(TextWrapping::Wrap)
                .min_height(70.0)
                .text(&draft.review)
                .on_text_changed(move |text| on_r.call(Act::Review(kr.clone(), text)))
                .into(),
            does(on_act, "Submit Review", Act::SubmitReview(request.key.clone())).style(ButtonStyle::Accent).horizontal_alignment(HorizontalAlignment::Left).is_enabled(can_send).into(),
        ]));
    }
    if request.can_comment {
        let (on_c, kc) = (on_act.clone(), request.key.clone());
        out.push(card(vec![
            TextBlock::new().text("Comment").font_weight(FontWeight::SEMI_BOLD).into(),
            TextBox::new()
                .automation_name("Comment on the pull request")
                .placeholder_text("Leave a comment…")
                .accepts_return(true)
                .text_wrapping(TextWrapping::Wrap)
                .min_height(56.0)
                .text(&draft.comment)
                .on_text_changed(move |text| on_c.call(Act::Comment(kc.clone(), text)))
                .into(),
            does(on_act, "Post Comment", Act::SubmitComment(request.key.clone()))
                .horizontal_alignment(HorizontalAlignment::Left)
                .is_enabled(!busy && !draft.comment.trim().is_empty())
                .into(),
        ]));
    }
    out
}

fn checks_tab(request: &PullRequestDetailView, dark: bool, on_act: &Callback<Act>) -> View {
    if request.checks.is_empty() {
        return card(vec![caption("No checks reported.").into()]);
    }
    let mut checks: Vec<View> = vec![TextBlock::new().text("Checks").font_weight(FontWeight::SEMI_BOLD).into()];
    for check in &request.checks {
        let colour = match check.status.as_str() {
            "success" | "pass" | "completed" => "green",
            "failure" | "failed" | "error" => "red",
            _ => "amber",
        };
        let ink = theme::rgb(palette::project_rgb(colour, dark));
        let mut title_stack: Vec<View> = vec![
            TextBlock::new().text(&check.name).font_size(theme::CAPTION + 1.0).text_trimming(TextTrimming::CharacterEllipsis).into(),
        ];
        if !check.description.is_empty() {
            title_stack.push(caption(&check.description).text_trimming(TextTrimming::CharacterEllipsis).into());
        }
        let mut cells: Vec<View> = vec![
            Border::new().width(8.0).height(8.0).corner_radius(4.0).background(ink.clone()).vertical_alignment(VerticalAlignment::Center).into(),
            StackPanel::new().grid_column(1).orientation(Orientation::Vertical).children(title_stack).into(),
        ];
        if check.required {
            cells.push(Border::new().grid_column(2).content(pill("Required", "gray", dark)).into());
        }
        cells.push(TextBlock::new().grid_column(3).text(&check.status).font_size(theme::CAPTION).foreground(ink).vertical_alignment(VerticalAlignment::Center).into());
        if !check.url.is_empty() {
            cells.push(does(on_act, "Open", Act::Open(check.url.clone())).grid_column(4).style(ButtonStyle::Subtle).into());
        }
        checks.push(
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto, GridLength::Auto, GridLength::Auto])
                .column_spacing(8.0)
                .children(cells)
                .into(),
        );
    }
    card(checks)
}

fn files_tab(core: &CoreLink, request: &PullRequestDetailView, state: &State, dark: bool, on_act: &Callback<Act>) -> Vec<View> {
    let mut out = Vec::new();
    if request.files_loading {
        out.push(caption("Loading changed files…").into());
        return out;
    }
    if let Some(error) = &request.files_error {
        out.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(error).into());
        out.push(tell(core, "Retry", Event::LoadPullRequestFiles { key: request.key.clone() }).horizontal_alignment(HorizontalAlignment::Left).into());
        return out;
    }
    if request.files_truncated {
        out.push(caption("More changed files are available on the provider.").into());
    }
    if request.files_loaded && request.files.is_empty() {
        out.push(card(vec![caption("No changed files.").into()]));
        return out;
    }
    let (added, removed) = (palette::project_rgb("green", dark), palette::project_rgb("red", dark));
    for file in &request.files {
        let open = state.expanded_files.contains(&file.path);
        let (on_t, path) = (on_act.clone(), file.path.clone());
        let (core_v, key_v, path_v, next_viewed) = (core.clone(), request.key.clone(), file.path.clone(), !file.viewed);
        let header = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                Button::new()
                    .style(ButtonStyle::Subtle)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .horizontal_content_alignment(HorizontalAlignment::Stretch)
                    .content(
                        Grid::new()
                            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto, GridLength::Auto])
                            .column_spacing(8.0)
                            .children((
                                theme::glyph(if open { "\u{E70D}" } else { "\u{E76C}" }, 9.0).opacity(0.6),
                                TextBlock::new().grid_column(1).text(&file.path).font_family(theme::MONO).font_size(theme::CAPTION).text_trimming(TextTrimming::CharacterEllipsis),
                                TextBlock::new().grid_column(2).text(format!("+{}", file.additions)).font_family(theme::MONO).font_size(theme::CAPTION).foreground(theme::rgb(added)),
                                TextBlock::new().grid_column(3).text(format!("−{}", file.deletions)).font_family(theme::MONO).font_size(theme::CAPTION).foreground(theme::rgb(removed)),
                            )),
                    )
                    .on_click(move || on_t.call(Act::ToggleFile(path.clone()))),
                CheckBox::new()
                    .grid_column(1)
                    .automation_name(format!("Viewed {}", file.path))
                    .is_checked(file.viewed)
                    .content(caption("Viewed"))
                    .on_click(move || core_v.send(Event::SetPullRequestFileViewed { key: key_v.clone(), path: path_v.clone(), viewed: next_viewed })),
            ));
        let mut rows: Vec<View> = vec![header.into()];
        if open {
            if file.hunks.is_empty() {
                rows.push(caption("No text diff available.").into());
            } else {
                rows.push(crate::views::panel::diff::lines(core, file, dark));
            }
        }
        out.push(card(rows));
    }
    out
}

fn guide_tab(core: &CoreLink, request: &PullRequestDetailView, busy: bool, dark: bool) -> View {
    let guide = request.review_guide.as_ref();
    let running = guide.is_some_and(|g| g.status == "running");
    let trailing: View = if running {
        ProgressRing::new().grid_column(1).is_active(true).width(16.0).height(16.0).into()
    } else {
        tell(
            core,
            if guide.is_some_and(|g| !g.stops.is_empty()) { "Regenerate Guide" } else { "Generate Guide" },
            Event::GeneratePullRequestGuide { key: request.key.clone() },
        )
        .grid_column(1)
        .style(ButtonStyle::Accent)
        .is_enabled(!busy)
        .into()
    };
    let mut rows: Vec<View> = vec![
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new().text("Review Guide").font_weight(FontWeight::SEMI_BOLD).vertical_alignment(VerticalAlignment::Center),
                trailing,
            ))
            .into(),
    ];
    if let Some(g) = guide {
        rows.extend(guide_rows(g, dark));
    } else {
        rows.push(caption("Generates a guided stop-by-stop tour of the pull request.").text_wrapping(TextWrapping::WrapWholeWords).into());
    }
    card(rows)
}

fn guide_rows(g: &PullRequestGuideView, dark: bool) -> Vec<View> {
    let mut rows = Vec::new();
    if g.is_stale {
        rows.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Warning).message("PR head changed since this guide was generated.").into());
    }
    if let Some(err) = &g.error && !err.is_empty() {
        rows.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(err).into());
    }
    for (idx, stop) in g.stops.iter().enumerate() {
        let mut s_rows: Vec<View> = vec![
            StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children({
                let mut h: Vec<View> = vec![
                    pill(&format!("{}", idx + 1), "blue", dark),
                    TextBlock::new().text(&stop.title).font_weight(FontWeight::SEMI_BOLD).vertical_alignment(VerticalAlignment::Center).into(),
                ];
                if !stop.attention_kind.is_empty() {
                    h.push(pill(&stop.attention_kind, "amber", dark));
                }
                h
            }).into(),
        ];
        if !stop.summary.is_empty() {
            s_rows.push(TextBlock::new().text(&stop.summary).text_wrapping(TextWrapping::WrapWholeWords).into());
        }
        if !stop.attention_note.is_empty() {
            s_rows.push(caption(&stop.attention_note).text_wrapping(TextWrapping::WrapWholeWords).into());
        }
        for file in &stop.files {
            s_rows.push(caption(file).font_family(theme::MONO).into());
        }
        for q in &stop.questions {
            s_rows.push(caption(&format!("? {q}")).text_wrapping(TextWrapping::WrapWholeWords).into());
        }
        rows.push(
            Border::new()
                .padding(Thickness::uniform(8.0))
                .corner_radius(4.0)
                .border_brush(theme::stroke())
                .border_thickness(Thickness::uniform(1.0))
                .content(StackPanel::new().orientation(Orientation::Vertical).spacing(4.0).children(s_rows))
                .into(),
        );
    }
    rows
}

fn ai_review_card(core: &CoreLink, request: &PullRequestDetailView, pr_busy: bool, dark: bool) -> View {
    let busy = pr_busy || request.ai_review.as_ref().is_some_and(|r| r.busy);
    let mut header_actions: Vec<View> = Vec::new();
    if let Some(rev) = &request.ai_review && rev.busy && !rev.run_id.is_empty() {
        header_actions.push(ProgressRing::new().is_active(true).width(16.0).height(16.0).into());
        header_actions.push(tell(core, "Cancel", Event::CancelPrReview { run_id: rev.run_id.clone() }).into());
    } else {
        header_actions.push(tell(core, "Run AI Review", Event::StartPrReview { key: request.key.clone(), full: false }).style(ButtonStyle::Accent).is_enabled(!busy).into());
        header_actions.push(tell(core, "Full Review", Event::StartPrReview { key: request.key.clone(), full: true }).is_enabled(!busy).into());
    }
    let mut rows: Vec<View> = vec![
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new().text("AI Code Review").font_weight(FontWeight::SEMI_BOLD).vertical_alignment(VerticalAlignment::Center),
                StackPanel::new().grid_column(1).orientation(Orientation::Horizontal).spacing(6.0).children(header_actions),
            ))
            .into(),
    ];
    if let Some(rev) = &request.ai_review {
        rows.extend(ai_review_rows(core, request, rev, dark));
    } else {
        rows.push(caption("Runs an evidence-checked review in a read-only snapshot. Never auto-approves.").text_wrapping(TextWrapping::WrapWholeWords).into());
    }
    card(rows)
}

fn ai_review_rows(core: &CoreLink, request: &PullRequestDetailView, rev: &PrReviewView, dark: bool) -> Vec<View> {
    let mut rows: Vec<View> = Vec::new();
    let status_color = match rev.status.as_str() {
        "validated" | "published" => "green",
        "failed" => "red",
        "running" | "queued" => "blue",
        _ => "gray",
    };
    let mut badges: Vec<View> = vec![pill(&rev.status, status_color, dark)];
    if !rev.phase.is_empty() {
        badges.push(caption(&rev.phase).vertical_alignment(VerticalAlignment::Center).into());
    }
    if !rev.scope_mode.is_empty() {
        badges.push(pill(&rev.scope_mode, "gray", dark));
    }
    if !rev.head_sha.is_empty() {
        badges.push(caption(&rev.head_sha[..rev.head_sha.len().min(8)]).font_family(theme::MONO).vertical_alignment(VerticalAlignment::Center).into());
    }
    if rev.risk_score > 0 {
        let rc = if rev.risk_score >= 70 { "red" } else if rev.risk_score >= 40 { "amber" } else { "green" };
        badges.push(pill(&format!("Risk {}/100", rev.risk_score), rc, dark));
    }
    rows.push(StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(badges).into());
    if let Some(msg) = &rev.phase_message {
        rows.push(caption(msg).text_wrapping(TextWrapping::WrapWholeWords).into());
    }
    if rev.is_stale {
        rows.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Warning).message("PR head changed since this review; re-run before publishing.").into());
    }
    if let Some(err) = &rev.error {
        rows.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Error).message(err).into());
    }
    if let Some(pub_id) = &rev.published_review_id {
        rows.push(InfoBar::new().is_open(true).is_closable(false).severity(InfoBarSeverity::Success).message(format!("Published to remote review ({pub_id})")).into());
    }
    for drv in &rev.risk_drivers {
        rows.push(caption(&format!("+{} {} — {}", drv.points, drv.label, drv.detail)).text_wrapping(TextWrapping::WrapWholeWords).into());
    }
    if !rev.summary.is_empty() {
        rows.push(TextBlock::new().text(&rev.summary).text_wrapping(TextWrapping::WrapWholeWords).into());
    }
    if !rev.findings.is_empty() {
        rows.push(
            StackPanel::new().orientation(Orientation::Horizontal).spacing(6.0).children(vec![
                caption(&format!("{} of {} selected", rev.selected_count, rev.findings.len())).vertical_alignment(VerticalAlignment::Center).into(),
                tell(core, "Select All", Event::SetAllPrFindingsSelected { run_id: rev.run_id.clone(), selected: true }).style(ButtonStyle::Subtle).is_enabled(!rev.busy).into(),
                tell(core, "Clear", Event::SetAllPrFindingsSelected { run_id: rev.run_id.clone(), selected: false }).style(ButtonStyle::Subtle).is_enabled(!rev.busy).into(),
            ]).into(),
        );
    }
    for f in &rev.findings {
        let sev_color = match f.severity.as_str() {
            "high" => "red",
            "medium" => "amber",
            _ => "gray",
        };
        let (core_f, run_id, fid, next_sel) = (core.clone(), rev.run_id.clone(), f.id.clone(), !f.selected);
        let mut f_lines: Vec<View> = vec![
            Grid::new()
                .columns([GridLength::Auto, GridLength::Auto, GridLength::Auto, GridLength::STAR, GridLength::Auto])
                .column_spacing(6.0)
                .children((
                    CheckBox::new()
                        .automation_name(&f.title)
                        .is_checked(f.selected)
                        .is_enabled(!rev.busy)
                        .on_click(move || core_f.send(Event::TogglePrFinding { run_id: run_id.clone(), finding_id: fid.clone(), selected: next_sel })),
                    Border::new().grid_column(1).content(pill(&f.severity.to_uppercase(), sev_color, dark)),
                    Border::new().grid_column(2).content(pill(&f.kind, "gray", dark)),
                    TextBlock::new().grid_column(3).text(&f.title).font_weight(FontWeight::SEMI_BOLD).text_wrapping(TextWrapping::WrapWholeWords).vertical_alignment(VerticalAlignment::Center),
                    caption(&f.source_stage).grid_column(4).vertical_alignment(VerticalAlignment::Center),
                ))
                .into(),
        ];
        if !f.path.is_empty() {
            f_lines.push(TextBlock::new().text(format!("{}:{} ({})", f.path, f.line, f.side)).font_family(theme::MONO).font_size(theme::CAPTION).opacity(0.75).into());
        }
        if !f.detail.is_empty() {
            f_lines.push(TextBlock::new().text(&f.detail).font_size(theme::CAPTION + 1.0).text_wrapping(TextWrapping::WrapWholeWords).into());
        }
        if !f.action.is_empty() {
            f_lines.push(caption(&format!("Suggested fix: {}", f.action)).text_wrapping(TextWrapping::WrapWholeWords).into());
        }
        for q in &f.evidence_quotes {
            f_lines.push(
                Border::new()
                    .padding(Thickness::uniform(6.0))
                    .corner_radius(4.0)
                    .background(theme::card())
                    .content(TextBlock::new().text(q).font_family(theme::MONO).font_size(theme::CAPTION).text_wrapping(TextWrapping::Wrap))
                    .into(),
            );
        }
        if !f.counter_evidence.is_empty() {
            f_lines.push(
                Border::new()
                    .padding(Thickness::uniform(6.0))
                    .corner_radius(4.0)
                    .background(theme::card())
                    .content(caption(&format!("Counter-evidence: {}", f.counter_evidence)).font_family(theme::MONO).text_wrapping(TextWrapping::Wrap))
                    .into(),
            );
        }
        rows.push(
            Border::new()
                .padding(Thickness::uniform(8.0))
                .corner_radius(4.0)
                .border_brush(theme::stroke())
                .border_thickness(Thickness::uniform(1.0))
                .content(StackPanel::new().orientation(Orientation::Vertical).spacing(4.0).children(f_lines))
                .into(),
        );
    }
    if !rev.findings.is_empty() || rev.can_publish || !rev.usage_summary.is_empty() {
        let footer_text = if rev.usage_summary.is_empty() {
            format!("{} of {} selected", rev.selected_count, rev.findings.len())
        } else {
            rev.usage_summary.clone()
        };
        rows.push(
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    caption(&footer_text).vertical_alignment(VerticalAlignment::Center),
                    tell(core, "Publish Selected", Event::PublishPrReview { key: request.key.clone(), run_id: rev.run_id.clone() })
                        .grid_column(1)
                        .style(ButtonStyle::Accent)
                        .is_enabled(rev.can_publish && !rev.busy),
                ))
                .into(),
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_requires_confirmation_and_drafts_are_keyed_per_pr() {
        let mut state = State::default();
        assert!(state.apply(Act::AskConfirm("k1".into(), "merge".into(), "rebase".into())).0.is_none());
        assert!(matches!(state.apply(Act::ConfirmAction).0, Some(Event::PullRequestAction { key, action, merge_method }) if key == "k1" && action == "merge" && merge_method == "rebase"));
        state.apply(Act::Review("k1".into(), " Looks right. ".into()));
        state.apply(Act::Verdict("k1".into(), "approve".into()));
        state.apply(Act::Review("k2".into(), " Other ".into()));
        assert!(matches!(state.apply(Act::SubmitReview("k1".into())).0, Some(Event::ReviewPullRequest { key, verdict, body }) if key == "k1" && verdict == "approve" && body == "Looks right."));
        assert_eq!(state.draft("k2").review, " Other ");
    }

    #[test]
    fn an_empty_comment_is_not_posted_and_a_page_is_only_opened() {
        let mut state = State::default();
        assert!(state.apply(Act::SubmitComment("k".into())).0.is_none());
        state.apply(Act::Comment("k".into(), "thanks".into()));
        assert!(matches!(state.apply(Act::SubmitComment("k".into())).0, Some(Event::CommentOnPullRequest { body, .. }) if body == "thanks"));
        assert_eq!(state.apply(Act::Open("https://example.com".into())), (None, Some("https://example.com".to_owned())));
    }
}
