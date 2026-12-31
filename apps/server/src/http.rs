//! HTTP routes and the RPC WebSocket.
//!
//! Domovoi's own, not t3code's: `/health` (the process serves HTTP) and
//! `/ready` (the database answers and startup recovery has run), both
//! unauthenticated, for systemd and monitoring. HTTP responses are gzip or
//! brotli compressed when the client asks (`Accept-Encoding`), except the
//! RPC socket, webhook URLs and media that is compressed already.
//!
//! The RPC socket refuses a client of another orchestration protocol with
//! HTTP 426 before any authentication, as t3code's `/ws` route does.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the MCP route: a JSON-RPC body and its parse-error answer"
)]

use crate::auth::{AuthError, ClientMeta, NewSession, Session, TcpAttempt};
use crate::control;
use crate::rpc;
use crate::state::{ConnCtx, SharedState};
use crate::wire::auth::AuthInvalidError;
use axum::extract::{
    ConnectInfo, Extension, Form, Query, RawQuery, Request, State, WebSocketUpgrade,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use domovoi_model::PROTOCOL_VERSION;
use domovoi_model::typed::{
    AuthAccessTokenResult, AuthTokenType, AuthWebSocketTicketResult, HostNotAllowedRejection,
    InternalRejection, LocalSessionRequest, LocalSessionResult, OperationForbiddenRejection,
    RateLimitedRejection, RemoteAccessRejection, RequestInvalidRejection, RequestRejection,
    ScopeRequiredRejection,
};
use domovoi_remote::RemotePeer;
use domovoi_rpc::{ConnectionOptions, Router as RpcRouter, axum_ws::serve_websocket_until};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};

/// The iroh peer a request came through, as its endpoint id (`None` for TCP).
type Peer = Option<Extension<RemotePeer>>;

fn peer_id(peer: &Peer) -> Option<String> {
    peer.as_ref()
        .map(|Extension(RemotePeer(id))| id.to_string())
}

/// The address a plain TCP request came from. Absent over iroh, on the
/// webhook listener and for a router called without a listener: absent never
/// means "this machine".
type Tcp = Option<Extension<ConnectInfo<SocketAddr>>>;

/// The request's address, an IPv4 one written as IPv6 (`::ffff:127.0.0.1`) as IPv4.
fn tcp_address(tcp: &Tcp) -> Option<IpAddr> {
    tcp.as_ref()
        .map(|Extension(ConnectInfo(address))| address.ip().to_canonical())
}

/// Routes an iroh peer without a session may use: discovery and pairing.
const PAIRING_ROUTES: &[&str] = &[
    crate::wire::environment::ROUTE,
    crate::wire::environment::OLD_ROUTE,
    "/api/auth/session",
    "/oauth/token",
];

fn rpc_router() -> Arc<RpcRouter<ConnCtx>> {
    static ROUTER: OnceLock<Arc<RpcRouter<ConnCtx>>> = OnceLock::new();
    ROUTER.get_or_init(|| Arc::new(rpc::router())).clone()
}

pub fn router(state: SharedState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route(crate::wire::environment::ROUTE, get(environment))
        .route(crate::wire::environment::OLD_ROUTE, get(environment))
        .route("/api/auth/session", get(auth_session))
        .route("/oauth/token", post(token_exchange))
        .route(crate::agent_tools::oauth::CALLBACK, get(mcp_signed_in))
        .route("/api/auth/websocket-ticket", post(ws_ticket))
        .route("/api/auth/websocket-ticket/{use}", post(ws_ticket))
        .route("/api/auth/clients/revoke", post(revoke_client))
        .route(
            "/api/auth/clients/revoke-others",
            post(revoke_other_clients),
        )
        .route("/api/domovoi/remote", get(remote_status))
        .route("/api/domovoi/diagnostics", get(diagnostics_snapshot))
        .route("/api/domovoi/terminals", get(terminal_details))
        .route("/api/domovoi/remote/pairing", post(remote_pairing))
        .route("/api/domovoi/remote/configure", post(remote_configure))
        .route("/api/domovoi/server/stop", post(server_stop))
        .route("/api/domovoi/providers", get(providers_list))
        .route("/api/domovoi/providers/switch", post(provider_switch))
        .route(
            "/api/domovoi/providers/remove-imported",
            post(provider_remove_imported),
        )
        .route("/api/domovoi/model-services", post(model_services))
        .route("/api/domovoi/session/end", post(end_session))
        .route("/api/domovoi/local/session", post(local_session))
        .route(
            "/api/domovoi/push/devices",
            post(push_register).delete(push_unregister),
        )
        .route(
            "/api/domovoi/push/activities",
            post(activity_register).delete(activity_unregister),
        )
        .route(
            "/api/domovoi/push/preferences",
            get(push_prefs_get).put(push_prefs_put),
        )
        .route("/api/domovoi/push/action", post(push_action))
        .merge(crate::push_web::routes())
        .route("/api/orchestration/shell", get(shell_snapshot))
        .route(
            &format!("{}/options", crate::machine_handoff::PEER_ROOT),
            get(peer_handoff_options),
        )
        .route(
            &format!("{}/clone", crate::machine_handoff::PEER_ROOT),
            post(peer_handoff_clone),
        )
        .route(
            &format!("{}/{{id}}", crate::machine_handoff::PEER_ROOT),
            get(peer_handoff_status).put(peer_handoff_import),
        )
        .route(
            crate::peer_delegation::PEER_ROOT,
            post(peer_delegation_launch),
        )
        .route(
            &format!("{}/capabilities", crate::peer_delegation::PEER_ROOT),
            get(peer_delegation_capabilities),
        )
        .route(
            &format!("{}/{{id}}", crate::peer_delegation::PEER_ROOT),
            get(peer_delegation_status),
        )
        .route(
            &format!("{}/{{id}}/cancel", crate::peer_delegation::PEER_ROOT),
            post(peer_delegation_cancel),
        )
        .route(
            "/mcp",
            post(mcp_post)
                .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
                .delete(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .route(
            &format!("{}/{{id}}", crate::mcp::forward::ROUTE),
            post(mcp_filter)
                .get(mcp_filter)
                .delete(mcp_filter)
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/api/assets/attachment/{token}", get(attachment_asset))
        .route(
            &format!("{}/{{token}}", crate::file_images::ROUTE_PREFIX),
            get(project_image),
        )
        .route(
            &format!("{}/{{token}}", crate::diagrams::ROUTE_PREFIX),
            get(diagram_image),
        )
        .route(
            &format!("{}/{{token}}", crate::diagrams::ROUTE_PREFIX_SVG),
            get(diagram_svg),
        )
        .route(
            &format!(
                "{}/{{token}}/{{*path}}",
                crate::artifacts::ROUTE_PREFIX_BUNDLE
            ),
            get(artifact_bundle),
        )
        .route(
            &format!("{}/{{token}}", crate::artifacts::ROUTE_PREFIX_REACT),
            get(artifact_react),
        )
        .route(
            &format!("{}/{{file}}", crate::artifacts::ROUTE_PREFIX_RUNTIME),
            get(artifact_runtime),
        )
        .route(
            &format!("{}/{{token}}", crate::tool_images::ROUTE_PREFIX),
            get(tool_image),
        )
        .route(
            &format!("{}/{{token}}/{{variant}}", crate::blobs::ROUTE_PREFIX),
            get(blob_image),
        )
        .route(
            "/api/assets/{*rest}",
            get(|| async { StatusCode::NOT_FOUND }),
        )
        // PROVIDER_SEND_TURN_MAX_FILE_BYTES (50 MiB); axum's default cap is 2 MiB.
        .route(
            "/api/attachments/upload/{token}",
            post(attachment_upload).layer(axum::extract::DefaultBodyLimit::max(50 * 1024 * 1024)),
        )
        // Only the routes above are compressed.
        .layer(compression())
        .route("/ws", get(ws))
        .route(
            crate::preview::tunnel::ROUTE,
            get(crate::preview::tunnel::handler),
        )
        .route(
            crate::preview::stream::ROUTE,
            get(crate::preview::stream::handler).post(crate::preview::stream::upload),
        )
        .route("/api/hooks/{task}/{token}", hooks_route())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            gate_unknown_peers,
        ))
        // Outermost: a request under a name this server does not answer to reaches nothing.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            guard_host,
        ))
        .with_state(state)
}

/// Host suffixes always answered to: names that only a local resolver gives
/// out (the ones a client accepts for plain `http://`, bar `.local`, where
/// only this machine's own name counts).
const LOCAL_SUFFIXES: &[&str] = &[".localhost", ".ts.net", ".lan", ".internal", ".home.arpa"];

/// The names this server answers to over plain TCP.
///
/// A web page can reach a loopback server through a DNS name of its own that
/// it points at 127.0.0.1 (DNS rebinding); the browser then treats the server
/// as that page's own site. Such a request names the page's host, so a server
/// that answers only to its own names is out of its reach.
#[derive(Debug, Default)]
pub struct HostRules {
    exact: std::collections::HashSet<String>,
    suffixes: Vec<String>,
    any: bool,
}

impl HostRules {
    /// `names` are hosts or URLs the server is known by (`--host`, this
    /// machine's names, `--hooks-url`); `allowed` is
    /// `--allowed-host`: a name, `.suffix` for every name under one, or `*`.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>, allowed: &[String]) -> Self {
        let mut rules = HostRules::default();
        for name in names {
            let host = match url::Url::parse(name) {
                Ok(parsed) if parsed.has_host() => parsed.host_str().unwrap_or_default().to_owned(),
                _ => name.to_owned(),
            };
            rules.add(&host);
        }
        for entry in allowed {
            match entry.trim() {
                "*" => rules.any = true,
                suffix if suffix.starts_with('.') && suffix.len() > 1 => rules
                    .suffixes
                    .push(suffix.trim_end_matches('.').to_ascii_lowercase()),
                name => rules.add(name),
            }
        }
        rules
    }

    fn add(&mut self, host: &str) {
        let host = host_name(host);
        if !host.is_empty() {
            self.exact.insert(host);
        }
    }

    /// Whether a request addressed to `host` (a `Host` header: a name or
    /// address, with or without a port) is answered.
    pub fn allows(&self, host: &str) -> bool {
        let host = host_name(host);
        // No name at all is no name of a web page's.
        if self.any || host.is_empty() || host == "localhost" || host.parse::<IpAddr>().is_ok() {
            return true;
        }
        LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
            || self.exact.contains(&host)
            || self
                .suffixes
                .iter()
                .any(|suffix| host.ends_with(suffix.as_str()))
    }
}

