//! APNs push straight from the server (Domovoi only; t3code pushes through its
//! relay). When a thread starts needing approval, finishes or fails, every
//! registered device whose app has no socket open (closed or in the
//! background) gets an alert. The rules are `domovoi_model::typed`'s (`shell_status`, `notice`), shared with
//! the client's local notifications.
//!
//! Configure with `--apns-key <AuthKey.p8> --apns-key-id … --apns-team-id …
//! [--apns-topic com.crayen.domovoi]`, or the same fields in `<home>/push.json`. The
//! key is read from its path; it never needs to be copied anywhere.
//! Devices register through `POST /api/domovoi/push/devices` with their session.

#![expect(clippy::disallowed_types, clippy::disallowed_macros, reason = "APNs payloads and JWT parts")]

use crate::db::Db;
use crate::state::SharedState;
use crate::util::locked;
use base64::Engine;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::time_fmt::{iso_from_millis, now_millis};
use domovoi_model::typed::{
    LiveProgress, RuntimeRequestKind, SUMMARY_CHARS, ShellStatus, ThreadShell, TurnItem, UserInputQuestion, first_line_clipped, live_progress, notice, shell_status, PullRequestSeen, pull_request_notices, pull_requests_seen,
};

const PRODUCTION: &str = "https://api.push.apple.com";
const SANDBOX: &str = "https://api.sandbox.push.apple.com";
/// Apple wants provider tokens refreshed between 20 and 60 minutes. Counted
/// in wall-clock time: a monotonic clock stops while the machine sleeps, and
/// a token signed before a night's sleep is long expired after it.
const JWT_LIFETIME_MS: i64 = 40 * 60 * 1000;
/// Thread events arrive in bursts while a turn streams; statuses are checked
/// this long after the first event of a burst. A request answered within the
/// window (auto-approved, or approved on another device) is not announced.
const DEBOUNCE: Duration = Duration::from_millis(800);
/// How long nothing is sent after Apple says to slow down.
const THROTTLE_PAUSE: Duration = Duration::from_secs(60);
/// Pushes in flight at once.
const SENDS_AT_ONCE: usize = 4;
/// Alert titles are thread titles (user text): kept well inside APNs' 4 KB.
const TITLE_CHARS: usize = 120;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushConfig {
    pub key_path: Option<PathBuf>,
    pub key_id: Option<String>,
    pub team_id: Option<String>,
    pub topic: Option<String>,
    /// Send no thread titles to Apple: alerts are titled with this server's
    /// name and say only what happened.
    pub private_alerts: Option<bool>,
    /// When the server starts a Live Activity on a phone whose app is closed:
    /// `approval` (a turn starts waiting on you; the default), `always` (a
    /// turn starts) or `off`.
    pub activity_start: Option<String>,
}

/// When a Live Activity is started by a push (`activityStart`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartPolicy {
    Off,
    /// A turn starts waiting on the user.
    #[default]
    Approval,
    /// A turn starts.
    Always,
}

impl StartPolicy {
    pub fn parse(text: &str) -> Result<StartPolicy, String> {
        match text {
            "off" => Ok(StartPolicy::Off),
            "approval" => Ok(StartPolicy::Approval),
            "always" => Ok(StartPolicy::Always),
            other => Err(format!("activityStart is `off`, `approval` or `always`, not `{other}`")),
        }
    }
}

impl PushConfig {
    /// `<home>/push.json`, with command-line values taking precedence.
    pub fn load(home: &Path, cli: PushConfig) -> PushConfig {
        let file: PushConfig = std::fs::read(home.join("push.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        PushConfig {
            key_path: cli.key_path.or(file.key_path),
            key_id: cli.key_id.or(file.key_id),
            team_id: cli.team_id.or(file.team_id),
            topic: cli.topic.or(file.topic),
            private_alerts: cli.private_alerts.or(file.private_alerts),
            activity_start: cli.activity_start.or(file.activity_start),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SendError {
    /// The token is no longer valid (the app was removed): forget it.
    Gone(String),
    /// `BadDeviceToken`: no such token on this APNs host. It may belong to
    /// the other one (a sandbox token marked production, or the reverse).
    WrongHost,
    /// The provider token was refused as expired or invalid.
    ProviderToken(String),
    /// Apple asked to slow down.
    Throttled(String),
    Other(String),
}

/// What became of a push.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// Sent through the other APNs host than the device registered for;
    /// its record should say so from now on.
    SentOnOtherHost,
    /// The device is gone: forget it.
    Gone(String),
    Failed(String),
}

/// An APNs provider: token-based auth (ES256 JWT) over HTTP/2.
pub struct Apns {
    client: reqwest::Client,
    key: EcdsaKeyPair,
    rng: ring::rand::SystemRandom,
    key_id: String,
    team_id: String,
    topic: String,
    sandbox_base: String,
    production_base: String,
    pub private_alerts: bool,
    pub activity_start: StartPolicy,
    /// The provider token and when it was signed (wall-clock ms).
    jwt: Mutex<Option<(String, i64)>>,
    /// No sends before this (wall-clock ms), after Apple throttled us.
    paused_until: Mutex<i64>,
}

impl Apns {
    pub fn new(config: &PushConfig) -> Result<Option<Apns>, String> {
        let (Some(path), Some(key_id), Some(team_id)) = (&config.key_path, &config.key_id, &config.team_id) else {
            return Ok(None);
        };
        let pem = std::fs::read_to_string(path).map_err(|e| format!("APNs key {}: {e}", path.display()))?;
        let mut apns = Apns::from_pem(&pem, key_id, team_id, config.topic.as_deref().unwrap_or("com.crayen.domovoi"))?;
        apns.private_alerts = config.private_alerts.unwrap_or(false);
        apns.activity_start = config.activity_start.as_deref().map(StartPolicy::parse).transpose()?.unwrap_or_default();
        // Tests point the hosts at a mock: both at once, or each by itself.
        let both = std::env::var("DOMOVOI_APNS_URL").ok();
        if let Some(url) = std::env::var("DOMOVOI_APNS_SANDBOX_URL").ok().or_else(|| both.clone()) {
            apns.sandbox_base = url;
        }
        if let Some(url) = std::env::var("DOMOVOI_APNS_PRODUCTION_URL").ok().or(both) {
            apns.production_base = url;
        }
        Ok(Some(apns))
    }

    pub fn from_pem(pem: &str, key_id: &str, team_id: &str, topic: &str) -> Result<Apns, String> {
        let body: String = pem.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
        let der = base64::engine::general_purpose::STANDARD.decode(body).map_err(|e| format!("APNs key is not PEM: {e}"))?;
        let rng = ring::rand::SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng).map_err(|e| format!("APNs key is not a P-256 PKCS#8 key: {e}"))?;
        // reqwest's rustls backend comes without a crypto provider (see main).
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .http2_prior_knowledge()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Apns {
            client,
            key,
            rng,
            key_id: key_id.into(),
            team_id: team_id.into(),
            topic: topic.into(),
            sandbox_base: SANDBOX.into(),
            production_base: PRODUCTION.into(),
            private_alerts: false,
            activity_start: StartPolicy::default(),
            jwt: Mutex::new(None),
            paused_until: Mutex::new(0),
        })
    }

    /// The provider token, re-signed when it nears Apple's limit.
    fn jwt(&self) -> Result<String, String> {
        self.jwt_at(now_millis())
    }

    fn jwt_at(&self, now: i64) -> Result<String, String> {
        let mut cached = locked(&self.jwt);
        if let Some((token, signed)) = cached.as_ref()
            && (0..JWT_LIFETIME_MS).contains(&(now - signed))
        {
            return Ok(token.clone());
        }
        let b64 = |v: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        let header = b64(json!({ "alg": "ES256", "kid": self.key_id }).to_string().as_bytes());
        let claims = b64(json!({ "iss": self.team_id, "iat": now / 1000 }).to_string().as_bytes());
        let input = format!("{header}.{claims}");
        let signature = self.key.sign(&self.rng, input.as_bytes()).map_err(|e| format!("signing the APNs token: {e}"))?;
        let token = format!("{input}.{}", b64(signature.as_ref()));
        *cached = Some((token.clone(), now));
        Ok(token)
    }

    /// One request to one APNs host.
    async fn send(&self, device: &str, sandbox: bool, payload: &Value, collapse_id: &str) -> Result<(), SendError> {
        self.post(device, sandbox, payload, "alert", &self.topic, Some(collapse_id), 10).await
    }

    /// An update to a Live Activity, or its start (`liveactivity` pushes go
    /// to the app's topic plus `.push-type.liveactivity`). `priority` is
    /// APNs': 10 shows at once and counts against the activity's budget, 5 is
    /// sent when the phone sees fit and does not. A refused provider token is
    /// signed again once. Being told to slow down for one activity's token
    /// (`Throttled`) is the caller's to wait out: it holds up no other push.
    pub async fn send_live(&self, token: &str, sandbox: bool, payload: &Value, priority: u8) -> Result<(), SendError> {
        if now_millis() < *locked(&self.paused_until) {
            return Err(SendError::Other("paused after APNs asked to slow down".into()));
        }
        let topic = format!("{}.push-type.liveactivity", self.topic);
        let first = self.post(token, sandbox, payload, "liveactivity", &topic, None, priority).await;
        let Err(SendError::ProviderToken(reason)) = &first else { return first };
        tracing::warn!("APNs refused the provider token ({reason}); signing a new one");
        *locked(&self.jwt) = None;
        self.post(token, sandbox, payload, "liveactivity", &topic, None, priority).await
    }

    #[expect(clippy::too_many_arguments, reason = "one APNs request's headers")]
    async fn post(&self, device: &str, sandbox: bool, payload: &Value, push_type: &str, topic: &str, collapse_id: Option<&str>, priority: u8) -> Result<(), SendError> {
        let base = if sandbox { &self.sandbox_base } else { &self.production_base };
        let jwt = self.jwt().map_err(SendError::Other)?;
        let mut req = self
            .client
            .post(format!("{base}/3/device/{device}"))
            .header("authorization", format!("bearer {jwt}"))
            .header("apns-topic", topic)
            .header("apns-push-type", push_type)
            .header("apns-priority", priority.to_string());
        if let Some(id) = collapse_id {
            req = req.header("apns-collapse-id", collapse(id).as_ref());
        }
        let res = req.json(payload).send().await.map_err(|e| SendError::Other(e.to_string()))?;
        let status = res.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let reason = res.json::<Value>().await.ok().and_then(|b| b["reason"].as_str().map(str::to_owned)).unwrap_or_default();
        Err(match (status, reason.as_str()) {
            (410, _) | (400, "DeviceTokenNotForTopic") => SendError::Gone(reason),
            (400, "BadDeviceToken") => SendError::WrongHost,
            (403, "ExpiredProviderToken" | "InvalidProviderToken") => SendError::ProviderToken(reason),
            (429, _) => SendError::Throttled(reason),
            _ => SendError::Other(format!("APNs answered {status} {reason}")),
        })
    }

    /// Sends one push, recovering from what can be recovered: a refused
    /// provider token is re-signed once, and a token unknown to its host is
    /// tried on the other one before the device is given up.
    pub async fn deliver(&self, device: &str, sandbox: bool, payload: &Value, collapse_id: &str) -> Delivery {
        if now_millis() < *locked(&self.paused_until) {
            return Delivery::Failed("paused after APNs asked to slow down".into());
        }
        let mut first = self.send(device, sandbox, payload, collapse_id).await;
        if let Err(SendError::ProviderToken(reason)) = &first {
            tracing::warn!("APNs refused the provider token ({reason}); signing a new one");
            *locked(&self.jwt) = None;
            first = self.send(device, sandbox, payload, collapse_id).await;
        }
        match first {
            Ok(()) => Delivery::Sent,
            Err(SendError::WrongHost) => match self.send(device, !sandbox, payload, collapse_id).await {
                Ok(()) => Delivery::SentOnOtherHost,
                Err(SendError::WrongHost | SendError::Gone(_)) => Delivery::Gone("BadDeviceToken".into()),
                Err(e) => Delivery::Failed(describe(e)),
            },
            Err(SendError::Gone(reason)) => Delivery::Gone(reason),
            Err(SendError::Throttled(reason)) => {
                *locked(&self.paused_until) = now_millis() + THROTTLE_PAUSE.as_millis() as i64;
                Delivery::Failed(format!("APNs asked to slow down ({reason}); pausing for a minute"))
            }
            Err(e) => Delivery::Failed(describe(e)),
        }
    }
}

fn describe(e: SendError) -> String {
    match e {
        SendError::Gone(r) | SendError::ProviderToken(r) | SendError::Throttled(r) | SendError::Other(r) => r,
        SendError::WrongHost => "BadDeviceToken".into(),
    }
}

/// `apns-collapse-id` is a header of at most 64 bytes. Thread ids come from
/// clients: a long or non-ASCII one (which a header cannot carry) is stood in
/// for by a hash of it.
fn collapse(id: &str) -> std::borrow::Cow<'_, str> {
    if id.len() <= 64 && id.bytes().all(|b| b.is_ascii_graphic()) {
        id.into()
    } else {
        crate::util::sha256_hex(id.as_bytes())[..32].to_owned().into()
    }
}

