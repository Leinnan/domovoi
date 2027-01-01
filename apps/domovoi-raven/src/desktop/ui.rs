use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::rc::Rc;

use domovoi_core::Event;
use domovoi_core::view::{
    AttachmentView, ComposerView, ConnectionView, ImageView, LinkRequestView, ProjectIconView,
    SidebarView, ViewModel,
};
use domovoi_raven::{Approval, Changes};
use raven::*;

use super::bot_form::BotDialogs;
use super::bot_note::{self, BotNote};
use super::composer_chips::{ChipPanel, ComposerChips, PanelRow};
use super::dialog::{Field, Prompt, given};
use super::files::FileOp;
use super::forms::{FormKind, Forms};
use super::git::GitMenu;
use super::icon_editor::IconEditor;
use super::media::{self, FetchImage};
use super::palette::Palette;
use super::project_icons::{IconRequest, IconTile, ProjectIcons};
use super::pull_requests::PullRequestOp;
use super::requests::Requests;
use super::shortcuts::{self, AppCommand, FocusMove, ViewerCommand};
use super::side_chat::SideChat;
use super::sidebar::Sidebar;
use super::transcript::Transcript;
use super::turn::Turn;
use super::usage::UsageDetails;
use super::widgets::*;
use super::work::PullRequestSheet;
use super::workspace::{Pane, Workspace};
use domovoi_desktop_host::prefs::{
    Appearance, GlassBackdrop, Prefs, SIDEBAR_MAX, SIDEBAR_MIN, ThemeLook,
};

const HERO_HELPER: &str =
    "Ask, or turn on Plan to agree on a plan first. Type @ to mention a file.";

