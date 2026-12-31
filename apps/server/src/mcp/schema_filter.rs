//! The user's MCP servers on their way to Antigravity, with the tool schemas
//! it would refuse repaired ([`super::schema_repair`]). Only answers to
//! `tools/list` are changed; every other byte goes through as it came.
//!
//! A server started as a command runs under `domovoi-server
//! mcp-schema-filter -- <command> <args>`, with the environment it was given.
//! A server at a URL is asked for its tools when a session opens: only when
//! one needs a repair does the agent get a loopback address of Domovoi's
//! instead (`/mcp-filter/<id>`), so that a server that is fine, wants a
//! sign-in or does not answer is reached directly, as before.
//!
//! `DOMOVOI_MCP_SCHEMA_FILTER=off` hands every server over as it is.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "MCP JSON-RPC messages passed through as they are"
)]

use super::forward::{
    LONGEST_ANSWER, Upstream, client, event_data, event_end, headers_of, is_event_stream, route_for,
};
use super::schema_repair;
use axum::http::{HeaderMap, HeaderValue};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// How long a server may take to list its tools before it is left as it is.
const LOOK: Duration = Duration::from_secs(4);
/// How long what a look found holds; a server that did not answer is asked again sooner.
const KNOWN: Duration = Duration::from_secs(600);
const UNKNOWN: Duration = Duration::from_secs(60);
/// How long a server may take to end once its client is gone.
const EXIT: Duration = Duration::from_secs(3);

/// The ACP `mcpServers` of `thread_id` as Antigravity gets them. What could
/// not be put behind the filter goes through as it is, and `problems` says so.
pub async fn wrap(thread_id: &str, servers: &mut Value, problems: &mut Vec<String>) {
    if std::env::var("DOMOVOI_MCP_SCHEMA_FILTER").is_ok_and(|v| v == "off") {
        return;
    }
    let Some(servers) = servers.as_array_mut() else {
        return;
    };
    let exe = std::env::current_exe();
    let one = |server: &mut Value| {
        let name = server["name"].as_str().unwrap_or_default().to_owned();
        if name == super::SERVER_NAME {
            return None;
        }
        if server["command"].is_string() {
            match &exe {
                Ok(exe) => behind_filter(server, &exe.to_string_lossy()),
                Err(_) => problems.push(format!(
                    "The tools of the MCP server {name} are not checked for Antigravity: it may refuse some."
                )),
            }
            return None;
        }
        upstream_of(server)
    };
    let upstreams: Vec<_> = servers.iter_mut().map(one).collect();
    let looks = upstreams.iter().map(|upstream| async {
        match upstream {
            Some(upstream) => needs_repair(upstream).await,
            None => false,
        }
    });
    let needed = futures::future::join_all(looks).await;
    for ((server, upstream), needed) in servers.iter_mut().zip(upstreams).zip(needed) {
        if needed
            && let Some(upstream) = upstream
            && let Some((url, token)) = route_for(thread_id, upstream)
        {
            server["url"] = json!(url);
            server["headers"] =
                json!([{ "name": "Authorization", "value": format!("Bearer {token}") }]);
        }
    }
}

/// A command's entry, started through the filter. Its variables stay where
/// they are: in the environment, which the command inherits from the filter.
fn behind_filter(server: &mut Value, exe: &str) {
    let mut args = vec![
        json!("mcp-schema-filter"),
        json!("--"),
        server["command"].take(),
    ];
    if let Some(own) = server["args"].as_array() {
        args.extend(own.iter().cloned());
    }
    server["command"] = json!(exe);
    server["args"] = Value::Array(args);
}

fn upstream_of(server: &Value) -> Option<Upstream> {
    let headers = server["headers"].as_array().into_iter().flatten();
    Some(Upstream {
        repair: true,
        sign_in: None,
        url: server["url"].as_str()?.to_owned(),
        headers: headers
            .filter_map(|h| {
                Some((
                    h["name"].as_str()?.to_owned(),
                    h["value"].as_str()?.to_owned(),
                ))
            })
            .collect(),
    })
}

