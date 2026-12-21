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
use std::sync::{Arc, Mutex};

type RpcReader = Arc<tokio::sync::Mutex<FrameReader>>;
type RpcWriter = Arc<tokio::sync::Mutex<Option<FrameWriter>>>;

#[boltffi::export]
pub struct TunnelFfi {
    runtime: tokio::runtime::Runtime,
    bridge: Mutex<Option<Bridge>>,
    rpc_reader: Mutex<Option<RpcReader>>,
    rpc_writer: Mutex<Option<RpcWriter>>,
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
        }
    }

    /// Starts (or replaces) the bridge to `ticket` and returns its loopback
    /// port. `relays` is a comma-separated list of relay URLs; empty uses
    /// n0's public relays.
    pub fn start(&self, secret_key: String, ticket: String, relays: String) -> Result<u16, String> {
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
            .block_on(Bridge::start(key, Network::Internet { relays }, ticket, 0))
            .map_err(|e| e.to_string())?;
        let port = bridge.port();
        *lock(&self.bridge) = Some(bridge);
        Ok(port)
    }

    /// Opens a direct iroh QUIC RPC stream (`domovoi/rpc/1`), bypassing HTTP,
    /// loopback TCP, and WebSocket framing. Returns `Err` when unsupported by
    /// the server so the shell can fall back to the loopback WebSocket.
    pub fn rpc_open(&self, ticket: String, protocol: u32) -> Result<(), String> {
        self.rpc_close();
        let guard = lock(&self.bridge);
        let bridge = guard.as_ref().ok_or("no tunnel")?;
        let (mut reader, mut writer) = self
            .runtime
            .block_on(bridge.rpc())
            .map_err(|e| e.to_string())?;
        let hello = Hello {
            protocol,
            ticket,
            pack: true,
        };
        let hello_bytes = serde_json::to_vec(&hello).map_err(|e| e.to_string())?;
        let greeting_bytes = self
            .runtime
            .block_on(async {
                writer.send(&hello_bytes).await.map_err(|e| e.to_string())?;
                match reader.next().await {
                    Ok(Some(bytes)) => Ok(bytes),
                    Ok(None) => Err("server closed RPC stream during handshake".into()),
                    Err(e) => Err(e.to_string()),
                }
            })?;
        match serde_json::from_slice::<Greeting>(&greeting_bytes).map_err(|e| e.to_string())? {
            Greeting::Welcome => {
                *lock(&self.rpc_reader) = Some(Arc::new(tokio::sync::Mutex::new(reader)));
                *lock(&self.rpc_writer) = Some(Arc::new(tokio::sync::Mutex::new(Some(writer))));
                Ok(())
            }
            Greeting::Refused { reason } => {
                let _ = self.runtime.block_on(async move {
                    writer.finish().await;
                });
                Err(format!("refused: {reason}"))
            }
        }
    }

    /// Reads and unpacks the next UTF-8 JSON frame from the direct RPC stream.
    /// Returns an empty `Vec<u8>` on clean EOF.
    pub fn rpc_recv(&self) -> Result<Vec<u8>, String> {
        let Some(reader) = lock(&self.rpc_reader).clone() else {
            return Err("rpc stream closed".into());
        };
        let frame = self.runtime.block_on(async {
            let mut r = reader.lock().await;
            r.next().await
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
        self.runtime.block_on(async {
            let mut guard = writer.lock().await;
            let Some(w) = guard.as_mut() else {
                return Err("rpc stream closed".into());
            };
            w.send(text.as_bytes()).await.map_err(|e| e.to_string())
        })
    }

    /// Closes the active direct RPC stream, if any.
    pub fn rpc_close(&self) {
        let _ = lock(&self.rpc_reader).take();
        if let Some(writer) = lock(&self.rpc_writer).take() {
            self.runtime.block_on(async {
                if let Some(w) = writer.lock().await.take() {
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

    /// Re-dials if the connection dropped (after the app was suspended).
    pub fn ensure_connected(&self) -> Result<(), String> {
        let guard = lock(&self.bridge);
        let bridge = guard.as_ref().ok_or("no tunnel")?;
        self.runtime
            .block_on(bridge.ensure_connected())
            .map_err(|e| e.to_string())
    }

    /// The device's network changed (Wi-Fi to cellular).
    pub fn network_change(&self) {
        if let Some(bridge) = lock(&self.bridge).as_ref() {
            self.runtime.block_on(bridge.network_change());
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
}

/// A panic elsewhere must not turn every later call into a panic across the
/// FFI boundary.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
