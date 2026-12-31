//! The client side: loopback TCP connections piped into iroh bi-streams.

use crate::frames::{FrameReader, FrameWriter};
use crate::{
    ALPN, EndpointTicket, Error, Network, PathKind, RPC_ALPN, SecretKey, bind, current_path,
};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr};
use serde::Serialize;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

/// How long one dial may take before the bridge reports a failure.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long opening a bi-stream on an already connected QUIC peer may take.
const STREAM_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// After a failed dial, new connections fail at once for this long (doubling
/// up to the cap) instead of each waiting out its own dial.
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_CAP: Duration = Duration::from_secs(15);
/// Loopback connections forwarded at once; more are closed.
const MAX_PIPES: usize = 128;
/// Accept errors in a row after which the listener is given up on (iOS takes
/// a suspended app's listening socket away).
const ACCEPT_FAILURES: u32 = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub connected: bool,
    pub path: Option<PathKind>,
    pub rtt_ms: Option<u64>,
    /// The last dial error, cleared by the next successful dial.
    pub error: Option<String>,
    /// The loopback port still accepts connections. `false` means the bridge
    /// is dead and must be started again.
    pub listening: bool,
}

/// A device endpoint that can dial several paired servers at once.
pub struct ClientEndpoint(Endpoint);

impl ClientEndpoint {
    pub async fn bind(secret: SecretKey, network: Network) -> Result<Self, Error> {
        bind(secret, &network, Vec::new()).await.map(Self)
    }
}

pub struct Bridge {
    shared: Arc<Shared>,
    port: u16,
    cancel: CancellationToken,
    owns_endpoint: bool,
}

/// Cloneable handle to a running [`Bridge`] so callers (such as FFI wrappers)
/// can dial or notify without holding a mutex across async operations.
#[derive(Clone)]
pub struct BridgeHandle {
    shared: Arc<Shared>,
}

struct Shared {
    endpoint: Endpoint,
    remote: EndpointAddr,
    conn: Mutex<Option<Connection>>,
    /// The connection RPC sockets are streams of ([`RPC_ALPN`]), once one was asked for.
    rpc_conn: Mutex<Option<Connection>>,
    /// Serializes HTTP dials so concurrent TCP accepts share one connection.
    dialing: tokio::sync::Mutex<()>,
    /// Serializes RPC dials so concurrent callers share one connection.
    rpc_dialing: tokio::sync::Mutex<()>,
    error: Mutex<Option<String>>,
    /// When HTTP dialing may be tried again, and the wait after the next failure.
    backoff: Mutex<Option<(std::time::Instant, Duration)>>,
    /// When RPC dialing may be tried again, and the wait after the next failure.
    rpc_backoff: Mutex<Option<(std::time::Instant, Duration)>>,
    pipes: Arc<tokio::sync::Semaphore>,
    listening: std::sync::atomic::AtomicBool,
    status_tx: tokio::sync::watch::Sender<BridgeStatus>,
}

impl Bridge {
    /// Binds `127.0.0.1:port` (0 picks a free port), dials the server once so
    /// a bad ticket fails here, then forwards every accepted connection.
    pub async fn start(
        secret: SecretKey,
        network: Network,
        ticket: EndpointTicket,
        port: u16,
    ) -> Result<Self, Error> {
        let endpoint = bind(secret, &network, Vec::new()).await?;
        Self::listen(endpoint, ticket, port, true).await
    }

    pub async fn start_on(
        endpoint: &ClientEndpoint,
        ticket: EndpointTicket,
        port: u16,
    ) -> Result<Self, Error> {
        Self::listen(endpoint.0.clone(), ticket, port, false).await
    }

    /// As [`Bridge::start`], trying `preferred_port` first so WebViews and
    /// cached loopback URLs survive a restart, and falling back to an ephemeral
    /// port if it is taken.
    pub async fn start_prefer_port(
        secret: SecretKey,
        network: Network,
        ticket: EndpointTicket,
        preferred_port: u16,
    ) -> Result<Self, Error> {
        let endpoint = bind(secret, &network, Vec::new()).await?;
        let listener = bind_loopback_prefer(preferred_port).await?;
        Self::listen_on(endpoint, listener, ticket, true).await
    }

