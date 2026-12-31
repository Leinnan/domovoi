//! Operations: `/health` and `/ready`, compressed HTTP responses, what the RPC
//! socket tells a client of another protocol version, and `domovoi-server doctor`.

#![cfg_attr(
    windows,
    allow(
        dead_code,
        reason = "the tests using these helpers script fake CLIs as shell scripts, so they run on Unix only"
    )
)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// The socket URL names the version of the protocol the test speaks.
const PROTOCOL: u32 = domovoi_model::PROTOCOL_VERSION;

/// iroh (through domovoi-remote) turns on reqwest's rustls backend without a crypto
/// provider, so every client needs one installed first.
fn http_client() -> reqwest::Client {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::new()
}

struct Server {
    child: Child,
    port: u16,
    home: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn temp_home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("domovoi-ops-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    home
}

fn start(tag: &str) -> Server {
    let home = temp_home(tag);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_domovoi-server"))
        .env("DOMOVOI_NO_SESSION_IMPORT", "1")
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .args([
            "--home-dir",
            home.to_str().unwrap(),
            "--port",
            &port.to_string(),
        ])
        // An empty agent home: the developer's provider logs are not indexed as the server starts.
        .env("DOMOVOI_AGENT_SESSIONS_HOME", home.join("agent-home"))
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    for line in BufReader::new(out).lines() {
        if line.unwrap().contains("#token=") {
            break;
        }
    }
    Server { child, port, home }
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .unwrap();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn health_ready_compression_and_protocol_check() {
    let server = start("http");
    let base = format!("http://127.0.0.1:{}", server.port);
    let client = http_client();

    // `/health` and `/ready` need no credential.
    let health = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(health.status(), 200);
    assert_eq!(
        health.json::<Value>().await.unwrap(),
        serde_json::json!({ "status": "ok" })
    );
    let mut ready = None;
    for _ in 0..50 {
        let res = client.get(format!("{base}/ready")).send().await.unwrap();
        let status = res.status();
        let body: Value = res.json().await.unwrap();
        if status == 200 {
            ready = Some(body);
            break;
        }
        assert_eq!(status, 503, "{body}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(ready, Some(serde_json::json!({ "status": "ready" })));

    // A large script: gzip or brotli when asked, the plain bytes otherwise.
    let runtime = format!("{base}/api/assets/artifact-runtime/v1/runtime.js");
    let plain = client.get(&runtime).send().await.unwrap();
    assert_eq!(plain.status(), 200);
    assert!(plain.headers().get("content-encoding").is_none());
    let plain = plain.bytes().await.unwrap();
    assert!(
        plain.len() > 10_000,
        "the runtime is large enough to compress"
    );
    let gzipped = client
        .get(&runtime)
        .header("accept-encoding", "gzip")
        .send()
        .await
        .unwrap();
    assert_eq!(
        gzipped
            .headers()
            .get("content-encoding")
            .map(|v| v.to_str().unwrap().to_owned())
            .as_deref(),
        Some("gzip")
    );
    assert_eq!(
        gzipped.headers().get("vary").and_then(|v| v.to_str().ok()),
        Some("accept-encoding")
    );
    let gzipped = gzipped.bytes().await.unwrap();
    assert!(
        gzipped.len() < plain.len() / 2,
        "{} -> {}",
        plain.len(),
        gzipped.len()
    );
    assert_eq!(gunzip(&gzipped), plain);
    let brotli = client
        .get(&runtime)
        .header("accept-encoding", "br")
        .send()
        .await
        .unwrap();
    assert_eq!(
        brotli
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok()),
        Some("br")
    );

    // JSON too.
    let environment = client
        .get(format!("{base}/.well-known/domovoi/environment"))
        .header("accept-encoding", "gzip")
        .send()
        .await
        .unwrap();
    assert_eq!(
        environment
            .headers()
            .get("content-encoding")
            .and_then(|v| v.to_str().ok()),
        Some("gzip")
    );
    let environment: Value =
        serde_json::from_slice(&gunzip(&environment.bytes().await.unwrap())).unwrap();
    assert_eq!(environment["orchestrationProtocolVersion"], PROTOCOL);
    // An app from before the server was named after Domovoi asks where it always did, and is answered the same.
    let as_before: Value = client
        .get(format!("{base}/.well-known/t3/environment"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(as_before, environment);

    // The socket asks for a credential first, whatever protocol the URL names.
    for query in [
        String::new(),
        "?orchestrationProtocol=2".to_owned(),
        format!("?protocol={PROTOCOL}"),
    ] {
        let req = format!("ws://127.0.0.1:{}/ws{query}", server.port)
            .into_client_request()
            .unwrap();
        let Err(tokio_tungstenite::tungstenite::Error::Http(res)) =
            tokio_tungstenite::connect_async(req).await
        else {
            panic!("the socket opened without a credential for {query:?}");
        };
        assert_eq!(res.status(), 401, "{query:?}");
    }
}

/// A signed-in client of another protocol version is told which side to
/// update, as a defect (the one thing every version of the app shows), at
/// once and again for whatever it sends; nothing it asks for is answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_of_another_protocol_version_is_told_to_update() {
    use futures::StreamExt;
    let (server, mut current) = start_signed_in("protocol", &[]).await;
    send(
        &mut current,
        "1",
        "subscribeServerLifecycle",
        serde_json::json!({}),
    )
    .await;
    let first = next_frame(&mut current).await;
    assert_eq!(
        (first["_tag"].as_str(), first["requestId"].as_str()),
        (Some("Chunk"), Some("1")),
        "this version is served: {first}"
    );

    let token = bearer_token(&server).await;
    // An app from before the versions were compared, an older one that names
    // its version, and one newer than the server.
    for (query, advice) in [
        (
            "orchestrationProtocol=2".to_owned(),
            "Update Domovoi on this device.",
        ),
        (
            format!("protocol={}", PROTOCOL - 1),
            "Update Domovoi on this device.",
        ),
        (
            format!("protocol={}", PROTOCOL + 1),
            "Update domovoi-server on the machine it runs on.",
        ),
    ] {
        let mut req = format!("ws://127.0.0.1:{}/ws?{query}", server.port)
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let mut ws = tokio_tungstenite::connect_async(req)
            .await
            .unwrap_or_else(|e| panic!("the socket did not open for {query}: {e}"))
            .0;
        let told = next_frame(&mut ws).await;
        assert_eq!(told["_tag"], "Defect", "{query}: {told}");
        assert!(
            told["defect"].as_str().unwrap().ends_with(advice),
            "{query}: {told}"
        );
        send(
            &mut ws,
            "1",
            "subscribeServerLifecycle",
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            next_frame(&mut ws).await,
            told,
            "{query}: every frame is answered with the same advice"
        );
        let nothing_more = tokio::time::timeout(Duration::from_millis(300), ws.next()).await;
        assert!(
            nothing_more.is_err(),
            "{query}: the request itself is not served"
        );
    }
}

/// A client that asks for packed frames (`pack` on the socket URL) is sent
/// its large frames deflated, and its small ones as they are; one that does
/// not ask is sent every frame as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_asks_is_sent_large_frames_packed() {
    use futures::StreamExt;
    let (server, mut plain) = start_signed_in("packed", &[]).await;
    let token = bearer_token(&server).await;
    let mut req = format!(
        "ws://127.0.0.1:{}/ws?protocol={PROTOCOL}&pack=1",
        server.port
    )
    .into_client_request()
    .unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let mut packing = tokio_tungstenite::connect_async(req).await.unwrap().0;

    // The configuration is tens of kilobytes.
    for ws in [&mut plain, &mut packing] {
        send(ws, "1", "subscribeServerConfig", serde_json::json!({})).await;
    }
    let text =
        |message: tokio_tungstenite::tungstenite::Message| message.into_text().unwrap().to_string();
    let sent_plain = text(plain.next().await.unwrap().unwrap());
    let sent_packed = text(packing.next().await.unwrap().unwrap());
    assert!(
        sent_plain.starts_with('{'),
        "not asked for: {}",
        &sent_plain[..40]
    );
    assert!(
        sent_packed.starts_with(domovoi_rpc::packed::PACKED),
        "{}",
        &sent_packed[..40]
    );
    assert!(
        sent_packed.len() * 2 < sent_plain.len(),
        "{} -> {}",
        sent_plain.len(),
        sent_packed.len()
    );
    let unpacked: Value =
        serde_json::from_str(&domovoi_rpc::packed::unpack(&sent_packed).unwrap()).unwrap();
    let plain: Value = serde_json::from_str(&sent_plain).unwrap();
    assert_eq!(
        (unpacked["_tag"].as_str(), unpacked["requestId"].as_str()),
        (Some("Chunk"), Some("1"))
    );
    assert_eq!(unpacked["values"][0]["type"], plain["values"][0]["type"]);

    // A small frame is sent as it is: here the refusal of a method there is none of.
    send(&mut packing, "2", "no.such.method", serde_json::json!({})).await;
    loop {
        let sent = text(
            tokio::time::timeout(Duration::from_secs(10), packing.next())
                .await
                .expect("a frame")
                .unwrap()
                .unwrap(),
        );
        let frame = domovoi_rpc::packed::unpack(&sent).unwrap();
        assert_eq!(
            sent.starts_with(domovoi_rpc::packed::PACKED),
            frame.len() >= domovoi_rpc::packed::PACK_FROM,
            "{} bytes",
            frame.len()
        );
        if serde_json::from_str::<Value>(&frame).unwrap()["requestId"] == "2" {
            assert!(
                frame.len() < domovoi_rpc::packed::PACK_FROM,
                "{} bytes",
                frame.len()
            );
            break;
        }
    }
}

/// The next text frame, parsed.
async fn next_frame(ws: &mut Ws) -> Value {
    use futures::StreamExt;
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("a frame")
            .expect("the socket is open")
            .unwrap();
        if let tokio_tungstenite::tungstenite::Message::Text(text) = message {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

/// A bearer token for a new device, from a pairing code minted beside the running server.
/// The code is offered as an app from before does: under the name it had (`urn:t3:…`).
async fn bearer_token(server: &Server) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_domovoi-server"))
        .env("DOMOVOI_NO_SESSION_IMPORT", "1")
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .args([
            "--home-dir",
            server.home.to_str().unwrap(),
            "--port",
            &server.port.to_string(),
            "pair",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let code = text
        .lines()
        .find_map(|l| l.split("#token=").nth(1))
        .expect("a pairing code")
        .trim()
        .to_owned();
    let body = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange&subject_token={code}&subject_token_type=urn%3At3%3Aparams%3Aoauth%3Atoken-type%3Aenvironment-bootstrap&requested_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Aaccess_token&client_device_type=mobile"
    );
    let res: Value = http_client()
        .post(format!("http://127.0.0.1:{}/oauth/token", server.port))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    res["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// Runs `domovoi-server doctor --json` with `home` and `path` as PATH.
fn doctor(home: &Path, port: u16, path: &Path) -> (i32, Value) {
    doctor_with(home, port, path, &[])
}

/// [`doctor`], with more variables in its environment.
fn doctor_with(home: &Path, port: u16, path: &Path, env: &[(&str, &str)]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_domovoi-server"))
        .env("DOMOVOI_NO_SESSION_IMPORT", "1")
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .env("PATH", path)
        // The CLIs the test names, not the developer's (found in the usual folders too).
        .env("DOMOVOI_CLAUDE_BINARY", path.join("claude"))
        // Claude's runtime too: the adapter.
        .env("DOMOVOI_CLAUDE_ACP_BINARY", path.join("claude-agent-acp"))
        .env("DOMOVOI_CODEX_BINARY", path.join("codex"))
        .env(
            "DOMOVOI_OPENCODE_BINARY",
            path.join("missing").join("opencode"),
        )
        .env("DOMOVOI_PI_BINARY", path.join("missing").join("pi"))
        .env(
            "DOMOVOI_ANTIGRAVITY_BINARY",
            path.join("missing").join("agy"),
        )
        .env("DOMOVOI_AUTOSTART_DIR", path.join("autostart"))
        .env("DOMOVOI_SYSTEMD_USER_DIR", path.join("systemd"))
        .env("DOMOVOI_AGENT_SESSIONS_HOME", home.join("agent-home"))
        .envs(env.iter().copied())
        .args([
            "--home-dir",
            home.to_str().unwrap(),
            "--port",
            &port.to_string(),
            "doctor",
            "--json",
        ])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap_or(-1), report)
}

fn check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} check in {report}"))
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let file = dir.join(name);
    std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn doctor_reports_a_temp_home() {
    let home = temp_home("doctor");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // As the server makes a home: readable by nobody else (one that is gets a warning).
    std::fs::set_permissions(&home, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    // Stand-ins for the tools doctor asks; nothing else is on PATH.
    script(
        &bin,
        "git",
        r#"while [ "$1" = "-c" ]; do shift 2; done; case "$1" in --version) echo "git version 2.50.0";; lfs) echo "git-lfs/3.7.0 (GitHub; darwin arm64; go 1.24)";; esac"#,
    );
    script(
        &bin,
        "gh",
        r#"case "$1" in --version) echo "gh version 2.80.0 (2025-09-01)";; auth) echo "not logged in" >&2; exit 1;; esac"#,
    );
    script(&bin, "claude", r#"echo "2.1.0 (Claude Code)""#);
    script(&bin, "claude-agent-acp", r#"echo "0.113.0""#);
    script(&bin, "codex", "exec /bin/sleep 30");
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    let started = std::time::Instant::now();
    let (code, report) = doctor(&home, free, &bin);
    assert!(
        started.elapsed() < Duration::from_secs(25),
        "a hung probe is cut off"
    );
    assert_eq!(code, 0, "warnings alone pass: {report}");
    assert_eq!(check(&report, "home")["status"], "ok", "{report}");
    assert_eq!(
        check(&report, "database")["status"],
        "warn",
        "not made yet: {report}"
    );
    assert_eq!(check(&report, "git")["status"], "ok");
    assert_eq!(check(&report, "git")["detail"], "git version 2.50.0");
    assert_eq!(check(&report, "git-lfs")["status"], "ok");
    assert_eq!(check(&report, "gh")["status"], "warn", "{report}");
    assert_eq!(check(&report, "provider:claudeAgent")["status"], "ok");
    assert!(
        check(&report, "provider:claudeAgent")["detail"]
            .as_str()
            .unwrap()
            .starts_with("claude-agent-acp 0.113.0 at "),
        "Claude's runtime is its adapter: {report}"
    );
    assert_eq!(check(&report, "remote")["status"], "ok");
    assert_eq!(check(&report, "private")["status"], "ok", "{report}");
    assert_eq!(
        check(&report, "local-sign-in")["status"],
        "ok",
        "no server, no descriptor: {report}"
    );
    assert!(
        !home.join("userdata").exists()
            && !home.join("remote").exists()
            && !home.join("local").exists(),
        "doctor changes nothing"
    );
    assert_eq!(
        check(&report, "provider:codex")["status"],
        "warn",
        "a probe that hangs is reported: {report}"
    );
    assert_eq!(
        check(&report, "provider:opencode")["status"],
        "warn",
        "a missing CLI is a warning: {report}"
    );
    assert_eq!(check(&report, "port")["status"], "ok", "{report}");
    assert!(report["checks"].as_array().unwrap().iter().all(|c| {
        c["detail"]
            .as_str()
            .is_some_and(|d| !d.is_empty() && !d.contains('\n'))
    }));
    assert_eq!(report["ok"], true);

    // No runtime installed is a warning that says how to get one.
    let (code, report) = doctor_with(&home, free, &bin, &[("DOMOVOI_CLAUDE_ACP_BINARY", "")]);
    assert_eq!(
        (code, &check(&report, "provider:claudeAgent")["status"]),
        (0, &serde_json::json!("warn")),
        "{report}"
    );
    assert!(
        check(&report, "provider:claudeAgent")["detail"]
            .as_str()
            .unwrap()
            .contains("Settings"),
        "{report}"
    );

    // A home that is not a directory fails, and the exit code says so.
    let not_dir = temp_home("doctor-file");
    std::fs::write(&not_dir, "x").unwrap();
    let (code, report) = doctor(&not_dir, free, &bin);
    assert_eq!(check(&report, "database")["status"], "warn", "{report}");
    assert_ne!(code, 0, "{report}");
    assert_eq!(check(&report, "home")["status"], "fail", "{report}");
    assert_eq!(report["ok"], false);
    let _ = std::fs::remove_file(&not_dir);
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn doctor_sees_a_running_server() {
    let server = start("doctor-live");
    let bin = server.home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let (_, report) = doctor(&server.home, server.port, &bin);
    let port = check(&report, "port");
    assert_eq!(port["status"], "ok", "{report}");
    assert!(
        port["detail"].as_str().unwrap().contains("running"),
        "{report}"
    );
    assert_eq!(check(&report, "database")["status"], "ok", "{report}");
}

/// `domovoi-server providers <args>` on `home`: its exit code, what it printed and what it complained of.
fn providers(home: &Path, port: u16, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_domovoi-server"))
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .env_remove("DOMOVOI_DISABLED_PROVIDERS")
        .args([
            "--home-dir",
            home.to_str().unwrap(),
            "--port",
            &port.to_string(),
            "providers",
        ])
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The row of provider `id` in `providers list --json`.
fn provider_row(home: &Path, port: u16, id: &str) -> Value {
    let (code, out, err) = providers(home, port, &["list", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let rows: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no {id} in {rows}"))
}

fn stored_settings(home: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(home.join("userdata").join("settings.json")).unwrap())
        .unwrap()
}

#[test]
fn providers_are_switched_in_the_settings_file_when_no_server_runs() {
    let home = temp_home("providers-stopped");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (code, out, err) = providers(&home, port, &["disable", "pi"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("No server is running") && out.contains("saved for the next start"),
        "{out}"
    );
    assert_eq!(
        stored_settings(&home)["providerInstances"]["pi"],
        serde_json::json!({ "driver": "pi", "enabled": false })
    );
    let row = provider_row(&home, port, "pi");
    assert_eq!(
        (&row["enabled"], &row["importSessions"], &row["offBy"]),
        (
            &Value::Bool(false),
            &Value::Bool(false),
            &Value::from("settings")
        ),
        "{row}"
    );
    assert!(row.get("status").is_none(), "no server, no status: {row}");

    let (code, out, err) = providers(&home, port, &["import", "codex", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    let row = provider_row(&home, port, "codex");
    assert_eq!(
        (&row["enabled"], &row["importSessions"]),
        (&Value::Bool(true), &Value::Bool(false)),
        "{row}"
    );
    let (code, out, err) = providers(&home, port, &["enable", "pi"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(provider_row(&home, port, "pi")["enabled"], true);
    // The table: one line a provider under its header.
    let (_, table, _) = providers(&home, port, &["list"]);
    assert!(
        table
            .lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>()
                == ["codex", "codex", "yes", "no", "-"]),
        "{table}"
    );

    let (code, out, err) = providers(&home, port, &["import", "opencode", "off"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        provider_row(&home, port, "opencode")["importSessions"],
        false
    );

    // What cannot be done says why and changes nothing.
    let before = stored_settings(&home);
    let (code, _, err) = providers(&home, port, &["disable", "pie"]);
    assert!(
        code != 0 && err.contains("No provider is called pie") && err.contains("claudeAgent"),
        "{err}"
    );
    let (code, _, err) = providers(&home, port, &["import", "antigravity", "off"]);
    assert!(
        code != 0 && err.contains("for terminal session import"),
        "{err}"
    );
    let (code, _, err) = providers(&home, port, &["remove-imported", "codex"]);
    assert!(code != 0 && err.contains("no server is running"), "{err}");
    assert_eq!(stored_settings(&home), before);
    let _ = std::fs::remove_dir_all(&home);
}

/// `domovoi-server services <args>` on `home`, with `stdin` piped in and
/// `env` set: its exit code, what it printed and what it complained of.
fn services(
    home: &Path,
    port: u16,
    args: &[&str],
    env: &[(&str, &str)],
    stdin: Option<&str>,
) -> (i32, String, String) {
    use std::io::Write;
    let mut command = Command::new(env!("CARGO_BIN_EXE_domovoi-server"));
    command
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .args([
            "--home-dir",
            home.to_str().unwrap(),
            "--port",
            &port.to_string(),
            "services",
        ])
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    if let Some(text) = stdin {
        input.write_all(text.as_bytes()).unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn services_json(home: &Path, port: u16) -> Value {
    let (code, out, err) = services(home, port, &["list", "--json"], &[], None);
    assert_eq!(code, 0, "{out}{err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
}

#[test]
fn model_services_are_configured_in_the_home_directory_when_no_server_runs() {
    let home = temp_home("services-stopped");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (code, out, _) = services(&home, port, &["presets"], &[], None);
    assert!(
        code == 0
            && out.contains("deepseek")
            && out.contains("omlx")
            && out.contains("local-responses"),
        "{out}"
    );

    let (code, out, err) = services(
        &home,
        port,
        &["detect", "--json"],
        &[("DOMOVOI_OMLX_URL", "http://127.0.0.1:9")],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let detected: Value = serde_json::from_str(&out).unwrap();
    assert!(detected["detected"].is_array(), "{detected}");

    // A vendor service needs its key, which is never an argument.
    let (code, _, err) = services(&home, port, &["add", "--preset", "deepseek"], &[], None);
    assert!(code != 0 && err.contains("needs an API key"), "{err}");
    let (code, _, err) = services(
        &home,
        port,
        &["add", "--preset", "deepseek", "--key", "sk-x"],
        &[],
        None,
    );
    assert_ne!(code, 0, "{err}");
    let (code, out, err) = services(
        &home,
        port,
        &[
            "add",
            "--preset",
            "deepseek",
            "--key-env",
            "TEST_DEEPSEEK_KEY",
        ],
        &[("TEST_DEEPSEEK_KEY", "sk-cli-secret")],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("saved for the next start") && out.contains("Added DeepSeek"),
        "{out}"
    );
    assert!(!out.contains("sk-cli-secret") && !err.contains("sk-cli-secret"));
    let file = std::fs::read_to_string(home.join("userdata").join("model-services.json")).unwrap();
    assert!(!file.contains("sk-cli-secret"), "{file}");

    let list = services_json(&home, port);
    let deepseek = &list["services"][0];
    assert_eq!(
        (&deepseek["label"], &deepseek["credentialSet"]),
        (&Value::from("DeepSeek"), &Value::Bool(true)),
        "{list}"
    );

    // Untested, it cannot be the default; the list says so.
    let (code, _, err) = services(&home, port, &["default", "claude", "deepseek"], &[], None);
    assert!(
        code != 0 && err.contains("Test DeepSeek for Claude Code"),
        "{err}"
    );

    // A keyless self-hosted server on this machine, read from stdin-free flags.
    let (code, out, err) = services(
        &home,
        port,
        &[
            "add",
            "--preset",
            "local-responses",
            "--label",
            "Home GPU",
            "--codex-url",
            "http://127.0.0.1:9/v1",
            "--model",
            "qwen3-coder=Qwen Coder",
        ],
        &[],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, err) = services(&home, port, &["test", "home gpu"], &[], None);
    assert!(
        code != 0 && out.contains("Could not reach Home GPU"),
        "{out}{err}"
    );

    let (code, out, err) = services(
        &home,
        port,
        &["edit", "DeepSeek", "--label", "DeepSeek main"],
        &[],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let (_, table, _) = services(&home, port, &["list"], &[], None);
    assert!(
        table.contains("DeepSeek main") && table.contains("Default for Codex: built-in"),
        "{table}"
    );

    let (code, out, _) = services(&home, port, &["remove", "DeepSeek main"], &[], None);
    assert!(code == 0 && out.contains("Run again with --yes"), "{out}");
    assert_eq!(
        services_json(&home, port)["services"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (code, out, err) = services(
        &home,
        port,
        &["remove", "DeepSeek main", "--yes"],
        &[],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let list = services_json(&home, port);
    assert_eq!(list["services"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["services"][0]["label"], "Home GPU");
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_deepseek_setting_of_earlier_releases_becomes_a_model_service() {
    // A home as the DeepSeek setting left it: a marker in settings, the key
    // in the settings secret store, Claude Code's state beside them.
    let home = temp_home("services-legacy");
    let userdata = home.join("userdata");
    let secret = userdata.join("secrets").join({
        use sha2::Digest;
        sha2::Sha256::digest(b"claudeCodeModelProvider")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    });
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("deepseekApiKey"), "sk-legacy-secret").unwrap();
    std::fs::create_dir_all(userdata.join("claude-code/deepseek/projects")).unwrap();
    std::fs::write(
        userdata.join("settings.json"),
        r#"{"claudeCodeModelProvider":{"defaultProvider":"deepseek","revision":2,"deepseek":{"apiKey":"\u2022\u2022\u2022\u2022\u2022\u2022","profile":"deepseek-flash"}}}"#,
    )
    .unwrap();

    let (server, _ws) = start_signed_in_at(home.clone(), &[]).await;
    let list = services_json(&home, server.port);
    let deepseek = &list["services"][0];
    assert_eq!(deepseek["id"], "deepseek", "{list}");
    assert_eq!(
        (&deepseek["revision"], &deepseek["credentialSet"]),
        (&Value::from(1), &Value::Bool(true)),
        "{list}"
    );
    assert_eq!(list["defaults"]["claudeAgent"]["id"], "deepseek", "{list}");
    let settings = std::fs::read_to_string(userdata.join("settings.json")).unwrap();
    assert!(!settings.contains("claudeCodeModelProvider"), "{settings}");
    assert!(!secret.exists());
    assert!(
        userdata
            .join("claude-services/deepseek/1/projects")
            .is_dir()
    );
    for file in ["settings.json", "model-services.json"] {
        let text = std::fs::read_to_string(userdata.join(file)).unwrap();
        assert!(!text.contains("sk-legacy-secret"), "{file}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn model_services_are_configured_through_a_running_server() {
    let (server, _ws) = start_signed_in("services-running", &[]).await;
    let (home, port) = (server.home.clone(), server.port);
    let (code, out, err) = services(
        &home,
        port,
        &["add", "--preset", "zai", "--key-stdin"],
        &[],
        Some("sk-zai-secret\n"),
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        !out.contains("No server is running") && out.contains("Added Z.ai (GLM)"),
        "{out}"
    );
    let list = services_json(&home, port);
    let zai = &list["services"][0];
    assert_eq!(zai["credentialSet"], true, "{list}");
    assert_eq!(
        zai["agents"].as_array().unwrap().len(),
        2,
        "one service, both agents: {list}"
    );
    let (code, _, err) = services(
        &home,
        port,
        &["edit", "z.ai (glm)", "--remove-key"],
        &[],
        None,
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        services_json(&home, port)["services"][0]["credentialSet"],
        false
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn providers_are_switched_through_a_running_server() {
    let (server, _ws) = start_signed_in("providers-running", &[]).await;
    let (home, port) = (server.home.clone(), server.port);
    let row = provider_row(&home, port, "codex");
    assert_eq!(
        (&row["enabled"], &row["importSessions"]),
        (&Value::Bool(true), &Value::Bool(true)),
        "{row}"
    );
    assert!(
        row["status"].is_string(),
        "a running server says how the provider is: {row}"
    );

    let (code, out, err) = providers(&home, port, &["disable", "codex"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("No server is running"), "{out}");
    assert!(
        out.lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>()
                == ["codex", "codex", "no", "no", "disabled", "settings"]),
        "{out}"
    );
    assert_eq!(
        stored_settings(&home)["providerInstances"]["codex"]["enabled"],
        false
    );
    let row = provider_row(&home, port, "codex");
    assert_eq!(
        (&row["status"], &row["offBy"], &row["message"]),
        (
            &Value::from("disabled"),
            &Value::from("settings"),
            &Value::from("Codex is disabled in Domovoi's settings.")
        ),
        "{row}"
    );

    // Import is asked for while the provider is off: saved, and said to wait for it.
    let (code, out, err) = providers(&home, port, &["import", "codex", "on"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("not imported until it is turned on"), "{out}");
    let (code, out, err) = providers(&home, port, &["enable", "codex"]);
    assert_eq!(code, 0, "{out}{err}");
    let row = provider_row(&home, port, "codex");
    assert_eq!(
        (&row["enabled"], &row["importSessions"]),
        (&Value::Bool(true), &Value::Bool(true)),
        "{row}"
    );
    assert!(row.get("offBy").is_none(), "{row}");

    let (code, out, err) = providers(&home, port, &["remove-imported", "codex"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("codex has no imported sessions to remove."),
        "{out}"
    );
    let (code, _, err) = providers(&home, port, &["disable", "pie"]);
    assert!(
        code != 0 && err.contains("No provider is called pie"),
        "{err}"
    );
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The server started with `env`, and a socket signed in with its startup code.
async fn start_signed_in(tag: &str, env: &[(&str, String)]) -> (Server, Ws) {
    start_signed_in_at(temp_home(tag), env).await
}

/// [`start_signed_in`] on a home prepared beforehand.
async fn start_signed_in_at(home: PathBuf, env: &[(&str, String)]) -> (Server, Ws) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_domovoi-server"))
        .env("DOMOVOI_NO_SESSION_IMPORT", "1")
        .env("DOMOVOI_NO_SHELL_ENV", "1")
        .env("DOMOVOI_AGENT_SESSIONS_HOME", home.join("agent-home"))
        .env("RUST_LOG", "warn")
        // System tools only, and no provider CLI but the ones `env` names.
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("DOMOVOI_CLAUDE_BINARY", "/usr/bin/false")
        // Nor a runtime for Claude, which a turn would otherwise download.
        .env("DOMOVOI_CLAUDE_ACP_BINARY", "/usr/bin/false")
        .env("DOMOVOI_CODEX_BINARY", "/usr/bin/false")
        .env("DOMOVOI_OPENCODE_BINARY", "/nonexistent/opencode")
        .env("DOMOVOI_PI_BINARY", "/nonexistent/pi")
        .env("DOMOVOI_ANTIGRAVITY_BINARY", "/nonexistent/agy")
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .args([
            "--home-dir",
            home.to_str().unwrap(),
            "--port",
            &port.to_string(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let mut code = String::new();
    for line in BufReader::new(out).lines() {
        let line = line.unwrap();
        if let Some(at) = line.find("#token=") {
            code = line[at + 7..].trim().to_owned();
            break;
        }
    }
    let server = Server { child, port, home };
    let session = sign_in(&format!("http://127.0.0.1:{port}"), &code).await;
    let mut req = format!("ws://127.0.0.1:{port}/ws?protocol={PROTOCOL}")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("authorization", session.parse().unwrap());
    (
        server,
        tokio_tungstenite::connect_async(req).await.unwrap().0,
    )
}

async fn send(ws: &mut Ws, id: &str, tag: &str, payload: Value) {
    use futures::SinkExt;
    let req = serde_json::json!({ "_tag": "Request", "id": id, "tag": tag, "payload": payload, "headers": [] });
    ws.send(tokio_tungstenite::tungstenite::Message::Text(
        req.to_string().into(),
    ))
    .await
    .unwrap();
}

/// Reads frames until each of `ids` has exited; acknowledges chunks. Every frame read.
async fn until_exits(ws: &mut Ws, ids: &[&str]) -> Vec<Value> {
    use futures::{SinkExt, StreamExt};
    let mut frames = vec![];
    let mut open: Vec<&str> = ids.to_vec();
    while !open.is_empty() {
        let msg = tokio::time::timeout(Duration::from_secs(60), ws.next())
            .await
            .expect("a frame")
            .unwrap()
            .unwrap();
        let tokio_tungstenite::tungstenite::Message::Text(t) = msg else {
            continue;
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        match v["_tag"].as_str() {
            Some("Ping") => ws
                .send(tokio_tungstenite::tungstenite::Message::Text(
                    serde_json::json!({ "_tag": "Pong" }).to_string().into(),
                ))
                .await
                .unwrap(),
            Some("Chunk") => {
                let ack = serde_json::json!({ "_tag": "Ack", "requestId": v["requestId"] });
                ws.send(tokio_tungstenite::tungstenite::Message::Text(
                    ack.to_string().into(),
                ))
                .await
                .unwrap();
            }
            Some("Exit") => open.retain(|id| v["requestId"] != *id),
            _ => {}
        }
        frames.push(v);
    }
    frames
}

fn exit_of<'a>(frames: &'a [Value], id: &str) -> &'a Value {
    &frames
        .iter()
        .find(|f| f["_tag"] == "Exit" && f["requestId"] == id)
        .unwrap()["exit"]
}

fn codex_of(providers: &Value) -> &Value {
    providers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["instanceId"] == "codex")
        .expect("codex listed")
}

/// A Codex installed with npm under `root/npm`, and an `npm` there that
/// "updates" it (or fails, once `root/state/npm-fail` exists).
#[cfg(unix)]
fn npm_installed_codex(root: &Path) -> PathBuf {
    let package = root.join("npm/lib/node_modules/@openai/codex");
    for dir in [
        package.as_path(),
        &root.join("npm/bin"),
        &root.join("bin"),
        &root.join("state"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let root = root.canonicalize().unwrap();
    let state = root.join("state");
    std::fs::write(state.join("codex-version"), "codex-cli 0.170.0\n").unwrap();
    script(
        &package,
        "codex.js",
        &format!(
            r#"case "$*" in *--version*) cat '{state}/codex-version';; *"login status"*) echo "Logged in using ChatGPT";; *) exit 1;; esac"#,
            state = state.display()
        ),
    );
    script(
        &root.join("npm/bin"),
        "npm",
        &format!(
            r#"echo "$@" > '{state}/npm-args'
if [ -f '{state}/npm-fail' ]; then echo "npm error code E404" >&2; echo "npm error 404 Not Found - @openai/codex" >&2; exit 1; fi
echo "downloading 50%" >&2
/bin/sleep 2.5
echo "codex-cli 0.171.0" > '{state}/codex-version'
echo "changed 1 package in 3s""#,
            state = state.display()
        ),
    );
    let launcher = root.join("bin/codex");
    std::os::unix::fs::symlink(package.join("codex.js"), &launcher).unwrap();
    launcher
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn update_provider_runs_npm_and_streams_its_progress() {
    let root = temp_home("update-cli");
    let launcher = npm_installed_codex(&root);
    let root = root.canonicalize().unwrap();
    let (server, mut ws) = start_signed_in(
        "update",
        &[(
            "DOMOVOI_CODEX_BINARY",
            launcher.to_string_lossy().into_owned(),
        )],
    )
    .await;

    // Every client's provider list follows the update.
    send(
        &mut ws,
        "config",
        "subscribeServerConfig",
        serde_json::json!({}),
    )
    .await;
    send(
        &mut ws,
        "update",
        "server.updateProvider",
        serde_json::json!({ "provider": "codex" }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    send(
        &mut ws,
        "again",
        "server.updateProvider",
        serde_json::json!({ "provider": "codex", "instanceId": "codex" }),
    )
    .await;
    let frames = until_exits(&mut ws, &["update", "again"]).await;

    let again = exit_of(&frames, "again");
    assert_eq!(again["_tag"], "Failure", "{again}");
    assert_eq!(
        again["cause"][0]["error"],
        serde_json::json!({ "_tag": "ServerProviderUpdateError", "provider": "codex", "reason": "An update is already running for this provider." })
    );
    let args = std::fs::read_to_string(root.join("state/npm-args")).unwrap();
    let prefix = root.join("npm");
    assert_eq!(
        args.trim(),
        format!(
            "install -g --prefix {} --allow-scripts=@openai/codex @openai/codex@latest",
            prefix.display()
        )
    );

    let shown: Vec<&Value> = frames
        .iter()
        .filter(|f| f["_tag"] == "Chunk" && f["requestId"] == "config")
        .flat_map(|f| f["values"].as_array().unwrap())
        .filter_map(|event| event["payload"]["providers"].as_array())
        .flatten()
        .filter(|p| p["instanceId"] == "codex")
        .filter_map(|p| p.get("updateState"))
        .collect();
    assert!(
        shown
            .iter()
            .any(|s| s["status"] == "running" && s["message"] == "downloading 50%"),
        "the installer's progress is shown: {shown:?}"
    );

    let done = exit_of(&frames, "update");
    assert_eq!(done["_tag"], "Success", "{done}");
    let codex = codex_of(&done["value"]["providers"]);
    assert_eq!(codex["version"], "0.171.0", "probed again: {codex}");
    let update = &codex["updateState"];
    assert_eq!(
        (update["status"].as_str(), update["message"].as_str()),
        (Some("succeeded"), Some("Provider updated.")),
        "{update}"
    );
    assert!(update["startedAt"].is_string() && update["finishedAt"].is_string());
    assert!(
        update["output"]
            .as_str()
            .unwrap()
            .contains("changed 1 package"),
        "{update}"
    );

    // A failing installer is a failed update state, with what it printed.
    std::fs::write(root.join("state/npm-fail"), "").unwrap();
    send(
        &mut ws,
        "fail",
        "server.updateProvider",
        serde_json::json!({ "provider": "codex" }),
    )
    .await;
    let frames = until_exits(&mut ws, &["fail"]).await;
    let failed = exit_of(&frames, "fail");
    let update = &codex_of(&failed["value"]["providers"])["updateState"];
    assert_eq!(update["status"], "failed", "{failed}");
    assert_eq!(
        update["message"],
        "Update command exited with code 1: npm error 404 Not Found - @openai/codex"
    );
    assert!(
        update["output"]
            .as_str()
            .unwrap()
            .contains("npm error code E404")
    );

    // A specific version, another instance, and Claude, whose release comes with Domovoi: refused.
    send(
        &mut ws,
        "pinned",
        "server.updateProvider",
        serde_json::json!({ "provider": "codex", "targetVersion": "0.170.5" }),
    )
    .await;
    send(
        &mut ws,
        "claude",
        "server.updateProvider",
        serde_json::json!({ "provider": "claudeAgent" }),
    )
    .await;
    send(
        &mut ws,
        "other",
        "server.updateProvider",
        serde_json::json!({ "provider": "codex", "instanceId": "codex_work" }),
    )
    .await;
    let frames = until_exits(&mut ws, &["pinned", "claude", "other"]).await;
    let pinned = &codex_of(&exit_of(&frames, "pinned")["value"]["providers"])["updateState"];
    assert_eq!(pinned["status"], "failed");
    assert_eq!(
        pinned["message"],
        "This version is no longer recommended or this installer cannot install a specific version. Refresh provider settings."
    );
    for id in ["claude", "other"] {
        let refused = exit_of(&frames, id);
        assert_eq!(
            refused["cause"][0]["error"]["reason"],
            "This provider does not support one-click updates.",
            "{refused}"
        );
    }
    drop(server);
    let _ = std::fs::remove_dir_all(&root);
}

/// Exchanges a pairing code for a session; the `Authorization` header that presents it.
async fn sign_in(base: &str, code: &str) -> String {
    let res = try_sign_in(base, code).await;
    assert_eq!(res.status(), 200);
    let token: Value = res.json().await.unwrap();
    format!(
        "Bearer {}",
        token["access_token"].as_str().expect("an access token")
    )
}

/// The answer to a pairing code offered for a session.
async fn try_sign_in(base: &str, code: &str) -> reqwest::Response {
    let body = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange&subject_token={code}&subject_token_type=urn%3Adomovoi%3Aparams%3Aoauth%3Atoken-type%3Aenvironment-bootstrap&requested_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Aaccess_token"
    );
    http_client()
        .post(format!("{base}/oauth/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap()
}
