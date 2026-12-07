//! Headless UI integration tests driven by `iced_test`, plus review captures:
//! `capture` writes PNGs to `target/ui-snapshots/` for a person to look at.
//! Captures are not compared with anything (font rasterization differs per
//! OS, so baselines would not travel); layout is checked by geometry asserts.

use std::sync::Arc;
use std::time::Duration;

use domovoi_core::companion::CompanionLook;
use domovoi_core::view::*;
use domovoi_core::Event;
use iced::Size;
use iced_test::simulator::Simulator;

use crate::app::{App, ComposerPopover, ConnectMode, Message, Overlay, SettingsSection, ViewerKey};
use crate::host::{self, HostMsg};
use domovoi_desktop_host::SecureStore;
use crate::ui::theme::Appearance;

fn snapshot_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots")
}

/// Renders `app` at its `window_size` and writes `<name>-<renderer>.png` for review.
fn capture(app: &App, name: &str) {
    let dir = snapshot_dir();
    std::fs::create_dir_all(&dir).unwrap();
    // `matches_image` only writes when no file exists, so clear this name's last capture.
    for renderer in ["wgpu", "tiny-skia"] {
        let _ = std::fs::remove_file(dir.join(format!("{name}-{renderer}.png")));
    }
    let theme = app.theme();
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), app.window_size, crate::views::view(app));
    let snap = ui.snapshot(&theme).unwrap();
    snap.matches_image(dir.join(name)).unwrap();
}

fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(app));
        ui.click(label).unwrap();
        ui.into_messages().collect()
    };
    for m in messages {
        let _ = app.update(m);
    }
}

#[test]
fn plan_diagram_loads_when_visible_and_opens_its_artifact() {
    use crate::views::markdown::{MdAction, render_blocks};
    use iced::widget::{Space, column, scrollable};

    let (app, _) = App::new();
    let block = MarkdownBlock {
        kind: "code".into(),
        language: "mermaid".into(),
        text: "flowchart LR\nA-->B".into(),
        fence_closed: true,
        artifact_id: Some("plan-diagram:test:1".into()),
        ..Default::default()
    };
    let blocks = [block];
    let render = || render_blocks(&blocks, 14.0, app.colors(), &[], &app.images, &app.failed_images, |action| action);
    let redraw = || iced::Event::Window(iced::window::Event::RedrawRequested(iced::time::Instant::now()));
    let size = Size::new(560.0, 360.0);
    let mut hidden = Simulator::with_size(crate::ui::fonts::settings(), size, scrollable(column![
        Space::new().height(900.0),
        render(),
    ]));
    hidden.simulate([redraw()]);
    assert!(hidden.into_messages().next().is_none());

    let mut visible = Simulator::with_size(crate::ui::fonts::settings(), size, render());
    visible.simulate([redraw(), redraw()]);
    visible.click("Open in Artifacts").unwrap();
    let actions: Vec<_> = visible.into_messages().collect();
    assert!(matches!(actions.as_slice(), [
        MdAction::LoadDiagram { source, .. },
        MdAction::OpenArtifact { artifact_id, code: false },
    ] if source == "flowchart LR\nA-->B" && artifact_id == "plan-diagram:test:1"), "{actions:?}");
}