    /// As [`Bridge::start_on`], trying `preferred_port` first.
    pub async fn start_on_prefer_port(
        endpoint: &ClientEndpoint,
        ticket: EndpointTicket,
        preferred_port: u16,
    ) -> Result<Self, Error> {
        let listener = bind_loopback_prefer(preferred_port).await?;
        Self::listen_on(endpoint.0.clone(), listener, ticket, false).await
    }

    async fn listen(
        endpoint: Endpoint,
        ticket: EndpointTicket,
        port: u16,
        owns_endpoint: bool,
    ) -> Result<Self, Error> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|e| Error::msg("binding the loopback port", e))?;
        Self::listen_on(endpoint, listener, ticket, owns_endpoint).await
    }

    async fn listen_on(
        endpoint: Endpoint,
        listener: TcpListener,
        ticket: EndpointTicket,
        owns_endpoint: bool,
    ) -> Result<Self, Error> {
        let port = listener
            .local_addr()
            .map_err(|e| Error::msg("reading the loopback port", e))?
            .port();
        let (status_tx, _) = tokio::sync::watch::channel(BridgeStatus {
            listening: true,
            ..BridgeStatus::default()
        });
        let shared = Arc::new(Shared {
            endpoint,
            remote: ticket.endpoint_addr().clone(),
            conn: Mutex::new(None),
            rpc_conn: Mutex::new(None),
            dialing: tokio::sync::Mutex::new(()),
            rpc_dialing: tokio::sync::Mutex::new(()),
            error: Mutex::new(None),
            backoff: Mutex::new(None),
            rpc_backoff: Mutex::new(None),
            pipes: Arc::new(tokio::sync::Semaphore::new(MAX_PIPES)),
            listening: std::sync::atomic::AtomicBool::new(true),
            status_tx,
        });
        if let Err(e) = shared.connection(true).await {
            if owns_endpoint {
                close(&shared.endpoint).await;
            }
            return Err(e);
        }
        shared.publish_status();
        let cancel = CancellationToken::new();
        tokio::spawn(accept_loop(listener, shared.clone(), cancel.clone()));
        Ok(Self {
            shared,
            port,
            cancel,
            owns_endpoint,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn status(&self) -> BridgeStatus {
        self.shared.status()
    }

    /// Receives status updates immediately when the bridge connects, drops,
    /// switches paths, or loses its loopback listener.
    pub fn subscribe_status(&self) -> tokio::sync::watch::Receiver<BridgeStatus> {
        self.shared.status_tx.subscribe()
    }

    pub fn handle(&self) -> BridgeHandle {
        BridgeHandle {
            shared: self.shared.clone(),
        }
    }

    /// Dials again now if the connection is gone (e.g. after the app was
    /// suspended); otherwise a no-op.
    pub async fn ensure_connected(&self) -> Result<(), Error> {
        self.handle().ensure_connected().await
    }

    /// An RPC socket to the server: a stream on a connection of its own
    /// kind ([`RPC_ALPN`]), with no HTTP and no loopback port in between.
    /// The connection is made by the first socket and kept for the next
    /// ones. Fails when the server does not serve RPC this way (an older
    /// one); the socket is then opened through the loopback port as before.
    pub async fn rpc(&self) -> Result<(FrameReader, FrameWriter), Error> {
        self.handle().rpc().await
    }

    /// Tells iroh the network changed (Wi-Fi to cellular), so it re-probes
    /// paths at once instead of waiting for timeouts.
    pub async fn network_change(&self) {
        self.handle().network_change().await;
    }

    pub async fn stop(self) {
        self.cancel.cancel();
        if let Some(conn) = lock(&self.shared.rpc_conn).take() {
            conn.close(0u32.into(), b"bridge stopping");
        }
        if let Some(conn) = lock(&self.shared.conn).take() {
            conn.close(0u32.into(), b"bridge stopping");
        }
        self.shared.publish_status();
        if self.owns_endpoint {
            close(&self.shared.endpoint).await;
        }
    }
}

impl BridgeHandle {
    pub fn status(&self) -> BridgeStatus {
        self.shared.status()
    }

    pub fn subscribe_status(&self) -> tokio::sync::watch::Receiver<BridgeStatus> {
        self.shared.status_tx.subscribe()
    }

    pub async fn ensure_connected(&self) -> Result<(), Error> {
        self.shared.connection(true).await.map(drop)
    }

    pub async fn rpc(&self) -> Result<(FrameReader, FrameWriter), Error> {
        let conn = self.shared.rpc_connection(false).await?;
        let (send, recv) = match tokio::time::timeout(STREAM_OPEN_TIMEOUT, conn.open_bi()).await {
            Ok(Ok(streams)) => streams,
            // The cached connection died between checks: clear and redial once.
            _ => {
                lock(&self.shared.rpc_conn).take();
                self.shared.publish_status();
                let conn = self.shared.rpc_connection(true).await?;
                match tokio::time::timeout(STREAM_OPEN_TIMEOUT, conn.open_bi()).await {
                    Ok(Ok(streams)) => streams,
                    Ok(Err(e)) => return Err(Error::msg("opening the RPC stream", e)),
                    Err(_) => return Err(Error::msg("opening the RPC stream", "timed out")),
                }
            }
        };
        Ok(crate::frames::halves(&conn, send, recv))
    }

    pub async fn network_change(&self) {
        self.shared.endpoint.network_change().await;
        self.shared.publish_status();
    }
}

/// Dropping a bridge without `stop` still frees its port and its tasks.
impl Drop for Bridge {
    fn drop(&mut self) {
        if self.cancel.is_cancelled() {
            return;
        }
        self.cancel.cancel();
        if self.owns_endpoint
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let endpoint = self.shared.endpoint.clone();
            runtime.spawn(async move { close(&endpoint).await });
        }
    }
}

/// How long closing the endpoint may wait for the server to acknowledge.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Closes the endpoint, giving up after `CLOSE_TIMEOUT`: on sockets iOS took
/// away nothing is acknowledged, and a start that replaces this bridge waits
/// for the close.
async fn close(endpoint: &Endpoint) {
    if tokio::time::timeout(CLOSE_TIMEOUT, endpoint.close())
        .await
        .is_err()
    {
        tracing::debug!("bridge: closing the endpoint timed out");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

async fn bind_loopback_prefer(preferred_port: u16) -> Result<TcpListener, Error> {
    if preferred_port != 0
        && let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, preferred_port)).await
    {
        return Ok(listener);
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| Error::msg("binding the loopback port", e))
}

fn next_backoff(current: Option<(std::time::Instant, Duration)>) -> (std::time::Instant, Duration) {
    match current {
        Some((_, wait)) => (
            std::time::Instant::now() + wait,
            (wait * 2).min(BACKOFF_CAP),
        ),
        None => (std::time::Instant::now() + BACKOFF_START, BACKOFF_START * 2),
    }
}

impl Shared {
    fn status(&self) -> BridgeStatus {
        let conn = self.live_rpc().or_else(|| self.live());
        let path = conn.as_ref().and_then(current_path);
        BridgeStatus {
            connected: conn.is_some(),
            path: path.map(|(kind, _)| kind),
            rtt_ms: path.map(|(_, rtt)| u64::try_from(rtt.as_millis()).unwrap_or(u64::MAX)),
            error: lock(&self.error).clone(),
            listening: self.listening.load(std::sync::atomic::Ordering::Relaxed),
        }
    }

    fn publish_status(&self) {
        let next = self.status();
        self.status_tx.send_if_modified(|cur| {
            let changed = *cur != next;
            if changed {
                *cur = next;
            }
            changed
        });
    }

    /// The live HTTP connection, dialing when there is none. Right after a failed
    /// dial this fails at once (unless `force`d), so a queue of loopback
    /// connections does not wait out one dial each while the server is away.
    async fn connection(&self, force: bool) -> Result<Connection, Error> {
        if let Some(conn) = self.live() {
            return Ok(conn);
        }
        let _dialing = self.dialing.lock().await;
        if let Some(conn) = self.live() {
            return Ok(conn);
        }
        if !force
            && let Some((until, _)) = *lock(&self.backoff)
            && std::time::Instant::now() < until
        {
            let last = lock(&self.error)
                .clone()
                .unwrap_or_else(|| "connecting to the server: failed".into());
            return Err(Error(last));
        }
        let dialed = match tokio::time::timeout(
            CONNECT_TIMEOUT,
            self.endpoint.connect(self.remote.clone(), ALPN),
        )
        .await
        {
            Ok(Ok(conn)) => Ok(conn),
            Ok(Err(e)) => Err(Error::msg("connecting to the server", e)),
            Err(_) => Err(Error::msg("connecting to the server", "timed out")),
        };
        *lock(&self.error) = dialed.as_ref().err().map(ToString::to_string);
        {
            let mut backoff = lock(&self.backoff);
            *backoff = match &dialed {
                Ok(_) => None,
                Err(_) => Some(next_backoff(*backoff)),
            };
        }
        let conn = dialed.inspect_err(|_| self.publish_status())?;
        *lock(&self.conn) = Some(conn.clone());
        self.publish_status();
        Ok(conn)
    }

    /// The live RPC connection (`RPC_ALPN`), serialized and backed off like HTTP.
    async fn rpc_connection(&self, force: bool) -> Result<Connection, Error> {
        if let Some(conn) = self.live_rpc() {
            return Ok(conn);
        }
        let _dialing = self.rpc_dialing.lock().await;
        if let Some(conn) = self.live_rpc() {
            return Ok(conn);
        }
        if !force
            && let Some((until, _)) = *lock(&self.rpc_backoff)
            && std::time::Instant::now() < until
        {
            return Err(Error("connecting to the server for RPC: backed off".into()));
        }
        let dialed = match tokio::time::timeout(
            CONNECT_TIMEOUT,
            self.endpoint.connect(self.remote.clone(), RPC_ALPN),
        )
        .await
        {
            Ok(Ok(conn)) => Ok(conn),
            Ok(Err(e)) => Err(Error::msg("connecting to the server for RPC", e)),
            Err(_) => Err(Error::msg("connecting to the server for RPC", "timed out")),
        };
        {
            let mut backoff = lock(&self.rpc_backoff);
            *backoff = match &dialed {
                Ok(_) => None,
                Err(_) => Some(next_backoff(*backoff)),
            };
        }
        let conn = dialed?;
        *lock(&self.rpc_conn) = Some(conn.clone());
        self.publish_status();
        Ok(conn)
    }

    fn live(&self) -> Option<Connection> {
        lock(&self.conn)
            .clone()
            .filter(|c| c.close_reason().is_none())
    }

    fn live_rpc(&self) -> Option<Connection> {
        lock(&self.rpc_conn)
            .clone()
            .filter(|c| c.close_reason().is_none())
    }
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>, cancel: CancellationToken) {
    let mut failures = 0u32;
    loop {
        let tcp = tokio::select! {
            () = cancel.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok((tcp, _)) => {
                    failures = 0;
                    tcp
                }
                Err(e) => {
                    failures += 1;
                    if failures >= ACCEPT_FAILURES {
                        // The socket is gone for good: say so instead of spinning.
                        tracing::warn!("bridge: the loopback listener stopped: {e}");
                        *lock(&shared.error) = Some(format!("the loopback listener stopped: {e}"));
                        shared.listening.store(false, std::sync::atomic::Ordering::Relaxed);
                        shared.publish_status();
                        return;
                    }
                    tracing::debug!("bridge: accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
        };
        // Over the limit the connection is closed at once.
        let Ok(permit) = shared.pipes.clone().try_acquire_owned() else {
            tracing::debug!("bridge: too many connections");
            continue;
        };
        let shared = shared.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            let _permit = permit;
            tokio::select! {
                () = cancel.cancelled() => {}
                result = pipe(&shared, tcp) => if let Err(e) = result {
                    tracing::debug!("bridge: {e}");
                },
            }
        });
    }
}

/// Copies one TCP connection to and from a fresh bi-stream until both sides end.
async fn pipe(shared: &Shared, mut tcp: TcpStream) -> Result<(), Error> {
    let _ = tcp.set_nodelay(true);
    let (send, recv) = match tokio::time::timeout(
        STREAM_OPEN_TIMEOUT,
        shared.connection(false).await?.open_bi(),
    )
    .await
    {
        Ok(Ok(streams)) => streams,
        // The connection died between checks: dial once more.
        _ => {
            lock(&shared.conn).take();
            shared.publish_status();
            let conn = shared.connection(false).await?;
            match tokio::time::timeout(STREAM_OPEN_TIMEOUT, conn.open_bi()).await {
                Ok(Ok(streams)) => streams,
                Ok(Err(e)) => return Err(Error::msg("opening a stream", e)),
                Err(_) => return Err(Error::msg("opening a stream", "timed out")),
            }
        }
    };
    let mut quic = tokio::io::join(recv, send);
    tokio::io::copy_bidirectional(&mut tcp, &mut quic)
        .await
        .map_err(|e| Error::msg("forwarding", e))?;
    Ok(())
}