fn clip_title(title: &str) -> String {
    if title.chars().count() <= TITLE_CHARS {
        return title.to_owned();
    }
    let mut out: String = title.chars().take(TITLE_CHARS - 1).collect();
    out.push('…');
    out
}

// ---- devices ----

/// Registers a device token for a session. The same token may be registered
/// by several sessions (one phone paired twice); each owns only its own row.
pub fn register(db: &Db, token: &str, environment: &str, session_hash: &str) -> rusqlite::Result<()> {
    db.with(|c| {
        c.execute(
            "INSERT INTO push_devices (token, session_hash, environment, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(token, session_hash) DO UPDATE SET environment = excluded.environment",
            params![token, session_hash, environment, iso_from_millis(now_millis())],
        )
        .map(drop)
    })
}

/// Removes a session's own registration of a token.
pub fn unregister(db: &Db, token: &str, session_hash: &str) -> rusqlite::Result<()> {
    db.with(|c| c.execute("DELETE FROM push_devices WHERE token = ?1 AND session_hash = ?2", params![token, session_hash]).map(drop))
}

/// Forgets a token Apple no longer knows, whoever registered it.
fn forget_token(db: &Db, token: &str) -> rusqlite::Result<()> {
    db.with(|c| c.execute("DELETE FROM push_devices WHERE token = ?1", params![token]).map(drop))
}

fn set_environment(db: &Db, token: &str, sandbox: bool) -> rusqlite::Result<()> {
    db.with(|c| c.execute("UPDATE push_devices SET environment = ?2 WHERE token = ?1", params![token, if sandbox { "sandbox" } else { "production" }]).map(drop))
}

/// Drops the devices and the Live Activities of revoked sessions.
pub fn forget_sessions(db: &Db, session_hashes: &[String]) -> rusqlite::Result<()> {
    {
        let mut all = locked(&LIVE);
        for entry in all.values_mut() {
            entry.tokens.retain(|t| !session_hashes.contains(&t.session));
        }
        all.retain(|_, entry| !entry.tokens.is_empty() || entry.sending);
    }
    db.with(|c| {
        for h in session_hashes {
            c.execute("DELETE FROM push_devices WHERE session_hash = ?1", params![h])?;
            c.execute("DELETE FROM push_activities WHERE session_hash = ?1", params![h])?;
        }
        Ok(())
    })
}

/// Drops devices and Live Activities whose session no longer exists (expired
/// or revoked). The answer is how many devices went.
pub fn forget_orphans(db: &Db) -> rusqlite::Result<usize> {
    const ORPHAN: &str = "session_hash NOT IN (SELECT token_hash FROM auth_sessions)";
    let (devices, activities): (usize, Vec<String>) = db.with(|c| {
        let devices = c.execute(&format!("DELETE FROM push_devices WHERE {ORPHAN}"), [])?;
        let mut st = c.prepare(&format!("DELETE FROM push_activities WHERE {ORPHAN} RETURNING token"))?;
        let tokens = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok((devices, tokens))
    })?;
    for token in activities {
        forget_activity(&token);
    }
    Ok(devices)
}

/// A device to push to: its token, the sessions that registered it, and its
/// APNs host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushDevice {
    pub token: String,
    pub sessions: Vec<String>,
    pub sandbox: bool,
}

/// Devices with at least one live session, one entry per token.
pub fn devices(db: &Db) -> rusqlite::Result<Vec<PushDevice>> {
    let now = now_millis();
    let rows: Vec<(String, String, bool)> = db.with(|c| {
        let mut st = c.prepare(
            "SELECT d.token, d.session_hash, d.environment FROM push_devices d
             JOIN auth_sessions s ON s.token_hash = d.session_hash WHERE s.expires_at_ms > ?1 ORDER BY d.token",
        )?;
        let rows = st.query_map(params![now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)? == "sandbox")))?;
        rows.collect()
    })?;
    let mut out: Vec<PushDevice> = Vec::new();
    for (token, session, sandbox) in rows {
        match out.last_mut() {
            Some(last) if last.token == token => last.sessions.push(session),
            _ => out.push(PushDevice { token, sessions: vec![session], sandbox }),
        }
    }
    Ok(out)
}

pub fn device_count(db: &Db) -> usize {
    devices(db).map(|d| d.len()).unwrap_or(0)
}

pub fn valid_token(token: &str) -> bool {
    (32..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---- the notifier ----

/// The alert for a thread that needs the user. `badge` is how many threads
/// wait for an approval. `content-available` gives the app a moment in the
/// background, in which it brings its widgets up to date.
pub fn payload(environment_id: &str, thread_id: &str, title: &str, body: &str, badge: usize) -> Value {
    json!({
        "aps": { "alert": { "title": clip_title(title), "body": body }, "sound": "default", "thread-id": collapse(thread_id), "badge": badge, "content-available": 1 },
        "environmentId": environment_id,
        "threadId": thread_id,
    })
}

// ---- Live Activities ----

/// Where a thread's Live Activity gets its updates, and whose it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityToken {
    pub token: String,
    pub sandbox: bool,
    /// The session that registered it (its hash).
    pub session: String,
}

/// What a thread's activities are to be sent, decided at `at` (wall-clock ms).
#[derive(Clone, Debug, PartialEq)]
struct Pending {
    live: LiveState,
    priority: u8,
    alert: bool,
    at: i64,
}

/// A thread's Live Activities: their tokens, what they show and what they
/// are about to. One task at a time sends to them ([`send_pending`]), so
/// updates reach Apple in order and what failed is sent again.
#[derive(Default)]
struct ThreadLive {
    tokens: Vec<ActivityToken>,
    desired: Option<Pending>,
    /// What they were last sent, and when.
    sent: Option<(LiveState, i64)>,
    sending: bool,
    /// The last push's `timestamp` (s). Each is later than the one before:
    /// a phone keeps the older of two that say the same second.
    stamp: i64,
}

/// Every thread's activities. The tokens are also in the database
/// (`push_activities`), so a restart of the server does not lose them.
static LIVE: std::sync::LazyLock<Mutex<HashMap<String, ThreadLive>>> = std::sync::LazyLock::new(Default::default);

/// The push-to-start tokens a thread's turn under way was already started on.
static STARTED: std::sync::LazyLock<Mutex<HashMap<String, HashSet<String>>>> = std::sync::LazyLock::new(Default::default);

/// Threads whose activities changed outside the event stream (a token was
/// registered), for the notifier to look at.
static NUDGED: std::sync::LazyLock<Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);
static NUDGE: std::sync::LazyLock<tokio::sync::Notify> = std::sync::LazyLock::new(tokio::sync::Notify::new);