/// Whether a page of `origin` may send a request that changes something to
/// the server addressed as `host`: only the server's own pages (a preview
/// it serves) may.
fn own_origin(origin: &str, host: &str) -> bool {
    let origin = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    origin.split_once("://").is_some_and(|(scheme, rest)| {
        matches!(scheme, "http" | "https") && rest == host.trim().to_ascii_lowercase()
    })
}

/// A `Host` value without its port and trailing dot, in lower case; an IPv6
/// address without its brackets.
fn host_name(host: &str) -> String {
    let host = host.trim();
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        },
    };
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// The names this machine goes by: its host name as the system gives it,
/// that name without its domain, and the short name under `.local`.
pub fn machine_names() -> Vec<String> {
    let Some(name) = sysinfo::System::host_name()
        .ok()
        .map(|name| name.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|name| !name.is_empty())
    else {
        return Vec::new();
    };
    let short = name.split('.').next().unwrap_or_default().to_owned();
    let mut names = vec![format!("{short}.local"), short, name];
    names.retain(|name| !name.is_empty() && name != ".local");
    names.dedup();
    names
}

/// A header's value as it can be logged and sent back: no control
/// characters, and no longer than a host name gets. Bytes that are not
/// text become a character no host rule matches.
fn shown(value: &HeaderValue) -> String {
    String::from_utf8_lossy(value.as_bytes())
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect()
}

/// HTTP 403 for a host or origin this server does not answer to.
fn host_not_allowed(host: &str, message: String) -> Response {
    let rejection = RequestRejection::HostNotAllowed(HostNotAllowedRejection {
        host: host.to_owned(),
        message,
    });
    (
        StatusCode::FORBIDDEN,
        [(header::CACHE_CONTROL, "no-store")],
        Json(rejection),
    )
        .into_response()
}

/// Plain TCP requests must name the server by a host it answers to, and
/// one that changes something must not come from another site's page
/// ([`HostRules`]). Not asked of iroh peers (no browser, no DNS), of the
/// health routes (monitors probe by address or by whatever name they have),
/// nor of webhook URLs, which are public by design and carry their own token.
async fn guard_host(State(state): State<SharedState>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if request.extensions().get::<RemotePeer>().is_some()
        || path == "/health"
        || path == "/ready"
        || path.starts_with("/api/hooks/")
    {
        return next.run(request).await;
    }
    // HTTP/2 has no Host header: the name is in the request's target.
    let host = match request.headers().get(header::HOST) {
        Some(value) => shown(value),
        None => request
            .uri()
            .authority()
            .map(|authority| authority.as_str().to_owned())
            .unwrap_or_default(),
    };
    if !state.hosts.allows(&host) {
        let name = host_name(&host);
        tracing::warn!(%host, "refused a request for a host this server does not answer to");
        return host_not_allowed(
            &host,
            format!(
                "This server does not answer to the name \"{name}\". If you reach it by that name (a reverse proxy, a DNS name of your own), start it with --allowed-host {name}."
            ),
        );
    }
    // `/mcp` is the agents' own route: it takes only a token the server
    // handed its child process, and an agent CLI that names an origin of its
    // own must not lose its tools.
    let safe = matches!(
        *request.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    ) || path == "/mcp"
        || path.starts_with(crate::mcp::forward::ROUTE);
    if !safe && let Some(origin) = request.headers().get(header::ORIGIN) {
        let origin = shown(origin);
        if !own_origin(&origin, &host) {
            tracing::warn!(%origin, "refused a request from a page of another origin");
            return host_not_allowed(
                &origin,
                format!("A page of {origin} may not send requests to this server."),
            );
        }
    }
    next.run(request).await
}

/// Media types whose bodies are compressed already (or are opaque bytes),
/// by prefix: compressing them again costs time and saves nothing.
const PRECOMPRESSED: &[&str] = &[
    "audio/",
    "video/",
    "font/woff",
    "application/zip",
    "application/gzip",
    "application/x-gzip",
    "application/zstd",
    "application/x-7z-compressed",
    "application/x-bzip2",
    "application/x-xz",
    "application/x-rar",
    "application/pdf",
    "application/octet-stream",
];

/// gzip and brotli for responses of 32 bytes or more, when the client
/// accepts them; never images (but SVG), event streams or `PRECOMPRESSED`.
fn compression()
-> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use tower_http::compression::{CompressionLayer, DefaultPredicate, Predicate};
    let not_precompressed =
        |_: StatusCode, _: axum::http::Version, headers: &HeaderMap, _: &axum::http::Extensions| {
            let media = headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase();
            !PRECOMPRESSED.iter().any(|prefix| media.starts_with(prefix))
        };
    CompressionLayer::new()
        .no_deflate()
        .no_zstd()
        .compress_when(DefaultPredicate::new().and(not_precompressed))
}

/// `/health`: the process is up and serves HTTP.
async fn health() -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(Health { status: "ok" }),
    )
        .into_response()
}

/// `/ready`: 200 once the database answers and startup recovery has run, 503 before.
async fn ready(State(state): State<SharedState>) -> Response {
    let store = state.store.clone();
    let database = tokio::task::spawn_blocking(move || {
        store
            .db()
            .read(|c| c.query_row("SELECT 1", [], |row| row.get::<_, i64>(0)))
            .is_ok()
    })
    .await
    .unwrap_or(false);
    let recovered = crate::orchestration::recovery::recovered();
    let (code, status) = match (database, recovered) {
        (true, true) => (StatusCode::OK, "ready"),
        (false, _) => (StatusCode::SERVICE_UNAVAILABLE, "database_unavailable"),
        (true, false) => (StatusCode::SERVICE_UNAVAILABLE, "recovering"),
    };
    (
        code,
        [(header::CACHE_CONTROL, "no-store")],
        Json(Health { status }),
    )
        .into_response()
}

/// The body of `/health` and `/ready`.
#[derive(Serialize)]
struct Health {
    status: &'static str,
}

/// Webhook task URLs and nothing else, for `--hooks-listen`.
pub fn hooks_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/hooks/{task}/{token}", hooks_route())
        .with_state(state)
}

fn hooks_route() -> axum::routing::MethodRouter<SharedState> {
    axum::routing::any(webhook).layer(axum::extract::DefaultBodyLimit::max(
        crate::webhooks::MAX_BODY_BYTES,
    ))
}

/// A webhook task's URL: the body is read raw, so the
/// signature is checked over the exact bytes.
async fn webhook(
    State(state): State<SharedState>,
    axum::extract::Path((task, token)): axum::extract::Path<(String, String)>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    use axum::http::{HeaderValue, Method};
    let respond = |status: u16, body: String, outcome: &'static str| -> Response {
        let mut res = Response::new(axum::body::Body::from(body));
        *res.status_mut() =
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        res.headers_mut().insert(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        res.headers_mut()
            .insert("x-domovoi-hook-outcome", HeaderValue::from_static(outcome));
        res
    };
    if !matches!(
        method,
        Method::GET | Method::POST | Method::PUT | Method::PATCH
    ) {
        // Link checkers probe with HEAD.
        let mut res = respond(
            405,
            "{\"error\":\"method_not_allowed\"}".into(),
            "method_not_allowed",
        );
        res.headers_mut().insert(
            axum::http::header::ALLOW,
            HeaderValue::from_static("GET, POST, PUT, PATCH"),
        );
        return res;
    }
    let headers = headers
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|v| (k.as_str().to_ascii_lowercase(), v.to_owned()))
        })
        .collect();
    let request = crate::webhooks::WebhookRequest {
        method: method.as_str().to_owned(),
        path: format!("/api/hooks/{}", crate::util::encode_uri_component(&task)),
        query: uri.query().unwrap_or_default().to_owned(),
        headers,
        body_text: String::from_utf8_lossy(&body).into_owned(),
        body: body.to_vec(),
    };
    let service = crate::scheduled_tasks::service(&state);
    let (status, json, outcome) = crate::webhooks::trigger(service, &task, &token, request)
        .await
        .http();
    respond(status, json, outcome)
}

/// iroh peers without a live session reach only the pairing routes, and
/// failed pairing attempts over iroh are rate-limited.
async fn gate_unknown_peers(
    State(state): State<SharedState>,
    request: Request,
    next: Next,
) -> Response {
    let Some(RemotePeer(peer)) = request.extensions().get::<RemotePeer>().copied() else {
        return next.run(request).await;
    };
    let peer = peer.to_string();
    let known = match state.auth.known_peer(&peer) {
        Ok(known) => known,
        Err(e) => return internal(e),
    };
    if known {
        return next.run(request).await;
    }
    if !PAIRING_ROUTES.contains(&request.uri().path()) {
        return unauthorized("missing_credential");
    }
    // A stranger exchanging a code: counted before it runs, so parallel
    // requests cannot slip past the limit.
    if request.method() == axum::http::Method::POST && !state.remote.allow_attempt(&peer) {
        return rate_limited();
    }
    next.run(request).await
}

/// HTTP 429 in the shape of t3code's environment errors.
fn rate_limited() -> Response {
    let rejection = RequestRejection::RateLimited(RateLimitedRejection {
        code: "rate_limited".into(),
        retry_after_seconds: 60,
        trace_id: trace_id(),
    });
    let mut res = (StatusCode::TOO_MANY_REQUESTS, Json(rejection)).into_response();
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    res
}

/// `EnvironmentOperationForbiddenError` (HTTP 403).
fn forbidden(reason: &str) -> Response {
    let rejection = RequestRejection::OperationForbidden(OperationForbiddenRejection {
        code: "forbidden".into(),
        reason: reason.into(),
        trace_id: trace_id(),
    });
    (StatusCode::FORBIDDEN, Json(rejection)).into_response()
}

fn unauthorized(reason: &str) -> Response {
    let trace_id = crate::util::sha256_hex(&crate::util::random_bytes::<16>())[..32].to_owned();
    (
        StatusCode::UNAUTHORIZED,
        Json(AuthInvalidError::new(reason, trace_id)),
    )
        .into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!("internal error: {e}");
    let rejection = RequestRejection::Internal(InternalRejection {
        code: "internal_error".into(),
        reason: None,
        trace_id: None,
    });
    (StatusCode::INTERNAL_SERVER_ERROR, Json(rejection)).into_response()
}

