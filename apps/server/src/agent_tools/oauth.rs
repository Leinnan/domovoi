//! Signing in to an MCP server that asks for OAuth (MCP 2025-11-25,
//! "Authorization"). Domovoi is the client: it keeps the tokens in the secret
//! store, and agents reach a signed-in server through [`crate::mcp::forward`],
//! which adds them. No agent holds one.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the MCP `initialize` request that draws the server's challenge"
)]

use super::keep_out_of_logs;
use crate::mcp::forward;
use crate::oauth_callback::{self, Expected, Problem};
use base64::Engine;
use domovoi_model::typed::{McpAuthState, McpSignInStarted, ProjectId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use url::{Host, Url};

/// Where the browser returns to, on the server's own machine.
pub const CALLBACK: &str = "/mcp-oauth/callback";
const REQUEST_LIMIT: Duration = Duration::from_secs(15);
/// How long `tools.serverAuth` waits for one server.
const PROBE_LIMIT: Duration = Duration::from_secs(4);
/// How long a started sign-in can be finished.
const WAIT_LIMIT: Duration = Duration::from_secs(600);
/// A token this close to its end is replaced before it is used.
const EXPIRY_MARGIN_MS: i64 = 60_000;
const LONGEST_DOCUMENT: usize = 1024 * 1024;

/// One server's sign-in: where its tokens are stored.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    userdata: PathBuf,
    secret: String,
}

impl Key {
    /// `project` is the one whose own list defines the server.
    pub(crate) fn new(userdata: &Path, project: Option<&ProjectId>, server: &str) -> Self {
        let whose = format!("{}\n{server}", project.map_or("", |id| id.as_str()));
        Self {
            userdata: userdata.to_owned(),
            secret: format!("mcp-oauth-{}", crate::util::sha256_hex(whose.as_bytes())),
        }
    }
}

/// What a sign-in leaves. With no token in it, it has ended.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    /// The only place its tokens are sent.
    origin: String,
    resource: String,
    token_endpoint: String,
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at_ms: Option<i64>,
}

fn origin(address: &str) -> String {
    Url::parse(address)
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_else(|_| address.to_owned())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn stored(key: &Key) -> Option<Stored> {
    let text = crate::secrets::server_secret(&key.userdata, &key.secret).ok()??;
    serde_json::from_str(&text).ok()
}

fn store(key: &Key, stored: &Stored) -> Result<(), String> {
    let text = serde_json::to_string(stored).map_err(|e| e.to_string())?;
    crate::secrets::set_server_secret(&key.userdata, &key.secret, &text)
        .map_err(|e| format!("Could not store the sign-in: {e}"))
}

/// How the sign-in for the server now at `url` stands; `None` without one.
pub(super) fn state(key: &Key, url: &str) -> Option<McpAuthState> {
    let stored = stored(key).filter(|stored| stored.origin == origin(url))?;
    let ended = stored.refresh_token.is_none()
        && (stored.access_token.is_none() || stored.expires_at_ms.is_some_and(|at| at <= now_ms()));
    Some(if ended {
        McpAuthState::Expired
    } else {
        McpAuthState::SignedIn
    })
}

/// Signs out: the tokens are removed, and a sign-in that waits is dropped.
pub(super) fn forget(key: &Key) {
    cancel(key);
    if let Err(e) = crate::secrets::remove_server_secret(&key.userdata, &key.secret) {
        tracing::warn!("an MCP server's sign-in was not removed: {e}");
    }
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    }
}

/// `address`, if a secret may go there: over TLS, or on this machine when the
/// MCP server itself is on it (`local`).
fn allowed(address: &str, local: bool) -> Result<Url, String> {
    let url = Url::parse(address).map_err(|_| "The sign-in names an address that is not one.")?;
    let safe = url.scheme() == "https" || (url.scheme() == "http" && local && loopback(&url));
    if !safe || !url.has_host() || !url.username().is_empty() || url.password().is_some() {
        return Err(format!(
            "Signing in needs https, and {} is not.",
            url.origin().ascii_serialization()
        ));
    }
    Ok(url)
}

async fn body_of(mut answer: reqwest::Response) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > LONGEST_DOCUMENT {
            return None;
        }
    }
    Some(body)
}

