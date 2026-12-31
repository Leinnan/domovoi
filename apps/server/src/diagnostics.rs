//! Local-only in-memory connection diagnostics (zero external telemetry).
//!
//! Tracks bounded counters and a small ring buffer of recent connection
//! lifecycle events without recording tokens, pairing codes, IP addresses, or
//! user content. Exposed to authenticated `access:read` clients at
//! `GET /api/domovoi/diagnostics`.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_RECENT_EVENTS: usize = 256;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagEvent {
    pub at_ms: i64,
    pub category: &'static str,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportPolicy {
    pub tcp_http2: bool,
    pub quic_keep_alive_secs: u64,
    pub quic_idle_timeout_secs: u64,
    pub zero_rtt_policy: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsSnapshot {
    pub auth_cache: CacheStats,
    pub ws_opened: u64,
    pub ws_closed: u64,
    pub ws_update_advised: u64,
    pub rpc_opened: u64,
    pub rpc_closed: u64,
    pub rpc_bearer_auth: u64,
    pub rpc_ticket_auth: u64,
    pub windowed_ack_sessions: u64,
    pub shell_resumes: u64,
    pub shell_full_snapshots: u64,
    pub shell_lag_resyncs: u64,
    pub preview_tunnels_opened: u64,
    pub preview_tunnels_closed: u64,
    pub preview_tunnels_rejected: u64,
    pub transport: TransportPolicy,
    pub recent: Vec<DiagEvent>,
}

#[derive(Default)]
pub struct Diagnostics {
    pub ws_opened: AtomicU64,
    pub ws_closed: AtomicU64,
    pub ws_update_advised: AtomicU64,
    pub rpc_opened: AtomicU64,
    pub rpc_closed: AtomicU64,
    pub rpc_bearer_auth: AtomicU64,
    pub rpc_ticket_auth: AtomicU64,
    pub windowed_ack_sessions: AtomicU64,
    pub shell_resumes: AtomicU64,
    pub shell_full_snapshots: AtomicU64,
    pub shell_lag_resyncs: AtomicU64,
    pub preview_tunnels_opened: AtomicU64,
    pub preview_tunnels_closed: AtomicU64,
    pub preview_tunnels_rejected: AtomicU64,
    recent: Mutex<VecDeque<DiagEvent>>,
}

impl Diagnostics {
    pub fn record(&self, category: &'static str, detail: impl Into<String>) {
        let mut recent = crate::util::locked(&self.recent);
        if recent.len() >= MAX_RECENT_EVENTS {
            recent.pop_front();
        }
        recent.push_back(DiagEvent {
            at_ms: crate::time_fmt::now_millis(),
            category,
            detail: detail.into(),
        });
    }

    pub fn inc(&self, counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self, auth_cache_hits: u64, auth_cache_misses: u64) -> DiagnosticsSnapshot {
        let recent = crate::util::locked(&self.recent).iter().cloned().collect();
        DiagnosticsSnapshot {
            auth_cache: CacheStats {
                hits: auth_cache_hits,
                misses: auth_cache_misses,
            },
            ws_opened: self.ws_opened.load(Ordering::Relaxed),
            ws_closed: self.ws_closed.load(Ordering::Relaxed),
            ws_update_advised: self.ws_update_advised.load(Ordering::Relaxed),
            rpc_opened: self.rpc_opened.load(Ordering::Relaxed),
            rpc_closed: self.rpc_closed.load(Ordering::Relaxed),
            rpc_bearer_auth: self.rpc_bearer_auth.load(Ordering::Relaxed),
            rpc_ticket_auth: self.rpc_ticket_auth.load(Ordering::Relaxed),
            windowed_ack_sessions: self.windowed_ack_sessions.load(Ordering::Relaxed),
            shell_resumes: self.shell_resumes.load(Ordering::Relaxed),
            shell_full_snapshots: self.shell_full_snapshots.load(Ordering::Relaxed),
            shell_lag_resyncs: self.shell_lag_resyncs.load(Ordering::Relaxed),
            preview_tunnels_opened: self.preview_tunnels_opened.load(Ordering::Relaxed),
            preview_tunnels_closed: self.preview_tunnels_closed.load(Ordering::Relaxed),
            preview_tunnels_rejected: self.preview_tunnels_rejected.load(Ordering::Relaxed),
            transport: TransportPolicy {
                tcp_http2: true,
                quic_keep_alive_secs: 8,
                quic_idle_timeout_secs: 30,
                zero_rtt_policy: domovoi_remote::ZERO_RTT_POLICY,
            },
            recent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_stays_bounded_and_snapshots_counters() {
        let d = Diagnostics::default();
        for i in 0..(MAX_RECENT_EVENTS + 10) {
            d.record("ws", format!("event-{i}"));
        }
        d.inc(&d.ws_opened);
        d.inc(&d.rpc_bearer_auth);
        let snap = d.snapshot(42, 3);
        assert_eq!(snap.recent.len(), MAX_RECENT_EVENTS);
        assert_eq!(snap.recent.first().unwrap().detail, "event-10");
        assert_eq!(snap.ws_opened, 1);
        assert_eq!(snap.rpc_bearer_auth, 1);
        assert_eq!(snap.auth_cache.hits, 42);
        assert_eq!(snap.auth_cache.misses, 3);
        assert!(snap.transport.tcp_http2);
    }
}