fn trace_id() -> String {
    crate::util::sha256_hex(&crate::util::random_bytes::<16>())[..32].to_owned()
}

/// `EnvironmentRequestInvalidError` (HTTP 400).
fn invalid_request(reason: &str) -> Response {
    let rejection = RequestRejection::RequestInvalid(RequestInvalidRejection {
        code: "invalid_request".into(),
        reason: reason.into(),
        trace_id: trace_id(),
    });
    (StatusCode::BAD_REQUEST, Json(rejection)).into_response()
}

/// `EnvironmentScopeRequiredError` (HTTP 403).
fn scope_required(permission: &str) -> Response {
    let scope = permission
        .split(':')
        .next()
        .map(|s| format!("{s}:write"))
        .unwrap_or_default();
    let rejection = RequestRejection::ScopeRequired(ScopeRequiredRejection {
        code: "insufficient_scope".into(),
        required_scope: scope.as_str().into(),
        required_permission: Some(permission.to_owned()),
        trace_id: trace_id(),
    });
    (StatusCode::FORBIDDEN, Json(rejection)).into_response()
}

fn require_permission(
    state: &SharedState,
    headers: &HeaderMap,
    peer: &Peer,
    permission: &str,
) -> Result<Session, Response> {
    let session = require_session(state, headers, peer)?;
    if session.permissions.iter().any(|p| p == permission) {
        Ok(session)
    } else {
        Err(scope_required(permission))
    }
}

fn require_session(
    state: &SharedState,
    headers: &HeaderMap,
    peer: &Peer,
) -> Result<Session, Response> {
    match state.auth.authenticate(headers, peer_id(peer).as_deref()) {
        Ok(Some(s)) => Ok(s),
        Ok(None) => Err(unauthorized(
            if crate::auth::bearer_token(headers).is_some() {
                "invalid_credential"
            } else {
                "missing_credential"
            },
        )),
        Err(e) => Err(internal(e)),
    }
}

/// Signed one-time attachment uploads (the token is the credential).
/// An attachment through the signed URL `assets.createUrl` handed out.
async fn attachment_asset(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let Some((file, mime)) = crate::attachments::read_asset(&state.paths.userdata, &token) else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let disposition = if mime.starts_with("image/") && mime != "image/svg+xml" {
                "inline"
            } else {
                "attachment"
            };
            (
                [
                    (axum::http::header::CONTENT_TYPE, mime),
                    (axum::http::header::CONTENT_DISPOSITION, disposition),
                    (axum::http::header::CACHE_CONTROL, "private, max-age=86400"),
                    (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                bytes,
            )
                .into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}

async fn project_image(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let Some((mime, bytes)) = crate::file_images::read(&state.paths.userdata, &token).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, mime),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, no-store"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

/// An image from the store (`crate::blobs`). What a token names never
/// changes, so a client keeps it for as long as the token works, and asks
/// again with `If-None-Match` for a 304.
async fn blob_image(
    State(state): State<SharedState>,
    axum::extract::Path((token, variant)): axum::extract::Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    use axum::http::header;
    let Some(which) = crate::blobs::Variant::parse(&variant) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let userdata = state.paths.userdata.clone();
    let Ok(Some((path, mime, sha))) =
        tokio::task::spawn_blocking(move || crate::blobs::read(&userdata, &token, which)).await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = format!("\"{sha}-{}\"", which.name());
    const CACHE: &str = "private, max-age=691200, immutable";
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|tag| tag.trim().trim_start_matches("W/") == etag)
        });
    if matches {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::CACHE_CONTROL, CACHE.to_owned()),
            ],
        )
            .into_response();
    }
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let length = file
        .metadata()
        .await
        .map(|meta| meta.len())
        .unwrap_or_default();
    (
        [
            (header::CONTENT_TYPE, mime.to_owned()),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CONTENT_DISPOSITION, "inline".to_owned()),
            (header::CACHE_CONTROL, CACHE.to_owned()),
            (header::ETAG, etag),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response()
}

async fn tool_image(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let (userdata, store) = (state.paths.userdata.clone(), state.store.clone());
    let Ok(Some((mime, bytes))) =
        tokio::task::spawn_blocking(move || crate::tool_images::read(&userdata, &store, &token))
            .await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, mime),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, max-age=86400"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

async fn diagram_image(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let Some(png) = crate::diagrams::read(&state.paths.userdata, &token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, "image/png"),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, max-age=300"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        png,
    )
        .into_response()
}

async fn diagram_svg(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let Some(svg) = crate::diagrams::read_svg(&state.paths.userdata, &token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "image/svg+xml; charset=utf-8",
            ),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, max-age=300"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
        ],
        svg,
    )
        .into_response()
}

async fn artifact_bundle(
    State(state): State<SharedState>,
    axum::extract::Path((token, path)): axum::extract::Path<(String, String)>,
) -> Response {
    let Some((mime, bytes)) = crate::artifacts::read_bundle(&state.paths.userdata, &token, &path)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, mime),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, no-store"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'self' data: blob:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob:; connect-src 'self'; frame-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'self'",
            ),
        ],
        bytes,
    )
        .into_response()
}

/// Where the server machine's browser lands after signing in to an MCP
/// server ([`crate::agent_tools::oauth`]). It takes no session: the `state`
/// in the address is one this server made, and takes once.
async fn mcp_signed_in(peer: Peer, RawQuery(query): RawQuery) -> Response {
    if peer.is_some() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = crate::agent_tools::oauth::returned(&query.unwrap_or_default()).await;
    let (status, title, detail) = match result {
        Ok(()) => (
            StatusCode::OK,
            "Signed in",
            "You can close this page.".to_owned(),
        ),
        Err(why) => (StatusCode::BAD_REQUEST, "Not signed in", why),
    };
    let detail = detail
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{title} · Domovoi</title><body style=\"font:16px system-ui;margin:3em auto;max-width:28em;padding:0 1em\"><h1>{title}</h1><p>{detail}</p>"
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        page,
    )
        .into_response()
}

