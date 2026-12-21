//! Account reports for a model service's key: its money balance and coding
//! plan usage. Both use one scheduling and persistence engine, so freshness,
//! spacing, backoff, credential isolation and refresh triggers are shared.
//!
//! These are reports from the account, not local usage: they change outside
//! Domovoi and are never worked out from this server's spend. The latest
//! successful report is kept per service, with the fingerprint of the key
//! that produced it, so a restarted server shows it with its age without
//! making a request.
//!
//! Reads are made only for a reason: a successful connection test, opening
//! Usage, an explicit refresh, and shortly after work on the service.
//! Freshness, spacing and backoff are enforced here, so several clients
//! asking for the same read cause one request.
//!
//! A reader is used only when every address of the service is the vendor's
//! own: a key for a proxy in front of DeepSeek or Z.ai is never sent to the
//! vendor. The requests go directly over HTTPS without following redirects.

use super::store::{self, Stored};
use domovoi_model::typed::{
    ServerProviderBalance, ServerProviderBalanceAmount, ServerProviderBalanceIssue,
    ServerProviderBalanceView, ServerProviderPlanUsage, ServerProviderPlanUsageAllowance,
    ServerProviderPlanUsageIssue, ServerProviderPlanUsageView, ServerProviderPlanUsageWindow,
    Timestamp,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const BALANCE_FILE: &str = "model-service-balances.json";
const USAGE_FILE: &str = "model-service-usage.json";
const FRESH: Duration = Duration::from_secs(15 * 60);
const AUTOMATIC_GAP: Duration = Duration::from_secs(2 * 60);
const MANUAL_GAP: Duration = Duration::from_secs(30);
const CHECK_GAP: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const BACKOFF_MINS: [u64; 4] = [1, 5, 15, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Balance,
    Usage,
}

/// A vendor account endpoint this server can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reader {
    DeepSeek,
    Zai,
}

impl Reader {
    fn named(name: &str) -> Option<Self> {
        match name {
            "deepseek" => Some(Self::DeepSeek),
            "zai" => Some(Self::Zai),
            _ => None,
        }
    }

    fn usable_for(self, which: Which) -> bool {
        matches!(
            (which, self),
            (Which::Balance, Self::DeepSeek) | (Which::Usage, Self::Zai)
        )
    }

    /// The only host the reader may send a key to.
    fn host(self) -> &'static str {
        match self {
            Self::DeepSeek => "api.deepseek.com",
            Self::Zai => "api.z.ai",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::DeepSeek => "https://api.deepseek.com/user/balance",
            Self::Zai => "https://api.z.ai/api/monitor/usage/quota/limit",
        }
    }
}

fn host_of(url: &str) -> Option<String> {
    reqwest::Url::parse(url)
        .ok()
        .filter(|u| u.scheme() == "https")
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
}

/// The reader for `service`: its preset declares one for `which`, and every
/// address it has is the vendor's own.
fn reader_for(service: &Stored, which: Which) -> Option<Reader> {
    let preset = super::presets::find(service.preset_id.as_deref()?)?;
    let declared = match which {
        Which::Balance => preset.balance.as_deref(),
        Which::Usage => preset.usage.as_deref(),
    }?;
    let reader = Reader::named(declared)?;
    if !reader.usable_for(which) {
        return None;
    }
    let urls = [
        service.endpoints.anthropic.as_ref().map(|a| a.url.as_str()),
        service.endpoints.responses.as_ref().map(|r| r.url.as_str()),
    ];
    let mut any = false;
    for url in urls.into_iter().flatten() {
        any = true;
        if host_of(url).as_deref() != Some(reader.host()) {
            return None;
        }
    }
    any.then_some(reader)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// A connection check just passed. Explicit, but two quick checks need
    /// not read twice.
    Check,
    /// Usage was opened. Only a stale value is read.
    Usage,
    /// Work was refused for balance or quota: a recent value is suspect.
    Refused,
    /// The user asked. It bypasses freshness, within a short floor.
    Manual,
    /// Work on the service finished: like Usage.
    AfterWork,
}

fn may_start(
    trigger: Trigger,
    fresh: bool,
    since_last: Option<Duration>,
    backing_off: bool,
    rejected: bool,
) -> bool {
    match trigger {
        Trigger::Check => !since_last.is_some_and(|age| age < CHECK_GAP),
        Trigger::Manual => !since_last.is_some_and(|age| age < MANUAL_GAP),
        Trigger::Usage | Trigger::AfterWork => {
            !fresh
                && !backing_off
                && !rejected
                && !since_last.is_some_and(|age| age < AUTOMATIC_GAP)
        }
        Trigger::Refused => {
            !backing_off && !rejected && !since_last.is_some_and(|age| age < MANUAL_GAP)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadIssue {
    CredentialRejected,
    TemporarilyUnavailable,
    InvalidResponse,
}

#[derive(Clone, Debug)]
struct FetchError {
    issue: ReadIssue,
    retry_after: Option<Duration>,
}

impl FetchError {
    fn rejected() -> Self {
        Self {
            issue: ReadIssue::CredentialRejected,
            retry_after: None,
        }
    }

    fn temporary(retry_after: Option<Duration>) -> Self {
        Self {
            issue: ReadIssue::TemporarilyUnavailable,
            retry_after,
        }
    }

    fn invalid() -> Self {
        Self {
            issue: ReadIssue::InvalidResponse,
            retry_after: None,
        }
    }
}

#[derive(Clone)]
struct RawResponse {
    status: u16,
    retry_after: Option<Duration>,
    body: Vec<u8>,
}

impl RawResponse {
    fn success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

fn http_client() -> Result<reqwest::Client, FetchError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| FetchError::temporary(None))
}

async fn fetch(reader: Reader, key: &str) -> Result<RawResponse, FetchError> {
    #[cfg(test)]
    if let Some(result) = tests::take_test_fetch(key).await {
        return result;
    }
    let client = http_client()?;
    let response = client
        .get(reader.endpoint())
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| FetchError::temporary(None))?;
    let status = response.status().as_u16();
    if matches!(status, 401 | 403) {
        return Err(FetchError::rejected());
    }
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    if response
        .content_length()
        .is_some_and(|len| len > MAX_RESPONSE_BYTES as u64)
    {
        return Err(if status == 429 || status >= 500 {
            FetchError::temporary(retry_after)
        } else {
            FetchError::invalid()
        });
    }
    let body = capped_body(response, status, retry_after).await?;
    Ok(RawResponse {
        status,
        retry_after,
        body,
    })
}

/// The body, read chunk by chunk: one sent without a length stops at
/// [`MAX_RESPONSE_BYTES`] rather than being held whole first.
async fn capped_body(
    mut response: reqwest::Response,
    status: u16,
    retry_after: Option<Duration>,
) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| FetchError::temporary(None))?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(if status == 429 || status >= 500 {
                FetchError::temporary(retry_after)
            } else {
                FetchError::invalid()
            });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Clone, Serialize, Deserialize)]
struct BalanceReport {
    balance: ServerProviderBalance,
}

#[derive(Clone, Serialize, Deserialize)]
struct UsageReport {
    usage: ServerProviderPlanUsage,
}

#[derive(Clone, Serialize, Deserialize)]
struct Saved<R> {
    credential: String,
    #[serde(default)]
    revision: u64,
    #[serde(flatten)]
    report: R,
}

struct Entry<R> {
    /// The fingerprint of the key everything here is about.
    credential: String,
    revision: u64,
    report: Option<R>,
    refreshing: bool,
    attempt: u64,
    last_attempt: Option<Instant>,
    failures: u32,
    not_before: Option<Instant>,
    issue: Option<ReadIssue>,
    /// The endpoint rejected this key; automatic reads wait for another key
    /// or an explicit refresh.
    rejected: bool,
}

impl<R> Default for Entry<R> {
    fn default() -> Self {
        Self {
            credential: String::new(),
            revision: 0,
            report: None,
            refreshing: false,
            attempt: 0,
            last_attempt: None,
            failures: 0,
            not_before: None,
            issue: None,
            rejected: false,
        }
    }
}