/// Whether a tool of `upstream` needs a repair. `false` when it cannot be told.
async fn needs_repair(upstream: &Upstream) -> bool {
    type Found = HashMap<Upstream, (Instant, Option<bool>)>;
    static FOUND: OnceLock<Mutex<Found>> = OnceLock::new();
    let found = FOUND.get_or_init(Default::default);
    let known = crate::util::locked(found)
        .get(upstream)
        .filter(|(at, needed)| at.elapsed() < if needed.is_some() { KNOWN } else { UNKNOWN })
        .map(|(_, needed)| *needed);
    if let Some(needed) = known {
        return needed.unwrap_or(false);
    }
    let needed = tokio::time::timeout(LOOK, look(upstream))
        .await
        .ok()
        .flatten();
    crate::util::locked(found).insert(upstream.clone(), (Instant::now(), needed));
    needed.unwrap_or(false)
}

/// Lists the tools of `upstream` once, in a session of its own.
async fn look(upstream: &Upstream) -> Option<bool> {
    let mut headers = headers_of(upstream);
    headers.insert(
        "accept",
        HeaderValue::from_static("application/json, text/event-stream"),
    );
    let send = |headers: HeaderMap, message: Value| {
        client()
            .post(&upstream.url)
            .headers(headers)
            .json(&message)
            .send()
    };
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "domovoi", "version": env!("CARGO_PKG_VERSION") } } });
    let answer = send(headers.clone(), hello).await.ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let session = answer.headers().get("mcp-session-id").cloned();
    let version = reply_to(answer, 1).await?["result"]["protocolVersion"]
        .as_str()
        .and_then(|version| HeaderValue::from_str(version).ok());
    if let Some(session) = &session {
        headers.insert("mcp-session-id", session.clone());
    }
    if let Some(version) = version {
        headers.insert("mcp-protocol-version", version);
    }
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    send(headers.clone(), ready).await.ok()?;
    let mut cursor = Value::Null;
    let mut needed = Some(false);
    for id in 2..22 {
        let params = if cursor.is_null() {
            json!({})
        } else {
            json!({ "cursor": cursor })
        };
        let list = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
        let Ok(answer) = send(headers.clone(), list).await else {
            needed = None;
            break;
        };
        let Some(mut page) = reply_to(answer, id).await else {
            needed = None;
            break;
        };
        if schema_repair::answer(&mut page) {
            needed = Some(true);
            break;
        }
        cursor = page["result"]["nextCursor"].take();
        if cursor.is_null() {
            break;
        }
    }
    if session.is_some() {
        let _ = client().delete(&upstream.url).headers(headers).send().await;
    }
    needed
}

/// The message answering request `id`, from a JSON or an event-stream body.
async fn reply_to(mut answer: reqwest::Response, id: i64) -> Option<Value> {
    let events = is_event_stream(answer.headers());
    let mut body = vec![];
    while let Some(chunk) = answer.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > LONGEST_ANSWER {
            return None;
        }
        // A stream may stay open once it has answered.
        while events && let Some(end) = event_end(&body) {
            let event: Vec<u8> = body.drain(..end).collect();
            if let Some(message) = event_data(&event)
                && message["id"] == id
            {
                return Some(message);
            }
        }
    }
    serde_json::from_slice(&body).ok()
}

/// `domovoi-server mcp-schema-filter -- <command> <args>`: runs the server
/// and stands between it and this process's stdin and stdout.
pub async fn run(command: &[std::ffi::OsString]) -> Result<std::process::ExitCode, String> {
    let (program, args) = command.split_first().ok_or("No MCP server to start.")?;
    let mut child = crate::process::command(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("The MCP server did not start: {e}"))?;
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("The MCP server has no pipes.".into());
    };
    let listed = Mutex::default();
    let ended = {
        let requests = requests(tokio::io::stdin(), to, &listed);
        let answers = answers(from, tokio::io::stdout(), &listed);
        tokio::pin!(requests, answers);
        tokio::select! {
            // The client is gone: the server's input is closed, and it ends by itself or is ended.
            _ = &mut requests => {
                let _ = tokio::time::timeout(EXIT, &mut answers).await;
                true
            }
            _ = &mut answers => false,
            () = told_to_stop() => true,
        }
    };
    let status = match tokio::time::timeout(EXIT, child.wait()).await {
        Ok(status) => status.map_err(|e| e.to_string())?,
        Err(_) => {
            let _ = child.kill().await;
            return Ok(std::process::ExitCode::SUCCESS);
        }
    };
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    Ok(if ended {
        std::process::ExitCode::SUCCESS
    } else {
        code.map_or(std::process::ExitCode::FAILURE, Into::into)
    })
}