/// The JSON at the first of `addresses` that has it.
async fn document<T: DeserializeOwned>(addresses: &[Url]) -> Result<Option<T>, String> {
    for address in addresses {
        let answer = forward::client()
            .get(address.clone())
            .header("accept", "application/json")
            .timeout(REQUEST_LIMIT)
            .send()
            .await
            .map_err(|e| unreachable(address, &e))?;
        if !answer.status().is_success() {
            continue;
        }
        if let Some(found) = body_of(answer)
            .await
            .and_then(|body| serde_json::from_slice(&body).ok())
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// An address's error without its path or query, which may hold a key.
fn unreachable(address: &Url, error: &reqwest::Error) -> String {
    let why = if error.is_timeout() {
        "it took too long"
    } else {
        "it could not be reached"
    };
    format!(
        "{} did not answer: {why}.",
        address.origin().ascii_serialization()
    )
}

/// What a server says when a request has no token.
#[derive(Debug, Default, PartialEq)]
struct Challenge {
    resource_metadata: Option<String>,
    scope: Option<String>,
}

/// The parameter `name` of a `WWW-Authenticate` value.
fn parameter(header: &str, name: &str) -> Option<String> {
    let mut rest = header;
    while let Some(at) = rest.find('=') {
        let key = rest[..at]
            .rsplit([' ', ',', '\t'])
            .find(|part| !part.is_empty())
            .unwrap_or_default();
        let after = rest[at + 1..].trim_start();
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let mut value = String::new();
            let mut chars = quoted.char_indices();
            let mut end = quoted.len();
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => value.extend(chars.next().map(|(_, c)| c)),
                    '"' => {
                        end = i + 1;
                        break;
                    }
                    c => value.push(c),
                }
            }
            (value, &quoted[end..])
        } else {
            let end = after.find([',', ' ']).unwrap_or(after.len());
            (after[..end].to_owned(), &after[end..])
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(value).filter(|value| !value.is_empty());
        }
        rest = next;
    }
    None
}

/// Asks the server at `url` with no token; `None` when it asks for none.
async fn challenge(url: &Url, headers: &[(String, String)]) -> Result<Option<Challenge>, String> {
    let hello = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "domovoi", "version": env!("CARGO_PKG_VERSION") } } });
    let mut request = forward::client()
        .post(url.clone())
        .header("accept", "application/json, text/event-stream")
        .timeout(REQUEST_LIMIT)
        .json(&hello);
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("authorization") {
            request = request.header(name, value);
        }
    }
    let answer = request.send().await.map_err(|e| unreachable(url, &e))?;
    if answer.status() != reqwest::StatusCode::UNAUTHORIZED {
        return Ok(None);
    }
    let mut challenge = Challenge::default();
    for header in answer.headers().get_all("www-authenticate") {
        let Ok(header) = header.to_str() else {
            continue;
        };
        challenge.resource_metadata = challenge
            .resource_metadata
            .or_else(|| parameter(header, "resource_metadata"));
        challenge.scope = challenge.scope.or_else(|| parameter(header, "scope"));
    }
    Ok(Some(challenge))
}

