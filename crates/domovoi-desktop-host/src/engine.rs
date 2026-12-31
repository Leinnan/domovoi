//! The effects of `domovoi_core::DomovoiApp`, run on Tokio.
//!
//! Runs all seven `domovoi_core::Effect` capabilities (`Render`, `Http`,
//! `Socket`, `Tunnel`, `Store`, `Notify`, `Local`). Bursts of renders are
//! merged into one `ViewDelta`. Also fetches images for the UI.
//!
//! `Local` is the server on this machine (`domovoi_local`): the descriptor
//! file is read every few seconds and the core told when it changes, and a
//! request file is written beside it when the core signs in.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crux_core::{Core, Request};
use crux_http::HttpError;
use crux_http::protocol::{HttpHeader, HttpRequest, HttpResponse, HttpResult};
use domovoi_core::copy::{CopyOperation, CopyOutput};
use domovoi_core::delta::{FfiApp, ViewDelta};
use domovoi_core::local::{LocalOperation, LocalOutput};
use domovoi_core::notify::{NotifyOperation, NotifyOutput};
use domovoi_core::socket::{SocketEvent, SocketOperation};
use domovoi_core::store::{StoreOperation, StoreOutput};
use domovoi_core::tunnel::{TunnelOperation, TunnelOutput};
use domovoi_core::{Effect, Event};
use domovoi_remote::{Bridge, ClientEndpoint, Network, RelayUrl};
use futures::{SinkExt, StreamExt};
use tokio::sync::{Mutex, Notify, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Message as WsMessage};

use crate::Identity;
use crate::store::SecureStore;

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const WS_PING_INTERVAL: Duration = Duration::from_secs(20);
const WS_PONG_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const WS_MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const TUNNEL_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
/// How often the descriptor of the server on this machine is read again (safety fallback).
const LOCAL_POLL_INTERVAL: Duration = Duration::from_secs(5);
/// The UI is slower than the core: this many events waiting is a stuck UI, and
/// later deltas are queued behind them, not dropped.
const EVENT_QUEUE: usize = 128;
/// Commands from the UI (each user action is one).
const COMMAND_QUEUE: usize = 512;

/// How a client runs the host.
#[derive(Clone, Debug)]
pub struct HostConfig {
    pub identity: Identity,
    /// How long after a render request the view is read: renders requested
    /// in between become one delta.
    pub render_coalesce: Duration,
    /// Posts the core's notifications to the OS (off in tests).
    pub notifications: bool,
    /// The macOS bundle identifier notifications are posted as. `None`
    /// falls back to Terminal without an AppleScript lookup.
    pub notification_app_id: Option<String>,
    /// The descriptor file of the server on this machine
    /// (`domovoi_local::locate`); `None` and the app looks for none.
    pub local_server: Option<std::path::PathBuf>,
}

impl HostConfig {
    /// Looks for the server on this machine, unless `DOMOVOI_SERVER` names
    /// the server to use (a run pointed at one server on purpose).
    pub fn new(identity: Identity) -> Self {
        let named = std::env::var_os("DOMOVOI_SERVER").is_some_and(|server| !server.is_empty());
        let local_server = if named { None } else { domovoi_local::locate() };
        Self {
            identity,
            render_coalesce: Duration::from_millis(16),
            notifications: true,
            notification_app_id: None,
            local_server,
        }
    }

    /// Quick renders, no OS notifications, and no server beside the app
    /// (the developer's own would be found).
    pub fn for_tests(identity: Identity) -> Self {
        Self {
            identity,
            render_coalesce: Duration::from_millis(5),
            notifications: false,
            notification_app_id: None,
            local_server: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TerminalProbe {
    Current(Vec<domovoi_core::view::TerminalDetailView>),
    Unavailable,
    Unauthorized,
}

/// What the host tells the UI, in order.
#[derive(Clone)]
pub enum HostEvent {
    TerminalDetails {
        environment_id: String,
        outcome: TerminalProbe,
    },
    /// A change to the view. The first is the whole view.
    Delta(Box<ViewDelta>),
    /// The bytes of an image the UI asked for with [`HostHandle::fetch_image`].
    ImageLoaded { url: String, bytes: Vec<u8> },
    /// The image couldn't be fetched; asking for it again tries again.
    ImageFailed { url: String },
    /// A click on a notification (freedesktop and Windows report them).
    OpenThreadFromNotification {
        environment_id: String,
        thread_id: String,
    },
    /// Allow or Decline on an approval's notification.
    RespondFromNotification {
        environment_id: String,
        thread_id: String,
        request_id: String,
        decision: String,
    },
}

impl std::fmt::Debug for HostEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostEvent::Delta(_) => f.write_str("Delta(..)"),
            HostEvent::TerminalDetails { environment_id, .. } => {
                write!(f, "TerminalDetails({environment_id})")
            }
            HostEvent::ImageLoaded { url, .. } => write!(f, "ImageLoaded({url})"),
            HostEvent::ImageFailed { url } => write!(f, "ImageFailed({url})"),
            HostEvent::OpenThreadFromNotification { thread_id, .. } => {
                write!(f, "OpenThreadFromNotification({thread_id})")
            }
            HostEvent::RespondFromNotification {
                request_id,
                decision,
                ..
            } => write!(f, "RespondFromNotification({request_id}, {decision})"),
        }
    }
}

/// The UI's side of a running host. Cheap to clone; the host stops once every
/// handle is gone (or after [`HostHandle::shutdown`]).
#[derive(Clone)]
pub struct HostHandle {
    tx: mpsc::Sender<HostCmd>,
}

impl HostHandle {
    pub fn send(&self, event: Event) {
        let _ = self.tx.try_send(HostCmd::Event(Box::new(event)));
    }

    /// Waits for room in the host queue. A shell with an ordered dispatcher
    /// can use this to deliver dependent actions such as SetDraft and Send.
    pub async fn send_async(&self, event: Event) -> bool {
        self.tx.send(HostCmd::Event(Box::new(event))).await.is_ok()
    }

    pub fn probe_terminals(&self, environment_id: String) -> bool {
        self.tx
            .try_send(HostCmd::ProbeTerminals { environment_id })
            .is_ok()
    }

