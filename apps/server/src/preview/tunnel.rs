//! `/api/preview/tunnel?port=<n>`: carries a
//! client's preview traffic to this machine's loopback ports, one TCP
//! connection per WebSocket, as raw bytes (so pages keep their own origin,
//! HMR sockets and TLS). It works over iroh as over TCP: the iroh bridge
//! serves the same router.
//!
//! As t3code's: a WebSocket upgrade with a port 1..=65535 (else 400 `Bad
//! Request`), authenticated like a media request with `terminal:operate`;
//! refused with 403 and `x-domovoi-tunnel-disabled: 1` while `enablePreviewTunnel`
//! is off or a managed policy switches the tunnel off; 403 with
//! `x-domovoi-tunnel-port-refused: 1` for this server's own port (a page would get
//! an unauthenticated loopback client of it); 502 with the same header when
//! nothing accepts on `127.0.0.1` or `[::1]` within 5 s. Only loopback is
//! ever dialled: the request names a port, never a host. The port is dialled
//! before the upgrade, so a dead port fails the handshake. A tunnel closes
//! with its session (revoke, sign-out, stop) and when the tunnel is switched
//! off.
//!
//! Limits: the managed policy is read through `policy_allows_preview_tunnel`,
//! which allows until the managed-policy workstream wires it.

use super::{Peer, authenticate_media};
use crate::state::SharedState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use domovoi_model::typed::ServerSettings;
use futures::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Semaphore, broadcast::error::RecvError};

pub const ROUTE: &str = "/api/preview/tunnel";
/// A refusal about the port itself (nothing listens there, or it is this
/// server's), as opposed to a proxy in front of the server answering 502.
pub const PORT_REFUSED_HEADER: &str = "x-domovoi-tunnel-port-refused";
/// A refusal because the tunnel is switched off here.
pub const DISABLED_HEADER: &str = "x-domovoi-tunnel-disabled";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Grace wait for the opposite half after one side sends EOF/Close.
const HALF_CLOSE_DRAIN: Duration = Duration::from_secs(5);
/// What one read from the loopback connection carries at most.
const READ_CHUNK: usize = 64 * 1024;
/// Maximum simultaneous preview tunnel WebSockets.
const MAX_PREVIEW_TUNNELS: usize = 64;
static TUNNEL_SLOTS: Semaphore = Semaphore::const_new(MAX_PREVIEW_TUNNELS);
/// Port of `--hooks-listen`, also blocked from preview tunnelling.
pub static HOOKS_PORT: OnceLock<u16> = OnceLock::new();

/// `managedPolicy.limits.previewTunnel !== false` (`crate::policy`).
pub fn policy_allows_preview_tunnel() -> bool {
    crate::policy::current().allows_preview_tunnel()
}

/// t3code `allowsPreviewTunnel`: the setting is on (it defaults to on) and no policy switches it off.
pub fn allows_preview_tunnel(settings: &ServerSettings) -> bool {
    settings.enable_preview_tunnel != Some(false) && policy_allows_preview_tunnel()
}

/// Whether `port` belongs to this server's own HTTP or webhook listeners.
fn is_own_port(port: u16) -> bool {
    let main_port = crate::mcp::ENDPOINT
        .get()
        .and_then(|endpoint| url::Url::parse(endpoint).ok())
        .and_then(|url| url.port());
    main_port == Some(port) || HOOKS_PORT.get().copied() == Some(port)
}

fn refused(status: StatusCode, header: &'static str, message: String) -> Response {
    let mut res = (status, message).into_response();
    res.headers_mut()
        .insert(header, HeaderValue::from_static("1"));
    res
}