#[derive(Clone)]
pub enum Action {
    Core(Box<Event>),
    Submit,
    Steer,
    NewConversation,
    SidebarSearch,
    FocusSidebarSearch,
    /// Opens the command palette in this mode.
    OpenPalette(&'static str),
    /// Runs a result of the palette; empty is the highlighted one.
    RunPaletteItem(String),
    /// Esc: from a file search to the commands, from there closed.
    PaletteBack,
    ShowPanel(&'static str),
    /// Opens a bot's own page.
    OpenBot(String),
    /// Opens a conversation's terminal from the sidebar's terminal activity.
    OpenTerminal {
        thread_id: String,
        terminal_id: String,
    },
    SidebarGrouping,
    AnchoredMenu(Rid, Box<Action>),
    /// A menu whose entries are known when its button is drawn.
    Menu(Vec<(String, Action)>),
    Prompt(Box<Prompt>),
    CommitPrompt {
        dialog: Rid,
        widgets: Rc<[Rid]>,
        prompt: Prompt,
    },
    GitMenu(GitMenu),
    /// A button of the Files pane's preview.
    File(FileOp),
    /// Mentions a file in the message.
    MentionFile(String),
    PullRequest(PullRequestOp),
    SearchPullRequests(String),
    IntegrationMenu,
    /// Opens a file as an artifact, rendered.
    PreviewFile(String),
    /// A generated commit message would replace what is written.
    ReplaceCommitMessage,
    ClearSidebarSearch,
    /// The search field was entered or left.
    SearchFocus(bool),
    /// Up or Down among the search suggestions.
    SearchMove(i32),
    /// Enter (`tab` false) or Tab in the search field.
    SearchAccept {
        tab: bool,
    },
    SearchChipMenu(u32),
    SavedSearchMenu(String),
    RecentSearchMenu(String),
    /// The tags of a thread or a project, checked where held.
    TagMenu {
        id: String,
        project: bool,
    },
    SidebarUnread,
    SidebarAttention,
    SidebarAdd,
    ToggleSidebar,
    /// A button of the model service editor.
    Service(super::services::ServiceOp),
    /// A button of the MCP server editor.
    Tool(super::tools::ToolOp),
    /// The Models pane's search changed.
    ModelsSearch,
    /// Folds or opens a section of the Models pane, by its key.
    ToggleModelSection(String),
    /// From the model picker to the Models pane.
    ManageModels,
    SidebarResized,
    ThreadMenu(String),
    ProjectMenu(String),
    OpenFind,
    FindChanged,
    JumpToLatest(bool),
    /// Scrolls to the step a running turn is on; true in the side chat.
    RevealWorkingStep(bool),
    ToggleActivity {
        id: String,
        side: bool,
    },
    ToggleActivityGroup {
        id: String,
        side: bool,
    },
    /// Lists the files a turn changed, by its last row.
    ToggleTurnFiles {
        id: String,
        side: bool,
    },
    EditMessage(String),
    CopyMessage {
        id: String,
        side: bool,
    },
    /// A turn's question and replies, by its last row, as Markdown.
    CopyTurn {
        id: String,
        side: bool,
    },
    /// Brings a message into view.
    RevealMessage {
        id: String,
        side: bool,
    },
    AskSideChat {
        id: String,
        quote: Option<String>,
    },
    QuoteMenu {
        id: String,
        quote: String,
    },
    CopyQuote(String),
    OpenWorkspaceFile(String),
    Chip(ChipPanel),
    PanelPick(usize),
    PanelEnter,
    PanelMove(i32),
    PanelQueryChanged,
    ClosePanel,
    OpenIconEditor(String),
    CloseIconEditor,
    IconKind(String),
    IconTextChanged,
    IconQueryChanged,
    IconPickEmoji(String),
    IconPickSymbol(String),
    IconPickColor(String),
    IconPickFile {
        path: String,
        url: String,
    },
    IconSave,
    InterruptShortcut,
    TogglePlanShortcut,
    StepEffort(i32),
    FocusComposer,
    PasteImage,
    DropImages(Vec<String>),
    AttachMenu,
    ModelPicker,
    /// Opens the issue picker, with the issue the draft names if there is one.
    AttachIssue,
    BrowseFolders,
    CloneRepository,
    ImportSessions,
    ScheduleThread,
    /// Opens the editor for a new task, or for a copy of this one.
    NewScheduledTask,
    /// Opens the editor with this draft.
    ScheduleDraft(Box<domovoi_core::ScheduledTaskEdit>),
    DuplicateSchedule(String),
    InsertScheduleToken(&'static str),
    SearchScheduled(String),
    FilterScheduled(&'static str),
    TerminalMenu(String),
    EditSchedule(String),
    CommitImport,
    CommitSchedule,
    CloseForm,
    RefreshForm,
    /// Saves the open bot form.
    SaveBot,
    /// Saves the open editor of a bot's persona or memory.
    SaveBotText,
    SearchIssues,
    PickModel {
        instance: String,
        model: String,
        service_id: Option<String>,
        service_revision: Option<u64>,
    },
    AddBrowsedFolder(String),
    SideMode,
    OtherSideChats,
    SideSubmit,
    /// Lists the hidden projects in the project panel, which stays open.
    RevealHiddenProjects,
    ThreadActions,
    /// Opens the dialog on the thread's context and limits.
    UsageDetails,
    /// Closes it, then does this.
    UsageDetailsDone(Option<Box<Action>>),
    /// Shows an issue's page.
    OpenIssue(String),
    /// Back to the list of issues.
    IssueList,
    RefreshIssues,
    NewIssue,
    CancelIssue,
    CreateIssue,
    IssueScope(String),
    IssueTemplate(String),
    PostIssueComment,
    CloseImagePreview,
    Noop,
    HandoffConfirm(Rid),
    /// The field holds the folder to move the thread to, if one is meant.
    ThreadMoveConfirm(Rid),
    HandoffPairing {
        field: Rid,
        next: &'static str,
    },
    MoveSuggestion(i32),
    StashMenu,
    Suggestion(i32),
    ComposerEnter,
    DismissSuggestions,
    DismissNotice,
    RecallPrompt(i32),
    /// Puts the predicted next prompt in the composer.
    AcceptPrompt,
    CloseDialog(Rid),
    EditText {
        title: &'static str,
        initial: String,
        edit: TextEdit,
    },
    CommitEdit {
        dialog: Rid,
        input: Rid,
        edit: TextEdit,
    },
    SecretAnswer(String),
    SecretDecline(String),
    ServerSelected(i32),
    ShowConnections,
    Pair,
    RetryStore,
    QuestionChanged,
    SubmitQuestion(String),
    Approve {
        request_id: String,
        decision: Approval,
    },
    OpenPane(Pane),
    SettingsTab(usize),
    SetAppearance(Appearance),
    SetThemeLook(ThemeLook),
    SetGlassBackdrop(GlassBackdrop),
    /// Whether a finished turn's work stays open.
    SetKeepWorkOpen(bool),
    SetFollowOutput(bool),
    SetWideColumn(bool),
    /// To your previous (-1) or next (1) message.
    StepMessage(i32),
    SetSettingText {
        key: String,
        value: String,
    },
    CopyText(String),
    LocalReveal(std::path::PathBuf),
    LocalOpen(std::path::PathBuf),
    LocalTerminal(std::path::PathBuf),
    NewThreadInWorktree {
        path: String,
        branch: Option<String>,
    },
    MoveThreadToWorktree(String),
    OpenInFiles(String),
    OpenDiffSource(String),
    SelectDiffSource(i32),
    DiffSourceMenu,
    ToggleDiffFile(String),
    OpenArtifact(String),
    /// Goes to a row of the conversation, loading the history around it first.
    RevealItem(String),
    ArtifactVersion(Option<u32>),
    PickAttachments,
    OpenGallery {
        gallery: String,
        index: usize,
        images: Vec<ImageView>,
        side: bool,
    },
    GalleryStep(i32),
    GallerySelect(usize),
    GalleryZoom(bool),
    GalleryZoomStep(i32),
    GalleryPan(f32, f32),
    GalleryToggleZoom,
    GalleryRetry,
    RetryInlineImage {
        side: bool,
        url: String,
        cache_key: String,
    },
    GalleryDrag(f32, f32),
    GallerySwipe(f32),
    ToggleGallery {
        id: String,
        side: bool,
    },
    FetchImage(FetchImage),
    OpenUrl(String),
    Confirm {
        title: String,
        detail: String,
        event: Box<Event>,
    },
    /// Sends the workspace's draft and creates a standalone shell.
    CreateHostTerminal,
    /// Pastes into the workspace's selected terminal.
    HostTerminalPaste,
    BeginHostTerminalRename(String),
    SubmitHostTerminalRename,
    CancelHostTerminalRename,
    SelectTerminal(i32),
    TerminalPaste,
    TerminalCopy,
    TerminalJumpToLive,
    TerminalDividerReleased,
    RenameTerminal,
    SaveTerminalName,
    CancelTerminalName,
    EditProvider(Option<String>),
    NewClaudeAccount,
    ProviderMethodChanged,
    CancelProviderEditor,
    SaveProvider,
    CompleteProviderSignIn(String),
    /// Shows the server terminal a provider's sign-in goes on in.
    OpenSignInTerminal(String),
}

#[derive(Clone)]
pub enum TextEdit {
    Thread(String),
    Bot(String),
    Project(String),
    NewProject,
    AddProject,
    Queue(String),
}

impl Action {
    pub fn core(event: Event) -> Self {
        Self::Core(Box::new(event))
    }
}

pub struct Ui {
    pub window: Rid,
    actions: Actions,
    connection: Connections,
    banner: Rid,
    banner_message: Rid,
    machine: Rid,
    machine_message: Rid,
    bot_note: BotNote,
    detected_ws: Rid,
    detected_ws_label: Rid,
    detected_target: Rc<RefCell<(String, String)>>,
    pub bot_dialogs: BotDialogs,
    retry_store: Rid,
    toast: Rid,
    toast_message: Rid,
    toast_action: Rid,
    body: Rid,
    sidebar: Sidebar,
    main: Rid,
    prefs: Prefs,
    body_width: f32,
    find_bar: Rid,
    find: Rid,
    find_count: Rid,
    title: Rid,
    full_title: String,
    title_width: f32,
    full_subtitle: String,
    subtitle_width: f32,
    toolbar_surface: Rid,
    header_icon: IconTile,
    header_project: Option<ProjectIconView>,
    context_box: Rid,
    context_dot: Rid,
    plan_pill: Rid,
    context_label: Rid,
    hero: Rid,
    hero_icon: IconTile,
    hero_helper: Rid,
    hero_title: Rid,
    hero_issue: Rid,
    hero_issue_label: Rid,
    hero_top: Rid,
    hero_bottom: Rid,
    hero_project: Option<ProjectIconView>,
    hero_showing: bool,
    dark: Option<bool>,
    subtitle: Rid,
    transcript: Transcript,
    conversation: Rid,
    chat: Rid,
    column: Rid,
    composer: Composer,
    pub requests: Requests,
    pub side_chat: SideChat,
    turn: Turn,
    pub workspace: Workspace,
    pub forms: Forms,
    pub pull_request: PullRequestSheet,
    pub palette: Palette,
    pub usage_details: UsageDetails,
    pub icon_editor: IconEditor,
    menu: std::cell::Cell<Rid>,
    pub menu_anchor: Rid,
    environment: String,
    thread: Option<String>,
}

impl Ui {
    pub fn new(prefs: Prefs) -> Result<Self, &'static str> {
        let actions = Actions::default();
        let mut flags = R_WINDOW_HIDDEN as u32;
        if prefs.theme_look.is_glass() && prefs.glass_backdrop == GlassBackdrop::Desktop {
            flags |= R_WINDOW_TRANSPARENT as u32;
        }
        let window = unsafe { Rwindow_create(c"Domovoi Raven".as_ptr(), 1060, 770, flags) };
        if window == R_INVALID_ID {
            return Err("could not create the Raven window");
        }
        let root = panel(R_WIDGET_VBOX, 0.0);
        unsafe {
            Rwindow_set_content(window, root);
            Rwindow_set_min_size(window, 760, 550);
            Rwindow_set_tab_navigation(window, 1);
            // SAFETY: Ui owns the Rc for as long as it uses the window. Raven's
            // event hook only queues work and does not retain this pointer.
            Rwindow_set_event_hook(
                window,
                Some(window_event),
                Rc::as_ptr(&actions).cast_mut().cast(),
            );
        }
        let body = fill(root, unsafe { Rwidget_create(R_WIDGET_SPLITTER) });
        unsafe {
            Rsplitter_set_orientation(body, R_HORIZONTAL);
            Rsplitter_set_min_pane_size(body, SIDEBAR_MIN);
            Rwidget_set_name(body, c"sidebar-splitter".as_ptr());
        }
        let sidebar = Sidebar::new(body, &actions);
        visible(sidebar.root, prefs.show_sidebar);
        let connection = Connections::new(
            sidebar.connection_panel,
            sidebar.connection_status,
            &actions,
        );

        let main = fill(body, panel(R_WIDGET_VBOX, 0.0));
        let toolbar_surface = add(main, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(toolbar_surface, "toolbar");
        unsafe {
            Rwidget_set_name(toolbar_surface, c"chat-toolbar-surface".as_ptr());
            Rborder_set_padding(toolbar_surface, CHAT_GUTTER, 7.0, CHAT_GUTTER, 7.0);
            Rwidget_set_min_size(toolbar_surface, 0.0, 46.0);
        }
        let toolbar = add(toolbar_surface, panel(R_WIDGET_HBOX, 6.0));
        unsafe { Rwidget_set_accessible_role(toolbar, R_ROLE_TOOLBAR) };
        let toggle = icon_button(
            toolbar,
            "sidebar-toggle",
            "panel-left",
            28.0,
            28.0,
            &actions,
            Action::ToggleSidebar,
            "Toggle sidebar",
            "icon-btn",
        );
        unsafe { Rslot_set_valign(toggle, R_VALIGN_CENTER) };

        let global_header = fill(toolbar, panel(R_WIDGET_HBOX, 8.0));
        unsafe {
            Rwidget_set_name(global_header, c"global-pane-header".as_ptr());
            Rslot_set_valign(global_header, R_VALIGN_CENTER);
        }
        let back_btn = add(
            global_header,
            empty_button(R_BUTTON_DEFAULT, &actions, |_| Action::OpenPane(Pane::Chat)),
        );
        class(back_btn, "chip");
        unsafe {
            Rwidget_set_name(back_btn, c"global-header-back".as_ptr());
            Rwidget_set_tooltip(back_btn, c"Back to conversation".as_ptr());
            Rwidget_set_accessible_name(back_btn, c"Back to conversation".as_ptr());
            Rslot_set_valign(back_btn, R_VALIGN_CENTER);
        }
        let back_row = add(back_btn, panel(R_WIDGET_HBOX, 4.0));
        let back_icon = icon(back_row, "chevron-left", 14.0);
        let back_label = add(back_row, label("Back", 12.5, false));
        unsafe {
            Rlabel_set_wrap(back_label, 0);
            Rslot_set_valign(back_icon, R_VALIGN_CENTER);
            Rslot_set_valign(back_label, R_VALIGN_CENTER);
        }
        let global_title = fill(global_header, label("", 14.5, true));
        unsafe {
            Rwidget_set_accessible_role(global_title, R_ROLE_HEADING);
            Rlabel_set_wrap(global_title, 0);
            Rslot_set_valign(global_title, R_VALIGN_CENTER);
        }
        visible(global_header, false);

        let thread_header = fill(toolbar, panel(R_WIDGET_HBOX, 6.0));
        unsafe {
            Rwidget_set_name(thread_header, c"thread-pane-header".as_ptr());
            Rslot_set_valign(thread_header, R_VALIGN_CENTER);
        }
        let header_icon = IconTile::sized(thread_header, 20.0);
        unsafe {
            Rwidget_set_size(header_icon.root, 20.0, 20.0);
            Rslot_set_valign(header_icon.root, R_VALIGN_CENTER);
            Rwidget_set_accessible_hidden(header_icon.root, 1);
        }
        visible(header_icon.root, false);
        let identity = fill(thread_header, panel(R_WIDGET_VBOX, 0.0));
        let title = add(identity, label("Choose a server", 14.5, true));
        let subtitle = add(identity, label("", 11.5, false));
        class(subtitle, "meta");
        unsafe {
            Rwidget_set_accessible_role(title, R_ROLE_HEADING);
            Rlabel_set_wrap(title, 0);
            Rlabel_set_wrap(subtitle, 0);
        }
        visible(subtitle, false);
        unsafe { Rslot_set_valign(identity, R_VALIGN_CENTER) };
        let segmented = add(thread_header, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(segmented, "segmented");
        unsafe {
            Rborder_set_padding(segmented, 2.0, 2.0, 2.0, 2.0);
            Rslot_set_valign(segmented, R_VALIGN_CENTER);
        }
        outline_from_theme(segmented, 1.0);
        let segment_row = add(segmented, panel(R_WIDGET_HBOX, 2.0));
        let tabs = [
            (Pane::Chat, "pane-chat", "message-square", "Chat"),
            (
                Pane::Bot,
                "pane-bot",
                "bot",
                "What the bot does, plans and remembers",
            ),
            (Pane::Diff, "pane-changes", "diff", "Changes"),
            (Pane::Artifacts, "pane-artifacts", "layers", "Artifacts"),
            (Pane::Agents, "pane-agents", "list-tree", "Tasks"),
            (Pane::Terminal, "pane-terminal", "terminal", "Terminal"),
            (
                Pane::HostTerminals,
                "pane-host-terminals",
                "server",
                "Terminals",
            ),
            (Pane::Files, "pane-files", "folder", "Files"),
            (Pane::Git, "pane-git", "git-branch", "Git"),
        ]
        .map(|(pane, name, glyph, tooltip)| {
            let button = icon_button(
                segment_row,
                name,
                glyph,
                26.0,
                26.0,
                &actions,
                Action::OpenPane(pane),
                tooltip,
                "segment",
            );
            unsafe { Rslot_set_valign(button, R_VALIGN_CENTER) };
            (pane, button)
        });
        let divider = add(thread_header, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(divider, "divider");
        unsafe {
            Rwidget_set_size(divider, 1.0, 20.0);
            Rslot_set_valign(divider, R_VALIGN_CENTER);
            Rwidget_set_accessible_hidden(divider, 1);
        }
        let find_button = icon_button(
            thread_header,
            "header-find",
            "search",
            28.0,
            28.0,
            &actions,
            Action::OpenFind,
            "Find in conversation (⌘F)",
            "icon-btn",
        );
        unsafe { Rslot_set_valign(find_button, R_VALIGN_CENTER) };

        let find_bar = panel(R_WIDGET_HBOX, TIGHT);
        let find = fill(find_bar, input("Find in conversation", ""));
        on_input(find, &actions, Action::FindChanged);
        unsafe { Rwidget_set_name(find, c"thread-find".as_ptr()) };
        let find_count = add(find_bar, label("", 12.0, false));
        class(find_count, "meta");
        for (text, event) in [
            ("Previous", Event::FindNext { forward: false }),
            ("Next", Event::FindNext { forward: true }),
            ("Close", Event::CloseFind),
        ] {
            let control = add(
                find_bar,
                button(text, R_BUTTON_FLAT, &actions, Action::core(event)),
            );
            class(control, "link-action");
        }
        visible(find_bar, false);

        let plan_pill = add(
            thread_header,
            button("Plan mode", R_BUTTON_DEFAULT, &actions, Action::Noop),
        );
        class(plan_pill, "plan-pill");
        unsafe {
            Rwidget_set_name(plan_pill, c"header-plan-pill".as_ptr());
            Rwidget_set_tooltip(
                plan_pill,
                c"Plan mode active — toggle in the composer below (⇧⇥)".as_ptr(),
            );
            Rslot_set_valign(plan_pill, R_VALIGN_CENTER);
        }
        visible(plan_pill, false);

        let context_box = add(
            thread_header,
            empty_button(R_BUTTON_DEFAULT, &actions, |_| Action::UsageDetails),
        );
        class(context_box, "chip");
        unsafe {
            Rwidget_set_name(context_box, c"header-context-pill".as_ptr());
            Rslot_set_valign(context_box, R_VALIGN_CENTER);
        }
        let context_row = add(context_box, panel(R_WIDGET_HBOX, 5.0));
        let context_dot = add(context_row, label("●", 9.0, false));
        let context_label = add(context_row, label("", 11.5, false));
        class(context_label, "meta");
        unsafe {
            Rlabel_set_wrap(context_dot, 0);
            Rlabel_set_wrap(context_label, 0);
            Rslot_set_valign(context_dot, R_VALIGN_CENTER);
            Rslot_set_valign(context_label, R_VALIGN_CENTER);
        }
        visible(context_box, false);

        let thread_actions = add(
            thread_header,
            empty_button(R_BUTTON_DEFAULT, &actions, |anchor| {
                Action::AnchoredMenu(anchor, Box::new(Action::ThreadActions))
            }),
        );
        class(thread_actions, "icon-btn");
        unsafe {
            Rwidget_set_size(thread_actions, 28.0, 28.0);
            Rwidget_set_name(thread_actions, c"thread-actions".as_ptr());
            Rwidget_set_tooltip(thread_actions, c"Conversation actions".as_ptr());
            Rwidget_set_accessible_name(thread_actions, c"Conversation actions".as_ptr());
            Rslot_set_valign(thread_actions, R_VALIGN_CENTER);
        }
        let actions_glyph = icon(thread_actions, "ellipsis", 16.0);
        unsafe {
            Rslot_set_halign(actions_glyph, R_HALIGN_CENTER);
            Rslot_set_valign(actions_glyph, R_VALIGN_CENTER);
        }

        let banner = add(main, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(banner, "notice");
        unsafe {
            Rwidget_set_name(banner, c"notice-banner".as_ptr());
            Rborder_set_padding(banner, 12.0, 8.0, 12.0, 8.0);
            Rslot_set_padding(banner, CHAT_GUTTER, 6.0, CHAT_GUTTER, 0.0);
        }
        outline_from_theme(banner, 1.0);
        let banner_row = add(banner, panel(R_WIDGET_HBOX, 8.0));
        let banner_icon = icon(banner_row, "info", 14.0);
        let banner_message = fill(banner_row, label("", 12.5, false));
        class(banner_message, "notice-text");
        unsafe {
            Rlabel_set_wrap(banner_message, 1);
            Rslot_set_valign(banner_icon, R_VALIGN_CENTER);
            Rslot_set_valign(banner_message, R_VALIGN_CENTER);
        }
        let retry = add(
            banner_row,
            button("Retry", R_BUTTON_DEFAULT, &actions, Action::RetryStore),
        );
        class(retry, "btn-secondary btn-pill");
        unsafe { Rslot_set_valign(retry, R_VALIGN_CENTER) };
        visible(retry, false);
        let banner_dismiss = icon_button(
            banner_row,
            "notice-dismiss",
            "x",
            24.0,
            24.0,
            &actions,
            Action::DismissNotice,
            "Dismiss notice",
            "icon-btn",
        );
        unsafe { Rslot_set_valign(banner_dismiss, R_VALIGN_CENTER) };
        visible(banner, false);

        let machine = add(main, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(machine, "notice");
        name(machine, "machine-warning");
        unsafe {
            Rborder_set_padding(machine, 12.0, 8.0, 12.0, 8.0);
            Rslot_set_padding(machine, CHAT_GUTTER, 6.0, CHAT_GUTTER, 0.0);
        }
        outline_from_theme(machine, 1.0);
        let machine_row = add(machine, panel(R_WIDGET_HBOX, 8.0));
        let machine_icon = icon(machine_row, "triangle-alert", 14.0);
        let machine_message = fill(machine_row, label("", 12.5, false));
        class(machine_message, "notice-text");
        let machine_hide = add(
            machine_row,
            button(
                "Hide",
                R_BUTTON_DEFAULT,
                &actions,
                Action::core(Event::HideMachineWarning),
            ),
        );
        class(machine_hide, "btn-secondary btn-pill");
        name(machine_hide, "machine-warning-hide");
        unsafe {
            Rlabel_set_wrap(machine_message, 1);
            Rslot_set_valign(machine_icon, R_VALIGN_CENTER);
            Rslot_set_valign(machine_message, R_VALIGN_CENTER);
            Rslot_set_valign(machine_hide, R_VALIGN_CENTER);
        }
        visible(machine, false);

        let bot_note = BotNote::new(main);
        let detected_ws = add(main, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(detected_ws, "notice");
        unsafe {
            Rwidget_set_name(detected_ws, c"detected-workspace-chip".as_ptr());
            Rborder_set_padding(detected_ws, 12.0, 6.0, 12.0, 6.0);
            Rslot_set_padding(detected_ws, CHAT_GUTTER, 4.0, CHAT_GUTTER, 4.0);
        }
        outline_from_theme(detected_ws, 1.0);
        let detected_row = add(detected_ws, panel(R_WIDGET_HBOX, 8.0));
        let detected_ws_label = fill(detected_row, note(detected_row, "", "row-title"));
        // The thread and folder the strip is about, as last drawn: its buttons read them when clicked.
        let detected_target = Rc::new(RefCell::new((String::new(), String::new())));
        let target = Rc::clone(&detected_target);
        let detected_ws_switch = add(
            detected_row,
            action_button("Switch", R_BUTTON_PRIMARY, &actions, move |_| {
                let (thread_id, path) = target.borrow().clone();
                Action::core(Event::SwitchToDetectedWorkspace { thread_id, path })
            }),
        );
        class(detected_ws_switch, "btn-primary");
        let target = Rc::clone(&detected_target);
        let detected_ws_dismiss = add(
            detected_row,
            action_button("Dismiss", R_BUTTON_DEFAULT, &actions, move |_| {
                let thread_id = target.borrow().0.clone();
                Action::core(Event::DismissDetectedWorkspace { thread_id })
            }),
        );
        class(detected_ws_dismiss, "btn-secondary");
        unsafe {
            Rslot_set_valign(detected_ws_label, R_VALIGN_CENTER);
            Rslot_set_valign(detected_ws_switch, R_VALIGN_CENTER);
            Rslot_set_valign(detected_ws_dismiss, R_VALIGN_CENTER);
        }
        visible(detected_ws, false);

        let toast = add(main, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(toast, "notice");
        unsafe {
            Rwidget_set_name(toast, c"notice-toast".as_ptr());
            Rborder_set_padding(toast, 12.0, 8.0, 12.0, 8.0);
            Rslot_set_padding(toast, CHAT_GUTTER, 6.0, CHAT_GUTTER, 0.0);
        }
        outline_from_theme(toast, 1.0);
        let toast_row = add(toast, panel(R_WIDGET_HBOX, 8.0));
        let toast_icon = icon(toast_row, "info", 14.0);
        let toast_message = fill(toast_row, label("", 12.5, false));
        class(toast_message, "notice-text");
        unsafe {
            Rslot_set_valign(toast_icon, R_VALIGN_CENTER);
            Rslot_set_valign(toast_message, R_VALIGN_CENTER);
        }
        let toast_action = add(
            toast_row,
            button(
                "",
                R_BUTTON_DEFAULT,
                &actions,
                Action::core(Event::ToastAction),
            ),
        );
        class(toast_action, "btn-secondary btn-pill");
        unsafe { Rslot_set_valign(toast_action, R_VALIGN_CENTER) };
        visible(toast_action, false);
        let toast_dismiss = icon_button(
            toast_row,
            "toast-dismiss",
            "x",
            24.0,
            24.0,
            &actions,
            Action::core(Event::DismissToast),
            "Dismiss",
            "icon-btn",
        );
        unsafe { Rslot_set_valign(toast_dismiss, R_VALIGN_CENTER) };
        visible(toast, false);

        let conversation = fill(main, panel(R_WIDGET_HBOX, 8.0));
        padding(conversation, CHAT_GUTTER, 8.0);
        let chat = fill(conversation, panel(R_WIDGET_VBOX, 0.0));
        let column = centered_column(chat, panel(R_WIDGET_VBOX, GAP));
        unsafe { Rslot_set_fill(column, 1.0) };
        add(column, find_bar);
        let hero_top = add(column, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        unsafe { Rslot_set_fill(hero_top, 1.0) };
        visible(hero_top, false);
        let transcript = Transcript::new(column, &actions, false);
        let turn = Turn::new(column);
        let requests = Requests::new(column);

        let hero = add(column, panel(R_WIDGET_VBOX, 10.0));
        unsafe {
            Rwidget_set_size(hero, 680.0, -1.0);
            Rslot_set_halign(hero, R_HALIGN_CENTER);
            Rwidget_set_name(hero, c"new-thread-hero".as_ptr());
            Rwidget_set_transition(hero, R_TRANSITION_FADE, 0.0);
        }
        let hero_icon = IconTile::sized(hero, 46.0);
        unsafe {
            Rwidget_set_size(hero_icon.root, 46.0, 46.0);
            Rslot_set_halign(hero_icon.root, R_HALIGN_CENTER);
        }
        visible(hero_icon.root, false);
        let hero_title = add(hero, label("What should we build?", 21.0, true));
        class(hero_title, "hero-title");
        unsafe {
            Rlabel_set_text_align(hero_title, R_TEXT_ALIGN_CENTER);
            Rlabel_set_wrap(hero_title, 1);
            Rwidget_set_accessible_role(hero_title, R_ROLE_HEADING);
        }
        let hero_helper = add(hero, label(HERO_HELPER, 13.0, false));
        class(hero_helper, "hero-helper");
        unsafe {
            Rlabel_set_text_align(hero_helper, R_TEXT_ALIGN_CENTER);
            Rlabel_set_wrap(hero_helper, 1);
        }
        let hero_issue_row = add(hero, panel(R_WIDGET_HBOX, 0.0));
        let hero_issue = add(
            hero_issue_row,
            empty_button(R_BUTTON_DEFAULT, &actions, |_| Action::AttachIssue),
        );
        class(hero_issue, "chip");
        unsafe {
            Rwidget_set_tooltip(hero_issue, c"Attach an issue to this thread".as_ptr());
            Rwidget_set_accessible_name(hero_issue, c"Attach issue".as_ptr());
        }
        let issue_row = add(hero_issue, panel(R_WIDGET_HBOX, 4.0));
        let issue_icon = icon(issue_row, "hash", 12.0);
        unsafe { Rslot_set_valign(issue_icon, R_VALIGN_CENTER) };
        let issue_label = add(issue_row, label("Attach issue", 12.0, false));
        unsafe {
            Rlabel_set_wrap(issue_label, 0);
            Rslot_set_valign(issue_label, R_VALIGN_CENTER);
        }
        visible(hero_issue, false);
        visible(hero, false);
        let hero_bottom = add(column, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        unsafe { Rslot_set_fill(hero_bottom, 1.0) };
        visible(hero_bottom, false);

        let composer = Composer::new(column, &actions);
        let side_chat = SideChat::new(conversation, &actions);
        let workspace = Workspace::new(
            main,
            conversation,
            tabs,
            (thread_header, global_header, global_title),
            &actions,
        );
        unsafe { Rwindow_show(window) };
        Ok(Self {
            window,
            actions,
            connection,
            banner,
            banner_message,
            machine,
            machine_message,
            bot_note,
            detected_ws,
            detected_ws_label,
            detected_target,
            bot_dialogs: BotDialogs::default(),
            retry_store: retry,
            toast,
            toast_message,
            toast_action,
            body,
            sidebar,
            main,
            prefs,
            body_width: 0.0,
            find_bar,
            find,
            find_count,
            title,
            full_title: String::new(),
            title_width: 0.0,
            full_subtitle: String::new(),
            subtitle_width: 0.0,
            toolbar_surface,
            header_icon,
            header_project: None,
            context_box,
            context_dot,
            plan_pill,
            context_label,
            hero,
            hero_icon,
            hero_helper,
            hero_title,
            hero_issue,
            hero_issue_label: issue_label,
            hero_top,
            hero_bottom,
            hero_project: None,
            hero_showing: false,
            dark: None,
            subtitle,
            transcript,
            conversation,
            chat,
            column,
            composer,
            requests,
            side_chat,
            turn,
            workspace,
            forms: Forms::default(),
            pull_request: PullRequestSheet::default(),
            palette: Palette::default(),
            usage_details: UsageDetails::default(),
            icon_editor: IconEditor::default(),
            menu: std::cell::Cell::new(R_INVALID_ID),
            menu_anchor: R_INVALID_ID,
            environment: String::new(),
            thread: None,
        })
    }

    pub fn suggestion_index(&self) -> Option<i32> {
        (unsafe { Rwidget_get_visibility(self.composer.suggestions) } == R_VISIBLE)
            .then_some(self.composer.highlight as i32)
    }

    pub fn move_suggestion(&mut self, delta: i32) {
        let composer = &mut self.composer;
        if composer.choices.is_empty() {
            return;
        }
        composer.highlight =
            (composer.highlight as i32 + delta).rem_euclid(composer.choices.len() as i32) as usize;
        composer.show_suggestions(&self.actions);
    }

    pub fn dismiss_suggestions(&self) {
        visible(self.composer.suggestions, false);
    }

    pub fn search_query(&self) -> String {
        input_text(self.sidebar.search)
    }
    pub fn prefetch_project_icons(&mut self, mut send: impl FnMut(IconRequest<'_>) -> bool) {
        self.icon_editor.prefetch(&mut send);
        self.workspace.prefetch_icons(&mut send);
        self.sidebar.prefetch_icons(send);
    }

    pub fn project_icon_result(&mut self, url: &str, bytes: Option<&[u8]>) -> bool {
        let editor = self.icon_editor.image_result(url, bytes);
        let workspace = self.workspace.icon_result(url, bytes);
        self.sidebar.icon_result(url, bytes) || workspace || editor
    }

    pub fn focus_sidebar_search(&mut self) {
        if !self.prefs.show_sidebar {
            self.toggle_sidebar();
        }
        unsafe { Rwidget_focus(self.sidebar.search) };
    }

    pub fn set_glass(&mut self, glass: bool) {
        for surface in [self.sidebar.root, self.toolbar_surface] {
            material(surface, glass, R_MATERIAL_FROSTED_GLASS);
        }
        self.composer.set_glass(glass);
        self.transcript.set_glass(glass);
        self.side_chat.set_glass(glass);
    }

    pub fn apply_backdrop(&self, look: ThemeLook, backdrop: GlassBackdrop, glass_enabled: bool) {
        unsafe {
            if look.is_glass() && glass_enabled && backdrop == GlassBackdrop::Desktop {
                if Rwindow_set_backdrop(self.window, R_BACKDROP_BLUR) == 0 {
                    let _ = Rwindow_set_backdrop(self.window, R_BACKDROP_TRANSPARENT);
                }
            } else {
                let _ = Rwindow_set_backdrop(self.window, R_BACKDROP_NONE);
            }
            Rwindow_request_redraw(self.window);
        }
    }

    pub fn prefs(&self) -> &Prefs {
        &self.prefs
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.prefs.appearance = appearance;
        self.prefs.save(super::IDENTITY);
    }

    pub fn set_theme_look(&mut self, look: ThemeLook) {
        self.prefs.theme_look = look;
        self.prefs.save(super::IDENTITY);
    }

    /// Finished turns keep their work open, or fold it.
    pub fn set_keep_work_open(&mut self, keep: bool) {
        self.prefs.keep_work_open = keep;
        self.prefs.save(super::IDENTITY);
        self.apply_reading_prefs();
    }

    pub fn set_follow_output(&mut self, follow: bool) {
        self.prefs.follow_output = follow;
        self.prefs.save(super::IDENTITY);
        self.apply_reading_prefs();
    }

    pub fn set_wide_column(&mut self, wide: bool) {
        self.prefs.wide_column = wide;
        self.prefs.save(super::IDENTITY);
        self.apply_reading_prefs();
    }

    pub fn apply_reading_prefs(&mut self) {
        let width = if self.prefs.wide_column {
            WIDE_CHAT_WIDTH
        } else {
            CHAT_WIDTH
        };
        unsafe { Rwidget_set_size(self.column, width, -1.0) };
        let keep = self.prefs.keep_work_open;
        self.transcript.set_keep_work_open(keep);
        self.side_chat.transcript.set_keep_work_open(keep);
        let follow = self.prefs.follow_output;
        self.transcript.set_follow_output(follow);
        self.side_chat.transcript.set_follow_output(follow);
    }

    pub fn set_glass_backdrop(&mut self, backdrop: GlassBackdrop) {
        self.prefs.glass_backdrop = backdrop;
        self.prefs.save(super::IDENTITY);
    }

    pub fn is_working(&self) -> bool {
        self.transcript.is_working() || self.side_chat.transcript.is_working()
    }

    pub fn advance_working_animation(&mut self) {
        self.transcript.advance_working_animation();
        self.side_chat.transcript.advance_working_animation();
    }

    pub fn add_thumbnail(&mut self, name: &str, bytes: &[u8]) {
        let texture = media::create_texture(bytes);
        if let Some(previous) = self.composer.thumbnails.insert(name.to_owned(), texture) {
            if previous != R_INVALID_ID && previous != texture {
                unsafe { Rtexture_destroy(previous) };
            }
        }
        self.composer.thumbnails_dirty = true;
    }

    pub fn image_loaded(&mut self, url: &str, bytes: Option<&[u8]>) {
        if let Some(bytes) = bytes {
            self.transcript.image_loaded(url, bytes);
            self.side_chat.transcript.image_loaded(url, bytes);
        } else {
            self.transcript.image_failed(url);
            self.side_chat.transcript.image_failed(url);
        }
    }

    pub fn focus_composer(&self) {
        unsafe { Rwidget_focus(self.composer.editor) };
    }

    pub fn open_chip_panel(&mut self, kind: ChipPanel, rows: Vec<PanelRow>) {
        let actions = self.action_queue();
        let dark = self.dark.unwrap_or(true);
        self.composer
            .open_panel(kind, rows, &actions, self.sidebar.icons_mut(), dark);
    }

    pub fn close_chip_panel(&mut self) {
        self.composer.close_panel();
    }

    pub fn panel_open(&self) -> Option<ChipPanel> {
        self.composer.panel_open()
    }

    pub fn panel_highlight(&self) -> usize {
        self.composer.panel_highlight()
    }

    pub fn panel_row_count(&self) -> usize {
        self.composer.panel_row_count()
    }

    pub fn panel_row_label(&self, index: usize) -> Option<String> {
        self.composer.panel_row_label(index)
    }

    pub fn panel_action(&mut self, index: usize) -> Option<Action> {
        self.composer.take_panel_action(index)
    }

    /// Lists the hidden projects in the open project panel.
    pub fn reveal_hidden_projects(&mut self) {
        let actions = self.action_queue();
        let dark = self.dark.unwrap_or(true);
        if let Some(state) = &mut self.composer.panel_state {
            state.revealed = true;
        }
        self.composer
            .rebuild_panel(None, &actions, self.sidebar.icons_mut(), dark);
    }

    pub fn panel_query_text(&self) -> String {
        input_text(self.composer.panel_search)
    }

    pub fn set_panel_query(&mut self, query: &str) {
        let actions = self.action_queue();
        let dark = self.dark.unwrap_or(true);
        self.composer
            .rebuild_panel(Some(query), &actions, self.sidebar.icons_mut(), dark);
    }

    pub fn move_panel(&mut self, delta: i32) {
        let actions = self.action_queue();
        let dark = self.dark.unwrap_or(true);
        self.composer
            .move_panel(delta, &actions, self.sidebar.icons_mut(), dark);
    }

    pub fn refresh_sidebar_search(&self) {
        self.sidebar.refresh_clear();
    }

    /// Redraws the list with the highlight moved.
    pub fn move_search_highlight(&mut self, delta: i32, view: &SidebarView, dark: bool) {
        if self.sidebar.move_highlight(delta) {
            self.sidebar.update(view, false, dark, &self.actions);
        }
    }

    pub fn highlighted_search(&self, first: bool) -> Option<Action> {
        self.sidebar.highlighted(first)
    }

    pub fn clear_sidebar_search(&self) {
        set_input(self.sidebar.search, "");
        self.refresh_sidebar_search();
        unsafe { Rwidget_focus(self.sidebar.search) };
    }

    pub fn find_query(&self) -> String {
        input_text(self.find)
    }

    pub fn find_blocks_side_chat(&self) -> bool {
        width(self.conversation) < 805.0
            && unsafe { Rwidget_get_visibility(self.find_bar) } == R_VISIBLE
    }

    pub fn focus_find(&self) {
        if width(self.conversation) < 805.0 {
            self.side_chat.set_visible(false);
            visible(self.chat, true);
        }
        visible(self.find_bar, true);
        unsafe { Rwidget_focus(self.find) };
    }

    pub fn transcript(&mut self, side: bool) -> &mut Transcript {
        if side {
            &mut self.side_chat.transcript
        } else {
            &mut self.transcript
        }
    }

    pub fn selection(&self, id: &str) -> String {
        self.transcript.selection(id)
    }

    pub fn edit_dialog(&self, title: &'static str, initial: &str, edit: TextEdit) {
        let dialog = panel(R_WIDGET_VBOX, 8.0);
        padding(dialog, 16.0, 12.0);
        unsafe { Rwidget_set_min_size(dialog, 340.0, 0.0) };
        add(dialog, label(title, 17.0, true));
        let field = add(dialog, input(title, initial));
        let commit = Action::CommitEdit {
            dialog,
            input: field,
            edit,
        };
        on_commit(field, &self.actions, commit.clone());
        let buttons = add(dialog, panel(R_WIDGET_HBOX, 6.0));
        add(
            buttons,
            button(
                "Cancel",
                R_BUTTON_FLAT,
                &self.actions,
                Action::CloseDialog(dialog),
            ),
        );
        add(
            buttons,
            button("Save", R_BUTTON_PRIMARY, &self.actions, commit),
        );
        unsafe {
            Rdialog_open(self.window, dialog, None, std::ptr::null_mut());
            Rwidget_focus(field);
        }
    }

    fn layout_sidebar(&mut self) {
        let width = width(self.body);
        if width <= 0.0 || width == self.body_width {
            return;
        }
        self.body_width = width;
        let sidebar = self
            .prefs
            .sidebar_width
            .min((width - 480.0).max(SIDEBAR_MIN));
        unsafe {
            Rslot_set_fill(self.sidebar.root, sidebar);
            Rslot_set_fill(self.main, (width - sidebar).max(1.0));
        }
    }

    pub fn toggle_sidebar(&mut self) {
        self.prefs.show_sidebar = !self.prefs.show_sidebar;
        visible(self.sidebar.root, self.prefs.show_sidebar);
        self.prefs.save(super::IDENTITY);
    }

    pub fn sidebar_resized(&mut self) {
        let width = width(self.sidebar.root);
        self.prefs.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        self.prefs.save(super::IDENTITY);
        self.body_width = 0.0;
        self.layout_sidebar();
        self.connection.fit(self.sidebar.footer_available());
    }

    #[cfg(debug_assertions)]
    pub fn set_sidebar_width_for_fixture(&mut self, width: f32) {
        self.prefs.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        self.body_width = 0.0;
        self.layout_sidebar();
        self.connection.fit(self.sidebar.footer_available());
    }

    pub fn menu(&self, entries: Vec<(String, Action)>) {
        self.checked_menu(entries, &[]);
    }

    pub fn sidebar_grouping(&self, sidebar: &SidebarView) {
        let by_project = sidebar.grouping == "project";
        let mut entries = vec![
            (
                "Status".into(),
                Action::core(Event::SetSidebarGrouping {
                    grouping: "status".into(),
                }),
            ),
            (
                "Project".into(),
                Action::core(Event::SetSidebarGrouping {
                    grouping: "project".into(),
                }),
            ),
            ("Unread only".into(), Action::SidebarUnread),
        ];
        let mut checks = vec![!by_project, by_project, sidebar.unread_only];
        if sidebar.hidden_project_count > 0 || sidebar.show_hidden_projects {
            entries.push((
                format!("Show hidden projects ({})", sidebar.hidden_project_count),
                Action::core(Event::SetShowHiddenProjects {
                    show: !sidebar.show_hidden_projects,
                }),
            ));
            checks.push(sidebar.show_hidden_projects);
        }
        self.checked_menu(entries, &checks);
    }

    pub(super) fn checked_menu(&self, entries: Vec<(String, Action)>, checks: &[bool]) {
        menu(
            self.window,
            &self.menu,
            &self.actions,
            entries,
            self.menu_anchor,
            checks,
        );
    }

    pub fn clear_menu(&self) {
        let menu = self.menu.replace(R_INVALID_ID);
        if menu != R_INVALID_ID {
            unsafe {
                Rwindow_close_popups(self.window);
                Rwidget_destroy(menu);
            }
        }
    }

    pub fn actions(&self) -> Vec<Action> {
        std::mem::take(&mut *self.actions.borrow_mut())
    }

    pub fn action_queue(&self) -> Actions {
        self.actions.clone()
    }

    pub fn notice(&self, text: &str, can_retry: bool) {
        set_label(self.banner_message, text);
        visible(self.retry_store, can_retry);
        visible(self.banner, !text.is_empty());
    }

    pub fn toggle_connections(&mut self, view: &ConnectionView) {
        self.connection.expanded = !self.connection.expanded;
        self.connection.update(view, &self.actions);
    }

    pub fn retry_in(&mut self, seconds: u64) {
        self.connection.retry_in(seconds);
    }

    pub fn remote_link(&self) -> String {
        input_text(self.connection.pairing).trim().to_owned()
    }
    pub fn clear_pairing(&self) {
        set_input(self.connection.pairing, "");
    }
    pub fn server(&self, index: i32) -> Option<String> {
        usize::try_from(index - 1)
            .ok()
            .and_then(|index| self.connection.servers.get(index))
            .map(|(id, _)| id.clone())
    }
    pub fn draft(&self) -> String {
        editor_text(self.composer.editor)
    }
    /// Raven's accessibility value setter also edits the composer, without
    /// invoking the editor's typed-input callback.
    pub fn changed_draft(&self) -> Option<String> {
        (self.composer.showing
            && !editor_text_matches(self.composer.editor, &self.composer.sent_draft))
        .then(|| self.draft())
    }
    pub fn sent_draft(&mut self, draft: String) {
        self.composer.sent_draft = draft;
    }
    pub fn block_send(&self, blocked: bool, view: &ViewModel) {
        self.composer.availability(&view.composer, blocked);
    }
    pub fn focused(&self) -> bool {
        unsafe { Rwindow_is_active(self.window) != 0 }
    }

    pub fn update(&mut self, view: &ViewModel, changes: &Changes, sending: bool, dark: bool) {
        let appearance_changed = self.dark != Some(dark);
        if appearance_changed {
            self.dark = Some(dark);
            for input in [self.sidebar.search, self.find, self.composer.editor] {
                tint_placeholder(input, dark);
            }
            self.side_chat.update_placeholder(dark);
        }
        let environment_changed = self.environment != view.connection.active_environment_id;
        let switched = environment_changed
            || self.thread.as_deref() != view.thread.as_ref().map(|t| t.id.as_str());
        self.environment
            .clone_from(&view.connection.active_environment_id);
        self.thread = view.thread.as_ref().map(|page| page.id.clone());
        if changes.connection || environment_changed || appearance_changed {
            self.connection.update(&view.connection, &self.actions);
        }
        self.layout_sidebar();
        if switched || environment_changed {
            self.forms.close();
            self.forms.schedule_id = None;
            self.forms.schedule_draft = None;
            self.clear_menu();
        }
        if (switched || changes.composer)
            && view.composer.issue_picker.is_some()
            && self.forms.kind().is_none()
        {
            self.forms
                .show(FormKind::Issue, self.window, view, &self.actions);
        } else if view.composer.issue_picker.is_none() && self.forms.kind() == Some(FormKind::Issue)
        {
            self.forms.close();
        }
        self.forms.update(view, &self.actions);
        self.sidebar.show_clones(&view.clones, &self.actions);
        self.forms.layout();
        self.bot_dialogs
            .update(self.window, view, dark, &self.actions);
        if changes.sidebar || environment_changed || appearance_changed {
            self.sidebar
                .update(&view.sidebar, environment_changed, dark, &self.actions);
        }
        if switched || changes.thread_header {
            let find = view.thread.as_ref().and_then(|thread| thread.find.as_ref());
            visible(self.find_bar, find.is_some());
            if let Some(find) = find {
                if switched || unsafe { Rwindow_get_focused_widget(self.window) } != self.find {
                    set_input(self.find, &find.query);
                }
                set_label(
                    self.find_count,
                    &format!("{} of {}", find.active, find.total),
                );
            }
        }
        self.sidebar.layout(dark);
        self.connection.fit(self.sidebar.footer_available());
        if changes.connection {
            let warning = view.connection.machine_warning.as_ref();
            if let Some(warning) = warning {
                set_label(
                    self.machine_message,
                    &format!("{}. {}", warning.title, warning.detail),
                );
            }
            visible(self.machine, warning.is_some());
        }
        if changes.toast {
            if let Some(toast) = &view.toast {
                set_label(self.toast_message, &toast.message);
                unsafe {
                    Rbutton_set_text(self.toast_action, string(&toast.action_label).as_ptr())
                };
                visible(self.toast_action, !toast.action_label.is_empty());
            }
            visible(self.toast, view.toast.is_some());
        }

        let active_project = self.active_project(view);

        if switched || changes.thread_header || changes.composer || changes.connection {
            let project_title = active_project
                .as_ref()
                .map(|(title, _)| title.clone())
                .unwrap_or_default();
            let subtitle = match &view.thread {
                Some(thread) if thread.bot.is_some() => {
                    let bot = thread.bot.as_ref();
                    let parts = bot.map(|bot| [bot.header_line.as_str(), &bot.linked_project]);
                    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
                    parts.collect::<Vec<_>>().join(" · ")
                }
                Some(thread) => {
                    let provider = provider_display(&thread.provider_instance_id);
                    let model = if thread.model_label.is_empty() {
                        thread.model.as_str()
                    } else {
                        thread.model_label.as_str()
                    };
                    let project = if project_title.is_empty() {
                        thread.project_title.clone()
                    } else {
                        project_title
                    };
                    let mut parts = Vec::new();
                    let provider_part = if !provider.is_empty() && model.starts_with(&provider) {
                        String::new()
                    } else {
                        provider
                    };
                    let place = thread
                        .worktree_label
                        .clone()
                        .or_else(|| thread.branch.clone())
                        .unwrap_or_default();
                    for part in [
                        project,
                        place,
                        provider_part,
                        model.to_owned(),
                    ] {
                        if !part.is_empty() && parts.last().is_none_or(|last| last != &part) {
                            parts.push(part);
                        }
                    }
                    parts.join(" · ")
                }
                None if view.route == "new-thread" => {
                    let model = view
                        .composer
                        .selected_model
                        .as_ref()
                        .map(|model| model.label.clone())
                        .unwrap_or_default();
                    let mut parts = Vec::new();
                    for part in [project_title, model] {
                        if !part.is_empty() && parts.last().is_none_or(|last| last != &part) {
                            parts.push(part);
                        }
                    }
                    parts.join(" · ")
                }
                None if view.connection.state == "connected" => String::new(),
                None => String::new(),
            };
            let title = match &view.thread {
                Some(thread) => thread.title.as_str(),
                None if view.route == "new-thread" => "New Thread",
                None if view.connection.state == "connected" => "Choose a conversation",
                None => "Choose a server",
            };
            if self.full_title != title {
                self.full_title = title.into();
                self.title_width = -1.0;
                unsafe {
                    Rwidget_set_tooltip(self.title, string(title).as_ptr());
                    Rwidget_set_accessible_name(self.title, string(title).as_ptr());
                }
            }
            visible(self.subtitle, !subtitle.is_empty());
            if self.full_subtitle != subtitle {
                self.full_subtitle = subtitle;
                self.subtitle_width = -1.0;
                unsafe {
                    Rwidget_set_tooltip(self.subtitle, string(&self.full_subtitle).as_ptr());
                    Rwidget_set_accessible_name(
                        self.subtitle,
                        string(&self.full_subtitle).as_ptr(),
                    );
                }
            }
        }
        let title_width = width(self.title);
        if title_width != self.title_width {
            self.title_width = title_width;
            fit_title(self.title, &self.full_title, 14.5, true);
        }
        let subtitle_width = width(self.subtitle);
        if subtitle_width != self.subtitle_width {
            self.subtitle_width = subtitle_width;
            fit_title(self.subtitle, &self.full_subtitle, 11.0, false);
        }

        // Header project badge and context usage.
        let icon_source = active_project.as_ref().map(|(_, icon)| icon);
        let bot = view.thread.as_ref().and_then(|thread| thread.bot.as_ref());
        self.header_icon
            .update(icon_source, dark, self.sidebar.icons_mut());
        if let Some(bot) = bot {
            self.header_icon
                .show_bot(&bot.bot_look, bot.bot_paused, dark);
        }
        self.header_project = icon_source.cloned();
        visible(
            self.header_icon.root,
            active_project.is_some() && (view.thread.is_some() || view.route == "new-thread"),
        );
        visible(self.plan_pill, view.composer.interaction_mode == "plan");
        let usage = view
            .thread
            .as_ref()
            .and_then(|thread| thread.usage.as_ref());
        let context = usage.and_then(|usage| usage.context.as_ref());
        let fullest = usage.and_then(|usage| usage.fullest.as_ref());
        let balance = usage.and_then(|usage| usage.balance.as_ref());
        let text = match (context, fullest, balance) {
            (Some(context), _, _) if context.percent > 0 => format!("{}%", context.percent),
            (Some(context), _, _) => context.label.clone(),
            (None, Some(window), _) => format!("{} {}%", window.label, window.percent),
            (None, None, Some(balance)) if balance.observed && !balance.usable => {
                "Exhausted".into()
            }
            (None, None, Some(balance)) => balance
                .amounts
                .first()
                .map(|a| format!("{} {}", a.currency, a.total))
                .unwrap_or_else(|| "Balance".into()),
            (None, None, None) => String::new(),
        };
        visible(
            self.context_box,
            !text.is_empty() || usage.is_some_and(|usage| usage.can_inspect_context),
        );
        if let Some(usage) = usage {
            set_label(
                self.context_label,
                if text.is_empty() { "Context" } else { &text },
            );
            let alert = usage.limit_alert.as_str();
            let dot_color = if context.is_some_and(|context| context.critical) || alert == "danger"
            {
                (0.97, 0.32, 0.29)
            } else if context.is_some_and(|context| context.high) || alert == "caution" {
                (0.96, 0.62, 0.04)
            } else {
                (0.25, 0.73, 0.31)
            };
            let mut lines = Vec::new();
            if let Some(context) = context {
                lines.push(format!("{} {}", context.label, context.remaining_label));
                if !context.cache_hit_label.is_empty() {
                    lines.push(format!("Cache hit: {}", context.cache_hit_label));
                }
                if !context.cost.is_empty() {
                    lines.push(format!("Cost: {}", context.cost));
                }
            }
            if let Some(window) = fullest {
                lines.push(format!("{}: {}% used", window.label, window.percent));
            }
            if let Some(balance) = balance {
                if balance.observed && !balance.amounts.is_empty() {
                    let totals = balance
                        .amounts
                        .iter()
                        .map(|a| format!("{} {}", a.currency, a.total))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    lines.push(format!("{} balance: {totals}", balance.provider));
                } else if balance.observed && !balance.usable {
                    lines.push(format!("{} balance exhausted", balance.provider));
                } else if !balance.issue.is_empty() {
                    lines.push(balance.issue.clone());
                } else {
                    lines.push(format!("{} balance: not checked yet", balance.provider));
                }
            }
            let tip = lines.join("\n");
            unsafe {
                Rlabel_set_color(self.context_dot, dot_color.0, dot_color.1, dot_color.2, 1.0);
                Rwidget_set_tooltip(self.context_box, string(&tip).as_ptr());
            }
        }

        if switched || changes.thread_header {
            let requests = view
                .thread
                .as_ref()
                .map_or(&[] as &[_], |thread| &thread.pending_requests);
            let secrets = view
                .thread
                .as_ref()
                .map_or(&[] as &[_], |thread| &thread.secret_requests);
            self.requests
                .update(requests, switched, secrets, &self.actions);
            self.turn.update(
                view.thread.as_ref(),
                view.panel.pull_request_tab != domovoi_core::client::TabAvailability::Absent,
                switched,
                &self.actions,
            );
            self.pull_request.update(
                self.window,
                view.thread
                    .as_ref()
                    .and_then(|thread| thread.pull_request_sheet.as_ref()),
                &self.actions,
            );
        }

        let show = (view.thread.is_some() || view.route == "new-thread")
            && !view
                .thread
                .as_ref()
                .and_then(|thread| thread.machine_handoff.as_ref())
                .is_some_and(|handoff| handoff.locked);
        self.palette
            .update(self.window, view.palette.as_ref(), dark, &self.actions);
        self.usage_details.update(
            view.thread
                .as_ref()
                .and_then(|thread| thread.usage.as_ref()),
            &self.actions,
        );
        let empty_thread = view
            .thread
            .as_ref()
            .is_some_and(|thread| thread.items.is_empty() && !thread.loading);
        let welcome = bot.and_then(|bot| bot.welcome.as_ref());
        self.bot_note
            .update(view.thread.as_ref(), dark, &self.actions);
        if let Some(thread) = view.thread.as_ref()
            && let Some(detected) = thread.detected_workspace.as_ref()
        {
            set_label(
                self.detected_ws_label,
                &format!("Working in {}", detected.label),
            );
            *self.detected_target.borrow_mut() = (thread.id.clone(), detected.path.clone());
            visible(self.detected_ws, true);
        } else {
            visible(self.detected_ws, false);
        }
        let hero_mode = show && (view.route == "new-thread" || empty_thread);
        if hero_mode {
            let title = active_project.as_ref().map_or_else(
                || "What should we build?".to_owned(),
                |(project, _)| format!("What should we build in {project}?"),
            );
            set_label(self.hero_title, bot.map_or(&title, |bot| &bot.bot_name));
            let helper = match (bot, &view.thread) {
                (Some(_), _) if let Some(welcome) = welcome => bot_note::progress(welcome),
                (Some(_), Some(thread)) => {
                    format!("Runs on {}. Say hello to start.", thread.model_label)
                }
                _ => HERO_HELPER.to_owned(),
            };
            set_label(self.hero_helper, &helper);
            self.hero_icon
                .update(icon_source, dark, self.sidebar.icons_mut());
            if let Some(bot) = bot {
                self.hero_icon.show_bot(&bot.bot_look, bot.bot_paused, dark);
            }
            self.hero_project = icon_source.cloned();
            visible(self.hero_icon.root, icon_source.is_some());
            set_label(
                self.hero_issue_label,
                if view.composer.issue_reference_in_draft {
                    "Attach issue from draft"
                } else {
                    "Attach issue"
                },
            );
            visible(
                self.hero_issue,
                view.composer.issue_available && view.composer.issue_chip.is_none(),
            );
            let blocked = view.composer.issue_disabled_reason.as_deref();
            enabled(self.hero_issue, blocked.is_none());
            unsafe {
                Rwidget_set_tooltip(
                    self.hero_issue,
                    string(blocked.unwrap_or("Attach an issue to this thread")).as_ptr(),
                )
            };
        }
        if self.hero_showing != hero_mode {
            self.hero_showing = hero_mode;
            visible(self.hero, hero_mode);
            visible(self.hero_top, hero_mode);
            visible(self.hero_bottom, hero_mode);
            self.transcript.set_visible(!hero_mode);
            self.place_composer(hero_mode);
        }

        self.composer.update(
            &view.composer,
            &view.sidebar,
            active_project
                .as_ref()
                .map(|(title, icon)| (title.as_str(), icon)),
            self.sidebar.icons_mut(),
            dark,
            switched,
            show,
            sending,
            &self.actions,
        );
        let mut panel_icons = self.composer.panel_icon_sources();
        if let Some(icon) = &self.header_project {
            panel_icons.push(icon.clone());
        }
        if let Some(icon) = &self.hero_project {
            panel_icons.push(icon.clone());
        }
        self.sidebar.reconcile_icons(&panel_icons);
        self.workspace
            .update(view, changes, switched, environment_changed, dark);
        for event in self.icon_editor.update(view, dark, &self.actions) {
            self.actions.borrow_mut().push(Action::core(event));
        }
        let narrow_side_chat = view.side_chat.is_some() && width(self.conversation) < 805.0;
        let finding = unsafe { Rwidget_get_visibility(self.find_bar) } == R_VISIBLE;
        visible(self.chat, !narrow_side_chat || finding);
        self.side_chat.update(
            view.side_chat.as_ref(),
            switched || changes.side_chat,
            !narrow_side_chat || !finding,
            &self.actions,
        );
        self.composer.layout();
        self.transcript.set_diagrams(&view.diagrams, dark);
        self.side_chat.transcript.set_diagrams(&view.diagrams, dark);
        self.transcript
            .update(view.thread.as_ref(), switched, changes, &self.actions);
    }

    fn active_project(&self, view: &ViewModel) -> Option<(String, ProjectIconView)> {
        if let Some(thread) = &view.thread {
            let project = view
                .sidebar
                .projects
                .iter()
                .find(|project| project.id == thread.project_id)
                .or_else(|| {
                    (!thread.project_title.is_empty()).then(|| {
                        view.sidebar
                            .projects
                            .iter()
                            .find(|project| project.title == thread.project_title)
                    })?
                });
            let title = project
                .map(|project| project.title.clone())
                .filter(|title| !title.is_empty())
                .or_else(|| {
                    (!thread.project_title.is_empty()).then(|| thread.project_title.clone())
                })
                .unwrap_or_else(|| "Domovoi".to_owned());
            let icon = project
                .map(|project| project.icon.clone())
                .unwrap_or_else(|| {
                    let text: String = title
                        .chars()
                        .filter(|c| c.is_alphanumeric())
                        .take(2)
                        .collect();
                    ProjectIconView {
                        kind: "monogram".into(),
                        text: text.to_uppercase(),
                        color: "blue".into(),
                        ..Default::default()
                    }
                });
            return Some((title, icon));
        }
        let project = view
            .sidebar
            .selected_project_id
            .as_deref()
            .and_then(|id| {
                view.sidebar
                    .projects
                    .iter()
                    .find(|project| project.id == id)
            })
            .or_else(|| {
                view.sidebar
                    .projects
                    .iter()
                    .find(|project| !project.is_scratch)
            });
        project.map(|project| {
            let title = if project.title.is_empty() {
                "Domovoi".to_owned()
            } else {
                project.title.clone()
            };
            (title, project.icon.clone())
        })
    }

    fn place_composer(&self, hero: bool) {
        let target = if hero { self.hero } else { self.column };
        let current = unsafe { Rwidget_get_parent(self.composer.overlay) };
        if current == target {
            return;
        }
        let focus = unsafe { Rwindow_get_focused_widget(self.window) };
        unsafe {
            let index = Rwidget_get_child_count(target);
            Rwidget_insert_child(target, self.composer.overlay, index);
            if focus != R_INVALID_ID
                && Rwidget_is_valid(focus) != 0
                && Rwindow_get_focused_widget(self.window) != focus
            {
                Rwidget_focus(focus);
            }
        }
    }
}

fn provider_display(id: &str) -> String {
    match id.to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" => "Codex".into(),
        "claude" | "claudeagent" | "claude-code" | "claude-agent-acp" => "Claude".into(),
        "antigravity" => "Antigravity".into(),
        "opencode" => "OpenCode".into(),
        "pi" => "Pi".into(),
        "" => String::new(),
        _ => id.to_owned(),
    }
}

fn widget_name(widget: Rid) -> Option<String> {
    let name = unsafe { Rwidget_get_name(widget) };
    if name.is_null() {
        return None;
    }
    unsafe { std::ffi::CStr::from_ptr(name) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn move_inline_gallery_focus(mut widget: Rid, movement: FocusMove) -> bool {
    let mut control = None;
    let mut current = None;
    while widget != R_INVALID_ID && unsafe { Rwidget_is_valid(widget) } != 0 {
        if let Some(name) = widget_name(widget)
            && let Some(index) = name
                .strip_prefix("image-focus-")
                .and_then(|index| index.parse::<usize>().ok())
        {
            control = Some(widget);
            current = Some(index);
            break;
        }
        widget = unsafe { Rwidget_get_parent(widget) };
    }
    let (Some(control), Some(current)) = (control, current) else {
        return false;
    };
    let mut root = None;
    let mut parent = unsafe { Rwidget_get_parent(control) };
    while parent != R_INVALID_ID && unsafe { Rwidget_is_valid(parent) } != 0 {
        if let Some(name) = widget_name(parent)
            && name.starts_with("gallery-")
            && name != "gallery-viewer"
        {
            root = Some(parent);
            break;
        }
        parent = unsafe { Rwidget_get_parent(parent) };
    }
    let Some(root) = root else {
        return false;
    };
    let mut widgets = Vec::new();
    let mut rects = Vec::new();
    for index in 0..512 {
        let name = string(&format!("image-focus-{index}"));
        let candidate = unsafe { Rwidget_find(root, name.as_ptr()) };
        if candidate == R_INVALID_ID {
            break;
        }
        let (mut x, mut y, mut width, mut height) = (0.0, 0.0, 0.0, 0.0);
        unsafe { Rwidget_get_rect(candidate, &mut x, &mut y, &mut width, &mut height) };
        widgets.push(candidate);
        rects.push((x, y, width, height));
    }
    if current >= widgets.len() {
        return false;
    }
    let Some(next) = shortcuts::next_focus(&rects, current, movement) else {
        return true;
    };
    for (index, candidate) in widgets.iter().enumerate() {
        unsafe { Rwidget_set_focusable(*candidate, i32::from(index == next)) };
    }
    unsafe { Rwidget_focus(widgets[next]) };
    true
}

/// The keyboard is in a dialog, which the window's own commands leave alone.
fn in_dialog(window: Rid, mut widget: Rid) -> bool {
    let content = unsafe { Rwindow_get_content(window) };
    let focused = widget != R_INVALID_ID;
    while widget != R_INVALID_ID && widget != content {
        widget = unsafe { Rwidget_get_parent(widget) };
    }
    focused && widget != content
}

unsafe extern "C" fn window_event(window: Rid, event: *const REvent, context: *mut c_void) -> i32 {
    // SAFETY: Raven passes a live event and the context set by Ui::new.
    let event = unsafe { &*event };
    // Clicking into the search field opens its quick switcher.
    if event.type_ == R_EVENT_MOUSE_DOWN
        && event.button != R_MOUSE_RIGHT
        && event.target != R_INVALID_ID
    {
        let name = unsafe { Rwidget_get_name(event.target) };
        if !name.is_null() && unsafe { std::ffi::CStr::from_ptr(name) } == c"sidebar-search" {
            let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
            actions.borrow_mut().push(Action::SearchFocus(true));
        }
    }
    if event.type_ == R_EVENT_MOUSE_DOWN
        && event.button == R_MOUSE_RIGHT
        && event.target != R_INVALID_ID
        && unsafe { Rwidget_get_type(event.target) == R_WIDGET_LABEL }
    {
        let name = unsafe { Rwidget_get_name(event.target) };
        let selection = if !name.is_null()
            && let Ok(name) = unsafe { std::ffi::CStr::from_ptr(name) }.to_str()
            && let Some(id) = name.strip_prefix("quote-origin:")
        {
            let text = unsafe { Rlabel_get_selected_text(event.target) };
            if text.is_null() {
                None
            } else {
                let quote = unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy();
                let quote = domovoi_raven::markdown::plain_selection(&quote);
                (!quote.trim().is_empty()).then(|| (id.to_owned(), quote))
            }
        } else {
            None
        };
        if let Some((id, quote)) = selection {
            let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
            actions.borrow_mut().push(Action::QuoteMenu { id, quote });
            return 1;
        }
    }
    if event.type_ == R_EVENT_MOUSE_DOWN
        && event.button == R_MOUSE_RIGHT
        && event.target != R_INVALID_ID
    {
        let mut widget = event.target;
        while widget != R_INVALID_ID && unsafe { Rwidget_is_valid(widget) } != 0 {
            let name = unsafe { Rwidget_get_name(widget) };
            if !name.is_null()
                && let Ok(name) = unsafe { std::ffi::CStr::from_ptr(name) }.to_str()
            {
                let search_menu = if let Some(index) = name.strip_prefix("search-chip:") {
                    index.parse().ok().map(Action::SearchChipMenu)
                } else if let Some(id) = name.strip_prefix("search-saved:") {
                    Some(Action::SavedSearchMenu(id.to_owned()))
                } else {
                    name.strip_prefix("search-recent:")
                        .map(|query| Action::RecentSearchMenu(query.to_owned()))
                };
                if let Some(menu) = search_menu {
                    let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
                    actions
                        .borrow_mut()
                        .push(Action::AnchoredMenu(widget, Box::new(menu)));
                    return 1;
                }
                if let Some(id) = name.strip_prefix("thread-menu:") {
                    let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
                    actions.borrow_mut().push(Action::AnchoredMenu(
                        widget,
                        Box::new(Action::ThreadMenu(id.to_owned())),
                    ));
                    return 1;
                }
                if let Some(id) = name.strip_prefix("terminal-menu:") {
                    let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
                    actions.borrow_mut().push(Action::AnchoredMenu(
                        widget,
                        Box::new(Action::TerminalMenu(id.to_owned())),
                    ));
                    return 1;
                }
                if let Some(id) = name.strip_prefix("project-menu:") {
                    let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
                    actions.borrow_mut().push(Action::AnchoredMenu(
                        widget,
                        Box::new(Action::ProjectMenu(id.to_owned())),
                    ));
                    return 1;
                }
            }
            widget = unsafe { Rwidget_get_parent(widget) };
        }
        let attach =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"composer-attach".as_ptr()) };
        if attach != R_INVALID_ID {
            let mut widget = event.target;
            while widget != R_INVALID_ID && unsafe { Rwidget_is_valid(widget) } != 0 {
                if widget == attach {
                    let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
                    actions
                        .borrow_mut()
                        .push(Action::AnchoredMenu(attach, Box::new(Action::AttachMenu)));
                    return 1;
                }
                widget = unsafe { Rwidget_get_parent(widget) };
            }
        }
    }
    if event.type_ == R_EVENT_MOUSE_UP
        && event.target != R_INVALID_ID
        && unsafe { Rwidget_get_type(event.target) == R_WIDGET_SPLITTER }
    {
        let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
        let sidebar =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"sidebar-splitter".as_ptr()) };
        actions.borrow_mut().push(if event.target == sidebar {
            Action::SidebarResized
        } else {
            Action::TerminalDividerReleased
        });
    }
    let repeatable = matches!(
        event.key,
        R_KEY_LEFT
            | R_KEY_RIGHT
            | R_KEY_HOME
            | R_KEY_END
            | R_KEY_EQUAL
            | R_KEY_MINUS
            | R_KEY_KP_ADD
            | R_KEY_KP_SUBTRACT
    );
    if event.type_ == R_EVENT_KEY_DOWN && event.modifiers == 0 {
        let focused = unsafe { Rwindow_get_focused_widget(window) };
        let intent = (focused != R_INVALID_ID
            && unsafe {
                let name = Rwidget_get_name(focused);
                !name.is_null() && std::ffi::CStr::from_ptr(name) == super::palette::FIELD
            })
        .then(|| match event.key {
            R_KEY_UP => Some(Action::core(Event::MovePalette { delta: -1 })),
            R_KEY_DOWN => Some(Action::core(Event::MovePalette { delta: 1 })),
            R_KEY_ENTER | R_KEY_KP_ENTER => Some(Action::RunPaletteItem(String::new())),
            R_KEY_ESCAPE => Some(Action::PaletteBack),
            _ => None,
        })
        .flatten();
        if let Some(intent) = intent {
            let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
            actions.borrow_mut().push(intent);
            return 1;
        }
    }
    if event.type_ == R_EVENT_KEY_DOWN && (event.repeat == 0 || repeatable) {
        let actions = unsafe { &*context.cast::<std::cell::RefCell<Vec<Action>>>() };
        let focused = unsafe { Rwindow_get_focused_widget(window) };
        let viewer =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"gallery-viewer".as_ptr()) };
        let viewer_open = is_visible(viewer);
        if viewer_open && let Some(command) = shortcuts::viewer_command(event.key, event.modifiers)
        {
            actions.borrow_mut().push(match command {
                ViewerCommand::Step(delta) => Action::GalleryStep(delta),
                ViewerCommand::First => Action::GallerySelect(0),
                ViewerCommand::Last => Action::GallerySelect(usize::MAX),
                ViewerCommand::ZoomStep(direction) => Action::GalleryZoomStep(direction),
                ViewerCommand::Fit => Action::GalleryZoom(false),
                ViewerCommand::Actual => Action::GalleryZoom(true),
                ViewerCommand::Pan(horizontal, vertical) => {
                    Action::GalleryPan(horizontal as f32, vertical as f32)
                }
                ViewerCommand::Close => Action::CloseImagePreview,
            });
            return 1;
        }
        if !viewer_open
            && let Some(movement) = shortcuts::focus_move(event.key, event.modifiers)
            && move_inline_gallery_focus(focused, movement)
        {
            return 1;
        }
        // Outside a Mac the command key is Control, which a shell needs itself.
        let shell_keys = cfg!(not(target_os = "macos"))
            && focused != R_INVALID_ID
            && unsafe { Rwidget_get_type(focused) == R_WIDGET_CANVAS }
            && event.modifiers == shortcuts::COMMAND;
        if !shell_keys
            && !in_dialog(window, focused)
            && let Some(command) = shortcuts::app_command(event.key, event.modifiers)
        {
            actions.borrow_mut().push(match command {
                AppCommand::Palette(mode) => Action::OpenPalette(mode),
                AppCommand::TogglePanel => Action::core(Event::TogglePanel),
                AppCommand::Panel(tab) => Action::ShowPanel(tab),
                AppCommand::Scratch => Action::core(Event::OpenScratch),
                AppCommand::FindNext(forward) => Action::core(Event::FindNext { forward }),
                AppCommand::ReloadThread => Action::core(Event::ReloadThread),
                AppCommand::Refresh => Action::core(Event::Resync),
                AppCommand::StepMessage(delta) => Action::StepMessage(delta),
            });
            return 1;
        }
        let composer =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"main-composer".as_ptr()) };
        let find = unsafe { Rwidget_find(Rwindow_get_content(window), c"thread-find".as_ptr()) };
        let side = unsafe { Rwidget_find(Rwindow_get_content(window), c"side-composer".as_ptr()) };
        let task = unsafe { Rwidget_find(Rwindow_get_content(window), c"task-composer".as_ptr()) };
        let suggestions = unsafe {
            Rwidget_find(
                Rwindow_get_content(window),
                c"composer-suggestions".as_ptr(),
            )
        };
        let panel =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"composer-panel".as_ptr()) };
        let panel_search = unsafe {
            Rwidget_find(
                Rwindow_get_content(window),
                c"composer-panel-search".as_ptr(),
            )
        };
        let panel_open =
            panel != R_INVALID_ID && unsafe { Rwidget_get_visibility(panel) == R_VISIBLE };
        let suggesting = suggestions != R_INVALID_ID
            && unsafe { Rwidget_get_visibility(suggestions) == R_VISIBLE };
        let predicted =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"composer-predicted".as_ptr()) };
        let predicting = predicted != R_INVALID_ID
            && unsafe { Rwidget_get_visibility(predicted) == R_VISIBLE }
            && composer != R_INVALID_ID
            && editor_text_matches(composer, "");
        let search =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"sidebar-search".as_ptr()) };
        let offering =
            unsafe { Rwidget_find(Rwindow_get_content(window), c"sidebar-suggesting".as_ptr()) };
        let offering_searches =
            offering != R_INVALID_ID && unsafe { Rwidget_get_visibility(offering) == R_VISIBLE };
        let command = event.modifiers == shortcuts::COMMAND && !shell_keys;
        let command_shift = event.modifiers == shortcuts::COMMAND | R_MOD_SHIFT as u32;
        let composer_focused = composer != R_INVALID_ID && focused == composer;
        let panel_search_focused = panel_search != R_INVALID_ID && focused == panel_search;
        let panel_keys = (composer_focused || panel_search_focused) && panel_open;
        let intent = match event.key {
            R_KEY_ESCAPE if focused == find && find != R_INVALID_ID => {
                Some(Action::core(Event::CloseFind))
            }
            R_KEY_ENTER if focused == find && find != R_INVALID_ID => {
                Some(Action::core(Event::FindNext {
                    forward: event.modifiers != R_MOD_SHIFT as u32,
                }))
            }
            R_KEY_ESCAPE if focused == search && search != R_INVALID_ID => {
                Some(if input_text(search).is_empty() {
                    Action::SearchFocus(false)
                } else {
                    Action::ClearSidebarSearch
                })
            }
            R_KEY_ENTER if focused == search && search != R_INVALID_ID && event.modifiers == 0 => {
                Some(Action::SearchAccept { tab: false })
            }
            R_KEY_TAB if focused == search && offering_searches && event.modifiers == 0 => {
                Some(Action::SearchAccept { tab: true })
            }
            R_KEY_UP | R_KEY_DOWN
                if focused == search && offering_searches && event.modifiers == 0 =>
            {
                Some(Action::SearchMove(if event.key == R_KEY_UP {
                    -1
                } else {
                    1
                }))
            }
            R_KEY_F if command_shift => Some(Action::FocusSidebarSearch),
            R_KEY_F if command => Some(Action::OpenFind),
            R_KEY_N if command => Some(Action::NewConversation),
            R_KEY_L if command => Some(Action::FocusComposer),
            R_KEY_PERIOD if composer_focused && command => Some(Action::InterruptShortcut),
            R_KEY_TAB if composer_focused && event.modifiers == R_MOD_SHIFT as u32 => {
                Some(Action::TogglePlanShortcut)
            }
            R_KEY_M if composer_focused && command_shift => Some(Action::ModelPicker),
            R_KEY_LEFT_BRACKET if composer_focused && command => Some(Action::StepEffort(-1)),
            R_KEY_RIGHT_BRACKET if composer_focused && command => Some(Action::StepEffort(1)),
            R_KEY_V if composer_focused && command && media::pasteboard_has_images() => {
                Some(Action::PasteImage)
            }
            R_KEY_ESCAPE if panel_keys => Some(Action::ClosePanel),
            R_KEY_ENTER if panel_keys && event.modifiers == 0 => Some(Action::PanelEnter),
            R_KEY_UP | R_KEY_DOWN if panel_keys && event.modifiers == 0 => {
                let delta = if event.key == R_KEY_UP { -1 } else { 1 };
                Some(Action::PanelMove(delta))
            }
            R_KEY_ENTER if focused == side && (command || event.modifiers == 0) => {
                Some(Action::SideSubmit)
            }
            R_KEY_ENTER
                if focused == task && task != R_INVALID_ID && (command || event.modifiers == 0) =>
            {
                Some(Action::core(Event::SendTaskInspectorMessage))
            }
            R_KEY_ENTER if composer_focused && event.modifiers == 0 => Some(Action::ComposerEnter),
            R_KEY_ENTER if composer_focused && command => Some(Action::Steer),
            R_KEY_TAB if composer_focused && suggesting && event.modifiers == 0 => {
                Some(Action::ComposerEnter)
            }
            R_KEY_ESCAPE if composer_focused && suggesting => Some(Action::DismissSuggestions),
            R_KEY_ESCAPE if viewer_open && event.modifiers == 0 => Some(Action::CloseImagePreview),
            R_KEY_TAB if composer_focused && predicting && event.modifiers == 0 => {
                Some(Action::AcceptPrompt)
            }
            R_KEY_ESCAPE if composer_focused && predicting => {
                Some(Action::core(Event::DismissPromptSuggestion))
            }
            R_KEY_UP | R_KEY_DOWN if composer_focused && event.modifiers == 0 => {
                let delta = if event.key == R_KEY_UP { -1 } else { 1 };
                if suggesting {
                    Some(Action::MoveSuggestion(delta))
                } else {
                    let mut line = 0;
                    unsafe { Rtext_editor_get_cursor(composer, &mut line, std::ptr::null_mut()) };
                    let at_boundary = if delta < 0 {
                        line == 0
                    } else {
                        line + 1 == unsafe { Rtext_editor_get_line_count(composer) }
                    };
                    at_boundary.then_some(Action::RecallPrompt(delta))
                }
            }

            _ => None,
        };
        if let Some(intent) = intent {
            actions.borrow_mut().push(intent);
            return 1;
        }
    }
    0
}

