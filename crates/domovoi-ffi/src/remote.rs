//! The iroh bridge, exported to the native shells. The shell runs the core's
//! `Tunnel` effect with it: start a bridge for a remote server's ticket, then
//! point HTTP and the WebSocket at `http://127.0.0.1:<port>`.
//!
//! Calls block (dialing can take seconds); shells call them off the main
//! thread.

use domovoi_remote::{
    Bridge, Network, RelayUrl, SecretKey,
    frames::{FrameReader, FrameWriter},
};
use domovoi_rpc::message::{Greeting, Hello};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const MAX_PUMP_EFFECT_QUEUE: usize = 256;

/// In-Rust direct RPC stream pump bound to a [`crate::CoreFfi`], eliminating
/// per-frame Swift/Kotlin hops for incoming and outgoing RPC messages.
pub(crate) struct DirectPump {
    runtime: tokio::runtime::Runtime,
    bridge: Bridge,
    writer: Arc<tokio::sync::Mutex<Option<FrameWriter>>>,
    cancel: CancellationToken,
    effects: Arc<Mutex<VecDeque<Vec<u8>>>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl DirectPump {
    fn stop(mut self) {
        self.cancel.cancel();
        let writer = self.writer.clone();
        let task = self.task.take();
        self.runtime.block_on(async move {
            if let Ok(mut guard) = tokio::time::timeout(RPC_CLOSE_LOCK_TIMEOUT, writer.lock()).await
                && let Some(w) = guard.take()
            {
                w.finish().await;
            }
            if let Some(t) = task {
                let _ = tokio::time::timeout(RPC_CLOSE_LOCK_TIMEOUT, t).await;
            }
        });
        self.runtime.block_on(self.bridge.stop());
    }
}

fn encode_socket_message(utf8: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(12 + utf8.len());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&(utf8.len() as u64).to_le_bytes());
    data.extend_from_slice(utf8);
    data
}

fn encode_socket_opened() -> Vec<u8> {
    0u32.to_le_bytes().to_vec()
}

fn encode_socket_closed(reason: &str) -> Vec<u8> {
    let bytes = reason.as_bytes();
    let mut data = Vec::with_capacity(12 + bytes.len());
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    data.extend_from_slice(bytes);
    data
}

fn push_effect_batch(queue: &Mutex<VecDeque<Vec<u8>>>, batch: Vec<u8>) {
    // Empty bincode Vec is 8 zero bytes (length 0); skip pushing no-op batches.
    if batch.len() <= 8 && batch.iter().all(|b| *b == 0) {
        return;
    }
    let mut q = lock(queue);
    if q.len() >= MAX_PUMP_EFFECT_QUEUE {
        q.pop_front();
    }
    q.push_back(batch);
}

