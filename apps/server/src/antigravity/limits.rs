//! An Antigravity account's usage limits,
//! as Gemini and shared Claude & GPT windows, five-hourly and weekly.
//!
//! Only the agent reads them: each running `agy acp` serves its language
//! server on a local port (named in its log,
//! `<acp>/log/acp-server-<time>-<pid>.log`), which reads the account's quota
//! (`RetrieveUserQuotaSummary`) with the sign-in it keeps. Domovoi never
//! reads, refreshes or sends the account's Google credentials, and never
//! calls a Google service itself: using Antigravity's sign-in from software
//! other than Google's own is against Antigravity's terms and gets accounts
//! suspended. With no agent running the last reading stays. Read in the
//! background, at most once per interval (each read makes the agent ask
//! Google), and never in the way of readiness or a session's start.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "Google's OAuth and Cloud Code answers, read as Google sends them"
)]

use domovoi_model::typed::{
    ForwardList, ServerProviderUsageLimits, ServerProviderUsageUnavailable,
    ServerProviderUsageUnavailableReason, ServerProviderUsageWindow, ServerProviderUsageWindowKind,
    Timestamp,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

static READING: Mutex<std::collections::BTreeSet<String>> =
    Mutex::new(std::collections::BTreeSet::new());
/// When each instance's agent last answered a quota request.
static ASKED: Mutex<BTreeMap<String, std::time::Instant>> = Mutex::new(BTreeMap::new());
/// When a failed attempt against a live agent may be retried.
static RETRY_AFTER: Mutex<BTreeMap<String, std::time::Instant>> = Mutex::new(BTreeMap::new());

/// How soon after a turn the agent may be asked again (one turn's use shows
/// then; a run of quick turns asks once).
pub const AFTER_TURN: Duration = Duration::from_secs(60);
/// Short backoff after a live agent port failed to answer (e.g. still starting).
const FAILED_RETRY: Duration = Duration::from_secs(15);

/// Whether the agent, last answered at `asked` (with optional failure backoff
/// until `retry_after`), may be asked again at `now`.
fn due(
    asked: Option<std::time::Instant>,
    retry_after: Option<std::time::Instant>,
    now: std::time::Instant,
    min_interval: Duration,
) -> bool {
    if min_interval.is_zero() {
        return true;
    }
    if retry_after.is_some_and(|until| now < until) {
        return false;
    }
    asked.is_none_or(|at| now.saturating_duration_since(at) >= min_interval)
}

fn is_due(id: &str, min_interval: Duration) -> bool {
    due(
        crate::util::locked(&ASKED).get(id).copied(),
        crate::util::locked(&RETRY_AFTER).get(id).copied(),
        std::time::Instant::now(),
        min_interval,
    )
}

struct ReadingGuard(String);

impl ReadingGuard {
    fn acquire(id: &str) -> Option<Self> {
        crate::util::locked(&READING)
            .insert(id.to_owned())
            .then(|| Self(id.to_owned()))
    }
}

impl Drop for ReadingGuard {
    fn drop(&mut self) {
        crate::util::locked(&READING).remove(&self.0);
    }
}

fn checked_at() -> Timestamp {
    Timestamp::from(crate::time_fmt::iso_now())
}

fn unavailable(
    reason: ServerProviderUsageUnavailableReason,
    message: Option<&str>,
) -> ServerProviderUsageLimits {
    ServerProviderUsageLimits {
        checked_at: checked_at(),
        windows: ForwardList::default(),
        credential_fingerprint: None,
        reset_credits: None,
        external_usage: None,
        unavailable: Some(ServerProviderUsageUnavailable {
            reason,
            message: message.map(str::to_owned),
        }),
    }
}

fn kind_rank(kind: &ServerProviderUsageWindowKind) -> u8 {
    match kind {
        ServerProviderUsageWindowKind::Session => 0,
        ServerProviderUsageWindowKind::Weekly => 1,
        ServerProviderUsageWindowKind::Monthly => 2,
        _ => 3,
    }
}

fn iso(value: Option<&str>) -> Option<Timestamp> {
    let t = value?.parse::<jiff::Timestamp>().ok()?;
    Some(Timestamp::from(crate::time_fmt::iso_from_millis(
        t.as_millisecond(),
    )))
}

fn window(
    id: &str,
    label: String,
    remaining: Option<f64>,
    reset: Option<&str>,
    kind: ServerProviderUsageWindowKind,
    mins: Option<u64>,
) -> Option<ServerProviderUsageWindow> {
    let remaining = remaining.filter(|r| r.is_finite())?;
    let used = (1.0 - remaining.clamp(0.0, 1.0)) * 100.0;
    Some(ServerProviderUsageWindow {
        id: id.to_owned(),
        kind,
        label,
        model_ids: None,
        provider_ids: None,
        used_percent: serde_json::Number::from_f64(used)
            .unwrap_or_else(|| serde_json::Number::from(0)),
        resets_at: iso(reset),
        window_duration_mins: mins,
    })
}

/// The windows of a `retrieveUserQuotaSummary` answer requested at `requested_ms`.
pub fn summary_windows(summary: &Value, requested_ms: i64) -> Vec<ServerProviderUsageWindow> {
    let grouped = summary["groups"].as_array().is_some_and(|g| {
        g.iter()
            .any(|g| g["buckets"].as_array().is_some_and(|b| !b.is_empty()))
    });
    let groups: Vec<Value> = if grouped {
        summary["groups"].as_array().cloned().unwrap_or_default()
    } else {
        vec![json!({ "buckets": summary["buckets"] })]
    };
    let mut out: Vec<ServerProviderUsageWindow> = vec![];
    for group in &groups {
        let group_name = group["displayName"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        for bucket in group["buckets"].as_array().into_iter().flatten() {
            let Some(id) = bucket["bucketId"].as_str().filter(|id| !id.is_empty()) else {
                continue;
            };
            if bucket["disabled"] == true {
                continue;
            }
            // Argon and Carbon (and any distinct Gemini family group) are metered apart.
            let family = if id.starts_with("gemini-argon-") {
                group_name.unwrap_or("Gemini Argon").to_owned()
            } else if id.starts_with("gemini-carbon-") {
                group_name.unwrap_or("Gemini Carbon").to_owned()
            } else if id.starts_with("gemini-") {
                match group_name {
                    Some(name)
                        if !name.eq_ignore_ascii_case("gemini")
                            && !name.eq_ignore_ascii_case("gemini models") =>
                    {
                        name.to_owned()
                    }
                    _ => "Gemini".to_owned(),
                }
            } else if id.starts_with("3p-") {
                "Claude & GPT (shared)".to_owned()
            } else {
                group_name.unwrap_or(id).to_owned()
            };
            let (weekly, session) = (bucket["window"] == "weekly", bucket["window"] == "5h");
            let mins = if weekly {
                Some(7 * 24 * 60)
            } else if session {
                Some(5 * 60)
            } else {
                None
            };
            let remaining = bucket["remainingFraction"].as_f64();
            // An untouched bucket reports a rolling full-window reset: no reset to show.
            let reset = bucket["resetTime"].as_str().filter(|r| {
                r.parse::<jiff::Timestamp>()
                    .is_ok_and(|ts| ts.as_millisecond() > 0)
            });
            let untouched = remaining == Some(1.0)
                && bucket["description"].is_null()
                && mins.is_some_and(|m| {
                    reset
                        .and_then(|r| r.parse::<jiff::Timestamp>().ok())
                        .is_some_and(|r| {
                            (r.as_millisecond() - requested_ms - m as i64 * 60_000).abs() <= 60_000
                        })
                });
            let period = if weekly {
                "Weekly".to_owned()
            } else if session {
                "5-hour".to_owned()
            } else {
                bucket["displayName"]
                    .as_str()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or("Quota")
                    .to_owned()
            };
            let kind = if weekly {
                ServerProviderUsageWindowKind::Weekly
            } else if session {
                ServerProviderUsageWindowKind::Session
            } else {
                ServerProviderUsageWindowKind::Unnamed
            };
            if let Some(w) = window(
                id,
                format!("{family} \u{b7} {period}"),
                remaining,
                if untouched { None } else { reset },
                kind,
                mins,
            ) && !out.iter().any(|o| o.id == w.id)
            {
                out.push(w);
            }
        }
    }
    out
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .build()
        .ok()
}

async fn json_of(r: reqwest::RequestBuilder) -> Option<Value> {
    let answer = r.send().await.ok()?;
    if !answer.status().is_success() {
        return None;
    }
    answer.json::<Value>().await.ok()
}

/// How many of the newest agent logs to look in for a running agent.
const AGENT_LOGS: usize = 8;

/// The language server's plain HTTP port a `agy acp` log names.
fn http_port_in(log: &str) -> Option<u16> {
    log.lines().find_map(|line| {
        let (_, rest) = line.split_once("Language server listening on random port at ")?;
        let (port, kind) = rest.trim().split_once(' ')?;
        kind.trim()
            .eq_ignore_ascii_case("for HTTP")
            .then(|| port.parse().ok())
            .flatten()
    })
}

/// The agent process a log belongs to (`acp-server-<time>-<pid>.log`).
fn pid_of(name: &str) -> Option<u32> {
    name.strip_prefix("acp-server-")?
        .strip_suffix(".log")?
        .rsplit('-')
        .next()?
        .parse()
        .ok()
}

#[cfg(unix)]
fn running(pid: u32) -> bool {
    // Signal 0 only asks whether the process is there.
    i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, 0) } == 0)
}