impl<R> Entry<R> {
    /// Drops what belongs to another key or destination, which also covers a
    /// key or address changed while the server was stopped. An old saved
    /// report without a revision (the first balance format) adopts the
    /// current revision once. Returns whether the entry changed.
    fn align(&mut self, credential: &str, revision: u64) -> bool {
        if self.credential == credential {
            if self.revision == 0 && self.report.is_some() {
                self.revision = revision;
                return true;
            }
            if self.revision == revision {
                return false;
            }
        }
        *self = Self {
            credential: credential.to_owned(),
            revision,
            attempt: self.attempt.wrapping_add(1),
            ..Self::default()
        };
        true
    }
}

struct Collector<R> {
    file: PathBuf,
    entries: Mutex<HashMap<String, Entry<R>>>,
}

fn open_collector<R: DeserializeOwned>(userdata: &Path, file: &str) -> Arc<Collector<R>> {
    let path = userdata.join(file);
    let saved: BTreeMap<String, Saved<R>> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let entries = saved
        .into_iter()
        .map(|(id, saved)| {
            (
                id,
                Entry {
                    credential: saved.credential,
                    revision: saved.revision,
                    report: Some(saved.report),
                    ..Entry::default()
                },
            )
        })
        .collect();
    Arc::new(Collector {
        file: path,
        entries: Mutex::new(entries),
    })
}

impl<R: Clone + Serialize> Collector<R> {
    fn persist(&self, entries: &HashMap<String, Entry<R>>) {
        let saved: BTreeMap<&String, Saved<R>> = entries
            .iter()
            .filter_map(|(id, e)| {
                e.report.as_ref().map(|report| {
                    (
                        id,
                        Saved {
                            credential: e.credential.clone(),
                            revision: e.revision,
                            report: report.clone(),
                        },
                    )
                })
            })
            .collect();
        if saved.is_empty() {
            let _ = std::fs::remove_file(&self.file);
            return;
        }
        let Ok(text) = serde_json::to_string_pretty(&saved) else {
            return;
        };
        let tmp = self.file.with_extension("json.tmp");
        let written = crate::util::create_private(&tmp, false)
            .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()))
            .and_then(|()| std::fs::rename(&tmp, &self.file));
        if let Err(error) = written {
            tracing::warn!(%error, "could not remember model service account reports");
        }
    }
}

trait Kind: 'static {
    type Report: Clone + Serialize + DeserializeOwned + Send + 'static;
    type Issue: Clone + PartialEq + Eq + Send + 'static;
    type View;

    fn which() -> Which;
    fn at(userdata: &Path) -> Arc<Collector<Self::Report>>;
    fn parse(reader: Reader, response: RawResponse) -> Result<Self::Report, FetchError>;
    fn checked_at<'a>(report: &'a Self::Report) -> &'a str;
    fn set_checked_at(report: &mut Self::Report, at: Timestamp);
    fn model_issue(issue: ReadIssue) -> Self::Issue;
    fn view(report: Option<Self::Report>, refreshing: bool, issue: Option<ReadIssue>)
    -> Self::View;
}

struct BalanceKind;

impl Kind for BalanceKind {
    type Report = BalanceReport;
    type Issue = ServerProviderBalanceIssue;
    type View = ServerProviderBalanceView;

    fn which() -> Which {
        Which::Balance
    }

    fn at(userdata: &Path) -> Arc<Collector<Self::Report>> {
        static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Collector<BalanceReport>>>>> =
            OnceLock::new();
        let mut all = crate::util::locked(ALL.get_or_init(Default::default));
        all.entry(userdata.to_path_buf())
            .or_insert_with(|| open_collector(userdata, BALANCE_FILE))
            .clone()
    }

    fn parse(reader: Reader, response: RawResponse) -> Result<Self::Report, FetchError> {
        if !response.success() {
            return Err(FetchError::temporary(response.retry_after));
        }
        match reader {
            Reader::DeepSeek => deepseek::parse(&response.body)
                .map(|balance| BalanceReport { balance })
                .ok_or_else(FetchError::invalid),
            Reader::Zai => Err(FetchError::invalid()),
        }
    }

    fn checked_at(report: &Self::Report) -> &str {
        report.balance.checked_at.as_str()
    }

    fn set_checked_at(report: &mut Self::Report, at: Timestamp) {
        report.balance.checked_at = at;
    }

    fn model_issue(issue: ReadIssue) -> Self::Issue {
        match issue {
            ReadIssue::CredentialRejected => ServerProviderBalanceIssue::CredentialRejected,
            ReadIssue::TemporarilyUnavailable => ServerProviderBalanceIssue::TemporarilyUnavailable,
            ReadIssue::InvalidResponse => ServerProviderBalanceIssue::InvalidResponse,
        }
    }

    fn view(
        report: Option<Self::Report>,
        refreshing: bool,
        issue: Option<ReadIssue>,
    ) -> Self::View {
        ServerProviderBalanceView {
            balance: report.map(|r| r.balance),
            refreshing,
            issue: issue.map(Self::model_issue),
        }
    }
}

struct UsageKind;

impl Kind for UsageKind {
    type Report = UsageReport;
    type Issue = ServerProviderPlanUsageIssue;
    type View = ServerProviderPlanUsageView;

    fn which() -> Which {
        Which::Usage
    }

    fn at(userdata: &Path) -> Arc<Collector<Self::Report>> {
        static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Collector<UsageReport>>>>> =
            OnceLock::new();
        let mut all = crate::util::locked(ALL.get_or_init(Default::default));
        all.entry(userdata.to_path_buf())
            .or_insert_with(|| open_collector(userdata, USAGE_FILE))
            .clone()
    }

    fn parse(reader: Reader, response: RawResponse) -> Result<Self::Report, FetchError> {
        match reader {
            Reader::Zai => zai::parse_response(response).map(|usage| UsageReport { usage }),
            Reader::DeepSeek => Err(FetchError::invalid()),
        }
    }

    fn checked_at(report: &Self::Report) -> &str {
        report.usage.checked_at.as_str()
    }

    fn set_checked_at(report: &mut Self::Report, at: Timestamp) {
        report.usage.checked_at = at;
    }

    fn model_issue(issue: ReadIssue) -> Self::Issue {
        match issue {
            ReadIssue::CredentialRejected => ServerProviderPlanUsageIssue::CredentialRejected,
            ReadIssue::TemporarilyUnavailable => {
                ServerProviderPlanUsageIssue::TemporarilyUnavailable
            }
            ReadIssue::InvalidResponse => ServerProviderPlanUsageIssue::InvalidResponse,
        }
    }

    fn view(
        report: Option<Self::Report>,
        refreshing: bool,
        issue: Option<ReadIssue>,
    ) -> Self::View {
        ServerProviderPlanUsageView {
            usage: report.map(|r| r.usage),
            refreshing,
            issue: issue.map(Self::model_issue),
        }
    }
}

fn is_fresh(checked_at: &str, now_ms: i64) -> bool {
    crate::time_fmt::millis_from_iso(checked_at)
        .is_some_and(|checked| now_ms.saturating_sub(checked) < FRESH.as_millis() as i64)
}

fn view<K: Kind>(userdata: &Path, service: &Stored, credential: Option<&str>) -> Option<K::View> {
    let collection = K::at(userdata);
    let mut entries = crate::util::locked(&collection.entries);
    if reader_for(service, K::which()).is_none() {
        if entries.remove(&service.id).is_some() {
            collection.persist(&entries);
        }
        return None;
    }
    let credential = credential.filter(|key| !key.is_empty());
    let Some(credential) = credential else {
        if entries.remove(&service.id).is_some() {
            collection.persist(&entries);
        }
        return None;
    };
    let fingerprint = store::fingerprint(Some(credential));
    let entry = entries.entry(service.id.clone()).or_insert_with(|| Entry {
        credential: fingerprint.clone(),
        revision: service.revision,
        ..Entry::default()
    });
    let aligned = entry.align(&fingerprint, service.revision);
    let view = K::view(entry.report.clone(), entry.refreshing, entry.issue);
    if aligned {
        collection.persist(&entries);
    }
    Some(view)
}