fn sample_connected_vm() -> ViewModel {
    let proj_icon = ProjectIconView {
        kind: "text".into(),
        text: "DM".into(),
        color: "amber".into(),
        project_id: "p1".into(),
        ..Default::default()
    };
    let row1 = ThreadRowView {
        project_icon: proj_icon.clone(),
        id: "t1".into(),
        project_id: "p1".into(),
        project_title: "t5code".into(),
        title: "Build cross-platform Iced client".into(),
        model_label: "Claude Opus".into(),
        status_label: "Needs you".into(),
        status: "approval".into(),
        unread: true,
        pinned: true,
        branch: Some("feat/iced-client".into()),
        age: "2m".into(),
        plan_ready: true,
        pull_request: "#42".into(),
        ..Default::default()
    };
    let row2 = ThreadRowView {
        project_icon: proj_icon.clone(),
        id: "t2".into(),
        project_id: "p1".into(),
        project_title: "t5code".into(),
        title: "Audit iroh relay reconnects".into(),
        model_label: "Codex".into(),
        status_label: "Working 1m".into(),
        status: "working".into(),
        age: "14m".into(),
        ..Default::default()
    };

    let look = CompanionLook {
        body: "amber".into(),
        eye_shape: "round".into(),
        pupil: "ink".into(),
        pupil_size: "medium".into(),
        antenna: true,
        ears: "round".into(),
        eyebrows: true,
        energy: "normal".into(),
        blink: "normal".into(),
        follow: true,
    };

    ViewModel {
        connection: ConnectionView {
            state: "connected".into(),
            server_url: "http://127.0.0.1:13773".into(),
            server_version: "0.1.0".into(),
            environment_label: "Mac Studio".into(),
            platform: "macOS arm64".into(),
            active_environment_id: "env1".into(),
            remote: true,
            path: "direct".into(),
            rtt_ms: 14,
            environments: vec![EnvironmentView {
                id: "env1".into(),
                label: "Mac Studio".into(),
                detail: "Remote · 3f2a9c".into(),
                remote: true,
                active: true,
                server_id: "srv1".into(),
                companion: CompanionLookView { look: look.clone(), custom: true },
            }],
            companion: CompanionLookView { look, custom: true },
            activity: ActivityView { working: 1, attention: 1, ..Default::default() },
            local_server: None,
            link_request: None,
            ..Default::default()
        },
        sidebar: SidebarView {
            grouping: "status".into(),
            sections: vec![
                SidebarSectionView {
                    kind: "inbox".into(),
                    title: "Inbox".into(),
                    count: 1,
                    expanded: true,
                    rows: vec![row1.clone()],
                    hidden_count: 0,
                },
                SidebarSectionView {
                    kind: "running".into(),
                    title: "Running".into(),
                    count: 1,
                    expanded: true,
                    rows: vec![row2.clone()],
                    hidden_count: 0,
                },
            ],
            projects: vec![SidebarProjectView {
                id: "p1".into(),
                title: "t5code".into(),
                workspace_root: "/Users/dev/t5code".into(),
                icon: proj_icon,
                expanded: true,
                threads: vec![row1, row2],
                ..Default::default()
            }],
            selected_thread_id: Some("t1".into()),
            selected_project_id: Some("p1".into()),
            threads_needing_attention: 1,
            ..Default::default()
        },
        route: "thread".into(),
        thread: Some(ThreadPageView {
            id: "t1".into(),
            title: "Build cross-platform Iced client".into(),
            project_id: "p1".into(),
            project_title: "t5code".into(),
            branch: Some("feat/iced-client".into()),
            model_label: "Claude Opus".into(),
            runtime_mode: "auto-accept-edits".into(),
            interaction_mode: "default".into(),
            status: "approval".into(),
            can_fork: true,
            artifact_count: 1,
            context: Some(ContextUsageView {
                used_tokens: 48_000,
                max_tokens: 200_000,
                percent: 24,
                label: "48k of 200k tokens".into(),
                remaining_label: "152k left".into(),
                cost: "$0.34".into(),
                can_compact: true,
                ..Default::default()
            }),
            items: vec![
                ItemView {
                    id: "u1".into(),
                    kind: "user".into(),
                    text: "Create the cross-platform Iced client using the Hearth palette.".into(),
                    ..Default::default()
                },
                ItemView {
                    id: "s1".into(),
                    kind: "command".into(),
                    verb: "Ran".into(),
                    icon: "command".into(),
                    title: "cargo test -p domovoi-iced".into(),
                    mono: true,
                    badge: "exit 0".into(),
                    group: "g1".into(),
                    group_summary: "Ran 1 command · edited 2 files".into(),
                    expandable: true,
                    output: Some(Arc::from("test result: ok. 12 passed; 0 failed")),
                    ..Default::default()
                },
                ItemView {
                    id: "a1".into(),
                    kind: "assistant".into(),
                    text: "Implemented `apps/domovoi-iced` with the Hearth palette.".into(),
                    blocks: Arc::new(vec![
                        MarkdownBlock {
                            kind: "heading".into(),
                            level: 2,
                            text: "Hearth Design System".into(),
                            ..Default::default()
                        },
                        MarkdownBlock {
                            kind: "paragraph".into(),
                            runs: vec![
                                MarkdownRun { text: "Built ".into(), ..Default::default() },
                                MarkdownRun { text: "apps/domovoi-iced".into(), code: true, ..Default::default() },
                                MarkdownRun { text: " driving ".into(), ..Default::default() },
                                MarkdownRun { text: "domovoi-core".into(), bold: true, ..Default::default() },
                                MarkdownRun { text: " directly in Rust.".into(), ..Default::default() },
                            ],
                            ..Default::default()
                        },
                        MarkdownBlock {
                            kind: "code".into(),
                            language: "rust".into(),
                            text: "pub fn theme(dark: bool) -> Theme {\n    hearth(dark)\n}".into(),
                            spans: vec![
                                CodeSpan { text: "pub fn ".into(), kind: "keyword".into() },
                                CodeSpan { text: "theme".into(), kind: "function".into() },
                                CodeSpan { text: "(dark: bool) -> ".into(), kind: "plain".into() },
                                CodeSpan { text: "Theme".into(), kind: "type".into() },
                                CodeSpan { text: " {\n    hearth(dark)\n}".into(), kind: "plain".into() },
                            ],
                            fence_closed: true,
                            ..Default::default()
                        },
                    ]),
                    can_fork_here: true,
                    run_duration_ms: 8_400,
                    ..Default::default()
                },
            ],
            pending_requests: vec![RequestView {
                id: "req1".into(),
                kind: "command".into(),
                prompt: "Run `cargo clippy --workspace`?".into(),
                detail: Some("cargo clippy --workspace --lib --bins".into()),
                session_label: "Allow for Thread".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        composer: ComposerView {
            placeholder: "Message the agent…".into(),
            selected_model: Some(ModelOption {
                instance_id: "claude".into(),
                model: "claude-opus".into(),
                label: "Claude Opus".into(),
            }),
            efforts: vec![
                ChoiceView { value: "low".into(), label: "Low".into() },
                ChoiceView { value: "high".into(), label: "High".into() },
            ],
            selected_effort: Some("high".into()),
            effort_label: "Effort".into(),
            runtime_modes: vec![
                ChoiceView { value: "approval-required".into(), label: "Ask".into() },
                ChoiceView { value: "auto-accept-edits".into(), label: "Auto-edit".into() },
                ChoiceView { value: "full-access".into(), label: "Full access".into() },
            ],
            runtime_mode: "auto-accept-edits".into(),
            interaction_mode: "default".into(),
            shows_interaction_mode: true,
            can_send: true,
            ..Default::default()
        },
        panel: PanelView {
            open: true,
            tab: "diff".into(),
            diff: DiffPanelView {
                sources: vec![ChoiceView { value: "working".into(), label: "Working tree".into() }],
                selected_source: "working".into(),
                files: vec![DiffFileView {
                    path: "apps/domovoi-iced/src/ui/theme.rs".into(),
                    change: "added".into(),
                    additions: 12,
                    deletions: 1,
                    hunks: vec![DiffHunkView {
                        header: "@@ -1,3 +1,5 @@".into(),
                        lines: vec![
                            DiffLineView { kind: "ctx".into(), old_line: Some(1), new_line: Some(1), text: "pub const DARK: Hearth = Hearth {".into() },
                            DiffLineView { kind: "del".into(), old_line: Some(2), new_line: None, text: "    accent: color!(0xE8A33D),".into() },
                            DiffLineView { kind: "add".into(), old_line: None, new_line: Some(2), text: "    accent: color!(0xF29932),".into() },
                        ],
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            },
            terminal: TerminalPanelView {
                can_rename: false,
                split: None,
                tabs: vec![TerminalTabView { id: "term1".into(), label: "zsh".into(), running: true, active: true }],
                active: Some(TerminalScreenView {
                    watching: false,
                    restored: false,
                    has_saved_screen: false,
                    id: "term1".into(),
                    rows: 24,
                    cols: 80,
                    lines: vec![
                        TerminalLineView {
                            spans: vec![
                                TerminalSpanView { text: "dev@hearth".into(), fg: 2, bg: -1, bold: true, ..Default::default() },
                                TerminalSpanView { text: " ~/t5code $ ".into(), fg: -1, bg: -1, ..Default::default() },
                                TerminalSpanView { text: "cargo test -p domovoi-iced".into(), fg: 6, bg: -1, ..Default::default() },
                            ],
                        },
                        TerminalLineView {
                            spans: vec![TerminalSpanView { text: "test result: ok. 4 passed".into(), fg: 10, bg: -1, ..Default::default() }],
                        },
                    ],
                    cursor_row: 2,
                    cursor_col: 0,
                    cursor_visible: true,
                    ..Default::default()
                }),
            },
            artifacts: ArtifactsPanelView {
                items: vec![ArtifactSummaryView {
                    id: "art1".into(),
                    title: "Hearth Badge".into(),
                    kind: "svg".into(),
                    latest_version: 1,
                    version_count: 1,
                    ..Default::default()
                }],
                active: Some(ActiveArtifactView {
                    id: "art1".into(),
                    title: "Hearth Badge".into(),
                    kind: "svg".into(),
                    version: 1,
                    mode: "preview".into(),
                    source: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"40\" fill=\"#F29932\"/></svg>".into(),
                    ..Default::default()
                }),
            },
            ..Default::default()
        },
        usage: UsageView {
            days: 7,
            range_label: "Last 7 days".into(),
            total_tokens: "14.8M".into(),
            total_cost: "$12.40".into(),
            cache_hit_label: "74%".into(),
            daily_avg_tokens: "2.1M/day".into(),
            sessions: 18,
            turns: 142,
            series: vec![
                UsageSeriesPointView {
                    key: "2026-11-20".into(),
                    label: "Nov 20".into(),
                    detail_label: "Nov 20, 2026".into(),
                    total_tokens: 3_200_000,
                    total_label: "3.2M".into(),
                    cost: "$2.80".into(),
                    by_provider: vec![UsageProviderPointView { provider_key: "claude".into(), provider: "Claude".into(), tokens: 3_200_000 }],
                },
                UsageSeriesPointView {
                    key: "2026-11-21".into(),
                    label: "Nov 21".into(),
                    detail_label: "Nov 21, 2026".into(),
                    total_tokens: 5_100_000,
                    total_label: "5.1M".into(),
                    cost: "$4.60".into(),
                    by_provider: vec![
                        UsageProviderPointView { provider_key: "claude".into(), provider: "Claude".into(), tokens: 3_100_000 },
                        UsageProviderPointView { provider_key: "codex".into(), provider: "Codex".into(), tokens: 2_000_000 },
                    ],
                },
            ],
            ..Default::default()
        },
        settings: SettingsView {
            remote: RemoteAccessView {
                available: true,
                enabled: true,
                running: true,
                endpoint_id: "3f2a9c8b7d6e5f4a".into(),
                state: "online".into(),
                link: "domovoi://connect?ticket=demo&code=1234-5678".into(),
                code: "1234-5678".into(),
                link_expires_at: "in 10m".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
#[cfg(target_os = "macos")]
fn keychain_denial_holds_pairing_link_until_one_explicit_retry() {
    let (mut app, _) = App::new();
    let (retry, mut attempts) = tokio::sync::mpsc::channel(1);
    let _ = app.update(Message::Host(HostMsg::StoreBlocked {
        error: host::StoreOpenError::KeychainUnavailable,
        retry,
    }));
    let link = "domovoi://connect?code=test";
    let _ = app.update(Message::DeepLink(link.into()));
    assert_eq!(app.pending_deep_link.as_deref(), Some(link));
    assert!(app.host.is_none());
    assert_eq!(attempts.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty));
    {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), app.window_size, crate::views::view(&app));
        assert!(ui.find("Keychain Access Needed").is_ok());
        assert!(ui.find("Connect to a Domovoi server").is_err());
    }

    click(&mut app, "Retry");
    let _ = app.update(Message::RetryStore);
    assert_eq!(attempts.try_recv(), Ok(()));
    assert!(attempts.try_recv().is_err());
    assert!(matches!(app.store_startup, crate::app::StoreStartup::Checking));
    assert_eq!(app.pending_deep_link.as_deref(), Some(link));
}

#[test]
fn desktop_ui_screens_and_snapshots() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;

    // 1. Connect screen (Dark + Light + Remote tab click)
    capture(&app, "01-connect-dark");
    click(&mut app, "Remote link (iroh)");
    assert_eq!(app.connect.mode, ConnectMode::Remote);
    app.prefs.appearance = Appearance::Light;
    capture(&app, "01b-connect-light");

    // 2. Main connected workspace with Diff panel (Dark + Light)
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    capture(&app, "02-workspace-diff-dark");
    app.prefs.appearance = Appearance::Light;
    capture(&app, "02b-workspace-diff-light");

    // 3. Terminal canvas & SVG Artifact panel
    app.prefs.appearance = Appearance::Dark;
    app.vm.panel.tab = "terminal".into();
    capture(&app, "03-terminal-dark");
    app.vm.panel.tab = "artifacts".into();
    capture(&app, "04-artifact-svg-dark");

    // 4. Usage page with stacked canvas chart
    app.vm.route = "usage".into();
    capture(&app, "05-usage-dark");

    // 5. Settings: Companion + Remote Access QR
    app.vm.route = "thread".into();
    app.pairing_qr = iced::widget::qr_code::Data::new(&app.vm.settings.remote.link)
        .ok()
        .map(|d| (app.vm.settings.remote.link.clone(), d));
    let _ = app.update(Message::OpenSettings(SettingsSection::Access));
    capture(&app, "06-settings-remote-qr");
    let _ = app.update(Message::OpenSettings(SettingsSection::Companion));
    capture(&app, "07-settings-companion");

    // 6. Composer popover & Command Palette
    let _ = app.update(Message::Overlay(None));
    let _ = app.update(Message::ComposerPopover(Some(ComposerPopover::Permissions)));
    assert_eq!(app.composer_popover, Some(ComposerPopover::Permissions));
}

#[test]
fn sidebar_row_marks_and_artifact_files() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();

    // Thread rows: a live working timer in plan mode, a merged PR, a fork in a worktree, and a snoozed thread.
    let sb = &mut app.vm.sidebar;
    sb.surface_threads = sb.sections[0].rows.clone();
    let inbox = &mut sb.sections[0].rows[0];
    inbox.pull_request_state = "merged".into();
    inbox.relation = "fork".into();
    inbox.in_worktree = true;
    let running = &mut sb.sections[1].rows[0];
    running.plan_mode = true;
    running.working_since_ms = crate::app::now_ms() - 3 * 60_000;
    let mut snoozed = running.clone();
    snoozed.id = "t3".into();
    snoozed.title = "Revisit relay metrics".into();
    snoozed.status = "idle".into();
    snoozed.status_label.clear();
    snoozed.working_since_ms = 0;
    snoozed.snoozed_until_ms = crate::app::now_ms() + 2 * 3_600_000;
    sb.sections[1].rows.push(snoozed);

    // Files: the workspace root; Artifacts: a streaming HTML file artifact, then the file it was written to.
    app.vm.panel.files.root = "/Users/dev/t5code".into();
    app.vm.panel.artifacts.active = None;
    app.vm.panel.artifacts.items.push(ArtifactSummaryView {
        id: "art2".into(),
        title: "Relay dashboard".into(),
        kind: "html".into(),
        latest_version: 1,
        version_count: 1,
        path: Some("dashboard.html".into()),
        streaming: true,
        ..Default::default()
    });
    app.vm.panel.tab = "files".into();
    capture(&app, "08-sidebar-marks-files-root");
    app.vm.panel.tab = "artifacts".into();
    capture(&app, "09-artifacts-streaming");
    app.vm.panel.files.artifact_preview = Some(FilePreviewView {
        path: "dashboard.html".into(),
        text: "<!doctype html>\n<title>Relay dashboard</title>".into(),
        ..Default::default()
    });
    capture(&app, "10-artifact-file-preview");

    // A Git LFS file whose object isn't on the server: its card offers Fetch,
    // and pressing it asks the core to fetch it.
    let oid = "4859402c258b836d02e955d1090e29f586e58b2040504d68afec3d8d43757bba";
    app.vm.panel.tab = "files".into();
    app.vm.panel.files.preview = Some(FilePreviewView {
        path: "assets/hero.png".into(),
        text: format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 2621440\n"),
        size_label: Some("2.5 MB".into()),
        lfs: Some(LfsView {
            oid: oid.into(),
            oid_short: oid[..10].into(),
            size_label: "2.5 MB".into(),
            state: "missing".into(),
            state_label: "Not downloaded".into(),
            message: Some("This file is kept in Git LFS, and its object isn't on the server yet.".into()),
            can_fetch: true,
            fetching: false,
        }),
        ..Default::default()
    });
    capture(&app, "11-files-lfs-not-downloaded");
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    ui.click("Fetch").unwrap();
    let fetch = ui.into_messages().any(|m| matches!(m, Message::Core(e) if matches!(*e, Event::FetchLfsObject { ref path } if path == "assets/hero.png")));
    assert!(fetch, "Fetch asks the core to fetch the object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crux_host_processes_launch_and_emits_deltas() {
    let store = Arc::new(SecureStore::in_memory());
    let (handle, mut rx) = host::start_test_host(store);

    // Initial full snapshot arrives immediately.
    let first = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.unwrap().unwrap();
    assert!(matches!(first, HostMsg::Delta(_)));

    handle.send(Event::Launch {
        surface: "desktop".into(),
        device_label: "TestHost".into(),
        device_os: "macOS".into(),
    });
    handle.send(Event::SetSearch { query: "hello".into() });

    let mut saw_search = false;
    let mut vm = ViewModel::default();
    for _ in 0..20 {
        if let Ok(Some(HostMsg::Delta(delta))) = tokio::time::timeout(Duration::from_millis(150), rx.recv()).await {
            delta.apply(&mut vm);
            if vm.sidebar.search_query == "hello" {
                saw_search = true;
                break;
            }
        }
    }
    assert!(saw_search, "expected Search query delta from live domovoi-core");
    handle.shutdown();
}

#[test]
fn transcript_follows_scrolls_and_nudges() {
    use iced::mouse::{self, ScrollDelta};

    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    {
        let t = app.vm.thread.as_mut().unwrap();
        t.pending_requests.clear();
        for n in 0..60 {
            t.items.push(ItemView { id: format!("r{n}"), kind: "assistant".into(), text: format!("Reply {n}: checked the relay reconnect path again."), ..Default::default() });
        }
        t.working = true;
        t.status = "working".into();
        t.working_since_ms = crate::app::now_ms() - 83_000;
        t.working_activity = Some(WorkingActivityView { kind: Some("command".into()), step_item_id: Some("r59".into()) });
        t.background_tasks = (0..3)
            .map(|n| BackgroundTaskView { id: format!("b{n}"), kind: if n == 0 { "subagent".into() } else { "command".into() }, label: format!("Background job {n}"), status: if n == 1 { "waiting".into() } else { "running".into() }, progress: (n == 2).then(|| "12 of 40 files".into()), child_thread_id: (n == 0).then(|| "child".into()) })
            .collect();
        let window = |label: &str, percent: u32, elapsed: u32, pace: &str| LimitWindowView { label: label.into(), percent, resets: "in 3h".into(), high: percent >= 75, elapsed_percent: elapsed, pace: pace.into(), resets_at: "2026-11-23T20:00:00Z".into() };
        t.usage = Some(SessionUsageView {
            context: Some(ContextUsageView { used_tokens: 96_000, max_tokens: 200_000, percent: 48, label: "96k of 200k".into(), compact_at_percent: 80, ..Default::default() }),
            limits: Some(ProviderLimitsView { provider: "Claude".into(), windows: vec![window("5-hour", 82, 40, "ahead"), window("Weekly", 31, 55, "under")], ..Default::default() }),
            fullest: Some(window("5-hour", 82, 40, "ahead")),
            limit_alert: "caution".into(),
            limits_checked: "now".into(),
            ..Default::default()
        });
    }
    let _ = app.transcript.after_render::<Message>(app.vm.thread.as_ref());
    assert!(app.transcript.following);
    capture(&app, "11-working-background-usage");

    // Wheel up over the transcript: it stops following and offers the way back.
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        ui.point_at(iced::Point::new(880.0, 500.0));
        ui.simulate([iced::Event::Mouse(mouse::Event::WheelScrolled { delta: ScrollDelta::Lines { x: 0.0, y: 12.0 } })]);
        ui.into_messages().collect()
    };
    assert!(messages.iter().any(|m| matches!(m, Message::TranscriptScrolled(_))), "{messages:?}");
    for m in messages {
        let _ = app.update(m);
    }
    assert!(!app.transcript.following);
    capture(&app, "12-transcript-scrolled-up");

    // A new reply while reading above: a nudge, which jumps back down.
    app.vm.thread.as_mut().unwrap().items.push(ItemView { id: "r60".into(), kind: "assistant".into(), text: "Done.".into(), ..Default::default() });
    let _ = app.transcript.after_render::<Message>(app.vm.thread.as_ref());
    assert!(app.transcript.unseen);
    click(&mut app, "New messages");
    assert!(app.transcript.following && !app.transcript.unseen);
}

/// A small PNG, as a downloaded image's bytes.
fn png_bytes(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let pixels: Vec<u8> = (0..w * h).flat_map(|_| rgb).collect();
        writer.write_image_data(&pixels).unwrap();
    }
    out
}

fn loaded(app: &mut App, url: &str, rgb: [u8; 3]) {
    let _ = app.update(Message::Host(HostMsg::ImageLoaded { url: url.into(), handle: iced::widget::image::Handle::from_bytes(png_bytes(64, 48, rgb)) }));
}

fn shot(n: usize) -> ImageView {
    ImageView { name: format!("shot-{n}.png"), url: format!("http://127.0.0.1:13773/api/assets/tok/shot-{n}.png"), ..Default::default() }
}

fn viewer_index(app: &App) -> Option<usize> {
    match &app.overlay {
        Some(Overlay::ImageViewer { index, .. }) => Some(*index),
        _ => None,
    }
}

#[test]
fn transcript_images_open_in_the_viewer() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    let five: Vec<ImageView> = (0..5).map(shot).collect();
    let viewed = vec![shot(10), shot(11), shot(12)];
    {
        let t = app.vm.thread.as_mut().unwrap();
        t.pending_requests.clear();
        t.items = vec![
            ItemView { id: "u1".into(), kind: "user".into(), text: "These five screens look off".into(), images: five.clone(), ..Default::default() },
            ItemView { id: "s1".into(), kind: "tool".into(), icon: "image".into(), verb: "Viewed".into(), title: "shot-10.png".into(), group: "g1".into(), group_summary: "Viewed 3 images".into(), images: vec![shot(10)], group_images: viewed.clone(), ..Default::default() },
            ItemView { id: "s2".into(), kind: "tool".into(), icon: "image".into(), verb: "Viewed".into(), title: "shot-11.png".into(), group: "g1".into(), images: vec![shot(11), shot(12)], ..Default::default() },
        ];
    }
    let colors = [[220, 90, 70], [80, 160, 220], [90, 200, 120], [230, 190, 60], [170, 110, 220]];
    for (i, img) in five.iter().enumerate().take(4) {
        loaded(&mut app, &img.url, colors[i]);
    }
    // The fifth is still loading; one the steps viewed failed.
    loaded(&mut app, &viewed[0].url, colors[4]);
    loaded(&mut app, &viewed[1].url, colors[1]);
    let _ = app.update(Message::Host(HostMsg::ImageFailed { url: viewed[2].url.clone() }));
    assert!(app.failed_images.contains(&viewed[2].url));
    capture(&app, "13-transcript-images");

    // Three show; the third says two more, and opens the viewer on itself.
    click(&mut app, "+2");
    assert_eq!(viewer_index(&app), Some(2));
    capture(&app, "14-image-viewer");

    // ←/→ stop at the ends; Home/End and the filmstrip jump.
    let key = |app: &mut App, k: ViewerKey| {
        let _ = app.update(Message::ViewerKey(k));
    };
    key(&mut app, ViewerKey::Next);
    key(&mut app, ViewerKey::Next);
    key(&mut app, ViewerKey::Next);
    assert_eq!(viewer_index(&app), Some(4));
    key(&mut app, ViewerKey::First);
    key(&mut app, ViewerKey::Previous);
    assert_eq!(viewer_index(&app), Some(0));
    key(&mut app, ViewerKey::Last);
    assert_eq!(viewer_index(&app), Some(4));
    let _ = app.update(Message::ShowImage(1));
    assert_eq!(viewer_index(&app), Some(1));
    // The image still loading says so.
    let _ = app.update(Message::ShowImage(4));
    capture(&app, "15-image-viewer-loading");
    let _ = app.update(Message::Escape);
    assert!(app.overlay.is_none());
    // Closed, the keys do nothing.
    key(&mut app, ViewerKey::Next);
    assert!(app.overlay.is_none());

    // Open, a group shows each step's images instead of the strip, and the
    // failed one offers Retry, which asks again.
    let _ = app.update(Message::ToggleGroup("g1".into()));
    capture(&app, "16-step-images-retry");
    click(&mut app, "Retry");
    assert!(!app.failed_images.contains(&viewed[2].url));

    // A thumbnail's menu opens the viewer where it was.
    let _ = app.update(Message::Overlay(Some(Overlay::ImageMenu { images: five.clone(), index: 3 })));
    capture(&app, "17-image-menu");
    click(&mut app, "Open");
    assert_eq!(viewer_index(&app), Some(3));
}

#[test]
fn image_cache_lets_go_only_of_what_nothing_shows() {
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    let kept: Vec<ImageView> = (0..3).map(shot).collect();
    app.vm.thread.as_mut().unwrap().items.push(ItemView { id: "u9".into(), kind: "user".into(), images: kept.clone(), ..Default::default() });
    for img in &kept {
        loaded(&mut app, &img.url, [10, 10, 10]);
    }
    for n in 0..crate::app::IMAGE_CACHE_LIMIT {
        loaded(&mut app, &format!("http://127.0.0.1:13773/api/assets/tok/old-{n}.png"), [10, 10, 10]);
    }
    assert!(app.images.len() <= crate::app::IMAGE_CACHE_LIMIT);
    for img in &kept {
        assert!(app.images.contains_key(&img.url), "{} is still shown, so it stays", img.url);
    }
    assert!(!app.images.contains_key("http://127.0.0.1:13773/api/assets/tok/old-0.png"));
    assert!(app.wanted_media().contains(&kept[0].url));

    // A failed one that loads after all stops being failed.
    let _ = app.update(Message::Host(HostMsg::ImageFailed { url: kept[1].url.clone() }));
    loaded(&mut app, &kept[1].url, [10, 10, 10]);
    assert!(!app.failed_images.contains(&kept[1].url));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_image_fetch_can_be_asked_for_again() {
    let store = Arc::new(SecureStore::in_memory());
    let (handle, mut rx) = host::start_test_host(store);
    // Nothing listens on the discard port, so the fetch fails at once.
    let url = "http://127.0.0.1:9/api/assets/tok/a.png".to_owned();
    for attempt in 0..2 {
        handle.fetch_image(url.clone());
        let failed = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match rx.recv().await {
                    Some(HostMsg::ImageFailed { url: u }) if u == url => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        })
        .await;
        assert_eq!(failed, Ok(true), "attempt {attempt}: the host reports the failure (and doesn't remember it)");
    }
    handle.shutdown();
}

fn messages_after_click(app: &App, label: &str) -> Vec<Message> {
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(app));
    ui.click(label).unwrap();
    ui.into_messages().collect()
}

#[test]
fn the_composer_opens_the_issue_picker_and_attaches_the_selected_result() {
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    app.vm.route = "new-thread".into();
    app.vm.thread = None;
    app.vm.composer.issue_available = true;
    let messages = messages_after_click(&app, "Attach issue");
    assert!(messages.iter().any(|message| matches!(
        message, Message::Core(event) if matches!(**event, Event::OpenIssuePicker { project_id: None, from_draft: false })
    )));

    app.vm.composer.issue_picker = Some(IssuePickerView {
        issue_picker_project: "Calculator".into(),
        issue_picker_rows: vec![IssueRowView {
            issue_id: "issue-12".into(), issue_label: "#12 Fix the parser".into(),
            issue_source: "github.com · owner/repo".into(), ..Default::default()
        }],
        ..Default::default()
    });
    let messages = messages_after_click(&app, "Attach");
    assert!(messages.iter().any(|message| matches!(
        message, Message::Core(event) if matches!(event.as_ref(), Event::SelectIssuePickerResult { issue_id } if issue_id == "issue-12")
    )));
}

#[test]
fn required_questions_hold_submit_until_answered() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    app.vm.thread.as_mut().unwrap().pending_requests = vec![RequestView {
        id: "req-q".into(),
        kind: "user_input".into(),
        prompt: "A few questions before I start".into(),
        questions: vec![
            QuestionView {
                id: "db".into(),
                header: "Storage".into(),
                question: "Which database should the cache use?".into(),
                required: true,
                options: vec![
                    QuestionOptionView { label: "SQLite".into(), value: "sqlite".into(), description: "One file next to the binary".into() },
                    QuestionOptionView { label: "Postgres".into(), value: "postgres".into(), description: String::new() },
                ],
                ..Default::default()
            },
            QuestionView { id: "notes".into(), question: "Anything else?".into(), allow_custom_answer: true, ..Default::default() },
        ],
        ..Default::default()
    }];
    capture(&app, "18-question-required-unanswered");

    // Nothing answered: Submit sends nothing, and neither does Enter in the optional field.
    let pressed = messages_after_click(&app, "Submit Answer");
    assert!(!pressed.iter().any(|m| matches!(m, Message::QuestionSubmit { .. })), "{pressed:?}");
    let _ = app.update(Message::QuestionCustomChanged { request_id: "req-q".into(), question_id: "notes".into(), text: "keep it small".into() });
    let _ = app.update(Message::QuestionSubmit { request_id: "req-q".into() });
    assert!(app.question_drafts.contains_key("req-q"), "an unanswered required question keeps the card");

    // Answering it lets Submit through, which hands over the answers.
    click(&mut app, "SQLite");
    capture(&app, "19-question-required-answered");
    let pressed = messages_after_click(&app, "Submit Answer");
    assert!(pressed.iter().any(|m| matches!(m, Message::QuestionSubmit { request_id } if request_id == "req-q")), "{pressed:?}");
    for m in pressed {
        let _ = app.update(m);
    }
    assert!(!app.question_drafts.contains_key("req-q"));
}

#[test]
fn plan_and_checklist_strip_and_turn_rows() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    let para = |t: &str| MarkdownBlock { kind: "paragraph".into(), runs: vec![MarkdownRun { text: t.into(), ..Default::default() }], ..Default::default() };
    let todo = |t: &str, s: &str| TodoView { text: t.into(), status: s.into() };
    {
        let t = app.vm.thread.as_mut().unwrap();
        t.pending_requests.clear();
        t.status = "idle".into();
        // Long enough that the open panel scrolls instead of pushing the transcript away.
        let mut blocks = vec![MarkdownBlock { kind: "heading".into(), level: 3, text: "Steps".into(), ..Default::default() }, para("Reconnect at once after a sleep, and keep the outbox while offline.")];
        blocks.extend((1..=14).map(|n| MarkdownBlock { kind: "list_item".into(), ordered: true, number: n, runs: vec![MarkdownRun { text: format!("Step {n} of the reconnect work"), ..Default::default() }], ..Default::default() }));
        t.plan = Some(PlanProgressView {
            plan_id: "plan-1".into(),
            label: "Plan: relay reconnects".into(),
            blocks: Arc::new(blocks),
            can_implement: true,
        });
        t.tasks = Some(TaskProgressView {
            done: 2,
            total: 4,
            current: "Write the tests".into(),
            label: "Tasks 2/4 · Write the tests".into(),
            previous_run: true,
            explanation: Some("From the last turn.".into()),
            todos: Arc::new(vec![todo("Find the reconnect path", "completed"), todo("Add the probe", "completed"), todo("Write the tests", "in_progress"), todo("Update the docs", "pending")]),
        });
        let started = crate::app::now_ms() - 95_000;
        t.items = vec![
            ItemView { id: "u1".into(), kind: "user".into(), text: "Make reconnects faster after sleep.".into(), ..Default::default() },
            ItemView { id: "c1".into(), kind: "command".into(), status: "completed".into(), verb: "Ran".into(), icon: "command".into(), title: "cargo test -p domovoi-core".into(), mono: true, exit_code: Some(0), ..Default::default() },
            ItemView { id: "f1".into(), kind: "file_change".into(), status: "completed".into(), verb: "Edited".into(), icon: "edit".into(), title: "dashboard.html".into(), mono: true, artifact_paths: vec!["dashboard.html".into()], ..Default::default() },
            ItemView { id: "a1".into(), kind: "assistant".into(), text: "Reconnects now start as soon as the machine wakes.".into(), run_started_ms: started, run_duration_ms: 83_000, ..Default::default() },
            ItemView {
                id: "cp1".into(),
                kind: "checkpoint".into(),
                title: "Turn 3".into(),
                checkpoint: Some(CheckpointView { id: "cp1".into(), turn_count: 3, label: "Checkpoint · turn 3".into(), files_changed: 2, additions: 41, deletions: 7, can_revert: true, ..Default::default() }),
                ..Default::default()
            },
        ];
    }
    capture(&app, "20-progress-strip-closed");

    // The strip opens on the plan and the to-dos; Implement carries it out and closes it.
    click(&mut app, "Plan: relay reconnects · Tasks 2/4 · Write the tests");
    assert_eq!(app.progress_open.as_deref(), Some("t1"));
    capture(&app, "21-progress-strip-open");
    let pressed = messages_after_click(&app, "Implement Plan");
    assert!(pressed.iter().any(|m| matches!(m, Message::ImplementPlan(id) if id == "plan-1")), "{pressed:?}");
    for m in pressed {
        let _ = app.update(m);
    }
    assert!(app.progress_open.is_none());

    // A checkpoint's diff is asked for by its turn when the core names no source.
    let pressed = messages_after_click(&app, "View diff");
    assert!(pressed.iter().any(|m| matches!(m, Message::ViewDiff(s) if s == "turn:3")), "{pressed:?}");
    // A page an edit wrote opens in the Artifacts panel.
    let pressed = messages_after_click(&app, "Open preview");
    assert!(pressed.iter().any(|m| matches!(m, Message::PreviewArtifactFile(p) if p == "dashboard.html")), "{pressed:?}");
}

#[test]
fn secret_requests_take_a_hidden_value_and_links_open_in_the_browser() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();
    {
        let t = app.vm.thread.as_mut().unwrap();
        t.pending_requests.clear();
        t.secret_requests = vec![SecretRequestView {
            item_id: "s1".into(),
            label: "OpenAI API key".into(),
            reason: "To run the integration tests against the API.".into(),
            url: Some("https://platform.openai.com/api-keys".into()),
            placeholder: "sk-...".into(),
            delivery: "file".into(),
            hint: "Stored on the server; the agent reads it from a private file, gone after 24 hours.".into(),
            sending: false,
        }];
        t.links = vec![
            WorkLinkView { kind: "pull_request".into(), label: "#42".into(), title: "Iced client".into(), url: "https://github.com/o/r/pull/42".into(), state: "open".into(), pr_key: String::new() },
            WorkLinkView { kind: "issue".into(), label: "ENG-7".into(), title: "Desktop app".into(), url: "https://linear.app/o/issue/ENG-7".into(), state: String::new(), pr_key: String::new() },
        ];
    }
    capture(&app, "26-secret-request-empty");

    // Nothing typed: Save sends nothing.
    let pressed = messages_after_click(&app, "Save Secret");
    assert!(!pressed.iter().any(|m| matches!(m, Message::SecretSubmit { .. })), "{pressed:?}");

    // Typed: shown as dots, and never in a message's debug output.
    let _ = app.update(Message::SecretChanged { item_id: "s1".into(), value: crate::app::SecretText("sk-test-123".into()) });
    capture(&app, "27-secret-request-typed");
    let pressed = messages_after_click(&app, "Save Secret");
    assert!(pressed.iter().any(|m| matches!(m, Message::SecretSubmit { item_id } if item_id == "s1")), "{pressed:?}");
    let typed = Message::SecretChanged { item_id: "s1".into(), value: crate::app::SecretText("sk-test-123".into()) };
    assert!(!format!("{typed:?}").contains("sk-test-123"));
    for m in pressed {
        let _ = app.update(m);
    }
    assert!(!app.secret_drafts.contains_key("s1"), "sent, then forgotten here");

    // Decline goes to the core; the link to get one and the linked work open in the browser.
    let pressed = messages_after_click(&app, "Decline");
    assert!(pressed.iter().any(|m| matches!(m, Message::Core(e) if matches!(&**e, Event::DeclineSecret { item_id } if item_id == "s1"))), "{pressed:?}");
    let pressed = messages_after_click(&app, "Get one");
    assert!(pressed.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == "https://platform.openai.com/api-keys")), "{pressed:?}");
    let pressed = messages_after_click(&app, "ENG-7");
    assert!(pressed.iter().any(|m| matches!(m, Message::OpenUrl(u) if u == "https://linear.app/o/issue/ENG-7")), "{pressed:?}");

    // Sending: the buttons wait; once the card is gone, nothing typed is kept.
    let _ = app.update(Message::SecretChanged { item_id: "s1".into(), value: crate::app::SecretText("again".into()) });
    app.vm.thread.as_mut().unwrap().secret_requests[0].sending = true;
    let pressed = messages_after_click(&app, "Saving…");
    assert!(!pressed.iter().any(|m| matches!(m, Message::SecretSubmit { .. })), "{pressed:?}");
}

