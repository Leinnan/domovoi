//! The loopback address an agent reaches an MCP server of the user's
//! through, when Domovoi has to stand between them: to repair its tool
//! schemas for Antigravity ([`super::schema_filter`]), or to send it the
//! token of the user's sign-in ([`crate::agent_tools::oauth`]).

#![expect(
    clippy::disallowed_types,
    reason = "MCP JSON-RPC messages passed through as they are"
)]

use super::schema_repair;
use crate::agent_tools::oauth;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const ROUTE: &str = "/mcp-filter";
/// A longer answer is passed on unread.
pub(super) const LONGEST_ANSWER: usize = 16 * 1024 * 1024;

/// A server at a URL: where, and the headers it is sent.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Upstream {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Its tool schemas are repaired on the way back.
    pub repair: bool,
    /// The sign-in whose token it is sent.
    pub sign_in: Option<oauth::Key>,
}

struct Route {
    thread: String,
    token: String,
    upstream: Upstream,
}

fn routes() -> &'static Mutex<HashMap<String, Route>> {
    static ROUTES: OnceLock<Mutex<HashMap<String, Route>>> = OnceLock::new();
    ROUTES.get_or_init(Default::default)
}

/// The loopback address and token through which `thread_id` reaches `upstream`.
pub(crate) fn route_for(thread_id: &str, upstream: Upstream) -> Option<(String, String)> {
    let base = super::ENDPOINT.get()?.strip_suffix("/mcp")?;
    let mut routes = crate::util::locked(routes());
    let known = routes
        .iter()
        .find(|(_, route)| route.thread == thread_id && route.upstream == upstream)
        .map(|(id, route)| (id.clone(), route.token.clone()));
    let (id, token) = known.unwrap_or_else(|| {
        let id = crate::util::new_uuid();
        let token = format!("domovoi_mcp_{}", crate::util::new_uuid().replace('-', ""));
        let route = Route {
            thread: thread_id.to_owned(),
            token: token.clone(),
            upstream,
        };
        routes.insert(id.clone(), route);
        (id, token)
    });
    Some((format!("{base}{ROUTE}/{id}"), token))
}

/// Goes to `upstream` and, on a redirect, no further than its own origin:
/// its headers may hold a key.
pub(crate) fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let same_origin = reqwest::redirect::Policy::custom(|attempt| {
            let stays = attempt
                .previous()
                .first()
                .is_some_and(|first| first.origin() == attempt.url().origin());
            if stays && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        reqwest::Client::builder()
            .redirect(same_origin)
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default()
    })
}

pub(super) fn headers_of(upstream: &Upstream) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in &upstream.headers {
        if let (Ok(name), Ok(mut value)) = (
            HeaderName::try_from(name.as_str()),
            HeaderValue::try_from(value.as_str()),
        ) {
            value.set_sensitive(true);
            headers.append(name, value);
        }
    }
    headers
}