    pub fn fetch_image(&self, url: String) {
        let _ = self.tx.try_send(HostCmd::FetchImage {
            url,
            cache_key: None,
        });
    }

    /// Fetches an image whose bytes stay the same under `cache_key`
    /// (`ImageView::cache_key`, with `-thumb` for its thumbnail): kept on disk
    /// under it, so it is shown again without the network, whatever its URL.
    pub fn fetch_cached_image(&self, url: String, cache_key: String) {
        let cache_key = (!cache_key.is_empty()).then_some(cache_key);
        let _ = self.tx.try_send(HostCmd::FetchImage { url, cache_key });
    }

    pub fn set_focus_context(&self, focused: bool, thread_id: Option<String>) {
        let _ = self
            .tx
            .try_send(HostCmd::FocusContext { focused, thread_id });
    }

    pub fn shutdown(&self) {
        let _ = self.tx.try_send(HostCmd::Shutdown);
    }
}

enum HostCmd {
    ProbeTerminals {
        environment_id: String,
    },
    Event(Box<Event>),
    FetchImage {
        url: String,
        cache_key: Option<String>,
    },
    FocusContext {
        focused: bool,
        thread_id: Option<String>,
    },
    Shutdown,
}

/// How the RPC socket of a server reached over iroh was opened.
enum Direct {
    /// As an iroh stream of its own: no HTTP, no WebSocket and no loopback port.
    Opened(
        domovoi_remote::frames::FrameReader,
        domovoi_remote::frames::FrameWriter,
    ),
    /// The server serves such streams and refused this one.
    Refused(String),
    /// Not a server reached over iroh, or one that does not serve such
    /// streams: the socket is a WebSocket.
    Unavailable,
}

/// What the socket URL `url` says, if it is the RPC socket of the loopback
/// port `port`: the hello that opens the same socket as an iroh stream.
fn hello_of(url: &str, port: u16) -> Option<domovoi_rpc::message::Hello> {
    let query = url.strip_prefix(&format!("ws://127.0.0.1:{port}/ws?"))?;
    let named = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    Some(domovoi_rpc::message::Hello {
        protocol: named("protocol")?.parse().ok()?,
        ticket: named("wsTicket")?.to_owned(),
        bearer: None,
        pack: named("pack").is_some(),
        capabilities: vec![domovoi_rpc::message::CAP_WINDOWED_ACK.to_owned()],
    })
}

struct ActiveSocket {
    outbound: mpsc::Sender<String>,
    probe: Arc<Notify>,
    task: JoinHandle<()>,
}

struct ActiveTunnel {
    bridge: Arc<Bridge>,
    poll_task: JoinHandle<()>,
}

struct FocusContext {
    focused: bool,
    thread_id: Option<String>,
}

/// Sets the macOS application notifications belong to once, before the first
/// one is posted. Without it mac-notification-sys asks AppleScript for an app
/// named "use_default", and macOS shows an application-picker dialog.
#[cfg(target_os = "macos")]
fn ensure_mac_notification_app(bundle_id: Option<&str>) {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let app_id = bundle_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .unwrap_or("com.apple.Terminal");
        if let Err(error) = notify_rust::set_application(app_id) {
            tracing::warn!(%error, %app_id, "could not set the macOS notification app");
        }
    });
}

struct Engine {
    core: Core<FfiApp>,
    store: Arc<SecureStore>,
    config: HostConfig,
    http: reqwest::Client,
    ui_tx: mpsc::Sender<HostEvent>,
    render_dirty: AtomicBool,
    render_notify: Notify,
    socket: Mutex<Option<ActiveSocket>>,
    socket_gen: AtomicU64,
    tunnel: Mutex<Option<ActiveTunnel>>,
    client_endpoint: tokio::sync::OnceCell<ClientEndpoint>,
    /// Last bound loopback port per remote ticket key, reused across tunnel restarts
    /// so open WebViews and image URLs stay valid.
    preferred_ports: Mutex<std::collections::HashMap<String, u16>>,
    /// Reusable redirect-free client for terminal probes.
    probe_http: reqwest::Client,
    /// Cached tunnel bridges for terminal probes on non-active remote servers.
    probe_bridges:
        Mutex<std::collections::HashMap<String, (String, Arc<Bridge>, tokio::time::Instant)>>,
    tunnel_gen: AtomicU64,
    /// Numbers the watch of this machine's server: a new one ends the last.
    local_gen: AtomicU64,
    focus: Mutex<FocusContext>,
    /// Images being fetched now. Only in-flight ones: the UI keeps what has
    /// loaded (and what failed), so a URL it drops can be fetched again.
    fetching_images: Arc<Mutex<HashSet<String>>>,
    clipboard: Arc<std::sync::Mutex<Option<arboard::Clipboard>>>,
    trace_ws: Option<String>,
}