fn request_one<K: Kind>(userdata: &Path, id: &str, trigger: Trigger) {
    let Ok(snapshot) = super::at(userdata).snapshot() else {
        return;
    };
    let Some(service) = snapshot.file.find(id) else {
        return;
    };
    let Some(reader) = reader_for(service, K::which()) else {
        forget_one::<K>(userdata, id);
        return;
    };
    let Some(key) = snapshot
        .credential(id)
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
    else {
        forget_one::<K>(userdata, id);
        return;
    };
    let fingerprint = store::fingerprint(Some(&key));
    let now = Instant::now();
    let now_ms = crate::time_fmt::now_millis();
    let collection = K::at(userdata);
    let mut entries = crate::util::locked(&collection.entries);
    let entry = entries.entry(id.to_owned()).or_insert_with(|| Entry {
        credential: fingerprint.clone(),
        revision: service.revision,
        ..Entry::default()
    });
    if entry.align(&fingerprint, service.revision) {
        collection.persist(&entries);
    }
    let Some(entry) = entries.get_mut(id) else {
        return;
    };
    if entry.refreshing {
        return;
    }
    let fresh = entry
        .report
        .as_ref()
        .is_some_and(|report| is_fresh(K::checked_at(report), now_ms));
    if !may_start(
        trigger,
        fresh,
        entry
            .last_attempt
            .map(|at| now.saturating_duration_since(at)),
        entry.not_before.is_some_and(|at| now < at),
        entry.rejected,
    ) {
        return;
    }
    entry.refreshing = true;
    entry.last_attempt = Some(now);
    entry.attempt = entry.attempt.wrapping_add(1);
    let attempt = entry.attempt;
    drop(entries);
    crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
    let userdata = userdata.to_path_buf();
    let id = id.to_owned();
    let revision = service.revision;
    tokio::spawn(async move {
        let response = fetch(reader, &key).await;
        let result = match response {
            Ok(response) => K::parse(reader, response),
            Err(error) => Err(error),
        };
        finish::<K>(&userdata, &id, attempt, &fingerprint, revision, result);
    });
}

fn finish<K: Kind>(
    userdata: &Path,
    id: &str,
    attempt: u64,
    credential: &str,
    revision: u64,
    result: Result<K::Report, FetchError>,
) {
    let current = super::at(userdata).snapshot().ok().and_then(|snapshot| {
        let service = snapshot.file.find(id)?;
        if reader_for(service, K::which()).is_none() || service.revision != revision {
            return None;
        }
        Some(store::fingerprint(snapshot.credential(id)))
    });
    let collection = K::at(userdata);
    let mut entries = crate::util::locked(&collection.entries);
    let Some(entry) = entries.get_mut(id) else {
        return;
    };
    if entry.attempt != attempt || !entry.refreshing {
        return;
    }
    entry.refreshing = false;
    // The key changed, the destination changed or the service went away:
    // the answer is not its.
    if current.as_deref() != Some(credential) {
        entries.remove(id);
        collection.persist(&entries);
        drop(entries);
        crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
        return;
    }
    match result {
        Ok(mut report) => {
            K::set_checked_at(&mut report, crate::time_fmt::iso_now().into());
            entry.report = Some(report);
            entry.issue = None;
            entry.rejected = false;
            entry.failures = 0;
            entry.not_before = None;
            collection.persist(&entries);
        }
        Err(error) => {
            entry.issue = Some(error.issue);
            entry.failures = entry.failures.saturating_add(1);
            entry.rejected |= error.issue == ReadIssue::CredentialRejected;
            let index = (entry.failures as usize)
                .saturating_sub(1)
                .min(BACKOFF_MINS.len() - 1);
            let backoff = Duration::from_secs(BACKOFF_MINS[index] * 60);
            let wait = backoff.max(error.retry_after.unwrap_or_default());
            entry.not_before = Some(Instant::now() + wait.min(Duration::from_secs(60 * 60)));
        }
    }
    drop(entries);
    crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
}

fn forget_one<K: Kind>(userdata: &Path, id: &str) {
    let collection = K::at(userdata);
    let mut entries = crate::util::locked(&collection.entries);
    if entries.remove(id).is_some() {
        collection.persist(&entries);
    }
}

fn request_all_kind<K: Kind>(userdata: &Path, trigger: Trigger) {
    let Ok(snapshot) = super::at(userdata).snapshot() else {
        return;
    };
    for service in &snapshot.file.services {
        if reader_for(service, K::which()).is_some() {
            request_one::<K>(userdata, &service.id, trigger);
        }
    }
}

/// Reads every readable service's balance and plan usage when stale (Usage
/// opened).
pub fn request_all(userdata: &Path, trigger: Trigger) {
    request_all_kind::<BalanceKind>(userdata, trigger);
    request_all_kind::<UsageKind>(userdata, trigger);
}

/// Reads one service's balance and plan usage when `trigger` allows it.
pub fn request(userdata: &Path, id: &str, trigger: Trigger) {
    request_one::<BalanceKind>(userdata, id, trigger);
    request_one::<UsageKind>(userdata, id, trigger);
}

/// Reads once after work on `id`, when the result has had a moment to settle;
/// sooner after a refusal for balance or quota.
pub fn note_usage(userdata: &Path, id: &str, refused: bool) {
    let readable = super::at(userdata).snapshot().ok().is_some_and(|snapshot| {
        snapshot.file.find(id).is_some_and(|service| {
            reader_for(service, Which::Balance).is_some()
                || reader_for(service, Which::Usage).is_some()
        })
    });
    if !readable {
        return;
    }
    let (delay, trigger) = if refused {
        (Duration::from_secs(1), Trigger::Refused)
    } else {
        (Duration::from_secs(60), Trigger::AfterWork)
    };
    let userdata = userdata.to_path_buf();
    let id = id.to_owned();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        request_one::<BalanceKind>(&userdata, &id, trigger);
        request_one::<UsageKind>(&userdata, &id, trigger);
    });
}

/// Forgets a removed service's account reports.
pub fn forget(userdata: &Path, id: &str) {
    forget_one::<BalanceKind>(userdata, id);
    forget_one::<UsageKind>(userdata, id);
}

/// DeepSeek's `/user/balance`.
mod deepseek {
    use super::*;

    #[derive(Deserialize)]
    pub(super) struct Wire {
        is_available: bool,
        balance_infos: Vec<WireAmount>,
    }

    #[derive(Deserialize)]
    struct WireAmount {
        currency: String,
        total_balance: String,
        #[serde(default)]
        granted_balance: Option<String>,
        #[serde(default)]
        topped_up_balance: Option<String>,
    }

    pub(super) fn decimal(value: &str) -> Option<String> {
        let text = value.trim();
        if text.is_empty() || text.len() > 64 {
            return None;
        }
        let digits = text.strip_prefix('-').unwrap_or(text);
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || (!fraction.is_empty() && !fraction.bytes().all(|b| b.is_ascii_digit()))
            || (digits.contains('.') && fraction.is_empty())
        {
            return None;
        }
        Some(text.to_owned())
    }

    pub(super) fn amounts(wire: Wire) -> Option<Vec<ServerProviderBalanceAmount>> {
        wire.balance_infos
            .into_iter()
            .map(|a| {
                let currency = a.currency.trim().to_ascii_uppercase();
                if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return None;
                }
                let granted = match a.granted_balance.as_deref() {
                    Some(value) => Some(decimal(value)?),
                    None => None,
                };
                let topped_up = match a.topped_up_balance.as_deref() {
                    Some(value) => Some(decimal(value)?),
                    None => None,
                };
                Some(ServerProviderBalanceAmount {
                    currency,
                    total: decimal(&a.total_balance)?,
                    granted,
                    topped_up,
                })
            })
            .collect()
    }

    pub(super) fn parse(body: &[u8]) -> Option<ServerProviderBalance> {
        let wire: Wire = serde_json::from_slice(body).ok()?;
        let usable = wire.is_available;
        Some(ServerProviderBalance {
            checked_at: crate::time_fmt::iso_now().into(),
            usable,
            amounts: amounts(wire)?,
        })
    }
}

/// Z.ai's `/api/monitor/usage/quota/limit`.
#[expect(
    clippy::disallowed_types,
    reason = "Z.ai's quota report is a foreign format with loosely typed fields (numbers as strings, codes as either)"
)]
mod zai {
    use super::*;

    const FIVE_HOUR: &str = "5-hour quota";
    const WEEKLY: &str = "Weekly quota";
    const MCP_TOOLS: &str = "MCP tool allowance";