/// The most activities one thread is pushed to (the oldest go first).
const TOKENS_PER_THREAD: usize = 8;
/// An activity lives eight hours and lingers four on the Lock Screen: tokens
/// older than this are no one's.
const ACTIVITY_TOKEN_LIFE_MS: i64 = 12 * 60 * 60 * 1000;

/// Registers a Live Activity's token for a session: a thread's activity, or
/// (with an empty `thread_id`) the token that starts activities on that
/// device, of which a session has one.
pub fn register_activity(db: &Db, thread_id: &str, token: &str, sandbox: bool, session_hash: &str) -> rusqlite::Result<()> {
    let environment = if sandbox { "sandbox" } else { "production" };
    db.with(|c| {
        if thread_id.is_empty() {
            c.execute("DELETE FROM push_activities WHERE thread_id = '' AND session_hash = ?1 AND token != ?2", params![session_hash, token])?;
        }
        c.execute(
            "INSERT INTO push_activities (token, thread_id, session_hash, environment, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(token) DO UPDATE SET thread_id = excluded.thread_id, session_hash = excluded.session_hash, environment = excluded.environment",
            params![token, thread_id, session_hash, environment, iso_from_millis(now_millis())],
        )
        .map(drop)
    })?;
    if !thread_id.is_empty() {
        for dropped in remember_activity(thread_id, ActivityToken { token: token.to_owned(), sandbox, session: session_hash.to_owned() }) {
            let _ = db.with(|c| c.execute("DELETE FROM push_activities WHERE token = ?1", params![dropped]));
        }
        locked(&NUDGED).insert(thread_id.to_owned());
        NUDGE.notify_one();
    }
    Ok(())
}

/// Keeps a thread's activity token in memory. The answer is the tokens it
/// took the place of (more than [`TOKENS_PER_THREAD`]).
fn remember_activity(thread_id: &str, token: ActivityToken) -> Vec<String> {
    let mut all = locked(&LIVE);
    let entry = all.entry(thread_id.to_owned()).or_default();
    entry.tokens.retain(|t| t.token != token.token);
    entry.tokens.push(token);
    let over = entry.tokens.len().saturating_sub(TOKENS_PER_THREAD);
    // A new activity has seen only what the app put in it: the next look at
    // the thread sends it everything.
    entry.sent = None;
    entry.tokens.drain(..over).map(|t| t.token).collect()
}

/// Removes a session's own registration of an activity's token.
pub fn unregister_activity(db: &Db, token: &str, session_hash: &str) -> rusqlite::Result<()> {
    let removed = db.with(|c| c.execute("DELETE FROM push_activities WHERE token = ?1 AND session_hash = ?2", params![token, session_hash]))?;
    if removed > 0 {
        forget_activity(token);
    }
    Ok(())
}

/// Forgets an activity's token Apple no longer knows, whoever registered it.
fn drop_activity(db: &Db, token: &str) {
    let _ = db.with(|c| c.execute("DELETE FROM push_activities WHERE token = ?1", params![token]));
    forget_activity(token);
}

fn forget_activity(token: &str) {
    let mut all = locked(&LIVE);
    for entry in all.values_mut() {
        entry.tokens.retain(|t| t.token != token);
    }
    all.retain(|_, entry| !entry.tokens.is_empty() || entry.sending);
}

fn activity_tokens(thread_id: &str) -> Vec<ActivityToken> {
    locked(&LIVE).get(thread_id).map(|entry| entry.tokens.clone()).unwrap_or_default()
}

/// Reads the activities' tokens kept from before a restart (those of live
/// sessions; old ones are dropped). The answer is their threads.
pub fn load_activities(db: &Db) -> rusqlite::Result<Vec<String>> {
    let now = now_millis();
    let rows: Vec<(String, String, String, bool)> = db.with(|c| {
        c.execute("DELETE FROM push_activities WHERE thread_id != '' AND created_at < ?1", params![iso_from_millis(now - ACTIVITY_TOKEN_LIFE_MS)])?;
        let mut st = c.prepare(
            "SELECT a.thread_id, a.token, a.session_hash, a.environment FROM push_activities a
             JOIN auth_sessions s ON s.token_hash = a.session_hash WHERE a.thread_id != '' AND s.expires_at_ms > ?1 ORDER BY a.created_at",
        )?;
        let rows = st.query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)? == "sandbox")))?;
        rows.collect()
    })?;
    let mut threads = Vec::new();
    for (thread_id, token, session, sandbox) in rows {
        remember_activity(&thread_id, ActivityToken { token, sandbox, session });
        if !threads.contains(&thread_id) {
            threads.push(thread_id);
        }
    }
    Ok(threads)
}

/// The tokens that start a Live Activity, of live sessions.
pub fn start_tokens(db: &Db) -> rusqlite::Result<Vec<ActivityToken>> {
    db.with(|c| {
        let mut st = c.prepare(
            "SELECT a.token, a.session_hash, a.environment FROM push_activities a
             JOIN auth_sessions s ON s.token_hash = a.session_hash WHERE a.thread_id = '' AND s.expires_at_ms > ?1 ORDER BY a.token",
        )?;
        let rows = st.query_map(params![now_millis()], |r| Ok(ActivityToken { token: r.get(0)?, session: r.get(1)?, sandbox: r.get::<_, String>(2)? == "sandbox" }))?;
        rows.collect()
    })
}

/// How long a finished activity stays on the Lock Screen.
const ACTIVITY_LINGER_S: i64 = 15 * 60;
/// When an activity no one has updated for this long says it may be out of date.
const ACTIVITY_STALE_S: i64 = 15 * 60;
/// An activity with nothing new to show is sent what it shows again this
/// often, which moves its stale date on: a long step is not out of date.
const HEARTBEAT_MS: i64 = 5 * 60 * 1000;
/// Progress alone (a new step, a task done) is pushed at most this often per
/// thread; a change of status goes at once.
const PROGRESS_INTERVAL_MS: i64 = 15_000;
/// Waits between tries of a push that failed (the last one repeats).
const RETRY_AFTER_S: [u64; 5] = [2, 5, 15, 30, 60];
/// An update that still fails after this long is given up: the next change
/// is sent in its place.
const UPDATE_GIVEN_UP_MS: i64 = 10 * 60 * 1000;
/// Answers a question's activity offers as buttons, at most.
const OPTIONS_SHOWN: usize = 3;
/// The most of an answer's label shown on its button.
const OPTION_CHARS: usize = 28;
/// An answer longer than this is not sent to the phone (and so not offered).
const OPTION_VALUE_CHARS: usize = 120;

/// What a thread's Live Activity shows: the app's
/// `AgentActivityAttributes.ContentState`, key for key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveState {
    /// `working` | `approval` | `completed` | `failed` | `interrupted` | `idle`.
    pub status: &'static str,
    /// What an approval or a question asks, or how the turn ended.
    pub detail: String,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    /// While waiting on the user: `approval` (answerable from the activity) or `question`.
    pub request: Option<&'static str>,
    /// The request waited on, which an answer from the activity names.
    pub request_id: Option<String>,
    /// A question with a few answers to pick from: its id.
    pub question_id: Option<String>,
    /// Those answers: what each button says, and the value it answers with.
    pub options: Vec<(String, String)>,
    pub progress: LiveProgress,
    /// Why the turn failed.
    pub error: Option<String>,
}

impl LiveState {
    pub fn ended(&self) -> bool {
        !matches!(self.status, "working" | "approval")
    }

    /// What it says with alerts private: what kind of thing happens, how far
    /// it got, never what it is about.
    fn private(mut self) -> LiveState {
        self.progress.action = None;
        self.progress.summary = None;
        if let Some(tasks) = self.progress.tasks.as_mut() {
            tasks.current.clear();
        }
        self.error = None;
        // What a question offers says what it is about.
        self.question_id = None;
        self.options.clear();
        self
    }

    /// How much this state matters among a phone's activities (the Dynamic
    /// Island shows the highest): waiting on the user first.
    fn relevance(&self) -> u8 {
        match self.status {
            "approval" => 100,
            "working" => 50,
            _ => 25,
        }
    }
}

