//! The main thread owns Raven and the view. Tokio owns the host and all I/O.

mod access;
mod agents;
mod artifacts;
mod bot_form;
mod bot_note;
mod bots;
mod chat_metrics;
mod companion;
mod composer_chips;
mod dialog;
mod diff_body;
mod files;
#[cfg(debug_assertions)]
mod fixture;
mod forms;
mod gallery;
mod git;
mod host_terminals;
mod icon_editor;
mod icons;
mod inline_gallery;
mod issues;
mod launch;
mod limits;
mod local_files;
mod media;
mod models;
mod palette;
#[cfg(feature = "ui-perf")]
mod perf;
mod project_icons;
mod providers;
mod pull_request;
mod pull_requests;
mod requests;
mod schedule;
mod scheduled;
mod services;
mod settings;
mod shortcuts;
mod side_chat;
mod sidebar;
mod terminal;
mod theme;
mod tools;
mod transcript;
mod turn;
mod turn_end;
mod ui;
mod usage;
mod viewer;
mod virtual_list;
mod widgets;
mod work;
mod workspace;

use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, mpsc as sync_channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(target_os = "macos")]
use block2::RcBlock;
use domovoi_core::Event;
use domovoi_core::view::{UploadPolicyView, ViewModel};
#[cfg(target_os = "macos")]
use domovoi_desktop_host::StoreOpenError;
use domovoi_desktop_host::attach::{self, Attachment};
use domovoi_desktop_host::system::{self, NetworkSignal};
use domovoi_desktop_host::{HostConfig, HostEvent, Identity, SecureStore, links};
use domovoi_raven::{Changes, PendingSend, ReconnectTimer, prompt_events};
#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSApplication, NSWorkspace};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSBundle, NSError, NSString, NSURL};
use tokio::sync::mpsc;

use self::composer_chips::ChipPanel;
use self::forms::FormKind;
use self::media::{DraftTarget, FetchImage, ImagePicker};
use self::project_icons::IconRequest;
use self::ui::{Action, TextEdit, Ui};
use self::widgets::*;
use self::workspace::Pane;

const IDENTITY: Identity = Identity::RAVEN;
const QUEUE_SIZE: usize = 128;
const TICK: Duration = Duration::from_secs(5);

enum Command {
    Event(Box<Event>),
    Submit {
        text: String,
        steer: bool,
    },
    SubmitSide(String),
    PreparePicture {
        path: PathBuf,
        policy: UploadPolicyView,
    },
    PreparePictureBytes {
        name: String,
        bytes: Vec<u8>,
        policy: UploadPolicyView,
    },
    FetchImage(FetchImage),
    Focus {
        focused: bool,
        thread_id: Option<String>,
    },
    RetryStore,
}

enum Update {
    Ready,
    #[cfg(target_os = "macos")]
    StoreError(StoreOpenError),
    Host(HostEvent),
    Picture(Result<Attachment, String>),
}

/// Only the UI thread constructs and drops this. The worker joins before Drop,
/// so it cannot ask Raven to wake up after the native event loop is shut down.
struct Raven;

impl Drop for Raven {
    fn drop(&mut self) {
        unsafe { raven::Rshutdown() };
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    #[cfg(feature = "ui-perf")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--ui-perf")) {
        return perf::run();
    }
    #[cfg(debug_assertions)]
    {
        let mut args = std::env::args_os().skip(1);
        let flag = args.next();
        if flag.as_deref() == Some(std::ffi::OsStr::new("--ui-fixture")) {
            let output = args
                .next()
                .ok_or("Pass an output directory after --ui-fixture")?;
            return fixture::run(std::path::Path::new(&output));
        }
        if flag.as_deref() == Some(std::ffi::OsStr::new("--ui-gallery-fixture")) {
            let output = args
                .next()
                .ok_or("Pass an output directory after --ui-gallery-fixture")?;
            return fixture::run_gallery_audit(std::path::Path::new(&output));
        }
        if flag.as_deref() == Some(std::ffi::OsStr::new("--ui-chat-gallery")) {
            let (Some(view), Some(output)) = (args.next(), args.next()) else {
                return Err("Pass a view and an output directory after --ui-chat-gallery".into());
            };
            return fixture::run_chat_gallery(view.as_ref(), output.as_ref());
        }
        if flag.as_deref() == Some(std::ffi::OsStr::new("--theme-audit")) {
            let output = args
                .next()
                .ok_or("Pass an output directory after --theme-audit")?;
            return fixture::run_theme_audit(std::path::Path::new(&output));
        }
    }
    #[cfg(target_os = "macos")]
    let main_thread = MainThreadMarker::new().ok_or("Raven requires the macOS main thread")?;
    let _log = domovoi_desktop_host::logging::init(
        IDENTITY,
        "warn,domovoi_raven=info,domovoi_desktop_host=info",
    );
    let initial_link = links::from_args();
    if links::start(IDENTITY, initial_link.as_deref()) {
        return Ok(());
    }
    let launch = launch::Launch::from_env();
    if launch.smoke && launch.server.is_none() {
        return Err("DOMOVOI_SMOKE needs a server to connect to in DOMOVOI_SERVER".into());
    }
    #[cfg(windows)]
    launch::register_with_windows(IDENTITY);
    #[cfg(target_os = "macos")]
    let _url_handler = links::install_macos_handler(main_thread);
    if let Some(link) = initial_link {
        links::deliver(&link);
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    #[cfg(not(target_os = "macos"))]
    domovoi_desktop_host::appearance::watch(runtime.handle());
    if unsafe { raven::Rinit(raven::R_BACKEND_DEFAULT) } == 0 {
        #[cfg(target_os = "macos")]
        return Err("could not initialize Raven's renderer".into());
        #[cfg(not(target_os = "macos"))]
        return Err(
            "could not start drawing. It needs a graphics driver with Vulkan: update the driver of this computer's graphics card"
                .into(),
        );
    }
    let raven = Raven;
    #[cfg(target_os = "macos")]
    let app = NSApplication::sharedApplication(main_thread);
    #[cfg(target_os = "macos")]
    let mut system_dark = is_dark(&app);
    #[cfg(not(target_os = "macos"))]
    let mut system_dark = is_dark();
    let prefs = domovoi_desktop_host::prefs::Prefs::load(IDENTITY);
    let mut system_glass = glass_enabled();
    let mut dark = resolve_dark(prefs.appearance, system_dark);
    let initial_look = prefs.theme_look;
    let initial_backdrop = prefs.glass_backdrop;
    let initial_glass = initial_look.is_glass() && system_glass;
    set_look(theme::ThemeConfig {
        look: initial_look,
        dark,
        glass_enabled: system_glass,
    });
    let mut ui = Ui::new(prefs)?;
    ui.set_glass(initial_glass);
    ui.apply_backdrop(initial_look, initial_backdrop, system_glass);
    ui.apply_reading_prefs();
    let initial_prefs = ui.prefs().clone();
    ui.workspace.update_appearance(&initial_prefs, system_glass);
    let (commands, inbox) = mpsc::channel(QUEUE_SIZE);
    let (out, mut updates) = mpsc::channel(QUEUE_SIZE);
    let worker = runtime.spawn(run_host(inbox, out, launch.clone()));
    let mut shell = Shell::new(commands, dark);
    let mut tick_at = Instant::now() + TICK;
    let mut result = Ok(());
    const SPINNER_TICK: Duration = Duration::from_millis(70);
    let mut spinner_at = Instant::now() + SPINNER_TICK;
    loop {
        let mut changes = Changes::default();
        for _ in 0..QUEUE_SIZE {
            match updates.try_recv() {
                Ok(update) => shell.update(&mut ui, &mut changes, update),
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    ui.notice(
                        "The connection service stopped. Relaunch Domovoi Raven to reconnect.",
                        false,
                    );
                    shell.ready = false;
                    break;
                }
                Err(mpsc::error::TryRecvError::Empty) => break,
            }
        }
        shell.after_updates(&mut ui, &changes);
        if let Some(settled) = launch.smoke_result(&shell.view.connection) {
            result = settled;
            break;
        }
        shell.sync_draft(&mut ui);
        shell.sync_side_draft(&ui);
        for action in ui.actions() {
            shell.handle(&mut ui, action);
        }
        shell.finish_picture_picker(&ui);
        let now = Instant::now();
        if let Some(event) = shell.retry.take_due(now) {
            shell.send(&ui, event);
        }
        if now >= tick_at {
            tick_at = now + TICK;
            if shell.ready {
                shell.send(&ui, Event::Tick { now_ms: now_ms() });
            }
            #[cfg(target_os = "macos")]
            let current_system_dark = is_dark(&app);
            #[cfg(not(target_os = "macos"))]
            let current_system_dark = is_dark();
            let current_system_glass = glass_enabled();
            if current_system_dark != system_dark || current_system_glass != system_glass {
                system_dark = current_system_dark;
                system_glass = current_system_glass;
                let prefs = ui.prefs().clone();
                dark = resolve_dark(prefs.appearance, system_dark);
                shell.dark = dark;
                apply_theme(&mut ui, &prefs, dark, system_glass);
            }
        }
        shell.finish_link_registration(&ui);
        if ui.is_working() && now >= spinner_at {
            spinner_at = now + SPINNER_TICK;
            ui.advance_working_animation();
        }
        let mut wait = tick_at.saturating_duration_since(now);
        if let Some(left) = shell
            .retry
            .remaining(now)
            .filter(|_| !shell.view.connection.attempting)
        {
            ui.retry_in(left.as_secs_f64().ceil().max(1.0) as u64);
            wait = wait.min(left).min(Duration::from_secs(1));
        }
        if ui.is_working() {
            wait = wait.min(spinner_at.saturating_duration_since(now));
        }
        if shell.link_registration.is_some() || shell.image_picker.is_some() {
            wait = wait.min(Duration::from_millis(200));
        }
        if !updates.is_empty() {
            wait = Duration::ZERO;
        }
        if unsafe { raven::Rwait_frame(wait.as_secs_f64()) } == 0 {
            break;
        }
    }
    ui.clear_menu();
    drop(shell);
    drop(updates);
    // Dropping both channel ends releases the worker even if it is waiting
    // for the UI to make room. Abort/join on timeout before shutting down FFI.
    runtime.block_on(async {
        let mut worker = worker;
        if tokio::time::timeout(Duration::from_secs(2), &mut worker)
            .await
            .is_err()
        {
            worker.abort();
            let _ = worker.await;
        }
    });
    drop(raven);
    runtime.shutdown_timeout(Duration::from_secs(1));
    result.map_err(Into::into)
}

#[cfg(target_os = "macos")]
fn open_external_url(url: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(url))
        .filter(|url| {
            url.scheme()
                .is_some_and(|scheme| matches!(scheme.to_string().as_str(), "http" | "https"))
                && url.host().is_some()
        })
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

