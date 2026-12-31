//! Newline-delimited JSON-RPC over a child process's stdio, as spoken by
//! `codex app-server` (no `jsonrpc` field; ids are integers). Requests are
//! correlated by id; notifications and server-to-client requests are delivered
//! on a channel, and server requests are answered with [`RpcClient::respond`].

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "newline-delimited JSON-RPC of `codex app-server`: a result or an error is whatever Codex sent"
)]

use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex, mpsc, oneshot};

#[derive(Debug, Clone)]
pub enum Incoming {
    Notification {
        method: String,
        params: Value,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// The process exited or its stdout closed.
    Closed,
}

#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    #[error("process I/O: {}", crate::process::io_detail(.0))]
    Io(#[from] std::io::Error),
    #[error("remote error: {0}")]
    Remote(Value),
    #[error("connection closed")]
    Closed,
}

type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, Value>>>>>;

/// A callback on one line of the child's output.
pub type LineHook = Box<dyn Fn(&str) + Send + Sync>;

/// How [`RpcClient::spawn_opts`] starts the child.
#[derive(Default)]
pub struct SpawnOptions {
    /// Variables set for the child, over those it inherits.
    pub env: Vec<(String, String)>,
    /// Inherited variables the child must not see.
    pub remove_env: Vec<String>,
    /// JSON-RPC 2.0 framing (`"jsonrpc": "2.0"` on every message).
    pub jsonrpc2: bool,
    /// Each line the child writes to stderr (else stderr is dropped).
    pub stderr: Option<LineHook>,
    /// Sees each stdout line first; `false` drops it (a line that is not the protocol's).
    pub stdout_line: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    /// Sees each notification first; `true` takes it, so that it is not queued.
    pub notified: Option<NotificationHook>,
}

/// Takes a notification by its method and parameters ([`SpawnOptions::notified`]).
pub type NotificationHook = Box<dyn Fn(&str, &Value) -> bool + Send + Sync>;

pub struct RpcClient {
    /// `None` once closed ([`RpcClient::close`]).
    stdin: Mutex<Option<ChildStdin>>,
    /// JSON-RPC 2.0 framing (`"jsonrpc": "2.0"` on every message), as ACP agents speak it.
    jsonrpc2: bool,
    next_id: AtomicI64,
    pending: Pending,
    #[cfg_attr(not(test), allow(dead_code))]
    child: Mutex<Child>,
    pid: Option<u32>,
    readers: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// What the agent starts ends with it (Windows: a `.cmd` shim's `node`).
    _tree: crate::process::Tree,
    /// The diagnostics log, for what this side answers and notifies.
    log: Arc<dyn Fn(&str, &Value) + Send + Sync>,
}

impl RpcClient {
    /// Spawns `program args...` and starts reading its stdout. Every received
    /// message, and every answer and notification sent, is passed to `log`
    /// (direction, message) for diagnostics. Of a request sent, only its id
    /// and method are: its parameters carry prompts and sign-in details. The
    /// handshake's are the exception (`initialize`: who this client says it
    /// is, and what it asks to use), so a log shows what the agent was told.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn spawn(
        program: &str,
        args: &[&str],
        cwd: Option<&str>,
        log: impl Fn(&str, &Value) + Send + Sync + 'static,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>), RpcError> {
        Self::spawn_with(program, args, cwd, &[], false, log)
    }

    /// [`RpcClient::spawn`] with environment variables for the child, and
    /// JSON-RPC 2.0 framing when `jsonrpc2`.
    pub fn spawn_with(
        program: &str,
        args: &[&str],
        cwd: Option<&str>,
        env: &[(String, String)],
        jsonrpc2: bool,
        log: impl Fn(&str, &Value) + Send + Sync + 'static,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>), RpcError> {
        Self::spawn_opts(
            program,
            args,
            cwd,
            SpawnOptions {
                env: env.to_vec(),
                jsonrpc2,
                ..SpawnOptions::default()
            },
            log,
        )
    }