/// A Live Activity update; the activity ends with the thread's turn. `alert`
/// lights the phone up (the turn has just started waiting on the user).
pub fn activity_payload(live: &LiveState, now_ms: i64, alert: bool) -> Value {
    let ended = live.ended();
    let mut state = json!({ "status": live.status, "detail": live.detail, "startedAtMs": live.started_ms as f64 });
    let mut put = |key: &str, value: Value| state[key] = value;
    if let Some(at) = live.ended_ms {
        put("endedAtMs", json!(at as f64));
    }
    if let Some(request) = live.request {
        put("request", json!(request));
    }
    if let Some(id) = &live.request_id {
        put("requestId", json!(id));
    }
    if let Some(id) = live.question_id.as_ref().filter(|_| !live.options.is_empty()) {
        put("questionId", json!(id));
        put("options", live.options.iter().map(|(label, _)| json!(label)).collect());
        put("optionValues", live.options.iter().map(|(_, value)| json!(value)).collect());
    }
    if let Some(kind) = live.progress.action_kind {
        put("actionKind", json!(kind));
    }
    if let Some(action) = &live.progress.action {
        put("action", json!(action));
    }
    if let Some(tasks) = &live.progress.tasks {
        put("tasksDone", json!(tasks.done));
        put("tasksTotal", json!(tasks.total));
        if !tasks.current.is_empty() {
            put("taskCurrent", json!(tasks.current));
        }
    }
    if let Some(summary) = &live.progress.summary {
        put("summary", json!(summary));
    }
    if let Some(error) = &live.error {
        put("error", json!(error));
    }
    let mut aps = json!({
        "timestamp": now_ms / 1000,
        "event": if ended { "end" } else { "update" },
        "content-state": state,
        "relevance-score": live.relevance(),
    });
    if ended {
        aps["dismissal-date"] = json!(now_ms / 1000 + ACTIVITY_LINGER_S);
    } else {
        aps["stale-date"] = json!(now_ms / 1000 + ACTIVITY_STALE_S);
    }
    if alert && live.status == "approval" {
        let title = if live.request == Some("question") { "Needs your answer" } else { "Needs your approval" };
        aps["alert"] = json!({ "title": title, "body": live.detail });
    }
    json!({ "aps": aps })
}

/// The push that starts a Live Activity on a phone whose app is closed: the
/// thread (the app's `AgentActivityAttributes`, key for key), what it shows
/// first, and the alert a start must carry (with a sound only when the turn
/// waits on the user). `input-push-token` asks the phone for the token the
/// activity's updates go to, which the app then registers.
pub fn start_payload(live: &LiveState, attributes: Value, now_ms: i64, title: &str, body: &str) -> Value {
    let mut payload = activity_payload(live, now_ms, false);
    let aps = &mut payload["aps"];
    aps["event"] = json!("start");
    aps["attributes-type"] = json!("AgentActivityAttributes");
    aps["attributes"] = attributes;
    aps["input-push-token"] = json!(1);
    aps["alert"] = json!({ "title": title, "body": body });
    if live.status == "approval" {
        aps["alert"]["sound"] = json!("default");
    }
    payload
}

/// Whether an activity gets `next` now (and at which APNs priority), later
/// (in this many ms), or not at all, given what it was last sent and when.
#[derive(Debug, PartialEq, Eq)]
pub enum NextPush {
    Now(u8),
    Later(i64),
    Skip,
}

pub fn next_push(last: Option<&(LiveState, i64)>, next: &LiveState, now_ms: i64) -> NextPush {
    let Some((prev, at)) = last else {
        return NextPush::Now(if next.status == "working" { 5 } else { 10 });
    };
    if prev.status != next.status {
        // Waiting on the user, or the end: shown at once. Back to work: no hurry.
        return NextPush::Now(if next.status == "working" { 5 } else { 10 });
    }
    if prev == next {
        return NextPush::Skip;
    }
    let wait = at + PROGRESS_INTERVAL_MS - now_ms;
    if wait > 0 { NextPush::Later(wait) } else { NextPush::Now(5) }
}

/// The most of a request's prompt an approval alert shows.
const PROMPT_CHARS: usize = 160;

/// An approval the user can answer from the alert (Allow / Decline in the
/// app's `APPROVAL` category): its request id rides along, and the body says
/// what is asked unless alerts are private.
pub fn approval_payload(mut base: Value, request_id: &str, prompt: Option<&str>) -> Value {
    base["aps"]["category"] = json!("APPROVAL");
    base["requestId"] = json!(request_id);
    if let Some(prompt) = prompt.map(str::trim).filter(|p| !p.is_empty()) {
        let short: String = prompt.chars().take(PROMPT_CHARS).collect();
        let short = if short.len() < prompt.len() { format!("{}…", short.trim_end()) } else { short };
        let body = base["aps"]["alert"]["body"].as_str().unwrap_or_default().to_owned();
        base["aps"]["alert"]["body"] = json!(format!("{body}: {short}"));
    }
    base
}

/// A question with one free-text answer, which the alert can take as a
/// typed reply (the app's `QUESTION` category): request and question ids
/// ride along, and the body is the question unless alerts are private.
pub fn question_payload(mut base: Value, request_id: &str, question_id: &str, question: Option<&str>) -> Value {
    base["aps"]["category"] = json!("QUESTION");
    base["requestId"] = json!(request_id);
    base["questionId"] = json!(question_id);
    if let Some(question) = question.map(str::trim).filter(|q| !q.is_empty()) {
        let short: String = question.chars().take(PROMPT_CHARS).collect();
        let short = if short.len() < question.len() { format!("{}…", short.trim_end()) } else { short };
        base["aps"]["alert"]["body"] = json!(short);
    }
    base
}

/// Watches thread events and pushes status changes to closed apps.
pub fn spawn(state: SharedState, apns: Apns) {
    tokio::spawn(async move {
        let apns = Arc::new(apns);
        let sends = Arc::new(tokio::sync::Semaphore::new(SENDS_AT_ONCE));
        let mut events = state.store.subscribe();
        let (mut statuses, mut pull_requests) = {
            let state = state.clone();
            tokio::task::spawn_blocking(move || seed(&state)).await.unwrap_or_default()
        };
        let mut dirty: HashSet<String> = HashSet::new();
        // When the current burst of events is looked at; `None` when idle.
        let mut due: Option<tokio::time::Instant> = None;
        // Activities kept from before a restart: their threads are looked at
        // now, so one whose turn ended meanwhile says so.
        match load_activities(&state.store.db()) {
            Ok(threads) if !threads.is_empty() => {
                dirty.extend(threads);
                due = Some(tokio::time::Instant::now() + DEBOUNCE);
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("reading the Live Activities kept: {e}"),
        }
        // Threads whose activity progress was held back, and when to send it.
        let mut held: HashMap<String, tokio::time::Instant> = HashMap::new();
        loop {
            let next = due.into_iter().chain(held.values().copied()).min();
            let wait = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = state.shutdown.cancelled() => return,
                event = events.recv() => match event {
                    Ok(e) if e.aggregate_kind == "thread" => {
                        dirty.insert(e.aggregate_id.clone());
                        due.get_or_insert_with(|| tokio::time::Instant::now() + DEBOUNCE);
                    }
                    Ok(_) => {}
                    // Events were missed: look at every thread, and announce
                    // what changed meanwhile like any other change.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        dirty.extend(statuses.keys().cloned());
                        dirty.extend(thread_ids(&state));
                        due.get_or_insert_with(|| tokio::time::Instant::now() + DEBOUNCE);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                // An activity was registered: it is sent what its thread does.
                () = NUDGE.notified() => {
                    dirty.extend(std::mem::take(&mut *locked(&NUDGED)));
                    due.get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_millis(50));
                }
                () = wait => {
                    let now = tokio::time::Instant::now();
                    let mut look = HashSet::new();
                    if due.is_some_and(|at| at <= now) {
                        due = None;
                        look = std::mem::take(&mut dirty);
                    }
                    held.retain(|thread_id, at| {
                        let ready = *at <= now;
                        if ready {
                            look.insert(thread_id.clone());
                        }
                        !ready
                    });
                    for thread_id in look {
                        check_pull_requests(&state, &apns, &sends, &mut pull_requests, &statuses, &thread_id);
                        if let Some(later) = check(&state, &apns, &sends, &mut statuses, &thread_id) {
                            held.insert(thread_id, now + later);
                        }
                    }
                }
            }
        }
    });
}

/// Brings the thread's Live Activities up to date, ending them when its turn
/// is over. Progress is held back to one push per [`PROGRESS_INTERVAL_MS`],
/// and an activity with nothing new is sent again every [`HEARTBEAT_MS`];
/// the answer is when to look again.
fn update_activities(state: &SharedState, apns: &Arc<Apns>, shell: &ThreadShell, thread_id: &str, status: ShellStatus) -> Option<Duration> {
    let now = now_millis();
    // What the activities show, or are about to.
    let shown = {
        let all = locked(&LIVE);
        let entry = all.get(thread_id).filter(|entry| !entry.tokens.is_empty())?;
        entry.desired.as_ref().map(|p| (p.live.clone(), p.at)).or_else(|| entry.sent.clone())
    };
    // Within the interval with the same status, nothing new can go yet: the
    // thread's items are not even read.
    if let Some((prev, at)) = &shown
        && prev.status == status.as_str()
        && now - at < PROGRESS_INTERVAL_MS
    {
        return Some(Duration::from_millis((at + PROGRESS_INTERVAL_MS - now) as u64));
    }
    let live = live_state(state, shell, thread_id, status, shown.as_ref().map(|(l, _)| l), now, apns.private_alerts);
    let priority = match next_push(shown.as_ref(), &live, now) {
        NextPush::Now(priority) => priority,
        NextPush::Later(ms) => return Some(Duration::from_millis(ms as u64)),
        NextPush::Skip if live.ended() => return None,
        NextPush::Skip => {
            let wait = shown.as_ref().map_or(0, |(_, at)| at + HEARTBEAT_MS - now);
            if wait > 0 {
                return Some(Duration::from_millis(wait as u64));
            }
            5
        }
    };
    // Only a move into waiting lights the phone up: an activity registered
    // while the app was open has nothing to tell it.
    let alert = shown.as_ref().is_some_and(|(prev, _)| prev.status != live.status);
    let ended = live.ended();
    queue_live(apns, &state.store.db(), thread_id, live, priority, alert, now);
    (!ended).then_some(Duration::from_millis(HEARTBEAT_MS as u64))
}