struct Connections {
    status_button: Rid,
    status: Rid,
    environment: Rid,
    dot: Rid,
    panel: Rid,
    combo: Rid,
    reconnect: Rid,
    /// What can be done with the saved server; rebuilt when that changes.
    menu: Rid,
    menu_state: Option<(Vec<(String, String)>, String, String)>,
    detail: Rid,
    form: Rid,
    pairing: Rid,
    local: Rid,
    confirmation: Rid,
    link_id: Option<u32>,
    servers: Vec<(String, String)>,
    expanded: bool,
    status_text: String,
    environment_text: String,
    available: f32,
    show_status: bool,
    show_environment: bool,
}

impl Connections {
    fn new(panel_parent: Rid, status_parent: Rid, actions: &Actions) -> Self {
        let status_button = add(
            status_parent,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::ShowConnections),
        );
        class(status_button, "chip");
        unsafe {
            Rwidget_set_name(status_button, c"connection-status".as_ptr());
            Rwidget_set_tooltip(status_button, c"Connection".as_ptr());
            Rwidget_set_accessible_name(status_button, c"Connection".as_ptr());
        }
        let status_row = add(status_button, panel(R_WIDGET_HBOX, 5.0));
        let dot = add(status_row, label("●", 9.0, false));
        unsafe { Rlabel_set_wrap(dot, 0) };
        let status = add(status_row, label("Starting…", 12.0, false));
        class(status, "row-title");
        let environment = add(status_row, label("", 11.0, false));
        class(environment, "meta");
        unsafe {
            Rlabel_set_wrap(status, 0);
            Rlabel_set_wrap(environment, 0);
            for widget in [dot, status, environment] {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
            }
        }
        visible(environment, false);