/// Protected resource metadata (RFC 9728).
#[derive(Deserialize)]
struct Resource {
    resource: String,
    #[serde(default)]
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

/// Authorization server metadata (RFC 8414, OpenID Connect Discovery).
#[derive(Deserialize)]
struct Metadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    registration_endpoint: Option<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

/// The well-known address `name` for `url`: before its path, as RFC 8414 and
/// RFC 9728 have it.
fn well_known(url: &Url, name: &str, with_path: bool) -> Url {
    let mut out = url.clone();
    let path = url.path().trim_end_matches('/');
    let path = if with_path { path } else { "" };
    out.set_path(&format!("/.well-known/{name}{path}"));
    out.set_query(None);
    out.set_fragment(None);
    out
}

fn metadata_addresses(issuer: &Url) -> Vec<Url> {
    let mut addresses = vec![
        well_known(issuer, "oauth-authorization-server", true),
        well_known(issuer, "openid-configuration", true),
    ];
    let path = issuer.path().trim_end_matches('/');
    if !path.is_empty() {
        let mut appended = issuer.clone();
        appended.set_path(&format!("{path}/.well-known/openid-configuration"));
        addresses.push(appended);
    }
    addresses
}

/// Whether `resource` names the server at `url`, or a place it is inside.
fn covers(resource: &Url, url: &Url) -> bool {
    let outer = resource.path().trim_end_matches('/');
    resource.origin() == url.origin()
        && url
            .path()
            .strip_prefix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Who signs a server's users in.
struct Authority {
    metadata: Metadata,
    resource: String,
    scope: Option<String>,
}

async fn discover(url: &Url, challenge: Challenge) -> Result<Authority, String> {
    let local = loopback(url);
    let addresses = match &challenge.resource_metadata {
        Some(address) => vec![allowed(address, local)?],
        None => vec![
            well_known(url, "oauth-protected-resource", true),
            well_known(url, "oauth-protected-resource", false),
        ],
    };
    let found: Option<Resource> = document(&addresses).await?;
    let mut canonical = url.clone();
    canonical.set_query(None);
    canonical.set_fragment(None);
    let (issuer, resource, scopes) = match found {
        Some(found) => {
            let names_it = Url::parse(&found.resource).is_ok_and(|resource| covers(&resource, url));
            if !names_it {
                return Err("The server's sign-in is for another address.".into());
            }
            let issuer = found
                .authorization_servers
                .into_iter()
                .next()
                .ok_or("The server names no authorization server.")?;
            (issuer, found.resource, found.scopes_supported)
        }
        // Servers of the 2025-03-26 specification sign their users in themselves.
        None => (
            url.origin().ascii_serialization(),
            canonical.as_str().trim_end_matches('/').to_owned(),
            vec![],
        ),
    };
    let issuer_url = allowed(&issuer, local)?;
    let metadata: Metadata = document(&metadata_addresses(&issuer_url))
        .await?
        .ok_or("The server asks for a sign-in but does not describe one Domovoi can use.")?;
    if metadata.issuer.trim_end_matches('/') != issuer.trim_end_matches('/') {
        return Err("The authorization server describes itself as another one.".into());
    }
    if !metadata
        .code_challenge_methods_supported
        .iter()
        .any(|method| method == "S256")
    {
        return Err("The authorization server does not support PKCE with S256.".into());
    }
    allowed(&metadata.authorization_endpoint, local)?;
    allowed(&metadata.token_endpoint, local)?;
    let scope = challenge
        .scope
        .or_else(|| Some(scopes.join(" ")).filter(|scope| !scope.is_empty()))
        .map(|mut scope| {
            let offline = "offline_access";
            if metadata.scopes_supported.iter().any(|s| s == offline)
                && !scope.split(' ').any(|s| s == offline)
            {
                scope = format!("{scope} {offline}");
            }
            scope
        });
    Ok(Authority {
        metadata,
        resource,
        scope,
    })
}

/// Dynamic client registration (RFC 7591).
#[derive(Serialize)]
struct Registration<'a> {
    client_name: &'a str,
    redirect_uris: [&'a str; 1],
    grant_types: [&'a str; 2],
    response_types: [&'a str; 1],
    token_endpoint_auth_method: &'a str,
    application_type: &'a str,
}

#[derive(Deserialize)]
struct Registered {
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
}

async fn register(endpoint: &Url, redirect_uri: &str) -> Result<Registered, String> {
    let answer = forward::client()
        .post(endpoint.clone())
        .timeout(REQUEST_LIMIT)
        .json(&Registration {
            client_name: "Domovoi",
            redirect_uris: [redirect_uri],
            grant_types: ["authorization_code", "refresh_token"],
            response_types: ["code"],
            token_endpoint_auth_method: "none",
            application_type: "native",
        })
        .send()
        .await
        .map_err(|e| unreachable(endpoint, &e))?;
    let status = answer.status();
    body_of(answer)
        .await
        .filter(|_| status.is_success())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .ok_or_else(|| {
            format!(
                "The server did not register Domovoi (HTTP {}). Enter the client ID of an app you registered there.",
                status.as_u16()
            )
        })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Seconds {
    Number(f64),
    Text(String),
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    expires_in: Option<Seconds>,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

enum TokenError {
    /// The server said no: what was sent will not work again.
    Refused(String),
    /// It could not be asked, or answered nonsense.
    Failed(String),
}

impl TokenError {
    fn message(self) -> String {
        match self {
            TokenError::Refused(message) | TokenError::Failed(message) => message,
        }
    }
}

/// An OAuth error code, fit to show: they are short words.
fn error_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(64)
        .collect()
}

/// One request to the token endpoint, applied to `into`.
async fn token(into: &mut Stored, grant: &[(&str, &str)]) -> Result<(), TokenError> {
    let endpoint = Url::parse(&into.token_endpoint)
        .map_err(|_| TokenError::Failed("The token address is not one.".into()))?;
    // The serializer cannot be held across an await.
    let body = {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.extend_pairs(grant)
            .append_pair("client_id", &into.client_id)
            .append_pair("resource", &into.resource);
        if let Some(secret) = &into.client_secret {
            form.append_pair("client_secret", secret);
        }
        form.finish()
    };
    let answer = forward::client()
        .post(endpoint.clone())
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .timeout(REQUEST_LIMIT)
        .body(body)
        .send()
        .await
        .map_err(|e| TokenError::Failed(unreachable(&endpoint, &e)))?;
    let status = answer.status().as_u16();
    let body = body_of(answer).await.unwrap_or_default();
    let tokens = serde_json::from_slice::<Tokens>(&body)
        .ok()
        .filter(|_| (200..300).contains(&status));
    let Some(tokens) = tokens else {
        let code = serde_json::from_slice::<Refusal>(&body)
            .map(|refusal| error_code(&refusal.error))
            .unwrap_or_else(|_| format!("HTTP {status}"));
        let message = format!("The server gave no token ({code}).");
        return Err(if matches!(status, 400 | 401) {
            TokenError::Refused(message)
        } else {
            TokenError::Failed(message)
        });
    };
    if tokens
        .token_type
        .is_some_and(|kind| !kind.eq_ignore_ascii_case("bearer"))
    {
        return Err(TokenError::Failed(
            "The server's token is of a kind Domovoi cannot send.".into(),
        ));
    }
    keep_out_of_logs(&tokens.access_token);
    into.access_token = Some(tokens.access_token);
    if let Some(refresh) = tokens.refresh_token {
        keep_out_of_logs(&refresh);
        into.refresh_token = Some(refresh);
    }
    into.expires_at_ms = tokens
        .expires_in
        .and_then(|seconds| match seconds {
            Seconds::Number(seconds) => Some(seconds),
            Seconds::Text(seconds) => seconds.parse().ok(),
        })
        .map(|seconds| now_ms().saturating_add((seconds * 1000.0) as i64));
    Ok(())
}

/// A sign-in that waits for its browser, or has just had its answer.
struct Pending {
    key: Key,
    expected: Expected,
    /// Taken by the first answer.
    exchange: Option<Exchange>,
    done: watch::Sender<Option<Result<(), String>>>,
    started: Instant,
}

struct Exchange {
    stored: Stored,
    issuer: String,
    iss_required: bool,
    verifier: String,
}

/// By `state`.
fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static PENDING: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

fn drop_pending(which: impl Fn(&Pending) -> bool, why: &str) {
    crate::util::locked(pending()).retain(|_, waiting| {
        let goes = which(waiting);
        if goes && waiting.done.borrow().is_none() {
            waiting.done.send_replace(Some(Err(why.to_owned())));
        }
        !goes
    });
}

pub(super) fn cancel(key: &Key) {
    drop_pending(|waiting| waiting.key == *key, "The sign-in was cancelled.");
}

fn redirect_uri() -> Option<String> {
    let port = Url::parse(crate::mcp::ENDPOINT.get()?).ok()?.port()?;
    Some(format!("http://127.0.0.1:{port}{CALLBACK}"))
}

fn random() -> String {
    crate::util::new_uuid().replace('-', "")
}

/// Starts a sign-in to the server at `url`: the page to open.
pub(super) async fn start(
    key: Key,
    name: &str,
    url: &str,
    headers: &[(String, String)],
    client_id: Option<String>,
) -> Result<McpSignInStarted, String> {
    let server = Url::parse(url).map_err(|_| "Enter the server's http or https address.")?;
    let local = loopback(&server);
    allowed(url, local)?;
    let challenge = challenge(&server, headers)
        .await?
        .ok_or_else(|| format!("{name} asks for no sign-in."))?;
    let Authority {
        metadata,
        resource,
        scope,
    } = discover(&server, challenge).await?;
    let redirect_uri = redirect_uri().ok_or("Domovoi's own address is not up yet.")?;
    let (client_id, client_secret) = match client_id.filter(|id| !id.trim().is_empty()) {
        Some(id) => (id.trim().to_owned(), None),
        None => {
            let endpoint = metadata.registration_endpoint.as_deref().ok_or(
                "The server registers no apps by itself. Enter the client ID of an app you registered there.",
            )?;
            let registered = register(&allowed(endpoint, local)?, &redirect_uri).await?;
            (registered.client_id, registered.client_secret)
        }
    };
    if let Some(secret) = &client_secret {
        keep_out_of_logs(secret);
    }
    let verifier = format!("{}{}", random(), random());
    let code_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));
    let state = random();
    let mut page = allowed(&metadata.authorization_endpoint, local)?;
    {
        let mut query = page.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("state", &state)
            .append_pair("code_challenge", &code_challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &resource);
        if let Some(scope) = &scope {
            query.append_pair("scope", scope);
        }
    }
    drop_pending(
        |waiting| waiting.key == key || waiting.started.elapsed() > WAIT_LIMIT,
        "Another sign-in was started.",
    );
    let waiting = Pending {
        key,
        expected: Expected {
            redirect_uri: redirect_uri.clone(),
            state: state.clone(),
        },
        exchange: Some(Exchange {
            stored: Stored {
                origin: origin(url),
                resource,
                token_endpoint: metadata.token_endpoint,
                client_id,
                client_secret,
                access_token: None,
                refresh_token: None,
                expires_at_ms: None,
            },
            issuer: metadata.issuer,
            iss_required: metadata.authorization_response_iss_parameter_supported,
            verifier,
        }),
        done: watch::channel(None).0,
        started: Instant::now(),
    };
    crate::util::locked(pending()).insert(state, waiting);
    Ok(McpSignInStarted {
        url: page.into(),
        redirect_uri,
    })
}

/// Waits until the started sign-in has its answer.
pub(super) async fn finished(key: &Key) -> Result<(), String> {
    let mut done = crate::util::locked(pending())
        .values()
        .find(|waiting| waiting.key == *key)
        .map(|waiting| waiting.done.subscribe())
        .ok_or("No sign-in is waiting.")?;
    match tokio::time::timeout(WAIT_LIMIT, done.wait_for(Option::is_some)).await {
        Ok(Ok(result)) => result.clone().unwrap_or(Ok(())),
        Ok(Err(_)) => Err("The sign-in was dropped.".into()),
        Err(_) => Err("The sign-in was not finished in time.".into()),
    }
}

fn refused(problem: Problem) -> String {
    match problem {
        Problem::TooLong => "That address is too long.",
        Problem::Unreadable => "Paste the whole address the browser ended on.",
        Problem::Foreign => "That address does not answer this sign-in.",
        Problem::NoAnswer => "That address has no answer in it.",
    }
    .to_owned()
}

/// Takes the address a browser ended on, if it answers the sign-in `state`.
async fn answer(state: &str, address: &str) -> Result<(), String> {
    let (key, url, exchange) = {
        let mut all = crate::util::locked(pending());
        let waiting = all
            .get_mut(state)
            .filter(|waiting| waiting.started.elapsed() <= WAIT_LIMIT)
            .ok_or("This sign-in is no longer waiting. Start it again.")?;
        let url = waiting.expected.check(address).map_err(refused)?;
        let exchange = waiting
            .exchange
            .take()
            .ok_or("This sign-in already has its answer.")?;
        (waiting.key.clone(), url, exchange)
    };
    let result = redeem(&key, state, &url, exchange).await;
    if let Some(waiting) = crate::util::locked(pending()).get(state) {
        waiting.done.send_replace(Some(result.clone()));
    }
    result
}

async fn redeem(key: &Key, state: &str, url: &Url, exchange: Exchange) -> Result<(), String> {
    let Exchange {
        mut stored,
        issuer,
        iss_required,
        verifier,
    } = exchange;
    // RFC 9207: an answer from another authorization server is not taken.
    match oauth_callback::single(url, "iss") {
        Some(from) if from != issuer.as_str() => {
            return Err("The answer came from another authorization server.".into());
        }
        None if iss_required => {
            return Err("The answer does not say which server it came from.".into());
        }
        _ => {}
    }
    if let Some(error) = oauth_callback::single(url, "error") {
        return Err(format!("The sign-in was refused ({}).", error_code(&error)));
    }
    let code = oauth_callback::single(url, "code").ok_or_else(|| refused(Problem::NoAnswer))?;
    let redirect_uri = redirect_uri().ok_or("Domovoi's own address is not up yet.")?;
    token(
        &mut stored,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect_uri),
        ],
    )
    .await
    .map_err(TokenError::message)?;
    // Cancelled or signed out while the token was on its way.
    if !crate::util::locked(pending()).contains_key(state) {
        return Err("The sign-in was cancelled.".into());
    }
    store(key, &stored)
}

/// The address a browser on another device ended on.
pub(super) async fn pasted(key: &Key, address: &str) -> Result<(), String> {
    let state = crate::util::locked(pending())
        .iter()
        .find(|(_, waiting)| waiting.key == *key)
        .map(|(state, _)| state.clone())
        .ok_or("No sign-in is waiting. Start it again.")?;
    answer(&state, address).await
}

/// The browser's own visit to [`CALLBACK`], by its query.
pub(crate) async fn returned(query: &str) -> Result<(), String> {
    let redirect = redirect_uri().ok_or("Domovoi's own address is not up yet.")?;
    let address = format!("{redirect}?{query}");
    let url = Url::parse(&address).map_err(|_| refused(Problem::Unreadable))?;
    let state = oauth_callback::single(&url, "state").ok_or_else(|| refused(Problem::Foreign))?;
    answer(&state, &address).await
}

/// One refresh of a server's token at a time: a refresh token works once.
fn refreshing(key: &Key) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    crate::util::locked(LOCKS.get_or_init(Default::default))
        .entry(key.clone())
        .or_default()
        .clone()
}