fn local_server() -> LocalServerView {
    LocalServerView { label: "Piotr’s MacBook Pro".into(), url: "http://127.0.0.1:13773".into() }
}

#[test]
fn connect_screen_offers_the_server_on_this_computer() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;

    // Without one, the screen has no such card.
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    assert!(ui.find("SERVER ON THIS COMPUTER").is_err());
    drop(ui);

    // First run: nothing saved, and a server runs here.
    app.vm.connection = ConnectionView { state: "disconnected".into(), local_server: Some(local_server()), link_request: None, ..Default::default() };
    capture(&app, "28-connect-local-server-first-run");
    // The card's Connect is the first on the screen, above the form's.
    let pressed = messages_after_click(&app, "Connect");
    assert!(matches!(pressed.as_slice(), [Message::ConnectLocal]), "{pressed:?}");

    // With saved servers (here: adding one while connected), the card is above their list.
    app.vm = sample_connected_vm();
    app.vm.connection.local_server = Some(local_server());
    let _ = app.update(Message::ShowAddServer(true));
    capture(&app, "29-connect-local-server-above-saved");
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    let mut top_of = |shown: &str| ui.find(shown).unwrap().visible_bounds().unwrap().y;
    let (card, line, caption, saved) = (top_of("SERVER ON THIS COMPUTER"), top_of("Piotr’s MacBook Pro · http://127.0.0.1:13773"), top_of("No pairing code needed."), top_of("SAVED SERVERS"));
    assert!(card < line && line < caption && caption < saved, "{card} {line} {caption} {saved}");
    drop(ui);
    let pressed = messages_after_click(&app, "Connect");
    assert!(matches!(pressed.as_slice(), [Message::ConnectLocal]), "{pressed:?}");

    // While something connects, its button waits like the others.
    app.vm.connection.state = "connecting".into();
    let pressed = messages_after_click(&app, "Connect");
    assert!(pressed.is_empty(), "{pressed:?}");
}