        let panel_card = card(panel_parent, "card", 10.0, 8.0);
        unsafe { Rwidget_set_name(panel_card, c"sidebar-connection-panel-content".as_ptr()) };
        let panel_root = add(panel_card, panel(R_WIDGET_VBOX, 8.0));
        let header_row = add(panel_root, panel(R_WIDGET_HBOX, 6.0));
        let header_title = add(header_row, label("Server", 11.0, true));
        class(header_title, "section-title");
        unsafe { Rslot_set_valign(header_title, R_VALIGN_CENTER) };
        fill(header_row, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let reconnect = add(
            header_row,
            button(
                "Reconnect",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::Reconnect),
            ),
        );
        class(reconnect, "chip");
        visible(reconnect, false);
        let server_menu = add(header_row, panel(R_WIDGET_HBOX, 0.0));
        unsafe { Rslot_set_valign(server_menu, R_VALIGN_CENTER) };
        let close_btn = icon_button(
            header_row,
            "connection-panel-close",
            "x",
            22.0,
            22.0,
            actions,
            Action::ShowConnections,
            "Close server panel",
            "icon-btn",
        );
        unsafe { Rslot_set_valign(close_btn, R_VALIGN_CENTER) };

        let combo = add(panel_root, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        unsafe {
            Rwidget_set_min_size(combo, 120.0, 0.0);
            Rwidget_set_accessible_name(combo, c"Saved servers".as_ptr());
        }
        combo_items(combo, ["Saved servers"], Some(0));
        on_combo(combo, actions, Action::ServerSelected);

        let detail = add(panel_root, label("", 11.0, false));
        class(detail, "muted");
        visible(detail, false);

        let form = add(panel_root, panel(R_WIDGET_VBOX, 6.0));
        let pair_label = add(form, label("Add remote server", 11.0, false));
        class(pair_label, "meta");
        let pair_row = add(form, panel(R_WIDGET_HBOX, 6.0));
        let pairing = fill(pair_row, input("Paste pairing link…", ""));
        unsafe { Rtext_input_set_password(pairing, 1) };
        add(
            pair_row,
            button("Pair", R_BUTTON_PRIMARY, actions, Action::Pair),
        );
        let local = add(
            form,
            button(
                "Connect to this Mac",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::ConnectLocalServer),
            ),
        );
        class(local, "chip");
        let confirmation = add(panel_root, panel(R_WIDGET_VBOX, 7.0));
        visible(form, false);
        visible(confirmation, false);
        visible(panel_card, false);
        Self {
            status_button,
            status,
            environment,
            dot,
            panel: panel_card,
            combo,
            reconnect,
            menu: server_menu,
            menu_state: None,
            detail,
            form,
            pairing,
            local,
            confirmation,
            link_id: None,
            servers: Vec::new(),
            expanded: false,
            status_text: String::new(),
            environment_text: String::new(),
            available: 0.0,
            show_status: true,
            show_environment: false,
        }
    }

    fn set_status_shown(&mut self, status: bool, environment: bool) {
        if self.show_status != status {
            self.show_status = status;
            visible(self.status, status);
        }
        if self.show_environment != environment {
            self.show_environment = environment;
            visible(self.environment, environment);
        }
    }

    /// Fits the connection chip into `available`: the environment label goes
    /// first, then the status text, leaving only the dot.
    fn fit(&mut self, available: f32) {
        self.available = available;
        if available <= 0.0 {
            self.set_status_shown(true, !self.environment_text.is_empty());
            return;
        }
        const PADDING: f32 = 16.0;
        const GAP: f32 = 5.0;
        let dot = (text_width("●", 9.0, false) + GAP).max(0.0);
        let status = text_width(&self.status_text, 12.0, false);
        let environment = if self.environment_text.is_empty() {
            0.0
        } else {
            text_width(&self.environment_text, 11.0, false) + GAP
        };
        let show_status = PADDING + dot + status <= available;
        let show_environment = show_status && PADDING + dot + status + environment <= available;
        self.set_status_shown(show_status, show_environment);
    }

    fn update(&mut self, view: &ConnectionView, actions: &Actions) {
        let status = match view.state.as_str() {
            "failed" if view.server_changed => "Pair again",
            "connected" if view.remote && view.path == "relay" => "Connected · Relay",
            "connected" => "Connected",
            "reconnecting" if view.offline => "Offline",
            "reconnecting" => "Reconnecting…",
            "connecting" => "Connecting…",
            "pairing" => "Pairing…",
            "failed" => "Connection failed",
            _ => "Disconnected",
        };
        set_label(self.status, status);
        let environment = if !view.environment_label.is_empty() {
            view.environment_label.as_str()
        } else {
            view.environments
                .iter()
                .find(|env| env.id == view.active_environment_id)
                .map_or("", |env| env.label.as_str())
        };
        let environment = clip(environment, 12);
        set_label(self.environment, &environment);
        self.status_text = status.to_owned();
        self.environment_text = environment.clone();
        self.fit(self.available);
        let dot = match view.state.as_str() {
            "connected" => (0.25, 0.73, 0.31),
            "reconnecting" | "connecting" | "pairing" => (0.96, 0.62, 0.04),
            "failed" => (0.97, 0.32, 0.29),
            _ => (0.55, 0.55, 0.6),
        };
        unsafe { Rlabel_set_color(self.dot, dot.0, dot.1, dot.2, 1.0) };
        let accessible = if environment.is_empty() {
            format!("Connection: {status}")
        } else {
            format!("Connection: {status} · {environment}")
        };
        unsafe {
            Rwidget_set_accessible_name(self.status_button, string(&accessible).as_ptr());
        }
        let version = if view.server_version.is_empty() {
            String::new()
        } else {
            let on = if view.platform.is_empty() {
                String::new()
            } else {
                format!(" on {}", view.platform)
            };
            format!("domovoi-server {}{on}", view.server_version)
        };
        let trip = if view.remote && !view.path.is_empty() {
            format!("{} ms", view.rtt_ms)
        } else {
            String::new()
        };
        let tip = [accessible.as_str(), &view.server_url, &version, &trip]
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        unsafe { Rwidget_set_tooltip(self.status_button, string(&tip).as_ptr()) };
        let server = view
            .environments
            .iter()
            .find(|env| env.id == view.active_environment_id)
            .map_or("This server", |env| env.label.as_str());
        let changed = if view.server_changed {
            format!("{server} no longer accepts this device. Pair again, or forget it.")
        } else {
            String::new()
        };
        let detail = [
            changed.as_str(),
            view.error.as_deref().unwrap_or_default(),
            &view.hint,
            if view.showing_saved {
                "Showing what was saved when last connected."
            } else {
                ""
            },
        ]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
        set_label(self.detail, &detail);
        visible(self.detail, !detail.is_empty());
        let servers = view
            .environments
            .iter()
            .map(|env| (env.id.clone(), env.label.clone()))
            .collect::<Vec<_>>();
        let selected = servers
            .iter()
            .position(|(id, _)| *id == view.active_environment_id)
            .map_or(0, |index| index + 1);
        let menu_state = Some((
            servers.clone(),
            view.active_environment_id.clone(),
            view.state.clone(),
        ));
        if self.menu_state != menu_state {
            self.menu_state = menu_state;
            unsafe { Rwidget_clear_children(self.menu) };
            let more = more_button(self.menu, "Server actions", actions, server_menu(view));
            name(more, "connection-menu");
        }
        if self.servers != servers {
            combo_items(
                self.combo,
                std::iter::once("Saved servers")
                    .chain(servers.iter().map(|(_, label)| label.as_str())),
                Some(selected),
            );
            self.servers = servers;
        } else {
            let selected = i32::try_from(selected).unwrap_or(0);
            unsafe {
                if Rcombo_box_get_selected(self.combo) != selected {
                    Rcombo_box_set_selected(self.combo, selected);
                }
            }
        }
        visible(
            self.reconnect,
            !view.active_environment_id.is_empty()
                && matches!(
                    view.state.as_str(),
                    "disconnected" | "reconnecting" | "failed"
                ),
        );
        visible(
            self.panel,
            self.expanded
                || view.active_environment_id.is_empty()
                || view.needs_pairing
                || view.server_changed
                || view.link_request.is_some(),
        );
        visible(
            self.form,
            self.expanded
                || view.active_environment_id.is_empty()
                || view.needs_pairing
                || view.server_changed,
        );
        visible(self.local, view.local_server.is_some());
        if self.link_id != view.link_request.as_ref().map(|link| link.id) {
            self.confirm(view.link_request.as_ref(), actions);
        }
    }

    /// Counts down to the next attempt while one is waiting.
    fn retry_in(&mut self, seconds: u64) {
        let status = format!("Reconnecting in {seconds} s");
        if self.status_text != status {
            set_label(self.status, &status);
            self.status_text = status;
            self.fit(self.available);
        }
    }

    fn confirm(&mut self, request: Option<&LinkRequestView>, actions: &Actions) {
        unsafe { Rwidget_clear_children(self.confirmation) };
        self.link_id = request.map(|request| request.id);
        visible(self.confirmation, request.is_some());
        let Some(request) = request else { return };
        add(self.confirmation, label(&request.title, 16.0, true));
        add(self.confirmation, label(&request.message, 14.0, false));
        if !request.endpoint.is_empty() {
            add(
                self.confirmation,
                label(&format!("Server key {}…", request.endpoint), 13.0, false),
            );
        }
        if !request.known_label.is_empty() {
            add(
                self.confirmation,
                label(
                    &format!("Saved here as {}", request.known_label),
                    13.0,
                    false,
                ),
            );
        } else if !request.link_name.is_empty() {
            add(
                self.confirmation,
                label(
                    &format!("Name in the link · {}", request.link_name),
                    13.0,
                    false,
                ),
            );
        }
        let controls = add(self.confirmation, panel(R_WIDGET_HBOX, 8.0));
        for (text, accept, style) in [
            (&*request.confirm_label, true, R_BUTTON_PRIMARY),
            ("Cancel", false, R_BUTTON_DEFAULT),
        ] {
            add(
                controls,
                button(
                    text,
                    style,
                    actions,
                    Action::core(Event::AnswerLinkRequest {
                        id: request.id,
                        accept,
                    }),
                ),
            );
        }
    }
}