#[cfg(not(target_os = "macos"))]
fn open_external_url(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    #[cfg(windows)]
    {
        domovoi_desktop_host::windows::open_url(url)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}

#[cfg(target_os = "macos")]
fn is_dark(app: &NSApplication) -> bool {
    app.effectiveAppearance()
        .name()
        .to_string()
        .contains("Dark")
}

#[cfg(not(target_os = "macos"))]
fn is_dark() -> bool {
    domovoi_desktop_host::appearance::system_dark()
}

#[cfg(target_os = "macos")]
fn glass_enabled() -> bool {
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}

#[cfg(not(target_os = "macos"))]
fn glass_enabled() -> bool {
    false
}

fn resolve_dark(appearance: domovoi_desktop_host::prefs::Appearance, system_dark: bool) -> bool {
    match appearance {
        domovoi_desktop_host::prefs::Appearance::System => system_dark,
        domovoi_desktop_host::prefs::Appearance::Light => false,
        domovoi_desktop_host::prefs::Appearance::Dark => true,
    }
}

fn set_look(config: theme::ThemeConfig) {
    theme::apply(config);
}

fn apply_theme(
    ui: &mut Ui,
    prefs: &domovoi_desktop_host::prefs::Prefs,
    dark: bool,
    system_glass: bool,
) {
    let config = theme::ThemeConfig {
        look: prefs.theme_look,
        dark,
        glass_enabled: system_glass,
    };
    set_look(config);
    ui.set_glass(config.glass_active());
    ui.apply_backdrop(prefs.theme_look, prefs.glass_backdrop, system_glass);
    ui.workspace.update_appearance(prefs, system_glass);
}

/// Asks before something that can't be taken back.
fn confirm(window: raven::Rid, title: &str, detail: &str) -> bool {
    let result = unsafe {
        raven::Rmessage_box(
            window,
            string(title).as_ptr(),
            string(detail).as_ptr(),
            raven::R_MESSAGE_OK_CANCEL,
        )
    };
    result == raven::R_MESSAGE_RESULT_OK
}

/// Whether the core's side panel is open, and the tab it shows. The Files tab
/// with its changes is Raven's Changes pane.
fn panel_of(view: &ViewModel) -> (bool, &'static str) {
    let panel = &view.panel;
    let tab = match panel.tab.as_str() {
        "files" if panel.files_mode == domovoi_core::client::FilesMode::Changes => "diff",
        "files" => "files",
        "diff" => "diff",
        "git" => "git",
        "terminal" => "terminal",
        "artifacts" => "artifacts",
        "agents" => "agents",
        "bot" => "bot",
        "pr" => "pr",
        _ => "",
    };
    (panel.open, tab)
}

async fn publish(out: &mpsc::Sender<Update>, update: Update) -> bool {
    if out.send(update).await.is_err() {
        return false;
    }
    // SAFETY: this is Raven's thread-safe wakeup API. The main thread keeps
    // Raven initialized until after this worker has finished.
    unsafe { raven::Rwake_up() };
    true
}

async fn run_host(
    mut commands: mpsc::Receiver<Command>,
    out: mpsc::Sender<Update>,
    launch: launch::Launch,
) {
    let store = Arc::new(SecureStore::from_env(IDENTITY));
    #[cfg(target_os = "macos")]
    loop {
        let opening = Arc::clone(&store);
        let result = tokio::task::spawn_blocking(move || opening.prepare()).await;
        let error = match result {
            Ok(Ok(())) => break,
            Ok(Err(error)) => error,
            Err(_) => StoreOpenError::FileUnavailable,
        };
        if !publish(&out, Update::StoreError(error)).await {
            return;
        }
        loop {
            match commands.recv().await {
                Some(Command::RetryStore) => break,
                Some(_) => {}
                None => return,
            }
        }
    }
    #[cfg(target_os = "macos")]
    let host_config = HostConfig {
        notification_app_id: NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|id| id.to_string()),
        ..HostConfig::new(IDENTITY)
    };
    #[cfg(not(target_os = "macos"))]
    let host_config = HostConfig::new(IDENTITY);
    let (host, mut events) = domovoi_desktop_host::start(store, host_config);
    let (iana, utc_offset_secs) = domovoi_desktop_host::local_timezone();
    for event in [
        Event::Tick { now_ms: now_ms() },
        Event::SetTimeZone {
            iana,
            utc_offset_secs,
        },
        Event::Launch {
            surface: "desktop".into(),
            device_label: format!("{} · Raven", domovoi_desktop_host::device_label()),
            device_os: match std::env::consts::OS {
                "macos" => "macOS",
                "windows" => "Windows",
                "linux" => "Linux",
                other => other,
            }
            .into(),
        },
    ] {
        if !host.send_async(event).await {
            return;
        }
    }
    if let Some(server_url) = launch.server {
        let pairing_code = launch.pairing.unwrap_or_default();
        let connect = Event::Connect {
            server_url,
            pairing_code,
        };
        if !host.send_async(connect).await {
            return;
        }
    }
    if !publish(&out, Update::Ready).await {
        return;
    }
    let mut open_links = links::take_receiver();
    let mut pictures = tokio::task::JoinSet::new();
    let mut ticks = tokio::time::interval(TICK);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut network = system::NetworkWatch::default();
    let mut server_is_local = false;
    let mut last_tick = now_ms();
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                let slept = now_ms() - std::mem::replace(&mut last_tick, now_ms());
                let mut news = Vec::new();
                // The sockets died with the sleep: drop them and open new ones.
                if slept > system::SLEEP_GAP_MS {
                    if !host.send_async(Event::Suspend).await { return; }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    news.push(Event::Resume);
                }
                news.extend(
                    network
                        .probed(system::probe_route().await, server_is_local)
                        .map(|signal| match signal {
                            NetworkSignal::Status { online } => Event::NetworkStatus { online },
                            NetworkSignal::Changed => Event::NetworkChanged,
                        }),
                );
                for event in news {
                    if !host.send_async(event).await { return; }
                }
            }
            command = commands.recv() => match command {
                Some(Command::Event(event)) => {
                    if !host.send_async(*event).await { break; }
                }
                Some(Command::Submit { text, steer }) => {
                    for event in prompt_events(text, steer) {
                        if !host.send_async(event).await { return; }
                    }
                }
                Some(Command::SubmitSide(text)) => {
                    for event in [Event::SetSideChatDraft { text }, Event::SendSideChat] {
                        if !host.send_async(event).await { return; }
                    }
                }
                Some(Command::PreparePicture { path, policy }) => {
                    pictures.spawn_blocking(move || attach::from_file(&path, &policy));
                }
                Some(Command::PreparePictureBytes { name, bytes, policy }) => {
                    pictures.spawn_blocking(move || attach::from_bytes(&name, &bytes, &policy));
                }
                Some(Command::FetchImage(image)) => {
                    host.fetch_cached_image(image.url, image.cache_key);
                }
                Some(Command::Focus { focused, thread_id }) => {
                    host.set_focus_context(focused, thread_id);
                    if !host.send_async(Event::AppFocus { focused }).await { break; }
                }
                Some(Command::RetryStore) => {},
                None => break,
            },
            link = async {
                match &mut open_links {
                    Some(receiver) => receiver.recv().await,
                    None => std::future::pending().await,
                }
            } => match link {
                Some(link) => { if !host.send_async(Event::OpenLink { link }).await { break; } }
                None => open_links = None,
            },
            event = events.recv() => match event {
                Some(event) => {
                    if let HostEvent::Delta(delta) = &event
                        && let Some(connection) = &delta.connection
                    {
                        server_is_local = connection.same_device;
                    }
                    if !publish(&out, Update::Host(event)).await { break; }
                }
                None => break,
            },
            picture = pictures.join_next(), if !pictures.is_empty() => {
                if let Some(result) = picture {
                    let result = result.unwrap_or_else(|_| Err("Could not prepare the image.".into()));
                    if !publish(&out, Update::Picture(result)).await { break; }
                }
            }
        }
    }
    host.shutdown();
}

struct Shell {
    view: ViewModel,
    command: mpsc::Sender<Command>,
    retry: ReconnectTimer,
    ready: bool,
    pending_send: Option<PendingSend>,
    send_blocked: bool,
    side_sent: Option<(u32, String)>,
    side_pending: Option<u32>,
    focus: Option<(bool, Option<String>)>,
    /// The answer given in a notification that the server has not confirmed yet.
    notification_answer: Option<String>,
    /// The core was told the Terminals pane is showing (`OpenHostTerminals`).
    host_terminals: bool,
    /// The panel the core showed when it was last looked at: open, its tab,
    /// and the Files tab's view.
    core_panel: (bool, &'static str),
    core_route: String,
    /// The page the core was asked for and has not shown yet.
    asked_route: Option<String>,
    /// The conversation whose artifact gallery was asked for.
    asked_gallery: Option<String>,
    /// What the conversation area showed before a page took its place.
    chat_route: String,
    /// The panel asked for and not shown yet; `""` is none.
    asked_panel: Option<&'static str>,
    link_registration: Option<sync_channel::Receiver<Result<(), String>>>,
    pending_picture: Option<DraftTarget>,
    image_picker: Option<(ImagePicker, DraftTarget)>,
    picture_cancelled: bool,
    dark: bool,
}

impl Shell {
    fn new(command: mpsc::Sender<Command>, dark: bool) -> Self {
        Self {
            view: ViewModel::default(),
            command,
            retry: ReconnectTimer::default(),
            ready: false,
            pending_send: None,
            send_blocked: false,
            side_sent: None,
            side_pending: None,
            focus: None,
            notification_answer: None,
            host_terminals: false,
            core_panel: (false, ""),
            core_route: String::new(),
            asked_route: None,
            asked_gallery: None,
            chat_route: String::new(),
            asked_panel: None,
            link_registration: None,
            pending_picture: None,
            image_picker: None,
            picture_cancelled: false,
            dark,
        }
    }

    fn enqueue(&self, ui: &Ui, command: Command) -> bool {
        let error = match self.command.try_send(command) {
            Ok(()) => return true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                "Domovoi is catching up. Try again in a moment."
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                "The connection service stopped. Relaunch Domovoi Raven to reconnect."
            }
        };
        ui.notice(error, false);
        false
    }

    fn send(&self, ui: &Ui, event: Event) -> bool {
        self.ready && self.enqueue(ui, Command::Event(Box::new(event)))
    }

    fn update(&mut self, ui: &mut Ui, changes: &mut Changes, update: Update) {
        match update {
            Update::Ready => {
                self.ready = true;
                ui.notice("", false);
            }
            #[cfg(target_os = "macos")]
            Update::StoreError(error) => {
                let message = match error {
                    StoreOpenError::KeychainUnavailable => {
                        "Unlock your login Keychain and allow Domovoi Raven to access its encryption key."
                    }
                    StoreOpenError::InvalidData => {
                        "Domovoi Raven could not decrypt its saved credentials."
                    }
                    StoreOpenError::FileUnavailable => {
                        "Domovoi Raven could not open its credential file."
                    }
                };
                ui.notice(message, true);
            }
            Update::Host(HostEvent::Delta(delta)) => {
                changes.apply(&mut self.view, *delta);
                if changes.connection {
                    self.retry.observe(&self.view.connection, Instant::now());
                    if let Some(result) = &self.view.connection.action_result
                        && result.status != "queued"
                        && self.notification_answer.as_ref() == Some(&result.action_id)
                    {
                        self.notification_answer = None;
                        if !result.ok && result.status != "already_resolved" {
                            ui.notice(
                                &format!("Your answer was not sent: {}", result.message),
                                false,
                            );
                        }
                    }
                }
                if self.pending_send.as_mut().is_some_and(|pending| {
                    pending.finished(&self.view.composer, self.view.toast.as_ref())
                }) {
                    self.pending_send = None;
                }
                if changes.toast
                    && self
                        .view
                        .toast
                        .as_ref()
                        .is_some_and(|toast| toast.kind == "error")
                {
                    ui.requests.unlock();
                    ui.side_chat.requests.unlock();
                }
            }
            Update::Host(HostEvent::OpenThreadFromNotification {
                environment_id,
                thread_id,
            }) => {
                self.select_pane(ui, Pane::Chat);
                if self.send(
                    ui,
                    Event::OpenNotification {
                        environment_id,
                        thread_id,
                    },
                ) {
                    self.picture_cancelled = true;
                }
            }
            Update::Host(HostEvent::RespondFromNotification {
                environment_id,
                thread_id,
                request_id,
                decision,
            }) => {
                let action_id = format!("notification:{request_id}:{decision}");
                if self.send(
                    ui,
                    Event::BackgroundAction {
                        action_id: action_id.clone(),
                        environment_id,
                        thread_id,
                        request_id: Some(request_id),
                        question_id: None,
                        kind: decision,
                        text: None,
                    },
                ) {
                    self.notification_answer = Some(action_id);
                }
            }
            Update::Host(HostEvent::ImageLoaded { url, bytes }) => {
                changes.sidebar |= ui.project_icon_result(&url, Some(&bytes));
                ui.image_loaded(&url, Some(&bytes));
                let (requests, diff_hit) = ui.workspace.image_loaded(&url, &bytes);
                changes.panel |= diff_hit;
                self.fetch_images(ui, requests);
            }
            Update::Host(HostEvent::ImageFailed { url }) => {
                changes.sidebar |= ui.project_icon_result(&url, None);
                ui.image_loaded(&url, None);
                changes.panel |= ui.workspace.image_failed(&url);
            }
            Update::Picture(result) => self.picture_ready(ui, result),
            Update::Host(_) => (),
        }
    }

    /// The core moves between panels itself too: a script opens its terminal,
    /// a toast or the palette opens a page. Show what it shows, unless it is
    /// still catching up with a click.
    fn follow_core(&mut self, ui: &mut Ui) {
        let panel = panel_of(&self.view);
        let tab = if panel.0 { panel.1 } else { "" };
        if self.asked_panel == Some(tab) {
            self.asked_panel = None;
        }
        if std::mem::replace(&mut self.core_panel, panel) != panel && self.asked_panel.is_none() {
            let pane = match tab {
                "diff" => Some(Pane::Diff),
                "files" => Some(Pane::Files),
                "git" => Some(Pane::Git),
                "terminal" => Some(Pane::Terminal),
                "artifacts" => Some(Pane::Artifacts),
                "agents" => Some(Pane::Agents),
                "bot" => Some(Pane::Bot),
                "pr" => Some(Pane::PullRequests),
                _ if ui.workspace.active().core_tab().is_some() => Some(Pane::Chat),
                _ => None,
            };
            if let Some(pane) = pane.filter(|pane| *pane != ui.workspace.active()) {
                ui.workspace.select(pane, &self.view, self.dark);
            }
        }
        if self.core_route != self.view.route {
            self.core_route.clone_from(&self.view.route);
            let pane = Pane::of_route(&self.view.route);
            let asked = self
                .asked_route
                .take_if(|asked| *asked == self.view.route || pane.is_none());
            // A bot's chat opened from its page.
            if asked.is_none() && self.view.route == "thread" && ui.workspace.active() == Pane::Bots
            {
                ui.workspace.select(Pane::Chat, &self.view, self.dark);
            }
            if asked.is_some() || pane.is_none() {
                return;
            }
            let Some(pane) = pane.filter(|_| self.asked_route.is_none()) else {
                return;
            };
            if pane != ui.workspace.active() {
                ui.workspace.select(pane, &self.view, self.dark);
            }
        }
    }