/// Ends when the process is asked to: the server must not outlive it.
async fn told_to_stop() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// The client's lines, noting which requests ask for the tools.
async fn requests(
    from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    listed: &Mutex<Vec<Value>>,
) {
    let mut from = BufReader::new(from);
    let mut line = vec![];
    while from.read_until(b'\n', &mut line).await.is_ok_and(|n| n > 0) {
        if holds(&line, b"tools/list")
            && let Ok(message) = serde_json::from_slice::<Value>(&line)
            && message["method"] == "tools/list"
            && !message["id"].is_null()
        {
            crate::util::locked(listed).push(message["id"].clone());
        }
        if to.write_all(&line).await.is_err() || to.flush().await.is_err() {
            return;
        }
        line.clear();
    }
}

/// The server's lines, the tools it lists repaired.
async fn answers(
    from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    listed: &Mutex<Vec<Value>>,
) {
    let mut from = BufReader::new(from);
    let mut line = vec![];
    while from.read_until(b'\n', &mut line).await.is_ok_and(|n| n > 0) {
        let waited_for = !crate::util::locked(listed).is_empty();
        if waited_for
            && line.len() <= LONGEST_ANSWER
            && let Ok(mut message) = serde_json::from_slice::<Value>(&line)
            && message["method"].is_null()
        {
            let asked = {
                let mut listed = crate::util::locked(listed);
                let at = listed.iter().position(|id| *id == message["id"]);
                at.map(|at| listed.remove(at)).is_some()
            };
            if asked && schema_repair::answer(&mut message) {
                line = message.to_string().into_bytes();
                line.push(b'\n');
            }
        }
        if to.write_all(&line).await.is_err() || to.flush().await.is_err() {
            return;
        }
        line.clear();
    }
}

fn holds(line: &[u8], what: &[u8]) -> bool {
    line.windows(what.len()).any(|w| w == what)
}

#[cfg(test)]
mod tests {
    use super::super::forward::forward;
    use super::super::forward::repaired_event;
    use super::*;
    use axum::body::Bytes;
    use axum::http::{Method, StatusCode};
    use axum::response::IntoResponse;

    const BAD: &str = r#"{"tools":[{"name":"t","inputSchema":{"type":"object","properties":{"a":{"type":"array"}}}}]}"#;

    #[tokio::test]
    async fn only_answers_that_list_tools_are_changed() {
        let listed = Mutex::default();
        let asked = b"{\"id\": 1, \"method\": \"tools/list\"}\n{\"id\":2,\"method\":\"tools/call\"}\nnot json\n";
        let mut passed = vec![];
        requests(&asked[..], &mut passed, &listed).await;
        assert_eq!(passed, asked, "requests go through as they came");
        assert_eq!(*crate::util::locked(&listed), [json!(1)]);

        let other = format!("{{\"id\":2, \"result\":{BAD}}}\n");
        let said = format!("{other}{{\"id\":1,\"result\":{BAD}}}\n{other}last, without an end");
        let mut out = vec![];
        answers(said.as_bytes(), &mut out, &listed).await;
        let out = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = out.split_inclusive('\n').collect();
        assert_eq!(
            (lines[0], lines[2], lines[3]),
            (&*other, &*other, "last, without an end")
        );
        let repaired: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(
            repaired["result"]["tools"][0]["inputSchema"]["properties"]["a"]["items"],
            json!({ "type": "string" })
        );
    }