/// The token to send the server at `url`, renewed when it is due or when the
/// server refused `failed`. `None` once the sign-in no longer works.
pub(crate) async fn access_token(key: &Key, url: &str, failed: Option<&str>) -> Option<String> {
    let lock = refreshing(key);
    let _held = lock.lock().await;
    let mut held = stored(key).filter(|stored| stored.origin == origin(url))?;
    let due = |margin| {
        held.expires_at_ms
            .is_some_and(|at| at <= now_ms().saturating_add(margin))
    };
    let (soon, over) = (due(EXPIRY_MARGIN_MS), due(0));
    if let Some(token) = &held.access_token {
        keep_out_of_logs(token);
        let usable = match failed {
            None => !soon,
            // Another request renewed it already.
            Some(failed) => failed != token,
        };
        if usable {
            return Some(token.clone());
        }
    }
    let Some(refresh) = held.refresh_token.clone() else {
        let still = held
            .access_token
            .clone()
            .filter(|_| failed.is_none() && !over);
        if still.is_none() {
            end(key, held);
        }
        return still;
    };
    let renewed = token(
        &mut held,
        &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
    )
    .await;
    // Signed out while the server was asked: nothing is put back.
    stored(key)?;
    match renewed {
        Ok(()) => {
            if let Err(e) = store(key, &held) {
                tracing::warn!("{e}");
            }
            held.access_token
        }
        Err(TokenError::Refused(why)) => {
            tracing::info!("an MCP server's sign-in ended: {why}");
            end(key, held);
            None
        }
        Err(TokenError::Failed(why)) => {
            tracing::info!("an MCP server's token was not renewed: {why}");
            held.access_token.filter(|_| failed.is_none() && !over)
        }
    }
}