#[cfg(windows)]
fn running(pid: u32) -> bool {
    crate::win::process_alive(pid)
}

#[cfg(not(any(unix, windows)))]
fn running(_pid: u32) -> bool {
    true
}

/// The language server ports of the instance's running agents, newest first.
fn agent_ports(acp: &std::path::Path) -> Vec<u16> {
    agent_ports_with(acp, running)
}

fn agent_ports_with(acp: &std::path::Path, is_running: impl Fn(u32) -> bool) -> Vec<u16> {
    let Ok(dir) = std::fs::read_dir(acp.join("log")) else {
        return vec![];
    };
    let mut logs: Vec<(std::time::SystemTime, std::path::PathBuf, u32)> = dir
        .flatten()
        .filter_map(|e| {
            let pid = pid_of(&e.file_name().to_string_lossy())?;
            Some((e.metadata().ok()?.modified().ok()?, e.path(), pid))
        })
        .collect();
    logs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut seen = std::collections::BTreeSet::new();
    logs.into_iter()
        .filter(|(_, _, pid)| is_running(*pid))
        .filter_map(|(_, path, _)| http_port_in(&std::fs::read_to_string(path).ok()?))
        .filter(|port| seen.insert(*port))
        .take(AGENT_LOGS)
        .collect()
}