impl Engine {
    fn new(
        store: Arc<SecureStore>,
        config: HostConfig,
        ui_tx: mpsc::Sender<HostEvent>,
    ) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .build()
            .expect("build reqwest client");
        let probe_http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("build probe reqwest client");
        Arc::new(Self {
            core: Core::new(),
            store,
            config,
            http,
            ui_tx,
            render_dirty: AtomicBool::new(false),
            render_notify: Notify::new(),
            socket: Mutex::new(None),
            socket_gen: AtomicU64::new(0),
            tunnel: Mutex::new(None),
            client_endpoint: tokio::sync::OnceCell::new(),
            preferred_ports: Mutex::new(std::collections::HashMap::new()),
            probe_http,
            probe_bridges: Mutex::new(std::collections::HashMap::new()),
            tunnel_gen: AtomicU64::new(0),
            local_gen: AtomicU64::new(0),
            focus: Mutex::new(FocusContext {
                focused: true,
                thread_id: None,
            }),
            fetching_images: Arc::new(Mutex::new(HashSet::new())),
            clipboard: Arc::default(),
            trace_ws: std::env::var("DOMOVOI_TRACE_WS")
                .ok()
                .filter(|s| !s.is_empty()),
        })
    }

    fn process_event(self: &Arc<Self>, event: Event) {
        let effects = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.core.process_event(event)
        })) {
            Ok(effects) => effects,
            Err(_) => {
                tracing::error!("domovoi-core panicked while processing event");
                return;
            }
        };
        self.dispatch(effects);
    }

    fn resolve<Op: crux_core::capability::Operation>(
        self: &Arc<Self>,
        request: &mut Request<Op>,
        output: Op::Output,
    ) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.core.resolve(request, output)
        })) {
            Ok(Ok(effects)) => self.dispatch(effects),
            Ok(Err(err)) => tracing::debug!(?err, "stale effect resolution"),
            Err(_) => tracing::error!("domovoi-core panicked while resolving effect"),
        }
    }

    fn mark_render(&self) {
        if !self.render_dirty.swap(true, Ordering::AcqRel) {
            self.render_notify.notify_one();
        }
    }

    fn dispatch(self: &Arc<Self>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Render(_) => self.mark_render(),
                Effect::Store(mut req) => {
                    let op = req.operation.clone();
                    let is_cache = match &op {
                        StoreOperation::Load { key }
                        | StoreOperation::Save { key, .. }
                        | StoreOperation::Delete { key } => key.starts_with("cache:"),
                    };
                    if is_cache {
                        let engine = Arc::clone(self);
                        tokio::spawn(async move {
                            let store = Arc::clone(&engine.store);
                            let value =
                                tokio::task::spawn_blocking(move || run_store_op(&store, &op))
                                    .await
                                    .unwrap_or(None);
                            engine.resolve(&mut req, StoreOutput::Value { value });
                        });
                    } else {
                        let value = run_store_op(&self.store, &op);
                        self.resolve(&mut req, StoreOutput::Value { value });
                    }
                }
                Effect::Http(mut req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        let result = perform_http(&engine.http, &req.operation).await;
                        engine.resolve(&mut req, result);
                    });
                }
                Effect::Socket(req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        engine.handle_socket(req).await;
                    });
                }
                Effect::Tunnel(req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        engine.handle_tunnel(req).await;
                    });
                }
                Effect::Notify(mut req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        engine.handle_notify(&req.operation).await;
                        engine.resolve(&mut req, NotifyOutput::Posted);
                    });
                }
                Effect::Copy(mut req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        engine.handle_copy(&req.operation).await;
                        engine.resolve(&mut req, CopyOutput::Copied);
                    });
                }
                Effect::Local(req) => {
                    let engine = Arc::clone(self);
                    tokio::spawn(async move {
                        engine.handle_local(req).await;
                    });
                }
            }
        }
    }

    /// The server on this machine: its descriptor, told at once and then at
    /// each change, and the request file a sign-in is proven with.
    async fn handle_local(self: &Arc<Self>, mut req: Request<LocalOperation>) {
        let Some(path) = self.config.local_server.clone() else {
            match req.operation {
                LocalOperation::Watch => {
                    self.resolve(&mut req, LocalOutput::Descriptor { text: None })
                }
                LocalOperation::Request => self.resolve(&mut req, LocalOutput::Unavailable),
            }
            return;
        };
        match req.operation {
            LocalOperation::Watch => {
                // The core watches again after it starts over: the last watch ends.
                let gen_id = self.local_gen.fetch_add(1, Ordering::AcqRel) + 1;
                let mut told: Option<Option<String>> = None;
                let mut interval = tokio::time::interval(LOCAL_POLL_INTERVAL);
                loop {
                    interval.tick().await;
                    if self.local_gen.load(Ordering::Acquire) != gen_id {
                        break;
                    }
                    let text = domovoi_local::read_descriptor(&path);
                    if told.as_ref() != Some(&text) {
                        told = Some(text.clone());
                        self.resolve(&mut req, LocalOutput::Descriptor { text });
                    }
                }
            }
            LocalOperation::Request => {
                let made = domovoi_local::requests_beside(&path).and_then(|dir| match domovoi_local::create_request(&dir) {
                    Ok(request) => Some(request),
                    Err(err) => {
                        tracing::warn!(%err, "no sign-in request for the server on this machine");
                        None
                    }
                });
                let out = match made {
                    Some(request) => LocalOutput::Request {
                        id: request.id,
                        secret: request.secret,
                    },
                    None => LocalOutput::Unavailable,
                };
                self.resolve(&mut req, out);
            }
        }
    }

    async fn handle_socket(self: &Arc<Self>, mut req: Request<SocketOperation>) {
        match req.operation.clone() {
            SocketOperation::Open { url } => {
                let gen_id = self.socket_gen.fetch_add(1, Ordering::AcqRel) + 1;
                self.close_socket().await;
                let (outbound_tx, mut outbound_rx) = mpsc::channel::<String>(256);
                let probe = Arc::new(Notify::new());
                let task_probe = Arc::clone(&probe);
                let engine = Arc::clone(self);
                let trace = self.trace_ws.clone();
                let task = tokio::spawn(async move {
                    match engine.direct_socket(&url).await {
                        Direct::Opened(reader, writer) => {
                            return engine
                                .run_direct_socket(
                                    req,
                                    gen_id,
                                    reader,
                                    writer,
                                    outbound_rx,
                                    task_probe,
                                    trace,
                                )
                                .await;
                        }
                        Direct::Refused(reason) => {
                            if engine.socket_gen.load(Ordering::Acquire) == gen_id {
                                engine.resolve(
                                    &mut req,
                                    SocketEvent::Closed {
                                        reason: format!("Connection failed: {reason}"),
                                    },
                                );
                            }
                            return;
                        }
                        Direct::Unavailable => {}
                    }
                    let mut cfg = WebSocketConfig::default();
                    cfg.max_message_size = Some(WS_MAX_MESSAGE_BYTES);
                    cfg.max_frame_size = Some(WS_MAX_MESSAGE_BYTES);
                    let connect = tokio::time::timeout(
                        WS_CONNECT_TIMEOUT,
                        tokio_tungstenite::connect_async_with_config(&url, Some(cfg), false),
                    )
                    .await;
                    let ws_stream = match connect {
                        Ok(Ok((stream, _))) => stream,
                        Ok(Err(err)) => {
                            if engine.socket_gen.load(Ordering::Acquire) == gen_id {
                                engine.resolve(
                                    &mut req,
                                    SocketEvent::Closed {
                                        reason: format!("Connection failed: {err}"),
                                    },
                                );
                            }
                            return;
                        }
                        Err(_) => {
                            if engine.socket_gen.load(Ordering::Acquire) == gen_id {
                                engine.resolve(
                                    &mut req,
                                    SocketEvent::Closed {
                                        reason: "The server did not answer.".into(),
                                    },
                                );
                            }
                            return;
                        }
                    };
                    if engine.socket_gen.load(Ordering::Acquire) != gen_id {
                        return;
                    }
                    engine.resolve(&mut req, SocketEvent::Opened);
                    let (mut writer, mut reader) = ws_stream.split();
                    let mut ping_interval = tokio::time::interval(WS_PING_INTERVAL);
                    ping_interval.tick().await;
                    let mut pong_deadline: Option<tokio::time::Instant> = None;

                    let close_reason = loop {
                        let deadline_sleep = async {
                            match pong_deadline {
                                Some(at) => tokio::time::sleep_until(at).await,
                                None => std::future::pending().await,
                            }
                        };
                        tokio::select! {
                            biased;
                            maybe_out = outbound_rx.recv() => {
                                match maybe_out {
                                    Some(text) => {
                                        // An answer to a secret request carries the value: never traced.
                                        if let Some(filter) = trace.as_deref()
                                            && text.contains(filter) && !text.contains("\"secrets.answerRequest\"") {
                                                tracing::info!(frame = %text.chars().take(300).collect::<String>(), "ws >>");
                                            }
                                        if let Err(err) = writer.send(WsMessage::Text(text.into())).await {
                                            break format!("Send failed: {err}");
                                        }
                                    }
                                    None => {
                                        let _ = writer.send(WsMessage::Close(None)).await;
                                        break "Closed".into();
                                    }
                                }
                            }
                            () = deadline_sleep => {
                                break "The connection stopped answering.".into();
                            }
                            () = task_probe.notified() => {
                                if pong_deadline.is_none() {
                                    pong_deadline = Some(tokio::time::Instant::now() + PROBE_TIMEOUT);
                                }
                                if let Err(err) = writer.send(WsMessage::Ping(Bytes::new())).await {
                                    break format!("The connection dropped: {err}");
                                }
                            }
                            _ = ping_interval.tick() => {
                                if pong_deadline.is_none() {
                                    pong_deadline = Some(tokio::time::Instant::now() + WS_PONG_TIMEOUT);
                                }
                                if let Err(err) = writer.send(WsMessage::Ping(Bytes::new())).await {
                                    break format!("The connection dropped: {err}");
                                }
                            }
                            maybe_in = reader.next() => {
                                match maybe_in {
                                    Some(Ok(WsMessage::Text(text))) => {
                                        pong_deadline = None;
                                        let text_str = text.to_string();
                                        if let Some(filter) = trace.as_deref()
                                            && text_str.contains(filter) {
                                                tracing::info!(frame = %text_str.chars().take(600).collect::<String>(), "ws <<");
                                            }
                                        engine.resolve(&mut req, SocketEvent::Message { text: text_str });
                                    }
                                    Some(Ok(WsMessage::Binary(bin))) => {
                                        pong_deadline = None;
                                        let text_str = String::from_utf8_lossy(&bin).into_owned();
                                        engine.resolve(&mut req, SocketEvent::Message { text: text_str });
                                    }
                                    Some(Ok(WsMessage::Ping(payload))) => {
                                        pong_deadline = None;
                                        let _ = writer.send(WsMessage::Pong(payload)).await;
                                    }
                                    Some(Ok(WsMessage::Pong(_))) => {
                                        pong_deadline = None;
                                    }
                                    Some(Ok(WsMessage::Close(frame))) => {
                                        let reason = frame
                                            .map(|f| f.reason.to_string())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| "Connection closed".into());
                                        break reason;
                                    }
                                    Some(Ok(WsMessage::Frame(_))) => {}
                                    Some(Err(err)) => {
                                        break format!("Connection error: {err}");
                                    }
                                    None => {
                                        break "Connection closed".into();
                                    }
                                }
                            }
                        }
                    };
                    if engine.socket_gen.load(Ordering::Acquire) == gen_id {
                        engine.resolve(
                            &mut req,
                            SocketEvent::Closed {
                                reason: close_reason,
                            },
                        );
                    }
                });
                *self.socket.lock().await = Some(ActiveSocket {
                    outbound: outbound_tx,
                    probe,
                    task,
                });
            }
            SocketOperation::Send { text } => {
                let outbound = self
                    .socket
                    .lock()
                    .await
                    .as_ref()
                    .map(|s| s.outbound.clone());
                if let Some(tx) = outbound {
                    let _ = tx.send(text).await;
                }
            }
            SocketOperation::Close => {
                self.socket_gen.fetch_add(1, Ordering::AcqRel);
                self.close_socket().await;
            }
        }
    }

    /// The RPC socket of `url` as an iroh stream, when `url` is the port of
    /// the tunnel to a server reached over iroh and that server serves it so.
    async fn direct_socket(&self, url: &str) -> Direct {
        use domovoi_rpc::message::Greeting;
        let Some(bridge) = self
            .tunnel
            .lock()
            .await
            .as_ref()
            .map(|t| Arc::clone(&t.bridge))
        else {
            return Direct::Unavailable;
        };
        let Some(hello) = hello_of(url, bridge.port()) else {
            return Direct::Unavailable;
        };
        // An older server refuses the connection: its ticket is still unused
        // for the WebSocket.
        let Ok((mut reader, mut writer)) = bridge.rpc().await else {
            return Direct::Unavailable;
        };
        let greeted = async {
            writer.send(&serde_json::to_vec(&hello).ok()?).await.ok()?;
            serde_json::from_slice::<Greeting>(&reader.next().await.ok()??).ok()
        };
        match tokio::time::timeout(WS_CONNECT_TIMEOUT, greeted).await {
            Ok(Some(Greeting::Welcome)) => Direct::Opened(reader, writer),
            Ok(Some(Greeting::Refused { reason })) => Direct::Refused(reason),
            Ok(None) => Direct::Refused("the server ended the connection".into()),
            Err(_) => Direct::Refused("the server did not answer".into()),
        }
    }

    /// Serves a socket opened by [`Engine::direct_socket`] until either side
    /// closes it. A frame is the message's text, or packed bytes that are
    /// unpacked here: the core is given text either way. QUIC keeps the path
    /// alive and ends the stream when the server is gone, so nothing is
    /// pinged.
    async fn run_direct_socket(
        self: Arc<Self>,
        mut req: Request<SocketOperation>,
        gen_id: u64,
        mut reader: domovoi_remote::frames::FrameReader,
        writer: domovoi_remote::frames::FrameWriter,
        mut outbound_rx: mpsc::Receiver<String>,
        probe: Arc<Notify>,
        trace: Option<String>,
    ) {
        if self.socket_gen.load(Ordering::Acquire) != gen_id {
            return;
        }
        self.resolve(&mut req, SocketEvent::Opened);
        let mut writer = Some(writer);
        let mut pong_deadline: Option<tokio::time::Instant> = None;
        let close_reason: String = loop {
            let deadline_sleep = async {
                match pong_deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                maybe_out = outbound_rx.recv() => match (maybe_out, writer.as_mut()) {
                    (Some(text), Some(writer)) => {
                        // An answer to a secret request carries the value: never traced.
                        if let Some(filter) = trace.as_deref()
                            && text.contains(filter) && !text.contains("\"secrets.answerRequest\"") {
                                tracing::info!(frame = %text.chars().take(300).collect::<String>(), "rpc >>");
                            }
                        if let Err(err) = writer.send(text.as_bytes()).await {
                            break format!("Send failed: {err}");
                        }
                    }
                    _ => {
                        if let Some(writer) = writer.take() {
                            writer.finish().await;
                        }
                        break "Closed".into();
                    }
                },
                () = deadline_sleep => {
                    break "The connection stopped answering.".into();
                }
                () = probe.notified() => {
                    if let Some(writer) = writer.as_mut() {
                        if pong_deadline.is_none() {
                            pong_deadline = Some(tokio::time::Instant::now() + PROBE_TIMEOUT);
                        }
                        if let Err(err) = writer.send(br#"{"_tag":"Ping"}"#).await {
                            break format!("The connection dropped: {err}");
                        }
                    }
                }
                frame = reader.next() => match frame {
                    Ok(Some(frame)) => {
                        pong_deadline = None;
                        // Unpacking megabytes takes milliseconds: not on a thread that serves the app.
                        let unpacked = if frame.len() < domovoi_rpc::packed::PACK_APART_FROM {
                            domovoi_rpc::packed::unpack_bytes(frame)
                        } else {
                            match tokio::task::spawn_blocking(move || domovoi_rpc::packed::unpack_bytes(frame)).await {
                                Ok(unpacked) => unpacked,
                                Err(_) => break "Connection error: a frame could not be read".into(),
                            }
                        };
                        let Ok(text) = unpacked else { break "Connection error: a frame could not be read".into() };
                        if let Some(filter) = trace.as_deref()
                            && text.contains(filter) {
                                tracing::info!(frame = %text.chars().take(600).collect::<String>(), "rpc <<");
                            }
                        self.resolve(&mut req, SocketEvent::Message { text });
                    }
                    Ok(None) => break "Connection closed".into(),
                    Err(err) => break format!("Connection error: {err}"),
                },
            }
        };
        if self.socket_gen.load(Ordering::Acquire) == gen_id {
            self.resolve(
                &mut req,
                SocketEvent::Closed {
                    reason: close_reason,
                },
            );
        }
    }

    async fn close_socket(&self) {
        let prev = self.socket.lock().await.take();
        if let Some(sock) = prev {
            drop(sock.outbound);
            sock.task.abort();
        }
    }

    async fn handle_tunnel(self: &Arc<Self>, mut req: Request<TunnelOperation>) {
        match req.operation.clone() {
            TunnelOperation::Start { ticket } => {
                let gen_id = self.tunnel_gen.fetch_add(1, Ordering::AcqRel) + 1;
                self.stop_tunnel().await;
                let parsed_ticket = match domovoi_remote::parse_ticket(&ticket) {
                    Ok(t) => t,
                    Err(err) => {
                        self.resolve(
                            &mut req,
                            TunnelOutput::Failed {
                                reason: err.to_string(),
                            },
                        );
                        return;
                    }
                };
                let endpoint = match self.client_endpoint().await {
                    Ok(endpoint) => endpoint,
                    Err(reason) => {
                        self.resolve(&mut req, TunnelOutput::Failed { reason });
                        return;
                    }
                };
                let endpoint_key = parsed_ticket.endpoint_addr().id.to_string();
                let preferred_port = self
                    .preferred_ports
                    .lock()
                    .await
                    .get(&endpoint_key)
                    .copied()
                    .unwrap_or(0);
                let bridge =
                    match Bridge::start_on_prefer_port(endpoint, parsed_ticket, preferred_port)
                        .await
                    {
                        Ok(b) => Arc::new(b),
                        Err(err) => {
                            if self.tunnel_gen.load(Ordering::Acquire) == gen_id {
                                self.resolve(
                                    &mut req,
                                    TunnelOutput::Failed {
                                        reason: err.to_string(),
                                    },
                                );
                            }
                            return;
                        }
                    };
                if self.tunnel_gen.load(Ordering::Acquire) != gen_id {
                    if let Ok(b) = Arc::try_unwrap(bridge) {
                        b.stop().await;
                    }
                    return;
                }
                let port = bridge.port();
                self.preferred_ports.lock().await.insert(endpoint_key, port);
                self.resolve(&mut req, TunnelOutput::Started { port });
                let mut status_rx = bridge.subscribe_status();
                let engine = Arc::clone(self);
                let poll_task = tokio::spawn(async move {
                    loop {
                        let st = status_rx.borrow().clone();
                        let path = st
                            .path
                            .map(|p| match p {
                                domovoi_remote::PathKind::Direct => "direct".to_owned(),
                                domovoi_remote::PathKind::Relay => "relay".to_owned(),
                            })
                            .unwrap_or_default();
                        let rtt_ms = st.rtt_ms.unwrap_or(0).min(60_000) as u32;
                        engine.resolve(
                            &mut req,
                            TunnelOutput::Status {
                                connected: st.connected,
                                path,
                                rtt_ms,
                                error: st.error.unwrap_or_default(),
                                listening: st.listening,
                            },
                        );
                        if !st.listening {
                            break;
                        }
                        // Wake immediately on status changes, or refresh RTT every few seconds.
                        let _ =
                            tokio::time::timeout(TUNNEL_WAIT_TIMEOUT, status_rx.changed()).await;
                        if engine.tunnel_gen.load(Ordering::Acquire) != gen_id {
                            break;
                        }
                    }
                });
                *self.tunnel.lock().await = Some(ActiveTunnel { bridge, poll_task });
            }
            TunnelOperation::NetworkChanged => {
                let bridge = self
                    .tunnel
                    .lock()
                    .await
                    .as_ref()
                    .map(|t| Arc::clone(&t.bridge));
                if let Some(b) = bridge {
                    b.network_change().await;
                }
                if let Some(sock) = self.socket.lock().await.as_ref() {
                    sock.probe.notify_one();
                }
            }
            TunnelOperation::Stop => {
                self.tunnel_gen.fetch_add(1, Ordering::AcqRel);
                self.stop_tunnel().await;
            }
        }
    }

    async fn stop_tunnel(&self) {
        let prev = self.tunnel.lock().await.take();
        if let Some(active) = prev {
            active.poll_task.abort();
            let _ = active.poll_task.await;
            if let Ok(bridge) = Arc::try_unwrap(active.bridge) {
                bridge.stop().await;
            }
        }
    }

    /// The clipboard handle owns the selection on Linux and stays open with the host.
    async fn handle_copy(&self, copy: &CopyOperation) {
        let text = copy.text.clone();
        let clipboard = Arc::clone(&self.clipboard);
        drop(
            tokio::task::spawn_blocking(move || {
                let Ok(mut clipboard) = clipboard.lock() else {
                    tracing::warn!("could not lock the clipboard");
                    return;
                };
                if clipboard.is_none() {
                    match arboard::Clipboard::new() {
                        Ok(board) => *clipboard = Some(board),
                        Err(error) => {
                            tracing::warn!(%error, "could not open the clipboard");
                            return;
                        }
                    }
                }
                if let Some(board) = clipboard.as_mut()
                    && let Err(error) = board.set_text(text)
                {
                    tracing::warn!(%error, "could not copy to the clipboard");
                }
            })
            .await,
        );
    }

    async fn handle_notify(&self, note: &NotifyOperation) {
        if !self.config.notifications {
            return;
        }
        let suppress = {
            let ctx = self.focus.lock().await;
            ctx.focused && ctx.thread_id.as_deref() == Some(note.thread_id.as_str())
        };
        if suppress {
            return;
        }
        let title = note.title.clone();
        let body = note.body.clone();
        // freedesktop and Windows notifications report clicks and buttons;
        // wait for one off-thread (detached: the handle blocks until the
        // notification closes). An approval's buttons answer it from there.
        #[cfg(any(target_os = "windows", all(unix, not(target_os = "macos"))))]
        {
            use notify_rust::NotificationResponse;
            let ui_tx = self.ui_tx.clone();
            let (environment_id, thread_id, request_id) = (
                note.environment_id.clone(),
                note.thread_id.clone(),
                note.request_id.clone(),
            );
            let level = note.level.clone();
            #[cfg(target_os = "windows")]
            let app_id = crate::windows::toast_app_id();
            drop(tokio::task::spawn_blocking(move || {
                let mut notification = notify_rust::Notification::new();
                notification.appname("Domovoi").summary(&title).body(&body);
                // Linux has levels of its own; on Windows a quiet toast makes no sound.
                #[cfg(not(target_os = "windows"))]
                notification.urgency(match level.as_str() {
                    "time-sensitive" => notify_rust::Urgency::Critical,
                    "passive" => notify_rust::Urgency::Low,
                    _ => notify_rust::Urgency::Normal,
                });
                #[cfg(target_os = "windows")]
                if level != "passive" {
                    notification.sound_name("Default");
                }
                // Without an app id of its own a toast is shown as PowerShell's.
                #[cfg(target_os = "windows")]
                if let Some(app_id) = app_id {
                    notification.app_id(app_id);
                }
                // Windows reports a click on the body by itself; a "default" action there would be a button.
                #[cfg(not(target_os = "windows"))]
                notification.action("default", "Open");
                if request_id.is_some() {
                    notification
                        .action("accept", "Allow")
                        .action("decline", "Decline");
                }
                let Ok(handle) = notification.show() else {
                    return;
                };
                let _ = handle.wait_for_response(move |response: &NotificationResponse| {
                    let msg = match response {
                        NotificationResponse::Default => {
                            Some(HostEvent::OpenThreadFromNotification {
                                environment_id,
                                thread_id,
                            })
                        }
                        NotificationResponse::Action(action) if action == "default" => {
                            Some(HostEvent::OpenThreadFromNotification {
                                environment_id,
                                thread_id,
                            })
                        }
                        NotificationResponse::Action(action)
                            if action == "accept" || action == "decline" =>
                        {
                            request_id.map(|request_id| HostEvent::RespondFromNotification {
                                environment_id,
                                thread_id,
                                request_id,
                                decision: action.clone(),
                            })
                        }
                        _ => None,
                    };
                    if let Some(msg) = msg {
                        let _ = ui_tx.blocking_send(msg);
                    }
                });
            }));
        }
        // macOS: `NSUserNotification` waits on the main run loop, which the app owns.
        #[cfg(target_os = "macos")]
        {
            let app_id = self.config.notification_app_id.clone();
            let _ = tokio::task::spawn_blocking(move || {
                ensure_mac_notification_app(app_id.as_deref());
                let _ = notify_rust::Notification::new()
                    .appname("Domovoi")
                    .summary(&title)
                    .body(&body)
                    .show();
            })
            .await;
        }
    }

    async fn client_endpoint(&self) -> Result<&ClientEndpoint, String> {
        self.client_endpoint
            .get_or_try_init(|| async {
                let key = self.store.device_key()?;
                ClientEndpoint::bind(
                    key,
                    Network::Internet {
                        relays: parse_relays_env(),
                    },
                )
                .await
                .map_err(|error| error.to_string())
            })
            .await
    }

    fn probe_terminals(self: &Arc<Self>, environment_id: String) {
        let engine = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = tokio::time::timeout(
                Duration::from_secs(8),
                engine.fetch_terminals(&environment_id),
            )
            .await
            .unwrap_or(TerminalProbe::Unavailable);
            let _ = engine
                .ui_tx
                .send(HostEvent::TerminalDetails {
                    environment_id,
                    outcome,
                })
                .await;
        });
    }

    async fn fetch_terminals(&self, environment_id: &str) -> TerminalProbe {
        let Some(token) = self
            .store
            .load(&domovoi_core::store::token_key(environment_id))
        else {
            return TerminalProbe::Unauthorized;
        };
        let Some(environments) = self
            .store
            .load(domovoi_core::store::KEY_ENVIRONMENTS)
            .and_then(|json| {
                serde_json::from_str::<Vec<domovoi_core::model::Environment>>(&json).ok()
            })
        else {
            return TerminalProbe::Unavailable;
        };
        let Some(environment) = environments.iter().find(|saved| saved.id == environment_id) else {
            return TerminalProbe::Unauthorized;
        };
        let url = if let Some(ticket) =
            Some(environment.ticket.as_str()).filter(|ticket| !ticket.is_empty())
        {
            let Ok(parsed) = domovoi_remote::parse_ticket(ticket) else {
                return TerminalProbe::Unavailable;
            };
            let reused = {
                let mut map = self.probe_bridges.lock().await;
                let now = tokio::time::Instant::now();
                map.retain(|_, (_, b, last)| {
                    b.status().listening && now.duration_since(*last) < Duration::from_secs(300)
                });
                map.get_mut(environment_id)
                    .and_then(|(saved_ticket, b, last)| {
                        (*saved_ticket == ticket && b.status().listening).then(|| {
                            *last = now;
                            Arc::clone(b)
                        })
                    })
            };
            let remote = match reused {
                Some(bridge) => bridge,
                None => {
                    let Ok(endpoint) = self.client_endpoint().await else {
                        return TerminalProbe::Unavailable;
                    };
                    let Ok(bridge) = Bridge::start_on(endpoint, parsed, 0).await else {
                        return TerminalProbe::Unavailable;
                    };
                    let bridge = Arc::new(bridge);
                    self.probe_bridges.lock().await.insert(
                        environment_id.to_owned(),
                        (
                            ticket.to_owned(),
                            Arc::clone(&bridge),
                            tokio::time::Instant::now(),
                        ),
                    );
                    bridge
                }
            };
            format!("http://127.0.0.1:{}", remote.port())
        } else {
            let Some(url) = Some(environment.url.as_str()).filter(|url| !url.is_empty()) else {
                return TerminalProbe::Unavailable;
            };
            url.trim_end_matches('/').to_owned()
        };
        let Ok(mut response) = self
            .probe_http
            .get(format!("{url}/api/domovoi/terminals"))
            .bearer_auth(token)
            .send()
            .await
        else {
            return TerminalProbe::Unavailable;
        };
        match response.status().as_u16() {
            200 => {}
            401 | 403 | 404 => return TerminalProbe::Unauthorized,
            _ => return TerminalProbe::Unavailable,
        }
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if body.len().saturating_add(chunk.len()) <= 512 * 1024 => {
                    body.extend_from_slice(&chunk)
                }
                Ok(None) => break,
                _ => return TerminalProbe::Unavailable,
            }
        }
        serde_json::from_slice(&body)
            .map(TerminalProbe::Current)
            .unwrap_or(TerminalProbe::Unavailable)
    }

    async fn fetch_image(self: &Arc<Self>, url: String, cache_key: Option<String>) {
        if url.is_empty() || !self.fetching_images.lock().await.insert(url.clone()) {
            return;
        }
        let client = self.http.clone();
        let ui_tx = self.ui_tx.clone();
        let fetching = Arc::clone(&self.fetching_images);
        let cached = cache_key
            .filter(|key| image_cache::valid_key(key))
            .and_then(|key| Some(self.store.image_cache_dir()?.join(key)));
        tokio::spawn(async move {
            let loaded = async {
                if let Some(path) = &cached
                    && let Some(bytes) = image_cache::read(path).await
                {
                    return Some(bytes);
                }
                let resp = client.get(&url).send().await.ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let bytes = resp.bytes().await.ok()?.to_vec();
                if bytes.is_empty() {
                    return None;
                }
                if let Some(path) = cached {
                    image_cache::write(path, bytes.clone()).await;
                }
                Some(bytes)
            }
            .await;
            fetching.lock().await.remove(&url);
            let msg = match loaded {
                Some(bytes) => HostEvent::ImageLoaded { url, bytes },
                None => HostEvent::ImageFailed { url },
            };
            let _ = ui_tx.send(msg).await;
        });
    }
}