/// The thread is gone (deleted): its activities end, saying so.
fn end_removed(state: &SharedState, apns: &Arc<Apns>, thread_id: &str) {
    locked(&STARTED).remove(thread_id);
    let now = now_millis();
    let started = {
        let all = locked(&LIVE);
        let Some(entry) = all.get(thread_id).filter(|entry| !entry.tokens.is_empty()) else { return };
        entry.sent.as_ref().map_or(now, |(live, _)| live.started_ms)
    };
    let live = LiveState { status: "idle", detail: "No longer in the list".into(), started_ms: started, ended_ms: Some(now), ..LiveState::default() };
    queue_live(apns, &state.store.db(), thread_id, live, 10, false, now);
}

/// Sets what the thread's activities are to show, and starts the task that
/// sends it unless one is at work (which then sends this instead of what it
/// had: only the newest state matters).
fn queue_live(apns: &Arc<Apns>, db: &Db, thread_id: &str, live: LiveState, priority: u8, alert: bool, now: i64) {
    let mut all = locked(&LIVE);
    let Some(entry) = all.get_mut(thread_id) else { return };
    entry.desired = Some(Pending { live, priority, alert, at: now });
    if !std::mem::replace(&mut entry.sending, true) {
        tokio::spawn(send_pending(apns.clone(), db.clone(), thread_id.to_owned()));
    }
}

/// Sends a thread's activities what they are to show until they show it: one
/// push at a time, so they arrive in order; a push that failed is tried
/// again (what the activities show is only recorded once Apple took it), and
/// an end keeps being tried for as long as the activity would linger.
async fn send_pending(apns: Arc<Apns>, db: Db, thread_id: String) {
    // What is being tried, since when, and how often it failed.
    let mut trying: Option<(Pending, i64, usize)> = None;
    loop {
        let (tokens, pending, stamp) = {
            let mut all = locked(&LIVE);
            let Some(entry) = all.get_mut(&thread_id) else { return };
            let (Some(pending), false) = (entry.desired.clone(), entry.tokens.is_empty()) else {
                entry.desired = None;
                entry.sending = false;
                if entry.tokens.is_empty() {
                    all.remove(&thread_id);
                }
                return;
            };
            entry.stamp = (now_millis() / 1000).max(entry.stamp + 1);
            (entry.tokens.clone(), pending, entry.stamp)
        };
        let now = now_millis();
        if trying.as_ref().is_none_or(|(tried, _, _)| *tried != pending) {
            trying = Some((pending.clone(), now, 0));
        }
        let mut payload = activity_payload(&pending.live, now, pending.alert);
        payload["aps"]["timestamp"] = json!(stamp);
        // Whether a token is still owed this push, and Apple asked to slow down.
        let (mut owed, mut throttled) = (false, false);
        for t in &tokens {
            match apns.send_live(&t.token, t.sandbox, &payload, pending.priority).await {
                Ok(()) => tracing::info!(thread = %thread_id, priority = pending.priority, status = pending.live.status, "live activity updated"),
                // The activity is over (or its token was never this host's).
                Err(e @ (SendError::Gone(_) | SendError::WrongHost)) => {
                    tracing::info!(thread = %thread_id, "live activity token dropped ({})", describe(e));
                    drop_activity(&db, &t.token);
                }
                Err(e) => {
                    throttled |= matches!(e, SendError::Throttled(_));
                    owed = true;
                    tracing::warn!(thread = %thread_id, "live activity update failed: {}", describe(e));
                }
            }
        }
        let ended = pending.live.ended();
        let (since, failures) = trying.as_mut().map_or((now, 0), |(_, since, failures)| {
            *failures += 1;
            (*since, *failures)
        });
        let given_up = owed && now_millis() - since > if ended { ACTIVITY_LINGER_S * 1000 } else { UPDATE_GIVEN_UP_MS };
        if owed && !given_up {
            let wait = if throttled { THROTTLE_PAUSE } else { Duration::from_secs(RETRY_AFTER_S[(failures - 1).min(RETRY_AFTER_S.len() - 1)]) };
            tokio::time::sleep(wait).await;
            continue;
        }
        let over = {
            let mut all = locked(&LIVE);
            let Some(entry) = all.get_mut(&thread_id) else { return };
            if !owed {
                entry.sent = Some((pending.live.clone(), now));
            }
            let newest = entry.desired.as_ref() == Some(&pending);
            if newest {
                entry.desired = None;
            }
            // The activities are over, and their tokens with them.
            if ended && newest {
                all.remove(&thread_id).map(|entry| entry.tokens)
            } else {
                None
            }
        };
        if let Some(tokens) = over {
            if given_up {
                tracing::warn!(thread = %thread_id, "the end of a live activity could not be sent");
            }
            for t in tokens {
                let _ = db.with(|c| c.execute("DELETE FROM push_activities WHERE token = ?1", params![t.token]));
            }
            return;
        }
    }
}

/// Starts a Live Activity for the thread on the phones that have none for it
/// and whose app is closed, when the turn starts waiting on the user (or
/// starts at all: [`StartPolicy`]); at most once per phone and turn, so an
/// activity swiped away stays away. The answer is the sessions it went to:
/// their start carries the alert.
fn start_activities(state: &SharedState, apns: &Arc<Apns>, shell: &ThreadShell, thread_id: &str, previous: ShellStatus, status: ShellStatus) -> HashSet<String> {
    let under_way = |s: ShellStatus| matches!(s, ShellStatus::Working | ShellStatus::Approval);
    if !under_way(status) {
        locked(&STARTED).remove(thread_id);
        return HashSet::new();
    }
    let asks = status == ShellStatus::Approval && previous != ShellStatus::Approval;
    let wanted = match apns.activity_start {
        StartPolicy::Off => false,
        StartPolicy::Approval => asks,
        StartPolicy::Always => asks || !under_way(previous),
    };
    if !wanted {
        return HashSet::new();
    }
    let db = state.store.db();
    let have: HashSet<String> = activity_tokens(thread_id).into_iter().map(|t| t.session).collect();
    let targets: Vec<ActivityToken> = {
        let starts = start_tokens(&db).unwrap_or_default();
        let mut started = locked(&STARTED);
        let done = started.entry(thread_id.to_owned()).or_default();
        starts.into_iter().filter(|t| !have.contains(&t.session) && !state.connections.is_live(&t.session) && done.insert(t.token.clone())).collect()
    };
    if targets.is_empty() {
        return HashSet::new();
    }
    let now = now_millis();
    let private = apns.private_alerts;
    let live = live_state(state, shell, thread_id, status, None, now, private);
    // What goes through Apple says no more than an alert would.
    let title = if private { state.environment.label.clone() } else { clip_title(&shell.title) };
    let mut attributes = json!({ "threadId": thread_id, "title": title, "project": "", "serverId": state.environment.environment_id });
    if !private {
        attributes["project"] = json!(state.store.get_project(shell.project_id.as_str()).ok().flatten().map(|p| clip_title(&p.title)).unwrap_or_default());
        if let Some(branch) = shell.branch.as_deref().filter(|b| !b.is_empty()) {
            attributes["branch"] = json!(clip_title(branch));
        }
    }
    let body = if status == ShellStatus::Approval { live.detail.clone() } else { "Working".to_owned() };
    let payload = Arc::new(start_payload(&live, attributes, now, &title, &body));
    let sessions = targets.iter().map(|t| t.session.clone()).collect();
    for t in targets {
        let (apns, db, payload, thread_id) = (apns.clone(), db.clone(), payload.clone(), thread_id.to_owned());
        tokio::spawn(async move {
            match apns.send_live(&t.token, t.sandbox, &payload, 10).await {
                Ok(()) => tracing::info!(thread = %thread_id, "live activity started"),
                Err(e @ (SendError::Gone(_) | SendError::WrongHost)) => {
                    tracing::info!("live activity start token dropped ({})", describe(e));
                    drop_activity(&db, &t.token);
                }
                Err(e) => {
                    tracing::warn!(thread = %thread_id, "live activity start failed: {}", describe(e));
                    // The turn's next reason to start one tries this phone again.
                    if let Some(done) = locked(&STARTED).get_mut(&thread_id) {
                        done.remove(&t.token);
                    }
                }
            }
        });
    }
    sessions
}