    fn after_updates(&mut self, ui: &mut Ui, changes: &Changes) {
        self.follow_core(ui);
        let sending = self.pending_send.is_some() || self.pending_picture.is_some();
        if ui.pull_request.dismissed()
            && self
                .view
                .thread
                .as_ref()
                .is_some_and(|thread| thread.pull_request_sheet.is_some())
        {
            self.send(ui, Event::ClosePullRequestSheet);
        }
        if ui.usage_details.dismissed() {
            self.send(ui, Event::CloseOpenCodeContext);
        }
        if ui.palette.dismissed() && self.view.palette.is_some() {
            self.send(ui, Event::ClosePalette);
        }
        if let Some(action) = ui.bot_dialogs.dismissed() {
            self.send(ui, Event::Bots { action });
        }
        match ui.forms.dismissed() {
            Some(FormKind::Issue) => {
                self.send(ui, Event::CloseIssuePicker);
            }
            Some(FormKind::Schedule) => ui.forms.schedule_id = None,
            Some(FormKind::Clone) => self.close_clone_sheet(ui),
            _ => {}
        }
        // The picker's search is the core's, so it ends with the picker.
        if changes.composer
            && ui.forms.kind() != Some(FormKind::Models)
            && !self.view.composer.model_query.is_empty()
        {
            self.send(
                ui,
                Event::SetModelQuery {
                    query: String::new(),
                },
            );
        }
        let gallery = (ui.workspace.active() == Pane::Artifacts)
            .then(|| self.view.thread.as_ref().map(|thread| thread.id.clone()))
            .flatten();
        if self.asked_gallery != gallery {
            if gallery.is_some() {
                self.send(ui, Event::LoadArtifactGallery);
            }
            self.asked_gallery = gallery;
        }
        if changes.settings
            && ui.forms.kind().is_none()
            && let Some(id) = ui.forms.schedule_id.clone()
            && let Some(task) = self.scheduled_task(&id)
        {
            let draft = schedule::from_task(task);
            self.edit_schedule(ui, draft);
        }
        ui.update(&self.view, changes, sending, self.dark);
        if self.ready && self.view.connection.state == "connected" {
            ui.prefetch_project_icons(|request| {
                if self.command.capacity() <= 8 {
                    return false;
                }
                let command = match request {
                    IconRequest::Resolve(id) => Command::Event(Box::new(Event::LoadProjectIcon {
                        project_id: id.into(),
                    })),
                    IconRequest::Fetch(url) => Command::FetchImage(FetchImage {
                        url: url.into(),
                        cache_key: String::new(),
                    }),
                };
                self.command.try_send(command).is_ok()
            });
        }
        if self.send_blocked != sending {
            ui.block_send(sending, &self.view);
            self.send_blocked = sending;
        }
        let focus = (
            ui.focused(),
            self.view.thread.as_ref().map(|thread| thread.id.clone()),
        );
        if self.ready
            && self.focus.as_ref() != Some(&focus)
            && self.enqueue(
                ui,
                Command::Focus {
                    focused: focus.0,
                    thread_id: focus.1.clone(),
                },
            )
        {
            self.focus = Some(focus);
        }
        let showing = ui.workspace.active() == Pane::HostTerminals;
        if self.host_terminals != showing
            && self.send(
                ui,
                if showing {
                    Event::OpenHostTerminals
                } else {
                    Event::CloseHostTerminals
                },
            )
        {
            self.host_terminals = showing;
        }
        if ui.workspace.active() == Pane::Terminal && self.ready {
            for event in ui.workspace.terminal.resize_events() {
                self.send(ui, event);
            }
        }
        if ui.workspace.active() == Pane::HostTerminals
            && self.ready
            && let Some(event) = ui.workspace.host_terminals.resize_event()
        {
            self.send(ui, event);
        }
    }