#[boltffi::export]
impl crate::CoreFfi {
    /// Starts an optional in-Rust direct `domovoi/rpc/1` pump attached directly
    /// to this core, feeding incoming frames straight into `resolve` with no
    /// Swift/Kotlin frame bounce. Pass an empty `bearer` to authenticate with
    /// `ws_ticket` instead. Poll/drain non-socket effects with
    /// [`Self::pump_next_effects`].
    #[allow(clippy::too_many_arguments)]
    pub fn pump_start(
        &self,
        secret_key: String,
        ticket: String,
        relays: String,
        preferred_port: u16,
        request_id: u32,
        ws_ticket: String,
        bearer: String,
        protocol: u32,
    ) -> Result<u16, String> {
        self.pump_stop();
        let key = parse_key(&secret_key)?;
        let ticket = domovoi_remote::parse_ticket(&ticket).map_err(|e| e.to_string())?;
        let relays = relays
            .split(',')
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| r.parse::<RelayUrl>().map_err(|e| format!("relay {r}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let bridge = runtime
            .block_on(Bridge::start_prefer_port(
                key,
                Network::Internet { relays },
                ticket,
                preferred_port,
            ))
            .map_err(|e| e.to_string())?;
        let port = bridge.port();
        let handle = bridge.handle();
        let cancel = CancellationToken::new();
        let (mut reader, mut writer) = match runtime.block_on(async {
            tokio::select! {
                () = cancel.cancelled() => Err("cancelled".into()),
                res = handle.rpc() => res.map_err(|e| e.to_string()),
            }
        }) {
            Ok(streams) => streams,
            Err(e) => {
                runtime.block_on(bridge.stop());
                return Err(e);
            }
        };
        let hello = if bearer.is_empty() {
            Hello {
                protocol,
                ticket: ws_ticket,
                bearer: None,
                pack: true,
                capabilities: vec![domovoi_rpc::message::CAP_WINDOWED_ACK.to_owned()],
            }
        } else {
            Hello {
                protocol,
                ticket: String::new(),
                bearer: Some(bearer),
                pack: true,
                capabilities: vec![domovoi_rpc::message::CAP_WINDOWED_ACK.to_owned()],
            }
        };
        let hello_bytes = serde_json::to_vec(&hello).map_err(|e| e.to_string())?;
        let greeting_bytes = runtime.block_on(tokio::time::timeout(RPC_HANDSHAKE_TIMEOUT, async {
            writer.send(&hello_bytes).await.map_err(|e| e.to_string())?;
            match reader.next().await {
                Ok(Some(bytes)) => Ok(bytes),
                Ok(None) => Err("server closed RPC stream during handshake".into()),
                Err(e) => Err(e.to_string()),
            }
        }));
        let greeting_bytes = match greeting_bytes {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(e)) => {
                writer.reset();
                runtime.block_on(bridge.stop());
                return Err(e);
            }
            Err(_) => {
                writer.reset();
                runtime.block_on(bridge.stop());
                return Err("RPC handshake timed out".into());
            }
        };
        match serde_json::from_slice::<Greeting>(&greeting_bytes) {
            Ok(Greeting::Welcome) => {}
            Ok(Greeting::Refused { reason }) => {
                runtime.block_on(writer.finish());
                runtime.block_on(bridge.stop());
                return Err(format!("refused: {reason}"));
            }
            Err(e) => {
                writer.reset();
                runtime.block_on(bridge.stop());
                return Err(e.to_string());
            }
        }
        let core = self.core_handle();
        let effects = Arc::new(Mutex::new(VecDeque::new()));
        let opened_effects = core.resolve(request_id, &encode_socket_opened());
        push_effect_batch(&effects, opened_effects);
        let writer = Arc::new(tokio::sync::Mutex::new(Some(writer)));
        let task_cancel = cancel.clone();
        let task_effects = effects.clone();
        let task = runtime.spawn(async move {
            let reason = loop {
                let frame = tokio::select! {
                    () = task_cancel.cancelled() => return,
                    next = reader.next() => next,
                };
                match frame {
                    Ok(Some(bytes)) => match domovoi_rpc::packed::unpack_bytes(bytes) {
                        Ok(text) => {
                            let encoded = encode_socket_message(text.as_bytes());
                            let core_ref = core.clone();
                            let out = core_ref.resolve(request_id, &encoded);
                            push_effect_batch(&task_effects, out);
                        }
                        Err(_) => break "malformed packed frame".to_owned(),
                    },
                    Ok(None) => break "closed".to_owned(),
                    Err(e) => break e.to_string(),
                }
            };
            let out = core.resolve(request_id, &encode_socket_closed(&reason));
            push_effect_batch(&task_effects, out);
        });
        *lock(self.pump_slot()) = Some(DirectPump {
            runtime,
            bridge,
            writer,
            cancel,
            effects,
            task: Some(task),
        });
        Ok(port)
    }

    /// Sends one JSON frame directly over the active in-Rust RPC pump.
    pub fn pump_send(&self, text: String) -> Result<(), String> {
        let (handle, writer, cancel) = {
            let guard = lock(self.pump_slot());
            let Some(pump) = guard.as_ref() else {
                return Err("no active pump".into());
            };
            (
                pump.runtime.handle().clone(),
                pump.writer.clone(),
                pump.cancel.clone(),
            )
        };
        handle.block_on(async move {
            let mut guard = tokio::select! {
                () = cancel.cancelled() => return Err("pump closed".into()),
                g = tokio::time::timeout(RPC_SEND_TIMEOUT, writer.lock()) => {
                    g.map_err(|_| "pump send timed out".to_owned())?
                }
            };
            let Some(w) = guard.as_mut() else {
                return Err("pump closed".into());
            };
            tokio::select! {
                () = cancel.cancelled() => Err("pump closed".into()),
                res = tokio::time::timeout(RPC_SEND_TIMEOUT, w.send(text.as_bytes())) => match res {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("pump send timed out".into()),
                },
            }
        })
    }

    /// Pops the next queued bincode effect batch produced by the in-Rust RPC
    /// pump (empty when no pending effects remain).
    #[must_use]
    pub fn pump_next_effects(&self) -> Vec<u8> {
        lock(self.pump_slot())
            .as_ref()
            .and_then(|pump| lock(&pump.effects).pop_front())
            .unwrap_or_default()
    }

    /// Reports the active pump's bridge status as JSON, or `null` when stopped.
    #[must_use]
    pub fn pump_status(&self) -> String {
        let status = lock(self.pump_slot())
            .as_ref()
            .map(|pump| pump.bridge.status());
        serde_json::to_string(&status).unwrap_or_else(|_| "null".into())
    }

    /// Notifies the active pump's iroh endpoint that the network changed.
    pub fn pump_network_change(&self) {
        let pair = lock(self.pump_slot())
            .as_ref()
            .map(|pump| (pump.runtime.handle().clone(), pump.bridge.handle()));
        if let Some((rt, handle)) = pair {
            rt.block_on(handle.network_change());
        }
    }

    /// Stops the active in-Rust RPC pump cleanly.
    pub fn pump_stop(&self) {
        let pump = lock(self.pump_slot()).take();
        if let Some(pump) = pump {
            pump.stop();
        }
    }
}

type RpcReader = Arc<tokio::sync::Mutex<FrameReader>>;
type RpcWriter = Arc<tokio::sync::Mutex<Option<FrameWriter>>>;

/// Bounds RPC handshake, writes, and teardown so `TunnelWorker` can never deadlock.
const RPC_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const RPC_SEND_TIMEOUT: Duration = Duration::from_secs(10);
const RPC_CLOSE_LOCK_TIMEOUT: Duration = Duration::from_secs(1);

#[boltffi::export]
pub struct TunnelFfi {
    runtime: tokio::runtime::Runtime,
    bridge: Mutex<Option<Bridge>>,
    rpc_reader: Mutex<Option<RpcReader>>,
    rpc_writer: Mutex<Option<RpcWriter>>,
    rpc_cancel: Mutex<Option<CancellationToken>>,
}

impl Default for TunnelFfi {
    fn default() -> Self {
        Self::new()
    }
}

/// A new device key (64 hex characters) for `TunnelFfi::start`. The shell
/// keeps it in the Keychain: it is the device's identity to the server.
#[boltffi::export]
#[must_use]
pub fn tunnel_generate_key() -> String {
    hex(&SecretKey::generate().to_bytes())
}

#[boltffi::export]
impl TunnelFfi {
    #[must_use]
    pub fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        Self {
            runtime,
            bridge: Mutex::new(None),
            rpc_reader: Mutex::new(None),
            rpc_writer: Mutex::new(None),
            rpc_cancel: Mutex::new(None),
        }
    }