    fn code_text(value: Option<&Value>) -> Option<String> {
        match value? {
            Value::String(text) => Some(text.trim().to_owned()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }
    }

    fn response_code(value: &Value) -> Option<String> {
        code_text(value.get("code")).or_else(|| {
            value
                .get("error")
                .and_then(Value::as_object)
                .and_then(|error| code_text(error.get("code")))
        })
    }

    fn response_message(value: &Value) -> String {
        let direct = value
            .get("msg")
            .or_else(|| value.get("message"))
            .and_then(Value::as_str);
        let nested = value
            .get("error")
            .and_then(Value::as_object)
            .and_then(|error| {
                error
                    .get("message")
                    .or_else(|| error.get("msg"))
                    .and_then(Value::as_str)
            });
        direct.or(nested).unwrap_or_default().to_ascii_lowercase()
    }

    /// Z.ai's authentication codes (1000-1005: failed, missing, invalid or
    /// expired token), and a message that says so. A message that only
    /// mentions an API key (as plan and balance errors do) is not a
    /// refusal: a refusal stops automatic reads until the key changes.
    fn authentication_refusal(code: Option<&str>, message: &str) -> bool {
        matches!(
            code,
            Some("1000" | "1001" | "1002" | "1003" | "1004" | "1005" | "401" | "403")
        ) || message.contains("authentication")
            || message.contains("unauthorized")
            || message.contains("invalid api key")
    }

    fn temporary_code(code: Option<&str>, message: &str) -> bool {
        matches!(
            code,
            Some("1200" | "1230" | "1234" | "1302" | "1305" | "1308" | "1310")
        ) || code.is_some_and(|code| {
            matches!(
                code,
                "1313" | "1316" | "1317" | "1318" | "1319" | "1320" | "1321"
            )
        }) || message.contains("rate limit")
            || message.contains("overloaded")
            || message.contains("temporarily unavailable")
    }

    fn number(value: &Value) -> Option<f64> {
        match value {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.trim().parse::<f64>().ok(),
            _ => None,
        }
        .filter(|n| n.is_finite())
    }

    fn integer(value: Option<&Value>) -> Option<i64> {
        match value? {
            Value::Number(number) => number
                .as_i64()
                .or_else(|| number.as_u64().and_then(|v| i64::try_from(v).ok())),
            Value::String(text) => text.trim().parse::<i64>().ok(),
            _ => None,
        }
    }

    fn percent(value: &Value) -> Option<Number> {
        match value {
            Value::Number(number) => {
                let n = number.as_f64()?;
                ((0.0..=100.0).contains(&n)).then(|| number.clone())
            }
            Value::String(text) => {
                let n = text.trim().parse::<f64>().ok()?;
                ((0.0..=100.0).contains(&n))
                    .then(|| Number::from_f64(n))
                    .flatten()
            }
            _ => None,
        }
    }

    fn derived_percent(entry: &serde_json::Map<String, Value>) -> Option<Number> {
        let current = entry.get("currentValue").and_then(number)?;
        let usage = entry.get("usage").and_then(number)?;
        if current < 0.0 || usage <= 0.0 {
            return None;
        }
        Number::from_f64((current / usage * 100.0).clamp(0.0, 100.0))
    }

    fn reset_at(value: Option<&Value>) -> Option<Timestamp> {
        let raw = value?;
        let millis = match raw {
            Value::String(text) => {
                if let Some(ms) = crate::time_fmt::millis_from_iso(text.trim()) {
                    ms
                } else {
                    let n = text.trim().parse::<i64>().ok()?;
                    if n < 100_000_000_000 {
                        n.checked_mul(1000)?
                    } else {
                        n
                    }
                }
            }
            Value::Number(number) => {
                let n = number
                    .as_i64()
                    .or_else(|| number.as_u64().and_then(|v| i64::try_from(v).ok()))?;
                if n < 100_000_000_000 {
                    n.checked_mul(1000)?
                } else {
                    n
                }
            }
            _ => return None,
        };
        (millis > 0).then(|| crate::time_fmt::iso_from_millis(millis).into())
    }

    fn plan_tier(data: &serde_json::Map<String, Value>) -> Option<String> {
        let tier = data
            .get("level")
            .or_else(|| data.get("plan"))
            .and_then(Value::as_str)?
            .trim();
        (!tier.is_empty() && tier.len() <= 80 && !tier.chars().any(char::is_control))
            .then(|| tier.to_owned())
    }

    fn empty(plan: Option<String>) -> ServerProviderPlanUsage {
        ServerProviderPlanUsage {
            checked_at: crate::time_fmt::iso_now().into(),
            plan,
            windows: Vec::new(),
            mcp_tools: None,
        }
    }

    fn higher(slot: &mut Option<(Number, Option<Timestamp>)>, next: (Number, Option<Timestamp>)) {
        if slot
            .as_ref()
            .and_then(|(current, _)| current.as_f64())
            .zip(next.0.as_f64())
            .is_none_or(|(current, next)| next > current)
        {
            *slot = Some(next);
        }
    }

    fn normalize(limits: &[Value]) -> Result<ServerProviderPlanUsage, FetchError> {
        let mut five_hour: Option<(Number, Option<Timestamp>)> = None;
        let mut weekly: Option<(Number, Option<Timestamp>)> = None;
        let mut mcp: Option<Number> = None;
        // Token windows of a unit this version does not know: if they are all
        // there is, the plan is not "no plan", it is unread.
        let mut unknown_windows = false;
        for item in limits {
            let Some(entry) = item.as_object() else {
                continue;
            };
            let kind = entry
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match kind {
                "TOKENS_LIMIT" => {
                    let unit = integer(entry.get("unit"));
                    let target = match unit {
                        Some(3) => &mut five_hour,
                        Some(6) => &mut weekly,
                        _ => {
                            unknown_windows = true;
                            continue;
                        }
                    };
                    let value = entry
                        .get("percentage")
                        .and_then(percent)
                        .ok_or_else(FetchError::invalid)?;
                    let reset = reset_at(entry.get("nextResetTime"));
                    higher(target, (value, reset));
                }
                "TIME_LIMIT" => {
                    let value = match entry.get("percentage") {
                        Some(value) if !value.is_null() => match percent(value) {
                            Some(value) => Some(value),
                            None => continue,
                        },
                        _ => derived_percent(entry),
                    };
                    let Some(value) = value else {
                        continue;
                    };
                    if mcp
                        .as_ref()
                        .and_then(Number::as_f64)
                        .zip(value.as_f64())
                        .is_none_or(|(current, next)| next > current)
                    {
                        mcp = Some(value);
                    }
                }
                _ => {}
            }
        }
        if unknown_windows && five_hour.is_none() && weekly.is_none() {
            return Err(FetchError::invalid());
        }
        let mut windows = Vec::new();
        if let Some((used_percent, resets_at)) = five_hour {
            windows.push(ServerProviderPlanUsageWindow {
                label: FIVE_HOUR.to_owned(),
                used_percent,
                resets_at,
            });
        }
        if let Some((used_percent, resets_at)) = weekly {
            windows.push(ServerProviderPlanUsageWindow {
                label: WEEKLY.to_owned(),
                used_percent,
                resets_at,
            });
        }
        let mcp_tools = (!windows.is_empty())
            .then_some(mcp)
            .flatten()
            .map(|used_percent| ServerProviderPlanUsageAllowance {
                label: MCP_TOOLS.to_owned(),
                used_percent,
            });
        Ok(ServerProviderPlanUsage {
            checked_at: crate::time_fmt::iso_now().into(),
            plan: None,
            windows,
            mcp_tools,
        })
    }

    pub(super) fn parse_response(
        response: RawResponse,
    ) -> Result<ServerProviderPlanUsage, FetchError> {
        if matches!(response.status, 401 | 403) {
            return Err(FetchError::rejected());
        }
        let value: Option<Value> = serde_json::from_slice(&response.body).ok();
        let code = value.as_ref().and_then(response_code);
        let message = value.as_ref().map(response_message).unwrap_or_default();

        // No plan (1113) or an expired one (1309): a report with no windows.
        if matches!(code.as_deref(), Some("1113" | "1309")) {
            return Ok(empty(None));
        }
        if authentication_refusal(code.as_deref(), &message) {
            return Err(FetchError::rejected());
        }
        if !response.success() {
            return Err(FetchError::temporary(response.retry_after));
        }
        let Some(value) = value else {
            return Err(FetchError::invalid());
        };
        let failed = value.get("success").and_then(Value::as_bool) == Some(false)
            || value.get("error").is_some_and(|error| !error.is_null())
            || code
                .as_deref()
                .is_some_and(|code| !matches!(code, "0" | "200"));
        if failed {
            return Err(if temporary_code(code.as_deref(), &message) {
                FetchError::temporary(response.retry_after)
            } else {
                FetchError::invalid()
            });
        }
        let data = match value.get("data") {
            Some(Value::Null) => return Ok(empty(None)),
            Some(Value::Object(data)) => data,
            None => value
                .as_object()
                .filter(|root| root.contains_key("limits"))
                .ok_or_else(FetchError::invalid)?,
            Some(_) => return Err(FetchError::invalid()),
        };
        let plan = plan_tier(data);
        let limits = match data.get("limits") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(limits)) => limits.as_slice(),
            Some(_) => return Err(FetchError::invalid()),
        };
        let mut usage = normalize(limits)?;
        usage.plan = plan;
        Ok(usage)
    }
}