async fn artifact_react(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Response {
    let Some(html) = crate::artifacts::read_react_preview(&state.paths.userdata, &token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (axum::http::header::CONTENT_DISPOSITION, "inline"),
            (axum::http::header::CACHE_CONTROL, "private, max-age=300"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        html,
    )
        .into_response()
}

async fn artifact_runtime(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    let Some((mime, bytes)) = crate::artifacts::read_runtime_asset(&file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, mime),
            (
                axum::http::header::CACHE_CONTROL,
                "public, max-age=31536000, immutable",
            ),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

async fn attachment_upload(
    State(state): State<SharedState>,
    axum::extract::Path(token): axum::extract::Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let userdata = &state.paths.userdata;
    let Some(claims) = crate::attachments::validate_token(userdata, &token) else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    if let Some(len) = headers
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
    {
        if len.parse::<u64>().ok() != Some(claims.size_bytes) {
            return (
                StatusCode::BAD_REQUEST,
                "Content-Length must match the upload size.",
            )
                .into_response();
        }
    }
    match crate::attachments::store_upload(userdata, &claims, &body) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err((status, detail)) => (
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            detail,
        )
            .into_response(),
    }
}

async fn environment(State(state): State<SharedState>) -> impl IntoResponse {
    Json(state.environment.clone())
}

async fn auth_session(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    match state.auth.authenticate(&headers, peer_id(&peer).as_deref()) {
        Ok(session) => Json(state.auth.session_state(session.as_ref())).into_response(),
        Err(e) => internal(e),
    }
}

/// Lets a pairing attempt over plain TCP run, within its address's budget
/// of failed ones (`Auth::begin_tcp_pairing`); `Err` is the 429 to answer
/// with. Attempts over iroh are counted per device in `gate_unknown_peers`.
fn begin_pairing(
    state: &SharedState,
    peer: &Peer,
    tcp: &Tcp,
    code: &str,
) -> Result<Option<TcpAttempt>, Response> {
    if peer.is_some() {
        return Ok(None);
    }
    match state.auth.begin_tcp_pairing(tcp_address(tcp), code) {
        Ok(TcpAttempt::Refused) => Err(rate_limited()),
        Ok(attempt) => Ok(Some(attempt)),
        Err(e) => Err(internal(e)),
    }
}

/// A pairing attempt that ended in a session no longer counts against its address.
fn paired(state: &SharedState, tcp: &Tcp, attempt: Option<TcpAttempt>) {
    if attempt == Some(TcpAttempt::Counted) {
        state.auth.tcp_pairing_succeeded(tcp_address(tcp));
    }
    state.pulse.notify_one();
}

const GRANT_TOKEN_EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const TOKEN_TYPE_ACCESS: &str = "urn:ietf:params:oauth:token-type:access_token";

/// Whether a token exchange's `subject_token_type` says the token is a
/// pairing code, under the name it has or the one it had.
fn is_pairing_code(subject_token_type: &str) -> bool {
    use crate::wire::environment::{OLD_TOKEN_TYPE_BOOTSTRAP, TOKEN_TYPE_BOOTSTRAP};
    subject_token_type == TOKEN_TYPE_BOOTSTRAP || subject_token_type == OLD_TOKEN_TYPE_BOOTSTRAP
}

/// The body of a token exchange (form-encoded).
#[derive(Deserialize)]
struct TokenRequest {
    grant_type: String,
    subject_token: String,
    subject_token_type: String,
    requested_token_type: String,
    scope: Option<String>,
    client_label: Option<String>,
    client_device_type: Option<String>,
    client_os: Option<String>,
}

/// RFC 8693 token exchange: a pairing code for a bearer access token. Over
/// iroh the token is bound to the peer's key.
async fn token_exchange(
    State(state): State<SharedState>,
    peer: Peer,
    tcp: Tcp,
    Form(body): Form<TokenRequest>,
) -> Response {
    if body.grant_type != GRANT_TOKEN_EXCHANGE
        || !is_pairing_code(&body.subject_token_type)
        || body.requested_token_type != TOKEN_TYPE_ACCESS
    {
        return invalid_request("invalid_command");
    }
    let scope = match body.scope.as_deref().map(str::trim) {
        Some("") => return invalid_request("invalid_scope"),
        Some(s) => Some(s.split_whitespace().map(str::to_owned).collect::<Vec<_>>()),
        None => None,
    };
    let trimmed = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let new = NewSession {
        client: ClientMeta {
            label: trimmed(body.client_label),
            device_type: trimmed(body.client_device_type),
            os: trimmed(body.client_os),
        },
        peer: peer_id(&peer),
        scope,
    };
    let attempt = match begin_pairing(&state, &peer, &tcp, &body.subject_token) {
        Ok(attempt) => attempt,
        Err(refused) => return refused,
    };
    match state.auth.create_session(&body.subject_token, new) {
        Ok((token, session)) => {
            paired(&state, &tcp, attempt);
            let expires_in = crate::util::seconds_until(&session.expires_at);
            let mut res = Json(AuthAccessTokenResult {
                access_token: token,
                issued_token_type: TOKEN_TYPE_ACCESS.to_owned(),
                token_type: AuthTokenType::Bearer,
                expires_in: expires_in.into(),
                scope: session.scopes.join(" "),
            })
            .into_response();
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            res
        }
        Err(AuthError::InvalidCredential) => unauthorized("invalid_credential"),
        Err(AuthError::InvalidScope) => invalid_request("scope_not_granted"),
        Err(e) => internal(e),
    }
}

/// How long the code a same-machine sign-in is made through lives: it is
/// minted and used in the same call.
const LOCAL_SIGN_IN_CODE_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// Domovoi only: a client on this machine signs in without a pairing code, by
/// naming a request file it wrote in the server's home (`crate::local`). The
/// session is the one a pairing code from `domovoi-server pair` on this
/// machine would give: full access, a bearer token, not bound to a device.
///
/// Only for a program on this machine: over a loopback TCP connection, never
/// over iroh, and never from a web page (a browser names the page with
/// `Origin` on a POST, and a page cannot write the request file anyway).
async fn local_session(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    tcp: Tcp,
    Json(body): Json<LocalSessionRequest>,
) -> Response {
    let loopback = tcp_address(&tcp).is_some_and(|address| address.is_loopback());
    if peer.is_some() || !loopback || headers.contains_key(header::ORIGIN) {
        return forbidden("local_sign_in_is_for_this_machine");
    }
    if !state.local.is_published() {
        return forbidden("local_sign_in_is_off");
    }
    let Some(proof) = state.local.redeem(&body.request) else {
        return unauthorized("invalid_credential");
    };
    let trimmed = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let new = NewSession {
        client: ClientMeta {
            label: trimmed(body.client_label),
            device_type: trimmed(body.client_device_type),
            os: trimmed(body.client_os),
        },
        peer: None,
        scope: None,
    };
    let session = state
        .auth
        .issue_local_pairing_code(LOCAL_SIGN_IN_CODE_TTL)
        .and_then(|code| state.auth.create_session(&code, new));
    match session {
        Ok((access_token, _)) => {
            state.pulse.notify_one();
            let result = LocalSessionResult {
                access_token,
                proof,
                environment_id: state.environment.environment_id.clone(),
            };
            ([(header::CACHE_CONTROL, "no-store")], Json(result)).into_response()
        }
        Err(e) => internal(e),
    }
}

/// A one-time ticket for the RPC WebSocket (`/ws?wsTicket=…`), for clients
/// that authenticate with a bearer token.
async fn ws_ticket(State(state): State<SharedState>, headers: HeaderMap, peer: Peer) -> Response {
    let session = match require_session(&state, &headers, &peer) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (ticket, expires_at) = state.auth.mint_ws_ticket(&session);
    let mut res = Json(AuthWebSocketTicketResult {
        ticket,
        expires_at: expires_at.into(),
        protocol: Some(PROTOCOL_VERSION),
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeRequest {
    pub session_id: String,
}

/// The body of `POST /api/auth/clients/revoke` (`AuthRevokeClientSessionResult`): whether a session was signed out.
#[derive(Serialize)]
struct Revoked {
    revoked: bool,
}

/// The body of `POST /api/auth/clients/revoke-others` (`AuthRevokeOtherClientSessionsResult`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RevokedOthers {
    revoked_count: usize,
}

/// The body of `POST /api/domovoi/session/end`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SignedOut {
    signed_out: bool,
}

/// The body of `POST /api/domovoi/server/stop`.
#[derive(Serialize)]
struct Stopping {
    stopping: bool,
}

/// The body of the push and Live Activity registration routes:
/// whether the device is registered now, and after registering whether this
/// server can send pushes at all.
#[derive(Serialize)]
struct PushRegistration {
    registered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    configured: Option<bool>,
}

/// The body of `GET /api/orchestration/shell` for a client that is up to date (`{ resumable: true }`).
#[derive(Serialize)]
struct Resumable {
    resumable: bool,
}

async fn revoke_client(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<RevokeRequest>,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "access:write") {
        Ok(s) => s,
        Err(r) => return r,
    };
    if crate::auth::session_id(&session.token_hash) == body.session_id {
        return forbidden("current_session_revoke_not_allowed");
    }
    // A remote device may sign out other remote devices, not the machine's own sessions.
    match control::revoke(&state, &body.session_id, peer.is_some()) {
        Ok(control::Revoked::Done) => Json(Revoked { revoked: true }).into_response(),
        Ok(control::Revoked::NotFound) => Json(Revoked { revoked: false }).into_response(),
        Ok(control::Revoked::Forbidden) => forbidden("local_session_revoke_not_allowed"),
        Err(e) => internal(e),
    }
}

async fn revoke_other_clients(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "access:write") {
        Ok(s) => s,
        Err(r) => return r,
    };
    match control::revoke_others(&state, &session.token_hash, peer.is_some()) {
        Ok(revoked_count) => Json(RevokedOthers { revoked_count }).into_response(),
        Err(e) => internal(e),
    }
}

async fn terminal_details(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    if let Err(response) = require_permission(&state, &headers, &peer, "terminal:read") {
        return response;
    }
    Json(state.terminals.attention_summaries()).into_response()
}

/// Domovoi only: local-only connection diagnostics (zero external telemetry).
async fn diagnostics_snapshot(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:read") {
        return r;
    }
    let (hits, misses) = state.auth.cache_stats();
    Json(state.diagnostics.snapshot(hits, misses)).into_response()
}

/// Domovoi only: remote access status.
async fn remote_status(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:read") {
        return r;
    }
    Json(control::remote_status(&state, peer.is_none())).into_response()
}

#[derive(Deserialize)]
struct PushDevice {
    token: String,
    /// `sandbox` (debug builds) or `production`.
    #[serde(default)]
    environment: Option<String>,
}

/// Domovoi only: an iPhone registers its APNs token for this session.
async fn push_register(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<PushDevice>,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "orchestration:read") {
        Ok(s) => s,
        Err(r) => return r,
    };
    let environment = body.environment.as_deref().unwrap_or("production");
    if !crate::push::valid_token(&body.token) || !matches!(environment, "sandbox" | "production") {
        return invalid_request("invalid_command");
    }
    match crate::push::register(
        &state.store.db(),
        &body.token.to_ascii_lowercase(),
        environment,
        &session.token_hash,
    ) {
        Ok(()) => {
            state.pulse.notify_one();
            Json(PushRegistration {
                registered: true,
                configured: Some(state.push_configured),
            })
            .into_response()
        }
        Err(e) => internal(e),
    }
}