/// What can be done with the saved servers, the active one first.
fn server_menu(view: &ConnectionView) -> Vec<(String, Action)> {
    let mut entries = vec![(
        "Connect by address…".into(),
        Action::Prompt(Box::new(
            Prompt::new(
                "Connect by address",
                "Connect",
                vec![
                    Field::text("Server address", "http://127.0.0.1:13773"),
                    Field::Secret {
                        label: "Pairing code".into(),
                    },
                ],
                |answers| {
                    let [server_url, pairing_code] = answers else {
                        return None;
                    };
                    Some(Event::Connect {
                        server_url: given(server_url)?,
                        pairing_code: given(pairing_code)?,
                    })
                },
            )
            .detail("The server shows a pairing code when it starts."),
        )),
    )];
    if view.active_environment_id.is_empty() {
        return entries;
    }
    entries.push(("Refresh from server".into(), Action::core(Event::Resync)));
    if view.state == "connected" {
        entries.push(("Disconnect".into(), Action::core(Event::Disconnect)));
    }
    let Some(index) = view
        .environments
        .iter()
        .position(|env| env.id == view.active_environment_id)
    else {
        return entries;
    };
    let server = &view.environments[index];
    let id = server.id.clone();
    entries.push((
        format!("Rename {}…", server.label),
        Action::Prompt(Box::new(Prompt::new(
            "Rename server",
            "Rename",
            vec![Field::text("Name", &server.label)],
            {
                let id = id.clone();
                move |answers| {
                    Some(Event::RenameEnvironment {
                        id: id.clone(),
                        label: given(answers.first()?)?,
                    })
                }
            },
        ))),
    ));
    for (text, delta, possible) in [
        ("Move up", -1, index > 0),
        ("Move down", 1, index + 1 < view.environments.len()),
    ] {
        if possible {
            entries.push((
                text.into(),
                Action::core(Event::MoveEnvironment {
                    id: id.clone(),
                    delta,
                }),
            ));
        }
    }
    entries.push((
        format!("Forget {}…", server.label),
        Action::Confirm {
            title: "Forget this server?".into(),
            detail: format!(
                "This device signs out of {} and removes it from the list. Pair again to come back.",
                server.label
            ),
            event: Box::new(Event::ForgetEnvironment { id }),
        },
    ));
    entries
}