/// What a click at `at` sends.
fn messages_after_click_at(app: &App, at: iced::Point) -> Vec<Message> {
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(app));
    ui.point_at(at);
    let _ = ui.simulate(iced_test::simulator::click());
    ui.into_messages().collect()
}

#[test]
fn a_link_from_outside_asks_before_anything_connects() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();

    // Places that take a click while no dialog is up: the top bar, the sidebar, the composer.
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    let beside: Vec<iced::Point> = ["Usage", "Audit iroh relay reconnects", "Send"].into_iter().map(|shown| ui.find(shown).unwrap().visible_bounds().unwrap().center()).collect();
    drop(ui);
    for at in &beside {
        assert!(!messages_after_click_at(&app, *at).is_empty(), "{at:?} takes a click");
    }

    // A server not saved here, over the connected workspace: the key and the link's own name.
    app.vm.connection.link_request = Some(LinkRequestView {
        id: 7,
        title: "Connect to a new server?".into(),
        message: "A link asks this app to connect to a server that is not saved here. Connect only if you made this link on your own server: a server you connect to sees what you send it, and this app shows what it sends back. The name in a link is whatever its author wrote.".into(),
        confirm_label: "Connect".into(),
        endpoint: "9c41e07ab2".into(),
        link_name: "Build box".into(),
        known_label: String::new(),
    });
    capture(&app, "30-link-dialog-new-server");
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    for shown in ["Connect to a new server?", "Server key", "9c41e07ab2…", "Name in the link", "Build box"] {
        assert!(ui.find(shown).is_ok(), "{shown}");
    }
    assert!(ui.find("Saved here as").is_err());
    drop(ui);

    // Only the two buttons answer, each with the request's id.
    let pressed = messages_after_click(&app, "Cancel");
    assert!(matches!(pressed.as_slice(), [Message::AnswerLink { id: 7, accept: false }]), "{pressed:?}");
    let pressed = messages_after_click(&app, "Connect");
    assert!(matches!(pressed.as_slice(), [Message::AnswerLink { id: 7, accept: true }]), "{pressed:?}");
    // A click beside the dialog answers nothing and reaches nothing under it.
    for at in &beside {
        let pressed = messages_after_click_at(&app, *at);
        assert!(pressed.is_empty(), "{at:?}: {pressed:?}");
    }

    // Escape goes to the dialog, not to what is open under it.
    let _ = app.update(Message::OpenSettings(SettingsSection::General));
    let _ = app.update(Message::Escape);
    assert!(app.overlay.is_some(), "Escape answers the link and leaves Settings open");
    app.vm.connection.link_request = None;
    let _ = app.update(Message::Escape);
    assert!(app.overlay.is_none());

    // A saved server, over the connect screen: its name here, never the link's.
    app.vm = ViewModel::default();
    app.vm.connection.local_server = Some(local_server());
    app.vm.connection.link_request = Some(LinkRequestView {
        id: 8,
        title: "Connect to Mac Studio?".into(),
        message: "A link asks this app to connect to a server saved here. It carries a pairing code, which signs this device in to it again.".into(),
        confirm_label: "Connect".into(),
        endpoint: "3f2a9c8b7d".into(),
        link_name: "Totally Mac Studio".into(),
        known_label: "Mac Studio".into(),
    });
    capture(&app, "31-link-dialog-saved-server");
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    for shown in ["Connect to Mac Studio?", "Server key", "3f2a9c8b7d…", "Saved here as", "Mac Studio"] {
        assert!(ui.find(shown).is_ok(), "{shown}");
    }
    assert!(ui.find("Name in the link").is_err());
    assert!(ui.find("Totally Mac Studio").is_err());
    drop(ui);
    // The card under the dialog is out of reach while it asks.
    let pressed = messages_after_click(&app, "Cancel");
    assert!(matches!(pressed.as_slice(), [Message::AnswerLink { id: 8, accept: false }]), "{pressed:?}");
    let pressed = messages_after_click_at(&app, iced::Point::new(720.0, 120.0));
    assert!(pressed.is_empty(), "{pressed:?}");
}