fn run_store_op(store: &SecureStore, op: &StoreOperation) -> Option<String> {
    match op {
        StoreOperation::Load { key } => store.load(key),
        StoreOperation::Save { key, value } => {
            let _ = store.save(key, value);
            None
        }
        StoreOperation::Delete { key } => {
            let _ = store.delete(key);
            None
        }
    }
}

async fn perform_http(client: &reqwest::Client, req: &HttpRequest) -> HttpResult {
    let method = match reqwest::Method::from_bytes(req.method.as_bytes()) {
        Ok(m) => m,
        Err(e) => return HttpResult::Err(HttpError::Url(e.to_string())),
    };
    let mut builder = client.request(method, &req.url);
    let mut has_content_type = false;
    for h in &req.headers {
        if h.name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        builder = builder.header(&h.name, &h.value);
    }
    if !req.body.is_empty() {
        if !has_content_type {
            builder = builder.header("Content-Type", "application/json");
        }
        builder = builder.body(req.body.clone());
    }
    match builder.send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let headers = resp
                .headers()
                .iter()
                .filter_map(|(k, v)| {
                    v.to_str().ok().map(|s| HttpHeader {
                        name: k.as_str().to_owned(),
                        value: s.to_owned(),
                    })
                })
                .collect();
            match resp.bytes().await {
                Ok(body) => HttpResult::Ok(HttpResponse {
                    status,
                    headers,
                    body: body.to_vec(),
                }),
                Err(e) => HttpResult::Err(HttpError::Io(e.to_string())),
            }
        }
        Err(e) => HttpResult::Err(HttpError::Io(e.to_string())),
    }
}