async fn push_unregister(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<PushDevice>,
) -> Response {
    let session = match require_session(&state, &headers, &peer) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // A session removes its own registration, nobody else's.
    match crate::push::unregister(
        &state.store.db(),
        &body.token.to_ascii_lowercase(),
        &session.token_hash,
    ) {
        Ok(()) => Json(PushRegistration {
            registered: false,
            configured: None,
        })
        .into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivityRegistration {
    token: String,
    #[serde(default)]
    thread_id: String,
    #[serde(default)]
    environment: Option<String>,
    /// The token is the device's push-to-start token (no thread): the
    /// server may start Live Activities with it while the app is closed.
    #[serde(default)]
    start: bool,
    /// `"thread"` (default) or `"fleet"` (unified Mission Control Live Activity).
    #[serde(default)]
    kind: Option<String>,
}

/// Domovoi only: a Live Activity the app started for a thread (or the unified
/// Fleet activity), or the token that starts one on this device. Either belongs
/// to the session that registers it.
async fn activity_register(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<ActivityRegistration>,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "orchestration:read") {
        Ok(s) => s,
        Err(r) => return r,
    };
    let environment = body.environment.as_deref().unwrap_or("production");
    let raw_kind = body.kind.as_deref().unwrap_or("thread");
    if !crate::push::valid_token(&body.token)
        || !matches!(environment, "sandbox" | "production")
        || !matches!(raw_kind, "thread" | "fleet")
    {
        return invalid_request("invalid_command");
    }
    let stored_kind = match (raw_kind, body.start) {
        ("fleet", true) => {
            if !body.thread_id.is_empty() {
                return invalid_request("invalid_command");
            }
            "start_fleet"
        }
        ("fleet", false) => {
            if !body.thread_id.is_empty() {
                return invalid_request("invalid_command");
            }
            "fleet"
        }
        ("thread", true) => {
            if !body.thread_id.is_empty() {
                return invalid_request("invalid_command");
            }
            "start_thread"
        }
        ("thread", false) => {
            if body.thread_id.is_empty() {
                return invalid_request("invalid_command");
            }
            "thread"
        }
        _ => return invalid_request("invalid_command"),
    };
    // Without an APNs key nothing would ever be sent to it: nothing is kept.
    if !state.push_configured {
        return Json(PushRegistration {
            registered: false,
            configured: Some(false),
        })
        .into_response();
    }
    // Only a thread this server has: nothing is kept for one it never will.
    if stored_kind == "thread"
        && !matches!(
            crate::orchestration::projection::thread_shell(&state.store, &body.thread_id),
            Ok(Some(_))
        )
    {
        return invalid_request("unknown_thread");
    }
    match crate::push::register_activity_kind(
        &state.store.db(),
        &body.thread_id,
        stored_kind,
        &body.token.to_ascii_lowercase(),
        environment == "sandbox",
        &session.token_hash,
    ) {
        Ok(()) => Json(PushRegistration {
            registered: true,
            configured: Some(state.push_configured),
        })
        .into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushPrefsUpdate {
    prefs: domovoi_model::typed::DevicePushPrefs,
    #[serde(default)]
    e2ee_public_key: Option<String>,
}

async fn push_prefs_get(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "orchestration:read") {
        Ok(s) => s,
        Err(r) => return r,
    };
    let (prefs, key) = crate::push::load_device_prefs(&state.store.db(), &session.token_hash);
    Json(serde_json::json!({
        "prefs": prefs.unwrap_or_default(),
        "e2eePublicKey": key,
        "configured": state.push_configured,
    }))
    .into_response()
}

async fn push_prefs_put(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<PushPrefsUpdate>,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "orchestration:read") {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Some(key) = body.e2ee_public_key.as_deref()
        && !crate::push_crypto::valid_public_key(key)
    {
        return invalid_request("invalid_command");
    }
    match crate::push::save_device_prefs(
        &state.store.db(),
        &session.token_hash,
        &body.prefs,
        body.e2ee_public_key.as_deref(),
    ) {
        Ok(()) => Json(serde_json::json!({
            "saved": true,
            "configured": state.push_configured,
        }))
        .into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushActionRequest {
    thread_id: String,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    question_id: Option<String>,
    /// `"accept" | "acceptForSession" | "decline" | "answer" | "stop"`
    action: String,
    #[serde(default)]
    text: Option<String>,
}

/// Idempotent headless action endpoint for iOS Live Activity intents, widget
/// buttons, and notification responses (no WebSocket snapshot needed).
async fn push_action(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<PushActionRequest>,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "orchestration:operate") {
        return r;
    }
    if body.thread_id.is_empty() {
        return invalid_request("invalid_command");
    }
    let shell = match crate::orchestration::projection::thread_shell(&state.store, &body.thread_id)
    {
        Ok(Some(shell)) => shell,
        Ok(None) => {
            return Json(serde_json::json!({
                "ok": false,
                "reason": "unknown_thread",
                "status": "failed",
                "pendingCount": 0,
            }))
            .into_response();
        }
        Err(e) => return internal(e),
    };
    let pending_count = |store: &crate::store::Store| -> usize {
        store
            .thread_ids()
            .unwrap_or_default()
            .into_iter()
            .filter(|(id, _)| {
                crate::orchestration::projection::thread_shell(store, id)
                    .ok()
                    .flatten()
                    .is_some_and(|s| {
                        domovoi_model::typed::shell_status(&s)
                            == domovoi_model::typed::ShellStatus::Approval
                    })
            })
            .count()
    };
    let command_id = format!("push-action-{}", crate::time_fmt::now_millis());
    let cmd_json = match body.action.as_str() {
        "accept" | "acceptForSession" | "decline" => {
            let Some(pending) = shell.pending_runtime_request.as_ref() else {
                return Json(serde_json::json!({
                    "ok": false,
                    "reason": "already_resolved",
                    "status": "already_resolved",
                    "pendingCount": pending_count(&state.store),
                }))
                .into_response();
            };
            if let Some(expected) = body.request_id.as_deref().filter(|r| !r.is_empty())
                && pending.id.as_str() != expected
            {
                return Json(serde_json::json!({
                    "ok": false,
                    "reason": "already_resolved",
                    "status": "already_resolved",
                    "pendingCount": pending_count(&state.store),
                }))
                .into_response();
            }
            serde_json::json!({
                "type": "runtime-request.respond",
                "commandId": command_id,
                "threadId": body.thread_id,
                "requestId": pending.id.as_str(),
                "decision": body.action,
            })
        }
        "answer" => {
            let Some(pending) = shell.pending_runtime_request.as_ref() else {
                return Json(serde_json::json!({
                    "ok": false,
                    "reason": "already_resolved",
                    "status": "already_resolved",
                    "pendingCount": pending_count(&state.store),
                }))
                .into_response();
            };
            if let Some(expected) = body.request_id.as_deref().filter(|r| !r.is_empty())
                && pending.id.as_str() != expected
            {
                return Json(serde_json::json!({
                    "ok": false,
                    "reason": "already_resolved",
                    "status": "already_resolved",
                    "pendingCount": pending_count(&state.store),
                }))
                .into_response();
            }
            let (Some(qid), Some(text)) = (
                body.question_id.as_deref().filter(|s| !s.is_empty()),
                body.text
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) else {
                return invalid_request("invalid_command");
            };
            let mut answers = serde_json::Map::new();
            answers.insert(qid.to_owned(), serde_json::json!([text]));
            serde_json::json!({
                "type": "runtime-request.respond",
                "commandId": command_id,
                "threadId": body.thread_id,
                "requestId": pending.id.as_str(),
                "decision": "accept",
                "answers": answers,
            })
        }
        "stop" => {
            if shell.active_run_id.is_none() {
                return Json(serde_json::json!({
                    "ok": false,
                    "reason": "not_working",
                    "status": "not_working",
                    "pendingCount": pending_count(&state.store),
                }))
                .into_response();
            }
            serde_json::json!({
                "type": "thread.stop",
                "commandId": command_id,
                "threadId": body.thread_id,
            })
        }
        _ => return invalid_request("invalid_command"),
    };
    match crate::rpc::shell::dispatch_command(&state.orchestrator, cmd_json).await {
        Ok(_) => Json(serde_json::json!({
            "ok": true,
            "status": "succeeded",
            "pendingCount": pending_count(&state.store),
        }))
        .into_response(),
        Err(e) => Json(serde_json::json!({
            "ok": false,
            "reason": format!("{:?}", e.refusal),
            "status": "failed",
            "pendingCount": pending_count(&state.store),
        }))
        .into_response(),
    }
}

async fn activity_unregister(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<ActivityRegistration>,
) -> Response {
    let session = match require_session(&state, &headers, &peer) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // A session removes its own registration, nobody else's.
    match crate::push::unregister_activity(
        &state.store.db(),
        &body.token.to_ascii_lowercase(),
        &session.token_hash,
    ) {
        Ok(()) => Json(PushRegistration {
            registered: false,
            configured: None,
        })
        .into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PairingRequest {
    /// Minutes the code stays valid (default 10).
    ttl_minutes: Option<u64>,
    /// Grant only these permissions; they must be among the caller's own.
    permissions: Option<Vec<String>>,
}

/// Domovoi only: mints a pairing code and returns the `domovoi://connect` link for it.
async fn remote_pairing(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    body: Option<Json<PairingRequest>>,
) -> Response {
    let session = match require_permission(&state, &headers, &peer, "access:write") {
        Ok(s) => s,
        Err(r) => return r,
    };
    // No link for another device where the managed policy allows none (`crate::policy`).
    let policy = crate::policy::current();
    if !policy.allows_remote_clients() {
        let message = policy
            .refuse_remote_clients(Some("so no link for another device is made".into()))
            .to_string();
        return (
            StatusCode::FORBIDDEN,
            Json(RequestRejection::RemoteAccess(RemoteAccessRejection {
                message,
            })),
        )
            .into_response();
    }
    let body = body.map(|b| b.0).unwrap_or_default();
    let ttl = std::time::Duration::from_secs(body.ttl_minutes.unwrap_or(10).clamp(1, 24 * 60) * 60);
    // A new device gets at most what the session minting the code holds.
    let grant = match body.permissions {
        Some(wanted)
            if wanted.is_empty() || wanted.iter().any(|p| !session.permissions.contains(p)) =>
        {
            return invalid_request("scope_not_granted");
        }
        Some(wanted) => crate::auth::Grant::limited(wanted),
        None => crate::auth::Grant {
            scopes: session.scopes.clone(),
            permissions: session.permissions.clone(),
        },
    };
    match control::pairing_link(&state, ttl, &grant).await {
        Ok(link) => Json(link).into_response(),
        Err(e) => internal(e),
    }
}

/// What `POST /api/domovoi/remote/configure` is asked: remote access on or off,
/// and optionally the relays to use.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureRequest {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relays: Option<Vec<String>>,
}

/// Domovoi only: turns remote access on or off (saved in `<home>/remote.json`).
async fn remote_configure(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<ConfigureRequest>,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:write") {
        return r;
    }
    if peer.is_some() {
        // A remote device cannot turn remote access off, change its relays or
        // restart it: each would cut off that device and every other one.
        // Asking for what is already so is answered with the status.
        return if body.enabled && body.relays.is_none() {
            Json(control::remote_status(&state, false)).into_response()
        } else {
            forbidden("remote_access_is_changed_locally")
        };
    }
    match control::set_remote(&state, body.enabled, body.relays).await {
        Ok(()) => Json(control::remote_status(&state, true)).into_response(),
        Err(e) => {
            // What the caller typed is echoed back; why the endpoint failed stays in the log.
            let message = match &e {
                crate::remote::RemoteError::InvalidRelay(m)
                | crate::remote::RemoteError::Refused(m) => m.clone(),
                _ => "Remote access could not start. See the server log.".to_owned(),
            };
            (
                StatusCode::BAD_REQUEST,
                Json(RequestRejection::RemoteAccess(RemoteAccessRejection {
                    message,
                })),
            )
                .into_response()
        }
    }
}

/// Domovoi only: the caller signs itself out (a device forgetting this server):
/// its session, sockets and push registrations end.
async fn end_session(State(state): State<SharedState>, headers: HeaderMap, peer: Peer) -> Response {
    let session = match require_session(&state, &headers, &peer) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match state
        .auth
        .revoke(&crate::auth::session_id(&session.token_hash), false)
    {
        Ok(_) => {
            control::forget(&state, std::slice::from_ref(&session.token_hash));
            Json(SignedOut { signed_out: true }).into_response()
        }
        Err(e) => internal(e),
    }
}

/// Domovoi only: stops the server (`domovoi-server stop`); never from a remote device.
/// The agent MCP server (`crate::mcp`): JSON-RPC over POST, answered as
/// JSON; local connections with a session's bearer token only.
async fn mcp_post(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    body: axum::body::Bytes,
) -> Response {
    if peer.is_some() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !crate::mcp::known_token(token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(msg) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }))).into_response();
    };
    match msg {
        serde_json::Value::Array(batch) => {
            let mut out = vec![];
            for m in &batch {
                if let Some(r) = crate::mcp::handle(&state, token, m).await {
                    out.push(r);
                }
            }
            if out.is_empty() {
                StatusCode::ACCEPTED.into_response()
            } else {
                Json(serde_json::Value::Array(out)).into_response()
            }
        }
        m => match crate::mcp::handle(&state, token, &m).await {
            Some(r) => Json(r).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

/// An MCP server of the user's, reached through Domovoi
/// (`crate::mcp::forward`); local connections with the route's token only.
async fn mcp_filter(
    axum::extract::Path(id): axum::extract::Path<String>,
    method: axum::http::Method,
    headers: HeaderMap,
    peer: Peer,
    body: axum::body::Bytes,
) -> Response {
    if peer.is_some() {
        return StatusCode::FORBIDDEN.into_response();
    }
    crate::mcp::forward::forward(&id, method, &headers, body).await
}

async fn server_stop(State(state): State<SharedState>, headers: HeaderMap, peer: Peer) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:write") {
        return r;
    }
    if peer.is_some() {
        return forbidden("server_is_stopped_locally");
    }
    tracing::info!("Stop requested");
    state.shutdown.cancel();
    Json(Stopping { stopping: true }).into_response()
}