/// One request of an agent to `/mcp-filter/<id>`, passed on to its server.
pub async fn forward(id: &str, method: Method, headers: &HeaderMap, body: Bytes) -> Response {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let upstream = crate::util::locked(routes())
        .get(id)
        .filter(|route| token == Some(route.token.as_str()))
        .map(|route| route.upstream.clone());
    let Some(upstream) = upstream else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let lists = upstream.repair
        && serde_json::from_slice::<Value>(&body)
            .is_ok_and(|message| message["method"] == "tools/list");
    // The agent's own headers of the protocol, then the server's configured ones.
    let mut sent = HeaderMap::new();
    for (name, value) in headers {
        if ["accept", "content-type", "last-event-id"].contains(&name.as_str())
            || name.as_str().starts_with("mcp-")
        {
            sent.append(name, value.clone());
        }
    }
    for (name, value) in &headers_of(&upstream) {
        sent.insert(name, value.clone());
    }
    let mut bearer = None;
    if let Some(key) = &upstream.sign_in {
        bearer = oauth::access_token(key, &upstream.url, None).await;
        let Some(bearer) = &bearer else {
            return signed_out();
        };
        authorize(&mut sent, bearer);
    }
    let send = |headers: HeaderMap| {
        client()
            .request(method.clone(), &upstream.url)
            .headers(headers)
            .body(body.clone())
            .send()
    };
    let mut answer = send(sent.clone()).await;
    // A token can end before it says: one more try with a new one.
    if let (Some(key), Some(used)) = (&upstream.sign_in, &bearer)
        && answer
            .as_ref()
            .is_ok_and(|answer| answer.status() == StatusCode::UNAUTHORIZED)
    {
        let Some(new) = oauth::access_token(key, &upstream.url, Some(used)).await else {
            return signed_out();
        };
        authorize(&mut sent, &new);
        answer = send(sent).await;
    }
    let answer = match answer {
        Ok(answer) => answer,
        // The error names the address, which may hold a key.
        Err(e) => {
            tracing::info!(
                "an MCP server behind Domovoi's address did not answer: {}",
                e.without_url()
            );
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    let mut response = Response::builder().status(answer.status());
    for (name, value) in answer.headers() {
        let challenge = name.as_str() == "www-authenticate" && upstream.sign_in.is_none();
        if ["content-type", "cache-control", "retry-after"].contains(&name.as_str())
            || name.as_str().starts_with("mcp-")
            || challenge
        {
            response = response.header(name, value);
        }
    }
    let events = is_event_stream(answer.headers());
    let parts: std::pin::Pin<
        Box<dyn futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send>,
    > = Box::pin(async_stream::try_stream! {
        let mut answer = answer;
        let mut held: Vec<u8> = vec![];
        let mut reading = lists;
        while let Some(chunk) = answer.chunk().await? {
            if !reading {
                yield chunk;
                continue;
            }
            held.extend_from_slice(&chunk);
            while events && let Some(end) = event_end(&held) {
                yield Bytes::from(repaired_event(held.drain(..end).collect()));
            }
            if held.len() > LONGEST_ANSWER {
                reading = false;
                yield Bytes::from(std::mem::take(&mut held));
            }
        }
        if !held.is_empty() {
            yield Bytes::from(if events { held } else { repaired_json(held) });
        }
    });
    response
        .body(Body::from_stream(parts))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

fn authorize(headers: &mut HeaderMap, token: &str) {
    if let Ok(mut value) = HeaderValue::try_from(format!("Bearer {token}")) {
        value.set_sensitive(true);
        headers.insert("authorization", value);
    }
}

/// The sign-in is gone: the agent is told the server refused it, with no
/// challenge of the server's to answer.
fn signed_out() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        "Sign in to this server again in Domovoi.",
    )
        .into_response()
}

pub(super) fn is_event_stream(headers: &HeaderMap) -> bool {
    headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"))
}

/// Where the first event in `body` ends, with the blank line after it.
pub(super) fn event_end(body: &[u8]) -> Option<usize> {
    let ends = |blank: &[u8]| {
        body.windows(blank.len())
            .position(|w| w == blank)
            .map(|at| at + blank.len())
    };
    match (ends(b"\n\n"), ends(b"\r\n\r\n")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

pub(super) fn event_data(event: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(event).ok()?;
    let data: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| data.strip_prefix(' ').unwrap_or(data))
        .collect();
    serde_json::from_str(&data.join("\n")).ok()
}

/// `event` with its tools repaired; as it came when they need none.
pub(super) fn repaired_event(event: Vec<u8>) -> Vec<u8> {
    let Some(mut message) = event_data(&event) else {
        return event;
    };
    if !schema_repair::answer(&mut message) {
        return event;
    }
    let text = String::from_utf8_lossy(&event);
    let mut out: String = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with("data:"))
        .map(|line| format!("{line}\n"))
        .collect();
    out.push_str(&format!("data: {message}\n\n"));
    out.into_bytes()
}

/// `body` with its tools repaired; as it came when they need none.
fn repaired_json(body: Vec<u8>) -> Vec<u8> {
    if let Ok(mut message) = serde_json::from_slice::<Value>(&body)
        && schema_repair::answer(&mut message)
    {
        return message.to_string().into_bytes();
    }
    body
}