fn parse_relays_env() -> Vec<RelayUrl> {
    std::env::var("DOMOVOI_RELAYS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<RelayUrl>().ok())
        .collect()
}

/// Starts the core and its effects on the current Tokio runtime. The first
/// event on the channel is the whole view; later ones follow as they happen.
pub fn start(
    store: Arc<SecureStore>,
    config: HostConfig,
) -> (HostHandle, mpsc::Receiver<HostEvent>) {
    let (ui_tx, ui_rx) = mpsc::channel::<HostEvent>(EVENT_QUEUE);
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<HostCmd>(COMMAND_QUEUE);
    let coalesce = config.render_coalesce;
    let engine = Engine::new(store, config, ui_tx.clone());

    let initial_delta = engine.core.view();
    // The channel is new and empty, so this fits.
    let _ = ui_tx.try_send(HostEvent::Delta(Box::new(initial_delta)));

    let render_engine = Arc::clone(&engine);
    let render_task = tokio::spawn(async move {
        loop {
            render_engine.render_notify.notified().await;
            tokio::time::sleep(coalesce).await;
            if render_engine.render_dirty.swap(false, Ordering::AcqRel) {
                let delta = render_engine.core.view();
                if ui_tx.send(HostEvent::Delta(Box::new(delta))).await.is_err() {
                    break;
                }
            }
        }
    });

    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                HostCmd::Event(ev) => engine.process_event(*ev),
                HostCmd::ProbeTerminals { environment_id } => {
                    engine.probe_terminals(environment_id)
                }
                HostCmd::FetchImage { url, cache_key } => engine.fetch_image(url, cache_key).await,
                HostCmd::FocusContext { focused, thread_id } => {
                    let mut ctx = engine.focus.lock().await;
                    ctx.focused = focused;
                    ctx.thread_id = thread_id;
                }
                HostCmd::Shutdown => break,
            }
        }
        // Shut down, or every handle is gone: nobody can use the host now.
        engine.close_socket().await;
        engine.stop_tunnel().await;
        let drained: Vec<_> = engine
            .probe_bridges
            .lock()
            .await
            .drain()
            .map(|(_, (_, bridge, _))| bridge)
            .collect();
        for bridge in drained {
            if let Ok(bridge) = Arc::try_unwrap(bridge) {
                bridge.stop().await;
            }
        }
        // Ends the watch of this machine's server at its next look.
        engine.local_gen.fetch_add(1, Ordering::AcqRel);
        render_task.abort();
    });

    (HostHandle { tx: cmd_tx }, ui_rx)
}