#[test]
fn sidebar_grouping_add_menu_and_right_click_thread_actions() {
    use iced::mouse;

    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();

    // Verify center thread header and right panel tab bar align horizontally.
    {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        let header_y = ui.find("Artifacts (1)").unwrap().visible_bounds().unwrap().center().y;
        let panel_tab_y = ui.find("Diff").unwrap().visible_bounds().unwrap().center().y;
        assert!(
            (header_y - panel_tab_y).abs() <= 2.0,
            "thread header ({header_y}) and panel tab bar ({panel_tab_y}) should align"
        );
    }

    // Row 1 split dropdown opens SidebarAddMenu with all workspace/scratch items (no footer).
    {
        let messages: Vec<Message> = {
            let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
            ui.click(iced::widget::Id::new(crate::views::sidebar::ADD_MENU_ID)).unwrap();
            ui.into_messages().collect()
        };
        for m in messages {
            let _ = app.update(m);
        }
    }
    assert_eq!(app.overlay, Some(Overlay::SidebarAddMenu));
    capture(&app, "32-sidebar-add-menu");
    {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        for item in ["New Project…", "Browse Server Folders…", "Import Agent Sessions…", "New Scratch Thread"] {
            assert!(ui.find(item).is_ok(), "missing menu item: {item}");
        }
    }
    let _ = app.update(Message::Overlay(None));

    // Top-bar Server menu exposes "All Servers’ Terminals" toggle (relocated from removed footer).
    let _ = app.update(Message::Overlay(Some(Overlay::ServerMenu)));
    click(&mut app, "All Servers’ Terminals");
    assert!(app.all_terminal_servers, "ServerMenu toggle should enable all_terminal_servers");
    assert_eq!(app.overlay, None, "toggling All Servers’ Terminals should close ServerMenu");
    // Sidebar's All Servers header offers a 1-click "This Server" dismiss button.
    click(&mut app, "This Server");
    assert!(!app.all_terminal_servers);

    // Right-clicking a sidebar thread row opens ThreadMenu for that thread.
    let row_center = {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        ui.find("Audit iroh relay reconnects").unwrap().visible_bounds().unwrap().center()
    };
    let right_clicked: Vec<Message> = {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        ui.point_at(row_center);
        ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
        ]);
        ui.into_messages().collect()
    };
    assert!(
        right_clicked.iter().any(|m| matches!(m, Message::Overlay(Some(Overlay::ThreadMenu(id))) if id == "t2")),
        "right-clicking thread row should open ThreadMenu(t2): {right_clicked:?}"
    );

    // Project grouping view with nested threads and earlier sessions toggle.
    app.vm.sidebar.grouping = "project".into();
    app.vm.sidebar.projects[0].earlier_count = 3;
    capture(&app, "33-sidebar-project-grouping");
}

