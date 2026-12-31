use std::cell::Cell;
use std::rc::Rc;

use domovoi_core::Event;
use domovoi_core::client::DiffChangeKind;
use domovoi_core::view::{DiffFileEntryView, DiffPanelView, ImageView, ViewModel};
use domovoi_raven::Changes;
use raven::*;

use super::agents::AgentsPane;
use super::artifacts::Artifacts;
use super::bots::BotsPane;
use super::files::FilesPane;
use super::git::GitPane;
use super::host_terminals::HostTerminals;
use super::issues::IssuesPane;
use super::media::FetchImage;
use super::models::Models;
use super::project_icons::{IconRequest, ProjectIcons};
use super::providers::Providers;
use super::pull_requests::PullRequestsPane;
use super::settings::SettingsPane;
use super::terminal::Terminal;
use super::tools::Tools;
use super::ui::Action;
use super::limits::LimitsPane;
use super::usage::UsagePane;
use super::viewer::{GalleryTarget, GalleryViewer};
use super::widgets::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Chat,
    Diff,
    Artifacts,
    Agents,
    Terminal,
    HostTerminals,
    Files,
    Git,
    Providers,
    Models,
    Tools,
    Settings,
    Issues,
    PullRequests,
    Limits,
    Usage,
    Bots,
    /// The bot of the open chat.
    Bot,
    Image,
}

impl Pane {
    pub fn core_tab(self) -> Option<&'static str> {
        match self {
            Self::Diff => Some("diff"),
            Self::Artifacts => Some("artifacts"),
            Self::Agents => Some("agents"),
            Self::Terminal => Some("terminal"),
            Self::Files => Some("files"),
            Self::Git => Some("git"),
            Self::Bot => Some("bot"),
            _ => None,
        }
    }

    pub fn of_tab(tab: &str) -> Option<Self> {
        Some(match tab {
            "diff" => Self::Diff,
            "files" => Self::Files,
            "git" => Self::Git,
            "terminal" => Self::Terminal,
            "artifacts" => Self::Artifacts,
            "agents" => Self::Agents,
            "bot" => Self::Bot,
            _ => return None,
        })
    }

    /// The core's page of this pane (`ShowRoute`).
    pub fn route(self) -> Option<&'static str> {
        match self {
            Self::Issues => Some("issues"),
            Self::PullRequests => Some("pull-requests"),
            Self::Limits => Some("limits"),
            Self::Usage => Some("usage"),
            Self::Bots => Some("bots"),
            _ => None,
        }
    }

    pub fn of_route(route: &str) -> Option<Self> {
        [Self::Issues, Self::PullRequests, Self::Limits, Self::Usage, Self::Bots]
            .into_iter()
            .find(|pane| pane.route() == Some(route))
    }

    pub fn global_title(self) -> Option<&'static str> {
        match self {
            Self::Settings => Some("Settings"),
            Self::Providers => Some("Providers"),
            Self::Models => Some("Models"),
            Self::Tools => Some("Tools"),
            Self::Issues => Some("Issues"),
            Self::PullRequests => Some("Pull Requests"),
            Self::Limits => Some("Limits & Credits"),
            Self::Usage => Some("Usage"),
            Self::Bots => Some("Bots"),
            Self::HostTerminals => Some("Terminals"),
            _ => None,
        }
    }
}

pub struct Workspace {
    root: Rid,
    chat: Rid,
    thread_header: Rid,
    global_header: Rid,
    global_title: Rid,
    actions: Actions,
    active: Pane,
    diff: Diff,
    pub artifacts: Artifacts,
    pub agents: AgentsPane,
    pub terminal: Terminal,
    pub host_terminals: HostTerminals,
    pub files: FilesPane,
    git: GitPane,
    pub providers: Providers,
    pub models: Models,
    tools: Tools,
    settings: SettingsPane,
    settings_icons: ProjectIcons,
    pub issues: IssuesPane,
    pub pull_requests: PullRequestsPane,
    limits: LimitsPane,
    usage: UsagePane,
    bots: BotsPane,
    viewer: GalleryViewer,
    tabs: [(Pane, Rid); 9],
}