    fn handle(&mut self, ui: &mut Ui, action: Action) {
        match action {
            Action::AnchoredMenu(anchor, intent) => {
                let previous = std::mem::replace(&mut ui.menu_anchor, anchor);
                self.handle(ui, *intent);
                ui.menu_anchor = previous;
            }
            Action::Core(event) => {
                let opens_chat = matches!(
                    *event,
                    Event::NewThread { .. }
                        | Event::SelectThread { .. }
                        | Event::OpenScratch
                        | Event::OpenSideChat { .. }
                        | Event::StartIssueThread { .. }
                        | Event::OpenIssuePicker {
                            project_id: Some(_),
                            ..
                        }
                );
                let navigates = matches!(
                    *event,
                    Event::NewThread { .. }
                        | Event::SelectThread { .. }
                        | Event::OpenScratch
                        | Event::AnswerLinkRequest { accept: true, .. }
                        | Event::ConnectLocalServer
                );
                if opens_chat {
                    self.select_pane(ui, Pane::Chat);
                }
                // The core shows a pull request in its panel; here it has a page.
                if matches!(*event, Event::InspectPullRequest { .. }) {
                    ui.workspace
                        .select(Pane::PullRequests, &self.view, self.dark);
                    self.asked_panel = (panel_of(&self.view) != (true, "pr")).then_some("pr");
                }
                if matches!(
                    *event,
                    Event::InspectPullRequest { .. } | Event::SelectPullRequest { .. }
                ) {
                    let actions = ui.action_queue();
                    ui.workspace.pull_requests.show_detail(&actions);
                }
                if matches!(*event, Event::OpenSideChat { .. }) && ui.find_blocks_side_chat() {
                    self.send(ui, Event::CloseFind);
                }
                if self.send(ui, *event) && navigates {
                    self.picture_cancelled = true;
                }
            }
            Action::Submit => self.submit(ui, false),
            Action::Steer => self.submit(ui, true),
            Action::ToggleSidebar => ui.toggle_sidebar(),
            Action::Service(op) => {
                for event in ui.workspace.providers.services.events(op) {
                    self.send(ui, event);
                }
            }
            Action::Tool(op) => {
                if let Some(event) = ui.workspace.tool_op(op) {
                    self.send(ui, event);
                }
            }
            Action::ModelsSearch => {
                let query = ui.workspace.models.query();
                self.send(ui, Event::SetModelsSettingsQuery { query });
            }
            Action::ToggleModelSection(key) => ui.workspace.toggle_model_section(&key),
            Action::ManageModels => {
                ui.forms.close();
                self.select_pane(ui, Pane::Models);
            }
            Action::SidebarResized => ui.sidebar_resized(),
            Action::FocusSidebarSearch => {
                ui.focus_sidebar_search();
                self.send(ui, Event::SetSearchFocus { on: true });
            }
            Action::SearchFocus(on) => {
                self.send(ui, Event::SetSearchFocus { on });
            }
            Action::SearchMove(delta) => {
                ui.move_search_highlight(delta, &self.view.sidebar, self.dark);
            }
            Action::SearchAccept { tab } => {
                let event = match ui.highlighted_search(tab) {
                    Some(Action::Core(event)) => *event,
                    _ => Event::CommitSearch,
                };
                self.send(ui, event);
            }
            Action::SearchChipMenu(index) => self.search_chip_menu(ui, index),
            Action::SavedSearchMenu(id) => ui.menu(vec![(
                "Delete saved search".into(),
                Action::core(Event::DeleteSavedSearch { id }),
            )]),
            Action::RecentSearchMenu(query) => ui.menu(vec![
                (
                    "Remove from recents".into(),
                    Action::core(Event::DeleteRecentSearch { query }),
                ),
                (
                    "Clear recent searches".into(),
                    Action::core(Event::ClearRecentSearches),
                ),
            ]),
            Action::TagMenu { id, project } => self.tag_menu(ui, id, project),
            Action::OpenPalette(mode) => {
                self.send(ui, Event::OpenPalette);
                if mode != "commands" {
                    self.send(ui, Event::SetPaletteMode { mode: mode.into() });
                }
            }
            Action::PaletteBack => {
                let searching = self
                    .view
                    .palette
                    .as_ref()
                    .is_some_and(|palette| palette.mode != "commands");
                self.send(
                    ui,
                    if searching {
                        Event::SetPaletteMode {
                            mode: "commands".into(),
                        }
                    } else {
                        Event::ClosePalette
                    },
                );
            }
            Action::OpenTerminal {
                thread_id,
                terminal_id,
            } => {
                // From the saved copy, the core reconnects to its server first.
                let event = if self.view.connection.state == "connected" {
                    Event::OpenTerminalAttention {
                        thread_id,
                        terminal_id,
                    }
                } else {
                    Event::OpenTerminalOnEnvironment {
                        environment_id: self.view.connection.active_environment_id.clone(),
                        thread_id,
                        terminal_id,
                    }
                };
                self.select_pane(ui, Pane::Chat);
                self.send(ui, event);
            }
            Action::RunPaletteItem(id) => self.run_palette_item(ui, id),
            Action::ShowPanel(tab) => {
                if let Some(pane) = Pane::of_tab(tab) {
                    self.select_pane(ui, pane);
                }
            }
            Action::OpenBot(id) => {
                let action = domovoi_core::bots::BotAction::Open { id };
                self.send(ui, Event::Bots { action });
                self.select_pane(ui, Pane::Bots);
            }
            Action::SidebarGrouping => ui.sidebar_grouping(&self.view.sidebar),
            Action::SidebarSearch => {
                ui.refresh_sidebar_search();
                let query = ui.search_query();
                if query != self.view.sidebar.search_text {
                    self.send(ui, Event::SetSearch { query });
                }
            }
            Action::DismissNotice => ui.notice("", false),
            Action::ClearSidebarSearch => {
                ui.clear_sidebar_search();
                self.send(ui, Event::ClearSearch);
            }
            Action::SidebarUnread => {
                self.send(
                    ui,
                    Event::SetUnreadOnly {
                        on: !self.view.sidebar.unread_only,
                    },
                );
            }
            Action::SidebarAttention => {
                let mut waiting = self
                    .view
                    .sidebar
                    .surface_threads
                    .iter()
                    .filter(|row| row.status == "approval");
                let first = waiting.next();
                let next = if first.is_some_and(|row| {
                    self.view.sidebar.selected_thread_id.as_deref() == Some(&row.id)
                }) {
                    waiting.next().or(first)
                } else {
                    first
                };
                if let Some(row) = next {
                    self.handle(
                        ui,
                        Action::core(Event::SelectThread {
                            thread_id: row.id.clone(),
                        }),
                    );
                }
            }
            Action::NewConversation => {
                let event = if self.view.sidebar.projects.is_empty() {
                    Event::OpenScratch
                } else {
                    Event::NewThread { project_id: None }
                };
                self.handle(ui, Action::core(event));
            }
            Action::SidebarAdd => self.sidebar_add(ui),
            Action::ThreadMenu(id) => self.thread_menu(ui, id),
            Action::ProjectMenu(id) => self.project_menu(ui, id),
            Action::TerminalMenu(id) => self.terminal_menu(ui, &id),
            Action::OpenFind if self.view.thread.is_some() => {
                self.select_pane(ui, Pane::Chat);
                if self
                    .view
                    .thread
                    .as_ref()
                    .is_some_and(|thread| thread.find.is_none())
                {
                    self.send(
                        ui,
                        Event::FindInThread {
                            query: String::new(),
                        },
                    );
                }
                ui.focus_find();
            }
            Action::FindChanged => {
                let query = ui.find_query();
                if self
                    .view
                    .thread
                    .as_ref()
                    .and_then(|thread| thread.find.as_ref())
                    .is_some_and(|find| find.query != query)
                {
                    self.send(ui, Event::FindInThread { query });
                }
            }
            Action::RevealWorkingStep(side) => ui.transcript(side).reveal_working_step(),
            Action::JumpToLatest(side) => ui.transcript(side).jump_to_latest(),
            Action::ToggleActivity { id, side } => {
                if let Some(id) = ui.transcript(side).toggle(id) {
                    self.send(ui, Event::ExpandItem { id });
                }
            }
            Action::ToggleActivityGroup { id, side } => ui.transcript(side).toggle_group(id),
            Action::ToggleTurnFiles { id, side } => ui.transcript(side).toggle_files(id),
            Action::SettingsTab(tab) => {
                ui.workspace.set_settings_tab(tab, &self.view, self.dark);
                let sections: &[&str] = match tab {
                    1 => &["projects"],
                    settings::TAGS => &["tags"],
                    2 => &["archived"],
                    3 => &["storage", "diagnostics"],
                    4 => &["access"],
                    settings::SCHEDULED => &["scheduled"],
                    _ => &[],
                };
                for section in sections {
                    self.load_settings(ui, section);
                }
            }
            Action::SetAppearance(appearance) => {
                ui.set_appearance(appearance);
                let prefs = ui.prefs().clone();
                #[cfg(target_os = "macos")]
                let sys_dark = objc2_foundation::MainThreadMarker::new()
                    .map(|mtm| is_dark(&NSApplication::sharedApplication(mtm)))
                    .unwrap_or(self.dark);
                #[cfg(not(target_os = "macos"))]
                let sys_dark = is_dark();
                self.dark = resolve_dark(prefs.appearance, sys_dark);
                apply_theme(ui, &prefs, self.dark, glass_enabled());
            }
            Action::SetThemeLook(look) => {
                ui.set_theme_look(look);
                let prefs = ui.prefs().clone();
                apply_theme(ui, &prefs, self.dark, glass_enabled());
            }
            Action::SetGlassBackdrop(backdrop) => {
                ui.set_glass_backdrop(backdrop);
                let prefs = ui.prefs().clone();
                apply_theme(ui, &prefs, self.dark, glass_enabled());
            }
            Action::SetWideColumn(wide) => {
                ui.set_wide_column(wide);
                let prefs = ui.prefs().clone();
                ui.workspace.update_appearance(&prefs, glass_enabled());
            }
            Action::StepMessage(delta) => ui.transcript(false).step_message(delta),
            Action::SetKeepWorkOpen(keep) => {
                ui.set_keep_work_open(keep);
                let prefs = ui.prefs().clone();
                ui.workspace.update_appearance(&prefs, glass_enabled());
            }
            Action::SetFollowOutput(follow) => {
                ui.set_follow_output(follow);
                let prefs = ui.prefs().clone();
                ui.workspace.update_appearance(&prefs, glass_enabled());
            }
            Action::SetSettingText { key, value } => {
                self.send(ui, Event::SetSettingText { key, value });
            }
            Action::CopyText(text) => {
                unsafe { raven::Rclipboard_set_text(string(&text).as_ptr()) };
                ui.notice("Copied to the clipboard.", false);
            }
            Action::LocalReveal(path) => {
                if !local_files::reveal_in_file_manager(&path) {
                    ui.notice("Could not reveal that path on this device.", true);
                }
            }
            Action::LocalOpen(path) => {
                if !local_files::open_in_default_app(&path) {
                    ui.notice("Could not open that file on this device.", true);
                }
            }
            Action::LocalTerminal(path) => {
                if !local_files::open_in_terminal(&path) {
                    ui.notice("Could not open a terminal at that folder.", true);
                }
            }
            Action::NewThreadInWorktree { path, branch } => {
                if let Some(project_id) = self
                    .view
                    .thread
                    .as_ref()
                    .map(|t| t.project_id.clone())
                    .or_else(|| self.view.sidebar.selected_project_id.clone())
                {
                    self.send(
                        ui,
                        Event::NewThreadInWorktree {
                            project_id,
                            path,
                            branch,
                        },
                    );
                }
            }
            Action::MoveThreadToWorktree(path) => {
                if let Some(thread_id) = self.view.thread.as_ref().map(|t| t.id.clone()) {
                    self.send(ui, Event::MoveThreadToWorktree { thread_id, path });
                }
            }
            Action::OpenInFiles(path) => {
                self.select_pane(ui, Pane::Files);
                self.send(ui, Event::OpenFile { path });
            }
            Action::OpenIconEditor(id) => {
                let project = self
                    .view
                    .settings
                    .projects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| (p.title.clone(), p.icon.clone(), p.automatic_icon.clone()))
                    .or_else(|| {
                        self.view
                            .sidebar
                            .projects
                            .iter()
                            .chain(&self.view.sidebar.hidden_projects)
                            .find(|p| p.id == id)
                            .map(|p| (p.title.clone(), p.icon.clone(), p.automatic_icon.clone()))
                    });
                if let Some((title, icon, automatic)) = project {
                    ui.icon_editor.open(
                        ui.window,
                        &id,
                        &title,
                        &icon,
                        &automatic,
                        &self.view.connection.active_environment_id,
                        self.view.connection.state == "connected",
                        self.dark,
                        &ui.action_queue(),
                    );
                }
            }
            Action::CloseIconEditor => {
                let was_open = ui.icon_editor.dismiss(true);
                if was_open {
                    let id = ui.icon_editor.project_id().to_owned();
                    if !id.is_empty() {
                        self.send(ui, Event::CloseProjectIconFiles { project_id: id });
                    }
                }
            }
            Action::IconKind(kind) => {
                ui.icon_editor
                    .set_kind(&kind, &ui.action_queue(), &self.view);
                if kind == "file" {
                    let project_id = ui.icon_editor.project_id().to_owned();
                    self.send(
                        ui,
                        Event::SearchProjectIconFiles {
                            project_id,
                            query: ui.icon_editor.query(),
                        },
                    );
                }
            }
            Action::IconTextChanged => ui.icon_editor.text_changed(&ui.action_queue()),
            Action::IconQueryChanged => {
                ui.icon_editor.query_changed();
                let project_id = ui.icon_editor.project_id().to_owned();
                if !project_id.is_empty() {
                    self.send(
                        ui,
                        Event::SearchProjectIconFiles {
                            project_id,
                            query: ui.icon_editor.query(),
                        },
                    );
                }
            }
            Action::IconPickEmoji(emoji) => ui.icon_editor.pick_emoji(&emoji, &ui.action_queue()),
            Action::IconPickSymbol(symbol) => {
                ui.icon_editor.pick_symbol(&symbol, &ui.action_queue())
            }
            Action::IconPickColor(color) => ui.icon_editor.pick_color(&color, &ui.action_queue()),
            Action::IconPickFile { path, url } => {
                ui.icon_editor.pick_file(&path, &url, &ui.action_queue())
            }
            Action::IconSave => {
                let project_id = ui.icon_editor.project_id().to_owned();
                let event = ui.icon_editor.save_event();
                ui.icon_editor.dismiss(true);
                if !project_id.is_empty() {
                    self.send(ui, Event::CloseProjectIconFiles { project_id });
                }
                if let Some(event) = event {
                    self.send(ui, event);
                }
            }
            Action::EditText {
                title,
                initial,
                edit,
            } => ui.edit_dialog(title, &initial, edit),
            Action::CloseDialog(dialog) => unsafe { raven::Rdialog_close(dialog, 0) },
            Action::Menu(entries) => ui.menu(entries),
            Action::Prompt(prompt) => prompt.open(ui.window, &ui.action_queue()),
            Action::CommitPrompt {
                dialog,
                widgets,
                prompt,
            } => {
                if widgets::valid(dialog)
                    && let Some(event) = prompt.event(&widgets)
                    && self.send(ui, event.clone())
                {
                    ui.workspace.pull_requests.sending(&event);
                    unsafe { raven::Rdialog_close(dialog, 1) };
                }
            }
            Action::GitMenu(menu) => ui.menu(menu.entries(&self.view.panel.git)),
            Action::File(op) => {
                if op == files::FileOp::Cancel
                    && ui.workspace.files.dirty()
                    && !confirm(
                        ui.window,
                        "Discard your changes to this file?",
                        "They haven't been saved.",
                    )
                {
                    return;
                }
                let actions = ui.action_queue();
                if let Some(event) = ui.workspace.files.op(op, &actions) {
                    self.send(ui, event);
                }
            }
            Action::MentionFile(path) => {
                if self.send(
                    ui,
                    Event::AppendToDraft {
                        text: format!("@{path} "),
                    },
                ) {
                    self.select_pane(ui, Pane::Chat);
                    ui.focus_composer();
                }
            }
            Action::PreviewFile(path) => {
                if self.view.panel.files.artifact_preview.is_some() {
                    self.send(ui, Event::CloseArtifactFile);
                }
                if let Some(thread) = &self.view.thread {
                    let event = Event::OpenArtifactWorkspacePath {
                        thread_id: thread.id.clone(),
                        path,
                        dark: self.dark,
                    };
                    if self.send(ui, event) {
                        ui.workspace.select(Pane::Artifacts, &self.view, self.dark);
                    }
                }
            }
            Action::PullRequest(op) => {
                let actions = ui.action_queue();
                ui.workspace.pull_requests.op(op, ui.window, &actions);
            }
            Action::SearchPullRequests(query) => {
                if let Some(event) = ui.workspace.pull_requests.search(query) {
                    self.send(ui, event);
                }
            }
            Action::IntegrationMenu => ui.menu(ui.workspace.pull_requests.integration_menu()),
            Action::ReplaceCommitMessage => {
                let replace = confirm(
                    ui.window,
                    "Replace the commit message?",
                    "The generated subject and description take the place of what is written here.",
                );
                self.send(ui, Event::ConfirmCommitGeneration { replace });
            }
            Action::CommitEdit {
                dialog,
                input,
                edit,
            } => {
                let text = input_text(input);
                if !text.trim().is_empty() && unsafe { raven::Rwidget_is_valid(dialog) } != 0 {
                    let event = match edit {
                        TextEdit::Bot(id) => Event::Bots {
                            action: domovoi_core::bots::BotAction::Rename { id, name: text },
                        },
                        TextEdit::Thread(thread_id) => Event::RenameThread {
                            thread_id,
                            title: text,
                        },
                        TextEdit::Project(project_id) => Event::RenameProject {
                            project_id,
                            title: text,
                        },
                        TextEdit::NewProject => Event::CreateProject { name: text },
                        TextEdit::AddProject => Event::AddProject { path: text },
                        TextEdit::Queue(run_id) => Event::EditQueued { run_id, text },
                    };
                    if self.send(ui, event) {
                        unsafe { raven::Rdialog_close(dialog, 1) };
                    }
                }
            }
            Action::SecretAnswer(ref id) | Action::SecretDecline(ref id) => {
                if let Some(event) = ui
                    .requests
                    .secret(id, matches!(action, Action::SecretDecline(_)))
                    && self.send(ui, event)
                {
                    ui.requests.clear_secret(id);
                }
            }
            Action::EditMessage(id) => {
                if let Some(item) = self
                    .view
                    .thread
                    .as_ref()
                    .and_then(|thread| thread.items.iter().find(|item| item.id == id))
                {
                    self.send(
                        ui,
                        Event::EditMessage {
                            text: item.text.clone(),
                        },
                    );
                }
            }
            Action::CopyMessage { id, side } => {
                let items = if side {
                    self.view.side_chat.as_ref().map(|chat| &chat.items)
                } else {
                    self.view.thread.as_ref().map(|thread| &thread.items)
                };
                if let Some(item) = items.and_then(|items| items.iter().find(|item| item.id == id))
                {
                    unsafe { raven::Rclipboard_set_text(string(&item.text).as_ptr()) };
                }
            }
            Action::CopyTurn { id, side } => {
                let items = if side {
                    self.view.side_chat.as_ref().map(|chat| &chat.items)
                } else {
                    self.view.thread.as_ref().map(|thread| &thread.items)
                };
                if let Some(items) = items {
                    let text = turn_markdown(items, &id);
                    unsafe { raven::Rclipboard_set_text(string(&text).as_ptr()) };
                }
            }
            Action::RevealMessage { id, side } => ui.transcript(side).reveal(id),
            Action::QuoteMenu { id, quote } => {
                let mut entries = vec![("Copy selection".into(), Action::CopyQuote(quote.clone()))];
                if self
                    .view
                    .thread
                    .as_ref()
                    .is_some_and(|thread| thread.can_ask_side_chat)
                {
                    entries.push((
                        "Ask in side chat".into(),
                        Action::AskSideChat {
                            id,
                            quote: Some(quote),
                        },
                    ));
                }
                ui.menu(entries);
            }
            Action::CopyQuote(quote) => unsafe {
                raven::Rclipboard_set_text(string(&quote).as_ptr())
            },
            Action::AskSideChat { id, quote } => {
                if self.view.thread.as_ref().is_some_and(|thread| {
                    thread.can_ask_side_chat && thread.items.iter().any(|item| item.id == id)
                }) {
                    self.select_pane(ui, Pane::Chat);
                    if ui.find_blocks_side_chat() {
                        self.send(ui, Event::CloseFind);
                    }
                    self.send(
                        ui,
                        Event::AskInSideChat {
                            quote: quote.unwrap_or_else(|| ui.selection(&id)),
                            item_id: Some(id),
                            question: None,
                        },
                    );
                }
            }
            Action::SideSubmit => {
                if let Some(chat) = &self.view.side_chat
                    && chat.can_send
                    && self.side_pending.is_none()
                {
                    let draft = ui.side_chat.draft();
                    if !draft.trim().is_empty()
                        && self.enqueue(ui, Command::SubmitSide(draft.clone()))
                    {
                        self.side_pending = Some(chat.draft_revision);
                        self.side_sent = Some((chat.draft_revision, draft));
                    }
                }
            }
            Action::SideMode => {
                if let Some(chat) = &self.view.side_chat {
                    ui.menu(
                        chat.interaction_modes
                            .iter()
                            .map(|choice| {
                                (
                                    choice.label.clone(),
                                    Action::core(Event::SetSideChatInteractionMode {
                                        mode: choice.value.clone(),
                                    }),
                                )
                            })
                            .collect(),
                    );
                }
            }
            Action::OtherSideChats => {
                if let Some(chat) = &self.view.side_chat {
                    ui.menu(
                        chat.others
                            .iter()
                            .map(|link| {
                                (
                                    link.title.clone(),
                                    Action::core(Event::OpenSideChat {
                                        thread_id: link.thread_id.clone(),
                                    }),
                                )
                            })
                            .collect(),
                    );
                }
            }
            Action::ThreadMoveConfirm(field) => {
                if unsafe { raven::Rwidget_is_valid(field) } != 0 {
                    for (action, value) in [("path", input_text(field)), ("confirm", String::new())]
                    {
                        self.send(
                            ui,
                            Event::ThreadMove {
                                action: action.into(),
                                value,
                            },
                        );
                    }
                }
            }
            Action::HandoffConfirm(field) => {
                if unsafe { raven::Rwidget_is_valid(field) } != 0
                    && self
                        .view
                        .thread
                        .as_ref()
                        .and_then(|thread| thread.machine_handoff.as_ref())
                        .is_some_and(|handoff| handoff.can_confirm)
                    && self.send(
                        ui,
                        Event::ThreadHandoff {
                            action: "prompt".into(),
                            value: input_text(field),
                        },
                    )
                {
                    self.send(
                        ui,
                        Event::ThreadHandoff {
                            action: "confirm".into(),
                            value: String::new(),
                        },
                    );
                }
            }
            Action::HandoffPairing { field, next } => {
                if unsafe { raven::Rwidget_is_valid(field) } != 0 {
                    let value = input_text(field);
                    if !value.trim().is_empty()
                        && self.send(
                            ui,
                            Event::ThreadHandoff {
                                action: "pairing".into(),
                                value,
                            },
                        )
                    {
                        set_input(field, "");
                        self.send(
                            ui,
                            Event::ThreadHandoff {
                                action: next.into(),
                                value: String::new(),
                            },
                        );
                    }
                }
            }
            Action::OpenWorkspaceFile(path) => {
                self.select_pane(ui, Pane::Files);
                if ui.workspace.active() == Pane::Files {
                    self.send(ui, Event::OpenFile { path });
                }
            }
            Action::Chip(kind) => self.chip(ui, kind),
            Action::PanelPick(index) => {
                if let Some(intent) = ui.panel_action(index) {
                    if matches!(intent, Action::RevealHiddenProjects) {
                        ui.reveal_hidden_projects();
                        return;
                    }
                    ui.close_chip_panel();
                    ui.focus_composer();
                    self.handle(ui, intent);
                }
            }
            Action::PanelEnter => {
                let index = ui.panel_highlight();
                if let Some(intent) = ui.panel_action(index) {
                    if matches!(intent, Action::RevealHiddenProjects) {
                        ui.reveal_hidden_projects();
                        return;
                    }
                    ui.close_chip_panel();
                    ui.focus_composer();
                    self.handle(ui, intent);
                }
            }
            Action::PanelMove(delta) => ui.move_panel(delta),
            Action::PanelQueryChanged => {
                let query = ui.panel_query_text();
                ui.set_panel_query(&query);
            }
            Action::ClosePanel => {
                ui.close_chip_panel();
                ui.focus_composer();
            }
            Action::InterruptShortcut => {
                if self.view.composer.can_stop {
                    self.send(ui, Event::Interrupt);
                }
            }
            Action::TogglePlanShortcut => {
                let composer = &self.view.composer;
                if composer.shows_interaction_mode || composer.interaction_mode == "plan" {
                    self.send(
                        ui,
                        Event::SetInteractionMode {
                            mode: if composer.interaction_mode == "plan" {
                                "default"
                            } else {
                                "plan"
                            }
                            .into(),
                        },
                    );
                }
            }
            Action::StepEffort(delta) => {
                let composer = &self.view.composer;
                if !composer.efforts.is_empty() {
                    let current = composer
                        .efforts
                        .iter()
                        .position(|effort| {
                            composer.selected_effort.as_deref() == Some(effort.value.as_str())
                        })
                        .map_or(-1, |index| index as i32);
                    let next = if current < 0 {
                        if delta > 0 {
                            0
                        } else {
                            composer.efforts.len() as i32 - 1
                        }
                    } else {
                        current + delta
                    };
                    if let Some(effort) = usize::try_from(next)
                        .ok()
                        .and_then(|index| composer.efforts.get(index))
                    {
                        self.send(
                            ui,
                            Event::SelectEffort {
                                value: effort.value.clone(),
                            },
                        );
                    }
                }
            }
            Action::FocusComposer => ui.focus_composer(),
            Action::PasteImage => self.paste_image(ui),
            Action::DropImages(paths) => self.drop_images(ui, paths),
            Action::AttachMenu => {
                let mut entries = vec![("Choose Images…".into(), Action::PickAttachments)];
                if media::pasteboard_has_images() {
                    entries.push(("Paste Image".into(), Action::PasteImage));
                }
                ui.menu(entries);
            }
            Action::AttachIssue => {
                let event = Event::OpenIssuePicker {
                    project_id: None,
                    from_draft: self.view.composer.issue_reference_in_draft,
                };
                self.send(ui, event);
            }
            Action::ModelPicker => {
                ui.close_chip_panel();
                ui.forms
                    .show(FormKind::Models, ui.window, &self.view, &ui.action_queue())
            }
            Action::BrowseFolders => {
                if self.send(
                    ui,
                    Event::BrowseFolders {
                        path: String::new(),
                    },
                ) {
                    ui.forms
                        .show(FormKind::Folders, ui.window, &self.view, &ui.action_queue());
                }
            }
            Action::CloneRepository => {
                let open = Event::ProjectClone {
                    action: "open".into(),
                    value: String::new(),
                };
                let browse = Event::BrowseFolders {
                    path: String::new(),
                };
                if self.send(ui, open) && self.send(ui, browse) {
                    ui.forms
                        .show(FormKind::Clone, ui.window, &self.view, &ui.action_queue());
                }
            }
            Action::ImportSessions => {
                if self.send(ui, Event::ScanAgentSessions) {
                    ui.forms
                        .show(FormKind::Import, ui.window, &self.view, &ui.action_queue());
                }
            }
            Action::ScheduleThread => {
                if let Some(thread) = &self.view.thread {
                    let draft = schedule::for_thread(thread);
                    self.edit_schedule(ui, draft);
                }
            }
            Action::NewScheduledTask => {
                if let Some(project) = scheduled::default_project(&self.view.settings.projects) {
                    let draft = schedule::new_task(&project.id);
                    self.edit_schedule(ui, draft);
                }
            }
            Action::ScheduleDraft(draft) => self.edit_schedule(ui, *draft),
            Action::DuplicateSchedule(id) => {
                if let Some(task) = self.scheduled_task(&id) {
                    let draft = schedule::duplicate(task);
                    self.edit_schedule(ui, draft);
                }
            }
            Action::EditSchedule(id) => {
                if let Some(task) = self.scheduled_task(&id) {
                    let draft = schedule::from_task(task);
                    self.edit_schedule(ui, draft);
                } else if self.load_settings(ui, "scheduled") {
                    ui.forms.schedule_id = Some(id);
                }
            }
            Action::InsertScheduleToken(token) => ui.forms.insert_schedule_token(token),
            Action::SearchScheduled(query) => {
                ui.workspace.search_scheduled(query, &self.view, self.dark);
            }
            Action::FilterScheduled(filter) => {
                ui.workspace.filter_scheduled(filter, &self.view, self.dark);
            }
            Action::CloseForm => {
                ui.forms.schedule_id = None;
                match ui.forms.kind() {
                    Some(FormKind::Issue) => {
                        self.send(ui, Event::CloseIssuePicker);
                    }
                    Some(FormKind::Clone) => self.close_clone_sheet(ui),
                    _ => {}
                }
                ui.forms.close();
            }
            Action::RefreshForm => {
                ui.forms.update(&self.view, &ui.action_queue());
                ui.bot_dialogs.refresh();
            }
            Action::SaveBot => {
                if let Some(event) = ui.bot_dialogs.save() {
                    self.send(ui, event);
                }
            }
            Action::SaveBotText => {
                if let Some(event) = ui.bot_dialogs.save_text() {
                    self.send(ui, event);
                }
            }
            Action::SearchIssues => {
                if let Some(query) = ui.forms.issue_query() {
                    self.send(ui, Event::SetIssuePickerQuery { query });
                    self.send(ui, Event::SearchIssuePicker);
                }
            }
            Action::CommitImport => {
                if let Some(event) = ui.forms.import() {
                    self.send(ui, event);
                }
            }
            Action::CommitSchedule => {
                let events = ui.forms.schedule(&self.view);
                if !events.is_empty() && events.into_iter().all(|event| self.send(ui, event)) {
                    ui.forms.close();
                }
            }
            Action::PickModel {
                instance,
                model,
                service_id,
                service_revision,
            } => {
                let picked = match (service_id, service_revision) {
                    (Some(service_id), Some(service_revision)) => Event::SelectModelService {
                        instance_id: instance,
                        model,
                        service_id,
                        service_revision,
                    },
                    _ => Event::SelectModel {
                        instance_id: instance,
                        model,
                    },
                };
                if self.send(ui, picked) {
                    ui.forms.close();
                }
            }
            Action::AddBrowsedFolder(path) => {
                if self.send(ui, Event::AddProject { path }) {
                    ui.forms.close();
                }
            }
            Action::ThreadActions => {
                if let Some(thread) = &self.view.thread {
                    self.thread_menu(ui, thread.id.clone());
                }
            }
            Action::UsageDetails => {
                if let Some(usage) = self.view.thread.as_ref().and_then(|t| t.usage.as_ref()) {
                    let actions = ui.action_queue();
                    ui.usage_details.open(ui.window, usage, &actions);
                }
            }
            Action::UsageDetailsDone(next) => {
                ui.usage_details.close();
                self.send(ui, Event::CloseOpenCodeContext);
                if let Some(next) = next {
                    self.handle(ui, *next);
                }
            }
            Action::OpenIssue(issue_id) => {
                let actions = ui.action_queue();
                self.send(ui, Event::SelectIssue { issue_id });
                ui.workspace.issues.show(true, &actions);
            }
            Action::IssueList => {
                let actions = ui.action_queue();
                ui.workspace.issues.show(false, &actions);
            }
            Action::NewIssue => {
                let actions = ui.action_queue();
                let scope = self.view.issues.issue_compose.scope.clone();
                self.send(ui, Event::NewIssue { scope });
                ui.workspace.issues.compose(true, &actions);
            }
            Action::CancelIssue => {
                let actions = ui.action_queue();
                ui.workspace.issues.compose(false, &actions);
            }
            Action::IssueScope(scope) => {
                ui.workspace.issues.scope_picked();
                self.send(ui, Event::NewIssue { scope });
            }
            Action::IssueTemplate(key) => {
                let actions = ui.action_queue();
                ui.workspace.issues.use_template(&key, &actions);
            }
            Action::CreateIssue => {
                if let Some(event) = ui.workspace.issues.new_issue() {
                    self.send(ui, event);
                }
            }
            Action::PostIssueComment => {
                if let Some(event) = ui.workspace.issues.new_comment() {
                    self.send(ui, event);
                }
            }
            Action::RefreshIssues => {
                if let Some(project_id) = self.view.issues.issue_project.clone() {
                    self.send(ui, Event::LoadIssues { project_id });
                }
            }
            Action::CloseImagePreview => self.close_gallery(ui),
            Action::ToggleGallery { id, side } => ui.transcript(side).toggle_gallery(id),
            Action::Noop => {}
            Action::MoveSuggestion(delta) => {
                if self.view.composer.mention.is_some() {
                    self.send(ui, Event::MoveMention { delta });
                } else {
                    ui.move_suggestion(delta);
                }
            }

            Action::StashMenu => self.stash_menu(ui),
            Action::ComposerEnter => {
                if let Some(index) = ui.suggestion_index() {
                    self.pick_suggestion(ui, index);
                } else {
                    self.submit(ui, false);
                }
            }
            Action::Suggestion(index) => {
                self.pick_suggestion(ui, index);
            }
            Action::DismissSuggestions => {
                ui.dismiss_suggestions();
                self.send(ui, Event::DismissMention);
            }
            Action::AcceptPrompt => {
                self.send(ui, Event::AcceptPromptSuggestion);
                ui.focus_composer();
            }
            Action::RecallPrompt(delta) => {
                self.send(ui, Event::RecallPrompt { delta });
            }
            Action::ServerSelected(index) => {
                if let Some(id) = ui
                    .server(index)
                    .filter(|id| *id != self.view.connection.active_environment_id)
                {
                    if self.send(ui, Event::SelectEnvironment { id }) {
                        self.picture_cancelled = true;
                    }
                }
            }
            Action::ShowConnections => ui.toggle_connections(&self.view.connection),
            Action::Pair => {
                let link = ui.remote_link();
                if link.is_empty() {
                    ui.notice("Paste a remote pairing link first.", false);
                } else if self.send(ui, Event::ConnectRemote { link }) {
                    self.picture_cancelled = true;
                    ui.clear_pairing();
                    ui.notice("", false);
                }
            }
            Action::RetryStore => {
                if self.enqueue(ui, Command::RetryStore) {
                    ui.notice("Opening saved credentials…", false);
                }
            }
            Action::QuestionChanged => {
                ui.requests.changed();
                ui.side_chat.requests.changed();
            }
            Action::SubmitQuestion(id) => {
                if let Some(event) = ui
                    .requests
                    .answer(&id)
                    .or_else(|| ui.side_chat.requests.answer(&id))
                    && self.send(ui, event)
                {
                    ui.requests.mark_sent(&id);
                    ui.side_chat.requests.mark_sent(&id);
                }
            }
            Action::Approve {
                request_id,
                decision,
            } => {
                if let Some(event) = ui
                    .requests
                    .approval(&request_id, decision)
                    .or_else(|| ui.side_chat.requests.approval(&request_id, decision))
                    && self.send(ui, event)
                {
                    ui.requests.mark_sent(&request_id);
                    ui.side_chat.requests.mark_sent(&request_id);
                }
            }
            action => self.handle_workspace(ui, action),
        }
    }

    fn submit(&mut self, ui: &mut Ui, steer: bool) {
        let available = if steer {
            self.view.composer.can_steer
        } else {
            self.view.composer.can_send
        };
        if !available
            || self.pending_send.is_some()
            || self.pending_picture.is_some()
            || !self.ready
        {
            return;
        }
        let text = ui.draft();
        if (text.trim().is_empty() && (steer || self.view.composer.attachments.is_empty()))
            || !self.enqueue(ui, Command::Submit { text, steer })
        {
            return;
        }
        self.pending_send = Some(PendingSend::new(
            &self.view.composer,
            self.view.toast.as_ref(),
        ));
        ui.block_send(true, &self.view);
        self.send_blocked = true;
    }

    /// Runs a result of the palette. What has a pane here is shown by the
    /// shell; the core does the rest.
    fn run_palette_item(&mut self, ui: &mut Ui, id: String) {
        let Some(palette) = &self.view.palette else {
            return;
        };
        let id = if id.is_empty() {
            match palette.items.get(palette.highlighted as usize) {
                Some(item) => item.id.clone(),
                None => return,
            }
        } else {
            id
        };
        let (kind, what) = id.split_once(':').unwrap_or_default();
        let pane = match (kind, what) {
            ("action", "issues") => Some(Pane::Issues),
            ("action", "pull-requests") => Some(Pane::PullRequests),
            ("action", "limits") => Some(Pane::Limits),
            ("action", "usage") => Some(Pane::Usage),
            ("action", "bots") => Some(Pane::Bots),
            ("action", tab) => Pane::of_tab(tab),
            _ => None,
        };
        if (kind, what) == ("action", "scheduled-tasks") {
            self.send(ui, Event::ClosePalette);
            self.select_pane(ui, Pane::Settings);
            self.handle(ui, Action::SettingsTab(settings::SCHEDULED));
            return;
        }
        if let Some(pane) = pane {
            self.send(ui, Event::ClosePalette);
            self.select_pane(ui, pane);
            return;
        }
        match (kind, what) {
            ("file" | "match", _) => self.select_pane(ui, Pane::Files),
            (
                "action",
                "go-to-file" | "search-project" | "toggle-panel" | "settle" | "pin" | "new-bot",
            ) => {}
            _ => self.select_pane(ui, Pane::Chat),
        }
        self.send(ui, Event::RunPaletteItem { id });
    }

    fn load_settings(&mut self, ui: &mut Ui, section: &str) -> bool {
        self.send(
            ui,
            Event::LoadSettings {
                section: section.into(),
            },
        )
    }

    fn scheduled_task(&self, id: &str) -> Option<&domovoi_core::view::ScheduledTaskView> {
        self.view
            .settings
            .scheduled_tasks
            .iter()
            .find(|task| task.id == id)
    }

    /// Opens the task editor. The threads it offers come with the tasks.
    fn edit_schedule(&mut self, ui: &mut Ui, draft: domovoi_core::ScheduledTaskEdit) {
        ui.forms.schedule_id = None;
        if self.view.settings.scheduled_thread_choices.is_empty() {
            self.load_settings(ui, "scheduled");
        }
        ui.forms.schedule_draft = Some(draft);
        ui.forms.show(
            FormKind::Schedule,
            ui.window,
            &self.view,
            &ui.action_queue(),
        );
    }

    fn terminal_menu(&self, ui: &Ui, id: &str) {
        let Some(terminal) = self
            .view
            .sidebar
            .terminal_attention
            .iter()
            .find(|terminal| terminal.instance_id == id)
        else {
            return;
        };
        let mut entries = vec![(
            "Open terminal".to_owned(),
            Action::OpenTerminal {
                thread_id: terminal.thread_id.clone(),
                terminal_id: terminal.terminal_id.clone(),
            },
        )];
        if let Some(thread_id) = &terminal.agent_thread_id {
            entries.push((
                "Open conversation".into(),
                Action::core(Event::SelectThread {
                    thread_id: thread_id.clone(),
                }),
            ));
        }
        ui.menu(entries);
    }

    fn close_clone_sheet(&self, ui: &Ui) {
        let close = Event::ProjectClone {
            action: "close".into(),
            value: String::new(),
        };
        self.send(ui, close);
    }

    fn sidebar_add(&self, ui: &Ui) {
        let mut entries = vec![
            (
                "New project…".into(),
                Action::EditText {
                    title: "New project",
                    initial: String::new(),
                    edit: TextEdit::NewProject,
                },
            ),
            (
                "Add server folder by path…".into(),
                Action::EditText {
                    title: "Server folder path",
                    initial: String::new(),
                    edit: TextEdit::AddProject,
                },
            ),
            ("Browse server folders…".into(), Action::BrowseFolders),
            ("Import agent sessions…".into(), Action::ImportSessions),
            (
                "New scratch conversation".into(),
                Action::core(Event::OpenScratch),
            ),
        ];
        if self.view.clone_sheet.supported {
            entries.insert(1, ("Clone repository…".into(), Action::CloneRepository));
        }
        ui.menu(entries);
    }

    fn project_menu(&self, ui: &Ui, id: String) {
        let Some(project) = self
            .view
            .sidebar
            .projects
            .iter()
            .chain(&self.view.sidebar.hidden_projects)
            .find(|project| project.id == id)
        else {
            return;
        };
        let mut entries = vec![
            (
                "New conversation".into(),
                Action::core(Event::NewThread {
                    project_id: Some(id.clone()),
                }),
            ),
            (
                "Start from issue…".into(),
                Action::core(Event::OpenIssuePicker {
                    project_id: Some(id.clone()),
                    from_draft: false,
                }),
            ),
            (
                "Rename…".into(),
                Action::EditText {
                    title: "Rename project",
                    initial: project.title.clone(),
                    edit: TextEdit::Project(id.clone()),
                },
            ),
        ];
        entries.push(("Change icon…".into(), Action::OpenIconEditor(id.clone())));
        entries.push((
            if project.pinned {
                "Unpin project".into()
            } else {
                "Pin project".into()
            },
            Action::core(Event::SetProjectPinned {
                project_id: id.clone(),
                pinned: !project.pinned,
            }),
        ));
        entries.push((
            if project.hidden {
                "Show project".into()
            } else {
                "Hide project".into()
            },
            Action::core(Event::SetProjectHidden {
                project_id: id.clone(),
                hidden: !project.hidden,
            }),
        ));
        entries.push((
            "Tags…".into(),
            Action::TagMenu {
                id: id.clone(),
                project: true,
            },
        ));
        if !project.is_scratch {
            entries.push((
                "Remove project…".into(),
                Action::Confirm {
                    title: "Remove project?".into(),
                    detail: project.title.clone(),
                    event: Box::new(Event::RemoveProject { project_id: id }),
                },
            ));
        }
        ui.menu(entries);
    }

    /// Every tag, checked where the thread or project holds it itself, and
    /// a new one that goes straight on it.
    fn tag_menu(&self, ui: &Ui, id: String, project: bool) {
        let sidebar = &self.view.sidebar;
        let held: Vec<&str> = if project {
            sidebar
                .projects
                .iter()
                .chain(&sidebar.hidden_projects)
                .find(|held| held.id == id)
                .map(|held| held.tags.iter().map(|tag| tag.id.as_str()).collect())
                .unwrap_or_default()
        } else {
            sidebar
                .sections
                .iter()
                .flat_map(|section| &section.rows)
                .chain(
                    sidebar
                        .projects
                        .iter()
                        .flat_map(|project| project.threads.iter().chain(&project.earlier)),
                )
                .chain(&sidebar.settled)
                .chain(&sidebar.snoozed)
                .chain(&sidebar.surface_threads)
                .chain(&sidebar.search_rows)
                .find(|row| row.id == id)
                .map(|row| {
                    row.tags
                        .iter()
                        .filter(|tag| !tag.inherited)
                        .map(|tag| tag.id.as_str())
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut checks = Vec::new();
        let mut entries: Vec<(String, Action)> = sidebar
            .tags
            .iter()
            .map(|tag| {
                let on = held.contains(&tag.id.as_str());
                checks.push(on);
                let event = if project {
                    Event::SetProjectTag {
                        project_id: id.clone(),
                        tag_id: tag.id.clone(),
                        on: !on,
                    }
                } else {
                    Event::SetThreadTag {
                        thread_id: id.clone(),
                        tag_id: tag.id.clone(),
                        on: !on,
                    }
                };
                (tag.name.clone(), Action::core(event))
            })
            .collect();
        let target = if project {
            settings::TagTarget::Project(id)
        } else {
            settings::TagTarget::Thread(id)
        };
        entries.push((
            "New tag…".into(),
            settings::prompt_tag(target, "", &self.view.settings.tag_palette, ""),
        ));
        ui.checked_menu(entries, &checks);
    }

    fn search_chip_menu(&self, ui: &Ui, index: u32) {
        let Some(chip) = self.view.sidebar.search_chips.get(index as usize) else {
            return;
        };
        let mut entries = Vec::new();
        if !chip.is_default && chip.kind != "content" {
            entries.push((
                if chip.negative { "Include" } else { "Exclude" }.to_owned(),
                Action::core(Event::ToggleSearchChipNegated { index }),
            ));
        }
        entries.push((
            "Remove".into(),
            Action::core(Event::RemoveSearchChip { index }),
        ));
        ui.menu(entries);
    }

    fn thread_menu(&self, ui: &Ui, id: String) {
        let sidebar = &self.view.sidebar;
        let row = sidebar
            .sections
            .iter()
            .flat_map(|group| &group.rows)
            .chain(
                sidebar
                    .projects
                    .iter()
                    .flat_map(|project| project.threads.iter().chain(&project.earlier)),
            )
            .chain(&sidebar.settled)
            .chain(&sidebar.snoozed)
            .chain(&sidebar.surface_threads)
            .chain(&sidebar.search_rows)
            .find(|row| row.id == id);
        let page = self.view.thread.as_ref().filter(|page| page.id == id);
        if let Some(bot) = page
            .and_then(|page| page.bot.as_ref())
            .or_else(|| row.and_then(|row| row.bot.as_ref()))
        {
            return ui.menu(bots::menu(bot, &id));
        }
        let title = row
            .map(|row| row.title.as_str())
            .or_else(|| page.map(|page| page.title.as_str()))
            .unwrap_or("");
        let pinned = row.map_or_else(|| page.is_some_and(|page| page.pinned), |row| row.pinned);
        let settled = row.map_or_else(|| page.is_some_and(|page| page.settled), |row| row.settled);
        let muted = row.is_some_and(|row| row.muted);
        let archived = row.map_or_else(
            || page.is_some_and(|page| page.archived),
            |row| row.archived,
        );
        let now = now_ms();
        let mut entries = vec![
            (
                "Rename…".into(),
                Action::EditText {
                    title: "Rename conversation",
                    initial: title.into(),
                    edit: TextEdit::Thread(id.clone()),
                },
            ),
            (
                if pinned { "Unpin" } else { "Pin" }.into(),
                Action::core(Event::PinThread {
                    thread_id: id.clone(),
                    pinned: !pinned,
                }),
            ),
            (
                if settled { "Mark active" } else { "Settle" }.into(),
                Action::core(Event::SettleThread {
                    thread_id: id.clone(),
                    settled: !settled,
                }),
            ),
            (
                "Mark unread".into(),
                Action::core(Event::MarkThreadUnread {
                    thread_id: id.clone(),
                }),
            ),
            (
                "Regenerate title".into(),
                Action::core(Event::RegenerateTitle {
                    thread_id: id.clone(),
                }),
            ),
            (
                "Snooze for one hour".into(),
                Action::core(Event::SnoozeThread {
                    thread_id: id.clone(),
                    until_ms: now + 3_600_000,
                }),
            ),
            (
                "Snooze for one day".into(),
                Action::core(Event::SnoozeThread {
                    thread_id: id.clone(),
                    until_ms: now + 86_400_000,
                }),
            ),
            (
                if muted {
                    "Unmute notifications"
                } else {
                    "Mute notifications"
                }
                .into(),
                Action::core(Event::MuteThread {
                    thread_id: id.clone(),
                    muted: !muted,
                }),
            ),
            (
                if archived { "Unarchive" } else { "Archive" }.into(),
                Action::core(Event::ArchiveThread {
                    thread_id: id.clone(),
                    archived: !archived,
                }),
            ),
        ];
        if row.is_some_and(|row| row.snoozed_until_ms > 0) {
            entries.push((
                "Wake now".into(),
                Action::core(Event::SnoozeThread {
                    thread_id: id.clone(),
                    until_ms: 0,
                }),
            ));
        }
        if let Some(page) = page {
            if page.can_fork {
                entries.push((
                    "Fork conversation".into(),
                    Action::core(Event::ForkThread {
                        thread_id: id.clone(),
                    }),
                ));
            }
            if page.can_continue_in_claude_code {
                entries.push((
                    "Continue in Claude Code".into(),
                    Action::core(Event::ContinueInClaudeCode),
                ));
            }
            if page.can_merge_back {
                entries.push(("Merge back".into(), Action::core(Event::MergeBack)));
            }
            if let Some(parent) = &page.parent {
                entries.push((
                    format!("Open parent · {}", parent.title),
                    Action::core(Event::SelectThread {
                        thread_id: parent.thread_id.clone(),
                    }),
                ));
            }
            if page.tools.is_some() {
                entries.push((
                    "Tools…".into(),
                    Action::core(Event::ThreadTools {
                        action: "open".into(),
                        name: String::new(),
                        value: String::new(),
                    }),
                ));
            }
            if page.thread_move.is_some() {
                entries.push((
                    "Move to project…".into(),
                    Action::core(Event::ThreadMove {
                        action: "open".into(),
                        value: String::new(),
                    }),
                ));
            }
            if page
                .machine_handoff
                .as_ref()
                .is_some_and(|handoff| handoff.can_open && !handoff.locked)
            {
                entries.push((
                    "Continue on another machine…".into(),
                    Action::core(Event::ThreadHandoff {
                        action: "open".into(),
                        value: String::new(),
                    }),
                ));
            }
            for checkpoint in page
                .checkpoints
                .iter()
                .filter(|checkpoint| checkpoint.can_revert)
            {
                entries.push((
                    format!("Revert · {}", checkpoint.label),
                    Action::Confirm {
                        title: "Revert to checkpoint?".into(),
                        detail: checkpoint.label.clone(),
                        event: Box::new(Event::Revert {
                            checkpoint_id: checkpoint.id.clone(),
                        }),
                    },
                ));
            }
            entries.push(("Reload".into(), Action::core(Event::ReloadThread)));
            if page.worktree_path.is_some() && page.project_title == "No project" {
                entries.push((
                    "Make this folder a project".into(),
                    Action::core(Event::PromoteScratchThread {
                        thread_id: id.clone(),
                    }),
                ));
            }
            entries.push((
                "Forget allowed tools".into(),
                Action::core(Event::ForgetThreadPermissions {
                    thread_id: id.clone(),
                }),
            ));
            if !archived {
                entries.push(("Schedule this conversation…".into(), Action::ScheduleThread));
            }
            for (script, action) in git::GitMenu::Scripts.entries(&self.view.panel.git) {
                entries.push((format!("Run · {script}"), action));
            }
            if page.pull_request_status.is_none() {
                if page.can_create_pull_request {
                    entries.push((
                        "Create pull request…".into(),
                        Action::core(Event::PreparePullRequest),
                    ));
                }
                entries.push(("Link pull request…".into(), work::link_prompt()));
            }
            for side in &page.side_chats {
                entries.push((
                    side.title.clone(),
                    Action::core(Event::OpenSideChat {
                        thread_id: side.thread_id.clone(),
                    }),
                ));
            }
        }
        if self.view.composer.issue_available && self.view.composer.issue_disabled_reason.is_none()
        {
            entries.push((
                "Attach issue…".into(),
                Action::core(Event::OpenIssuePicker {
                    project_id: None,
                    from_draft: true,
                }),
            ));
        }
        entries.push((
            "Tags…".into(),
            Action::TagMenu {
                id: id.clone(),
                project: false,
            },
        ));
        entries.push((
            "Delete conversation…".into(),
            Action::Confirm {
                title: "Delete conversation?".into(),
                detail: title.into(),
                event: Box::new(Event::DeleteThread { thread_id: id }),
            },
        ));
        ui.menu(entries);
    }

    fn stash_menu(&self, ui: &Ui) {
        let mut entries = Vec::new();
        if !self.view.composer.draft.trim().is_empty() {
            entries.push(("Stash draft".into(), Action::core(Event::StashDraft)));
        }
        for (index, description) in self.view.composer.stash.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                break;
            };
            entries.push((
                format!("Restore · {description}"),
                Action::core(Event::RestoreStash { index }),
            ));
            entries.push((
                format!("Discard · {description}"),
                Action::core(Event::DropStash { index }),
            ));
        }
        ui.menu(entries);
    }

    fn pick_suggestion(&self, ui: &Ui, index: i32) -> bool {
        let view = &self.view.composer;
        if ui.draft() != view.draft {
            return false;
        }
        if let Some(mention) = &view.mention
            && let Some(item) = mention.items.get(if index < 0 {
                mention.highlighted as usize
            } else {
                index as usize
            })
        {
            return self.send(
                ui,
                Event::PickMention {
                    id: item.id.clone(),
                },
            );
        }
        let index = index.max(0) as usize;
        if let Some(command) = view.slash_commands.get(index) {
            return self.send(
                ui,
                Event::PickSlashCommand {
                    name: command.name.clone(),
                },
            );
        }
        if let Some(skill) = view.skills.get(index) {
            return self.send(
                ui,
                Event::PickSkill {
                    name: skill.name.clone(),
                },
            );
        }
        false
    }

    fn picture_ready(&mut self, ui: &mut Ui, result: Result<Attachment, String>) {
        let target = self.pending_picture.take();
        if self.picture_cancelled || target.as_ref() != Some(&DraftTarget::from_view(&self.view)) {
            ui.notice(
                "The conversation changed while the image was being prepared.",
                false,
            );
            return;
        }
        match result {
            Ok(picture) => {
                ui.add_thumbnail(&picture.name, &picture.bytes);
                if self.send(
                    ui,
                    Event::AddAttachment {
                        name: picture.name,
                        mime_type: picture.mime_type,
                        size_bytes: picture.size_bytes,
                        bytes: picture.bytes,
                    },
                ) {
                    ui.notice("", false);
                }
            }
            Err(error) => ui.notice(&error, false),
        }
    }

    fn chip(&self, ui: &mut Ui, kind: ChipPanel) {
        if ui.panel_open() == Some(kind) {
            ui.close_chip_panel();
            ui.focus_composer();
            return;
        }
        let rows = composer_chips::panel_rows(kind, &self.view.composer, &self.view.sidebar);
        if rows.is_empty() {
            ui.close_chip_panel();
            return;
        }
        ui.open_chip_panel(kind, rows);
    }

    fn can_prepare_picture(&self) -> bool {
        self.ready
            && !self.view.connection.active_environment_id.is_empty()
            && self.pending_picture.is_none()
            && self.image_picker.is_none()
            && self.pending_send.is_none()
    }

    fn paste_image(&mut self, ui: &Ui) {
        if !self.can_prepare_picture() {
            return;
        }
        let Some((name, bytes)) = media::pasteboard_image() else {
            ui.notice("There is no picture on the clipboard.", false);
            return;
        };
        self.picture_cancelled = false;
        let target = DraftTarget::from_view(&self.view);
        if self.enqueue(
            ui,
            Command::PreparePictureBytes {
                name,
                bytes,
                policy: self.view.composer.upload_policy.clone(),
            },
        ) {
            self.pending_picture = Some(target);
            ui.notice("Preparing image…", false);
        }
    }

    fn drop_images(&mut self, ui: &Ui, paths: Vec<String>) {
        if !self.can_prepare_picture() {
            return;
        }
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        self.picture_cancelled = false;
        let target = DraftTarget::from_view(&self.view);
        if self.enqueue(
            ui,
            Command::PreparePicture {
                path: PathBuf::from(path),
                policy: self.view.composer.upload_policy.clone(),
            },
        ) {
            self.pending_picture = Some(target);
            ui.notice("Preparing image…", false);
        }
    }

    fn fetch_images(&mut self, ui: &mut Ui, requests: Vec<FetchImage>) {
        for request in requests {
            if !self.enqueue(ui, Command::FetchImage(request.clone())) {
                ui.workspace.image_failed(&request.url);
            }
        }
    }

    fn close_gallery(&mut self, ui: &mut Ui) {
        if ui.workspace.active() != Pane::Image {
            return;
        }
        let opener = ui.workspace.gallery_opener();
        self.select_pane(ui, Pane::Chat);
        let restored = opener.is_some_and(|(gallery, index, side)| {
            ui.transcript(side).focus_gallery(&gallery, index)
        });
        if !restored {
            ui.focus_composer();
        }
    }

    fn select_pane(&mut self, ui: &mut Ui, pane: Pane) {
        if ui.workspace.active() == pane {
            return;
        }
        // The local selection records the panel command we last enqueued. The
        // view may still be showing the result of an earlier click.
        let shown = panel_of(&self.view);
        let open = ui.workspace.active().core_tab().is_some() || shown == (true, "pr");
        if let Some(tab) = pane.core_tab() {
            if self.view.thread.is_none() || !self.send(ui, Event::ShowPanel { tab: tab.into() }) {
                return;
            }
            self.asked_panel = (shown != (true, tab)).then_some(tab);
        } else if open {
            if !self.send(ui, Event::TogglePanel) {
                return;
            }
            self.asked_panel = shown.0.then_some("");
        }
        let left = ui.workspace.active().route();
        if pane.route().is_some() && left.is_none() {
            self.chat_route.clone_from(&self.view.route);
        }
        let route = match (pane.route(), left) {
            (Some(route), _) => Some(route.to_owned()),
            (None, Some(_)) if self.view.thread.is_some() => Some("thread".to_owned()),
            (None, Some(_)) => Some(self.chat_route.clone()),
            (None, None) => None,
        };
        ui.workspace.select(pane, &self.view, self.dark);
        if let Some(route) = route
            && self.send(
                ui,
                Event::ShowRoute {
                    route: route.clone(),
                },
            )
        {
            self.asked_route = (self.view.route != route).then_some(route);
        }
        if pane == Pane::Providers {
            self.send(
                ui,
                Event::LoadSettings {
                    section: "providers".into(),
                },
            );
            self.send(ui, Event::LoadLimits);
            self.send(ui, Event::LoadModelServices);
        } else if pane == Pane::Models {
            ui.workspace.models.opened();
            self.send(
                ui,
                Event::LoadSettings {
                    section: "models".into(),
                },
            );
        } else if pane == Pane::Tools {
            self.send(
                ui,
                Event::LoadSettings {
                    section: "tools".into(),
                },
            );
        } else if pane == Pane::Settings {
            ui.workspace.set_settings_tab(0, &self.view, self.dark);
            self.send(
                ui,
                Event::LoadSettings {
                    section: "general".into(),
                },
            );
        }
    }

    fn handle_workspace(&mut self, ui: &mut Ui, action: Action) {
        match action {
            Action::OpenPane(pane) => self.select_pane(ui, pane),
            Action::OpenDiffSource(source) => {
                self.send(ui, Event::SelectDiffSource { source });
                self.select_pane(ui, Pane::Diff);
            }
            Action::SelectDiffSource(index) => {
                if let Some(event) = workspace::diff_source_event(&self.view, index) {
                    self.send(ui, event);
                }
            }
            Action::DiffSourceMenu => {
                let entries = self
                    .view
                    .panel
                    .diff
                    .sources
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        (choice.label.clone(), Action::SelectDiffSource(index as i32))
                    })
                    .collect::<Vec<_>>();
                ui.menu(entries);
            }
            Action::ToggleDiffFile(path) => {
                let expanded = self
                    .view
                    .panel
                    .diff
                    .files
                    .iter()
                    .find(|f| f.path == path)
                    .is_some_and(|f| !f.expanded);
                self.send(ui, Event::SetDiffFileExpanded { path, expanded });
            }
            Action::RevealItem(id) => {
                self.send(
                    ui,
                    Event::RevealItem {
                        item_id: id.clone(),
                    },
                );
                self.select_pane(ui, Pane::Chat);
                ui.transcript(false).reveal(id);
            }
            Action::OpenArtifact(artifact_id) => {
                if let Some(thread) = &self.view.thread {
                    let event = Event::OpenArtifact {
                        thread_id: thread.id.clone(),
                        artifact_id,
                        version: None,
                        dark: self.dark,
                    };
                    if self.send(ui, event) {
                        ui.workspace.select(Pane::Artifacts, &self.view, self.dark);
                    }
                }
            }
            Action::ArtifactVersion(Some(version)) => {
                self.send(
                    ui,
                    Event::SelectArtifactVersion {
                        version,
                        dark: self.dark,
                    },
                );
            }
            Action::ArtifactVersion(None) => {}
            Action::PickAttachments => {
                if self.ready
                    && !self.view.connection.active_environment_id.is_empty()
                    && self.pending_picture.is_none()
                    && self.image_picker.is_none()
                    && self.pending_send.is_none()
                {
                    if let Some(picker) = ImagePicker::open(ui.window) {
                        self.image_picker = Some((picker, DraftTarget::from_view(&self.view)));
                        self.picture_cancelled = false;
                    } else {
                        ui.notice("Could not open the image picker.", false);
                    }
                }
            }
            Action::OpenGallery {
                gallery,
                index,
                images,
                side,
            } => {
                let requests = ui
                    .workspace
                    .show_gallery(gallery, images, index, side, &self.view, self.dark);
                self.fetch_images(ui, requests);
                ui.workspace.gallery_focus();
            }
            Action::GalleryStep(delta) => {
                let requests = ui.workspace.gallery_step(delta);
                self.fetch_images(ui, requests);
            }
            Action::GallerySelect(index) => {
                let requests = ui.workspace.gallery_select(index);
                self.fetch_images(ui, requests);
            }
            Action::GalleryZoom(actual) => ui.workspace.gallery_zoom(actual),
            Action::GalleryZoomStep(direction) => ui.workspace.gallery_zoom_step(direction),
            Action::GalleryPan(horizontal, vertical) => {
                ui.workspace.gallery_pan(horizontal, vertical);
            }
            Action::GalleryToggleZoom => ui.workspace.gallery_toggle_zoom(),
            Action::GalleryRetry => {
                let requests = ui.workspace.gallery_retry();
                self.fetch_images(ui, requests);
            }
            Action::RetryInlineImage {
                side,
                url,
                cache_key,
            } => {
                let request = ui.transcript(side).retry_inline_image(&url, &cache_key);
                self.fetch_images(ui, vec![request]);
            }
            Action::GalleryDrag(dx, dy) => ui.workspace.gallery_drag(dx, dy),
            Action::GallerySwipe(dx) => {
                let requests = ui.workspace.gallery_swipe(dx);
                self.fetch_images(ui, requests);
            }
            Action::FetchImage(request) => {
                if !self.enqueue(ui, Command::FetchImage(request.clone())) {
                    ui.workspace.image_failed(&request.url);
                }
            }
            Action::OpenUrl(url) => {
                if !open_external_url(&url) {
                    ui.notice("Could not open this link in the browser.", false);
                }
            }
            Action::Confirm {
                title,
                detail,
                event,
            } => {
                if confirm(ui.window, &title, &detail) {
                    self.send(ui, *event);
                }
            }
            Action::SelectTerminal(index) => {
                if let Some(tab) = usize::try_from(index)
                    .ok()
                    .and_then(|index| self.view.panel.terminal.tabs.get(index))
                    .filter(|tab| !tab.active)
                {
                    self.send(
                        ui,
                        Event::SelectTerminal {
                            terminal_id: tab.id.clone(),
                        },
                    );
                }
            }
            Action::TerminalCopy => {
                if let Some(screen) = &self.view.panel.terminal.active {
                    terminal::copy_screen(screen);
                }
            }
            Action::TerminalJumpToLive => {
                if let Some(screen) = &self.view.panel.terminal.active {
                    let lines = i32::try_from(screen.scrollback_offset).unwrap_or(i32::MAX);
                    self.send(ui, Event::TerminalScroll { lines: -lines });
                }
            }
            Action::TerminalDividerReleased => {
                if ui.workspace.active() == Pane::Terminal
                    && let Some(event) = ui.workspace.terminal.divider_position()
                {
                    self.send(ui, event);
                }
            }
            Action::TerminalPaste => {
                if self
                    .view
                    .panel
                    .terminal
                    .active
                    .as_ref()
                    .is_some_and(|screen| !screen.watching && !screen.exited)
                {
                    let text = unsafe { raven::text(raven::Rclipboard_get_text()) };
                    if !text.is_empty() {
                        self.send(ui, Event::TerminalPaste { text });
                    }
                }
            }
            Action::RenameTerminal => {
                if let Some(tab) = self.view.panel.terminal.tabs.iter().find(|tab| tab.active) {
                    let actions = ui.action_queue();
                    ui.workspace
                        .terminal
                        .begin_rename(&tab.id, &tab.label, &actions);
                }
            }
            Action::SaveTerminalName => {
                if let Some(label) = ui.workspace.terminal.rename_value()
                    && self.send(ui, Event::RenameTerminal { label })
                {
                    ui.workspace.terminal.cancel_rename();
                }
            }
            Action::CancelTerminalName => ui.workspace.terminal.cancel_rename(),
            Action::CreateHostTerminal => {
                if let Some((name, cwd)) = ui.workspace.host_terminals.draft() {
                    self.send(ui, Event::WorkspaceDraft { name, cwd });
                } else {
                    self.send(
                        ui,
                        Event::WorkspaceDraft {
                            name: String::new(),
                            cwd: String::new(),
                        },
                    );
                }
                self.send(ui, Event::WorkspaceNewTerminal);
            }
            Action::HostTerminalPaste => {
                if self
                    .view
                    .workspace_terminals
                    .screens
                    .first()
                    .is_some_and(|screen| !screen.watching && !screen.exited)
                {
                    let text = unsafe { raven::text(raven::Rclipboard_get_text()) };
                    if !text.is_empty() {
                        self.send(ui, Event::WorkspacePaste { text });
                    }
                }
            }
            Action::BeginHostTerminalRename(name) => {
                let actions = ui.action_queue();
                ui.workspace.host_terminals.begin_rename(&name, &actions);
            }
            Action::SubmitHostTerminalRename => {
                if let Some((id, label)) = ui.workspace.host_terminals.rename_value() {
                    let event = Event::WorkspaceRename {
                        terminal_id: id,
                        label,
                    };
                    ui.workspace.host_terminals.cancel_rename();
                    self.send(ui, event);
                }
            }
            Action::CancelHostTerminalRename => ui.workspace.host_terminals.cancel_rename(),
            Action::EditProvider(id) => {
                let provider =
                    id.as_ref().and_then(|id| {
                        self.view.settings.providers.iter().find(|provider| {
                            &provider.instance_id == id && provider.config.editable
                        })
                    });
                if provider.is_some() || (id.is_none() && self.view.settings.can_add_antigravity) {
                    let actions = ui.action_queue();
                    ui.workspace.providers.edit(provider, &actions);
                }
            }
            Action::NewClaudeAccount => {
                if self.view.settings.can_add_claude {
                    let actions = ui.action_queue();
                    ui.workspace.providers.new_claude(&actions);
                }
            }
            Action::ProviderMethodChanged => ui.workspace.providers.update_editor(),
            Action::CancelProviderEditor => ui.workspace.providers.clear_editor(),
            Action::SaveProvider => match ui.workspace.providers.edited() {
                Ok(Some(edit)) => {
                    if self.send(
                        ui,
                        Event::SaveProviderInstance {
                            edit: Box::new(edit),
                        },
                    ) {
                        ui.workspace.providers.clear_editor();
                        ui.notice("", false);
                    }
                }
                Ok(None) => {}
                Err(error) => ui.notice(error, false),
            },
            Action::OpenSignInTerminal(instance_id) => {
                self.select_pane(ui, Pane::HostTerminals);
                self.send(ui, Event::OpenProviderSignInTerminal { instance_id });
            }
            Action::CompleteProviderSignIn(instance_id) => {
                if let Some(callback_url) = ui.workspace.providers.redirect(&instance_id)
                    && self.send(
                        ui,
                        Event::CompleteProviderSignIn {
                            instance_id: instance_id.clone(),
                            callback_url,
                        },
                    )
                {
                    ui.workspace.providers.clear_redirect(&instance_id);
                }
            }
            _ => {}
        }
    }

    fn sync_side_draft(&mut self, ui: &Ui) {
        let Some(chat) = &self.view.side_chat else {
            self.side_sent = None;
            self.side_pending = None;
            return;
        };
        if self
            .side_pending
            .is_some_and(|revision| revision != chat.draft_revision)
            || self
                .view
                .toast
                .as_ref()
                .is_some_and(|toast| toast.kind == "error")
            || self.view.connection.state != "connected"
        {
            self.side_pending = None;
        }
        let text = ui.side_chat.draft();
        if text != chat.draft
            && self
                .side_sent
                .as_ref()
                .is_none_or(|(rev, last)| *rev != chat.draft_revision || last != &text)
            && self.send(ui, Event::SetSideChatDraft { text: text.clone() })
        {
            self.side_sent = Some((chat.draft_revision, text));
        }
    }

    fn sync_draft(&self, ui: &mut Ui) {
        if self.pending_send.is_none()
            && let Some(text) = ui.changed_draft()
            && self.send(ui, Event::SetDraft { text: text.clone() })
        {
            ui.sent_draft(text);
        }
    }

    fn finish_picture_picker(&mut self, ui: &Ui) {
        let Some((picker, target)) = self.image_picker.as_ref() else {
            return;
        };
        let path = match picker.selection() {
            Ok(path) => path,
            Err(sync_channel::TryRecvError::Disconnected) => None,
            Err(sync_channel::TryRecvError::Empty) => return,
        };
        let target = target.clone();
        self.image_picker = None;
        if let Some(path) = path {
            if self.picture_cancelled || target != DraftTarget::from_view(&self.view) {
                ui.notice(
                    "The conversation changed while the image picker was open.",
                    false,
                );
            } else if self.enqueue(
                ui,
                Command::PreparePicture {
                    path,
                    policy: self.view.composer.upload_policy.clone(),
                },
            ) {
                self.pending_picture = Some(target);
                ui.notice("Preparing image…", false);
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[allow(dead_code)]
    fn register_links(&mut self, ui: &Ui) {
        if self.link_registration.is_some() {
            return;
        }
        let bundle = NSBundle::mainBundle();
        if bundle.bundleIdentifier().is_none() {
            ui.notice(
                "Launch with just raven-dev to enable browser pairing links.",
                false,
            );
            return;
        }
        let (sender, receiver) = sync_channel::sync_channel(1);
        let complete = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: AppKit provides either null or the NSError valid during this call.
            let result = unsafe { error.as_ref() }.map_or(Ok(()), |error| {
                Err(error.localizedDescription().to_string())
            });
            let _ = sender.try_send(result);
        });
        NSWorkspace::sharedWorkspace()
            .setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
                &bundle.bundleURL(),
                &NSString::from_str("domovoi"),
                Some(&complete),
            );
        self.link_registration = Some(receiver);
    }

    #[cfg(not(target_os = "macos"))]
    #[allow(dead_code)]
    fn register_links(&mut self, _ui: &Ui) {}

    fn finish_link_registration(&mut self, ui: &Ui) {
        let Some(receiver) = &self.link_registration else {
            return;
        };
        let message = match receiver.try_recv() {
            Ok(Ok(())) => "Domovoi Raven now opens browser pairing links.".to_owned(),
            Ok(Err(error)) => error,
            Err(sync_channel::TryRecvError::Disconnected) => {
                "macOS did not finish selecting a handler for pairing links.".to_owned()
            }
            Err(sync_channel::TryRecvError::Empty) => return,
        };
        self.link_registration = None;
        ui.notice(&message, false);
    }
}