/// What the thread's activity should show now. `last` is what it was last
/// sent, whose start time stands in when the thread has none; `private`
/// leaves out what the thread is about.
fn live_state(state: &SharedState, shell: &ThreadShell, thread_id: &str, status: ShellStatus, last: Option<&LiveState>, now: i64, private: bool) -> LiveState {
    let at = |t: &Option<Option<domovoi_model::typed::Timestamp>>| t.as_ref().and_then(Option::as_ref).and_then(|at| crate::time_fmt::millis_from_iso(at.as_str()));
    let started = at(&shell.activity_run_started_at).or_else(|| at(&shell.latest_run_started_at)).or(last.map(|l| l.started_ms)).unwrap_or(now);
    let pending = shell.pending_runtime_request.as_ref().filter(|_| status == ShellStatus::Approval);
    let question = pending.is_some_and(|p| p.kind == RuntimeRequestKind::UserInput);
    let items = state.store.records::<TurnItem>(thread_id).unwrap_or_default();
    let asked = pending.and_then(|p| items.iter().find(|item| request_of(item) == Some(p.id.as_str())));
    let detail = match status {
        ShellStatus::Approval => {
            let text = asked.and_then(|item| match &**item {
                TurnItem::ApprovalRequest(a) => a.prompt.as_deref().or(a.reason.as_deref()).and_then(|p| first_line_clipped(p, SUMMARY_CHARS)),
                TurnItem::UserInputRequest(q) => q.questions.first().and_then(|q| first_line_clipped(&q.question, SUMMARY_CHARS)),
                _ => None,
            });
            let fallback = if question { "Needs your answer" } else { "Needs your approval" };
            if private { fallback.into() } else { text.unwrap_or_else(|| fallback.into()) }
        }
        ShellStatus::Working => String::new(),
        ShellStatus::Failed => "Failed".into(),
        ShellStatus::Interrupted => "Stopped".into(),
        _ => "Finished".into(),
    };
    let ended = !matches!(status, ShellStatus::Working | ShellStatus::Approval);
    let run = shell.active_run_id.as_ref().or(shell.latest_run_id.as_ref());
    let mut progress = live_progress(items.iter().map(|item| &**item), run);
    if !(ended && status == ShellStatus::Completed) {
        progress.summary = None;
    }
    let error = (status == ShellStatus::Failed)
        .then(|| shell.last_error.as_ref().and_then(Option::as_deref).and_then(|e| first_line_clipped(e, SUMMARY_CHARS)))
        .flatten();
    // A question with a few answers to pick one from is answered with buttons.
    let (question_id, options) = asked
        .and_then(|item| match &**item {
            TurnItem::UserInputRequest(q) => offered(&q.questions),
            _ => None,
        })
        .map_or((None, Vec::new()), |(id, options)| (Some(id), options));
    let live = LiveState {
        status: status.as_str(),
        detail,
        started_ms: started,
        ended_ms: ended.then(|| at(&shell.latest_run_completed_at).unwrap_or(now)),
        request: pending.map(|_| if question { "question" } else { "approval" }),
        request_id: pending.map(|p| p.id.as_str().to_owned()),
        question_id,
        options,
        progress,
        error,
    };
    if private { live.private() } else { live }
}

/// The one question's id and its answers (label, value), when it is a pick of
/// one among a few short ones: what an activity can offer as buttons.
fn offered(questions: &[UserInputQuestion]) -> Option<(String, Vec<(String, String)>)> {
    let [q] = questions else { return None };
    if q.multi_select == Some(true) || !(2..=OPTIONS_SHOWN).contains(&q.options.len()) {
        return None;
    }
    let options: Vec<(String, String)> = q.options.iter().map(|o| (domovoi_model::typed::clip_chars(&o.label, OPTION_CHARS), o.value.clone().unwrap_or_else(|| o.label.clone()))).collect();
    options.iter().all(|(label, value)| !label.is_empty() && value.chars().count() <= OPTION_VALUE_CHARS).then(|| (q.id.clone(), options))
}

/// The request a turn item asks the user to answer.
fn request_of(item: &TurnItem) -> Option<&str> {
    match item {
        TurnItem::ApprovalRequest(asked) => Some(asked.request_id.as_str()),
        TurnItem::UserInputRequest(asked) => Some(asked.request_id.as_str()),
        _ => None,
    }
}

/// What an approval asks ("cargo test"), from its turn item.
fn request_prompt(state: &SharedState, thread_id: &str, request_id: &str) -> Option<String> {
    match &*request_item(state, thread_id, request_id)? {
        TurnItem::ApprovalRequest(asked) => asked.prompt.clone(),
        _ => None,
    }
}

/// The turn item that shows the request `request_id`: an approval, or questions.
fn request_item(state: &SharedState, thread_id: &str, request_id: &str) -> Option<Arc<TurnItem>> {
    let items = state.store.records::<TurnItem>(thread_id).ok()?;
    items.into_iter().find(|item| request_of(item) == Some(request_id))
}

/// A pending question answered by typing: exactly one question, without
/// options. Its id and text.
pub(crate) fn free_text_question(state: &SharedState, thread_id: &str, request_id: &str) -> Option<(String, String)> {
    match &*request_item(state, thread_id, request_id)? {
        TurnItem::UserInputRequest(asked) => only_free_text(&asked.questions),
        _ => None,
    }
}

fn only_free_text(questions: &[UserInputQuestion]) -> Option<(String, String)> {
    let [q] = questions else { return None };
    if !q.options.is_empty() {
        return None;
    }
    Some((q.id.clone(), q.question.clone()))
}

fn thread_ids(state: &SharedState) -> Vec<String> {
    state.store.thread_ids().unwrap_or_default().into_iter().map(|(id, _)| id).collect()
}

/// What every thread shows as the notifier starts: its status and its pull requests.
fn seed(state: &SharedState) -> (HashMap<String, ShellStatus>, HashMap<String, Vec<PullRequestSeen>>) {
    let (mut statuses, mut pull_requests) = (HashMap::new(), HashMap::new());
    for id in thread_ids(state) {
        if let Ok(Some(shell)) = crate::orchestration::projection::thread_shell(&state.store, &id) {
            pull_requests.insert(id.clone(), pull_requests_seen(&shell));
            statuses.insert(id, shell_status(&shell));
        }
    }
    (statuses, pull_requests)
}

/// Compares what a thread's pull requests show with what they last showed
/// and pushes what happened to them (checks failed, a review arrived, a
/// merge) to every device whose app is closed.
fn check_pull_requests(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    seen: &mut HashMap<String, Vec<PullRequestSeen>>,
    statuses: &HashMap<String, ShellStatus>,
    thread_id: &str,
) {
    let Ok(Some(shell)) = crate::orchestration::projection::thread_shell(&state.store, thread_id) else { return };
    let now = pull_requests_seen(&shell);
    let before = seen.insert(thread_id.to_owned(), now.clone()).unwrap_or_default();
    let title = if apns.private_alerts { state.environment.label.clone() } else { shell.title.clone() };
    let waiting = statuses.values().filter(|s| **s == ShellStatus::Approval).count();
    for body in pull_request_notices(&before, &now) {
        let alert = Arc::new(payload(&state.environment.environment_id, thread_id, &title, &body, waiting));
        deliver(state, apns, sends, alert, thread_id, body, &HashSet::new());
    }
}

/// Sends an alert to every device whose app is closed, each on a task of its
/// own. `skip` names sessions told another way (a Live Activity's start).
fn deliver(state: &SharedState, apns: &Arc<Apns>, sends: &Arc<tokio::sync::Semaphore>, payload: Arc<Value>, thread_id: &str, body: String, skip: &HashSet<String>) {
    let db = state.store.db();
    for device in devices(&db).unwrap_or_default() {
        // An open app (any of the device's sessions has a socket) notifies itself.
        if device.sessions.iter().any(|s| state.connections.is_live(s) || skip.contains(s)) {
            continue;
        }
        let (apns, sends, payload, db, thread_id, body) = (apns.clone(), sends.clone(), payload.clone(), db.clone(), thread_id.to_owned(), body.clone());
        tokio::spawn(async move {
            let Ok(_permit) = sends.acquire().await else { return };
            match apns.deliver(&device.token, device.sandbox, &payload, &thread_id).await {
                Delivery::Sent => tracing::info!(thread = %thread_id, "push sent: {body}"),
                Delivery::SentOnOtherHost => {
                    tracing::info!(thread = %thread_id, "push sent: {body} (the device was registered for the other APNs host)");
                    let _ = set_environment(&db, &device.token, !device.sandbox);
                }
                Delivery::Gone(reason) => {
                    tracing::info!("push token dropped ({reason})");
                    let _ = forget_token(&db, &device.token);
                }
                Delivery::Failed(e) => tracing::warn!("push failed: {e}"),
            }
        });
    }
}