impl Workspace {
    pub fn new(
        parent: Rid,
        chat: Rid,
        tabs: [(Pane, Rid); 9],
        headers: (Rid, Rid, Rid),
        actions: &Actions,
    ) -> Self {
        let (thread_header, global_header, global_title) = headers;
        let (outer, root) = page_container(parent, SPACE_MD);
        let diff = Diff::new(root, actions);
        let artifacts = Artifacts::new(root);
        let agents = AgentsPane::new(root, actions);
        let terminal = Terminal::new(root, actions);
        let host_terminals = HostTerminals::new(root, actions);
        let files = FilesPane::new(root, actions);
        let git = GitPane::new(root, actions);
        let providers = Providers::new(root);
        let models = Models::new(root, actions);
        let tools = Tools::new(root, actions);
        let settings = SettingsPane::new(root, actions);
        let issues = IssuesPane::new(root, actions);
        let pull_requests = PullRequestsPane::new(root, actions);
        let limits = LimitsPane::new(root, actions);
        let usage = UsagePane::new(root, actions);
        let bots = BotsPane::new(root, actions);
        let viewer = GalleryViewer::new(root, actions);
        let workspace = Self {
            root: outer,
            chat,
            thread_header,
            global_header,
            global_title,
            actions: actions.clone(),
            active: Pane::Chat,
            diff,
            artifacts,
            agents,
            terminal,
            host_terminals,
            files,
            git,
            providers,
            models,
            tools,
            settings,
            settings_icons: ProjectIcons::default(),
            issues,
            pull_requests,
            limits,
            usage,
            bots,
            viewer,
            tabs,
        };
        workspace.show();
        workspace
    }

    pub fn active(&self) -> Pane {
        self.active
    }

    pub fn select(&mut self, pane: Pane, view: &ViewModel, dark: bool) {
        if self.active == Pane::Image && pane != Pane::Image {
            self.viewer.close();
        }
        if self.active == Pane::Providers && pane != Pane::Providers {
            self.providers.clear_editor();
        }
        self.active = pane;
        self.show();
        self.refresh(view, dark);
        if pane == Pane::Terminal {
            self.terminal.focus();
        }
    }

    fn show(&self) {
        let global_title = self.active.global_title();
        visible(self.thread_header, global_title.is_none());
        visible(self.global_header, global_title.is_some());
        if let Some(title) = global_title {
            set_label(self.global_title, title);
        }
        visible(self.chat, self.active == Pane::Chat);
        visible(self.root, self.active != Pane::Chat);
        visible(self.diff.root, self.active == Pane::Diff);
        visible(self.artifacts.root, self.active == Pane::Artifacts);
        visible(self.agents.root, self.active == Pane::Agents);
        visible(self.terminal.root, self.active == Pane::Terminal);
        visible(self.host_terminals.root, self.active == Pane::HostTerminals);
        visible(self.files.root, self.active == Pane::Files);
        visible(self.git.root, self.active == Pane::Git);
        visible(self.providers.root, self.active == Pane::Providers);
        visible(self.models.root, self.active == Pane::Models);
        visible(self.tools.root, self.active == Pane::Tools);
        visible(self.settings.root, self.active == Pane::Settings);
        visible(self.issues.root, self.active == Pane::Issues);
        visible(self.pull_requests.root, self.active == Pane::PullRequests);
        visible(self.limits.root, self.active == Pane::Limits);
        visible(self.usage.root, self.active == Pane::Usage);
        visible(
            self.bots.root,
            matches!(self.active, Pane::Bots | Pane::Bot),
        );
        visible(self.viewer.root(), self.active == Pane::Image);
        for (pane, widget) in self.tabs {
            if pane == self.active {
                add_class(widget, "active");
            } else {
                remove_class(widget, "active");
            }
        }
    }