fn clip(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[derive(Clone, PartialEq)]
struct Suggestion {
    primary: String,
    secondary: String,
    /// A bot's picture, and whether it stands on dark.
    look: Option<(domovoi_core::companion::CompanionLook, bool)>,
}

struct PanelState {
    kind: ChipPanel,
    rows: Vec<PanelRow>,
    shown: Vec<usize>,
    highlight: usize,
    query: String,
    /// The project panel lists the hidden projects too.
    revealed: bool,
}

struct DropContext {
    actions: Actions,
    ring: Rid,
    active: Rc<Cell<bool>>,
}

unsafe extern "C" fn release_drop(_: Rid, context: *mut c_void) {
    drop(unsafe { Box::from_raw(context.cast::<DropContext>()) });
}

fn paint_ring(ring: Rid, active: bool) {
    if ring == R_INVALID_ID {
        return;
    }
    unsafe {
        if active {
            Rborder_set_outline(ring, 2.0, 0.12, 0.43, 0.92, 1.0);
        } else {
            Rborder_set_outline(ring, 0.0, 0.0, 0.0, 0.0, 0.0);
        }
    }
}

fn is_image_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp"
            )
        })
}

unsafe extern "C" fn drop_event(_: Rid, event: *const RDropEvent, context: *mut c_void) -> i32 {
    // SAFETY: Raven passes a live drop event and the context installed in Composer::new.
    let event = unsafe { &*event };
    let context = unsafe { &*context.cast::<DropContext>() };
    match event.phase {
        R_DROP_ENTER | R_DROP_MOVE => {
            context.active.set(true);
            paint_ring(context.ring, true);
            1
        }
        R_DROP_LEAVE => {
            context.active.set(false);
            paint_ring(context.ring, false);
            0
        }
        R_DROP_DROPPED => {
            context.active.set(false);
            paint_ring(context.ring, false);
            let mut paths = Vec::new();
            if !event.paths.is_null() {
                for index in 0..event.path_count.max(0) as isize {
                    // SAFETY: Raven supplies path_count path pointers inside the array.
                    let path = unsafe { *event.paths.offset(index) };
                    if path.is_null() {
                        continue;
                    }
                    if let Ok(path) = unsafe { std::ffi::CStr::from_ptr(path) }.to_str()
                        && is_image_path(path)
                    {
                        paths.push(path.to_owned());
                    }
                }
            }
            if paths.is_empty() {
                return 0;
            }
            context.actions.borrow_mut().push(Action::DropImages(paths));
            1
        }
        _ => 0,
    }
}