    /// [`RpcClient::spawn_with`] with everything [`SpawnOptions`] can say.
    pub fn spawn_opts(
        program: &str,
        args: &[&str],
        cwd: Option<&str>,
        options: SpawnOptions,
        log: impl Fn(&str, &Value) + Send + Sync + 'static,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>), RpcError> {
        let SpawnOptions {
            env,
            remove_env,
            jsonrpc2,
            stderr,
            stdout_line,
            notified,
        } = options;
        let mut cmd = crate::process::command(program);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if stderr.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .kill_on_drop(true);
        // Inherited names compare as the platform does (Windows ignores case).
        for (name, _) in std::env::vars_os() {
            let shown = name.to_string_lossy().to_uppercase();
            if remove_env.iter().any(|r| r.eq_ignore_ascii_case(&shown)) {
                cmd.env_remove(&name);
            }
        }
        cmd.envs(env.iter().map(|(k, v)| (k, v)));
        if let Some(c) = cwd {
            cmd.current_dir(c);
        }
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = crate::process::spawn_agent(&mut cmd)?;
        let pid = child.id();
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut readers = Vec::new();
        if let (Some(on_line), Some(err)) = (stderr, child.stderr.take()) {
            readers.push(tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    on_line(&line);
                }
            }));
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the reader also delivers the answers callers wait for: made to wait for room here, it could never read the answer that frees them"
        )]
        let (tx, rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();
        let log: Arc<dyn Fn(&str, &Value) + Send + Sync> = Arc::new(log);
        let tree = crate::process::Tree::isolated(child.id());
        let client = Arc::new(RpcClient {
            readers: std::sync::Mutex::new(readers),
            stdin: Mutex::new(Some(stdin)),
            jsonrpc2,
            next_id: AtomicI64::new(1),
            pending: pending.clone(),
            child: Mutex::new(child),
            pid,
            _tree: tree,
            log: log.clone(),
        });
        let log_in = log;
        let reader = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if stdout_line.as_ref().is_some_and(|keep| !keep(&line)) {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                log_in("incoming", &msg);
                let id = msg.get("id").cloned();
                let method = msg.get("method").and_then(Value::as_str).map(str::to_owned);
                match (id, method) {
                    (Some(id), Some(method)) => {
                        let _ = tx.send(Incoming::Request {
                            id,
                            method,
                            params: msg.get("params").cloned().unwrap_or(Value::Null),
                        });
                    }
                    (None, Some(method)) => {
                        let params = msg.get("params").cloned().unwrap_or(Value::Null);
                        if notified.as_ref().is_some_and(|take| take(&method, &params)) {
                            continue;
                        }
                        let _ = tx.send(Incoming::Notification { method, params });
                    }
                    (Some(id), None) => {
                        if let Some(n) = id.as_i64() {
                            if let Some(waiter) = pending.lock().await.remove(&n) {
                                let res = match msg.get("error") {
                                    Some(e) => Err(e.clone()),
                                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                                };
                                let _ = waiter.send(res);
                            }
                        }
                    }
                    (None, None) => {}
                }
            }
            pending.lock().await.clear();
            let _ = tx.send(Incoming::Closed);
        });
        crate::util::locked(&client.readers).push(reader);
        Ok((client, rx))
    }

    async fn send(&self, msg: &Value) -> Result<(), RpcError> {
        let mut msg = msg.clone();
        if self.jsonrpc2 {
            msg["jsonrpc"] = json!("2.0");
        }
        let mut line = serde_json::to_vec(&msg).expect("serializable");
        line.push(b'\n');
        let mut stdin = self.stdin.lock().await;
        let stdin = stdin.as_mut().ok_or(RpcError::Closed)?;
        stdin.write_all(&line).await?;
        stdin.flush().await?;
        Ok(())
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let mut shown = json!({ "id": id, "method": method });
        if method == "initialize" {
            shown["params"] = params.clone();
        }
        (self.log)("outgoing", &shown);
        if let Err(error) = self
            .send(&json!({ "id": id, "method": method, "params": params }))
            .await
        {
            self.pending.lock().await.remove(&id);
            return Err(error);
        }
        match rx.await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(RpcError::Remote(e)),
            Err(_) => Err(RpcError::Closed),
        }
    }

    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), RpcError> {
        let mut msg = json!({ "method": method });
        if let Some(p) = params {
            msg["params"] = p;
        }
        self.send_logged(&msg).await
    }

    pub async fn respond(&self, id: Value, result: Value) -> Result<(), RpcError> {
        self.send_logged(&json!({ "id": id, "result": result }))
            .await
    }

    /// [`Self::send`], logged as outgoing.
    async fn send_logged(&self, msg: &Value) -> Result<(), RpcError> {
        (self.log)("outgoing", msg);
        self.send(msg).await
    }

    /// Refuses a server request (one this client can't answer), so the peer
    /// doesn't wait on it for ever.
    pub async fn respond_error(&self, id: Value, code: i64, message: &str) -> Result<(), RpcError> {
        self.send_logged(&json!({ "id": id, "error": { "code": code, "message": message } }))
            .await
    }

    /// OS process id of the spawned child, if still known.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn kill(&self) {
        let mut child = self.child.lock().await;
        if child.try_wait().ok().flatten().is_none() {
            self._tree.kill();
        }
        let _ = child.kill().await;
        drop(child);
        drop(self.stdin.lock().await.take());
        self.finish_readers().await;
    }

    /// Ends the child by closing its input, for one that exits when its
    /// client goes: it gets `grace` to finish what it is in the middle of
    /// (a credential it is renewing, a file it is writing) before it is killed.
    pub async fn close(&self, grace: std::time::Duration) {
        if let Ok(mut stdin) = tokio::time::timeout(grace, self.stdin.lock()).await {
            drop(stdin.take());
        } else {
            self.kill().await;
            return;
        }
        let mut child = self.child.lock().await;
        if !matches!(tokio::time::timeout(grace, child.wait()).await, Ok(Ok(_))) {
            self._tree.kill();
            let _ = child.kill().await;
        }
        drop(child);
        self.finish_readers().await;
    }

    async fn finish_readers(&self) {
        let readers = std::mem::take(&mut *crate::util::locked(&self.readers));
        for reader in readers {
            reader.abort();
            let _ = reader.await;
        }
        self.pending.lock().await.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn closing_releases_readers_and_pending_requests() {
        let (client, mut events) = RpcClient::spawn(
            if cfg!(windows) { "python" } else { "python3" },
            &[
                "-c",
                "import sys,time; print('ready', flush=True); time.sleep(60)",
            ],
            None,
            |_, _| {},
        )
        .expect("fake agent");
        let request = tokio::spawn({
            let client = client.clone();
            async move { client.request("never", json!({})).await }
        });
        tokio::task::yield_now().await;
        client.kill().await;
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(2), request)
                .await
                .expect("request completed")
                .expect("task")
                .is_err()
        );
        assert!(crate::util::locked(&client.readers).is_empty());
        assert!(client.stdin.lock().await.is_none());
        assert!(client.pending.lock().await.is_empty());
        client.kill().await; // idempotent
        while events.try_recv().is_ok() {}
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn repeated_launch_and_close_releases_descriptors() {
        if std::env::var_os("DOMOVOI_FD_REGRESSION").is_none() {
            let status = crate::process::command(std::env::current_exe().expect("test executable"))
                .args([
                    "--exact",
                    "jsonrpc::tests::repeated_launch_and_close_releases_descriptors",
                    "--test-threads=1",
                ])
                .env("DOMOVOI_FD_REGRESSION", "1")
                .status()
                .await
                .expect("isolated test");
            assert!(status.success());
            return;
        }
        let count = || std::fs::read_dir("/dev/fd").expect("descriptors").count();
        let before = count();
        for _ in 0..30 {
            let (client, _events) = RpcClient::spawn(
                "python3",
                &["-c", "import time; time.sleep(60)"],
                None,
                |_, _| {},
            )
            .expect("fake agent");
            client.kill().await;
        }
        // This subprocess runs only this test, so other tests cannot affect the count.
        assert!(
            count() <= before + 4,
            "descriptors did not return to baseline"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn killing_agent_also_ends_its_background_children() {
        let marker =
            std::env::temp_dir().join(format!("domovoi-agent-child-{}", crate::util::new_uuid()));
        let child_script = format!(
            "import pathlib,time; time.sleep(1); pathlib.Path({:?}).touch()",
            marker.to_string_lossy()
        );
        let script = format!(
            "import subprocess,sys,json,time; subprocess.Popen([sys.executable,'-c',{}]); print(json.dumps({{'method':'ready','params':{{}}}}),flush=True); time.sleep(60)",
            serde_json::to_string(&child_script).expect("script literal")
        );
        let (client, mut events) =
            RpcClient::spawn("python3", &["-c", &script], None, |_, _| {}).expect("fake agent");
        assert!(matches!(
            tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
                .await
                .expect("ready"),
            Some(Incoming::Notification { .. })
        ));
        client.kill().await;
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        assert!(
            !marker.exists(),
            "agent descendant outlived its process group"
        );
    }

    /// A tiny echo server in Python standing in for an app-server: answers
    /// requests, emits a notification, and issues one server request.
    const FAKE: &str = r#"
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "ping":
        print(json.dumps({"method": "note", "params": {"n": 1}}), flush=True)
        print(json.dumps({"id": 99, "method": "ask", "params": {}}), flush=True)
        print(json.dumps({"id": m["id"], "result": {"pong": m["params"]}}), flush=True)
    elif m.get("id") == 99:
        print(json.dumps({"method": "answered", "params": m["result"]}), flush=True)
    elif m.get("method") == "fail":
        print(json.dumps({"id": m["id"], "error": {"code": 1, "message": "nope"}}), flush=True)
"#;

    #[tokio::test]
    async fn request_response_notifications_and_server_requests() {
        let (c, mut rx) = RpcClient::spawn(
            if cfg!(windows) { "python" } else { "python3" },
            &["-c", FAKE],
            None,
            |_, _| {},
        )
        .unwrap();
        let res = c.request("ping", json!(7)).await.unwrap();
        assert_eq!(res, json!({ "pong": 7 }));
        let mut got_note = false;
        loop {
            match rx.recv().await.unwrap() {
                Incoming::Notification { method, .. } if method == "note" => got_note = true,
                Incoming::Request { id, method, .. } => {
                    assert_eq!(method, "ask");
                    c.respond(id, json!({ "decision": "accept" }))
                        .await
                        .unwrap();
                }
                Incoming::Notification { method, params } if method == "answered" => {
                    assert_eq!(params, json!({ "decision": "accept" }));
                    break;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(got_note);
        assert!(matches!(
            c.request("fail", Value::Null).await,
            Err(RpcError::Remote(_))
        ));
        c.kill().await;
    }

    #[tokio::test]
    async fn a_request_is_logged_by_its_method_and_only_the_handshake_with_what_it_says() {
        let logged: Arc<std::sync::Mutex<Vec<(String, Value)>>> = Arc::default();
        let kept = logged.clone();
        let (c, _rx) = RpcClient::spawn(
            if cfg!(windows) { "python" } else { "python3" },
            &["-c", FAKE],
            None,
            move |direction, msg| {
                kept.lock()
                    .unwrap()
                    .push((direction.to_owned(), msg.clone()));
            },
        )
        .unwrap();
        let _ = c
            .request("ping", json!({ "prompt": "a secret" }))
            .await
            .unwrap();
        // No answer comes for a method the stand-in does not know: only the sending is looked at.
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            c.request("initialize", json!({ "clientInfo": { "name": "domovoi" } })),
        )
        .await;
        let sent: Vec<Value> = logged
            .lock()
            .unwrap()
            .iter()
            .filter(|(d, m)| d == "outgoing" && m.get("method").is_some())
            .map(|(_, m)| m.clone())
            .collect();
        assert_eq!(
            sent[0],
            json!({ "id": 1, "method": "ping" }),
            "a request's parameters stay out of the log"
        );
        assert_eq!(
            sent[1],
            json!({ "id": 2, "method": "initialize", "params": { "clientInfo": { "name": "domovoi" } } })
        );
        c.kill().await;
    }

    #[tokio::test]
    async fn a_closed_child_ends_by_itself_and_takes_no_more_requests() {
        let (c, mut rx) = RpcClient::spawn(
            if cfg!(windows) { "python" } else { "python3" },
            &["-c", FAKE],
            None,
            |_, _| {},
        )
        .unwrap();
        let started = std::time::Instant::now();
        c.close(std::time::Duration::from_secs(30)).await;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "its input closed, it exited without being killed"
        );
        assert!(matches!(
            c.request("ping", json!(1)).await,
            Err(RpcError::Closed)
        ));
        loop {
            if matches!(rx.recv().await, Some(Incoming::Closed) | None) {
                break;
            }
        }
    }
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.try_lock()
            && child.try_wait().ok().flatten().is_none()
        {
            self._tree.kill();
        }
        for reader in crate::util::locked(&self.readers).drain(..) {
            reader.abort();
        }
    }
}