    pub fn update(
        &mut self,
        view: &ViewModel,
        changed: &Changes,
        switched: bool,
        environment_changed: bool,
        dark: bool,
    ) {
        if environment_changed {
            self.providers.scope_changed();
            if self.active.core_tab().is_some() {
                self.select(Pane::Chat, view, dark);
            }
        }
        if switched && self.active == Pane::Image {
            self.select(Pane::Chat, view, dark);
        }
        if self.active == Pane::Image {
            self.viewer.resize();
        }
        if switched
            || changed.connection
            || changed.panel
            || changed.settings
            || changed.workspace_terminals
            || changed.bots
            || changed.thread_header
            || self.active == Pane::Issues
            || self.active == Pane::PullRequests
            || self.active == Pane::Limits
            || self.active == Pane::Usage
            || (self.active == Pane::Settings && changed.sidebar)
        {
            self.refresh(view, dark);
        }
    }

    fn refresh(&mut self, view: &ViewModel, dark: bool) {
        let has_artifacts = !view.panel.artifacts.items.is_empty()
            || view.thread.as_ref().is_some_and(|thread| {
                thread.artifact_presence == domovoi_core::client::ArtifactPresence::Present
            });
        let has_bot = view.thread.as_ref().is_some_and(|page| page.bot.is_some());
        for (pane, widget) in self.tabs {
            if pane == Pane::Bot {
                visible(widget, has_bot);
            }
            if pane == Pane::Git {
                visible(
                    widget,
                    (view.panel.git_tab != domovoi_core::client::TabAvailability::Absent)
                        || self.active == Pane::Git,
                );
            }
            if pane == Pane::Artifacts {
                visible(widget, has_artifacts || self.active == Pane::Artifacts);
                let tip = match view
                    .thread
                    .as_ref()
                    .map_or(0, |thread| thread.artifact_count)
                {
                    0 => "Artifacts".to_owned(),
                    artifacts => format!("Artifacts ({artifacts})"),
                };
                unsafe { Rwidget_set_tooltip(widget, string(&tip).as_ptr()) };
            }
            if pane == Pane::Agents {
                let has_tasks =
                    view.panel.tasks_tab == domovoi_core::client::TabAvailability::Present;
                visible(widget, has_tasks || self.active == Pane::Agents);
                let count = view.thread.as_ref().map_or(0, |t| {
                    t.background_tasks.iter().filter(|x| x.running).count()
                });
                let tip = if count == 0 {
                    "Tasks".to_owned()
                } else {
                    format!("Tasks ({count} running)")
                };
                unsafe { Rwidget_set_tooltip(widget, string(&tip).as_ptr()) };
            }
            enabled(
                widget,
                match pane {
                    Pane::Diff
                    | Pane::Artifacts
                    | Pane::Agents
                    | Pane::Terminal
                    | Pane::Files
                    | Pane::Git => view.thread.is_some(),
                    Pane::HostTerminals => !view.connection.active_environment_id.is_empty(),
                    Pane::Providers | Pane::Models => {
                        !view.connection.active_environment_id.is_empty()
                    }
                    _ => true,
                },
            );
        }
        match self.active {
            Pane::Diff => self.diff.update(
                &view.panel.diff,
                &view.panel.files.root,
                view.connection.same_device,
            ),
            Pane::Artifacts => self.artifacts.update(view, &self.actions, dark),
            Pane::Agents => self.agents.update(
                view.thread.as_ref(),
                view.task_inspector.as_ref(),
                &self.actions,
            ),
            Pane::Terminal => {
                self.terminal
                    .update(&view.panel.terminal, view.thread.is_some(), &self.actions)
            }
            Pane::HostTerminals => self
                .host_terminals
                .update(&view.workspace_terminals, &self.actions),
            Pane::Providers => self.providers.update(
                &view.settings,
                &view.limits.providers,
                view.connection.state == "connected",
                &self.actions,
            ),
            Pane::Models => self.models.update(
                &view.settings.models,
                view.connection.state == "connected",
                &self.actions,
            ),
            Pane::Tools => self.tools.update(
                &view.settings.tools,
                view.connection.state == "connected",
                &self.actions,
            ),
            Pane::Settings => {
                self.settings
                    .update(view, &self.actions, &mut self.settings_icons, dark)
            }
            Pane::Files => self.files.update(
                &view.panel.files,
                view.connection.same_device,
                &self.actions,
            ),
            Pane::Git => self.git.update(
                &view.panel.git,
                &view.panel.files.root,
                view.connection.same_device,
                &self.actions,
            ),
            Pane::Issues => self
                .issues
                .update(&view.issues, &view.sidebar.projects, &self.actions),
            Pane::Limits => self.limits.update(&view.limits, &self.actions),
            Pane::Usage => self.usage.update(&view.usage, &self.actions),
            Pane::Bots | Pane::Bot => {
                let panel = self.active == Pane::Bot;
                self.bots.update(&view.bots, panel, dark, &self.actions);
            }
            Pane::PullRequests => self.pull_requests.update(
                &view.pull_requests,
                &view.sidebar.projects,
                &self.actions,
            ),
            _ => {}
        }
    }