/// The mark before a thread, machine or model in the `@` list.
fn mention_mark(kind: &str) -> &'static str {
    match kind {
        "thread" => "💬",
        "machine" => "🖥",
        "model" => "✦",
        _ => "@",
    }
}

fn truncate_head(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let skip = count + 1 - max;
    format!("…{}", text.chars().skip(skip).collect::<String>())
}

struct Composer {
    overlay: Rid,
    root: Rid,
    ring: Rid,
    editor: Rid,
    chips: ComposerChips,
    attach: Rid,
    stash: Rid,
    send: Rid,
    stop: Rid,
    steer: Rid,
    hint: Rid,
    draft_revision: Option<u32>,
    showing: bool,
    sent_draft: String,
    predicted: Rid,
    predicted_text: Rid,
    attachments: Rid,
    visible_attachments: Vec<AttachmentView>,
    thumbnails: HashMap<String, Rid>,
    thumbnails_dirty: bool,
    suggestions: Rid,
    choices: Vec<Suggestion>,
    highlight: usize,
    panel: Rid,
    panel_search_row: Rid,
    panel_search: Rid,
    panel_rows: Rid,
    panel_state: Option<PanelState>,
    panel_icons: Vec<(IconTile, ProjectIconView)>,
    plan: bool,
    glass: bool,
    applied_material: Option<bool>,
    drop_active: Rc<Cell<bool>>,
    model_request: u32,
}