/// Compares a thread's status with the last one seen and pushes the change,
/// if it deserves one, to every device whose app is closed, and brings the
/// thread's Live Activities up to date. Sending happens on its own tasks, so
/// a slow APNs never holds up the event stream. The answer is when to look
/// again, for activity progress held back.
fn check(state: &SharedState, apns: &Arc<Apns>, sends: &Arc<tokio::sync::Semaphore>, statuses: &mut HashMap<String, ShellStatus>, thread_id: &str) -> Option<Duration> {
    let shell = match crate::orchestration::projection::thread_shell(&state.store, thread_id) {
        Ok(Some(shell)) => shell,
        // Deleted: nothing more will be said about it.
        Ok(None) => {
            statuses.remove(thread_id);
            end_removed(state, apns, thread_id);
            return None;
        }
        Err(_) => return None,
    };
    let status = shell_status(&shell);
    let previous = statuses.insert(thread_id.to_owned(), status);
    // A thread created after startup starts as `idle`, so its first run counts.
    let previous = previous.unwrap_or(ShellStatus::Idle);
    let later = update_activities(state, apns, &shell, thread_id, status);
    let started = start_activities(state, apns, &shell, thread_id, previous, status);
    let Some(body) = notice(Some(previous), status) else { return later };
    let title = if apns.private_alerts { state.environment.label.clone() } else { shell.title.clone() };
    let waiting = statuses.values().filter(|s| **s == ShellStatus::Approval).count();
    let mut alert = payload(&state.environment.environment_id, thread_id, &title, body, waiting);
    // An approval (not a question, which needs the app) can be answered from the alert.
    let pending = shell.pending_runtime_request.as_ref().filter(|_| status == ShellStatus::Approval);
    if let Some(pending) = pending.filter(|p| p.kind != RuntimeRequestKind::UserInput) {
        let request_id = pending.id.as_str();
        let prompt = (!apns.private_alerts).then(|| request_prompt(state, thread_id, request_id)).flatten();
        alert = approval_payload(alert, request_id, prompt.as_deref());
    } else if let Some(pending) = pending
        && let Some((question_id, question)) = free_text_question(state, thread_id, pending.id.as_str())
    {
        // One question with a typed answer: replied to from the alert.
        let shown = (!apns.private_alerts).then_some(question.as_str());
        alert = question_payload(alert, pending.id.as_str(), &question_id, shown);
    }
    deliver(state, apns, sends, Arc::new(alert), thread_id, body.to_owned(), &started);
    later
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A P-256 PKCS#8 key generated for tests only.
    fn test_key() -> String {
        let rng = ring::rand::SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(doc.as_ref());
        format!("-----BEGIN PRIVATE KEY-----\n{b64}\n-----END PRIVATE KEY-----\n")
    }

    #[test]
    fn provider_tokens_are_es256_jwts_and_cached() {
        let apns = Apns::from_pem(&test_key(), "KEY123", "TEAM456", "com.crayen.domovoi").unwrap();
        let jwt = apns.jwt().unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        assert_eq!(header, json!({ "alg": "ES256", "kid": "KEY123" }));
        let claims: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], "TEAM456");
        assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[2]).unwrap().len(), 64, "raw r||s signature");
        assert_eq!(apns.jwt().unwrap(), jwt, "reused until it ages");
        assert!(Apns::from_pem("not a key", "K", "T", "t").is_err());
    }

    /// The token's age is wall-clock time, so a night asleep (when a
    /// monotonic clock stands still) ages it like any other eight hours.
    #[test]
    fn provider_tokens_age_in_wall_clock_time() {
        let apns = Apns::from_pem(&test_key(), "KEY123", "TEAM456", "com.crayen.domovoi").unwrap();
        let t0 = 1_800_000_000_000;
        let first = apns.jwt_at(t0).unwrap();
        assert_eq!(apns.jwt_at(t0 + 39 * 60 * 1000).unwrap(), first);
        let after_sleep = apns.jwt_at(t0 + 8 * 60 * 60 * 1000).unwrap();
        assert_ne!(after_sleep, first, "re-signed after eight hours");
        // The clock was set back: the cached token's age is negative, so it is re-signed too.
        assert_ne!(apns.jwt_at(t0).unwrap(), after_sleep);
    }

    #[test]
    fn tokens_and_payloads() {
        assert!(valid_token(&"ab".repeat(32)));
        assert!(!valid_token("xyz"));
        let working = LiveState { status: "working", started_ms: 1_000, ..LiveState::default() };
        let live = activity_payload(&working, 5_000, false);
        assert_eq!((live["aps"]["event"].as_str(), live["aps"]["content-state"]["status"].as_str()), (Some("update"), Some("working")));
        assert_eq!(live["aps"]["content-state"]["startedAtMs"], 1000.0);
        assert!(live["aps"]["dismissal-date"].is_null());
        assert_eq!(live["aps"]["stale-date"].as_i64(), Some(5 + ACTIVITY_STALE_S));
        assert!(live["aps"]["content-state"]["action"].is_null(), "what is not known is left out");
        let done = LiveState { status: "completed", detail: "Finished".into(), started_ms: 1_000, ended_ms: Some(4_000), ..LiveState::default() };
        let done = activity_payload(&done, 5_000, false);
        assert_eq!((done["aps"]["event"].as_str(), done["aps"]["dismissal-date"].as_i64()), (Some("end"), Some(5 + ACTIVITY_LINGER_S)));
        assert_eq!(done["aps"]["content-state"]["endedAtMs"], 4000.0);
        let token = |name: &str| ActivityToken { token: name.into(), sandbox: true, session: "s".into() };
        remember_activity("tA", token("tok1"));
        remember_activity("tA", token("tok1"));
        assert_eq!(activity_tokens("tA").len(), 1, "registering twice keeps one");
        forget_activity("tok1");
        assert!(activity_tokens("tA").is_empty());
        // More than a thread's share: the oldest make room.
        let dropped: Vec<String> = (0..=TOKENS_PER_THREAD).flat_map(|i| remember_activity("tB", token(&format!("b{i}")))).collect();
        assert_eq!(dropped, vec!["b0".to_owned()]);
        (1..=TOKENS_PER_THREAD).for_each(|i| forget_activity(&format!("b{i}")));
        let approval = approval_payload(payload("env", "t1", "Fix tests", "Needs your approval", 1), "rq", Some(&format!("cargo test {}", "x".repeat(300))));
        assert_eq!(approval["aps"]["category"], "APPROVAL");
        assert_eq!(approval["requestId"], "rq");
        let body = approval["aps"]["alert"]["body"].as_str().unwrap();
        assert!(body.starts_with("Needs your approval: cargo test") && body.ends_with('…') && body.chars().count() < 200, "{body}");
        assert_eq!(approval_payload(payload("env", "t1", "T", "Needs your approval", 1), "rq", None)["aps"]["alert"]["body"], "Needs your approval");
    }

    fn progressing() -> LiveState {
        LiveState {
            status: "working",
            started_ms: 1_000,
            progress: LiveProgress {
                action_kind: Some("command"),
                action: Some("cargo test".into()),
                tasks: Some(domovoi_model::typed::TaskCount { done: 2, total: 5, current: "Fix the parser".into() }),
                summary: None,
            },
            ..LiveState::default()
        }
    }

    #[test]
    fn activities_carry_progress_and_keep_it_private_when_asked() {
        let p = activity_payload(&progressing(), 5_000, false);
        let state = &p["aps"]["content-state"];
        assert_eq!((state["actionKind"].as_str(), state["action"].as_str()), (Some("command"), Some("cargo test")));
        assert_eq!((state["tasksDone"].as_u64(), state["tasksTotal"].as_u64(), state["taskCurrent"].as_str()), (Some(2), Some(5), Some("Fix the parser")));
        let private = activity_payload(&progressing().private(), 5_000, false);
        let state = &private["aps"]["content-state"];
        assert_eq!(state["actionKind"], "command", "the kind of step still shows");
        assert!(state["action"].is_null() && state["taskCurrent"].is_null(), "{state}");
        assert_eq!(state["tasksTotal"], 5);

        let question = LiveState { status: "approval", detail: "What should the branch be called?".into(), request: Some("question"), ..progressing() };
        let asked = activity_payload(&question, 5_000, true);
        assert_eq!(asked["aps"]["content-state"]["request"], "question");
        assert_eq!(asked["aps"]["alert"]["title"], "Needs your answer");
        assert!(activity_payload(&question, 5_000, false)["aps"]["alert"].is_null(), "no alert unless the status just changed");

        let summary = LiveState { status: "completed", progress: LiveProgress { summary: Some(domovoi_model::typed::clip_chars(&"ż".repeat(4000), SUMMARY_CHARS)), ..progressing().progress }, ..progressing() };
        assert!(activity_payload(&summary, 5_000, false).to_string().len() < 4096, "clipped text stays inside APNs' limit");
    }

    #[test]
    fn an_activity_names_its_request_and_offers_a_questions_answers() {
        let approval = LiveState { status: "approval", request: Some("approval"), request_id: Some("rq1".into()), ..progressing() };
        let p = activity_payload(&approval, 5_000, false);
        assert_eq!(p["aps"]["content-state"]["requestId"], "rq1");
        assert_eq!(p["aps"]["relevance-score"], 100, "waiting on the user comes first");
        assert_eq!(activity_payload(&progressing(), 5_000, false)["aps"]["relevance-score"], 50);

        let option = |label: &str, value: Option<&str>| domovoi_model::typed::QuestionOption { label: label.into(), description: String::new(), value: value.map(str::to_owned), preview: None };
        let question = |options: Vec<domovoi_model::typed::QuestionOption>, multi: bool| UserInputQuestion {
            id: "q1".into(), header: String::new(), question: "Which?".into(), options, multi_select: multi.then_some(true), allow_custom_answer: None, initial_answer: None, required: None,
        };
        let two = vec![option("Keep it", Some("keep")), option("Remove it", None)];
        assert_eq!(offered(&[question(two.clone(), false)]), Some(("q1".into(), vec![("Keep it".into(), "keep".into()), ("Remove it".into(), "Remove it".into())])));
        assert_eq!(offered(&[question(two.clone(), true)]), None, "several answers at once need the app");
        assert_eq!(offered(&[question(two.clone(), false), question(two.clone(), false)]), None, "so do several questions");
        assert_eq!(offered(&[question(vec![], false)]), None, "and one answered by typing");
        assert_eq!(offered(&[question(vec![option("A", Some(&"x".repeat(OPTION_VALUE_CHARS + 1))), option("B", None)], false)]), None);

        let asked = LiveState { status: "approval", request: Some("question"), request_id: Some("rq2".into()), question_id: Some("q1".into()), options: vec![("Keep it".into(), "keep".into()), ("Remove it".into(), "Remove it".into())], ..progressing() };
        let state = &activity_payload(&asked, 5_000, false)["aps"]["content-state"];
        assert_eq!((&state["questionId"], &state["options"], &state["optionValues"]), (&json!("q1"), &json!(["Keep it", "Remove it"]), &json!(["keep", "Remove it"])));
        let private = &activity_payload(&asked.private(), 5_000, false)["aps"]["content-state"];
        assert!(private["options"].is_null() && private["questionId"].is_null(), "what a question offers stays private: {private}");
        assert_eq!(private["requestId"], "rq2");
    }

    #[test]
    fn a_start_carries_the_thread_and_an_alert() {
        let approval = LiveState { status: "approval", detail: "git push".into(), request: Some("approval"), request_id: Some("rq1".into()), ..progressing() };
        let attributes = json!({ "threadId": "t1", "title": "Fix tests", "project": "app", "serverId": "env" });
        let p = start_payload(&approval, attributes.clone(), 5_000, "Fix tests", "git push");
        let aps = &p["aps"];
        assert_eq!((aps["event"].as_str(), aps["attributes-type"].as_str()), (Some("start"), Some("AgentActivityAttributes")));
        assert_eq!(aps["attributes"], attributes);
        assert_eq!(aps["alert"], json!({ "title": "Fix tests", "body": "git push", "sound": "default" }));
        assert_eq!(aps["content-state"]["requestId"], "rq1");
        assert!(aps["stale-date"].as_i64().is_some() && aps["input-push-token"] == 1);
        let working = start_payload(&progressing(), attributes, 5_000, "Fix tests", "Working");
        assert!(working["aps"]["alert"]["sound"].is_null(), "a turn that only started makes no sound");
        assert_eq!(StartPolicy::parse("always"), Ok(StartPolicy::Always));
        assert!(StartPolicy::parse("sometimes").is_err());
    }

    #[test]
    fn progress_is_held_back_but_a_status_change_is_not() {
        let working = progressing();
        assert_eq!(next_push(None, &working, 0), NextPush::Now(5));
        let last = (working.clone(), 10_000);
        assert_eq!(next_push(Some(&last), &working, 11_000), NextPush::Skip, "nothing new");
        let moved = LiveState { progress: LiveProgress { action: Some("cargo build".into()), ..working.progress.clone() }, ..working.clone() };
        assert_eq!(next_push(Some(&last), &moved, 11_000), NextPush::Later(PROGRESS_INTERVAL_MS - 1_000));
        assert_eq!(next_push(Some(&last), &moved, 10_000 + PROGRESS_INTERVAL_MS), NextPush::Now(5));
        let approval = LiveState { status: "approval", ..working.clone() };
        assert_eq!(next_push(Some(&last), &approval, 11_000), NextPush::Now(10), "waiting on the user goes at once");
        let done = LiveState { status: "completed", ..working.clone() };
        assert_eq!(next_push(Some(&last), &done, 11_000), NextPush::Now(10));
        assert_eq!(next_push(Some(&(approval, 10_000)), &working, 11_000), NextPush::Now(5), "back to work: no hurry");
    }

    #[test]
    fn a_free_text_question_can_be_answered_from_the_alert() {
        let q = question_payload(payload("env", "t1", "Fix tests", "Needs your answer", 1), "rq", "name", Some("What should the branch be called?"));
        assert_eq!(q["aps"]["category"], "QUESTION");
        assert_eq!((q["requestId"].as_str(), q["questionId"].as_str()), (Some("rq"), Some("name")));
        assert_eq!(q["aps"]["alert"]["body"], "What should the branch be called?");
        let private = question_payload(payload("env", "t1", "Env", "Needs your answer", 1), "rq", "name", None);
        assert_eq!(private["aps"]["alert"]["body"], "Needs your answer", "private alerts keep the question to themselves");

        let questions = |asked: Value| -> Vec<UserInputQuestion> { serde_json::from_value(asked).unwrap() };
        let question = |id: &str, text: &str, options: Value| json!({ "id": id, "header": "Question", "question": text, "options": options });
        assert_eq!(only_free_text(&questions(json!([question("name", "Name?", json!([]))]))), Some(("name".into(), "Name?".into())));
        let pick = question("pick", "Pick", json!([{ "label": "A", "description": "A" }]));
        assert_eq!(only_free_text(&questions(json!([pick]))), None, "options need the app");
        let two = json!([question("a", "A?", json!([])), question("b", "B?", json!([]))]);
        assert_eq!(only_free_text(&questions(two)), None, "several questions need the app");
        let p = payload("env", "t1", "Fix tests", "Finished", 2);
        assert_eq!(p["aps"]["alert"]["body"], "Finished");
        assert_eq!(p["aps"]["thread-id"], "t1");
        assert_eq!(p["aps"]["badge"], 2);
        assert_eq!(p["threadId"], "t1");
    }

    #[test]
    fn long_and_non_ascii_text_is_cut_on_character_boundaries() {
        // 40 two-byte characters: a byte slice at 64 would split one and panic.
        let id = format!("a{}", "é".repeat(40));
        let stand_in = collapse(&id);
        assert!(stand_in.len() == 32 && stand_in.is_ascii(), "{stand_in}");
        assert_eq!(collapse(&id), stand_in, "stable for one id");
        assert_eq!(collapse("short"), "short");
        assert_eq!(collapse("żółw").len(), 32, "a header cannot carry non-ASCII text");
        let title = "ż".repeat(500);
        let p = payload("env", &id, &title, "Failed", 0);
        assert_eq!(p["aps"]["alert"]["title"].as_str().unwrap().chars().count(), TITLE_CHARS);
        assert!(p["aps"]["alert"]["title"].as_str().unwrap().ends_with('…'));
        assert_eq!(p["threadId"], id, "the app still gets the whole id");
        assert!(p.to_string().len() < 4096, "inside APNs' payload limit");
    }

    #[test]
    fn devices_belong_to_the_sessions_that_registered_them() {
        let db = Db::open_in_memory().unwrap();
        let session = |hash: &str| {
            db.with(|c| {
                c.execute(
                    "INSERT INTO auth_sessions (token_hash, subject, scopes, permissions, created_at, expires_at, expires_at_ms) VALUES (?1, 's', '[]', '[]', '', '', ?2)",
                    params![hash, now_millis() + 60_000],
                )
            })
            .unwrap();
        };
        session("a");
        session("b");
        let token = "ab".repeat(32);
        register(&db, &token, "sandbox", "a").unwrap();
        // The same phone paired again: both sessions hold the token, one device.
        register(&db, &token, "sandbox", "b").unwrap();
        assert_eq!(devices(&db).unwrap(), vec![PushDevice { token: token.clone(), sessions: vec!["a".into(), "b".into()], sandbox: true }]);
        // Another session cannot remove a registration that is not its own.
        unregister(&db, &token, "nobody").unwrap();
        assert_eq!(device_count(&db), 1);
        unregister(&db, &token, "a").unwrap();
        assert_eq!(devices(&db).unwrap()[0].sessions, vec!["b".to_owned()]);
        // Signing "b" out drops its device; nothing is left behind.
        forget_sessions(&db, &["b".into()]).unwrap();
        assert_eq!(device_count(&db), 0);
        register(&db, &token, "production", "gone").unwrap();
        assert_eq!(forget_orphans(&db).unwrap(), 1);
    }

    #[test]
    fn activities_belong_to_the_sessions_that_registered_them() {
        let db = Db::open_in_memory().unwrap();
        let session = |hash: &str, expires: i64| {
            db.with(|c| {
                c.execute(
                    "INSERT INTO auth_sessions (token_hash, subject, scopes, permissions, created_at, expires_at, expires_at_ms) VALUES (?1, 's', '[]', '[]', '', '', ?2)",
                    params![hash, expires],
                )
            })
            .unwrap();
        };
        session("sa", now_millis() + 60_000);
        session("sb", now_millis() + 60_000);
        let (thread, mine, theirs) = ("t-owned", "a1".repeat(32), "b2".repeat(32));
        register_activity(&db, thread, &mine, true, "sa").unwrap();
        register_activity(&db, thread, &theirs, false, "sb").unwrap();
        assert_eq!(activity_tokens(thread).len(), 2);
        // Another session cannot remove a registration that is not its own.
        unregister_activity(&db, &mine, "sb").unwrap();
        assert_eq!(activity_tokens(thread).len(), 2);
        // A session has one token that starts activities: a new one replaces it.
        register_activity(&db, "", &"c3".repeat(32), true, "sa").unwrap();
        register_activity(&db, "", &"c4".repeat(32), true, "sa").unwrap();
        assert_eq!(start_tokens(&db).unwrap(), vec![ActivityToken { token: "c4".repeat(32), sandbox: true, session: "sa".into() }]);
        // After a restart the tokens are read back, each for its thread.
        locked(&LIVE).remove(thread);
        assert_eq!(load_activities(&db).unwrap(), vec![thread.to_owned()]);
        assert_eq!(activity_tokens(thread).iter().map(|t| t.session.as_str()).collect::<Vec<_>>(), vec!["sa", "sb"]);
        // Signing "sa" out drops its activity and its start token, not "sb"'s.
        forget_sessions(&db, &["sa".into()]).unwrap();
        assert_eq!(activity_tokens(thread), vec![ActivityToken { token: theirs.clone(), sandbox: false, session: "sb".into() }]);
        assert!(start_tokens(&db).unwrap().is_empty());
        db.with(|c| c.execute("DELETE FROM auth_sessions WHERE token_hash = 'sb'", [])).unwrap();
        forget_orphans(&db).unwrap();
        assert!(activity_tokens(thread).is_empty());
    }
}