/// Images kept on disk by their cache key (the image's SHA-256), the
/// oldest dropped once the folder passes [`image_cache::KEEP_BYTES`].
mod image_cache {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    pub const KEEP_BYTES: u64 = 512 * 1024 * 1024;
    /// The folder is pruned once in this many writes.
    const PRUNE_EVERY: u32 = 32;
    static WRITES: AtomicU32 = AtomicU32::new(0);

    /// A key that is safe as a file name: lowercase hex and dashes.
    pub fn valid_key(key: &str) -> bool {
        (8..=96).contains(&key.len())
            && key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'z').contains(&b) || b == b'-')
    }

    pub async fn read(path: &Path) -> Option<Vec<u8>> {
        let bytes = tokio::fs::read(path)
            .await
            .ok()
            .filter(|bytes| !bytes.is_empty())?;
        // Used now: the last to be pruned.
        let touched = path.to_owned();
        tokio::task::spawn_blocking(move || {
            std::fs::File::options()
                .write(true)
                .open(&touched)
                .and_then(|file| file.set_modified(std::time::SystemTime::now()))
        });
        Some(bytes)
    }

    pub async fn write(path: PathBuf, bytes: Vec<u8>) {
        let _ = tokio::task::spawn_blocking(move || {
            let dir = path.parent()?.to_owned();
            std::fs::create_dir_all(&dir).ok()?;
            let part = path.with_extension("part");
            std::fs::write(&part, &bytes)
                .and_then(|()| std::fs::rename(&part, &path))
                .ok()?;
            if WRITES.fetch_add(1, Ordering::Relaxed) % PRUNE_EVERY == 0 {
                prune(&dir, KEEP_BYTES);
            }
            Some(())
        })
        .await;
    }

    /// Deletes the least recently used files until the folder holds at most `keep` bytes.
    pub fn prune(dir: &Path, keep: u64) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                meta.is_file().then(|| {
                    (
                        meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                        meta.len(),
                        entry.path(),
                    )
                })
            })
            .collect();
        let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
        files.sort();
        for (_, len, path) in files {
            if total <= keep {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn keys_are_file_names_and_the_oldest_go_first() {
            assert!(
                valid_key(&"ab".repeat(32)) && valid_key(&format!("{}-thumb", "ab".repeat(32)))
            );
            assert!(!valid_key("../etc/passwd") && !valid_key("short") && !valid_key("ABCDEF0123"));
            let dir = tempfile::tempdir().unwrap();
            for (name, age) in [("old", 30), ("mid", 20), ("new", 10)] {
                let path = dir.path().join(name);
                std::fs::write(&path, [0u8; 100]).unwrap();
                let file = std::fs::File::options().write(true).open(&path).unwrap();
                file.set_modified(
                    std::time::SystemTime::now() - std::time::Duration::from_secs(age),
                )
                .unwrap();
            }
            prune(dir.path(), 200);
            let left: Vec<bool> = ["old", "mid", "new"]
                .iter()
                .map(|name| dir.path().join(name).exists())
                .collect();
            assert_eq!(left, [false, true, true]);
        }
    }
}