#[test]
fn settings_scope_grouping_and_server_switching() {
    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.vm = sample_connected_vm();

    // Open Servers tab under THIS DEVICE and verify both scope headers appear.
    let _ = app.update(Message::OpenSettings(SettingsSection::Servers));
    assert_eq!(app.overlay, Some(Overlay::Settings(SettingsSection::Servers)));
    capture(&app, "34-settings-servers");
    {
        let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
        for label in ["THIS DEVICE", "SERVER", "Appearance", "Servers", "SAVED SERVERS", "Configure"] {
            assert!(ui.find(label).is_ok(), "missing expected settings label: {label}");
        }
    }

    // Open server-scoped Providers section and toggle the inline Server Switcher.
    let _ = app.update(Message::OpenSettings(SettingsSection::Providers));
    let _ = app.update(Message::ToggleSettingsServerPicker);
    assert!(app.settings_server_picker_open);
    capture(&app, "35-settings-server-switcher");

    // Selecting another server closes the picker while staying on Providers in Settings.
    let _ = app.update(Message::SelectSettingsServer("e2".into()));
    assert!(!app.settings_server_picker_open);
    assert_eq!(app.overlay, Some(Overlay::Settings(SettingsSection::Providers)));

    // When disconnected, server-scoped sections stay visible with an offline placeholder.
    app.vm.connection.state = "disconnected".into();
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), Size::new(1440.0, 900.0), crate::views::view(&app));
    assert!(ui.find("Reconnect").is_ok(), "disconnected server settings should show Reconnect");
}

#[test]
fn project_work_has_separate_details_and_confirms_merge() {
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    app.vm.route = "pull-requests".into();
    app.vm.pull_requests = sample_pull_requests();
    capture(&app, "22-pull-requests-overview");
    let messages = messages_after_click(&app, "Merge…");
    assert!(messages.iter().any(|message| matches!(message,
        Message::Overlay(Some(Overlay::ConfirmPullRequest { method, .. })) if method == "squash")));
    for message in messages { let _ = app.update(message); }
    capture(&app, "23-pull-request-merge-confirmation");

    app.overlay = None;
    app.window_size = Size::new(900.0, 780.0);
    app.vm.route = "issues".into();
    app.vm.issues.issue_project = Some("p1".into());
    let issue = IssueRowView {
        issue_id: "calc-issue-8".into(),
        issue_label: "#8 Handle blank input".into(),
        issue_state: "Open".into(),
        issue_source: "github.com · acme/calc".into(),
        linked_thread_id: Some("t1".into()),
        ..Default::default()
    };
    app.vm.issues.issue_rows = vec![issue.clone()];
    app.vm.issues.issue_selected = Some(issue);
    app.work_show_detail = true;
    let mut ui = Simulator::with_size(crate::ui::fonts::settings(), app.window_size, crate::views::view(&app));
    assert!(ui.find("Back to List").is_ok());
    assert!(ui.find("Open Thread").is_ok());
}