    #[test]
    fn events_keep_their_id_and_the_rest_stays() {
        let event = format!("id: 7\nevent: message\ndata: {{\"id\":1,\"result\":{BAD}}}\n\n");
        let out = String::from_utf8(repaired_event(event.clone().into_bytes())).unwrap();
        assert!(
            out.starts_with("id: 7\nevent: message\ndata: {") && out.ends_with("}\n\n"),
            "{out}"
        );
        assert!(out.contains(r#""items":{"type":"string"}"#), "{out}");
        for same in [": ping\n\n", "data: {\"id\":1,\"result\":{}}\n\n"] {
            assert_eq!(repaired_event(same.into()), same.as_bytes());
        }
        assert_eq!(event_end(b"data: a\r\n\r\ndata"), Some(11));
        assert_eq!(event_end(b"data: a\n"), None);
    }

    #[test]
    fn a_command_goes_behind_the_filter_with_its_variables_outside_the_arguments() {
        let env = json!([{ "name": "KEY", "value": "secret" }]);
        let mut server =
            json!({ "name": "s", "command": "npx", "args": ["-y", "pkg"], "env": env });
        behind_filter(&mut server, "/bin/domovoi-server");
        assert_eq!(
            server,
            json!({ "name": "s", "command": "/bin/domovoi-server", "args": ["mcp-schema-filter", "--", "npx", "-y", "pkg"], "env": env })
        );
    }

    /// A server at a URL is put behind a route only when a tool needs it, and
    /// the route takes its own token alone.
    #[tokio::test]
    async fn a_server_at_a_url_is_filtered_only_when_a_tool_needs_it() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let _ = super::super::ENDPOINT.set("http://127.0.0.1:1/mcp".into());
        async fn serve(tools: &'static str, events: bool) -> String {
            let answer = move |headers: HeaderMap, body: Bytes| async move {
                if headers.get("x-key").is_none_or(|key| key != "k") {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let message: Value = serde_json::from_slice(&body).unwrap();
                let id = &message["id"];
                match message["method"].as_str() {
                    Some("initialize") => ([("mcp-session-id", "s1")], json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": "2025-06-18" } }).to_string()).into_response(),
                    Some("tools/list") if events => ([("content-type", "text/event-stream")], format!("data: {{\"id\":{id},\"result\":{tools}}}\n\n")).into_response(),
                    Some("tools/list") => ([("content-type", "application/json")], format!("{{\"id\":{id},\"result\":{tools}}}")).into_response(),
                    _ => StatusCode::ACCEPTED.into_response(),
                }
            };
            let app =
                axum::Router::new().route("/", axum::routing::post(answer).delete(|| async {}));
            let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", socket.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(socket, app).await });
            url
        }
        let fine = serve(r#"{"tools":[]}"#, false).await;
        let (plain, stream) = (serve(BAD, false).await, serve(BAD, true).await);
        let entry = |name: &str, url: &str, key: &str| json!({ "type": "http", "name": name, "url": url, "headers": [{ "name": "X-Key", "value": key }] });
        let mut servers = json!([
            entry("fine", &fine, "k"),
            entry("plain", &plain, "k"),
            entry("stream", &stream, "k"),
            entry("locked", &plain, "wrong"),
            entry("gone", "http://127.0.0.1:1/", "k"),
        ]);
        let before = servers.clone();
        wrap("t1", &mut servers, &mut vec![]).await;
        for same in [0, 3, 4] {
            assert_eq!(servers[same], before[same]);
        }
        for filtered in [1, 2] {
            let server = &servers[filtered];
            let id = server["url"].as_str().unwrap().rsplit('/').next().unwrap();
            assert!(!server.to_string().contains("X-Key"), "{server}");
            let list = Bytes::from_static(br#"{"id":5,"method":"tools/list"}"#);
            let mut headers = HeaderMap::new();
            let refused = forward(id, Method::POST, &headers, list.clone()).await;
            assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
            headers.insert(
                "authorization",
                server["headers"][0]["value"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .unwrap(),
            );
            let answer = forward(id, Method::POST, &headers, list).await;
            assert_eq!(answer.status(), StatusCode::OK);
            let body = axum::body::to_bytes(answer.into_body(), 1 << 20)
                .await
                .unwrap();
            assert!(String::from_utf8_lossy(&body).contains(r#""items":{"type":"string"}"#));
        }
        // The same thread and server keep their route.
        let mut again = before;
        wrap("t1", &mut again, &mut vec![]).await;
        assert_eq!(again[1], servers[1]);
    }
}