/// The existing money-balance view and refresh entry points.
pub mod balance {
    use super::{BalanceKind, Stored, request_all_kind, request_one};
    use domovoi_model::typed::ServerProviderBalanceView;
    use std::path::Path;

    #[allow(unused_imports, reason = "the existing balance API re-exports these")]
    pub use super::{Trigger, forget, note_usage};

    pub fn view(
        userdata: &Path,
        service: &Stored,
        credential: Option<&str>,
    ) -> Option<ServerProviderBalanceView> {
        super::view::<BalanceKind>(userdata, service, credential)
    }

    pub fn request(userdata: &Path, id: &str, trigger: Trigger) {
        request_one::<BalanceKind>(userdata, id, trigger);
    }

    pub fn request_all(userdata: &Path, trigger: Trigger) {
        request_all_kind::<BalanceKind>(userdata, trigger);
    }
}

/// The coding-plan usage view and refresh entry points.
pub mod usage {
    use super::{Stored, UsageKind, request_all_kind, request_one};
    use domovoi_model::typed::ServerProviderPlanUsageView;
    use std::path::Path;

    #[allow(unused_imports, reason = "usage refresh mirrors the balance API")]
    pub use super::{Trigger, forget, note_usage};

    pub fn view(
        userdata: &Path,
        service: &Stored,
        credential: Option<&str>,
    ) -> Option<ServerProviderPlanUsageView> {
        super::view::<UsageKind>(userdata, service, credential)
    }

    pub fn request(userdata: &Path, id: &str, trigger: Trigger) {
        request_one::<UsageKind>(userdata, id, trigger);
    }

    pub fn request_all(userdata: &Path, trigger: Trigger) {
        request_all_kind::<UsageKind>(userdata, trigger);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_services::at;
    use domovoi_model::typed::{
        ModelServiceAnthropicEndpoint, ModelServiceCredentialPolicy, ModelServiceEndpoints,
        ModelServiceModel, ModelServiceResponsesEndpoint, ModelServiceSaveInput,
    };
    use std::collections::VecDeque;
    use tokio::sync::Notify;

    struct TestFetch {
        response: Result<RawResponse, FetchError>,
        entered: Option<Arc<Notify>>,
        release: Option<Arc<Notify>>,
    }

    #[derive(Default)]
    struct TestFetches {
        plans: HashMap<String, VecDeque<TestFetch>>,
        calls: HashMap<String, usize>,
    }

    static TEST_FETCH: OnceLock<Mutex<TestFetches>> = OnceLock::new();

    pub(super) async fn take_test_fetch(key: &str) -> Option<Result<RawResponse, FetchError>> {
        let plan = {
            let mut all = crate::util::locked(TEST_FETCH.get_or_init(Default::default));
            if !all.plans.contains_key(key) {
                return None;
            }
            *all.calls.entry(key.to_owned()).or_default() += 1;
            all.plans.get_mut(key).and_then(VecDeque::pop_front)
        };
        let Some(plan) = plan else {
            return Some(Err(FetchError::temporary(None)));
        };
        if let Some(entered) = &plan.entered {
            entered.notify_one();
        }
        if let Some(release) = &plan.release {
            release.notified().await;
        }
        Some(plan.response)
    }

    fn plan_fetch(key: &str, responses: Vec<Result<RawResponse, FetchError>>) {
        let mut all = crate::util::locked(TEST_FETCH.get_or_init(Default::default));
        all.plans.insert(
            key.to_owned(),
            responses
                .into_iter()
                .map(|response| TestFetch {
                    response,
                    entered: None,
                    release: None,
                })
                .collect(),
        );
    }

    fn plan_blocked_fetch(
        key: &str,
        response: Result<RawResponse, FetchError>,
    ) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let mut all = crate::util::locked(TEST_FETCH.get_or_init(Default::default));
        all.plans.insert(
            key.to_owned(),
            [TestFetch {
                response,
                entered: Some(entered.clone()),
                release: Some(release.clone()),
            }]
            .into_iter()
            .collect(),
        );
        (entered, release)
    }

    fn fetch_calls(key: &str) -> usize {
        crate::util::locked(TEST_FETCH.get_or_init(Default::default))
            .calls
            .get(key)
            .copied()
            .unwrap_or_default()
    }

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("domovoi-reports-{tag}-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zai_key() -> String {
        format!("sk-test-zai-{}", crate::util::new_uuid())
    }