    /// A button of the MCP server editor; the draft, if it saves.
    pub fn tool_op(&mut self, op: super::tools::ToolOp) -> Option<domovoi_core::Event> {
        self.tools.op(op, &self.actions)
    }

    pub fn toggle_model_section(&mut self, key: &str) {
        self.models.toggle(key, &self.actions);
    }

    pub fn set_settings_tab(&mut self, tab: usize, view: &ViewModel, dark: bool) {
        self.settings
            .set_tab(tab, &self.actions, &mut self.settings_icons, dark);
        if self.active == Pane::Settings {
            self.refresh(view, dark);
        }
    }

    pub fn search_scheduled(&mut self, query: String, view: &ViewModel, dark: bool) {
        self.settings.scheduled.set_query(query);
        self.refresh(view, dark);
    }

    pub fn filter_scheduled(&mut self, filter: &'static str, view: &ViewModel, dark: bool) {
        self.settings.scheduled.set_filter(filter);
        self.refresh(view, dark);
    }

    pub fn update_appearance(
        &mut self,
        prefs: &domovoi_desktop_host::prefs::Prefs,
        system_glass: bool,
    ) {
        self.settings
            .update_appearance(prefs, system_glass, &self.actions);
    }

    pub fn prefetch_icons(&mut self, send: impl FnMut(IconRequest<'_>) -> bool) {
        if self.active == Pane::Settings && self.settings.on_projects() {
            self.settings_icons.prefetch(send);
        }
    }

    pub fn icon_result(&mut self, url: &str, bytes: Option<&[u8]>) -> bool {
        self.settings_icons.finish(url, bytes)
    }

    pub fn show_gallery(
        &mut self,
        id: String,
        images: Vec<ImageView>,
        index: usize,
        side: bool,
        view: &ViewModel,
        dark: bool,
    ) -> Vec<FetchImage> {
        self.select(Pane::Image, view, dark);
        self.viewer.open(GalleryTarget {
            id,
            index,
            images,
            side,
        })
    }

    pub fn gallery_step(&mut self, delta: i32) -> Vec<FetchImage> {
        self.viewer.step(delta)
    }

    pub fn gallery_select(&mut self, index: usize) -> Vec<FetchImage> {
        self.viewer.select(index)
    }

    pub fn gallery_zoom(&mut self, actual: bool) {
        self.viewer.set_zoom(actual);
    }

    pub fn gallery_zoom_step(&mut self, direction: i32) {
        self.viewer.step_zoom(direction);
    }

    pub fn gallery_pan(&mut self, horizontal: f32, vertical: f32) {
        self.viewer.pan(horizontal, vertical);
    }

    pub fn gallery_toggle_zoom(&mut self) {
        self.viewer.toggle_zoom();
    }

    pub fn gallery_retry(&mut self) -> Vec<FetchImage> {
        self.viewer.retry()
    }

    pub fn gallery_drag(&mut self, dx: f32, dy: f32) {
        self.viewer.drag(dx, dy);
    }

    pub fn gallery_swipe(&mut self, dx: f32) -> Vec<FetchImage> {
        self.viewer.swipe(dx)
    }

    pub fn gallery_focus(&self) {
        self.viewer.focus();
    }

    pub fn gallery_opener(&self) -> Option<(String, usize, bool)> {
        self.viewer.opener()
    }

    pub fn image_loaded(&mut self, url: &str, bytes: &[u8]) -> (Vec<FetchImage>, bool) {
        let requests = self.viewer.loaded(url, bytes);
        self.artifacts.image_loaded(url, bytes);
        self.files.image_loaded(url, Some(bytes));
        let diff_hit = super::diff_body::record_image(url, Some(bytes));
        if diff_hit {
            self.diff.last = None;
            self.git.invalidate();
        }
        (requests, diff_hit)
    }

    pub fn image_failed(&mut self, url: &str) -> bool {
        self.viewer.failed(url);
        self.artifacts.image_failed(url);
        self.files.image_loaded(url, None);
        let diff_hit = super::diff_body::record_image(url, None);
        if diff_hit {
            self.diff.last = None;
            self.git.invalidate();
        }
        diff_hit
    }
}

struct Diff {
    root: Rid,
    actions: Actions,
    source_menu: Rid,
    source_label: Rid,
    count_label: Rid,
    add_label: Rid,
    del_label: Rid,
    ws_btn: Rid,
    expand_btn: Rid,
    /// What the expand button asks for.
    expand_all: Rc<Cell<bool>>,
    filter: Rid,
    scroll: Rid,
    list: Rid,
    last: Option<DiffPanelView>,
    last_context: (String, bool),
}

impl Diff {
    fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        let toolbar = add(root, panel(R_WIDGET_HBOX, 8.0));
        let title = add(toolbar, label("Changes", 20.0, true));
        unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
        let summary = add(toolbar, panel(R_WIDGET_HBOX, 6.0));
        let count_label = add(summary, label("", 12.0, false));
        class(count_label, "meta");
        let add_label = add(summary, label("", 12.0, true));
        class(add_label, "diff-add");
        let del_label = add(summary, label("", 12.0, true));
        class(del_label, "diff-del");
        unsafe {
            Rlabel_set_wrap(count_label, 0);
            Rlabel_set_wrap(add_label, 0);
            Rlabel_set_wrap(del_label, 0);
            for widget in [count_label, add_label, del_label] {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
            }
            Rslot_set_valign(summary, R_VALIGN_CENTER);
        }
        fill(toolbar, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let ws_btn = chip(
            toolbar,
            "Ignore whitespace",
            actions,
            Action::core(Event::ToggleDiffIgnoreWhitespace),
        );
        // What a click does follows the label, set on each update.
        let expand_all = Rc::new(Cell::new(true));
        let wanted = Rc::clone(&expand_all);
        let expand_btn = add(
            toolbar,
            empty_button(R_BUTTON_DEFAULT, actions, move |_| {
                Action::core(Event::SetAllDiffFilesExpanded {
                    expanded: wanted.get(),
                })
            }),
        );
        class(expand_btn, "chip");
        unsafe {
            Rbutton_set_text(expand_btn, c"Expand all".as_ptr());
            Rslot_set_valign(expand_btn, R_VALIGN_CENTER);
        }
        chip(
            toolbar,
            "Refresh",
            actions,
            Action::core(Event::RefreshDiff),
        );
        let source_menu = add(
            toolbar,
            empty_button(R_BUTTON_DEFAULT, actions, |anchor| {
                Action::AnchoredMenu(anchor, Box::new(Action::DiffSourceMenu))
            }),
        );
        class(source_menu, "pill-menu");
        unsafe {
            Rwidget_set_tooltip(source_menu, c"Changes scope".as_ptr());
            Rwidget_set_accessible_name(source_menu, c"Changes scope".as_ptr());
            Rslot_set_valign(source_menu, R_VALIGN_CENTER);
        }
        let source_row = add(source_menu, panel(R_WIDGET_HBOX, 6.0));
        let source_label = add(source_row, label("All changes in this thread", 12.0, false));
        unsafe {
            Rlabel_set_wrap(source_label, 0);
            Rslot_set_valign(source_label, R_VALIGN_CENTER);
        }
        let chevron = icon(source_row, "chevron-down", 12.0);
        unsafe { Rslot_set_valign(chevron, R_VALIGN_CENTER) };
        let filter = add(root, input("Filter files…", ""));
        name(filter, "diff-filter");
        on_text(filter, actions, |query| {
            Action::core(Event::SetDiffFilter { query })
        });
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe { Rscroll_box_set_scroll_both(scroll, 1) };
        let list = add(scroll, panel(R_WIDGET_VBOX, 12.0));
        Self {
            root,
            actions: actions.clone(),
            source_menu,
            source_label,
            count_label,
            add_label,
            del_label,
            ws_btn,
            expand_btn,
            expand_all,
            filter,
            scroll,
            list,
            last: None,
            last_context: (String::new(), false),
        }
    }