/// Dials IPv4 and IPv6 loopback concurrently and takes whichever connects first.
async fn dial(port: u16) -> std::io::Result<TcpStream> {
    let v4 = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(("127.0.0.1", port)));
    let v6 = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(("::1", port)));
    tokio::pin!(v4);
    tokio::pin!(v6);
    let mut first_err = None;
    let mut v4_done = false;
    let mut v6_done = false;
    while !(v4_done && v6_done) {
        tokio::select! {
            res = &mut v4, if !v4_done => {
                v4_done = true;
                match res {
                    Ok(Ok(stream)) => return Ok(stream),
                    Ok(Err(e)) => first_err = Some(e),
                    Err(_) => first_err = Some(std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out")),
                }
            }
            res = &mut v6, if !v6_done => {
                v6_done = true;
                match res {
                    Ok(Ok(stream)) => return Ok(stream),
                    Ok(Err(e)) => first_err.get_or_insert(e),
                    Err(_) => first_err.get_or_insert(std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timed out")),
                };
            }
        }
    }
    Err(first_err
        .unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused")))
}

pub async fn handler(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Query(q): Query<HashMap<String, String>>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let port = q
        .get("port")
        .and_then(|p| p.parse::<u32>().ok())
        .filter(|p| (1..=65_535).contains(p));
    let (Ok(upgrade), Some(port)) = (upgrade, port) else {
        return (StatusCode::BAD_REQUEST, "Bad Request").into_response();
    };
    let port = port as u16;
    let session = match authenticate_media(
        &state,
        &headers,
        &peer,
        q.get("wsTicket").map(String::as_str),
        "terminal:operate",
    ) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // Subscribed before the setting is read, so a switch-off while dialling is not missed.
    let mut changes = crate::settings::subscribe();
    if !allows_preview_tunnel(&state.settings.read().await.clone()) {
        return refused(
            StatusCode::FORBIDDEN,
            DISABLED_HEADER,
            "The preview tunnel is turned off on this Domovoi server.".into(),
        );
    }
    if is_own_port(port) {
        return refused(
            StatusCode::FORBIDDEN,
            PORT_REFUSED_HEADER,
            format!("Port {port} is this Domovoi server's own port."),
        );
    }
    let Ok(permit) = TUNNEL_SLOTS.try_acquire() else {
        state
            .diagnostics
            .inc(&state.diagnostics.preview_tunnels_rejected);
        return refused(
            StatusCode::SERVICE_UNAVAILABLE,
            PORT_REFUSED_HEADER,
            "Too many preview tunnels are open.".into(),
        );
    };
    let upstream = match dial(port).await {
        Ok(s) => s,
        Err(_) => {
            return refused(
                StatusCode::BAD_GATEWAY,
                PORT_REFUSED_HEADER,
                format!("Nothing accepted a connection on loopback port {port}."),
            );
        }
    };
    let _ = upstream.set_nodelay(true);
    let state2 = state.clone();
    upgrade.on_upgrade(move |socket| async move {
        let _permit = permit;
        state
            .diagnostics
            .inc(&state.diagnostics.preview_tunnels_opened);
        let diag = state.diagnostics.clone();
        let ended = super::session_ended(state.clone(), session.token_hash.clone());
        let turned_off = async move {
            loop {
                match changes.recv().await {
                    Ok(settings) if !allows_preview_tunnel(&settings) => return,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        if !allows_preview_tunnel(&state2.settings.read().await.clone()) {
                            return;
                        }
                    }
                    // A change stream that ends never switches the tunnel off.
                    Err(RecvError::Closed) => std::future::pending::<()>().await,
                }
            }
        };
        let stop = Arc::new(tokio_util::sync::CancellationToken::new());
        let stop_pump = stop.clone();
        let watcher = tokio::spawn(async move {
            tokio::select! {
                () = ended => stop_pump.cancel(),
                () = turned_off => stop_pump.cancel(),
                () = stop_pump.cancelled() => {}
            }
        });
        pump(socket, upstream, stop.clone()).await;
        stop.cancel();
        watcher.abort();
        diag.inc(&diag.preview_tunnels_closed);
    })
}

/// Copies bytes both ways, preserving half-close so responses finish after the
/// client closes its write side, and sending a Close frame when revoked/disabled.
async fn pump(
    socket: WebSocket,
    upstream: TcpStream,
    stop: Arc<tokio_util::sync::CancellationToken>,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (mut tcp_rx, mut tcp_tx) = upstream.into_split();
    let down_stop = stop.clone();
    let down = async move {
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            let n = tokio::select! {
                () = down_stop.cancelled() => break,
                res = tcp_rx.read(&mut buf) => match res {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                },
            };
            let bytes = axum::body::Bytes::copy_from_slice(&buf[..n]);
            if ws_tx.send(Message::Binary(bytes)).await.is_err() {
                break;
            }
        }
        let _ = ws_tx.send(Message::Close(None)).await;
    };
    let up_stop = stop.clone();
    let up = async move {
        loop {
            let message = tokio::select! {
                () = up_stop.cancelled() => break,
                next = ws_rx.next() => match next {
                    Some(Ok(msg)) => msg,
                    _ => break,
                },
            };
            let ok = match message {
                Message::Binary(b) => tcp_tx.write_all(&b).await.is_ok(),
                Message::Text(t) => tcp_tx.write_all(t.as_bytes()).await.is_ok(),
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => continue,
            };
            if !ok {
                break;
            }
        }
        let _ = tcp_tx.shutdown().await;
    };
    tokio::pin!(down);
    tokio::pin!(up);
    tokio::select! {
        () = &mut down => {
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN, &mut up).await;
        }
        () = &mut up => {
            let _ = tokio::time::timeout(HALF_CLOSE_DRAIN, &mut down).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_and_the_policy_both_gate_the_tunnel() {
        let mut settings = ServerSettings::default();
        assert!(allows_preview_tunnel(&settings), "on by default");
        settings.enable_preview_tunnel = Some(false);
        assert!(!allows_preview_tunnel(&settings));
        settings.enable_preview_tunnel = Some(true);
        assert!(allows_preview_tunnel(&settings));
    }
}