/// Keeps that there was a sign-in, without its tokens.
fn end(key: &Key, mut stored: Stored) {
    (stored.access_token, stored.refresh_token) = (None, None);
    if let Err(e) = store(key, &stored) {
        tracing::warn!("{e}");
    }
}

/// Whether the server at `url`, with no sign-in yet, asks for one.
pub(super) async fn asks(url: &str, headers: &[(String, String)]) -> McpAuthState {
    let Ok(url) = Url::parse(url) else {
        return McpAuthState::None;
    };
    match tokio::time::timeout(PROBE_LIMIT, challenge(&url, headers)).await {
        Ok(Ok(Some(_))) => McpAuthState::Required,
        _ => McpAuthState::None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{masked, remove, resolve, save};
    use super::*;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::{HeaderMap, Method, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use domovoi_model::typed::{
        McpServerEntry, McpServerRemoveInput, McpServerSaveInput, McpTransport,
    };
    use serde_json::json;

    /// An MCP server and its authorization server in one.
    #[derive(Default)]
    struct Fake {
        base: String,
        /// The token the server takes now, and the refresh token that works.
        access: String,
        refresh: String,
        issued: u32,
        /// The PKCE challenge of the sign-in under way.
        challenge: String,
        /// The `Authorization` of each request to the server.
        seen: Vec<String>,
    }

    type Shared = Arc<Mutex<Fake>>;

    async fn mcp(State(fake): State<Shared>, headers: HeaderMap) -> Response {
        let mut fake = fake.lock().unwrap();
        let sent = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        fake.seen.push(sent.clone());
        if !fake.access.is_empty() && sent == format!("Bearer {}", fake.access) {
            return Json(json!({ "jsonrpc": "2.0", "id": 1, "result": {} })).into_response();
        }
        let challenge = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\"",
            fake.base
        );
        (StatusCode::UNAUTHORIZED, [("www-authenticate", challenge)]).into_response()
    }

    async fn resource(State(fake): State<Shared>) -> Response {
        let base = fake.lock().unwrap().base.clone();
        Json(json!({
            "resource": format!("{base}/mcp"),
            "authorization_servers": [format!("{base}/auth")],
            "scopes_supported": ["read"],
        }))
        .into_response()
    }

    async fn metadata(State(fake): State<Shared>) -> Response {
        let base = fake.lock().unwrap().base.clone();
        Json(json!({
            "issuer": format!("{base}/auth"),
            "authorization_endpoint": format!("{base}/auth/authorize"),
            "token_endpoint": format!("{base}/auth/token"),
            "registration_endpoint": format!("{base}/auth/register"),
            "scopes_supported": ["read", "offline_access"],
            "code_challenge_methods_supported": ["S256"],
            "authorization_response_iss_parameter_supported": true,
        }))
        .into_response()
    }

    async fn registration() -> Response {
        (StatusCode::CREATED, Json(json!({ "client_id": "app-1" }))).into_response()
    }

    async fn tokens(State(fake): State<Shared>, body: Bytes) -> Response {
        let mut fake = fake.lock().unwrap();
        let form: HashMap<String, String> =
            url::form_urlencoded::parse(&body).into_owned().collect();
        let field = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
        let proven = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(field("code_verifier").as_bytes()));
        let right = field("client_id") == "app-1"
            && field("resource") == format!("{}/mcp", fake.base)
            && match field("grant_type") {
                "authorization_code" => field("code") == "the-code" && proven == fake.challenge,
                "refresh_token" => field("refresh_token") == fake.refresh,
                _ => false,
            };
        if !right {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_grant" })),
            )
                .into_response();
        }
        fake.issued += 1;
        fake.access = format!("access-{}", fake.issued);
        fake.refresh = format!("refresh-{}", fake.issued);
        Json(json!({
            "access_token": fake.access,
            "token_type": "Bearer",
            "expires_in": 3600,
            "refresh_token": fake.refresh,
        }))
        .into_response()
    }

    async fn served() -> Shared {
        let fake = Shared::default();
        let app = Router::new()
            .route("/mcp", post(mcp))
            .route("/.well-known/oauth-protected-resource/mcp", get(resource))
            .route(
                "/.well-known/oauth-authorization-server/auth",
                get(metadata),
            )
            .route("/auth/register", post(registration))
            .route("/auth/token", post(tokens))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        fake.lock().unwrap().base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        fake
    }

    fn entry(url: &str) -> McpServerSaveInput {
        McpServerSaveInput {
            project_id: None,
            name: "docs".into(),
            previous_name: None,
            server: McpServerEntry {
                enabled: true,
                oauth_client_id: None,
                transport: Some(McpTransport::Http {
                    url: url.into(),
                    headers: vec![],
                }),
            },
        }
    }

    /// The `state` of a started sign-in, the fake told its challenge.
    async fn begun(fake: &Shared, key: &Key, url: &str) -> String {
        let started = start(key.clone(), "docs", url, &[], None).await.unwrap();
        let page = Url::parse(&started.url).unwrap();
        let asked: HashMap<String, String> = page.query_pairs().into_owned().collect();
        let base = fake.lock().unwrap().base.clone();
        assert_eq!(page.path(), "/auth/authorize");
        assert_eq!(asked["client_id"], "app-1");
        assert_eq!(asked["code_challenge_method"], "S256");
        assert_eq!(asked["resource"], format!("{base}/mcp"));
        assert_eq!(asked["scope"], "read offline_access");
        assert_eq!(asked["redirect_uri"], started.redirect_uri);
        fake.lock().unwrap().challenge = asked["code_challenge"].clone();
        asked["state"].clone()
    }

    fn landed(fake: &Shared, state: &str, iss: Option<&str>) -> String {
        let base = fake.lock().unwrap().base.clone();
        let iss = iss.map_or_else(|| format!("{base}/auth"), str::to_owned);
        let mut address = Url::parse(&redirect_uri().unwrap()).unwrap();
        address
            .query_pairs_mut()
            .append_pair("code", "the-code")
            .append_pair("state", state);
        if !iss.is_empty() {
            address.query_pairs_mut().append_pair("iss", &iss);
        }
        address.into()
    }

    /// The route and the token an agent was given for the server.
    fn given(userdata: &Path) -> (String, HeaderMap) {
        let tools = resolve(userdata, None, None, "t");
        assert_eq!(tools.problems, Vec::<String>::new());
        let McpTransport::Http { url, headers } = &tools.servers[0].transport else {
            panic!("not a URL");
        };
        let mut sent = HeaderMap::new();
        sent.insert("authorization", headers[0].value.parse().unwrap());
        (url.rsplit('/').next().unwrap().to_owned(), sent)
    }

    async fn ask(route: &(String, HeaderMap)) -> Response {
        forward::forward(&route.0, Method::POST, &route.1, Bytes::from_static(b"{}")).await
    }

    #[tokio::test]
    async fn a_sign_in_is_kept_by_domovoi_and_sent_for_the_agent() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let _ = crate::mcp::ENDPOINT.set("http://127.0.0.1:1/mcp".into());
        let userdata = std::env::temp_dir().join(crate::util::new_uuid());
        let fake = served().await;
        let url = format!("{}/mcp", fake.lock().unwrap().base);
        save(&userdata, entry(&url)).unwrap();
        let key = Key::new(&userdata, None, "docs");
        assert_eq!(asks(&url, &[]).await, McpAuthState::Required);
        assert_eq!(state(&key, &url), None);

        // An answer that is not this sign-in's, or not from its server.
        let first = begun(&fake, &key, &url).await;
        let foreign = landed(&fake, "another", None);
        assert!(pasted(&key, &foreign).await.is_err());
        let unnamed = landed(&fake, &first, Some(""));
        assert!(
            pasted(&key, &unnamed)
                .await
                .unwrap_err()
                .contains("does not say")
        );
        assert!(
            pasted(&key, &landed(&fake, &first, None)).await.is_err(),
            "once"
        );
        let second = begun(&fake, &key, &url).await;
        let elsewhere = landed(&fake, &second, Some("https://evil.example"));
        assert!(
            pasted(&key, &elsewhere)
                .await
                .unwrap_err()
                .contains("another")
        );
        assert_eq!(state(&key, &url), None);

        let third = begun(&fake, &key, &url).await;
        let waiting = tokio::spawn({
            let key = key.clone();
            async move { finished(&key).await }
        });
        let answered = Url::parse(&landed(&fake, &third, None)).unwrap();
        returned(answered.query().unwrap()).await.unwrap();
        waiting.await.unwrap().unwrap();
        assert_eq!(state(&key, &url), Some(McpAuthState::SignedIn));

        // The agent gets Domovoi's address and its token, never the server's.
        let route = given(&userdata);
        let tools = resolve(&userdata, None, None, "t");
        let told = serde_json::to_string(&tools.servers).unwrap();
        assert!(!told.contains("access-") && !told.contains(&url), "{told}");
        assert!(!masked("\"access-1 refresh-1\"".into()).contains("-1"));
        assert_eq!(ask(&route).await.status(), StatusCode::OK);
        assert_eq!(fake.lock().unwrap().seen.last().unwrap(), "Bearer access-1");

        // The server stops taking the token: a new one, in the same request.
        fake.lock().unwrap().access = "revoked".into();
        assert_eq!(ask(&route).await.status(), StatusCode::OK);
        assert_eq!(fake.lock().unwrap().seen.last().unwrap(), "Bearer access-2");

        // It stops renewing it too: the sign-in has ended.
        {
            let mut fake = fake.lock().unwrap();
            fake.access = "revoked".into();
            fake.refresh = "revoked".into();
        }
        let refused = ask(&route).await;
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
        assert!(!refused.headers().contains_key("www-authenticate"));
        assert_eq!(state(&key, &url), Some(McpAuthState::Expired));
        let left_out = resolve(&userdata, None, None, "t");
        assert!(left_out.servers.is_empty());
        assert!(left_out.problems[0].contains("sign in"), "{left_out:?}");

        // Another place for the server is another server: nothing goes there.
        let again = begun(&fake, &key, &url).await;
        pasted(&key, &landed(&fake, &again, None)).await.unwrap();
        save(&userdata, entry("https://elsewhere.example/mcp")).unwrap();
        assert!(stored(&key).is_none());
        save(&userdata, entry(&url)).unwrap();
        assert_eq!(state(&key, &url), None);

        // Removing it removes the sign-in.
        let last = begun(&fake, &key, &url).await;
        pasted(&key, &landed(&fake, &last, None)).await.unwrap();
        remove(
            &userdata,
            &McpServerRemoveInput {
                project_id: None,
                name: "docs".into(),
            },
        )
        .unwrap();
        assert!(stored(&key).is_none());
        let _ = std::fs::remove_dir_all(userdata);
    }

    #[test]
    fn a_challenge_s_parameters_are_read() {
        let header = r#"Bearer error="invalid_token", error_description="a=b, \"c\"", resource_metadata="https://x.example/.well-known/oauth-protected-resource", scope=files:read"#;
        assert_eq!(
            parameter(header, "resource_metadata").as_deref(),
            Some("https://x.example/.well-known/oauth-protected-resource")
        );
        assert_eq!(parameter(header, "scope").as_deref(), Some("files:read"));
        assert_eq!(parameter(header, "c"), None);
        assert_eq!(parameter("Bearer", "scope"), None);
    }

    #[test]
    fn a_secret_goes_only_over_tls_or_to_this_machine_s_own_server() {
        assert!(allowed("https://auth.example.com/token", false).is_ok());
        assert!(allowed("http://127.0.0.1:9/token", true).is_ok());
        assert!(allowed("http://[::1]:9/token", true).is_ok());
        for (address, local) in [
            ("http://127.0.0.1:9/token", false),
            ("http://auth.example.com/token", true),
            ("https://me@auth.example.com/token", false),
            ("file:///etc/passwd", true),
        ] {
            assert!(allowed(address, local).is_err(), "{address}");
        }
    }

    #[test]
    fn a_resource_covers_its_own_path_and_what_is_under_it() {
        let server = Url::parse("https://x.example/team/mcp").unwrap();
        let covers = |resource: &str| covers(&Url::parse(resource).unwrap(), &server);
        assert!(covers("https://x.example"));
        assert!(covers("https://x.example/team/"));
        assert!(covers("https://x.example/team/mcp"));
        assert!(!covers("https://x.example/tea"));
        assert!(!covers("https://y.example/team/mcp"));
    }
}