impl Composer {
    fn new(parent: Rid, actions: &Actions) -> Self {
        let overlay = add(parent, panel(R_WIDGET_VBOX, 4.0));
        unsafe { Rwidget_set_name(overlay, c"composer-overlay".as_ptr()) };
        let stack = add(overlay, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
        let surface = card(stack, "composer", 12.0, 10.0);
        unsafe { Rwidget_set_name(surface, c"composer-surface".as_ptr()) };
        let ring = add(stack, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        unsafe {
            Rborder_set_background(ring, 0.0, 0.0, 0.0, 0.0);
            Rborder_set_outline(ring, 0.0, 0.0, 0.0, 0.0, 0.0);
            Rborder_set_corner_radius(ring, RADIUS, RADIUS, RADIUS, RADIUS);
            Rwidget_set_material(ring, R_MATERIAL_SOLID);
            Rwidget_set_hit_testable(ring, 0);
            Rwidget_set_accessible_hidden(ring, 1);
            Rwidget_set_name(ring, c"composer-ring".as_ptr());
        }
        let root = add(surface, panel(R_WIDGET_VBOX, 6.0));
        let inline_panel = add(root, panel(R_WIDGET_VBOX, TIGHT));
        unsafe { Rwidget_set_name(inline_panel, c"composer-panel".as_ptr()) };
        let panel_search_row = add(inline_panel, panel(R_WIDGET_HBOX, TIGHT));
        let panel_search = fill(panel_search_row, input("Search projects", ""));
        class(panel_search, "search-input");
        on_input(panel_search, actions, Action::PanelQueryChanged);
        unsafe { Rwidget_set_name(panel_search, c"composer-panel-search".as_ptr()) };
        visible(panel_search_row, false);
        let panel_scroll = add(inline_panel, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe {
            Rwidget_set_name(panel_scroll, c"composer-panel-scroll".as_ptr());
            Rwidget_set_max_size(panel_scroll, -1.0, 240.0);
        }
        let panel_rows = add(panel_scroll, panel(R_WIDGET_VBOX, TIGHT));
        unsafe { Rwidget_set_name(panel_rows, c"composer-panel-rows".as_ptr()) };
        let panel_footer = add(
            inline_panel,
            label("↑↓ choose · ↵ select · esc close", 11.0, false),
        );
        class(panel_footer, "muted");
        unsafe { Rwidget_set_name(panel_footer, c"composer-panel-footer".as_ptr()) };
        visible(inline_panel, false);
        let suggestions = add(root, panel(R_WIDGET_VBOX, 3.0));
        unsafe { Rwidget_set_name(suggestions, c"composer-suggestions".as_ptr()) };
        visible(suggestions, false);
        let predicted = add(root, panel(R_WIDGET_HBOX, 6.0));
        unsafe { Rwidget_set_name(predicted, c"composer-predicted".as_ptr()) };
        let accept = add(
            predicted,
            button(
                "Use suggestion",
                R_BUTTON_FLAT,
                actions,
                Action::AcceptPrompt,
            ),
        );
        class(accept, "chip");
        let predicted_text = fill(predicted, label("", 12.5, false));
        class(predicted_text, "muted");
        unsafe {
            Rwidget_set_name(accept, c"composer-predicted-accept".as_ptr());
            Rwidget_set_tooltip(accept, c"Use suggestion (⇥)".as_ptr());
            Rslot_set_valign(accept, R_VALIGN_CENTER);
            Rwidget_set_name(predicted_text, c"composer-predicted-text".as_ptr());
            Rlabel_set_wrap(predicted_text, 0);
            Rslot_set_valign(predicted_text, R_VALIGN_CENTER);
        }
        icon_button(
            predicted,
            "composer-predicted-dismiss",
            "x",
            22.0,
            22.0,
            actions,
            Action::core(Event::DismissPromptSuggestion),
            "Dismiss suggestion (esc)",
            "icon-btn",
        );
        visible(predicted, false);
        let attachments = add(root, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        unsafe { Rpanel_set_spacing(attachments, 8.0) };
        visible(attachments, false);
        let editor = add(root, unsafe { Rtext_editor_create(c"".as_ptr()) });
        class(editor, "composer-editor");
        unsafe {
            Rwidget_set_name(editor, c"main-composer".as_ptr());
            Rwidget_set_size(editor, 0.0, EDITOR_LINE);
            Rtext_editor_set_line_numbers(editor, 0);
            Rtext_editor_set_word_wrap(editor, 1);
            Rtext_editor_set_auto_pairs(editor, 0);
            Rtext_editor_set_tab_inserts_spaces(editor, 0);
            Rwidget_set_accessible_name(editor, c"Message".as_ptr());
        }
        let bar = add(root, panel(R_WIDGET_HBOX, 6.0));
        let left = fill(bar, panel(R_WIDGET_HBOX, 3.0));
        let attach = icon_button(
            left,
            "composer-attach",
            "plus",
            26.0,
            26.0,
            actions,
            Action::PickAttachments,
            "Attach images",
            "icon-btn",
        );
        let chips_row = add(left, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        unsafe {
            Rpanel_set_spacing(chips_row, 3.0);
            Rslot_set_fill(chips_row, 1.0);
            Rslot_set_valign(chips_row, R_VALIGN_CENTER);
        }
        let place = add(overlay, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        unsafe { Rpanel_set_spacing(place, 3.0) };
        padding(place, 4.0, 0.0);
        let chips = ComposerChips::with_roots(chips_row, place);
        let stash = add(bar, menu_button("Stash", actions, Action::StashMenu));
        class(stash, "chip");
        visible(stash, false);
        let hint = add(root, label("", 12.0, false));
        class(hint, "muted");
        let submit = add(bar, panel(R_WIDGET_HBOX, 4.0));
        unsafe { Rslot_set_valign(submit, R_VALIGN_CENTER) };
        let stop = icon_button(
            submit,
            "composer-stop",
            "square",
            28.0,
            28.0,
            actions,
            Action::core(Event::Interrupt),
            "Stop (⌘.)",
            "icon-btn danger",
        );
        let steer = icon_button(
            submit,
            "composer-steer",
            "arrow-right",
            28.0,
            28.0,
            actions,
            Action::Steer,
            "Send into the turn under way (⌘↩)",
            "icon-btn",
        );
        let send = add(
            submit,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::Submit),
        );
        class(send, "send-btn");
        unsafe {
            Rwidget_set_size(send, 30.0, 30.0);
            Rwidget_set_name(send, c"composer-send".as_ptr());
            Rwidget_set_tooltip(send, string("Send (↩) · queue while working").as_ptr());
            Rwidget_set_accessible_name(send, c"Send".as_ptr());
        }
        let send_glyph = icon(send, "arrow-up", 16.0);
        unsafe {
            Rslot_set_halign(send_glyph, R_HALIGN_CENTER);
            Rslot_set_valign(send_glyph, R_VALIGN_CENTER);
        }
        visible(overlay, false);

        let drop_active = Rc::new(Cell::new(false));
        let context = Box::into_raw(Box::new(DropContext {
            actions: Rc::clone(actions),
            ring,
            active: Rc::clone(&drop_active),
        }))
        .cast::<c_void>();
        unsafe {
            Rwidget_set_destroy_callback(surface, Some(release_drop), context);
            Rwidget_set_drop_callback(surface, Some(drop_event), context);
        }

        Self {
            overlay,
            root: surface,
            ring,
            editor,
            chips,
            attach,
            stash,
            send,
            stop,
            steer,
            hint,
            draft_revision: None,
            showing: false,
            sent_draft: String::new(),
            predicted,
            predicted_text,
            attachments,
            visible_attachments: Vec::new(),
            thumbnails: HashMap::new(),
            thumbnails_dirty: false,
            suggestions,
            choices: Vec::new(),
            highlight: 0,
            panel: inline_panel,
            panel_search_row,
            panel_search,
            panel_rows,
            panel_state: None,
            panel_icons: Vec::new(),
            plan: false,
            glass: true,
            applied_material: None,
            drop_active,
            model_request: 0,
        }
    }

    fn layout(&mut self) {
        if self.showing && is_visible(self.overlay) {
            editor_height(self.editor);
        }
    }

    fn set_glass(&mut self, glass: bool) {
        self.glass = glass;
        self.applied_material = None;
        self.apply_material();
    }

    fn apply_material(&mut self) {
        if self.applied_material == Some(self.glass) {
            return;
        }
        self.applied_material = Some(self.glass);
        material(self.root, self.glass, R_MATERIAL_FROSTED_GLASS);
        paint_ring(self.ring, self.drop_active.get());
    }

    fn show_suggestions(&self, actions: &Actions) {
        unsafe { Rwidget_clear_children(self.suggestions) };
        let count = self.choices.len();
        let start = self
            .highlight
            .saturating_sub(5)
            .min(count.saturating_sub(6));
        for (index, choice) in self.choices.iter().enumerate().skip(start).take(6) {
            let row = add(self.suggestions, panel(R_WIDGET_HBOX, 6.0));
            if let Some((look, dark)) = &choice.look {
                IconTile::sized(row, 18.0).show_bot(look, false, *dark);
            }
            let primary = add(
                row,
                button(
                    &choice.primary,
                    if index == self.highlight {
                        R_BUTTON_DEFAULT
                    } else {
                        R_BUTTON_FLAT
                    },
                    actions,
                    Action::Suggestion(index as i32),
                ),
            );
            unsafe {
                Rwidget_set_name(
                    primary,
                    string(&format!("suggestion-primary-{index}")).as_ptr(),
                );
                Rslot_set_valign(primary, R_VALIGN_CENTER);
            }
            let secondary = fill(row, label(&choice.secondary, 12.0, false));
            unsafe {
                Rlabel_set_wrap(secondary, 0);
                Rwidget_set_name(
                    secondary,
                    string(&format!("suggestion-secondary-{index}")).as_ptr(),
                );
                Rslot_set_valign(secondary, R_VALIGN_CENTER);
            }
        }
        let footer = add(
            self.suggestions,
            label("↑↓ choose · ↵ insert · esc close", 11.0, false),
        );
        unsafe { Rwidget_set_name(footer, c"composer-suggestions-footer".as_ptr()) };
        visible(
            self.suggestions,
            !self.choices.is_empty() && self.panel_state.is_none(),
        );
    }

    fn open_panel(
        &mut self,
        kind: ChipPanel,
        rows: Vec<PanelRow>,
        actions: &Actions,
        icons: &mut ProjectIcons,
        dark: bool,
    ) {
        set_input(self.panel_search, "");
        self.panel_state = Some(PanelState {
            kind,
            rows,
            shown: Vec::new(),
            highlight: 0,
            query: String::new(),
            revealed: false,
        });
        visible(self.panel_search_row, kind == ChipPanel::Project);
        self.rebuild_panel(None, actions, icons, dark);
        visible(self.suggestions, false);
        if kind == ChipPanel::Project {
            unsafe { Rwidget_focus(self.panel_search) };
        } else {
            unsafe { Rwidget_focus(self.editor) };
        }
    }

    fn rebuild_panel(
        &mut self,
        query: Option<&str>,
        actions: &Actions,
        icons: &mut ProjectIcons,
        dark: bool,
    ) {
        if let Some(state) = &mut self.panel_state {
            if let Some(query) = query {
                state.query = query.to_owned();
            }
            let needle = state.query.trim().to_lowercase();
            let project = state.kind == ChipPanel::Project;
            let shown: Vec<usize> = state
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    let reveals = matches!(row.action, Some(Action::RevealHiddenProjects));
                    if !project {
                        true
                    } else if needle.is_empty() {
                        !(row.tucked && !state.revealed || reveals && state.revealed)
                    } else {
                        row.search.to_lowercase().contains(&needle)
                            || (!reveals && row.label.to_lowercase().contains(&needle))
                    }
                })
                .map(|(index, _)| index)
                .collect();
            state.shown = shown;
            if state.shown.is_empty() {
                state.highlight = 0;
            } else if state.highlight >= state.shown.len() {
                state.highlight = state.shown.len() - 1;
            }
        }
        self.render_panel(actions, icons, dark);
    }

    fn close_panel(&mut self) {
        self.panel_state = None;
        self.panel_icons.clear();
        unsafe { Rwidget_clear_children(self.panel_rows) };
        set_input(self.panel_search, "");
        visible(self.panel_search_row, false);
        visible(self.panel, false);
    }

    fn panel_open(&self) -> Option<ChipPanel> {
        self.panel_state.as_ref().map(|state| state.kind)
    }

    fn panel_highlight(&self) -> usize {
        self.panel_state.as_ref().map_or(0, |state| state.highlight)
    }

    fn panel_row_count(&self) -> usize {
        self.panel_state
            .as_ref()
            .map_or(0, |state| state.shown.len())
    }

    fn panel_row_label(&self, index: usize) -> Option<String> {
        self.panel_state.as_ref().and_then(|state| {
            state
                .shown
                .get(index)
                .and_then(|&row| state.rows.get(row))
                .map(|row| row.label.clone())
        })
    }

    fn take_panel_action(&mut self, index: usize) -> Option<Action> {
        self.panel_state.as_ref().and_then(|state| {
            state
                .shown
                .get(index)
                .and_then(|&row| state.rows.get(row))
                .and_then(|row| row.action.clone())
        })
    }

    fn panel_icon_sources(&self) -> Vec<ProjectIconView> {
        let mut sources: Vec<ProjectIconView> = self
            .panel_icons
            .iter()
            .map(|(_, icon)| icon.clone())
            .collect();
        sources.extend(self.chips.icon_sources());
        sources
    }

    fn move_panel(&mut self, delta: i32, actions: &Actions, icons: &mut ProjectIcons, dark: bool) {
        if let Some(state) = &mut self.panel_state
            && !state.shown.is_empty()
        {
            state.highlight =
                (state.highlight as i32 + delta).rem_euclid(state.shown.len() as i32) as usize;
            self.rebuild_panel(None, actions, icons, dark);
        }
    }

    fn render_panel(&mut self, actions: &Actions, icons: &mut ProjectIcons, dark: bool) {
        let Some(state) = &self.panel_state else {
            visible(self.panel, false);
            return;
        };
        let kind = state.kind;
        let highlight = state.highlight;
        let rows: Vec<PanelRow> = state
            .shown
            .iter()
            .filter_map(|&index| state.rows.get(index).cloned())
            .collect();
        unsafe { Rwidget_clear_children(self.panel_rows) };
        self.panel_icons.clear();
        if rows.is_empty() {
            let empty = add(
                self.panel_rows,
                label(
                    if kind == ChipPanel::Project {
                        "No matching projects"
                    } else {
                        "No options"
                    },
                    13.0,
                    false,
                ),
            );
            padding(empty, TIGHT, TIGHT);
        }
        for (slot, row) in rows.into_iter().enumerate() {
            let selected = slot == highlight;
            let widget = add(
                self.panel_rows,
                button(
                    "",
                    if selected {
                        R_BUTTON_DEFAULT
                    } else {
                        R_BUTTON_FLAT
                    },
                    actions,
                    Action::PanelPick(slot),
                ),
            );
            unsafe {
                Rwidget_clear_children(widget);
                Rwidget_set_name(
                    widget,
                    string(&format!("composer-panel-row-{slot}")).as_ptr(),
                );
                Rwidget_set_accessible_name(widget, string(&row.label).as_ptr());
                if !row.detail.is_empty() {
                    Rwidget_set_tooltip(widget, string(&row.detail).as_ptr());
                }
            }
            let line = add(widget, panel(R_WIDGET_HBOX, TIGHT));
            padding(line, TIGHT, 0.0);
            if let Some(icon) = row.icon.clone() {
                let mut tile = IconTile::new(line);
                tile.update(Some(&icon), dark, icons);
                unsafe {
                    Rwidget_set_name(
                        tile.root,
                        string(&format!("composer-panel-icon-{slot}")).as_ptr(),
                    );
                }
                self.panel_icons.push((tile, icon));
            }
            let primary = fill(line, label(&row.label, 13.0, false));
            unsafe {
                Rlabel_set_wrap(primary, 0);
                Rslot_set_valign(primary, R_VALIGN_CENTER);
            }
            if !row.detail.is_empty() {
                let detail = add(line, label(&row.detail, 11.0, false));
                unsafe {
                    Rlabel_set_wrap(detail, 0);
                    Rslot_set_valign(detail, R_VALIGN_CENTER);
                }
            }
            if row.checked == Some(true) {
                let check = add(line, label("✓", 13.0, true));
                unsafe { Rslot_set_valign(check, R_VALIGN_CENTER) };
            }
            if row.action.is_none() {
                enabled(widget, false);
            }
        }
        visible(self.panel, true);
    }

    fn availability(&self, view: &ComposerView, sending: bool) {
        let ready = view.can_send && !sending;
        enabled(self.send, ready);
        if ready {
            add_class(self.send, "send-ready");
        } else {
            remove_class(self.send, "send-ready");
        }
        enabled(self.attach, !sending && !view.sending);
        unsafe { Rtext_editor_set_read_only(self.editor, sending.into()) };
        visible(self.stop, view.can_stop);
        visible(self.steer, view.can_steer);
        enabled(self.steer, !sending && !view.draft.trim().is_empty());
        let label = if view.sending || sending {
            "Sending…"
        } else if view.queues_offline || view.can_stop {
            "Queue message"
        } else {
            "Send message"
        };
        unsafe {
            Rwidget_set_accessible_name(self.send, string(label).as_ptr());
            Rwidget_set_tooltip(
                self.send,
                string(if ready { "Send (↩)" } else { label }).as_ptr(),
            );
        }
    }

    fn update(
        &mut self,
        view: &ComposerView,
        sidebar: &SidebarView,
        project: Option<(&str, &ProjectIconView)>,
        icons: &mut ProjectIcons,
        dark: bool,
        switched: bool,
        show: bool,
        sending: bool,
        actions: &Actions,
    ) {
        self.showing = show;
        visible(self.overlay, show);
        if !show {
            if self.panel_state.is_some() {
                self.close_panel();
            }
            return;
        }
        if switched && self.panel_state.is_some() {
            self.close_panel();
        }
        for (tile, icon) in &mut self.panel_icons {
            tile.update(Some(icon), dark, icons);
        }
        if self.model_request != view.model_picker_requested {
            self.model_request = view.model_picker_requested;
            actions.borrow_mut().push(Action::ModelPicker);
        }
        self.plan = view.interaction_mode == "plan";
        self.apply_material();
        let placeholder = if self.plan {
            "Describe what to plan…"
        } else if view.is_new_thread {
            "Ask anything, @ to mention files"
        } else if view.placeholder.is_empty() {
            "Reply…"
        } else {
            &view.placeholder
        };
        unsafe { Rtext_editor_set_placeholder(self.editor, string(placeholder).as_ptr()) };
        self.chips.update(
            view,
            sidebar,
            project,
            actions,
            dark,
            self.panel_state.as_ref().map(|state| state.kind),
            icons,
        );

        let mut choices = Vec::new();
        if let Some(mention) = &view.mention {
            for item in &mention.items {
                let look = item.mention_look.clone().map(|look| (look, dark));
                let (primary, secondary) = match item.kind.as_str() {
                    "file" | "directory" => (
                        format!("@{}", item.label),
                        truncate_head(item.id.strip_prefix("file:").unwrap_or(&item.id), 44),
                    ),
                    "bot" => (item.label.clone(), truncate_head(&item.detail, 44)),
                    kind => (
                        format!("{} {}", mention_mark(kind), item.label),
                        truncate_head(&item.detail, 44),
                    ),
                };
                choices.push(Suggestion {
                    primary,
                    secondary,
                    look,
                });
            }
        } else {
            for command in &view.slash_commands {
                let primary = if command.hint.is_empty() {
                    format!("/{}", command.name)
                } else {
                    format!("/{} {}", command.name, command.hint)
                };
                let secondary = command_secondary(command.kind == "builtin", &command.description);
                choices.push(Suggestion {
                    primary,
                    secondary,
                    look: None,
                });
            }
            for skill in &view.skills {
                let secondary = command_secondary(false, &skill.description);
                choices.push(Suggestion {
                    primary: format!("${}", skill.name),
                    secondary,
                    look: None,
                });
            }
        }
        let highlight = view
            .mention
            .as_ref()
            .map_or(self.highlight, |mention| mention.highlighted as usize);
        let changed = self.choices != choices;
        if changed || highlight != self.highlight {
            self.highlight = if changed && view.mention.is_none() {
                0
            } else {
                highlight
            };
            self.choices = choices;
            if self.panel_state.is_none() {
                self.show_suggestions(actions);
            }
        }

        if let Some(prompt) = &view.prompt_suggestion {
            // One line here; the whole text is in the tooltip.
            let line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
            set_label(self.predicted_text, &line);
            unsafe { Rwidget_set_tooltip(self.predicted_text, string(prompt).as_ptr()) };
        }
        visible(self.predicted, view.prompt_suggestion.is_some());

        // Thumbnails outlive only their attachment, but keep freshly inserted
        // thumbnails until `view.attachments` catches up from the host.
        if !self.thumbnails_dirty && !view.attachments.is_empty() {
            let names: HashSet<&str> = view
                .attachments
                .iter()
                .map(|attachment| attachment.name.as_str())
                .collect();
            self.thumbnails.retain(|name, texture| {
                if names.contains(name.as_str()) {
                    return true;
                }
                if *texture != R_INVALID_ID {
                    unsafe { Rtexture_destroy(*texture) };
                }
                false
            });
        }
        if self.visible_attachments != view.attachments || self.thumbnails_dirty {
            self.thumbnails_dirty = false;
            unsafe { Rwidget_clear_children(self.attachments) };
            for attachment in &view.attachments {
                let card = card(self.attachments, "image-thumb", 8.0, 6.0);
                let row = add(card, panel(R_WIDGET_HBOX, 10.0));
                if let Some(&texture) = self.thumbnails.get(&attachment.name) {
                    let image = add(row, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
                    unsafe {
                        Rwidget_set_size(image, 72.0, 56.0);
                        Rimage_set_stretch(image, R_STRETCH_FIT);
                        Rimage_set_corner_radius(image, 6.0);
                        Rimage_set_texture(image, texture);
                        Rslot_set_valign(image, R_VALIGN_CENTER);
                        Rwidget_set_name(
                            image,
                            string(&format!("attachment-thumb-{}", attachment.id)).as_ptr(),
                        );
                    }
                }
                let info = fill(row, panel(R_WIDGET_VBOX, 2.0));
                unsafe { Rslot_set_valign(info, R_VALIGN_CENTER) };
                let name_lbl = add(info, label(&attachment.name, 12.5, true));
                class(name_lbl, "row-title");
                let status = if attachment.uploading {
                    "Uploading…"
                } else {
                    &attachment.size_label
                };
                let status_lbl = add(info, label(status, 11.5, false));
                class(status_lbl, "muted");
                let remove = icon_button(
                    row,
                    "",
                    "x",
                    24.0,
                    24.0,
                    actions,
                    Action::core(Event::RemoveAttachment {
                        id: attachment.id.clone(),
                    }),
                    "Remove attachment",
                    "icon-btn",
                );
                unsafe { Rslot_set_valign(remove, R_VALIGN_CENTER) };
                enabled(remove, !attachment.uploading && !view.sending);
            }
            visible(self.attachments, !view.attachments.is_empty());
            self.visible_attachments.clone_from(&view.attachments);
        }

        if view.stash.is_empty() {
            visible(self.stash, false);
        } else {
            visible(self.stash, true);
            let label = format!("Stash · {}", view.stash.len());
            unsafe { Rbutton_set_text(self.stash, string(&label).as_ptr()) };
            unsafe {
                Rwidget_set_tooltip(self.stash, c"Stashed drafts".as_ptr());
            }
        }

        if switched || self.draft_revision != Some(view.draft_revision) {
            self.draft_revision = Some(view.draft_revision);
            if !editor_text_matches(self.editor, &view.draft) {
                unsafe { Rtext_editor_set_text(self.editor, string(&view.draft).as_ptr()) };
            }
            self.sent_draft = editor_text(self.editor);
        }
        let hint = if !view.blocked_reason.is_empty() {
            &view.blocked_reason
        } else {
            &view.send_hint
        };
        set_label(self.hint, hint);
        visible(self.hint, !hint.is_empty());
        self.availability(view, sending);
    }
}

fn command_secondary(builtin: bool, description: &str) -> String {
    let mut secondary = String::new();
    if builtin {
        secondary.push_str("builtin");
    }
    if !description.is_empty() {
        if !secondary.is_empty() {
            secondary.push_str(" · ");
        }
        secondary.push_str(description);
    }
    secondary
}