    fn update(&mut self, diff: &DiffPanelView, workspace_root: &str, same_device: bool) {
        let context = (workspace_root.to_owned(), same_device);
        if self.last.as_ref() == Some(diff) && self.last_context == context {
            return;
        }
        let same_source = self
            .last
            .as_ref()
            .is_some_and(|last| last.selected_source == diff.selected_source);
        let scroll = if same_source {
            offset(self.scroll)
        } else {
            0.0
        };
        let selected_label = diff
            .sources
            .iter()
            .find(|choice| choice.value == diff.selected_source)
            .map(|choice| choice.label.clone())
            .unwrap_or_else(|| "All changes in this thread".to_owned());
        set_label(self.source_label, &selected_label);
        visible(self.source_menu, !diff.sources.is_empty());

        unsafe {
            Rbutton_set_text(
                self.ws_btn,
                string(if diff.ignore_whitespace {
                    "Whitespace hidden"
                } else {
                    "Ignore whitespace"
                })
                .as_ptr(),
            );
            let any_collapsed = diff.files.iter().any(|f| !f.expanded);
            self.expand_all.set(any_collapsed);
            Rbutton_set_text(
                self.expand_btn,
                string(if any_collapsed {
                    "Expand all"
                } else {
                    "Collapse all"
                })
                .as_ptr(),
            );
        }
        visible(self.expand_btn, !diff.files.is_empty());
        // The field is written when the core changed the filter itself (another
        // thread or folder), never over text that is still on its way there.
        let typed = input_text(self.filter);
        let reset = self.last.as_ref().is_none_or(|last| {
            self.last_context.0 != workspace_root
                || last.filter != diff.filter && typed == last.filter
        });
        if reset && typed != diff.filter {
            set_input(self.filter, &diff.filter);
        }

        let files = diff.total_files;
        let additions = diff.total_additions;
        let deletions = diff.total_deletions;
        set_label(
            self.count_label,
            &format!(
                "{files} {}{}",
                if files == 1 { "file" } else { "files" },
                if diff.refreshing {
                    " · refreshing…"
                } else {
                    ""
                }
            ),
        );
        set_label(self.add_label, &format!("+{additions}"));
        set_label(self.del_label, &format!("-{deletions}"));
        class(
            self.del_label,
            if deletions > 0 {
                "diff-del"
            } else {
                "diff-meta-zero"
            },
        );
        class(
            self.add_label,
            if additions > 0 {
                "diff-add"
            } else {
                "diff-meta-zero"
            },
        );

        let can_expand_ctx = diff.selected_source == "working" || diff.selected_source == "branch";
        unsafe { Rwidget_clear_children(self.list) };
        if diff.loading && diff.files.is_empty() {
            let loading = add(self.list, label("Loading changes…", 14.0, false));
            class(loading, "muted");
        } else if let Some(error) = diff.error.as_ref().filter(|_| diff.files.is_empty()) {
            let notice = add(self.list, label(error, 14.0, false));
            class(notice, "error-text");
        } else if diff.total_files == 0 && diff.files.is_empty() {
            let empty = add(self.list, label("No changes in this range.", 14.0, false));
            class(empty, "muted");
        } else if diff.files.is_empty() && !diff.filter.is_empty() {
            let empty = add(
                self.list,
                label(&format!("No files match “{}”.", diff.filter), 14.0, false),
            );
            class(empty, "muted");
        }
        for entry in &diff.files {
            self.file_card(entry, workspace_root, same_device, can_expand_ctx);
        }
        if diff.truncated {
            let truncated = add(
                self.list,
                label("The server truncated this diff.", 13.0, false),
            );
            class(truncated, "muted");
        }
        unsafe { Rscroll_box_set_offset(self.scroll, 0.0, scroll) };
        self.last = Some(diff.clone());
        self.last_context = context;
    }