/// The turn that ends at the row `id`: what was asked, quoted, and what was
/// answered.
fn turn_markdown(items: &[std::sync::Arc<domovoi_core::view::ItemView>], id: &str) -> String {
    let Some(end) = items.iter().position(|item| item.id == id) else {
        return String::new();
    };
    let start = items[..end]
        .iter()
        .rposition(|item| item.turn_end.is_some())
        .map_or(0, |last| last + 1);
    items[start..=end]
        .iter()
        .filter(|item| !item.text.is_empty())
        .filter_map(|item| match item.kind.as_str() {
            "user" => Some(
                item.text
                    .lines()
                    .map(|line| format!("> {line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            "assistant" => Some(item.text.to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_turn_is_what_was_asked_and_answered() {
        use domovoi_core::view::{ItemView, TurnEndView};
        let item = |id: &str, kind: &str, text: &str, ends: bool| {
            std::sync::Arc::new(ItemView {
                id: id.into(),
                kind: kind.into(),
                text: text.into(),
                turn_end: ends.then(Box::<TurnEndView>::default),
                ..Default::default()
            })
        };
        let items = [
            item("u1", "user", "First", false),
            item("a1", "assistant", "Done.", true),
            item("u2", "user", "Two\nlines", false),
            item("c", "command", "cargo test", false),
            item("a2", "assistant", "Passed.", true),
        ];
        assert_eq!(super::turn_markdown(&items, "a2"), "> Two\n> lines\n\nPassed.");
        assert_eq!(super::turn_markdown(&items, "a1"), "> First\n\nDone.");
        assert_eq!(super::turn_markdown(&items, "gone"), "");
    }
}