#[derive(Debug, PartialEq)]
enum AgentRead {
    Windows(Vec<ServerProviderUsageWindow>),
    Empty,
    Failed,
    NoAgent,
}

async fn read_from_ports(id: &str, ports: &[u16], http: &reqwest::Client) -> AgentRead {
    if ports.is_empty() {
        return AgentRead::NoAgent;
    }
    let mut saw_empty = false;
    let mut saw_failed = false;
    for &port in ports {
        let requested = crate::time_fmt::now_millis();
        let r = http
            .post(format!("http://127.0.0.1:{port}/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary"))
            .header("Connect-Protocol-Version", "1")
            .json(&json!({}));
        match json_of(r).await {
            Some(answer) => {
                let windows = summary_windows(&answer["response"], requested);
                if !windows.is_empty() {
                    crate::util::locked(&ASKED).insert(id.to_owned(), std::time::Instant::now());
                    crate::util::locked(&RETRY_AFTER).remove(id);
                    return AgentRead::Windows(windows);
                }
                saw_empty = true;
            }
            None => saw_failed = true,
        }
    }
    if saw_empty {
        crate::util::locked(&ASKED).insert(id.to_owned(), std::time::Instant::now());
        crate::util::locked(&RETRY_AFTER).remove(id);
        AgentRead::Empty
    } else if saw_failed {
        crate::util::locked(&RETRY_AFTER)
            .insert(id.to_owned(), std::time::Instant::now() + FAILED_RETRY);
        AgentRead::Failed
    } else {
        AgentRead::NoAgent
    }
}

/// The quota a running agent's language server reads, when one answers.
async fn read_from_agent(id: &str) -> AgentRead {
    let ports = agent_ports(&super::profile(id).acp);
    if ports.is_empty() {
        return AgentRead::NoAgent;
    }
    let Some(http) = client() else {
        return AgentRead::Failed;
    };
    read_from_ports(id, &ports, &http).await
}