    fn zai_service(dir: &Path, key: &str) -> domovoi_model::typed::ModelService {
        crate::model_services::save(
            dir,
            ModelServiceSaveInput {
                label: "Z.ai (GLM)".into(),
                preset_id: Some("zai".into()),
                preset_version: Some(1),
                endpoints: ModelServiceEndpoints {
                    anthropic: Some(ModelServiceAnthropicEndpoint {
                        url: "https://api.z.ai/api/anthropic".into(),
                        ..Default::default()
                    }),
                    responses: Some(ModelServiceResponsesEndpoint {
                        url: "https://api.z.ai/api/v1".into(),
                    }),
                },
                models: vec![ModelServiceModel {
                    id: "glm-5.4".into(),
                    label: "GLM-5.4".into(),
                    ..Default::default()
                }],
                credential_policy: ModelServiceCredentialPolicy::Required,
                credential: Some(key.into()),
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn raw_zai(text: &str) -> Result<RawResponse, FetchError> {
        Ok(RawResponse {
            status: 200,
            retry_after: None,
            body: text.as_bytes().to_vec(),
        })
    }

    fn seed_usage(dir: &Path, service: &Stored, key: &str, plan: &str, checked_at: Timestamp) {
        let collection = UsageKind::at(dir);
        let mut entries = crate::util::locked(&collection.entries);
        entries.insert(
            service.id.clone(),
            Entry {
                credential: store::fingerprint(Some(key)),
                revision: service.revision,
                report: Some(UsageReport {
                    usage: ServerProviderPlanUsage {
                        checked_at,
                        plan: Some(plan.into()),
                        windows: vec![],
                        mcp_tools: None,
                    },
                }),
                ..Entry::default()
            },
        );
        collection.persist(&entries);
    }

    async fn wait_idle(dir: &Path, id: &str) {
        for _ in 0..400 {
            let idle = {
                let collection = UsageKind::at(dir);
                let entries = crate::util::locked(&collection.entries);
                entries.get(id).is_none_or(|entry| !entry.refreshing)
            };
            if idle {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("usage refresh did not finish");
    }

    fn amounts(text: &str) -> Option<Vec<ServerProviderBalanceAmount>> {
        deepseek::parse(text.as_bytes()).map(|b| b.amounts)
    }

    fn zai_response(status: u16, body: &str) -> Result<ServerProviderPlanUsage, FetchError> {
        zai::parse_response(RawResponse {
            status,
            retry_after: None,
            body: body.as_bytes().to_vec(),
        })
    }

    fn stored(preset: Option<&str>, anthropic: Option<&str>, responses: Option<&str>) -> Stored {
        Stored {
            id: "s".into(),
            label: "S".into(),
            preset_id: preset.map(str::to_owned),
            preset_version: None,
            revision: 1,
            endpoints: ModelServiceEndpoints {
                anthropic: anthropic.map(|url| ModelServiceAnthropicEndpoint {
                    url: url.into(),
                    ..Default::default()
                }),
                responses: responses.map(|url| ModelServiceResponsesEndpoint { url: url.into() }),
            },
            models: vec![],
            credential_policy: Default::default(),
            checks: Default::default(),
            claude_state_dir: None,
        }
    }

    #[test]
    fn keeps_reported_decimal_text_and_currencies_apart() {
        let amounts = amounts(
            r#"{"is_available": true, "balance_infos": [
                {"currency": "cny", "total_balance": "110.00", "granted_balance": "10.00", "topped_up_balance": "100.00"},
                {"currency": "USD", "total_balance": "0.00"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(amounts[0].currency, "CNY");
        assert_eq!(amounts[0].total, "110.00");
        assert_eq!(amounts[1].total, "0.00");
        assert!(amounts[1].granted.is_none());
        assert_eq!(amounts.len(), 2);
    }

    #[test]
    fn a_zero_balance_is_an_observation() {
        let balance = deepseek::parse(
            br#"{"is_available": false, "balance_infos": [{"currency": "USD", "total_balance": "0.00"}]}"#,
        )
        .unwrap();
        assert!(!balance.usable);
        assert_eq!(balance.amounts[0].total, "0.00");
    }

    #[test]
    fn rejects_amounts_that_are_not_plain_decimals_and_missing_fields() {
        assert!(deepseek::decimal("123456789012345678901234567890.00").is_some());
        for bad in ["", "1e3", "+1", "1.", ".50", "1.2.3", "NaN", "--1"] {
            assert!(deepseek::decimal(bad).is_none(), "{bad}");
        }
        assert!(amounts(r#"{"is_available": true, "balance_infos": [{"currency": "USD", "total_balance": "1e3"}]}"#).is_none());
        assert!(amounts(r#"{"is_available": true, "balance_infos": [{"currency": "USD", "total_balance": "1.00", "granted_balance": "bad"}]}"#).is_none());
        assert!(amounts(r#"{"is_available": true}"#).is_none());
        assert!(amounts(r#"{"is_available": true, "balance_infos": [{"currency": "US", "total_balance": "1.00"}]}"#).is_none());
    }

    #[test]
    fn freshness_spacing_and_failures_gate_reads() {
        assert!(may_start(Trigger::Usage, false, None, false, false));
        assert!(!may_start(Trigger::Usage, true, None, false, false));
        assert!(!may_start(
            Trigger::AfterWork,
            false,
            Some(Duration::from_secs(60)),
            false,
            false
        ));
        assert!(!may_start(Trigger::Usage, false, None, true, false));
        assert!(!may_start(Trigger::Usage, false, None, false, true));
        assert!(may_start(Trigger::Refused, true, None, false, false));
        assert!(!may_start(Trigger::Refused, true, None, true, false));
        assert!(may_start(Trigger::Manual, true, None, true, true));
        assert!(!may_start(
            Trigger::Manual,
            false,
            Some(Duration::from_secs(10)),
            false,
            false
        ));
    }

    #[test]
    fn reports_are_read_only_from_the_vendor_itself() {
        let deepseek = Some("deepseek");
        assert_eq!(
            reader_for(
                &stored(
                    deepseek,
                    Some("https://api.deepseek.com/anthropic"),
                    Some("https://api.deepseek.com")
                ),
                Which::Balance
            ),
            Some(Reader::DeepSeek)
        );
        assert_eq!(
            reader_for(
                &stored(
                    deepseek,
                    Some("https://proxy.example.test/anthropic"),
                    Some("https://api.deepseek.com")
                ),
                Which::Balance
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(deepseek, None, Some("http://api.deepseek.com")),
                Which::Balance
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(None, Some("https://api.deepseek.com/anthropic"), None),
                Which::Balance
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(
                    Some("zai"),
                    Some("https://api.z.ai/api/anthropic"),
                    Some("https://api.z.ai/api/v1")
                ),
                Which::Usage
            ),
            Some(Reader::Zai)
        );
        assert_eq!(
            reader_for(
                &stored(
                    Some("zai"),
                    Some("https://api.z.ai/api/anthropic"),
                    Some("https://proxy.example.test/v1")
                ),
                Which::Usage
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(Some("zai"), Some("http://api.z.ai/api/anthropic"), None),
                Which::Usage
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(None, Some("https://api.z.ai/api/anthropic"), None),
                Which::Usage
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(Some("custom"), Some("https://api.z.ai/api/anthropic"), None),
                Which::Usage
            ),
            None
        );
        assert_eq!(
            reader_for(
                &stored(deepseek, Some("https://api.deepseek.com/anthropic"), None),
                Which::Usage
            ),
            None
        );
        assert_eq!(
            reader_for(&stored(Some("zai"), None, None), Which::Balance),
            None
        );
    }

    #[test]
    fn zai_normalizes_plan_tier_windows_and_highest_mcp_allowance() {
        let usage = zai_response(
            200,
            r#"{
                "code": 200, "msg": "success",
                "data": {
                    "level": "max",
                    "limits": [
                        {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 42.5, "nextResetTime": 1797589200000},
                        {"type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": "17", "nextResetTime": "1798000000"},
                        {"type": "TIME_LIMIT", "unit": 5, "number": 1, "percentage": 3},
                        {"type": "TIME_LIMIT", "unit": 5, "number": 1, "percentage": 28},
                        {"type": "SOMETHING_NEW", "unit": 9, "percentage": 99}
                    ]
                }
            }"#,
        )
        .unwrap();
        assert_eq!(usage.plan.as_deref(), Some("max"));
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].label, "5-hour quota");
        assert_eq!(usage.windows[0].used_percent.as_f64(), Some(42.5));
        assert_eq!(
            usage.windows[0]
                .resets_at
                .as_ref()
                .map(|at| at.as_str().len()),
            Some(24)
        );
        assert_eq!(usage.windows[1].label, "Weekly quota");
        assert_eq!(usage.windows[1].used_percent.as_f64(), Some(17.0));
        assert_eq!(
            usage.mcp_tools.as_ref().unwrap().label,
            "MCP tool allowance"
        );
        assert_eq!(
            usage.mcp_tools.as_ref().unwrap().used_percent.as_f64(),
            Some(28.0)
        );
    }

    #[test]
    fn zai_preserves_zero_and_derives_only_absent_mcp_percentage() {
        let usage = zai_response(
            200,
            r#"{"code":200,"success":true,"data":{"limits":[
                {"type":"TOKENS_LIMIT","unit":3,"percentage":0},
                {"type":"TOKENS_LIMIT","unit":6,"percentage":0},
                {"type":"TIME_LIMIT","usage":1000,"currentValue":321},
                {"type":"TIME_LIMIT","percentage":0},
                {"type":"TIME_LIMIT","usage":1000,"currentValue":100,"percentage":"nope"}
            ]}}"#,
        )
        .unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].used_percent.as_f64(), Some(0.0));
        assert_eq!(usage.windows[1].used_percent.as_f64(), Some(0.0));
        assert_eq!(
            usage.mcp_tools.as_ref().unwrap().used_percent.as_f64(),
            Some(32.1)
        );
    }

    #[test]
    fn zai_no_plan_responses_are_successful_empty_reports() {
        for body in [
            r#"{"code":200,"success":true,"data":{"limits":[]}}"#,
            r#"{"code":200,"success":true,"data":{"limits":[{"type":"UNKNOWN"}]}}"#,
            r#"{"code":1113,"msg":"Insufficient balance or no resource package. Please recharge.","success":false}"#,
        ] {
            let usage = zai_response(200, body).unwrap();
            assert!(usage.windows.is_empty(), "{body}");
            assert!(usage.mcp_tools.is_none(), "{body}");
        }
        let no_plan = r#"{"code":1113,"msg":"Insufficient balance or no resource package. Please recharge.","success":false}"#;
        assert!(zai_response(429, no_plan).unwrap().windows.is_empty());
        let empty_success = r#"{"code":200,"success":true,"data":{"limits":[]}}"#;
        assert_eq!(
            zai_response(429, empty_success).unwrap_err().issue,
            ReadIssue::TemporarilyUnavailable
        );
    }

    #[test]
    fn zai_rejects_malformed_token_percentages_and_ignores_bad_mcp_entries() {
        for body in [
            r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":3}]}}"#,
            r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":null}]}}"#,
            r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":"bad"}]}}"#,
            r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":6,"percentage":120}]}}"#,
            r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":-1}]}}"#,
        ] {
            assert_eq!(
                zai_response(200, body).unwrap_err().issue,
                ReadIssue::InvalidResponse,
                "{body}"
            );
        }
        let usage = zai_response(
            200,
            r#"{"code":200,"data":{"limits":[
                {"type":"TOKENS_LIMIT","unit":3,"percentage":12},
                {"type":"TIME_LIMIT","percentage":"bad"},
                {"type":"TIME_LIMIT","usage":0,"currentValue":2},
                {"type":"TIME_LIMIT","percentage":"bad","usage":100,"currentValue":90}
            ]}}"#,
        )
        .unwrap();
        assert_eq!(usage.windows.len(), 1);
        assert!(usage.mcp_tools.is_none());
    }

    #[test]
    fn zai_classifies_auth_no_plan_and_temporary_failures() {
        let auth = zai_response(
            200,
            r#"{"code":1001,"msg":"Authentication parameter not received in Header, unable to authenticate","success":false}"#,
        )
        .unwrap_err();
        assert_eq!(auth.issue, ReadIssue::CredentialRejected);
        assert_eq!(
            zai_response(401, r#"{"error":{"code":"1003","message":"expired"}}"#)
                .unwrap_err()
                .issue,
            ReadIssue::CredentialRejected
        );
        assert_eq!(
            zai_response(200, r#"{"code":1113,"msg":"no resource package"}"#)
                .unwrap()
                .windows
                .len(),
            0
        );
        // An invalid or expired token is a refusal; a plan error that names the key is not.
        for code in [1002, 1004] {
            assert_eq!(
                zai_response(
                    200,
                    &format!(r#"{{"code":{code},"msg":"token","success":false}}"#)
                )
                .unwrap_err()
                .issue,
                ReadIssue::CredentialRejected
            );
        }
        assert_eq!(
            zai_response(200, r#"{"code":1309,"msg":"Your GLM Coding Plan for this API key has expired","success":false}"#)
                .unwrap()
                .windows
                .len(),
            0
        );
        assert_ne!(
            zai_response(200, r#"{"code":1311,"msg":"This API key's plan does not include this model","success":false}"#)
                .unwrap_err()
                .issue,
            ReadIssue::CredentialRejected
        );
        // Windows of units this version does not know are unread, not "no plan".
        assert_eq!(
            zai_response(200, r#"{"code":200,"data":{"limits":[{"type":"TOKENS_LIMIT","unit":9,"percentage":10}]}}"#)
                .unwrap_err()
                .issue,
            ReadIssue::InvalidResponse
        );
        let limited = zai_response(429, r#"{"code":1302,"msg":"Rate limit reached"}"#).unwrap_err();
        assert_eq!(limited.issue, ReadIssue::TemporarilyUnavailable);
        assert_eq!(
            zai_response(503, "busy").unwrap_err().issue,
            ReadIssue::TemporarilyUnavailable
        );
        assert_eq!(
            zai_response(200, r#"{"code":200,"data":{"limits":"bad"}}"#)
                .unwrap_err()
                .issue,
            ReadIssue::InvalidResponse
        );
    }

    #[test]
    fn a_remembered_report_belongs_to_its_key_and_revision() {
        let mut entry = Entry {
            credential: "a".into(),
            revision: 1,
            rejected: true,
            report: Some(UsageReport {
                usage: ServerProviderPlanUsage {
                    checked_at: "2026-12-17T00:00:00Z".into(),
                    plan: None,
                    windows: vec![],
                    mcp_tools: None,
                },
            }),
            ..Entry::default()
        };
        assert!(!entry.align("a", 1));
        assert!(
            entry.report.is_some() && entry.rejected,
            "the same key keeps its state"
        );
        assert!(entry.align("b", 1));
        assert!(
            entry.report.is_none() && !entry.rejected,
            "another key starts afresh"
        );
        assert!(!entry.align("b", 1));
        assert!(entry.align("b", 2));
        assert!(entry.report.is_none(), "another destination starts afresh");
    }

    #[test]
    fn persisted_reports_never_contain_the_key() {
        let dir = std::env::temp_dir().join(format!("domovoi-reports-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let service = stored(
            Some("zai"),
            Some("https://api.z.ai/api/anthropic"),
            Some("https://api.z.ai/api/v1"),
        );
        let key = "sk-super-secret-zai-key";
        let report = UsageReport {
            usage: ServerProviderPlanUsage {
                checked_at: "2026-12-17T00:00:00Z".into(),
                plan: Some("max".into()),
                windows: vec![],
                mcp_tools: None,
            },
        };
        let collection = UsageKind::at(&dir);
        {
            let mut entries = crate::util::locked(&collection.entries);
            entries.insert(
                service.id.clone(),
                Entry {
                    credential: store::fingerprint(Some(key)),
                    revision: service.revision,
                    report: Some(report),
                    ..Entry::default()
                },
            );
            collection.persist(&entries);
        }
        let saved = std::fs::read_to_string(dir.join(USAGE_FILE)).unwrap();
        assert!(saved.contains("\"usage\""));
        assert!(!saved.contains(key));
        assert!(!saved.contains("sk-super-secret"));
        let loaded: BTreeMap<String, Saved<UsageReport>> = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded["s"].credential, store::fingerprint(Some(key)));

        let view = usage::view(&dir, &service, Some(key)).unwrap();
        assert!(view.usage.is_some());
        let cleared = usage::view(&dir, &service, Some("sk-another-key")).unwrap();
        assert!(cleared.usage.is_none());
        assert!(!dir.join(USAGE_FILE).exists());
        usage::forget(&dir, &service.id);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_refreshes_share_one_read_and_keep_the_revision() {
        let dir = temp("concurrent");
        let key = zai_key();
        let saved = zai_service(&dir, &key);
        let before = at(&dir).snapshot().unwrap();
        let revision = before.file.find(&saved.id).unwrap().revision;
        let response = raw_zai(
            r#"{"code":200,"success":true,"data":{"level":"max","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":12}]}}"#,
        );
        let (entered, release) = plan_blocked_fetch(&key, response);

        usage::request(&dir, &saved.id, Trigger::Manual);
        tokio::time::timeout(Duration::from_secs(2), entered.notified())
            .await
            .expect("the first read starts");
        usage::request(&dir, &saved.id, Trigger::Manual);
        usage::request(&dir, &saved.id, Trigger::Check);
        assert_eq!(fetch_calls(&key), 1, "refreshes in flight do not overlap");

        release.notify_one();
        wait_idle(&dir, &saved.id).await;
        assert_eq!(fetch_calls(&key), 1);
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        assert_eq!(
            service.revision, revision,
            "reading usage never changes the destination"
        );
        let view = usage::view(&dir, service, current.credential(&saved.id)).unwrap();
        assert_eq!(view.usage.unwrap().plan.as_deref(), Some("max"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn stale_automatic_and_manual_refreshes_follow_the_schedule() {
        let dir = temp("schedule");
        let key = zai_key();
        let saved = zai_service(&dir, &key);
        let service = at(&dir)
            .snapshot()
            .unwrap()
            .file
            .find(&saved.id)
            .unwrap()
            .clone();
        plan_fetch(
            &key,
            vec![
                raw_zai(
                    r#"{"code":200,"success":true,"data":{"level":"max","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":12}]}}"#,
                ),
                raw_zai(
                    r#"{"code":200,"success":true,"data":{"level":"lite","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":34}]}}"#,
                ),
            ],
        );

        seed_usage(
            &dir,
            &service,
            &key,
            "fresh",
            crate::time_fmt::iso_now().into(),
        );
        usage::request(&dir, &saved.id, Trigger::Usage);
        assert_eq!(fetch_calls(&key), 0, "a fresh report is not read again");

        seed_usage(
            &dir,
            &service,
            &key,
            "stale",
            crate::time_fmt::iso_from_millis(
                crate::time_fmt::now_millis() - FRESH.as_millis() as i64 - 1_000,
            )
            .into(),
        );
        usage::request(&dir, &saved.id, Trigger::Usage);
        wait_idle(&dir, &saved.id).await;
        assert_eq!(fetch_calls(&key), 1);
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        assert_eq!(
            usage::view(&dir, service, current.credential(&saved.id))
                .unwrap()
                .usage
                .unwrap()
                .plan
                .as_deref(),
            Some("max")
        );

        usage::request(&dir, &saved.id, Trigger::Manual);
        assert_eq!(
            fetch_calls(&key),
            1,
            "manual refreshes keep the short floor"
        );
        {
            let collection = UsageKind::at(&dir);
            let mut entries = crate::util::locked(&collection.entries);
            entries.get_mut(&saved.id).unwrap().last_attempt = None;
        }
        usage::request(&dir, &saved.id, Trigger::Manual);
        wait_idle(&dir, &saved.id).await;
        assert_eq!(fetch_calls(&key), 2);
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        assert_eq!(
            usage::view(&dir, service, current.credential(&saved.id))
                .unwrap()
                .usage
                .unwrap()
                .plan
                .as_deref(),
            Some("lite")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_persisted_report_keeps_its_checked_time_across_collector_reloads() {
        let dir = temp("reload");
        let checked = "2026-12-17T00:00:00Z";
        let report = UsageReport {
            usage: ServerProviderPlanUsage {
                checked_at: checked.into(),
                plan: Some("max".into()),
                windows: vec![],
                mcp_tools: None,
            },
        };
        let collection = open_collector::<UsageReport>(&dir, USAGE_FILE);
        {
            let mut entries = crate::util::locked(&collection.entries);
            entries.insert(
                "s".into(),
                Entry {
                    credential: store::fingerprint(Some("key")),
                    revision: 3,
                    report: Some(report),
                    ..Entry::default()
                },
            );
            collection.persist(&entries);
        }
        let reopened = open_collector::<UsageReport>(&dir, USAGE_FILE);
        let entries = crate::util::locked(&reopened.entries);
        let loaded = entries.get("s").unwrap();
        let usage = &loaded.report.as_ref().unwrap().usage;
        assert_eq!(loaded.revision, 3);
        assert_eq!(usage.plan.as_deref(), Some("max"));
        assert_eq!(usage.checked_at.as_str(), checked);
        assert!(!is_fresh(
            usage.checked_at.as_str(),
            crate::time_fmt::now_millis()
        ));
        drop(entries);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_a_service_clears_both_account_report_files() {
        let dir = temp("remove");
        let key = zai_key();
        let saved = zai_service(&dir, &key);
        let service = at(&dir)
            .snapshot()
            .unwrap()
            .file
            .find(&saved.id)
            .unwrap()
            .clone();
        seed_usage(
            &dir,
            &service,
            &key,
            "max",
            crate::time_fmt::iso_now().into(),
        );
        let balances = BalanceKind::at(&dir);
        {
            let mut entries = crate::util::locked(&balances.entries);
            entries.insert(
                saved.id.clone(),
                Entry {
                    credential: store::fingerprint(Some(&key)),
                    revision: service.revision,
                    report: Some(BalanceReport {
                        balance: ServerProviderBalance {
                            checked_at: crate::time_fmt::iso_now().into(),
                            usable: true,
                            amounts: vec![],
                        },
                    }),
                    ..Entry::default()
                },
            );
            balances.persist(&entries);
        }
        assert!(dir.join(BALANCE_FILE).exists());
        assert!(dir.join(USAGE_FILE).exists());

        crate::model_services::remove(&dir, &saved.id).unwrap();
        assert!(!dir.join(BALANCE_FILE).exists());
        assert!(!dir.join(USAGE_FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changing_a_key_discards_the_report_without_changing_the_revision() {
        let dir = temp("rotate");
        let old_key = zai_key();
        let new_key = zai_key();
        let saved = zai_service(&dir, &old_key);
        let service = at(&dir)
            .snapshot()
            .unwrap()
            .file
            .find(&saved.id)
            .unwrap()
            .clone();
        seed_usage(
            &dir,
            &service,
            &old_key,
            "max",
            crate::time_fmt::iso_now().into(),
        );
        assert!(dir.join(USAGE_FILE).exists());

        let rotated = crate::model_services::save(
            &dir,
            ModelServiceSaveInput {
                id: Some(saved.id.clone()),
                label: saved.label.clone(),
                preset_id: Some("zai".into()),
                preset_version: Some(1),
                endpoints: saved.endpoints.clone(),
                models: saved.models.clone(),
                credential_policy: ModelServiceCredentialPolicy::Required,
                credential: Some(new_key),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rotated.revision, saved.revision);
        assert!(rotated.usage.unwrap().usage.is_none());
        assert!(!dir.join(USAGE_FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_failed_refresh_keeps_the_last_usage_report_until_a_later_success() {
        let dir = temp("retain");
        let key = zai_key();
        let saved = zai_service(&dir, &key);
        plan_fetch(
            &key,
            vec![
                raw_zai(
                    r#"{"code":200,"success":true,"data":{"level":"max","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":12}]}}"#,
                ),
                Ok(RawResponse {
                    status: 503,
                    retry_after: None,
                    body: b"busy".to_vec(),
                }),
                raw_zai(
                    r#"{"code":200,"success":true,"data":{"level":"lite","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":34}]}}"#,
                ),
            ],
        );

        usage::request(&dir, &saved.id, Trigger::Manual);
        wait_idle(&dir, &saved.id).await;
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        let view = usage::view(&dir, service, current.credential(&saved.id)).unwrap();
        assert_eq!(view.usage.unwrap().plan.as_deref(), Some("max"));
        assert!(view.issue.is_none());

        {
            let collection = UsageKind::at(&dir);
            let mut entries = crate::util::locked(&collection.entries);
            entries.get_mut(&saved.id).unwrap().last_attempt = None;
        }
        usage::request(&dir, &saved.id, Trigger::Manual);
        wait_idle(&dir, &saved.id).await;
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        let view = usage::view(&dir, service, current.credential(&saved.id)).unwrap();
        assert_eq!(
            view.usage.unwrap().plan.as_deref(),
            Some("max"),
            "a temporary failure keeps the last successful report"
        );
        assert_eq!(
            view.issue,
            Some(ServerProviderPlanUsageIssue::TemporarilyUnavailable)
        );

        {
            let collection = UsageKind::at(&dir);
            let mut entries = crate::util::locked(&collection.entries);
            entries.get_mut(&saved.id).unwrap().last_attempt = None;
        }
        usage::request(&dir, &saved.id, Trigger::Manual);
        wait_idle(&dir, &saved.id).await;
        let current = at(&dir).snapshot().unwrap();
        let service = current.file.find(&saved.id).unwrap();
        let view = usage::view(&dir, service, current.credential(&saved.id)).unwrap();
        assert_eq!(view.usage.unwrap().plan.as_deref(), Some("lite"));
        assert!(view.issue.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn account_report_requests_do_not_follow_redirects() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).await;
            socket
                .write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });
        let response = http_client()
            .unwrap()
            .get(format!("http://{address}/report"))
            .send()
            .await
            .expect("a redirect is returned, not followed to a refused port");
        assert_eq!(response.status().as_u16(), 302);
        assert!(response.headers().contains_key("location"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn a_body_without_a_length_stops_at_the_cap() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).await;
            let _ = socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await;
            // Four times the cap, in 8 KiB chunks, with no length up front.
            let chunk = vec![b'x'; 8 * 1024];
            for _ in 0..(4 * MAX_RESPONSE_BYTES / chunk.len()) {
                let head = format!("{:x}\r\n", chunk.len());
                if socket.write_all(head.as_bytes()).await.is_err()
                    || socket.write_all(&chunk).await.is_err()
                    || socket.write_all(b"\r\n").await.is_err()
                {
                    return;
                }
            }
            let _ = socket.write_all(b"0\r\n\r\n").await;
        });
        let response = http_client()
            .unwrap()
            .get(format!("http://{address}/report"))
            .send()
            .await
            .unwrap();
        assert!(response.content_length().is_none());
        let read = capped_body(response, 200, None).await;
        assert_eq!(read.unwrap_err().issue, ReadIssue::InvalidResponse);
        server.abort();
    }
}