/// A provider command the server refuses: HTTP 400 with why, in words.
fn provider_refusal(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "_tag": "ProviderSwitchError", "message": message })),
    )
        .into_response()
}

/// What `POST /api/domovoi/model-services` is asked, for `domovoi-server
/// services …`: the `modelServices.*` operation and its input.
#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum ModelServicesRequest {
    List,
    Detect,
    Save {
        input: domovoi_model::typed::ModelServiceSaveInput,
    },
    Remove {
        id: String,
    },
    Test {
        target: domovoi_model::typed::ModelServiceTarget,
    },
    Discover {
        input: domovoi_model::typed::ModelServiceDiscoverInput,
    },
    SetDefault {
        input: domovoi_model::typed::ModelServiceSetDefaultInput,
    },
}

/// Domovoi only, for `domovoi-server services …` on this machine: the
/// model service operations the apps call, through the running server so
/// it restarts what a changed key or address affects and tells the apps.
async fn model_services(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<ModelServicesRequest>,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:write") {
        return r;
    }
    if peer.is_some() {
        return forbidden("model_services_are_configured_locally");
    }
    type Answer = Result<serde_json::Value, String>;
    fn to_value<T: Serialize>(result: Result<T, String>) -> Answer {
        result.and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
    }
    async fn blocking(work: impl FnOnce() -> Answer + Send + 'static) -> Answer {
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| e.to_string())?
    }
    let userdata = state.paths.userdata.clone();
    let (changes, answer) = match body {
        ModelServicesRequest::List => (false, to_value(Ok(crate::model_services::list(&userdata)))),
        ModelServicesRequest::Detect => (
            false,
            to_value(Ok(crate::model_services::detect_local(&userdata).await)),
        ),
        ModelServicesRequest::Save { input } => (
            true,
            blocking(move || to_value(crate::model_services::save(&userdata, input))).await,
        ),
        ModelServicesRequest::Remove { id } => (
            true,
            blocking(move || to_value(crate::model_services::remove(&userdata, &id))).await,
        ),
        ModelServicesRequest::SetDefault { input } => (
            true,
            blocking(move || to_value(crate::model_services::set_default(&userdata, input))).await,
        ),
        ModelServicesRequest::Test { target } => (
            true,
            to_value(crate::model_services::test(&userdata, target).await),
        ),
        ModelServicesRequest::Discover { input } => (
            false,
            to_value(crate::model_services::discover(&userdata, input).await),
        ),
    };
    if changes {
        crate::model_services::publish(&state).await;
    }
    match answer {
        Ok(value) => Json(value).into_response(),
        Err(message) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "_tag": "ModelServiceError", "message": message })),
        )
            .into_response(),
    }
}

/// Domovoi only, for `domovoi-server providers list`: every provider
/// instance, whether it is on and imported, and its status.
async fn providers_list(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:read") {
        return r;
    }
    let settings = state.settings.read().await.clone();
    Json(crate::provider_switch::rows(
        &settings,
        Some(&state.providers.snapshot().await),
    ))
    .into_response()
}

/// What `POST /api/domovoi/providers/switch` is asked: the switches of one
/// provider instance to set (`crate::provider_switch`).
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSwitchRequest {
    pub instance_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_sessions: Option<bool>,
}

/// Domovoi only, for `domovoi-server providers enable|disable|import`: saves
/// the switch as `server.updateSettings` would, and answers with the
/// instance's row.
async fn provider_switch(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<ProviderSwitchRequest>,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:write") {
        return r;
    }
    if peer.is_some() {
        return forbidden("providers_are_switched_locally");
    }
    let id = body.instance_id.as_str();
    let statuses = state.providers.snapshot().await;
    let known = crate::provider_switch::known_ids(&*state.settings.read().await);
    if !known.contains(id) && !statuses.iter().any(|p| p.instance_id.as_str() == id) {
        return provider_refusal(crate::provider_switch::unknown(id, &known));
    }
    let saved = rpc::server_admin::change_settings(&state, &serde_json::Map::new(), |settings| {
        settings.with_provider_switch(id, body.enabled, body.import_sessions)
    })
    .await;
    match saved {
        Ok(settings) => {
            // Switched on: its CLI is looked at now, and the apps are sent what it says.
            if body.enabled == Some(true) {
                let (state, id) = (state.clone(), id.to_owned());
                tokio::spawn(async move {
                    let all = state.providers.refresh(Some(&id)).await;
                    let _ = state.provider_updates.send(all);
                });
            }
            // The statuses as they were: the instance's new one is being read.
            let rows = crate::provider_switch::rows(&settings, Some(&statuses));
            let row = rows.into_iter().find(|row| row.id == id).or_else(|| {
                crate::provider_switch::rows(&settings, None)
                    .into_iter()
                    .find(|row| row.id == id)
            });
            Json(row).into_response()
        }
        Err(failure) => provider_refusal(failure.to_string()),
    }
}