fn limits_of(mut windows: Vec<ServerProviderUsageWindow>) -> ServerProviderUsageLimits {
    windows.sort_by(|a, b| {
        kind_rank(&a.kind)
            .cmp(&kind_rank(&b.kind))
            .then_with(|| a.id.cmp(&b.id))
    });
    ServerProviderUsageLimits {
        checked_at: checked_at(),
        windows: windows.into(),
        credential_fingerprint: None,
        reset_credits: None,
        external_usage: None,
        unavailable: None,
    }
}

/// Nothing to read the limits from now: no agent running.
pub const NO_AGENT: &str = "Antigravity's limits show once one of its sessions has run.";

enum ReadOutcome {
    Limits(Box<ServerProviderUsageLimits>),
    /// No agent is currently running; keep any prior reading untouched and do
    /// not record a synthetic `ProbeFailed` error.
    NoAgent,
    /// A live agent port existed but failed to answer (e.g. still starting).
    Failed,
}

/// One read of instance `id`'s limits.
async fn read(id: &str) -> ReadOutcome {
    if !super::config(id).auth_method.uses_browser() {
        // An API key or Vertex: no subscription quota.
        return ReadOutcome::Limits(Box::new(unavailable(
            ServerProviderUsageUnavailableReason::Unsupported,
            None,
        )));
    }
    match read_from_agent(id).await {
        AgentRead::Windows(windows) => ReadOutcome::Limits(Box::new(limits_of(windows))),
        AgentRead::Empty => ReadOutcome::Limits(Box::new(unavailable(
            ServerProviderUsageUnavailableReason::ProbeFailed,
            Some("Antigravity did not return usable quota information."),
        ))),
        AgentRead::Failed => ReadOutcome::Failed,
        AgentRead::NoAgent => ReadOutcome::NoAgent,
    }
}

async fn apply_read(id: &str, timeout: Duration) -> bool {
    let outcome = tokio::time::timeout(timeout, read(id))
        .await
        .unwrap_or_else(|_| {
            crate::util::locked(&RETRY_AFTER)
                .insert(id.to_owned(), std::time::Instant::now() + FAILED_RETRY);
            ReadOutcome::Failed
        });
    // An account signed out meanwhile keeps no limits of the old one.
    if super::account(id).auth.as_deref() == Some("unauthenticated") {
        return false;
    }
    match outcome {
        ReadOutcome::Limits(limits) => {
            crate::usage_limits::set(id, *limits);
            true
        }
        ReadOutcome::NoAgent => {
            // No agent is running: keep prior windows untouched. When none have
            // been read yet, record an informational `Unsupported` hint (never
            // `ProbeFailed`) so the Usage page avoids a failure card while
            // `usage_limits::stale` keeps retrying once a session runs.
            let existing = crate::usage_limits::get(id);
            if existing.as_ref().is_none_or(|l| l.windows.is_empty()) {
                let is_legacy_probe_failed = existing.as_ref().is_some_and(|l| {
                    l.unavailable.as_ref().is_some_and(|u| {
                        u.reason == ServerProviderUsageUnavailableReason::ProbeFailed
                            && u.message.as_deref() == Some(NO_AGENT)
                    })
                });
                if existing.is_none() || is_legacy_probe_failed {
                    crate::usage_limits::set(
                        id,
                        unavailable(
                            ServerProviderUsageUnavailableReason::Unsupported,
                            Some(NO_AGENT),
                        ),
                    );
                }
            }
            false
        }
        ReadOutcome::Failed => false,
    }
}

/// Reads instance `id`'s limits in the background (one read at a time, and
/// none when its agent answered less than `min_interval` ago or is in failure
/// backoff); the provider list shows them when they arrive.
pub fn refresh(id: &str, min_interval: Duration) {
    if !is_due(id, min_interval) {
        return;
    }
    let Some(guard) = ReadingGuard::acquire(id) else {
        return;
    };
    let id = id.to_owned();
    tokio::spawn(async move {
        let _guard = guard;
        let _ = apply_read(&id, READ_TIMEOUT).await;
    });
}