    fn file_card(
        &self,
        entry: &DiffFileEntryView,
        workspace_root: &str,
        same_device: bool,
        can_expand_ctx: bool,
    ) {
        let card = add(self.list, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(card, "diff-card");
        unsafe { Rborder_set_padding(card, 0.0, 0.0, 0.0, 0.0) };
        outline_from_theme(card, 1.0);
        let card_body = add(card, panel(R_WIDGET_VBOX, 0.0));

        let expanded = entry.expanded;
        let header = add(card_body, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(header, "diff-file-header");
        unsafe { Rborder_set_padding(header, 12.0, 8.0, 12.0, 8.0) };
        outline_from_theme(header, 1.0);
        let header_row = add(header, panel(R_WIDGET_HBOX, 6.0));
        let path = entry.path.clone();
        let toggle = add(
            header_row,
            empty_button(R_BUTTON_DEFAULT, &self.actions, move |_| {
                Action::ToggleDiffFile(path.clone())
            }),
        );
        class(toggle, "icon-btn");
        unsafe {
            Rwidget_set_size(toggle, 22.0, 22.0);
            Rwidget_set_tooltip(toggle, c"Toggle file".as_ptr());
            Rwidget_set_accessible_name(toggle, c"Toggle file".as_ptr());
            Rslot_set_valign(toggle, R_VALIGN_CENTER);
        }
        let chevron = icon(
            toggle,
            if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            },
            12.0,
        );
        unsafe {
            Rslot_set_halign(chevron, R_HALIGN_CENTER);
            Rslot_set_valign(chevron, R_VALIGN_CENTER);
        }
        let file_icon = icon(header_row, "file-text", 13.0);
        let display_path = match &entry.old_path {
            Some(old) => format!("{old} → {}", entry.path),
            None => entry.path.clone(),
        };
        let path_label = fill(header_row, label(&display_path, 12.5, true));
        class(path_label, "row-title");
        unsafe {
            Rlabel_set_wrap(path_label, 0);
            Rlabel_set_font(path_label, Rfont_get_monospace());
            Rwidget_set_tooltip(path_label, string(&entry.path).as_ptr());
            Rwidget_set_clipping(path_label, 1);
            Rslot_set_valign(file_icon, R_VALIGN_CENTER);
            Rslot_set_valign(path_label, R_VALIGN_CENTER);
        }
        if entry.loading || entry.expanding_context {
            let spin = add(header_row, label("…", 11.5, false));
            class(spin, "muted");
            unsafe { Rslot_set_valign(spin, R_VALIGN_CENTER) };
        }
        if entry.change != DiffChangeKind::Modified {
            let change_label = match entry.change {
                DiffChangeKind::Added => "added",
                DiffChangeKind::Deleted => "deleted",
                DiffChangeKind::Renamed => "renamed",
                DiffChangeKind::Binary => "binary",
                DiffChangeKind::Modified => "modified",
            };
            let badge = add(header_row, label(change_label, 10.5, false));
            class(badge, "muted");
            unsafe { Rslot_set_valign(badge, R_VALIGN_CENTER) };
        }
        let add_label = add(
            header_row,
            label(&format!("+{}", entry.additions), 11.5, true),
        );
        class(
            add_label,
            if entry.additions > 0 {
                "diff-add"
            } else {
                "diff-meta-zero"
            },
        );
        let del_label = add(
            header_row,
            label(&format!("-{}", entry.deletions), 11.5, true),
        );
        class(
            del_label,
            if entry.deletions > 0 {
                "diff-del"
            } else {
                "diff-meta-zero"
            },
        );
        unsafe {
            Rlabel_set_wrap(add_label, 0);
            Rlabel_set_wrap(del_label, 0);
            Rslot_set_valign(add_label, R_VALIGN_CENTER);
            Rslot_set_valign(del_label, R_VALIGN_CENTER);
        }
        let mut menu_items = Vec::new();
        if can_expand_ctx && !entry.expanded_context {
            menu_items.push((
                "Expand full context".to_owned(),
                Action::core(Event::ExpandDiffFileContext {
                    path: entry.path.clone(),
                }),
            ));
        }
        menu_items.push((
            "Open in Files".to_owned(),
            Action::OpenInFiles(entry.path.clone()),
        ));
        menu_items.push(("Copy path".to_owned(), Action::CopyText(entry.path.clone())));
        let full = super::local_files::resolve(workspace_root, &entry.path);
        if !workspace_root.is_empty() {
            menu_items.push((
                "Copy full path".to_owned(),
                Action::CopyText(full.to_string_lossy().into_owned()),
            ));
        }
        if super::local_files::can_reveal(same_device, &full) {
            menu_items.push((
                "Reveal in file manager".to_owned(),
                Action::LocalReveal(full.clone()),
            ));
            menu_items.push(("Open in default app".to_owned(), Action::LocalOpen(full)));
        }
        more_button(header_row, "File diff actions", &self.actions, menu_items);

        if !expanded {
            return;
        }
        if let Some(error) = &entry.error {
            let err_row = add(card_body, panel(R_WIDGET_HBOX, 8.0));
            padding(err_row, 12.0, 8.0);
            let msg = fill(err_row, label(error, 12.5, false));
            class(msg, "error-text");
            chip(
                err_row,
                "Retry",
                &self.actions,
                Action::core(Event::ReloadDiffFile {
                    path: entry.path.clone(),
                }),
            );
            return;
        }
        if entry.loading && entry.file.is_none() {
            let loading = add(card_body, label("Loading diff…", 12.5, false));
            class(loading, "muted");
            padding(loading, 12.0, 8.0);
            return;
        }
        let Some(file) = &entry.file else {
            return;
        };
        let code = add(card_body, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(code, "diff-code");
        unsafe { Rborder_set_padding(code, 0.0, 0.0, 0.0, 0.0) };
        outline_from_theme(code, 1.0);
        let code_body = add(code, panel(R_WIDGET_VBOX, 0.0));
        super::diff_body::file_body_with_actions(code_body, file, false, Some(&self.actions));
        if entry.truncated {
            let note = add(
                card_body,
                label("This file's diff was truncated.", 12.0, false),
            );
            class(note, "muted");
            padding(note, 12.0, 6.0);
        }
    }

    pub fn source_event(view: &ViewModel, index: i32) -> Option<Event> {
        let source = view
            .panel
            .diff
            .sources
            .get(usize::try_from(index).ok()?)?
            .value
            .clone();
        (source != view.panel.diff.selected_source).then_some(Event::SelectDiffSource { source })
    }
}

pub fn diff_source_event(view: &ViewModel, index: i32) -> Option<Event> {
    Diff::source_event(view, index)
}