/// What `POST /api/domovoi/providers/remove-imported` is asked
/// (`agentSessions.removeImported`).
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveImportedRequest {
    pub instance_id: String,
    #[serde(default)]
    pub include_continued: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// Domovoi only, for `domovoi-server providers remove-imported`.
async fn provider_remove_imported(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<RemoveImportedRequest>,
) -> Response {
    if let Err(r) = require_permission(&state, &headers, &peer, "access:write") {
        return r;
    }
    if peer.is_some() {
        return forbidden("imported_sessions_are_removed_locally");
    }
    match rpc::agent_sessions::remove_imported_of(
        &state,
        &body.instance_id,
        body.include_continued,
        body.dry_run,
    )
    .await
    {
        Ok(result) => Json(result).into_response(),
        Err(failure) => provider_refusal(failure.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellQuery {
    resume_from: Option<u64>,
}

async fn shell_snapshot(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Query(q): Query<ShellQuery>,
) -> Response {
    if let Err(r) = require_session(&state, &headers, &peer) {
        return r;
    }
    // A read that fails or is past event-log retention is not "resumable":
    // the client gets a fresh snapshot.
    if q.resume_from.is_some_and(|seq| {
        state
            .store
            .latest_sequence()
            .is_ok_and(|latest| seq <= latest)
            && state.store.replays_from(seq).unwrap_or(false)
    }) {
        return Json(Resumable { resumable: true }).into_response();
    }
    match rpc::shell_snapshot(state.clone()).await {
        Ok(snap) => Json(snap).into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
struct PeerHandoffQuery {
    repository: String,
}

async fn handoff_peer(
    state: &SharedState,
    headers: &HeaderMap,
    peer: &Peer,
) -> Result<String, Response> {
    let Some(endpoint) = peer_id(peer) else {
        return Err(forbidden("handoff_requires_iroh"));
    };
    let session = require_permission(state, headers, peer, "orchestration:operate")?;
    for permission in ["orchestration:read", "source-control:write"] {
        if !session
            .permissions
            .iter()
            .any(|granted| granted == permission)
        {
            return Err(scope_required(permission));
        }
    }
    crate::machine_handoff::allowed(state)
        .await
        .map_err(|message| (StatusCode::FORBIDDEN, message).into_response())?;
    Ok(endpoint)
}

async fn peer_handoff_options(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Query(input): Query<PeerHandoffQuery>,
) -> Response {
    if let Err(response) = handoff_peer(&state, &headers, &peer).await {
        return response;
    }
    match crate::machine_handoff::project_options(&state, &input.repository).await {
        Ok(options) => Json(options).into_response(),
        Err(error) => internal(error),
    }
}

async fn peer_handoff_clone(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(input): Json<crate::machine_handoff::CloneProject>,
) -> Response {
    if let Err(response) = handoff_peer(&state, &headers, &peer).await {
        return response;
    }
    match crate::machine_handoff::clone_project(&state, input).await {
        Ok(project) => Json(project).into_response(),
        Err(error) => (StatusCode::UNPROCESSABLE_ENTITY, error).into_response(),
    }
}

async fn peer_handoff_status(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let endpoint = match handoff_peer(&state, &headers, &peer).await {
        Ok(endpoint) => endpoint,
        Err(response) => return response,
    };
    match crate::machine_handoff::receipt(&state, &endpoint, &id) {
        Ok(receipt) => Json(receipt).into_response(),
        Err(error) => internal(error),
    }
}

async fn peer_handoff_import(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: axum::body::Body,
) -> Response {
    let endpoint = match handoff_peer(&state, &headers, &peer).await {
        Ok(endpoint) => endpoint,
        Err(response) => return response,
    };
    let Ok(Ok(bytes)) = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        axum::body::to_bytes(body, crate::machine_handoff::MAX_PACKAGE),
    )
    .await
    else {
        return invalid_request("invalid_handoff_package");
    };
    match crate::machine_handoff::receive(&state, &endpoint, &id, &bytes).await {
        Ok(receipt) => Json(receipt).into_response(),
        Err(error) => internal(error),
    }
}

/// A linked machine that may delegate tasks here: over iroh, with a
/// full-access link, while Linked environments is on. Its endpoint scopes
/// the tasks it reads and stops.
async fn delegation_peer(
    state: &SharedState,
    headers: &HeaderMap,
    peer: &Peer,
) -> Result<String, Response> {
    let Some(endpoint) = peer_id(peer) else {
        return Err(forbidden("delegation_requires_iroh"));
    };
    require_permission(state, headers, peer, "orchestration:operate")?;
    crate::machine_handoff::allowed(state)
        .await
        .map_err(|message| (StatusCode::FORBIDDEN, message).into_response())?;
    Ok(endpoint)
}

fn delegation_refused(refusal: crate::peer_delegation::Refusal) -> Response {
    use crate::peer_delegation::Refusal;
    match refusal {
        Refusal::NotYours => (
            StatusCode::FORBIDDEN,
            crate::peer_delegation::NOT_YOURS.to_owned(),
        )
            .into_response(),
        Refusal::Missing => StatusCode::NOT_FOUND.into_response(),
        Refusal::Invalid(why) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
    }
}

async fn peer_delegation_launch(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Json(input): Json<crate::peer_delegation::Launch>,
) -> Response {
    let endpoint = match delegation_peer(&state, &headers, &peer).await {
        Ok(endpoint) => endpoint,
        Err(response) => return response,
    };
    match crate::peer_delegation::launch(&state, &endpoint, input).await {
        Ok(launched) => Json(launched).into_response(),
        Err(refusal) => delegation_refused(refusal),
    }
}

#[derive(Deserialize)]
struct PeerCapabilitiesQuery {
    search: Option<String>,
}

async fn peer_delegation_capabilities(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Query(input): Query<PeerCapabilitiesQuery>,
) -> Response {
    if let Err(response) = delegation_peer(&state, &headers, &peer).await {
        return response;
    }
    let providers = crate::mcp::provider_rows(&state, input.search).await;
    Json(json!({ "providers": providers })).into_response()
}

async fn peer_delegation_status(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let endpoint = match delegation_peer(&state, &headers, &peer).await {
        Ok(endpoint) => endpoint,
        Err(response) => return response,
    };
    match crate::peer_delegation::status(&state, &endpoint, &id) {
        Ok(status) => Json(status).into_response(),
        Err(refusal) => delegation_refused(refusal),
    }
}

#[derive(Deserialize, Default)]
struct PeerCancel {
    reason: Option<String>,
}

async fn peer_delegation_cancel(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    axum::extract::Path(id): axum::extract::Path<String>,
    input: Option<Json<PeerCancel>>,
) -> Response {
    let endpoint = match delegation_peer(&state, &headers, &peer).await {
        Ok(endpoint) => endpoint,
        Err(response) => return response,
    };
    let reason = input.and_then(|Json(input)| input.reason);
    match crate::peer_delegation::cancel(&state, &endpoint, &id, reason).await {
        Ok(stopped) => Json(stopped).into_response(),
        Err(refusal) => delegation_refused(refusal),
    }
}

/// How often sockets are pinged (`DOMOVOI_WS_HEARTBEAT_MS` shortens it in tests).
fn heartbeat_interval() -> std::time::Duration {
    let ms = std::env::var("DOMOVOI_WS_HEARTBEAT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(15_000);
    std::time::Duration::from_millis(ms.max(50))
}

async fn ws(
    State(state): State<SharedState>,
    headers: HeaderMap,
    peer: Peer,
    Query(q): Query<HashMap<String, String>>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let session = match q.get("wsTicket") {
        // A ticket was minted over authenticated HTTP.
        Some(ticket) => match state
            .auth
            .redeem_ws_ticket(ticket, peer_id(&peer).as_deref())
        {
            Ok(Some(s)) => s,
            Ok(None) => return unauthorized("invalid_credential"),
            Err(e) => return internal(e),
        },
        // Or the session's token is on the upgrade itself, which no web page can put there.
        None => match require_session(&state, &headers, &peer) {
            Ok(s) => s,
            Err(r) => return r,
        },
    };
    // A signed-in client of another protocol version gets a socket that only
    // says which side to update: an app from before the versions were
    // compared shows nothing else the server can send it.
    if let Some(advice) = update_advice(&q) {
        state.diagnostics.inc(&state.diagnostics.ws_update_advised);
        state.diagnostics.record("ws", "update_advised");
        let live = state.connections.open(&session.token_hash);
        return upgrade.on_upgrade(move |socket| async move {
            tokio::select! {
                () = tell_to_update(socket, advice) => {}
                () = live.cancel.cancelled() => {}
            }
            drop(live);
        });
    }
    let windowed_ack = q.get("ack").is_some_and(|v| v == "window");
    if windowed_ack {
        state
            .diagnostics
            .inc(&state.diagnostics.windowed_ack_sessions);
    }
    let options = ConnectionOptions {
        // A client that vanished (no Close frame) is closed within about 40 s,
        // so it stops counting as an open app (pushes go to it again).
        heartbeat: Some(heartbeat_interval()),
        // A client that reads packed frames says so.
        pack: q.contains_key("pack"),
        // Credit-based stream acks when requested by newer clients.
        max_unacked_chunks: if windowed_ack {
            domovoi_rpc::connection::WINDOWED_ACK_CHUNKS
        } else {
            1
        },
        ..Default::default()
    };
    let live = state.connections.open(&session.token_hash);
    // A revoke between the check above and `open` found no socket to close.
    match state.auth.session_for_hash(&session.token_hash) {
        Ok(Some(_)) => {}
        Ok(None) => return unauthorized("invalid_credential"),
        Err(e) => return internal(e),
    }
    let ctx = Arc::new(ConnCtx {
        state,
        session,
        connection_id: live.id,
    });
    upgrade.on_upgrade(move |socket| async move {
        ctx.state.diagnostics.inc(&ctx.state.diagnostics.ws_opened);
        ctx.state.diagnostics.record("ws", "opened");
        let diag = ctx.state.diagnostics.clone();
        // Revoking the session (or stopping the server) cancels `live`: the
        // client gets a Close frame. Handlers that do not stop within a few
        // seconds are cut off with the socket.
        let cancel = live.cancel.clone();
        tokio::select! {
            () = serve_websocket_until(socket, rpc_router(), ctx, options, live.cancel.clone().cancelled_owned()) => {}
            () = async move {
                cancel.cancelled().await;
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            } => {}
        }
        diag.inc(&diag.ws_closed);
        diag.record("ws", "closed");
        drop(live);
    })
}

/// How long a peer that opened an RPC stream has to say who it is.
const HELLO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Serves the RPC socket to iroh peers that open it as a stream of frames
/// (`domovoi_remote::RPC_ALPN`), for [`domovoi_remote::RemoteServer`].
pub fn remote_rpc(state: SharedState) -> domovoi_remote::RpcHandler {
    Arc::new(move |peer, reader, writer| Box::pin(rpc_stream(state.clone(), peer, reader, writer)))
}

/// One RPC socket on an iroh stream: what [`ws`] serves, without HTTP, the
/// WebSocket and the loopback port in between. The first frame is the
/// client's [`Hello`](domovoi_rpc::message::Hello) and the answer a
/// [`Greeting`](domovoi_rpc::message::Greeting); then frames are messages,
/// as text or packed (`domovoi_rpc::packed::pack_bytes`).
async fn rpc_stream(
    state: SharedState,
    RemotePeer(peer): RemotePeer,
    mut reader: domovoi_remote::frames::FrameReader,
    mut writer: domovoi_remote::frames::FrameWriter,
) {
    use domovoi_rpc::message::{Greeting, Hello};
    use futures::{SinkExt, StreamExt};
    let peer = peer.to_string();
    async fn greet(writer: &mut domovoi_remote::frames::FrameWriter, greeting: &Greeting) -> bool {
        writer
            .send(&serde_json::to_vec(greeting).expect("a greeting is plain data"))
            .await
            .is_ok()
    }
    let refused = |reason: &str| Greeting::Refused {
        reason: reason.to_owned(),
    };
    // A device that never paired has no ticket to show: it is not read from.
    let hello = match state.auth.known_peer(&peer) {
        Ok(true) => match tokio::time::timeout(HELLO_TIMEOUT, reader.next()).await {
            Ok(Ok(Some(frame))) => serde_json::from_slice::<Hello>(&frame).ok(),
            _ => return,
        },
        _ => None,
    };
    let Some(hello) = hello else {
        greet(&mut writer, &refused("missing_credential")).await;
        return writer.finish().await;
    };
    let session = match hello
        .bearer
        .as_deref()
        .filter(|b| !b.is_empty() && hello.ticket.is_empty())
    {
        // Direct device-bound bearer auth over iroh (skips HTTP ticket minting).
        Some(bearer) => {
            state.diagnostics.inc(&state.diagnostics.rpc_bearer_auth);
            state.auth.authenticate_bearer(bearer, Some(&peer))
        }
        None => {
            state.diagnostics.inc(&state.diagnostics.rpc_ticket_auth);
            state.auth.redeem_ws_ticket(&hello.ticket, Some(&peer))
        }
    };
    let session = match session {
        Ok(Some(session)) => session,
        _ => {
            greet(&mut writer, &refused("invalid_credential")).await;
            return writer.finish().await;
        }
    };
    if !greet(&mut writer, &Greeting::Welcome).await {
        return;
    }
    let live = state.connections.open(&session.token_hash);
    // A revoke between auth and `open` found no socket to close.
    if !matches!(
        state.auth.session_for_hash(&session.token_hash),
        Ok(Some(_))
    ) {
        return;
    }
    // A client of another protocol version is told which side to update, and
    // again for whatever it sends, as on a WebSocket ([`tell_to_update`]).
    if let Some(advice) = update_advice_for(Some(hello.protocol)) {
        let frame = domovoi_rpc::message::encode_server_message(
            &domovoi_rpc::message::FromServer::Defect {
                defect: advice.into(),
            },
        );
        let cancel = live.cancel.clone();
        loop {
            if writer.send(frame.as_bytes()).await.is_err() {
                break;
            }
            tokio::select! {
                () = cancel.cancelled() => break,
                next = reader.next() => match next {
                    Ok(Some(_)) => {}
                    _ => break,
                }
            }
        }
        return;
    }
    let ctx = Arc::new(ConnCtx {
        state,
        session,
        connection_id: live.id,
    });
    // The connection loop reads and writes text; this end of it is bytes.
    let incoming = futures::stream::unfold(reader, |mut reader| async move {
        match reader.next().await {
            Ok(Some(frame)) => Some((
                String::from_utf8(frame).map_err(|_| "a frame that is not text".to_owned()),
                reader,
            )),
            Ok(None) => None,
            Err(e) => Some((Err(e.to_string()), reader)),
        }
    })
    // An error ends the socket: nothing can be read after it.
    .scan(false, |ended, frame| {
        let go_on = !*ended;
        *ended = frame.is_err();
        futures::future::ready(go_on.then_some(frame))
    })
    .take_until(live.cancel.clone().cancelled_owned());
    // Route control frames (`Pong`, `Defect`) and small frames for requests
    // with no queued bulk frame ahead of large packed chunks, preserving strict
    // FIFO ordering per `requestId`.
    let (priority_tx, mut priority_rx) = futures::channel::mpsc::channel::<String>(64);
    let (bulk_tx, mut bulk_rx) = futures::channel::mpsc::channel::<(Option<String>, String)>(64);
    let bulk_pending: Arc<std::sync::Mutex<HashMap<String, usize>>> = Arc::default();
    let bulk_pending_sender = bulk_pending.clone();
    let frames = Box::pin(futures::sink::unfold(
        (priority_tx, bulk_tx, bulk_pending),
        move |(mut priority_tx, mut bulk_tx, bulk_pending), frame: String| async move {
            let req_id = frame_request_id(&frame);
            let must_bulk = frame.len() >= domovoi_rpc::packed::PACK_APART_FROM
                || req_id.as_deref().is_some_and(|id| {
                    crate::util::locked(&bulk_pending)
                        .get(id)
                        .copied()
                        .unwrap_or(0)
                        > 0
                });
            if must_bulk {
                if let Some(id) = req_id.as_ref() {
                    *crate::util::locked(&bulk_pending)
                        .entry(id.clone())
                        .or_insert(0) += 1;
                }
                if futures::SinkExt::send(&mut bulk_tx, (req_id.clone(), frame))
                    .await
                    .is_err()
                {
                    if let Some(id) = req_id.as_deref() {
                        decrement_bulk(&bulk_pending, id);
                    }
                    return Err(());
                }
            } else {
                futures::SinkExt::send(&mut priority_tx, frame)
                    .await
                    .map_err(|_| ())?;
            }
            Ok((priority_tx, bulk_tx, bulk_pending))
        },
    ));
    let pack = hello.pack;
    let sender = tokio::spawn(async move {
        let mut priority_open = true;
        let mut bulk_open = true;
        while priority_open || bulk_open {
            let (req_id, frame) = tokio::select! {
                biased;
                next = priority_rx.next(), if priority_open => match next {
                    Some(frame) => (None, frame),
                    None => {
                        priority_open = false;
                        continue;
                    }
                },
                next = bulk_rx.next(), if bulk_open => match next {
                    Some((req_id, frame)) => (req_id, frame),
                    None => {
                        bulk_open = false;
                        continue;
                    }
                },
            };
            let bytes = match pack {
                false => frame.into_bytes(),
                true if frame.len() < domovoi_rpc::packed::PACK_APART_FROM => {
                    domovoi_rpc::packed::pack_bytes(frame)
                }
                true => match tokio::task::spawn_blocking(move || {
                    domovoi_rpc::packed::pack_bytes(frame)
                })
                .await
                {
                    Ok(bytes) => bytes,
                    Err(_) => break,
                },
            };
            let sent = writer.send(&bytes).await;
            if let Some(id) = req_id.as_deref() {
                decrement_bulk(&bulk_pending_sender, id);
            }
            if sent.is_err() {
                return;
            }
        }
        writer.finish().await;
    });
    // QUIC keeps the path alive and ends the stream when the peer is gone:
    // no heartbeat of this socket's own. Packing is done above, as bytes.
    let windowed_ack = hello
        .capabilities
        .iter()
        .any(|cap| cap == domovoi_rpc::message::CAP_WINDOWED_ACK);
    if windowed_ack {
        ctx.state
            .diagnostics
            .inc(&ctx.state.diagnostics.windowed_ack_sessions);
    }
    ctx.state.diagnostics.inc(&ctx.state.diagnostics.rpc_opened);
    ctx.state.diagnostics.record("rpc", "opened");
    let options = ConnectionOptions {
        max_unacked_chunks: if windowed_ack {
            domovoi_rpc::connection::WINDOWED_ACK_CHUNKS
        } else {
            1
        },
        ..Default::default()
    };
    let cancel = live.cancel.clone();
    let diag = ctx.state.diagnostics.clone();
    tokio::select! {
        () = domovoi_rpc::serve_connection(rpc_router(), ctx, Box::pin(incoming), frames.sink_map_err(|_| ()), options) => {}
        () = async move {
            cancel.cancelled().await;
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        } => {}
    }
    diag.inc(&diag.rpc_closed);
    diag.record("rpc", "closed");
    drop(live);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), sender).await;
}

/// Extracts `requestId` from the prefix of a serialized `domovoi_rpc::Outgoing`
/// frame (`Chunk` or `Exit`), returning `None` for control frames (`Pong`, `Defect`).
fn frame_request_id(frame: &str) -> Option<String> {
    let end = frame.len().min(192);
    let mut prefix_end = end;
    while prefix_end > 0 && !frame.is_char_boundary(prefix_end) {
        prefix_end -= 1;
    }
    let prefix = &frame[..prefix_end];
    let rest = prefix.split_once("\"requestId\":\"")?.1;
    let id = rest.split_once('"')?.0;
    (!id.is_empty()).then(|| id.to_owned())
}

fn decrement_bulk(bulk_pending: &std::sync::Mutex<HashMap<String, usize>>, id: &str) {
    let mut map = crate::util::locked(bulk_pending);
    if let Some(count) = map.get_mut(id) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            map.remove(id);
        }
    }
}

/// The socket URL's parameter naming the client's [`PROTOCOL_VERSION`].
const PROTOCOL_QUERY_PARAM: &str = "protocol";

const CLIENT_TOO_OLD: &str =
    "This app is too old for the Domovoi server it connects to. Update Domovoi on this device.";
const SERVER_TOO_OLD: &str =
    "This Domovoi server is older than this app. Update domovoi-server on the machine it runs on.";

/// What to tell a client whose socket URL names another protocol version
/// than this server's, or none (an app from before the parameter existed).
fn update_advice(query: &HashMap<String, String>) -> Option<&'static str> {
    update_advice_for(
        query
            .get(PROTOCOL_QUERY_PARAM)
            .and_then(|version| version.parse::<u32>().ok()),
    )
}

/// What to tell a client of protocol `version` (`None`: it named none).
fn update_advice_for(version: Option<u32>) -> Option<&'static str> {
    match version {
        Some(version) if version == PROTOCOL_VERSION => None,
        Some(version) if version > PROTOCOL_VERSION => Some(SERVER_TOO_OLD),
        _ => Some(CLIENT_TOO_OLD),
    }
}

