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

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "APNs payloads and JWT parts"
)]

use crate::db::Db;
use crate::state::SharedState;
use crate::time_fmt::{iso_from_millis, now_millis};
use crate::util::locked;
use base64::Engine;
use domovoi_model::typed::{
    DevicePushPrefs, LiveActivityPolicy, LiveProgress, NoticeAbout, NoticeCategory, NoticeUrgency,
    PrivacyLevel, PullRequestSeen, RuntimeRequestKind, SUMMARY_CHARS, ShellStatus, ThreadShell,
    TurnItem, UserInputQuestion, first_line_clipped, live_progress, multi_line_clipped,
    pull_request_notice_urgency, pull_request_notices, pull_requests_seen, rich_notice,
    shell_status,
};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
            other => Err(format!(
                "activityStart is `off`, `approval` or `always`, not `{other}`"
            )),
        }
    }
}

impl PushConfig {
    /// `<home>/push.json`, with command-line values taking precedence.
    pub fn load(home: &Path, cli: PushConfig) -> PushConfig {
        let file: PushConfig = std::fs::read(home.join("push.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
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
        let (Some(path), Some(key_id), Some(team_id)) =
            (&config.key_path, &config.key_id, &config.team_id)
        else {
            return Ok(None);
        };
        let pem = std::fs::read_to_string(path)
            .map_err(|e| format!("APNs key {}: {e}", path.display()))?;
        let mut apns = Apns::from_pem(
            &pem,
            key_id,
            team_id,
            config.topic.as_deref().unwrap_or("com.crayen.domovoi"),
        )?;
        apns.private_alerts = config.private_alerts.unwrap_or(false);
        apns.activity_start = config
            .activity_start
            .as_deref()
            .map(StartPolicy::parse)
            .transpose()?
            .unwrap_or_default();
        // Tests point the hosts at a mock: both at once, or each by itself.
        let both = std::env::var("DOMOVOI_APNS_URL").ok();
        if let Some(url) = std::env::var("DOMOVOI_APNS_SANDBOX_URL")
            .ok()
            .or_else(|| both.clone())
        {
            apns.sandbox_base = url;
        }
        if let Some(url) = std::env::var("DOMOVOI_APNS_PRODUCTION_URL").ok().or(both) {
            apns.production_base = url;
        }
        Ok(Some(apns))
    }

    pub fn from_pem(pem: &str, key_id: &str, team_id: &str, topic: &str) -> Result<Apns, String> {
        let body: String = pem
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .map(str::trim)
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(body)
            .map_err(|e| format!("APNs key is not PEM: {e}"))?;
        let rng = ring::rand::SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
            .map_err(|e| format!("APNs key is not a P-256 PKCS#8 key: {e}"))?;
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
        let header = b64(json!({ "alg": "ES256", "kid": self.key_id })
            .to_string()
            .as_bytes());
        let claims = b64(json!({ "iss": self.team_id, "iat": now / 1000 })
            .to_string()
            .as_bytes());
        let input = format!("{header}.{claims}");
        let signature = self
            .key
            .sign(&self.rng, input.as_bytes())
            .map_err(|e| format!("signing the APNs token: {e}"))?;
        let token = format!("{input}.{}", b64(signature.as_ref()));
        *cached = Some((token.clone(), now));
        Ok(token)
    }

    /// One request to one APNs host.
    async fn send(
        &self,
        device: &str,
        sandbox: bool,
        payload: &Value,
        collapse_id: &str,
    ) -> Result<(), SendError> {
        self.post(
            device,
            sandbox,
            payload,
            "alert",
            &self.topic,
            Some(collapse_id),
            10,
        )
        .await
    }

    /// Sends a silent background push (`apns-push-type: background`, priority 5)
    /// used to harvest push-to-start update tokens or retract resolved alerts.
    pub async fn send_background(
        &self,
        device: &str,
        sandbox: bool,
        payload: &Value,
    ) -> Result<(), SendError> {
        if now_millis() < *locked(&self.paused_until) {
            return Err(SendError::Other(
                "paused after APNs asked to slow down".into(),
            ));
        }
        let first = self
            .post(device, sandbox, payload, "background", &self.topic, None, 5)
            .await;
        let Err(SendError::ProviderToken(reason)) = &first else {
            return first;
        };
        tracing::warn!("APNs refused the provider token ({reason}); signing a new one");
        *locked(&self.jwt) = None;
        self.post(device, sandbox, payload, "background", &self.topic, None, 5)
            .await
    }

    /// An update to a Live Activity, or its start (`liveactivity` pushes go
    /// to the app's topic plus `.push-type.liveactivity`). `priority` is
    /// APNs': 10 shows at once and counts against the activity's budget, 5 is
    /// sent when the phone sees fit and does not. A refused provider token is
    /// signed again once. Being told to slow down for one activity's token
    /// (`Throttled`) is the caller's to wait out: it holds up no other push.
    pub async fn send_live(
        &self,
        token: &str,
        sandbox: bool,
        payload: &Value,
        priority: u8,
    ) -> Result<(), SendError> {
        if now_millis() < *locked(&self.paused_until) {
            return Err(SendError::Other(
                "paused after APNs asked to slow down".into(),
            ));
        }
        let topic = format!("{}.push-type.liveactivity", self.topic);
        let first = self
            .post(
                token,
                sandbox,
                payload,
                "liveactivity",
                &topic,
                None,
                priority,
            )
            .await;
        let Err(SendError::ProviderToken(reason)) = &first else {
            return first;
        };
        tracing::warn!("APNs refused the provider token ({reason}); signing a new one");
        *locked(&self.jwt) = None;
        self.post(
            token,
            sandbox,
            payload,
            "liveactivity",
            &topic,
            None,
            priority,
        )
        .await
    }

    #[expect(clippy::too_many_arguments, reason = "one APNs request's headers")]
    async fn post(
        &self,
        device: &str,
        sandbox: bool,
        payload: &Value,
        push_type: &str,
        topic: &str,
        collapse_id: Option<&str>,
        priority: u8,
    ) -> Result<(), SendError> {
        let base = if sandbox {
            &self.sandbox_base
        } else {
            &self.production_base
        };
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
        let res = req
            .json(payload)
            .send()
            .await
            .map_err(|e| SendError::Other(e.to_string()))?;
        let status = res.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let reason = res
            .json::<Value>()
            .await
            .ok()
            .and_then(|b| b["reason"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Err(match (status, reason.as_str()) {
            (410, _) | (400, "DeviceTokenNotForTopic") => SendError::Gone(reason),
            (400, "BadDeviceToken") => SendError::WrongHost,
            (403, "ExpiredProviderToken" | "InvalidProviderToken") => {
                SendError::ProviderToken(reason)
            }
            (429, _) => SendError::Throttled(reason),
            _ => SendError::Other(format!("APNs answered {status} {reason}")),
        })
    }

    /// Sends one push, recovering from what can be recovered: a refused
    /// provider token is re-signed once, and a token unknown to its host is
    /// tried on the other one before the device is given up.
    pub async fn deliver(
        &self,
        device: &str,
        sandbox: bool,
        payload: &Value,
        collapse_id: &str,
    ) -> Delivery {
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
            Err(SendError::WrongHost) => {
                match self.send(device, !sandbox, payload, collapse_id).await {
                    Ok(()) => Delivery::SentOnOtherHost,
                    Err(SendError::WrongHost | SendError::Gone(_)) => {
                        Delivery::Gone("BadDeviceToken".into())
                    }
                    Err(e) => Delivery::Failed(describe(e)),
                }
            }
            Err(SendError::Gone(reason)) => Delivery::Gone(reason),
            Err(SendError::Throttled(reason)) => {
                *locked(&self.paused_until) = now_millis() + THROTTLE_PAUSE.as_millis() as i64;
                Delivery::Failed(format!(
                    "APNs asked to slow down ({reason}); pausing for a minute"
                ))
            }
            Err(e) => Delivery::Failed(describe(e)),
        }
    }
}

fn describe(e: SendError) -> String {
    match e {
        SendError::Gone(r)
        | SendError::ProviderToken(r)
        | SendError::Throttled(r)
        | SendError::Other(r) => r,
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
        crate::util::sha256_hex(id.as_bytes())[..32]
            .to_owned()
            .into()
    }
}

/// The project a notification names beside a thread titled `title`: none for a
/// bot's own chat, whose title is the bot's name already.
pub(crate) fn project_shown(store: &crate::store::Store, project_id: &str, title: &str) -> String {
    let project = store.get_project(project_id).ok().flatten();
    project
        .filter(|p| p.bot_id.is_none() || p.title != title)
        .map(|p| p.title)
        .unwrap_or_default()
}

fn clip_title(title: &str) -> String {
    if title.chars().count() <= TITLE_CHARS {
        return title.to_owned();
    }
    let mut out = crate::util::clip(title, TITLE_CHARS - 1).to_owned();
    out.push('…');
    out
}

// ---- devices ----

/// Registers a device token for a session. The same token may be registered
/// by several sessions (one phone paired twice); each owns only its own row.
pub fn register(
    db: &Db,
    token: &str,
    environment: &str,
    session_hash: &str,
) -> rusqlite::Result<()> {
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
    db.with(|c| {
        c.execute(
            "DELETE FROM push_devices WHERE token = ?1 AND session_hash = ?2",
            params![token, session_hash],
        )
        .map(drop)
    })
}

/// Forgets a token Apple no longer knows, whoever registered it.
fn forget_token(db: &Db, token: &str) -> rusqlite::Result<()> {
    db.with(|c| {
        c.execute("DELETE FROM push_devices WHERE token = ?1", params![token])
            .map(drop)
    })
}

fn set_environment(db: &Db, token: &str, sandbox: bool) -> rusqlite::Result<()> {
    db.with(|c| {
        c.execute(
            "UPDATE push_devices SET environment = ?2 WHERE token = ?1",
            params![token, if sandbox { "sandbox" } else { "production" }],
        )
        .map(drop)
    })
}

/// Drops the devices, preferences, and Live Activities of revoked sessions.
pub fn forget_sessions(db: &Db, session_hashes: &[String]) -> rusqlite::Result<()> {
    {
        let mut all = locked(&LIVE);
        for entry in all.values_mut() {
            entry
                .tokens
                .retain(|t| !session_hashes.contains(&t.session));
        }
        all.retain(|_, entry| !entry.tokens.is_empty() || entry.sending);
    }
    db.with(|c| {
        for h in session_hashes {
            c.execute(
                "DELETE FROM push_devices WHERE session_hash = ?1",
                params![h],
            )?;
            c.execute(
                "DELETE FROM push_activities WHERE session_hash = ?1",
                params![h],
            )?;
            c.execute(
                "DELETE FROM push_device_prefs WHERE session_hash = ?1",
                params![h],
            )?;
        }
        Ok(())
    })
}

/// Drops devices, preferences, and Live Activities whose session no longer
/// exists (expired or revoked). The answer is how many devices went.
pub fn forget_orphans(db: &Db) -> rusqlite::Result<usize> {
    const ORPHAN: &str = "session_hash NOT IN (SELECT token_hash FROM auth_sessions)";
    let (devices, activities): (usize, Vec<String>) = db.with(|c| {
        let devices = c.execute(&format!("DELETE FROM push_devices WHERE {ORPHAN}"), [])?;
        let _ = c.execute(&format!("DELETE FROM push_device_prefs WHERE {ORPHAN}"), []);
        let mut st = c.prepare(&format!(
            "DELETE FROM push_activities WHERE {ORPHAN} RETURNING token"
        ))?;
        let tokens = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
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
    let rows: Vec<(String, String, bool)> = db.read(|c| {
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
            _ => out.push(PushDevice {
                token,
                sessions: vec![session],
                sandbox,
            }),
        }
    }
    Ok(out)
}

pub fn device_count(db: &Db) -> usize {
    let now = now_millis();
    db.read(|c| {
        c.query_row(
            "SELECT COUNT(DISTINCT d.token) FROM push_devices d
             JOIN auth_sessions s ON s.token_hash = d.session_hash WHERE s.expires_at_ms > ?1",
            params![now],
            |r| r.get::<_, i64>(0),
        )
    })
    .map(|n| n.max(0) as usize)
    .unwrap_or(0)
}

pub fn valid_token(token: &str) -> bool {
    (32..=200).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

// ---- per-device preferences ----

/// Saves a session's push preferences and optional E2EE public key.
pub fn save_device_prefs(
    db: &Db,
    session_hash: &str,
    prefs: &DevicePushPrefs,
    e2ee_public_key: Option<&str>,
) -> rusqlite::Result<()> {
    let prefs_json = serde_json::to_string(prefs).unwrap_or_else(|_| "{}".into());
    db.with(|c| {
        c.execute(
            "INSERT INTO push_device_prefs (session_hash, prefs_json, e2ee_public_key, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session_hash) DO UPDATE SET
               prefs_json = excluded.prefs_json,
               e2ee_public_key = COALESCE(excluded.e2ee_public_key, push_device_prefs.e2ee_public_key),
               updated_at = excluded.updated_at",
            params![
                session_hash,
                prefs_json,
                e2ee_public_key,
                iso_from_millis(now_millis())
            ],
        )
        .map(drop)
    })
}

/// Loads a session's saved preferences and E2EE public key, if any.
pub fn load_device_prefs(db: &Db, session_hash: &str) -> (Option<DevicePushPrefs>, Option<String>) {
    db.with(|c| {
        c.query_row(
            "SELECT prefs_json, e2ee_public_key FROM push_device_prefs WHERE session_hash = ?1",
            params![session_hash],
            |r| {
                let json: String = r.get(0)?;
                let key: Option<String> = r.get(1)?;
                Ok((serde_json::from_str::<DevicePushPrefs>(&json).ok(), key))
            },
        )
    })
    .unwrap_or((None, None))
}

/// How long the thread's latest run took, or 0 while it is not known.
pub(crate) fn turn_secs(shell: &ThreadShell) -> u32 {
    let at = |t: &Option<Option<domovoi_model::typed::Timestamp>>| {
        t.as_ref()
            .and_then(Option::as_ref)
            .and_then(|s| crate::time_fmt::millis_from_iso(s.as_str()))
    };
    match (
        at(&shell.latest_run_started_at),
        at(&shell.latest_run_completed_at),
    ) {
        (Some(s), Some(e)) if e >= s => ((e - s) / 1000) as u32,
        _ => 0,
    }
}

/// Resolves prefs & E2EE key for a device token (prefers the first session that has prefs/key).
pub(crate) fn device_prefs(
    db: &Db,
    sessions: &[String],
) -> (Option<DevicePushPrefs>, Option<String>) {
    let mut prefs: Option<DevicePushPrefs> = None;
    let mut key: Option<String> = None;
    for s in sessions {
        let (p, k) = load_device_prefs(db, s);
        if prefs.is_none() {
            prefs = p;
        }
        if key.is_none() {
            key = k;
        }
        if prefs.is_some() && key.is_some() {
            break;
        }
    }
    (prefs, key)
}

// ---- the notifier ----

/// The alert for a thread that needs the user. `badge` is how many threads
/// wait for an approval. `content-available` gives the app a moment in the
/// background, in which it brings its widgets up to date.
pub fn payload(
    environment_id: &str,
    thread_id: &str,
    title: &str,
    body: &str,
    badge: usize,
) -> Value {
    json!({
        "aps": { "alert": { "title": clip_title(title), "body": body }, "sound": "default", "thread-id": collapse(thread_id), "badge": badge, "content-available": 1 },
        "environmentId": environment_id,
        "threadId": thread_id,
    })
}

/// Applies APNs interruption level, relevance score, and sound policy.
fn apply_urgency(base: &mut Value, urgency: NoticeUrgency, silent_sound: bool) {
    let aps = &mut base["aps"];
    aps["interruption-level"] = json!(urgency.as_apns_level());
    aps["relevance-score"] = json!(urgency.relevance_score());
    if silent_sound {
        if let Some(obj) = aps.as_object_mut() {
            obj.remove("sound");
        }
    } else if aps.get("sound").is_none() {
        aps["sound"] = json!("default");
    }
}

/// Wraps an alert payload in an end-to-end encrypted `mutable-content` envelope
/// so Apple never sees thread titles, commands, project names, or answers.
/// Enforces APNs' 4 KB cap by shedding `widgetDelta` first if needed.
fn encrypt_apns_payload(
    recipient_pub_b64: &str,
    environment_id: &str,
    thread_id: &str,
    title: &str,
    subtitle: Option<&str>,
    body: &str,
    badge: usize,
    urgency: NoticeUrgency,
    silent_sound: bool,
    category: Option<&str>,
    request_id: Option<&str>,
    question_id: Option<&str>,
    mut widget_delta: Option<Value>,
) -> Result<Value, String> {
    const MAX_BYTES: usize = 3900;
    loop {
        let mut inner = json!({
            "environmentId": environment_id,
            "threadId": thread_id,
            "title": clip_title(title),
            "body": body,
            "urgency": urgency.as_apns_level(),
            "relevanceScore": urgency.relevance_score(),
        });
        if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
            inner["subtitle"] = json!(clip_title(sub));
        }
        if let Some(cat) = category {
            inner["category"] = json!(cat);
        }
        if let Some(rid) = request_id {
            inner["requestId"] = json!(rid);
        }
        if let Some(qid) = question_id {
            inner["questionId"] = json!(qid);
        }
        if let Some(delta) = &widget_delta {
            inner["widgetDelta"] = delta.clone();
        }
        let enc = crate::push_crypto::encrypt(recipient_pub_b64, inner.to_string().as_bytes())?;
        let mut outer = json!({
            "aps": {
                "alert": { "title": "Domovoi", "body": "New update" },
                "mutable-content": 1,
                "thread-id": collapse(thread_id),
                "badge": badge,
                "interruption-level": urgency.as_apns_level(),
                "relevance-score": urgency.relevance_score(),
            },
            "enc": enc,
        });
        if !silent_sound {
            outer["aps"]["sound"] = json!("default");
        }
        if outer.to_string().len() <= MAX_BYTES || widget_delta.is_none() {
            return Ok(outer);
        }
        widget_delta = None;
    }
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
static LIVE: std::sync::LazyLock<Mutex<HashMap<String, ThreadLive>>> =
    std::sync::LazyLock::new(Default::default);

/// The push-to-start tokens a thread's turn under way was already started on.
static STARTED: std::sync::LazyLock<Mutex<HashMap<String, HashSet<String>>>> =
    std::sync::LazyLock::new(Default::default);

/// Threads whose activities changed outside the event stream (a token was
/// registered), for the notifier to look at.
static NUDGED: std::sync::LazyLock<Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);
static NUDGE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

/// The most activities one thread is pushed to (the oldest go first).
const TOKENS_PER_THREAD: usize = 8;
/// An activity lives eight hours and lingers four on the Lock Screen: tokens
/// older than this are no one's.
const ACTIVITY_TOKEN_LIFE_MS: i64 = 12 * 60 * 60 * 1000;

/// In-memory key for the unified Fleet ("Mission Control") Live Activity.
pub const FLEET_KEY: &str = "__fleet__";
/// Minimum gap between silent background wake pushes per device token.
const WAKE_COOLDOWN_MS: i64 = 30_000;
/// Shorter initial `stale-date` for push-to-start activities before the phone
/// registers their update token (bumped to 15 min once updates flow).
const START_STALE_S: i64 = 5 * 60;

/// Tracks `push-to-start` activities that haven't registered an update token yet
/// (keyed by `(session_hash, activity_key)` -> timestamp ms).
static UNREGISTERED_STARTS: std::sync::LazyLock<Mutex<HashMap<(String, String), i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Rate limits follow-up silent wake pushes per device token.
static LAST_WAKE_MS: std::sync::LazyLock<Mutex<HashMap<String, i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Tracks when Fleet push-to-start was last sent per start token.
static FLEET_STARTED: std::sync::LazyLock<Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

/// Registers a Live Activity's token for a session: a thread's activity, the
/// fleet activity (`kind = "fleet"`), or a push-to-start token (`"start_thread"`
/// / `"start_fleet"`).
#[cfg(test)]
pub fn register_activity(
    db: &Db,
    thread_id: &str,
    token: &str,
    sandbox: bool,
    session_hash: &str,
) -> rusqlite::Result<()> {
    let kind = if thread_id.is_empty() {
        "start_thread"
    } else {
        "thread"
    };
    register_activity_kind(db, thread_id, kind, token, sandbox, session_hash)
}

/// Registers a Live Activity token with an explicit `kind`
/// (`"thread" | "fleet" | "start_thread" | "start_fleet"`).
pub fn register_activity_kind(
    db: &Db,
    thread_id: &str,
    kind: &str,
    token: &str,
    sandbox: bool,
    session_hash: &str,
) -> rusqlite::Result<()> {
    let environment = if sandbox { "sandbox" } else { "production" };
    let stored_thread = if kind == "fleet" { "" } else { thread_id };
    db.with(|c| {
        if kind == "start_thread" || kind == "start_fleet" {
            c.execute(
                "DELETE FROM push_activities WHERE thread_id = '' AND kind = ?1 AND session_hash = ?2 AND token != ?3",
                params![kind, session_hash, token],
            )?;
        }
        if kind == "fleet" {
            c.execute(
                "DELETE FROM push_activities WHERE kind = 'fleet' AND session_hash = ?1 AND token != ?2",
                params![session_hash, token],
            )?;
        }
        c.execute(
            "INSERT INTO push_activities (token, thread_id, session_hash, environment, created_at, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(token) DO UPDATE SET thread_id = excluded.thread_id, session_hash = excluded.session_hash, environment = excluded.environment, kind = excluded.kind",
            params![token, stored_thread, session_hash, environment, iso_from_millis(now_millis()), kind],
        )
        .map(drop)
    })?;
    let live_key = match kind {
        "fleet" => Some(FLEET_KEY),
        "thread" if !thread_id.is_empty() => Some(thread_id),
        _ => None,
    };
    if let Some(key) = live_key {
        locked(&UNREGISTERED_STARTS).remove(&(session_hash.to_owned(), key.to_owned()));
        if kind == "fleet" {
            locked(&FLEET_STARTED).clear();
        }
        for dropped in remember_activity(
            key,
            ActivityToken {
                token: token.to_owned(),
                sandbox,
                session: session_hash.to_owned(),
            },
        ) {
            let _ = db.with(|c| {
                c.execute(
                    "DELETE FROM push_activities WHERE token = ?1",
                    params![dropped],
                )
            });
        }
        locked(&NUDGED).insert(key.to_owned());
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
    let removed = db.with(|c| {
        c.execute(
            "DELETE FROM push_activities WHERE token = ?1 AND session_hash = ?2",
            params![token, session_hash],
        )
    })?;
    if removed > 0 {
        forget_activity(token);
    }
    Ok(())
}

/// Forgets an activity's token Apple no longer knows, whoever registered it.
fn drop_activity(db: &Db, token: &str) {
    let _ = db.with(|c| {
        c.execute(
            "DELETE FROM push_activities WHERE token = ?1",
            params![token],
        )
    });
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
    locked(&LIVE)
        .get(thread_id)
        .map(|entry| entry.tokens.clone())
        .unwrap_or_default()
}

/// Reads the activities' tokens kept from before a restart (those of live
/// sessions; old ones are dropped). The answer is their threads (and `FLEET_KEY` if any).
pub fn load_activities(db: &Db) -> rusqlite::Result<Vec<String>> {
    let now = now_millis();
    let rows: Vec<(String, String, String, bool, String)> = db.with(|c| {
        c.execute(
            "DELETE FROM push_activities WHERE (thread_id != '' OR kind = 'fleet') AND created_at < ?1",
            params![iso_from_millis(now - ACTIVITY_TOKEN_LIFE_MS)],
        )?;
        let mut st = c.prepare(
            "SELECT a.thread_id, a.token, a.session_hash, a.environment, a.kind FROM push_activities a
             JOIN auth_sessions s ON s.token_hash = a.session_hash
             WHERE (a.thread_id != '' OR a.kind = 'fleet') AND s.expires_at_ms > ?1 ORDER BY a.created_at",
        )?;
        let rows = st.query_map(params![now], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, String>(3)? == "sandbox",
                r.get(4)?,
            ))
        })?;
        rows.collect()
    })?;
    let mut keys = Vec::new();
    for (thread_id, token, session, sandbox, kind) in rows {
        let key = if kind == "fleet" {
            FLEET_KEY.to_owned()
        } else {
            thread_id
        };
        remember_activity(
            &key,
            ActivityToken {
                token,
                sandbox,
                session,
            },
        );
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The tokens that start a per-thread Live Activity, of live sessions.
pub fn start_tokens(db: &Db) -> rusqlite::Result<Vec<ActivityToken>> {
    start_tokens_of_kind(db, "start_thread")
}

/// Start tokens for `"start_thread"` (matching legacy `kind = 'thread'` rows with empty `thread_id`)
/// or `"start_fleet"`.
pub fn start_tokens_of_kind(db: &Db, kind: &str) -> rusqlite::Result<Vec<ActivityToken>> {
    db.with(|c| {
        let sql = if kind == "start_fleet" {
            "SELECT a.token, a.session_hash, a.environment FROM push_activities a
             JOIN auth_sessions s ON s.token_hash = a.session_hash
             WHERE a.thread_id = '' AND a.kind = 'start_fleet' AND s.expires_at_ms > ?1 ORDER BY a.token"
        } else {
            "SELECT a.token, a.session_hash, a.environment FROM push_activities a
             JOIN auth_sessions s ON s.token_hash = a.session_hash
             WHERE a.thread_id = '' AND a.kind IN ('thread', 'start_thread') AND s.expires_at_ms > ?1 ORDER BY a.token"
        };
        let mut st = c.prepare(sql)?;
        let rows = st.query_map(params![now_millis()], |r| {
            Ok(ActivityToken {
                token: r.get(0)?,
                session: r.get(1)?,
                sandbox: r.get::<_, String>(2)? == "sandbox",
            })
        })?;
        rows.collect()
    })
}

/// How long a finished activity stays on the Lock Screen by default (2 min).
const ACTIVITY_LINGER_S: i64 = 2 * 60;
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
/// `AgentActivityAttributes.ContentState`, key for key — or when `fleet_state`
/// is set, `FleetActivityAttributes.ContentState`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveState {
    /// `working` | `approval` | `completed` | `failed` | `interrupted` | `idle`.
    pub status: &'static str,
    /// What an approval or a question asks, or how the turn ended.
    pub detail: String,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    /// While waiting on the user: `approval`, `question`, or `secret`.
    pub request: Option<&'static str>,
    /// The request waited on, which an answer from the activity names.
    pub request_id: Option<String>,
    /// A question with a few answers to pick one from: its id.
    pub question_id: Option<String>,
    /// Those answers: what each button says, and the value it answers with.
    pub options: Vec<(String, String)>,
    pub progress: LiveProgress,
    /// Why the turn failed.
    pub error: Option<String>,
    /// Mutable thread title override (optional; keeps renamed titles fresh).
    pub title: Option<String>,
    /// Approval/request kind chip (`command` | `file` | `tool` | `secret` | `question`).
    pub approval_kind: Option<&'static str>,
    /// Whether the finished turn left an actionable proposed plan.
    pub plan_ready: bool,
    /// Provider rate-limit reset time (Unix ms), when paused on a usage limit.
    pub limit_reset_ms: Option<i64>,
    /// Optional Fleet (`FleetActivityAttributes.ContentState`) JSON payload.
    pub fleet_state: Option<Value>,
    /// Custom dismissal linger in seconds (defaults to `ACTIVITY_LINGER_S`).
    pub linger_s: Option<i64>,
}

impl LiveState {
    pub fn ended(&self) -> bool {
        if let Some(fleet) = &self.fleet_state {
            return fleet["workingCount"].as_u64().unwrap_or(0) == 0
                && fleet["waitingCount"].as_u64().unwrap_or(0) == 0
                && fleet["allDoneAtMs"].is_number();
        }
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
        self.title = None;
        // What a question offers says what it is about.
        self.question_id = None;
        self.options.clear();
        self
    }

    /// How much this state matters among a phone's activities (the Dynamic
    /// Island shows the highest): waiting on the user first.
    fn relevance(&self) -> u8 {
        if let Some(fleet) = &self.fleet_state {
            return if fleet["waitingCount"].as_u64().unwrap_or(0) > 0 {
                100
            } else if fleet["workingCount"].as_u64().unwrap_or(0) > 0 {
                60
            } else {
                25
            };
        }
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
    let state = if let Some(fleet) = &live.fleet_state {
        fleet.clone()
    } else {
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
        if let Some(id) = live
            .question_id
            .as_ref()
            .filter(|_| !live.options.is_empty())
        {
            put("questionId", json!(id));
            put(
                "options",
                live.options.iter().map(|(label, _)| json!(label)).collect(),
            );
            put(
                "optionValues",
                live.options.iter().map(|(_, value)| json!(value)).collect(),
            );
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
        if let Some(title) = &live.title {
            put("title", json!(title));
        }
        if let Some(kind) = live.approval_kind {
            put("approvalKind", json!(kind));
        }
        if live.progress.step_count > 0 {
            put("stepCount", json!(live.progress.step_count));
        }
        if live.progress.files_changed > 0 {
            put("filesChanged", json!(live.progress.files_changed));
        }
        if live.progress.active_subagents > 0 {
            put("activeSubagents", json!(live.progress.active_subagents));
        }
        if live.plan_ready {
            put("planReady", json!(true));
        }
        if let Some(reset) = live.limit_reset_ms {
            put("limitResetAtMs", json!(reset as f64));
        }
        state
    };
    let linger = live.linger_s.unwrap_or(ACTIVITY_LINGER_S);
    let mut aps = json!({
        "timestamp": now_ms / 1000,
        "event": if ended { "end" } else { "update" },
        "content-state": state,
        "relevance-score": live.relevance(),
    });
    if ended {
        aps["dismissal-date"] = json!(now_ms / 1000 + linger);
    } else {
        aps["stale-date"] = json!(now_ms / 1000 + ACTIVITY_STALE_S);
    }
    if alert && (live.status == "approval" || live.fleet_state.is_some()) {
        let title = match live.request {
            Some("question") => "Needs your answer",
            Some("secret") => "Needs a secret",
            _ => "Needs your approval",
        };
        let body = if !live.detail.is_empty() {
            live.detail.clone()
        } else {
            title.to_owned()
        };
        aps["alert"] = json!({ "title": title, "body": body });
    }
    json!({ "aps": aps })
}

/// The push that starts a Live Activity on a phone whose app is closed: the
/// thread (the app's `AgentActivityAttributes`, key for key), what it shows
/// first, and the alert a start must carry (with a sound only when the turn
/// waits on the user). `input-push-token` asks the phone for the token the
/// activity's updates go to, which the app then registers.
pub fn start_payload(
    live: &LiveState,
    attributes: Value,
    now_ms: i64,
    title: &str,
    body: &str,
) -> Value {
    let mut payload = activity_payload(live, now_ms, false);
    let aps = &mut payload["aps"];
    aps["event"] = json!("start");
    aps["attributes-type"] = json!(if live.fleet_state.is_some() {
        "FleetActivityAttributes"
    } else {
        "AgentActivityAttributes"
    });
    aps["attributes"] = attributes;
    aps["input-push-token"] = json!(1);
    aps["stale-date"] = json!(now_ms / 1000 + START_STALE_S);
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
    if wait > 0 {
        NextPush::Later(wait)
    } else {
        NextPush::Now(5)
    }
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
        let short = crate::util::clip(prompt, PROMPT_CHARS);
        let short = if short.len() < prompt.len() {
            format!("{}…", short.trim_end())
        } else {
            short.to_owned()
        };
        let body = base["aps"]["alert"]["body"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        base["aps"]["alert"]["body"] = json!(format!("{body}: {short}"));
    }
    base
}

/// A question with one free-text answer, which the alert can take as a
/// typed reply (the app's `QUESTION` category): request and question ids
/// ride along, and the body is the question unless alerts are private.
pub fn question_payload(
    mut base: Value,
    request_id: &str,
    question_id: &str,
    question: Option<&str>,
) -> Value {
    base["aps"]["category"] = json!("QUESTION");
    base["requestId"] = json!(request_id);
    base["questionId"] = json!(question_id);
    if let Some(question) = question.map(str::trim).filter(|q| !q.is_empty()) {
        let short = crate::util::clip(question, PROMPT_CHARS);
        let short = if short.len() < question.len() {
            format!("{}…", short.trim_end())
        } else {
            short.to_owned()
        };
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
            tokio::task::spawn_blocking(move || seed(&state))
                .await
                .unwrap_or_default()
        };
        let mut asked = HashSet::new();
        crate::bots::items::newly_asked(&state.store, &mut asked);
        let mut dirty: HashSet<String> = HashSet::new();
        let mut unsnoozed: HashSet<String> = HashSet::new();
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
                        if e.event_type == "thread.unsnoozed" {
                            unsnoozed.insert(e.aggregate_id.clone());
                        }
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
                    let woke = std::mem::take(&mut unsnoozed);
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
                    let mut fleet_dirty = look.remove(FLEET_KEY);
                    if !look.is_empty() {
                        for asking in crate::bots::items::newly_asked(&state.store, &mut asked) {
                            notify_asked(&state, &apns, &sends, &statuses, &asking);
                        }
                    }
                    for thread_id in look {
                        fleet_dirty = true;
                        check_pull_requests(&state, &apns, &sends, &mut pull_requests, &statuses, &thread_id);
                        if woke.contains(&thread_id) {
                            notify_snooze_woke(&state, &apns, &sends, &statuses, &thread_id);
                        }
                        if let Some(later) = check(&state, &apns, &sends, &mut statuses, &thread_id) {
                            held.insert(thread_id, now + later);
                        }
                    }
                    if fleet_dirty
                        && let Some(later) = update_fleet_activities(&state, &apns, &statuses, false)
                    {
                        held.insert(FLEET_KEY.to_owned(), now + later);
                    }
                }
            }
        }
    });
}

/// Brings the thread's Live Activities up to date, ending them when its turn
/// is over. Progress is held back to one push per [`PROGRESS_INTERVAL_MS`],
/// and an activity with nothing new is sent again every [`HEARTBEAT_MS`];
/// the answer is `(when_to_look_again, sessions_covered_by_active_la)`.
fn update_activities(
    state: &SharedState,
    apns: &Arc<Apns>,
    shell: &ThreadShell,
    thread_id: &str,
    status: ShellStatus,
) -> (Option<Duration>, HashSet<String>) {
    let now = now_millis();
    // What the activities show, or are about to.
    let (shown, tokens) = {
        let all = locked(&LIVE);
        let Some(entry) = all.get(thread_id).filter(|entry| !entry.tokens.is_empty()) else {
            return (None, HashSet::new());
        };
        let shown = entry
            .desired
            .as_ref()
            .map(|p| (p.live.clone(), p.at))
            .or_else(|| entry.sent.clone());
        (shown, entry.tokens.clone())
    };
    let covered: HashSet<String> = tokens.iter().map(|t| t.session.clone()).collect();
    // Within the interval with the same status, nothing new can go yet: the
    // thread's items are not even read.
    if let Some((prev, at)) = &shown
        && prev.status == status.as_str()
        && now - at < PROGRESS_INTERVAL_MS
    {
        return (
            Some(Duration::from_millis(
                (at + PROGRESS_INTERVAL_MS - now) as u64,
            )),
            covered,
        );
    }
    let db = state.store.db();
    let sessions: Vec<String> = tokens.iter().map(|t| t.session.clone()).collect();
    let (prefs, _) = device_prefs(&db, &sessions);
    let privacy = prefs.as_ref().map_or(
        if apns.private_alerts {
            PrivacyLevel::Redacted
        } else {
            PrivacyLevel::Full
        },
        |p| p.effective_privacy(apns.private_alerts),
    );
    let mut live = live_state(
        state,
        shell,
        thread_id,
        status,
        shown.as_ref().map(|(l, _)| l),
        now,
        privacy != PrivacyLevel::Full,
    );
    if privacy == PrivacyLevel::Minimal {
        live.detail = match status {
            ShellStatus::Approval => "Needs your attention".into(),
            ShellStatus::Working => "Working".into(),
            ShellStatus::Failed => "Failed".into(),
            ShellStatus::Interrupted => "Stopped".into(),
            _ => "Finished".into(),
        };
        live.progress.action_kind = None;
        live.progress.action = None;
        live.progress.tasks = None;
    }
    if let Some(p) = &prefs {
        live.linger_s = Some(p.live_activity_linger_secs as i64);
    }
    let priority = match next_push(shown.as_ref(), &live, now) {
        NextPush::Now(priority) => priority,
        NextPush::Later(ms) => return (Some(Duration::from_millis(ms as u64)), covered),
        NextPush::Skip if live.ended() => return (None, covered),
        NextPush::Skip => {
            let wait = shown.as_ref().map_or(0, |(_, at)| at + HEARTBEAT_MS - now);
            if wait > 0 {
                return (Some(Duration::from_millis(wait as u64)), covered);
            }
            5
        }
    };
    // Only a move into waiting lights the phone up: an activity registered
    // while the app was open has nothing to tell it.
    let alert = shown
        .as_ref()
        .is_some_and(|(prev, _)| prev.status != live.status);
    let ended = live.ended();
    queue_live(apns, &db, thread_id, live, priority, alert, now);
    (
        (!ended).then_some(Duration::from_millis(HEARTBEAT_MS as u64)),
        covered,
    )
}

/// The thread is gone (deleted): its activities end, saying so.
fn end_removed(state: &SharedState, apns: &Arc<Apns>, thread_id: &str) {
    locked(&STARTED).remove(thread_id);
    let now = now_millis();
    let started = {
        let all = locked(&LIVE);
        let Some(entry) = all.get(thread_id).filter(|entry| !entry.tokens.is_empty()) else {
            return;
        };
        entry.sent.as_ref().map_or(now, |(live, _)| live.started_ms)
    };
    let live = LiveState {
        status: "idle",
        detail: "No longer in the list".into(),
        started_ms: started,
        ended_ms: Some(now),
        ..LiveState::default()
    };
    queue_live(apns, &state.store.db(), thread_id, live, 10, false, now);
}

/// Sets what the thread's activities are to show, and starts the task that
/// sends it unless one is at work (which then sends this instead of what it
/// had: only the newest state matters).
fn queue_live(
    apns: &Arc<Apns>,
    db: &Db,
    thread_id: &str,
    live: LiveState,
    priority: u8,
    alert: bool,
    now: i64,
) {
    let mut all = locked(&LIVE);
    let Some(entry) = all.get_mut(thread_id) else {
        return;
    };
    entry.desired = Some(Pending {
        live,
        priority,
        alert,
        at: now,
    });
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
            let Some(entry) = all.get_mut(&thread_id) else {
                return;
            };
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
        if trying
            .as_ref()
            .is_none_or(|(tried, _, _)| *tried != pending)
        {
            trying = Some((pending.clone(), now, 0));
        }
        let mut payload = activity_payload(&pending.live, now, pending.alert);
        payload["aps"]["timestamp"] = json!(stamp);
        // Whether a token is still owed this push, and Apple asked to slow down.
        let (mut owed, mut throttled) = (false, false);
        for t in &tokens {
            match apns
                .send_live(&t.token, t.sandbox, &payload, pending.priority)
                .await
            {
                Ok(()) => {
                    tracing::info!(thread = %thread_id, priority = pending.priority, status = pending.live.status, "live activity updated")
                }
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
        let given_up = owed
            && now_millis() - since
                > if ended {
                    ACTIVITY_LINGER_S * 1000
                } else {
                    UPDATE_GIVEN_UP_MS
                };
        if owed && !given_up {
            let wait = if throttled {
                THROTTLE_PAUSE
            } else {
                Duration::from_secs(RETRY_AFTER_S[(failures - 1).min(RETRY_AFTER_S.len() - 1)])
            };
            tokio::time::sleep(wait).await;
            continue;
        }
        let over = {
            let mut all = locked(&LIVE);
            let Some(entry) = all.get_mut(&thread_id) else {
                return;
            };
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
                let _ = db.with(|c| {
                    c.execute(
                        "DELETE FROM push_activities WHERE token = ?1",
                        params![t.token],
                    )
                });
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
fn start_activities(
    state: &SharedState,
    apns: &Arc<Apns>,
    shell: &ThreadShell,
    thread_id: &str,
    previous: ShellStatus,
    status: ShellStatus,
) -> HashSet<String> {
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
    let have: HashSet<String> = activity_tokens(thread_id)
        .into_iter()
        .chain(activity_tokens(FLEET_KEY))
        .map(|t| t.session)
        .collect();
    let targets: Vec<ActivityToken> = {
        let starts = start_tokens(&db).unwrap_or_default();
        let mut started = locked(&STARTED);
        let done = started.entry(thread_id.to_owned()).or_default();
        starts
            .into_iter()
            .filter(|t| {
                if have.contains(&t.session) || state.connections.is_live(&t.session) {
                    return false;
                }
                let (prefs, _) = load_device_prefs(&db, &t.session);
                if let Some(p) = prefs {
                    if p.is_paused(now_millis()) || p.is_muted(thread_id, shell.project_id.as_str())
                    {
                        return false;
                    }
                    match p.live_activity_mode {
                        LiveActivityPolicy::Off | LiveActivityPolicy::Fleet => return false,
                        LiveActivityPolicy::AttentionOnly if !asks => return false,
                        _ => {}
                    }
                }
                done.insert(t.token.clone())
            })
            .collect()
    };
    if targets.is_empty() {
        return HashSet::new();
    }
    let now = now_millis();
    let private = apns.private_alerts;
    let live = live_state(state, shell, thread_id, status, None, now, private);
    // What goes through Apple says no more than an alert would.
    let title = if private {
        state.environment.label.clone()
    } else {
        clip_title(&shell.title)
    };
    let mut attributes = json!({ "threadId": thread_id, "title": title, "project": "", "serverId": state.environment.environment_id });
    if !private {
        attributes["project"] = json!(clip_title(&project_shown(
            &state.store,
            shell.project_id.as_str(),
            &shell.title
        )));
        if let Some(branch) = shell.branch.as_deref().filter(|b| !b.is_empty()) {
            attributes["branch"] = json!(clip_title(branch));
        }
    }
    let body = if status == ShellStatus::Approval {
        live.detail.clone()
    } else {
        "Working".to_owned()
    };
    let payload = Arc::new(start_payload(&live, attributes, now, &title, &body));
    let sessions: HashSet<String> = targets.iter().map(|t| t.session.clone()).collect();
    for t in targets {
        let (apns, db, payload, thread_id) = (
            apns.clone(),
            db.clone(),
            payload.clone(),
            thread_id.to_owned(),
        );
        tokio::spawn(async move {
            match apns.send_live(&t.token, t.sandbox, &payload, 10).await {
                Ok(()) => {
                    tracing::info!(thread = %thread_id, "live activity started");
                    locked(&UNREGISTERED_STARTS)
                        .insert((t.session.clone(), thread_id.clone()), now);
                    wake_for_activity_tokens(&apns, &db, &t.session).await;
                }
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

/// After a push-to-start succeeds, iOS spawns the Live Activity in SpringBoard
/// without waking the host app — so we follow up with one rate-limited silent
/// background push (`wakeReason: "harvestActivityTokens"`) so the app wakes
/// briefly and uploads the new activity's update token.
async fn wake_for_activity_tokens(apns: &Arc<Apns>, db: &Db, session_hash: &str) {
    let now = now_millis();
    let targets: Vec<PushDevice> = devices(db)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.sessions.iter().any(|s| s == session_hash))
        .collect();
    for device in targets {
        {
            let mut last = locked(&LAST_WAKE_MS);
            if last
                .get(&device.token)
                .is_some_and(|at| now - *at < WAKE_COOLDOWN_MS)
            {
                continue;
            }
            last.insert(device.token.clone(), now);
        }
        let wake = json!({
            "aps": { "content-available": 1 },
            "wakeReason": "harvestActivityTokens",
        });
        match apns
            .send_background(&device.token, device.sandbox, &wake)
            .await
        {
            Ok(()) => tracing::info!("sent follow-up wake to harvest activity token"),
            Err(SendError::Gone(_)) => {
                let _ = forget_token(db, &device.token);
            }
            Err(e) => tracing::debug!("follow-up wake push failed: {}", describe(e)),
        }
    }
}

/// Sends a silent background retraction push so closed devices immediately
/// clear stale delivered notifications and update the badge count.
fn send_retraction(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    thread_id: &str,
    badge: usize,
) {
    let db = state.store.db();
    let body = Arc::new(json!({
        "aps": { "content-available": 1, "badge": badge },
        "retractThreadId": thread_id,
    }));
    for device in devices(&db).unwrap_or_default() {
        if device.sessions.iter().any(|s| state.connections.is_live(s)) {
            continue;
        }
        let (apns, sends, body, db, thread_id) = (
            apns.clone(),
            sends.clone(),
            body.clone(),
            db.clone(),
            thread_id.to_owned(),
        );
        tokio::spawn(async move {
            let Ok(_permit) = sends.acquire().await else {
                return;
            };
            match apns
                .send_background(&device.token, device.sandbox, &body)
                .await
            {
                Ok(()) => tracing::debug!(thread = %thread_id, "retraction push sent"),
                Err(SendError::Gone(_)) => {
                    let _ = forget_token(&db, &device.token);
                }
                Err(e) => tracing::debug!("retraction push failed: {}", describe(e)),
            }
        });
    }
}

/// Builds the unified `FleetActivityAttributes.ContentState` JSON across all
/// active/attention threads on this server.
fn fleet_state(
    state: &SharedState,
    statuses: &HashMap<String, ShellStatus>,
    privacy: PrivacyLevel,
    now: i64,
) -> (LiveState, usize, usize) {
    let mut working = Vec::new();
    let mut waiting = Vec::new();
    let mut plan_ready = Vec::new();
    let mut failed = Vec::new();
    let mut total_subagents: u32 = 0;
    let mut total_done: u32 = 0;
    let mut total_tasks: u32 = 0;
    let mut earliest_started: Option<i64> = None;
    let mut earliest_reset: Option<i64> = None;
    let mut latest_ended: Option<i64> = None;

    for id in statuses.keys() {
        let Ok(Some(shell)) = crate::orchestration::projection::thread_shell(&state.store, id)
        else {
            continue;
        };
        if shell.archived_at.is_some() || shell.deleted_at.is_some() {
            continue;
        }
        let st = shell_status(&shell);
        total_subagents += shell.active_subagent_count.unwrap_or(0);
        let at = |t: &Option<Option<domovoi_model::typed::Timestamp>>| {
            t.as_ref()
                .and_then(Option::as_ref)
                .and_then(|s| crate::time_fmt::millis_from_iso(s.as_str()))
        };
        match st {
            ShellStatus::Approval => {
                if let Some(ms) =
                    at(&shell.activity_run_started_at).or_else(|| at(&shell.latest_run_started_at))
                {
                    earliest_started = Some(earliest_started.map_or(ms, |e| e.min(ms)));
                }
                waiting.push((id.clone(), shell));
            }
            ShellStatus::Working => {
                if let Some(ms) =
                    at(&shell.activity_run_started_at).or_else(|| at(&shell.latest_run_started_at))
                {
                    earliest_started = Some(earliest_started.map_or(ms, |e| e.min(ms)));
                }
                working.push((id.clone(), shell));
            }
            ShellStatus::Completed if shell.has_actionable_proposed_plan => {
                if let Some(ms) = at(&shell.latest_run_completed_at) {
                    latest_ended = Some(latest_ended.map_or(ms, |e| e.max(ms)));
                }
                plan_ready.push((id.clone(), shell));
            }
            ShellStatus::Failed => {
                if let Some(ms) = at(&shell.usage_limit_reset_at)
                    && ms > now
                {
                    earliest_reset = Some(earliest_reset.map_or(ms, |e| e.min(ms)));
                }
                if let Some(ms) = at(&shell.latest_run_completed_at) {
                    latest_ended = Some(latest_ended.map_or(ms, |e| e.max(ms)));
                }
                failed.push((id.clone(), shell));
            }
            ShellStatus::Completed | ShellStatus::Interrupted => {
                if let Some(ms) = at(&shell.latest_run_completed_at) {
                    latest_ended = Some(latest_ended.map_or(ms, |e| e.max(ms)));
                }
            }
            ShellStatus::Idle => {}
        }
    }

    let ordered: Vec<(String, ThreadShell, ShellStatus)> = waiting
        .iter()
        .cloned()
        .map(|(id, s)| (id, s, ShellStatus::Approval))
        .chain(
            working
                .iter()
                .cloned()
                .map(|(id, s)| (id, s, ShellStatus::Working)),
        )
        .chain(
            plan_ready
                .iter()
                .cloned()
                .map(|(id, s)| (id, s, ShellStatus::Completed)),
        )
        .chain(
            failed
                .iter()
                .cloned()
                .map(|(id, s)| (id, s, ShellStatus::Failed)),
        )
        .collect();

    let private = privacy != PrivacyLevel::Full;
    let mut focus_json = Value::Null;
    let mut focus_request: Option<&'static str> = None;
    let mut focus_detail = String::new();
    let mut focus_status: &'static str = "idle";

    if let Some((fid, fshell, fst)) = ordered.first() {
        let flive = live_state(state, fshell, fid, *fst, None, now, private);
        if let Some(tasks) = &flive.progress.tasks {
            total_done += tasks.done;
            total_tasks += tasks.total;
        }
        let project_title = if private {
            String::new()
        } else {
            clip_title(&project_shown(
                &state.store,
                fshell.project_id.as_str(),
                &fshell.title,
            ))
        };
        let shown_status = if *fst == ShellStatus::Completed && fshell.has_actionable_proposed_plan
        {
            "plan_ready"
        } else {
            flive.status
        };
        focus_status = flive.status;
        focus_request = flive.request;
        focus_detail = if privacy == PrivacyLevel::Minimal {
            match *fst {
                ShellStatus::Approval => "Needs your attention".into(),
                ShellStatus::Working => "Working".into(),
                ShellStatus::Failed => "Failed".into(),
                _ => "Finished".into(),
            }
        } else {
            flive.detail.clone()
        };
        let mut obj = json!({
            "threadId": fid,
            "serverId": state.environment.environment_id,
            "title": if private { state.environment.label.clone() } else { clip_title(&fshell.title) },
            "project": project_title,
            "status": shown_status,
            "detail": focus_detail,
            "startedAtMs": flive.started_ms as f64,
        });
        if let Some(r) = flive.request {
            obj["request"] = json!(r);
        }
        if let Some(rid) = &flive.request_id {
            obj["requestId"] = json!(rid);
        }
        if let Some(ak) = flive.approval_kind {
            obj["approvalKind"] = json!(ak);
        }
        if let Some(qid) = flive
            .question_id
            .as_ref()
            .filter(|_| !flive.options.is_empty())
        {
            obj["questionId"] = json!(qid);
            obj["options"] = flive.options.iter().map(|(l, _)| json!(l)).collect();
            obj["optionValues"] = flive.options.iter().map(|(_, v)| json!(v)).collect();
        }
        if privacy != PrivacyLevel::Minimal {
            if let Some(ak) = flive.progress.action_kind {
                obj["actionKind"] = json!(ak);
            }
            if let Some(act) = &flive.progress.action {
                obj["action"] = json!(act);
            }
            if let Some(tasks) = &flive.progress.tasks {
                obj["tasksDone"] = json!(tasks.done);
                obj["tasksTotal"] = json!(tasks.total);
            }
        }
        focus_json = obj;
    }

    let secondary: Vec<Value> = ordered
        .iter()
        .skip(1)
        .take(2)
        .map(|(sid, sshell, sst)| {
            let mut item = json!({
                "threadId": sid,
                "title": if private { "Agent".to_owned() } else { clip_title(&sshell.title) },
                "status": if *sst == ShellStatus::Completed && sshell.has_actionable_proposed_plan {
                    "plan_ready"
                } else {
                    sst.as_str()
                },
            });
            if *sst == ShellStatus::Approval {
                item["shortDetail"] = json!("Needs you");
            } else if *sst == ShellStatus::Working {
                item["shortDetail"] = json!("Working");
            }
            item
        })
        .collect();

    let all_done = working.is_empty() && waiting.is_empty();
    let mut json_state = json!({
        "workingCount": working.len(),
        "waitingCount": waiting.len(),
        "planReadyCount": plan_ready.len(),
        "failedCount": failed.len(),
        "activeSubagents": total_subagents,
        "secondary": secondary,
    });
    if !focus_json.is_null() {
        json_state["focus"] = focus_json;
    }
    if total_tasks > 0 {
        json_state["totalTasksDone"] = json!(total_done);
        json_state["totalTasksTotal"] = json!(total_tasks);
    }
    if let Some(ms) = earliest_started {
        json_state["earliestStartedAtMs"] = json!(ms as f64);
    }
    if let Some(ms) = earliest_reset {
        json_state["limitResetAtMs"] = json!(ms as f64);
    }
    if all_done {
        json_state["allDoneAtMs"] = json!(latest_ended.unwrap_or(now) as f64);
        locked(&FLEET_STARTED).clear();
    }

    let live = LiveState {
        status: if !waiting.is_empty() {
            "approval"
        } else if !working.is_empty() {
            "working"
        } else {
            focus_status
        },
        detail: focus_detail,
        started_ms: earliest_started.unwrap_or(now),
        ended_ms: all_done.then_some(latest_ended.unwrap_or(now)),
        request: focus_request,
        fleet_state: Some(json_state),
        ..LiveState::default()
    };
    (live, waiting.len(), working.len())
}

/// Updates all registered Fleet ("Mission Control") Live Activities.
fn update_fleet_activities(
    state: &SharedState,
    apns: &Arc<Apns>,
    statuses: &HashMap<String, ShellStatus>,
    alert: bool,
) -> Option<Duration> {
    let now = now_millis();
    let (shown, tokens) = {
        let all = locked(&LIVE);
        let Some(entry) = all.get(FLEET_KEY).filter(|entry| !entry.tokens.is_empty()) else {
            return None;
        };
        let shown = entry
            .desired
            .as_ref()
            .map(|p| (p.live.clone(), p.at))
            .or_else(|| entry.sent.clone());
        (shown, entry.tokens.clone())
    };
    let db = state.store.db();
    let sessions: Vec<String> = tokens.iter().map(|t| t.session.clone()).collect();
    let (prefs, _) = device_prefs(&db, &sessions);
    let privacy = prefs.as_ref().map_or(
        if apns.private_alerts {
            PrivacyLevel::Redacted
        } else {
            PrivacyLevel::Full
        },
        |p| p.effective_privacy(apns.private_alerts),
    );
    let (mut live, waiting_count, working_count) = fleet_state(state, statuses, privacy, now);
    if shown.is_none()
        && live.ended()
        && live.fleet_state.as_ref().is_none_or(|f| {
            f["failedCount"].as_u64().unwrap_or(0) == 0
                && f["planReadyCount"].as_u64().unwrap_or(0) == 0
        })
    {
        return None;
    }
    if let Some(p) = &prefs {
        live.linger_s = Some(p.live_activity_linger_secs as i64);
    }
    let priority = if alert || waiting_count > 0 || live.ended() {
        10
    } else {
        match next_push(shown.as_ref(), &live, now) {
            NextPush::Now(p) => p,
            NextPush::Later(ms) => return Some(Duration::from_millis(ms as u64)),
            NextPush::Skip if live.ended() => return None,
            NextPush::Skip => {
                let wait = shown.as_ref().map_or(0, |(_, at)| at + HEARTBEAT_MS - now);
                if wait > 0 {
                    return Some(Duration::from_millis(wait as u64));
                }
                5
            }
        }
    };
    if !alert
        && let Some((prev, at)) = &shown
        && prev.fleet_state == live.fleet_state
        && now - at < HEARTBEAT_MS
    {
        return Some(Duration::from_millis((at + HEARTBEAT_MS - now) as u64));
    }
    let send_alert = alert && waiting_count > 0;
    queue_live(apns, &db, FLEET_KEY, live, priority, send_alert, now);
    (working_count > 0 || waiting_count > 0).then_some(Duration::from_millis(HEARTBEAT_MS as u64))
}

/// Push-to-starts a Fleet Live Activity on closed devices with a `start_fleet`
/// token and no active Fleet activity. Returns the sessions started (so they
/// don't receive a duplicate alert banner).
fn start_fleet_activities(
    state: &SharedState,
    apns: &Arc<Apns>,
    statuses: &HashMap<String, ShellStatus>,
    shell: &ThreadShell,
    asks: bool,
) -> HashSet<String> {
    let db = state.store.db();
    let have: HashSet<String> = activity_tokens(FLEET_KEY)
        .into_iter()
        .map(|t| t.session)
        .collect();
    let targets: Vec<ActivityToken> = {
        let starts = start_tokens_of_kind(&db, "start_fleet").unwrap_or_default();
        let mut started = locked(&FLEET_STARTED);
        starts
            .into_iter()
            .filter(|t| {
                if have.contains(&t.session) || state.connections.is_live(&t.session) {
                    return false;
                }
                let (prefs, _) = load_device_prefs(&db, &t.session);
                if let Some(p) = prefs {
                    if p.is_paused(now_millis())
                        || p.is_muted(shell.id.as_str(), shell.project_id.as_str())
                    {
                        return false;
                    }
                    match p.live_activity_mode {
                        LiveActivityPolicy::Off | LiveActivityPolicy::PinnedOnly => return false,
                        LiveActivityPolicy::AttentionOnly if !asks => return false,
                        LiveActivityPolicy::AttentionOnly | LiveActivityPolicy::Fleet => {}
                    }
                } else {
                    match apns.activity_start {
                        StartPolicy::Off => return false,
                        StartPolicy::Approval if !asks => return false,
                        StartPolicy::Approval | StartPolicy::Always => {}
                    }
                }
                started.insert(t.token.clone())
            })
            .collect()
    };
    if targets.is_empty() {
        return HashSet::new();
    }
    let now = now_millis();
    let privacy = if apns.private_alerts {
        PrivacyLevel::Redacted
    } else {
        PrivacyLevel::Full
    };
    let (live, _, _) = fleet_state(state, statuses, privacy, now);
    let attrs = json!({
        "serverId": state.environment.environment_id,
        "serverLabel": state.environment.label,
    });
    let title = if apns.private_alerts {
        state.environment.label.clone()
    } else {
        clip_title(&shell.title)
    };
    let body = if asks {
        live.detail.clone()
    } else {
        "Working".to_owned()
    };
    let payload = Arc::new(start_payload(&live, attrs, now, &title, &body));
    let sessions: HashSet<String> = targets.iter().map(|t| t.session.clone()).collect();
    for t in targets {
        let (apns, db, payload) = (apns.clone(), db.clone(), payload.clone());
        tokio::spawn(async move {
            match apns.send_live(&t.token, t.sandbox, &payload, 10).await {
                Ok(()) => {
                    tracing::info!("fleet live activity started");
                    locked(&UNREGISTERED_STARTS)
                        .insert((t.session.clone(), FLEET_KEY.to_owned()), now);
                    wake_for_activity_tokens(&apns, &db, &t.session).await;
                }
                Err(e @ (SendError::Gone(_) | SendError::WrongHost)) => {
                    drop_activity(&db, &t.token);
                    locked(&FLEET_STARTED).remove(&t.token);
                    tracing::info!("fleet start token dropped ({})", describe(e));
                }
                Err(e) => {
                    locked(&FLEET_STARTED).remove(&t.token);
                    tracing::warn!("fleet start failed: {}", describe(e));
                }
            }
        });
    }
    sessions
}

/// What the thread's activity should show now. `last` is what it was last
/// sent, whose start time stands in when the thread has none; `private`
/// leaves out what the thread is about.
fn live_state(
    state: &SharedState,
    shell: &ThreadShell,
    thread_id: &str,
    status: ShellStatus,
    last: Option<&LiveState>,
    now: i64,
    private: bool,
) -> LiveState {
    let at = |t: &Option<Option<domovoi_model::typed::Timestamp>>| {
        t.as_ref()
            .and_then(Option::as_ref)
            .and_then(|at| crate::time_fmt::millis_from_iso(at.as_str()))
    };
    let started = at(&shell.activity_run_started_at)
        .or_else(|| at(&shell.latest_run_started_at))
        .or(last.map(|l| l.started_ms))
        .unwrap_or(now);
    let pending = shell
        .pending_runtime_request
        .as_ref()
        .filter(|_| status == ShellStatus::Approval);
    let secret_label = shell
        .pending_secret_request
        .as_deref()
        .filter(|_| status == ShellStatus::Approval);
    let question = pending.is_some_and(|p| p.kind == RuntimeRequestKind::UserInput);
    let items = state
        .store
        .records::<TurnItem>(thread_id)
        .unwrap_or_default();
    let asked = pending.and_then(|p| {
        items
            .iter()
            .find(|item| request_of(item) == Some(p.id.as_str()))
    });
    let approval_kind = if status == ShellStatus::Approval {
        if secret_label.is_some() {
            Some("secret")
        } else if question {
            Some("question")
        } else {
            asked
                .and_then(|item| match &**item {
                    TurnItem::ApprovalRequest(a) => {
                        let p = a.prompt.as_deref().unwrap_or("").to_lowercase();
                        if p.contains("file") || p.contains("write") || p.contains("edit") {
                            Some("file")
                        } else if p.contains("mcp") || p.contains("tool") {
                            Some("tool")
                        } else {
                            Some("command")
                        }
                    }
                    _ => None,
                })
                .or(Some("command"))
        }
    } else {
        None
    };
    let detail = match status {
        ShellStatus::Approval => {
            if let Some(label) = secret_label {
                if private {
                    "Needs a secret".into()
                } else {
                    first_line_clipped(&format!("Needs secret: {label}"), SUMMARY_CHARS)
                        .unwrap_or_else(|| "Needs a secret".into())
                }
            } else {
                let text = asked.and_then(|item| match &**item {
                    TurnItem::ApprovalRequest(a) => a
                        .prompt
                        .as_deref()
                        .or(a.reason.as_deref())
                        .and_then(|p| multi_line_clipped(p, 3, 240)),
                    TurnItem::UserInputRequest(q) => q
                        .questions
                        .first()
                        .and_then(|q| multi_line_clipped(&q.question, 2, SUMMARY_CHARS)),
                    _ => None,
                });
                let fallback = if question {
                    "Needs your answer"
                } else {
                    "Needs your approval"
                };
                if private {
                    fallback.into()
                } else {
                    text.unwrap_or_else(|| fallback.into())
                }
            }
        }
        ShellStatus::Working => String::new(),
        ShellStatus::Failed => {
            if shell
                .usage_limit_reset_at
                .as_ref()
                .and_then(Option::as_ref)
                .is_some()
            {
                "Paused for rate limit".into()
            } else {
                "Failed".into()
            }
        }
        ShellStatus::Interrupted => "Stopped".into(),
        _ if shell.has_actionable_proposed_plan => "Plan ready".into(),
        _ => "Finished".into(),
    };
    let ended = !matches!(status, ShellStatus::Working | ShellStatus::Approval);
    let run = shell
        .active_run_id
        .as_ref()
        .or(shell.latest_run_id.as_ref());
    let mut progress = live_progress(items.iter().map(|item| &**item), run);
    if progress.active_subagents == 0 {
        progress.active_subagents = shell.active_subagent_count.unwrap_or(0);
    }
    if !(ended && status == ShellStatus::Completed) {
        progress.summary = None;
    }
    let error = (status == ShellStatus::Failed)
        .then(|| {
            shell
                .last_error
                .as_ref()
                .and_then(Option::as_deref)
                .and_then(|e| first_line_clipped(e, SUMMARY_CHARS))
        })
        .flatten();
    // A question with a few answers to pick one from is answered with buttons.
    let (question_id, options) = asked
        .and_then(|item| match &**item {
            TurnItem::UserInputRequest(q) => offered(&q.questions),
            _ => None,
        })
        .map_or((None, Vec::new()), |(id, options)| (Some(id), options));
    let limit_reset_ms = (status == ShellStatus::Failed)
        .then(|| at(&shell.usage_limit_reset_at))
        .flatten();
    let request = if secret_label.is_some() {
        Some("secret")
    } else {
        pending.map(|_| if question { "question" } else { "approval" })
    };
    let live = LiveState {
        status: status.as_str(),
        detail,
        started_ms: started,
        ended_ms: ended.then(|| at(&shell.latest_run_completed_at).unwrap_or(now)),
        request,
        request_id: pending.map(|p| p.id.as_str().to_owned()),
        question_id,
        options,
        progress,
        error,
        title: (!private).then(|| clip_title(&shell.title)),
        approval_kind,
        plan_ready: ended && shell.has_actionable_proposed_plan,
        limit_reset_ms,
        fleet_state: None,
        linger_s: None,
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
    let options: Vec<(String, String)> = q
        .options
        .iter()
        .map(|o| {
            (
                domovoi_model::typed::clip_chars(&o.label, OPTION_CHARS),
                o.value.clone().unwrap_or_else(|| o.label.clone()),
            )
        })
        .collect();
    options
        .iter()
        .all(|(label, value)| !label.is_empty() && value.chars().count() <= OPTION_VALUE_CHARS)
        .then(|| (q.id.clone(), options))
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
    items
        .into_iter()
        .find(|item| request_of(item) == Some(request_id))
}

/// A pending question answered by typing: exactly one question, without
/// options. Its id and text.
pub(crate) fn free_text_question(
    state: &SharedState,
    thread_id: &str,
    request_id: &str,
) -> Option<(String, String)> {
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
    state
        .store
        .thread_ids()
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// What every thread shows as the notifier starts: its status and its pull requests.
fn seed(
    state: &SharedState,
) -> (
    HashMap<String, ShellStatus>,
    HashMap<String, Vec<PullRequestSeen>>,
) {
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
    let Ok(Some(shell)) = crate::orchestration::projection::thread_shell(&state.store, thread_id)
    else {
        return;
    };
    let now = pull_requests_seen(&shell);
    let before = seen
        .insert(thread_id.to_owned(), now.clone())
        .unwrap_or_default();
    let title = if apns.private_alerts {
        state.environment.label.clone()
    } else {
        shell.title.clone()
    };
    let waiting = statuses
        .values()
        .filter(|s| **s == ShellStatus::Approval)
        .count();
    for body in pull_request_notices(&before, &now) {
        let urgency = pull_request_notice_urgency(&body);
        let mut alert = payload(
            &state.environment.environment_id,
            thread_id,
            &title,
            &body,
            waiting,
        );
        apply_urgency(&mut alert, urgency, urgency == NoticeUrgency::Passive);
        deliver_rich(
            state,
            apns,
            sends,
            Arc::new(alert),
            NoticeCategory::PullRequest,
            urgency,
            thread_id,
            shell.project_id.as_str(),
            &title,
            None,
            &body,
            waiting,
            None,
            None,
            None,
            None,
            0,
            &HashSet::new(),
        );
    }
}

/// Sends an alert when a snoozed thread's wake time arrives.
fn notify_snooze_woke(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    statuses: &HashMap<String, ShellStatus>,
    thread_id: &str,
) {
    let Ok(Some(shell)) = crate::orchestration::projection::thread_shell(&state.store, thread_id)
    else {
        return;
    };
    let title = if apns.private_alerts {
        state.environment.label.clone()
    } else {
        shell.title.clone()
    };
    let waiting = statuses
        .values()
        .filter(|s| **s == ShellStatus::Approval)
        .count();
    let body = "Snoozed thread woke up";
    let mut alert = payload(
        &state.environment.environment_id,
        thread_id,
        &title,
        body,
        waiting,
    );
    apply_urgency(&mut alert, NoticeUrgency::Active, false);
    deliver_rich(
        state,
        apns,
        sends,
        Arc::new(alert),
        NoticeCategory::SnoozeWoke,
        NoticeUrgency::Active,
        thread_id,
        shell.project_id.as_str(),
        &title,
        None,
        body,
        waiting,
        None,
        None,
        None,
        None,
        0,
        &HashSet::new(),
    );
}

/// Sends what a bot asks its owner on an item of its work.
fn notify_asked(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    statuses: &HashMap<String, ShellStatus>,
    asking: &crate::bots::items::Asking,
) {
    let (title, body) = if apns.private_alerts {
        (state.environment.label.as_str(), "A bot needs you")
    } else {
        (asking.bot_name.as_str(), asking.body.as_str())
    };
    let waiting = statuses
        .values()
        .filter(|s| **s == ShellStatus::Approval)
        .count();
    let mut alert = payload(
        &state.environment.environment_id,
        &asking.thread_id,
        title,
        body,
        waiting,
    );
    apply_urgency(&mut alert, NoticeUrgency::TimeSensitive, false);
    deliver_rich(
        state,
        apns,
        sends,
        Arc::new(alert),
        NoticeCategory::Question,
        NoticeUrgency::TimeSensitive,
        &asking.thread_id,
        &asking.project_id,
        title,
        None,
        body,
        waiting,
        None,
        None,
        None,
        None,
        0,
        &HashSet::new(),
    );
}

/// Sends an alert to every device whose app is closed, evaluating per-device
/// preferences, quiet thresholds, urgency levels, and E2EE encryption.
#[expect(clippy::too_many_arguments, reason = "notification delivery metadata")]
fn deliver_rich(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    fallback_payload: Arc<Value>,
    category: NoticeCategory,
    default_urgency: NoticeUrgency,
    thread_id: &str,
    project_id: &str,
    title: &str,
    subtitle: Option<&str>,
    body: &str,
    badge: usize,
    apns_category: Option<&str>,
    request_id: Option<&str>,
    question_id: Option<&str>,
    widget_delta: Option<Value>,
    turn_duration_secs: u32,
    skip: &HashSet<String>,
) {
    let db = state.store.db();
    let now = now_millis();
    for device in devices(&db).unwrap_or_default() {
        // An open app (any of the device's sessions has a socket) notifies itself.
        if device
            .sessions
            .iter()
            .any(|s| state.connections.is_live(s) || skip.contains(s))
        {
            continue;
        }
        let (prefs, e2ee_key) = device_prefs(&db, &device.sessions);
        let (urgency, silent_sound) = if let Some(p) = &prefs {
            let about = NoticeAbout {
                category,
                thread_id,
                project_id,
                turn_secs: turn_duration_secs,
            };
            match p.decide(&about, now) {
                Some(urgency) => (urgency, urgency == NoticeUrgency::Passive),
                None => continue,
            }
        } else {
            (default_urgency, false)
        };
        let payload_value = if let Some(pub_key) = e2ee_key.as_deref() {
            match encrypt_apns_payload(
                pub_key,
                &state.environment.environment_id,
                thread_id,
                title,
                subtitle,
                body,
                badge,
                urgency,
                silent_sound,
                apns_category,
                request_id,
                question_id,
                widget_delta.clone(),
            ) {
                Ok(enc_payload) => enc_payload,
                Err(e) => {
                    tracing::warn!("push E2EE failed ({e}); skipping plaintext fallback");
                    continue;
                }
            }
        } else {
            let mut plain = (*fallback_payload).clone();
            apply_urgency(&mut plain, urgency, silent_sound);
            plain
        };
        let (apns, sends, payload_value, db, thread_id, body) = (
            apns.clone(),
            sends.clone(),
            payload_value,
            db.clone(),
            thread_id.to_owned(),
            body.to_owned(),
        );
        tokio::spawn(async move {
            let Ok(_permit) = sends.acquire().await else {
                return;
            };
            match apns
                .deliver(&device.token, device.sandbox, &payload_value, &thread_id)
                .await
            {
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
fn check(
    state: &SharedState,
    apns: &Arc<Apns>,
    sends: &Arc<tokio::sync::Semaphore>,
    statuses: &mut HashMap<String, ShellStatus>,
    thread_id: &str,
) -> Option<Duration> {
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
    let waiting = statuses
        .values()
        .filter(|s| **s == ShellStatus::Approval)
        .count();
    let (later, mut covered) = update_activities(state, apns, &shell, thread_id, status);
    // When leaving Approval (answered on Mac or another device), clear stale notifications.
    if previous == ShellStatus::Approval && status != ShellStatus::Approval {
        send_retraction(state, apns, sends, thread_id, waiting);
        let unreg: Vec<(String, String)> = locked(&UNREGISTERED_STARTS)
            .keys()
            .filter(|(_, k)| k == thread_id)
            .cloned()
            .collect();
        for key in unreg {
            locked(&UNREGISTERED_STARTS).remove(&key);
        }
    }
    let asks = status == ShellStatus::Approval && previous != ShellStatus::Approval;
    if asks || (status == ShellStatus::Working && previous != ShellStatus::Working) {
        covered.extend(start_fleet_activities(state, apns, statuses, &shell, asks));
        covered.extend(start_activities(
            state, apns, &shell, thread_id, previous, status,
        ));
    }
    // Sessions holding an active Fleet Live Activity alerted on blocking transitions
    // are also covered (zero double-ding).
    let fleet_sessions: HashSet<String> = activity_tokens(FLEET_KEY)
        .into_iter()
        .map(|t| t.session)
        .collect();
    if asks && !fleet_sessions.is_empty() {
        let _ = update_fleet_activities(state, apns, statuses, true);
        covered.extend(fleet_sessions);
    } else if matches!(status, ShellStatus::Completed | ShellStatus::Failed)
        && !fleet_sessions.is_empty()
    {
        covered.extend(fleet_sessions);
    }
    let Some(spec) = rich_notice(Some(previous), &shell).filter(|spec| {
        spec.category != NoticeCategory::Completed
            || !crate::scheduled_tasks::is_silent_run(&state.store, thread_id)
    }) else {
        return later;
    };
    let title = if apns.private_alerts {
        state.environment.label.clone()
    } else {
        shell.title.clone()
    };
    let project_title = (!apns.private_alerts)
        .then(|| project_shown(&state.store, shell.project_id.as_str(), &shell.title));
    let subtitle = match &project_title {
        Some(p) if !p.is_empty() => Some(format!("{p} · {}", state.environment.label)),
        _ => Some(state.environment.label.clone()),
    };
    let mut alert = payload(
        &state.environment.environment_id,
        thread_id,
        &title,
        spec.body,
        waiting,
    );
    let mut apns_category: Option<&str> = None;
    let mut req_id: Option<String> = None;
    let mut q_id: Option<String> = None;
    let mut alert_body = spec.body.to_owned();
    // An approval (not a question or secret) can be answered from the alert.
    let pending = shell
        .pending_runtime_request
        .as_ref()
        .filter(|_| status == ShellStatus::Approval && shell.pending_secret_request.is_none());
    if let Some(pending) = pending.filter(|p| p.kind != RuntimeRequestKind::UserInput) {
        let request_id = pending.id.as_str();
        let prompt = (!apns.private_alerts)
            .then(|| request_prompt(state, thread_id, request_id))
            .flatten();
        alert = approval_payload(alert, request_id, prompt.as_deref());
        apns_category = Some("APPROVAL");
        req_id = Some(request_id.to_owned());
        if let Some(b) = alert["aps"]["alert"]["body"].as_str() {
            alert_body = b.to_owned();
        }
    } else if let Some(pending) = pending
        && let Some((question_id, question)) =
            free_text_question(state, thread_id, pending.id.as_str())
    {
        // One question with a typed answer: replied to from the alert.
        let shown = (!apns.private_alerts).then_some(question.as_str());
        alert = question_payload(alert, pending.id.as_str(), &question_id, shown);
        apns_category = Some("QUESTION");
        req_id = Some(pending.id.as_str().to_owned());
        q_id = Some(question_id);
        if let Some(b) = alert["aps"]["alert"]["body"].as_str() {
            alert_body = b.to_owned();
        }
    } else if let Some(label) = shell.pending_secret_request.as_deref()
        && !apns.private_alerts
    {
        alert_body = format!("Needs a secret: {label}");
        alert["aps"]["alert"]["body"] = json!(alert_body);
    }
    let turn_duration_secs = turn_secs(&shell);
    let widget_delta = Some(json!({
        "serverId": state.environment.environment_id,
        "threadId": thread_id,
        "title": clip_title(&shell.title),
        "projectId": shell.project_id.as_str(),
        "projectTitle": project_title.unwrap_or_default(),
        "status": status.as_str(),
        "requestId": req_id,
        "planReady": shell.has_actionable_proposed_plan,
        "waitingCount": waiting,
        "badge": waiting,
    }));
    deliver_rich(
        state,
        apns,
        sends,
        Arc::new(alert),
        spec.category,
        spec.urgency,
        thread_id,
        shell.project_id.as_str(),
        &title,
        subtitle.as_deref(),
        &alert_body,
        waiting,
        apns_category,
        req_id.as_deref(),
        q_id.as_deref(),
        widget_delta,
        turn_duration_secs,
        &covered,
    );
    later
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::AlertMode;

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
        let header: Value = serde_json::from_slice(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(parts[0])
                .unwrap(),
        )
        .unwrap();
        assert_eq!(header, json!({ "alg": "ES256", "kid": "KEY123" }));
        let claims: Value = serde_json::from_slice(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(parts[1])
                .unwrap(),
        )
        .unwrap();
        assert_eq!(claims["iss"], "TEAM456");
        assert_eq!(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(parts[2])
                .unwrap()
                .len(),
            64,
            "raw r||s signature"
        );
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
        let working = LiveState {
            status: "working",
            started_ms: 1_000,
            ..LiveState::default()
        };
        let live = activity_payload(&working, 5_000, false);
        assert_eq!(
            (
                live["aps"]["event"].as_str(),
                live["aps"]["content-state"]["status"].as_str()
            ),
            (Some("update"), Some("working"))
        );
        assert_eq!(live["aps"]["content-state"]["startedAtMs"], 1000.0);
        assert!(live["aps"]["dismissal-date"].is_null());
        assert_eq!(
            live["aps"]["stale-date"].as_i64(),
            Some(5 + ACTIVITY_STALE_S)
        );
        assert!(
            live["aps"]["content-state"]["action"].is_null(),
            "what is not known is left out"
        );
        let done = LiveState {
            status: "completed",
            detail: "Finished".into(),
            started_ms: 1_000,
            ended_ms: Some(4_000),
            ..LiveState::default()
        };
        let done = activity_payload(&done, 5_000, false);
        assert_eq!(
            (
                done["aps"]["event"].as_str(),
                done["aps"]["dismissal-date"].as_i64()
            ),
            (Some("end"), Some(5 + ACTIVITY_LINGER_S))
        );
        assert_eq!(done["aps"]["content-state"]["endedAtMs"], 4000.0);
        let token = |name: &str| ActivityToken {
            token: name.into(),
            sandbox: true,
            session: "s".into(),
        };
        remember_activity("tA", token("tok1"));
        remember_activity("tA", token("tok1"));
        assert_eq!(
            activity_tokens("tA").len(),
            1,
            "registering twice keeps one"
        );
        forget_activity("tok1");
        assert!(activity_tokens("tA").is_empty());
        // More than a thread's share: the oldest make room.
        let dropped: Vec<String> = (0..=TOKENS_PER_THREAD)
            .flat_map(|i| remember_activity("tB", token(&format!("b{i}"))))
            .collect();
        assert_eq!(dropped, vec!["b0".to_owned()]);
        (1..=TOKENS_PER_THREAD).for_each(|i| forget_activity(&format!("b{i}")));
        let approval = approval_payload(
            payload("env", "t1", "Fix tests", "Needs your approval", 1),
            "rq",
            Some(&format!("cargo test {}", "x".repeat(300))),
        );
        assert_eq!(approval["aps"]["category"], "APPROVAL");
        assert_eq!(approval["requestId"], "rq");
        let body = approval["aps"]["alert"]["body"].as_str().unwrap();
        assert!(
            body.starts_with("Needs your approval: cargo test")
                && body.ends_with('…')
                && body.chars().count() < 200,
            "{body}"
        );
        assert_eq!(
            approval_payload(
                payload("env", "t1", "T", "Needs your approval", 1),
                "rq",
                None
            )["aps"]["alert"]["body"],
            "Needs your approval"
        );
    }

    fn progressing() -> LiveState {
        LiveState {
            status: "working",
            started_ms: 1_000,
            progress: LiveProgress {
                action_kind: Some("command"),
                action: Some("cargo test".into()),
                tasks: Some(domovoi_model::typed::TaskCount {
                    done: 2,
                    total: 5,
                    current: "Fix the parser".into(),
                }),
                summary: None,
                ..LiveProgress::default()
            },
            ..LiveState::default()
        }
    }

    #[test]
    fn activities_carry_progress_and_keep_it_private_when_asked() {
        let p = activity_payload(&progressing(), 5_000, false);
        let state = &p["aps"]["content-state"];
        assert_eq!(
            (state["actionKind"].as_str(), state["action"].as_str()),
            (Some("command"), Some("cargo test"))
        );
        assert_eq!(
            (
                state["tasksDone"].as_u64(),
                state["tasksTotal"].as_u64(),
                state["taskCurrent"].as_str()
            ),
            (Some(2), Some(5), Some("Fix the parser"))
        );
        let private = activity_payload(&progressing().private(), 5_000, false);
        let state = &private["aps"]["content-state"];
        assert_eq!(
            state["actionKind"], "command",
            "the kind of step still shows"
        );
        assert!(
            state["action"].is_null() && state["taskCurrent"].is_null(),
            "{state}"
        );
        assert_eq!(state["tasksTotal"], 5);

        let question = LiveState {
            status: "approval",
            detail: "What should the branch be called?".into(),
            request: Some("question"),
            ..progressing()
        };
        let asked = activity_payload(&question, 5_000, true);
        assert_eq!(asked["aps"]["content-state"]["request"], "question");
        assert_eq!(asked["aps"]["alert"]["title"], "Needs your answer");
        assert!(
            activity_payload(&question, 5_000, false)["aps"]["alert"].is_null(),
            "no alert unless the status just changed"
        );

        let summary = LiveState {
            status: "completed",
            progress: LiveProgress {
                summary: Some(domovoi_model::typed::clip_chars(
                    &"ż".repeat(4000),
                    SUMMARY_CHARS,
                )),
                ..progressing().progress
            },
            ..progressing()
        };
        assert!(
            activity_payload(&summary, 5_000, false).to_string().len() < 4096,
            "clipped text stays inside APNs' limit"
        );
    }

    #[test]
    fn an_activity_names_its_request_and_offers_a_questions_answers() {
        let approval = LiveState {
            status: "approval",
            request: Some("approval"),
            request_id: Some("rq1".into()),
            ..progressing()
        };
        let p = activity_payload(&approval, 5_000, false);
        assert_eq!(p["aps"]["content-state"]["requestId"], "rq1");
        assert_eq!(
            p["aps"]["relevance-score"], 100,
            "waiting on the user comes first"
        );
        assert_eq!(
            activity_payload(&progressing(), 5_000, false)["aps"]["relevance-score"],
            50
        );

        let option = |label: &str, value: Option<&str>| domovoi_model::typed::QuestionOption {
            label: label.into(),
            description: String::new(),
            value: value.map(str::to_owned),
            preview: None,
        };
        let question =
            |options: Vec<domovoi_model::typed::QuestionOption>, multi: bool| UserInputQuestion {
                id: "q1".into(),
                header: String::new(),
                question: "Which?".into(),
                options,
                multi_select: multi.then_some(true),
                allow_custom_answer: None,
                initial_answer: None,
                required: None,
                url: None,
            };
        let two = vec![option("Keep it", Some("keep")), option("Remove it", None)];
        assert_eq!(
            offered(&[question(two.clone(), false)]),
            Some((
                "q1".into(),
                vec![
                    ("Keep it".into(), "keep".into()),
                    ("Remove it".into(), "Remove it".into())
                ]
            ))
        );
        assert_eq!(
            offered(&[question(two.clone(), true)]),
            None,
            "several answers at once need the app"
        );
        assert_eq!(
            offered(&[question(two.clone(), false), question(two.clone(), false)]),
            None,
            "so do several questions"
        );
        assert_eq!(
            offered(&[question(vec![], false)]),
            None,
            "and one answered by typing"
        );
        assert_eq!(
            offered(&[question(
                vec![
                    option("A", Some(&"x".repeat(OPTION_VALUE_CHARS + 1))),
                    option("B", None)
                ],
                false
            )]),
            None
        );

        let asked = LiveState {
            status: "approval",
            request: Some("question"),
            request_id: Some("rq2".into()),
            question_id: Some("q1".into()),
            options: vec![
                ("Keep it".into(), "keep".into()),
                ("Remove it".into(), "Remove it".into()),
            ],
            ..progressing()
        };
        let state = &activity_payload(&asked, 5_000, false)["aps"]["content-state"];
        assert_eq!(
            (
                &state["questionId"],
                &state["options"],
                &state["optionValues"]
            ),
            (
                &json!("q1"),
                &json!(["Keep it", "Remove it"]),
                &json!(["keep", "Remove it"])
            )
        );
        let private = &activity_payload(&asked.private(), 5_000, false)["aps"]["content-state"];
        assert!(
            private["options"].is_null() && private["questionId"].is_null(),
            "what a question offers stays private: {private}"
        );
        assert_eq!(private["requestId"], "rq2");
    }

    #[test]
    fn a_start_carries_the_thread_and_an_alert() {
        let approval = LiveState {
            status: "approval",
            detail: "git push".into(),
            request: Some("approval"),
            request_id: Some("rq1".into()),
            ..progressing()
        };
        let attributes =
            json!({ "threadId": "t1", "title": "Fix tests", "project": "app", "serverId": "env" });
        let p = start_payload(
            &approval,
            attributes.clone(),
            5_000,
            "Fix tests",
            "git push",
        );
        let aps = &p["aps"];
        assert_eq!(
            (aps["event"].as_str(), aps["attributes-type"].as_str()),
            (Some("start"), Some("AgentActivityAttributes"))
        );
        assert_eq!(aps["attributes"], attributes);
        assert_eq!(
            aps["alert"],
            json!({ "title": "Fix tests", "body": "git push", "sound": "default" })
        );
        assert_eq!(aps["content-state"]["requestId"], "rq1");
        assert!(aps["stale-date"].as_i64().is_some() && aps["input-push-token"] == 1);
        let working = start_payload(&progressing(), attributes, 5_000, "Fix tests", "Working");
        assert!(
            working["aps"]["alert"]["sound"].is_null(),
            "a turn that only started makes no sound"
        );
        assert_eq!(StartPolicy::parse("always"), Ok(StartPolicy::Always));
        assert!(StartPolicy::parse("sometimes").is_err());
    }

    #[test]
    fn progress_is_held_back_but_a_status_change_is_not() {
        let working = progressing();
        assert_eq!(next_push(None, &working, 0), NextPush::Now(5));
        let last = (working.clone(), 10_000);
        assert_eq!(
            next_push(Some(&last), &working, 11_000),
            NextPush::Skip,
            "nothing new"
        );
        let moved = LiveState {
            progress: LiveProgress {
                action: Some("cargo build".into()),
                ..working.progress.clone()
            },
            ..working.clone()
        };
        assert_eq!(
            next_push(Some(&last), &moved, 11_000),
            NextPush::Later(PROGRESS_INTERVAL_MS - 1_000)
        );
        assert_eq!(
            next_push(Some(&last), &moved, 10_000 + PROGRESS_INTERVAL_MS),
            NextPush::Now(5)
        );
        let approval = LiveState {
            status: "approval",
            ..working.clone()
        };
        assert_eq!(
            next_push(Some(&last), &approval, 11_000),
            NextPush::Now(10),
            "waiting on the user goes at once"
        );
        let done = LiveState {
            status: "completed",
            ..working.clone()
        };
        assert_eq!(next_push(Some(&last), &done, 11_000), NextPush::Now(10));
        assert_eq!(
            next_push(Some(&(approval, 10_000)), &working, 11_000),
            NextPush::Now(5),
            "back to work: no hurry"
        );
    }

    #[test]
    fn a_free_text_question_can_be_answered_from_the_alert() {
        let q = question_payload(
            payload("env", "t1", "Fix tests", "Needs your answer", 1),
            "rq",
            "name",
            Some("What should the branch be called?"),
        );
        assert_eq!(q["aps"]["category"], "QUESTION");
        assert_eq!(
            (q["requestId"].as_str(), q["questionId"].as_str()),
            (Some("rq"), Some("name"))
        );
        assert_eq!(
            q["aps"]["alert"]["body"],
            "What should the branch be called?"
        );
        let private = question_payload(
            payload("env", "t1", "Env", "Needs your answer", 1),
            "rq",
            "name",
            None,
        );
        assert_eq!(
            private["aps"]["alert"]["body"], "Needs your answer",
            "private alerts keep the question to themselves"
        );

        let questions =
            |asked: Value| -> Vec<UserInputQuestion> { serde_json::from_value(asked).unwrap() };
        let question = |id: &str, text: &str, options: Value| json!({ "id": id, "header": "Question", "question": text, "options": options });
        assert_eq!(
            only_free_text(&questions(json!([question("name", "Name?", json!([]))]))),
            Some(("name".into(), "Name?".into()))
        );
        let pick = question(
            "pick",
            "Pick",
            json!([{ "label": "A", "description": "A" }]),
        );
        assert_eq!(
            only_free_text(&questions(json!([pick]))),
            None,
            "options need the app"
        );
        let two = json!([
            question("a", "A?", json!([])),
            question("b", "B?", json!([]))
        ]);
        assert_eq!(
            only_free_text(&questions(two)),
            None,
            "several questions need the app"
        );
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
        assert_eq!(
            collapse("żółw").len(),
            32,
            "a header cannot carry non-ASCII text"
        );
        let title = "ż".repeat(500);
        let p = payload("env", &id, &title, "Failed", 0);
        assert_eq!(
            p["aps"]["alert"]["title"].as_str().unwrap().chars().count(),
            TITLE_CHARS
        );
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
        assert_eq!(
            devices(&db).unwrap(),
            vec![PushDevice {
                token: token.clone(),
                sessions: vec!["a".into(), "b".into()],
                sandbox: true
            }]
        );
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
        assert_eq!(
            start_tokens(&db).unwrap(),
            vec![ActivityToken {
                token: "c4".repeat(32),
                sandbox: true,
                session: "sa".into()
            }]
        );
        // After a restart the tokens are read back, each for its thread.
        locked(&LIVE).remove(thread);
        assert_eq!(load_activities(&db).unwrap(), vec![thread.to_owned()]);
        assert_eq!(
            activity_tokens(thread)
                .iter()
                .map(|t| t.session.as_str())
                .collect::<Vec<_>>(),
            vec!["sa", "sb"]
        );
        // Signing "sa" out drops its activity and its start token, not "sb"'s.
        forget_sessions(&db, &["sa".into()]).unwrap();
        assert_eq!(
            activity_tokens(thread),
            vec![ActivityToken {
                token: theirs.clone(),
                sandbox: false,
                session: "sb".into()
            }]
        );
        assert!(start_tokens(&db).unwrap().is_empty());
        db.with(|c| c.execute("DELETE FROM auth_sessions WHERE token_hash = 'sb'", []))
            .unwrap();
        forget_orphans(&db).unwrap();
        assert!(activity_tokens(thread).is_empty());
    }

    #[test]
    fn device_prefs_e2ee_and_fleet_activity_tokens_work() {
        let db = Db::open_in_memory().unwrap();
        db.with(|c| {
            c.execute(
                "INSERT INTO auth_sessions (token_hash, subject, scopes, permissions, created_at, expires_at, expires_at_ms) VALUES ('s1', 's', '[]', '[]', '', '', ?1)",
                params![now_millis() + 60_000],
            )
        })
        .unwrap();

        let prefs = DevicePushPrefs {
            completions: AlertMode::Off,
            min_completion_secs: 45,
            live_activity_linger_secs: 60,
            muted_threads: vec!["t-mute".into()],
            ..DevicePushPrefs::default()
        };
        let rng = ring::rand::SystemRandom::new();
        let recipient =
            ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::ECDH_P256, &rng)
                .unwrap();
        let pub_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(recipient.compute_public_key().unwrap().as_ref());
        save_device_prefs(&db, "s1", &prefs, Some(&pub_b64)).unwrap();

        let (loaded, key) = load_device_prefs(&db, "s1");
        assert_eq!(loaded, Some(prefs.clone()));
        assert_eq!(key.as_deref(), Some(pub_b64.as_str()));
        assert!(prefs.is_muted("t-mute", "p1"));
        assert_eq!(prefs.effective_privacy(true), PrivacyLevel::Redacted);

        // E2EE APNs envelope hides plaintext title/body/command and fits APNs 4 KB cap.
        let enc = encrypt_apns_payload(
            &pub_b64,
            "env1",
            "t1",
            "Confidential repo task",
            Some("secret-proj · Mac"),
            "Needs your approval: rm -rf prod",
            2,
            NoticeUrgency::TimeSensitive,
            false,
            Some("APPROVAL"),
            Some("rq1"),
            None,
            Some(json!({ "serverId": "env1", "threadId": "t1", "status": "approval", "waitingCount": 2 })),
        )
        .unwrap();
        let raw = enc.to_string();
        assert!(raw.len() < 4096, "payload too large: {}", raw.len());
        assert!(!raw.contains("Confidential repo task"));
        assert!(!raw.contains("rm -rf prod"));
        assert_eq!(enc["aps"]["mutable-content"], 1);
        assert_eq!(enc["aps"]["interruption-level"], "time-sensitive");
        assert_eq!(enc["aps"]["badge"], 2);

        // Fleet tokens persist independently of per-thread tokens.
        register_activity_kind(&db, "", "start_fleet", &"d1".repeat(32), true, "s1").unwrap();
        register_activity_kind(&db, "", "fleet", &"d2".repeat(32), true, "s1").unwrap();
        assert_eq!(start_tokens_of_kind(&db, "start_fleet").unwrap().len(), 1);
        locked(&LIVE).remove(FLEET_KEY);
        let loaded_keys = load_activities(&db).unwrap();
        assert!(loaded_keys.contains(&FLEET_KEY.to_owned()));
        assert_eq!(activity_tokens(FLEET_KEY).len(), 1);
        forget_sessions(&db, &["s1".into()]).unwrap();
        assert_eq!(load_device_prefs(&db, "s1"), (None, None));
        assert!(activity_tokens(FLEET_KEY).is_empty());
    }
}