fn sample_pull_requests() -> PullRequestsView {
    PullRequestsView {
        state_filter: "open".into(),
        items: vec![PullRequestRowView {
            key: "calc-12".into(),
            title: "Fix parser tests".into(),
            repository: "acme/calc".into(),
            number: 12,
            state: "open".into(),
            ..Default::default()
        }],
        selected: Some(PullRequestDetailView {
            key: "calc-12".into(),
            title: "Fix parser tests".into(),
            number: 12,
            repository: "acme/calc".into(),
            state: "open".into(),
            head: "parser".into(),
            base: "main".into(),
            allowed_actions: vec!["merge".into()],
            merge_methods: vec!["squash".into()],
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn sample_issue() -> IssueRowView {
    IssueRowView {
        issue_id: "calc-issue-8".into(),
        issue_label: "#8 Handle blank input".into(),
        issue_state: "Open".into(),
        issue_source: "github.com · acme/calc".into(),
        linked_thread_id: Some("t1".into()),
        ..Default::default()
    }
}

/// Every main screen in both modes at the default and the minimum window
/// size, for before/after review of design changes (`target/ui-snapshots/design-*`).
#[test]
fn design_capture_matrix() {
    type Setup = fn(&mut App);
    let screens: [(&str, Setup); 7] = [
        ("connect", |app| app.vm = ViewModel::default()),
        ("thread", |app| app.vm.route = "thread".into()),
        ("new-thread", |app| {
            app.vm.route = "thread".into();
            app.vm.thread = None;
        }),
        ("pull-requests", |app| {
            app.vm.route = "pull-requests".into();
            app.vm.pull_requests = sample_pull_requests();
        }),
        ("issues", |app| {
            app.vm.route = "issues".into();
            app.vm.issues.issue_project = Some("p1".into());
            app.vm.issues.issue_rows = vec![sample_issue()];
            app.vm.issues.issue_selected = Some(sample_issue());
        }),
        ("usage", |app| app.vm.route = "usage".into()),
        ("settings", |app| {
            let _ = app.update(Message::OpenSettings(SettingsSection::Appearance));
        }),
    ];
    for (name, setup) in screens {
        for (mode, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
            for size in [Size::new(1440.0, 900.0), Size::new(840.0, 560.0)] {
                let (mut app, _) = App::new();
                app.vm = sample_connected_vm();
                app.prefs.appearance = appearance;
                app.window_size = size;
                setup(&mut app);
                capture(&app, &format!("design-{name}-{mode}-{}", size.width));
            }
        }
    }
}

/// The System accent palette with a few platform accents, Increase Contrast,
/// and choosing it in Settings → Appearance.
#[test]
fn system_accent_palette_follows_the_os_accent() {
    use crate::ui::system::SystemPrefs;
    use crate::ui::theme::{PaletteChoice, colors, rgb_u32};

    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    let _ = app.update(Message::OpenSettings(SettingsSection::Appearance));
    let messages = messages_after_click(&app, "System accent");
    assert!(messages.iter().any(|m| matches!(m, Message::Palette(PaletteChoice::SystemAccent))));
    for m in messages {
        let _ = app.update(m);
    }
    assert_eq!(app.prefs.palette, PaletteChoice::SystemAccent);
    // No accent reported yet: seeded from Hearth's ember.
    assert_eq!(app.colors().accent, crate::ui::theme::DARK.accent);

    let _ = app.update(Message::SystemPrefs(SystemPrefs { accent: Some(rgb_u32(0x007AFF)), ..Default::default() }));
    capture(&app, "system-accent-settings-dark");
    let _ = app.update(Message::Overlay(None));
    for (name, accent) in [("blue", 0x007AFF), ("pink", 0xF74F9E), ("green", 0x62BA46)] {
        for (mode, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
            app.prefs.appearance = appearance;
            let _ = app.update(Message::SystemPrefs(SystemPrefs { accent: Some(rgb_u32(accent)), ..Default::default() }));
            // The theme carries the generated palette to every style.
            assert_eq!(colors(&app.theme()), app.colors());
            capture(&app, &format!("system-accent-{name}-{mode}"));
        }
    }
    let _ = app.update(Message::SystemPrefs(SystemPrefs { accent: Some(rgb_u32(0x007AFF)), high_contrast: true, ..Default::default() }));
    capture(&app, "system-accent-blue-light-high-contrast");
    app.prefs.palette = PaletteChoice::Hearth;
    capture(&app, "hearth-light-high-contrast");
}

// Layout geometry: the spacing pass's promises, checked on real layouts.

fn simulator(app: &App) -> Simulator<'_, Message> {
    Simulator::with_size(crate::ui::fonts::settings(), app.window_size, crate::views::view(app))
}

fn bounds_of_id(app: &App, id: &'static str) -> iced::Rectangle {
    simulator(app).find(iced::widget::Id::new(id)).unwrap_or_else(|e| panic!("{id}: {e:?}")).bounds()
}

/// Bounds of the first text reading `content` whose top is at or below `min_y`
/// (skips the top bar's tab of the same name).
fn bounds_of_text(app: &App, content: &str, min_y: f32) -> iced::Rectangle {
    use iced_test::selector::Candidate;
    simulator(app)
        .find(|c: Candidate<'_>| match c {
            Candidate::Text { content: t, bounds, .. } if t == content && bounds.y >= min_y => Some(bounds),
            _ => None,
        })
        .unwrap_or_else(|e| panic!("{content}: {e:?}"))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.5
}

#[test]
fn composer_lines_up_with_the_transcript() {
    use crate::ui::tokens::CONTENT_GUTTER;
    for size in [Size::new(1440.0, 900.0), Size::new(840.0, 560.0), Size::new(2200.0, 1000.0)] {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.vm.route = "thread".into();
        app.window_size = size;
        let transcript = bounds_of_id(&app, crate::views::thread::TRANSCRIPT_ID);
        let card = bounds_of_id(&app, crate::views::composer::CARD_ID);
        // Both keep the gutter inside the same max width, so the card's edges are
        // the transcript content's edges.
        assert!(near(card.x, transcript.x + CONTENT_GUTTER), "{size:?}: card {card:?} transcript {transcript:?}");
        assert!(near(card.width, transcript.width - 2.0 * CONTENT_GUTTER), "{size:?}: card {card:?} transcript {transcript:?}");
    }
}

#[test]
fn settings_dialog_fits_every_window() {
    use crate::ui::tokens::{SETTINGS_H, SETTINGS_W};
    for size in [Size::new(840.0, 560.0), Size::new(1000.0, 700.0), Size::new(1440.0, 900.0)] {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.window_size = size;
        let _ = app.update(Message::OpenSettings(SettingsSection::Appearance));
        let d = bounds_of_id(&app, crate::views::settings::DIALOG_ID);
        assert!(d.x >= 0.0 && d.y >= 0.0 && d.x + d.width <= size.width && d.y + d.height <= size.height, "{size:?}: {d:?}");
        assert!(d.width <= SETTINGS_W && d.height <= SETTINGS_H, "{size:?}: {d:?}");
    }
    // Full size where it fits.
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    app.window_size = Size::new(1440.0, 900.0);
    let _ = app.update(Message::OpenSettings(SettingsSection::Appearance));
    let d = bounds_of_id(&app, crate::views::settings::DIALOG_ID);
    assert!(near(d.width, SETTINGS_W) && near(d.height, SETTINGS_H), "{d:?}");
}

#[test]
fn empty_states_centre_in_their_area() {
    use crate::ui::tokens::{STATUS_BAR, SUB_BAR_HEIGHT, TOP_BAR};
    type Setup = fn(&mut App);
    let cases: [(&str, &str, Setup); 2] = [
        ("thread", "Ready to work", |app| {
            app.vm.route = "thread".into();
            if let Some(t) = app.vm.thread.as_mut() {
                t.items.clear();
                t.pending_sends.clear();
                t.queued.clear();
                t.pending_requests.clear();
                t.secret_requests.clear();
                t.background_tasks.clear();
                t.working = false;
                t.loading = false;
                t.has_earlier = false;
            }
        }),
        ("usage", "No usage yet", |app| {
            app.vm.route = "usage".into();
            app.vm.usage = UsageView::default();
        }),
    ];
    for (name, title, setup) in cases {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.window_size = Size::new(1440.0, 900.0);
        setup(&mut app);
        let t = bounds_of_text(&app, title, TOP_BAR + SUB_BAR_HEIGHT);
        // The area under the page header and above the status bar (the thread's
        // composer takes some of it, hence the tolerance).
        let top = TOP_BAR + SUB_BAR_HEIGHT;
        let bottom = app.window_size.height - STATUS_BAR;
        let centre = (top + bottom) / 2.0;
        let mid = t.y + t.height / 2.0;
        assert!((mid - centre).abs() < (bottom - top) / 5.0, "{name}: title at {mid}, area centre {centre}");
    }
}

#[test]
fn page_titles_share_one_baseline() {
    use crate::ui::tokens::TOP_BAR;
    type Setup = fn(&mut App);
    let pages: [(&str, Setup); 3] = [
        ("Usage", |app| app.vm.route = "usage".into()),
        ("Pull Requests", |app| {
            app.vm.route = "pull-requests".into();
            app.vm.pull_requests = sample_pull_requests();
        }),
        ("Issues", |app| {
            app.vm.route = "issues".into();
            app.vm.issues.issue_project = Some("p1".into());
            app.vm.issues.issue_rows = vec![sample_issue()];
        }),
    ];
    let mut tops = Vec::new();
    for (title, setup) in pages {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.window_size = Size::new(1440.0, 900.0);
        setup(&mut app);
        let b = bounds_of_text(&app, title, TOP_BAR + 1.0);
        tops.push((title, b.y, b.height));
    }
    let (_, y0, h0) = tops[0];
    for (title, y, h) in &tops {
        assert!(near(*y, y0) && near(*h, h0), "{title} title at y={y} h={h}, Usage at y={y0} h={h0}: {tops:?}");
    }
}

#[test]
fn main_column_keeps_its_minimum_width() {
    use crate::ui::tokens::{MAIN_MIN, PANEL_MAX, SIDEBAR_MAX};
    for width in [840.0, 1000.0, 1200.0, 1440.0, 1800.0] {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.vm.route = "thread".into();
        app.vm.panel.open = true;
        app.prefs.show_sidebar = true;
        app.prefs.sidebar_width = SIDEBAR_MAX;
        app.prefs.panel_width = PANEL_MAX;
        app.window_size = Size::new(width, 900.0);
        let main = bounds_of_id(&app, crate::views::MAIN_ID);
        assert!(main.width >= MAIN_MIN - 0.5, "window {width}: main {main:?}, panes {:?}", app.pane_widths());
        // Saved widths stay as the person left them.
        assert_eq!((app.prefs.sidebar_width, app.prefs.panel_width), (SIDEBAR_MAX, PANEL_MAX));
        // Wide windows show both panes at their saved widths.
        if width >= 1800.0 {
            assert_eq!(app.pane_widths(), (Some(SIDEBAR_MAX), Some(PANEL_MAX)));
        }
    }
    // At the minimum window the sidebar makes way for an open panel, and the
    // sidebar button brings it back by closing the panel.
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    app.vm.route = "thread".into();
    app.vm.panel.open = true;
    app.window_size = Size::new(840.0, 560.0);
    let (sidebar, panel) = app.pane_widths();
    assert!(sidebar.is_none() && panel.is_some(), "{:?}", app.pane_widths());
    let task = app.update(Message::ToggleSidebar);
    assert!(app.prefs.show_sidebar, "the preference is untouched");
    assert!(task.units() > 0, "closes the panel");
    // Routes without a panel keep the sidebar.
    app.vm.route = "usage".into();
    assert!(app.pane_widths().0.is_some());
}

/// Our top bar as the title bar: its empty space moves the window, its
/// controls still click, and drawn chrome adds the window buttons.
#[test]
fn top_bar_doubles_as_the_title_bar() {
    use crate::ui::chrome::Chrome;
    use crate::ui::tokens::TOP_BAR;
    for chrome in [Chrome::Overlay, Chrome::Drawn, Chrome::Native] {
        let (mut app, _) = App::new();
        app.vm = sample_connected_vm();
        app.vm.route = "thread".into();
        app.chrome = chrome;
        app.window_size = Size::new(1440.0, 900.0);
        let messages: Vec<Message> = {
            let mut ui = simulator(&app);
            // Empty space between the route tabs and the command palette.
            ui.point_at(iced::Point::new(820.0, TOP_BAR / 2.0));
            let _ = ui.simulate(iced_test::simulator::click());
            ui.into_messages().collect()
        };
        let dragged = messages.iter().any(|m| matches!(m, Message::WindowDrag));
        assert_eq!(dragged, chrome != Chrome::Native, "{chrome:?}: {messages:?}");
        // A control in the bar still gets its click.
        let messages = messages_after_click(&app, "Command palette");
        assert!(!messages.iter().any(|m| matches!(m, Message::WindowDrag)), "{chrome:?}: {messages:?}");
        if chrome == Chrome::Drawn {
            // Close is the window's top-right corner.
            let messages: Vec<Message> = {
                let mut ui = simulator(&app);
                ui.point_at(iced::Point::new(1440.0 - 10.0, TOP_BAR / 2.0));
                let _ = ui.simulate(iced_test::simulator::click());
                ui.into_messages().collect()
            };
            assert!(messages.iter().any(|m| matches!(m, Message::CloseRequested)), "{messages:?}");
            capture(&app, "chrome-drawn-dark");
        }
    }
}

#[test]
fn unified_two_row_sidebar_layout_ellipsis_and_hover() {
    use crate::ui::tokens::{SIDEBAR_DEFAULT, TOP_BAR};

    let (mut app, _) = App::new();
    app.prefs.appearance = Appearance::Dark;
    app.prefs.sidebar_width = SIDEBAR_DEFAULT;
    app.window_size = Size::new(1440.0, 900.0);
    app.vm = sample_connected_vm();

    let long_title = "Client Update Checks and Infrastructure Configurability Audit Across All Remote Harnesses";
    let sb = &mut app.vm.sidebar;
    sb.sections[0].rows[0].title = long_title.into();
    sb.sections[0].rows[0].status_label = "Plan ready".into();
    sb.sections[0].rows[0].plan_ready = true;
    sb.sections[0].rows[0].source = "Claude Code".into();

    let mut plain_row = sb.sections[1].rows[0].clone();
    plain_row.id = "t3".into();
    plain_row.title = "Plain thread without badges".into();
    plain_row.status = "idle".into();
    plain_row.status_label.clear();
    plain_row.age = "4m".into();
    plain_row.plan_ready = false;
    plain_row.pull_request.clear();
    plain_row.source.clear();
    sb.sections[1].rows.push(plain_row);

    // 1. Compact 2-row header leaves Inbox near the top and removes the footer.
    {
        let mut ui = simulator(&app);
        let inbox_bounds = ui.find("Inbox").unwrap().visible_bounds().unwrap();
        assert!(
            inbox_bounds.y < TOP_BAR + 96.0,
            "Inbox header should sit compactly below the 2-row header, got y={}",
            inbox_bounds.y
        );
        assert!(ui.find("Add…").is_err(), "sidebar footer Add… button should be removed");
        assert!(ui.find("All Servers").is_err(), "sidebar footer All Servers button should be removed");

        // 2. Compact source mark "CC" replaces full "Claude Code" pill, and redundant "Plan" pill is hidden when status is "Plan ready".
        let cc_bounds = ui.find("CC").unwrap().visible_bounds().unwrap();
        assert!(cc_bounds.x < SIDEBAR_DEFAULT, "CC source mark should render inside the sidebar");
        assert!(ui.find("Claude Code").is_err(), "full Claude Code pill should not appear in sidebar");
        let plan_in_sidebar = ui
            .find("Plan")
            .ok()
            .and_then(|t| t.visible_bounds())
            .is_some_and(|b| b.x < SIDEBAR_DEFAULT);
        assert!(!plan_in_sidebar, "redundant Plan pill should be omitted in sidebar when status already reads Plan ready");

        // 3. Long title ellipsizes cleanly within the sidebar without overlapping "Plan ready".
        let title_bounds = ui.find(long_title).unwrap().visible_bounds().unwrap();
        let status_bounds = ui.find("Plan ready").unwrap().visible_bounds().unwrap();
        assert!(
            title_bounds.x + title_bounds.width <= status_bounds.x + 0.5,
            "ellipsized title ({title_bounds:?}) must not overlap status label ({status_bounds:?})"
        );
        assert!(
            status_bounds.x + status_bounds.width <= SIDEBAR_DEFAULT,
            "status label ({status_bounds:?}) must stay inside sidebar width {SIDEBAR_DEFAULT}"
        );

        // 4. Uniform row height between badged row and plain row (zero badge inflation).
        let badged_title_y = title_bounds.y;
        let running_title_y = ui.find("Audit iroh relay reconnects").unwrap().visible_bounds().unwrap().y;
        let plain_title_y = ui.find("Plain thread without badges").unwrap().visible_bounds().unwrap().y;
        let row_pitch = plain_title_y - running_title_y;
        assert!(
            row_pitch <= 50.0,
            "tightened 2-line sidebar row pitch should be <= 50 px, got {row_pitch} (badged_y={badged_title_y})"
        );
    }

    // 5. Hovering a thread row swaps its trailing timestamp for quick actions with zero vertical shift.
    let before_hover_y = {
        let mut ui = simulator(&app);
        ui.find("Plain thread without badges").unwrap().visible_bounds().unwrap().y
    };
    let _ = app.update(Message::HoverThread("t3".into()));
    {
        let mut ui = simulator(&app);
        let after_hover_y = ui.find("Plain thread without badges").unwrap().visible_bounds().unwrap().y;
        assert!((before_hover_y - after_hover_y).abs() <= 0.5, "hover quick-actions must not shift row height");
        assert!(ui.find("4m").is_err(), "timestamp should be swapped out on hover");
    }
    capture(&app, "34-sidebar-hover-and-ellipsis");

    // 6. Project mode shows collapsible Needs You section for approval threads and hover-reveals project actions.
    let _ = app.update(Message::HoverThreadExit("t3".into()));
    app.vm.sidebar.grouping = "project".into();
    {
        let mut ui = simulator(&app);
        assert!(ui.find("Needs You").is_ok(), "Project mode should pin a Needs You section for approval threads");
    }
    let _ = app.update(Message::ToggleNeedsYou);
    assert!(!app.needs_you_expanded);
    let _ = app.update(Message::ToggleNeedsYou);
    let _ = app.update(Message::HoverProject("p1".into()));
    app.prefs.appearance = Appearance::Light;
    capture(&app, "35-sidebar-project-light");
}

/// Review captures in the system UI font. It sets the process-wide font, so
/// it runs on its own: `cargo test -p domovoi-iced -- --ignored system_font`.
#[test]
#[ignore = "sets the process-wide UI font; run alone with --ignored"]
fn system_font_captures() {
    crate::ui::fonts::init(crate::ui::prefs::UiFont::System);
    let (mut app, _) = App::new();
    app.vm = sample_connected_vm();
    app.vm.route = "thread".into();
    app.window_size = Size::new(1440.0, 900.0);
    capture(&app, "system-font-thread");
    let _ = app.update(Message::OpenSettings(SettingsSection::Appearance));
    capture(&app, "system-font-settings");
}