/// Serves a socket of another protocol version: `advice` is sent as a
/// protocol defect at once and again for every frame the client sends, and
/// nothing else is. Every version of the app shows a defect's text, and the
/// socket stays open so the app does not keep reconnecting to be told again.
async fn tell_to_update(mut socket: axum::extract::ws::WebSocket, advice: &'static str) {
    use axum::extract::ws::Message;
    let frame =
        domovoi_rpc::message::encode_server_message(&domovoi_rpc::message::FromServer::Defect {
            defect: advice.into(),
        });
    if socket
        .send(Message::Text(frame.clone().into()))
        .await
        .is_err()
    {
        return;
    }
    while let Some(Ok(message)) = socket.recv().await {
        match message {
            Message::Text(_) => {
                if socket
                    .send(Message::Text(frame.clone().into()))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Message::Close(_) => return,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(names: &[&str], allowed: &[&str]) -> HostRules {
        HostRules::new(
            names.iter().copied(),
            &allowed.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_server_answers_to_its_own_names_and_no_page_s() {
        let plain = rules(
            &[
                "127.0.0.1",
                "studio",
                "studio.local",
                "https://hooks.example.com/x",
            ],
            &[],
        );
        for ok in [
            "",
            "localhost",
            "localhost:13773",
            "LOCALHOST:13773",
            "localhost.",
            "app.localhost:1",
            "127.0.0.1:13773",
            "192.168.1.5",
            "[::1]:13773",
            "[fd00::5]",
            "box.tail1234.ts.net:13773",
            "nas.lan",
            "db.internal:80",
            "pi.home.arpa",
            "studio:13773",
            "Studio.local:13773",
            "hooks.example.com",
        ] {
            assert!(plain.allows(ok), "{ok}");
        }
        for bad in [
            "evil.example",
            "evil.example:13773",
            "127.0.0.1.evil.example",
            "localhost.evil.example",
            "other.local",
            "otherbox",
            "example.com",
            "ts.net",
            "xn--lcalhost-x7a:1",
            "studio.evil.example",
            "\u{fffd}",
        ] {
            assert!(!plain.allows(bad), "{bad}");
        }

        let listed = rules(
            &["0.0.0.0"],
            &["domovoi.example.com", ".corp.example", " Other.Example "],
        );
        for ok in [
            "domovoi.example.com",
            "domovoi.example.com:443",
            "a.corp.example",
            "a.b.corp.example:8443",
            "other.example",
        ] {
            assert!(listed.allows(ok), "{ok}");
        }
        for bad in [
            "example.com",
            "x.domovoi.example.com",
            "corp.example",
            "evilcorp.example",
            "notother.example",
        ] {
            assert!(!listed.allows(bad), "{bad}");
        }
        assert!(rules(&[], &["*"]).allows("anything.example"));
    }

    #[test]
    fn a_page_of_another_origin_may_not_post() {
        assert!(own_origin("http://localhost:13773", "localhost:13773"));
        assert!(own_origin("http://LOCALHOST:13773/", "localhost:13773"));
        assert!(
            own_origin("https://domovoi.lan", "domovoi.lan"),
            "behind TLS the scheme differs"
        );
        for bad in [
            "http://evil.example",
            "http://localhost:5733",
            "null",
            "",
            "https://app.example.com",
            "http://localhost:13773.evil.example",
            "file://localhost:13773",
        ] {
            assert!(!own_origin(bad, "localhost:13773"), "{bad}");
        }
    }

    #[test]
    fn host_values_lose_their_port_dot_and_case() {
        assert_eq!(host_name("Example.COM.:8080"), "example.com");
        assert_eq!(host_name("[::1]:13773"), "::1");
        assert_eq!(host_name("[::1]"), "::1");
        assert_eq!(host_name(" localhost "), "localhost");
        assert_eq!(host_name("name:notaport"), "name:notaport");
    }
}