    /// Starts (or replaces) the bridge to `ticket` and returns its loopback
    /// port. `relays` is a comma-separated list of relay URLs; empty uses
    /// n0's public relays.
    pub fn start(&self, secret_key: String, ticket: String, relays: String) -> Result<u16, String> {
        self.start_prefer_port(secret_key, ticket, relays, 0)
    }

    /// As [`Self::start`], trying `preferred_port` first so open WebViews and
    /// cached loopback URLs survive a restart.
    pub fn start_prefer_port(
        &self,
        secret_key: String,
        ticket: String,
        relays: String,
        preferred_port: u16,
    ) -> Result<u16, String> {
        let key = parse_key(&secret_key)?;
        let ticket = domovoi_remote::parse_ticket(&ticket).map_err(|e| e.to_string())?;
        let relays = relays
            .split(',')
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| r.parse::<RelayUrl>().map_err(|e| format!("relay {r}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        self.stop();
        let bridge = self
            .runtime
            .block_on(Bridge::start_prefer_port(
                key,
                Network::Internet { relays },
                ticket,
                preferred_port,
            ))
            .map_err(|e| e.to_string())?;
        let port = bridge.port();
        *lock(&self.bridge) = Some(bridge);
        Ok(port)
    }

    /// Opens a direct iroh QUIC RPC stream (`domovoi/rpc/1`), bypassing HTTP,
    /// loopback TCP, and WebSocket framing. Returns `Err` when unsupported by
    /// the server so the shell can fall back to the loopback WebSocket.
    pub fn rpc_open(&self, ticket: String, protocol: u32) -> Result<(), String> {
        self.rpc_open_inner(ticket, None, protocol)
    }

    /// Opens a direct iroh QUIC RPC stream using the device-bound bearer token
    /// directly in `Hello` (single-RTT auth on newer servers).
    pub fn rpc_open_with_bearer(&self, bearer: String, protocol: u32) -> Result<(), String> {
        self.rpc_open_inner(String::new(), Some(bearer), protocol)
    }

    fn rpc_open_inner(
        &self,
        ticket: String,
        bearer: Option<String>,
        protocol: u32,
    ) -> Result<(), String> {
        self.rpc_close();
        let cancel = CancellationToken::new();
        *lock(&self.rpc_cancel) = Some(cancel.clone());
        let open_res = {
            let Some(handle) = lock(&self.bridge).as_ref().map(Bridge::handle) else {
                lock(&self.rpc_cancel).take();
                return Err("no tunnel".into());
            };
            self.runtime.block_on(async {
                tokio::select! {
                    () = cancel.cancelled() => Err("cancelled".into()),
                    res = handle.rpc() => res.map_err(|e| e.to_string()),
                }
            })
        };
        let (mut reader, mut writer) = match open_res {
            Ok(streams) => streams,
            Err(e) => {
                if lock(&self.rpc_cancel)
                    .as_ref()
                    .is_some_and(|c| c.is_cancelled())
                {
                    let _ = lock(&self.rpc_cancel).take();
                }
                return Err(e);
            }
        };
        let hello = Hello {
            protocol,
            ticket,
            bearer,
            pack: true,
            capabilities: vec![domovoi_rpc::message::CAP_WINDOWED_ACK.to_owned()],
        };
        let hello_bytes = serde_json::to_vec(&hello).map_err(|e| e.to_string())?;
        let greeting_bytes = self.runtime.block_on(async {
            let handshake = async {
                writer.send(&hello_bytes).await.map_err(|e| e.to_string())?;
                match reader.next().await {
                    Ok(Some(bytes)) => Ok(bytes),
                    Ok(None) => Err("server closed RPC stream during handshake".into()),
                    Err(e) => Err(e.to_string()),
                }
            };
            tokio::select! {
                () = cancel.cancelled() => Err("cancelled".into()),
                res = tokio::time::timeout(RPC_HANDSHAKE_TIMEOUT, handshake) => match res {
                    Ok(inner) => inner,
                    Err(_) => Err("RPC handshake timed out".into()),
                },
            }
        });
        let greeting_bytes = match greeting_bytes {
            Ok(bytes) => bytes,
            Err(e) => {
                writer.reset();
                return Err(e);
            }
        };
        match serde_json::from_slice::<Greeting>(&greeting_bytes).map_err(|e| e.to_string())? {
            Greeting::Welcome => {
                if cancel.is_cancelled() {
                    writer.reset();
                    return Err("cancelled".into());
                }
                *lock(&self.rpc_reader) = Some(Arc::new(tokio::sync::Mutex::new(reader)));
                *lock(&self.rpc_writer) = Some(Arc::new(tokio::sync::Mutex::new(Some(writer))));
                Ok(())
            }
            Greeting::Refused { reason } => {
                self.runtime.spawn(async move {
                    writer.finish().await;
                });
                Err(format!("refused: {reason}"))
            }
        }
    }

    /// Reads and unpacks the next UTF-8 JSON frame from the direct RPC stream.
    /// Returns an empty `Vec<u8>` on clean EOF or cancellation.
    pub fn rpc_recv(&self) -> Result<Vec<u8>, String> {
        let Some(reader) = lock(&self.rpc_reader).clone() else {
            return Err("rpc stream closed".into());
        };
        let cancel = lock(&self.rpc_cancel).clone().unwrap_or_default();
        let frame = self.runtime.block_on(async {
            let mut r = reader.lock().await;
            tokio::select! {
                () = cancel.cancelled() => Ok(None),
                next = r.next() => next,
            }
        });
        match frame {
            Ok(Some(bytes)) => domovoi_rpc::packed::unpack_bytes(bytes)
                .map(String::into_bytes)
                .map_err(|_| "malformed packed frame".into()),
            Ok(None) => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Sends one JSON frame over the direct RPC stream.
    pub fn rpc_send(&self, text: String) -> Result<(), String> {
        let Some(writer) = lock(&self.rpc_writer).clone() else {
            return Err("rpc stream closed".into());
        };
        let cancel = lock(&self.rpc_cancel).clone().unwrap_or_default();
        self.runtime.block_on(async {
            let mut guard = tokio::select! {
                () = cancel.cancelled() => return Err("rpc stream closed".into()),
                g = tokio::time::timeout(RPC_SEND_TIMEOUT, writer.lock()) => {
                    g.map_err(|_| "rpc send timed out".to_owned())?
                }
            };
            let Some(w) = guard.as_mut() else {
                return Err("rpc stream closed".into());
            };
            tokio::select! {
                () = cancel.cancelled() => Err("rpc stream closed".into()),
                res = tokio::time::timeout(RPC_SEND_TIMEOUT, w.send(text.as_bytes())) => match res {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("rpc send timed out".into()),
                },
            }
        })
    }

    /// Closes the active direct RPC stream without ever blocking on a stalled write.
    pub fn rpc_close(&self) {
        if let Some(cancel) = lock(&self.rpc_cancel).take() {
            cancel.cancel();
        }
        let _ = lock(&self.rpc_reader).take();
        if let Some(writer) = lock(&self.rpc_writer).take() {
            self.runtime.spawn(async move {
                if let Ok(mut guard) =
                    tokio::time::timeout(RPC_CLOSE_LOCK_TIMEOUT, writer.lock()).await
                    && let Some(w) = guard.take()
                {
                    w.finish().await;
                }
            });
        }
    }

    /// The bridge's state as JSON (`connected`, `path`, `rttMs`, `error`,
    /// `listening`), or `null` when stopped.
    #[must_use]
    pub fn status(&self) -> String {
        let status = lock(&self.bridge).as_ref().map(Bridge::status);
        serde_json::to_string(&status).unwrap_or_else(|_| "null".into())
    }

    /// Waits until the bridge's status changes (or `timeout_ms` elapses) and
    /// returns the current status as JSON, or `null` when stopped.
    #[must_use]
    pub fn wait_status_change(&self, timeout_ms: u32) -> String {
        let Some(mut rx) = lock(&self.bridge).as_ref().map(Bridge::subscribe_status) else {
            return "null".into();
        };
        let timeout = Duration::from_millis(u64::from(timeout_ms).clamp(50, 30_000));
        let status = self.runtime.block_on(async {
            let _ = tokio::time::timeout(timeout, rx.changed()).await;
            rx.borrow().clone()
        });
        serde_json::to_string(&Some(status)).unwrap_or_else(|_| "null".into())
    }

    /// Re-dials if the connection dropped (after the app was suspended).
    pub fn ensure_connected(&self) -> Result<(), String> {
        let Some(handle) = lock(&self.bridge).as_ref().map(Bridge::handle) else {
            return Err("no tunnel".into());
        };
        self.runtime
            .block_on(handle.ensure_connected())
            .map_err(|e| e.to_string())
    }

    /// The device's network changed (Wi-Fi to cellular).
    pub fn network_change(&self) {
        if let Some(handle) = lock(&self.bridge).as_ref().map(Bridge::handle) {
            self.runtime.block_on(handle.network_change());
        }
    }

    pub fn stop(&self) {
        self.rpc_close();
        let bridge = lock(&self.bridge).take();
        if let Some(bridge) = bridge {
            self.runtime.block_on(bridge.stop());
        }
    }
}

fn parse_key(s: &str) -> Result<SecretKey, String> {
    let s = s.trim();
    if s.len() != 64 || !s.is_ascii() {
        return Err("the device key must be 64 hex characters".into());
    }
    let mut bytes = [0u8; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)
            .map_err(|_| "the device key must be hex")?;
    }
    Ok(SecretKey::from_bytes(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_through_hex() {
        let key = tunnel_generate_key();
        assert_eq!(hex(&parse_key(&key).unwrap().to_bytes()), key);
        assert!(parse_key("zz").is_err());
    }

    #[test]
    fn rpc_close_does_not_block_on_stalled_writer() {
        let ffi = Arc::new(TunnelFfi::new());
        let cancel = CancellationToken::new();
        let writer = Arc::new(tokio::sync::Mutex::new(None));
        // Hold the async writer mutex indefinitely in another task.
        let held = writer.clone();
        let _guard = held.try_lock().unwrap();
        *lock(&ffi.rpc_writer) = Some(writer);
        *lock(&ffi.rpc_cancel) = Some(cancel.clone());

        let started = std::time::Instant::now();
        ffi.rpc_close();
        assert!(cancel.is_cancelled());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "rpc_close blocked for {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn wait_status_change_returns_null_when_stopped() {
        let ffi = TunnelFfi::new();
        assert_eq!(ffi.wait_status_change(50), "null");
    }
}

/// A panic elsewhere must not turn every later call into a panic across the
/// FFI boundary.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