/// Awaits one read of instance `id`'s limits (used on explicit refresh and
/// right before tearing down a live agent). Returns `true` when limits were
/// updated.
pub async fn refresh_now(id: &str, min_interval: Duration, timeout: Duration) -> bool {
    if !is_due(id, min_interval) {
        return false;
    }
    let Some(_guard) = ReadingGuard::acquire(id) else {
        return false;
    };
    apply_read(id, timeout).await
}

/// Forgets when the instance's agent was asked (signed out: another account
/// may sign in, and its limits are read at once).
pub fn forget(id: &str) {
    crate::util::locked(&ASKED).remove(id);
    crate::util::locked(&RETRY_AFTER).remove(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_log_names_its_process_and_language_server_port() {
        // As agy 1.5.14 writes it.
        let log = "I1122 00:16:22.999676      42 server.go:1290] Language server will attempt to listen on host localhost\n\
            I1122 00:16:23.000625      42 server.go:1305] Language server listening on random port at 63363 for HTTPS (gRPC)\n\
            I1122 00:16:23.000935      42 server.go:1313] Language server listening on random port at 63364 for HTTP\n";
        assert_eq!(
            http_port_in(log),
            Some(63364),
            "the plain HTTP port, not the gRPC one"
        );
        assert_eq!(http_port_in("no server here"), None);
        assert_eq!(pid_of("acp-server-20261122_001622-9052.log"), Some(9052));
        assert_eq!(pid_of("cli-20261122.log"), None);
    }

    #[test]
    fn an_agents_quota_answer_reads_like_cloud_codes() {
        // The language server's `RetrieveUserQuotaSummary`: Cloud Code's answer under `response`.
        let answer = serde_json::json!({ "response": { "groups": [
            { "displayName": "Gemini Models", "buckets": [
                { "bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": 0.96127754, "resetTime": "2026-11-28T15:14:33Z", "description": "Used some." },
                { "bucketId": "gemini-5h", "window": "5h", "remainingFraction": 0.87736547, "resetTime": "2026-11-22T03:41:45Z", "description": "Used some." } ] },
            { "displayName": "Claude and GPT models", "buckets": [
                { "bucketId": "3p-5h", "window": "5h", "remainingFraction": 1, "resetTime": "2026-11-22T04:05:00Z" } ] } ] } });
        let w = summary_windows(&answer["response"], 0);
        assert_eq!(
            w.iter()
                .map(|w| (w.label.as_str(), w.used_percent.as_f64().map(f64::round)))
                .collect::<Vec<_>>(),
            [
                ("Gemini \u{b7} Weekly", Some(4.0)),
                ("Gemini \u{b7} 5-hour", Some(12.0)),
                ("Claude & GPT (shared) \u{b7} 5-hour", Some(0.0))
            ]
        );
    }

    #[test]
    fn quota_buckets_become_gemini_and_shared_windows() {
        let at = "2026-11-21T10:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        let summary = json!({ "groups": [{ "displayName": "Gemini", "buckets": [
            { "bucketId": "gemini-5h", "window": "5h", "remainingFraction": 0.25, "resetTime": "2026-11-21T12:00:00Z" },
            { "bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": 1.0, "resetTime": "2026-11-28T10:00:00Z" },
            { "bucketId": "3p-5h", "window": "5h", "remainingFraction": 0.5, "resetTime": "2026-11-21T11:00:00Z" },
            { "bucketId": "off", "disabled": true, "remainingFraction": 0.1 },
        ] }] });
        let w = summary_windows(&summary, at);
        let shown: Vec<(&str, &str, f64, bool)> = w
            .iter()
            .map(|w| {
                (
                    w.id.as_str(),
                    w.label.as_str(),
                    w.used_percent.as_f64().unwrap(),
                    w.resets_at.is_some(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("gemini-5h", "Gemini \u{b7} 5-hour", 75.0, true),
                ("gemini-weekly", "Gemini \u{b7} Weekly", 0.0, false),
                ("3p-5h", "Claude & GPT (shared) \u{b7} 5-hour", 50.0, true)
            ]
        );
        assert_eq!(w[0].window_duration_mins, Some(300));
    }

    #[test]
    fn the_agent_is_asked_at_most_once_an_interval() {
        let now = std::time::Instant::now();
        assert!(due(None, None, now, AFTER_TURN), "never asked");
        assert!(!due(Some(now), None, now + Duration::from_secs(59), AFTER_TURN));
        assert!(due(Some(now), None, now + AFTER_TURN, AFTER_TURN));
        assert!(
            !due(
                Some(now),
                None,
                now + Duration::from_secs(120),
                crate::providers::LIMITS_FRESH
            ),
            "the periodic read waits five minutes"
        );
        assert!(
            !due(None, Some(now + FAILED_RETRY), now + Duration::from_secs(5), AFTER_TURN),
            "short backoff after failed live-port attempt"
        );
        assert!(
            due(None, Some(now + FAILED_RETRY), now + FAILED_RETRY, AFTER_TURN),
            "retries once backoff expires"
        );
        assert!(due(Some(now), Some(now + FAILED_RETRY), now, Duration::ZERO));
    }

    #[test]
    fn dead_logs_do_not_hide_a_live_agent_port() {
        let dir = std::env::temp_dir().join(format!("domovoi-ag-ports-{}", crate::util::new_uuid()));
        let logs = dir.join("log");
        std::fs::create_dir_all(&logs).unwrap();
        let write_log = |name: &str, port: u16| {
            std::fs::write(
                logs.join(name),
                format!("I1122 00:16:23.000935 42 server.go:1313] Language server listening on random port at {port} for HTTP\n"),
            )
            .unwrap();
        };
        // Older live agent (pid 4242) + duplicate port (pid 4243)
        write_log("acp-server-20261122_000001-4242.log", 51001);
        write_log("acp-server-20261122_000002-4243.log", 51001);
        std::thread::sleep(Duration::from_millis(10));
        // More than AGENT_LOGS newer dead agent logs
        for i in 0..10u32 {
            write_log(&format!("acp-server-20261122_0010{i:02}-{}.log", 9000 + i), 52000 + i as u16);
        }
        let ports = agent_ports_with(&dir, |pid| pid == 4242 || pid == 4243);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(ports, vec![51001]);
    }

    #[test]
    fn distinct_gemini_family_group_names_are_preserved() {
        let summary = json!({ "groups": [
            { "displayName": "Gemini Models", "buckets": [
                { "bucketId": "gemini-5h", "window": "5h", "remainingFraction": 0.8 } ] },
            { "displayName": "Gemini Neon", "buckets": [
                { "bucketId": "gemini-neon-5h", "window": "5h", "remainingFraction": 0.5 } ] },
        ] });
        let labels: Vec<String> = summary_windows(&summary, 0)
            .into_iter()
            .map(|w| w.label)
            .collect();
        assert_eq!(labels, ["Gemini \u{b7} 5-hour", "Gemini Neon \u{b7} 5-hour"]);
    }

    #[tokio::test]
    async fn empty_or_failed_ports_do_not_hide_a_working_agent_or_poison_asked() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        async fn serve(body: &'static str, status: u16) -> (u16, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let task = tokio::spawn(async move {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                }
            });
            (port, task)
        }
        let http = client().unwrap();
        // Port 1 returns 200 with empty buckets; port 2 returns real quota.
        let (empty_port, t1) = serve(r#"{"response":{"groups":[]}}"#, 200).await;
        let (good_port, t2) = serve(
            r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"bucketId":"gemini-5h","window":"5h","remainingFraction":0.6}]}]}}"#,
            200,
        )
        .await;
        let id = format!("ag-test-ports-{}", crate::util::new_uuid());
        let got = read_from_ports(&id, &[empty_port, good_port], &http).await;
        let _ = (t1.await, t2.await);
        assert!(matches!(got, AgentRead::Windows(w) if w.len() == 1 && w[0].id == "gemini-5h"));
        assert!(crate::util::locked(&ASKED).contains_key(&id));
        forget(&id);

        // A failing port sets RETRY_AFTER but never stamps ASKED.
        let (fail_port, t3) = serve("{}", 503).await;
        let fail_id = format!("ag-test-fail-{}", crate::util::new_uuid());
        let got = read_from_ports(&fail_id, &[fail_port], &http).await;
        let _ = t3.await;
        assert_eq!(got, AgentRead::Failed);
        assert!(!crate::util::locked(&ASKED).contains_key(&fail_id));
        assert!(crate::util::locked(&RETRY_AFTER).contains_key(&fail_id));
        forget(&fail_id);
    }
}
