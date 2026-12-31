#![allow(
    dead_code,
    reason = "each benchmark uses a subset of the shared fixtures"
)]

use crux_core::App;
use domovoi_core::model::Connection;
use domovoi_core::rpc::Route;
use domovoi_core::socket::SocketEvent;
use domovoi_core::{DomovoiApp, Event, Model};
use domovoi_model::typed::{RecordKind, Thread, ThreadStreamItem};
use serde_json::{Value, json};

/// A long thread: per turn a user message, a 400-line command, a 150-line
/// edit and a markdown answer.
pub(super) fn long_thread(items: usize) -> Model {
    let mut model = Model::default();
    model.selected_thread = Some("t1".into());
    model.route = "thread".into();
    let snapshot = ThreadStreamItem::from_value(
        json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection(items) }),
    )
    .expect("the snapshot fits the schema");
    let ThreadStreamItem::Snapshot(snapshot) = snapshot else {
        unreachable!("a snapshot")
    };
    let thread = Thread::from_snapshot(*snapshot);
    // Listed as its own records give it.
    model.threads = vec![thread.shell()];
    model.thread = Some(thread);
    model
}

/// The projection of `long_thread(items)`'s thread, as the server sends it.
pub(super) fn projection(items: usize) -> Value {
    let md = "## Plan\n\nSome **bold** text with `code` and a [link](http://x).\n\n- one\n- two\n\n```rust\nfn main() { println!(\"hi\"); }\n```\n";
    let (mut messages, mut turn_items) = (vec![], vec![]);
    for t in 0..items / 4 {
        let (u, a) = (format!("mu{t}"), format!("ma{t}"));
        messages.push(message(&u, "user", &format!("question {t}"), false, "1"));
        messages.push(message(&a, "assistant", &md.repeat(4), false, "1"));
        let (base, run) = ((t * 4) as u64, format!("r{t}"));
        turn_items.push(turn_item(&format!("iu{t}"), &run, base, "completed", "1", json!({ "type": "user_message", "createdBy": "user", "creationSource": "web", "messageId": u, "inputIntent": "turn_start", "text": "", "attachments": [] })));
        turn_items.push(turn_item(
            &format!("ic{t}"),
            &run,
            base + 1,
            "completed",
            "1",
            json!({ "type": "command_execution", "input": "ls", "output": "a\n".repeat(400) }),
        ));
        turn_items.push(turn_item(&format!("ie{t}"), &run, base + 2, "completed", "1", json!({ "type": "file_change", "fileName": "a.rs", "oldStr": "x\n".repeat(150), "newStr": "y\n".repeat(150) })));
        turn_items.push(turn_item(
            &format!("ia{t}"),
            &run,
            base + 3,
            "completed",
            "1",
            json!({ "type": "assistant_message", "messageId": a, "text": "", "streaming": false }),
        ));
    }
    let record = json!({
        "createdBy": "user", "creationSource": "web", "id": "t1", "projectId": "p1", "title": "Long", "providerInstanceId": "codex",
        "modelSelection": { "instanceId": "codex", "model": "model-1" }, "runtimeMode": "full-access", "interactionMode": "default",
        "branch": null, "worktreePath": null, "activeProviderThreadId": null,
        "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": "t1" }, "forkedFrom": null,
        "createdAt": "1", "updatedAt": "1", "archivedAt": null, "deletedAt": null,
    });
    let mut projection = json!({ "thread": record, "messages": messages, "turnItems": turn_items, "updatedAt": "1" });
    for kind in RecordKind::ALL {
        if projection.get(kind.collection()).is_none() {
            projection[kind.collection()] = json!([]);
        }
    }
    projection
}

/// A message of thread `t1`, as the server sends it.
pub(super) fn message(id: &str, role: &str, text: &str, streaming: bool, at: &str) -> Value {
    json!({
        "createdBy": if role == "user" { "user" } else { "agent" }, "creationSource": "web", "id": id, "threadId": "t1", "runId": null,
        "nodeId": null, "role": role, "text": text, "attachments": [], "streaming": streaming, "createdAt": "1", "updatedAt": at,
    })
}

/// A turn item of thread `t1`, as the server sends it: the fields every
/// item has, and `own`, its type's.
fn turn_item(id: &str, run: &str, ordinal: u64, status: &str, at: &str, own: Value) -> Value {
    let mut item = json!({
        "id": id, "threadId": "t1", "runId": run, "nodeId": null, "providerThreadId": null, "providerTurnId": null, "nativeItemRef": null,
        "parentItemId": null, "ordinal": ordinal, "status": status, "title": null, "startedAt": null, "completedAt": null, "updatedAt": at,
    });
    if let (Value::Object(item), Value::Object(own)) = (&mut item, own) {
        item.extend(own);
    }
    item
}

/// An event of thread `t1`, as the server records it.
pub(super) fn event(n: u64, event_type: &str, at: &str, payload: Value) -> Value {
    json!({ "id": format!("event-{n}"), "threadId": "t1", "occurredAt": at, "type": event_type, "payload": payload })
}

/// The recorded session. `DOMOVOI_FIXTURES` names another `fixtures` folder: a
/// build kept by `tools/perf.py` reads the recording it was saved with.
fn recording() -> std::path::PathBuf {
    let fixtures = std::env::var_os("DOMOVOI_FIXTURES").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures"),
        Into::into,
    );
    fixtures.join("native/session1/wire.ndjson")
}

/// From the recorded session: the config snapshot item,
/// the shell stream's items, and one thread shell to copy.
pub(super) fn recorded_boot() -> (Value, Vec<Value>, Value) {
    let path = recording();
    let text = std::fs::read_to_string(path).expect("fixture");
    let mut tags: std::collections::HashMap<(i64, String), String> = Default::default();
    let (mut config, mut shell, mut template) = (None, vec![], Value::Null);
    for rec in text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("fixture line"))
    {
        let f = &rec["frame"];
        if rec["kind"] != "ws" || !f.is_object() {
            continue;
        }
        let conn = rec["conn"].as_i64().unwrap_or(0);
        if f["_tag"] == "Request" {
            tags.insert(
                (conn, f["id"].to_string()),
                f["tag"].as_str().unwrap_or_default().to_owned(),
            );
            continue;
        }
        let Some(tag) = tags.get(&(conn, f["requestId"].to_string())) else {
            continue;
        };
        for v in f["values"].as_array().into_iter().flatten() {
            match tag.as_str() {
                "subscribeServerConfig" if v["type"] == "snapshot" && config.is_none() => {
                    config = Some(v.clone())
                }
                "orchestration.subscribeShell" => {
                    if v["kind"] == "thread.updated" {
                        template = v["thread"].clone();
                    }
                    shell.push(v.clone());
                }
                _ => {}
            }
        }
    }
    (config.expect("recorded config snapshot"), shell, template)
}

pub(super) fn chunk(request: &str, values: &[Value]) -> String {
    json!({ "_tag": "Chunk", "requestId": request, "values": values }).to_string()
}

/// One socket frame through `update`, its commands run to their effects.
pub(super) fn feed(model: &mut Model, text: String) -> usize {
    let attempt = model.attempt;
    let mut cmd = DomovoiApp.update(
        Event::Socket {
            attempt,
            event: SocketEvent::Message { text },
        },
        model,
    );
    cmd.effects().count()
}

/// `long_thread(items)` as a connected client holds it: the recorded server
/// config and shell, 300 more threads in the sidebar, and the thread's
/// subscription open. Returns the model and that subscription's request id.
pub(super) fn connected_thread(items: usize) -> (Model, String) {
    let (config, shell, template) = recorded_boot();
    let mut model = long_thread(items);
    model.connection = Connection::Connected;
    let (config_id, _) = model
        .rpc
        .request("subscribeServerConfig", &json!({}), Route::Config);
    feed(&mut model, chunk(&config_id, &[config]));
    let (shell_id, _) = model
        .rpc
        .request("orchestration.subscribeShell", &json!({}), Route::Shell);
    feed(&mut model, chunk(&shell_id, &shell));
    let project = model
        .projects
        .first()
        .map(|p| json!(p.id))
        .unwrap_or(Value::Null);
    let threads: Vec<Value> = (0..=300)
        .map(|i| {
            let mut thread = template.clone();
            thread["id"] = json!(if i == 300 { "t1".to_owned() } else { format!("s{i}") });
            thread["projectId"] = project.clone();
            json!({ "kind": "thread.updated", "sequence": 1_000_000 + i, "location": "active", "thread": thread })
        })
        .collect();
    feed(&mut model, chunk(&shell_id, &threads));
    assert!(
        model.threads.len() > 300 && !model.providers.is_empty(),
        "booted from the recording"
    );
    let (thread_id, _) = model.rpc.request(
        "orchestration.subscribeThread",
        &json!({ "threadId": "t1" }),
        Route::Thread("t1".into()),
    );
    (model, thread_id)
}

/// The reply the socket benches stream: a new item after the thread's last.
const LIVE_ITEM: &str = "ia-live";
/// What each streamed flush adds.
pub(super) const ADDED: &str = "more words ";

/// A reply's first flush as the server sends it: its turn item, with `text`.
pub(super) fn first_flush_frame(request: &str, items: usize, text: &str) -> String {
    let reply = json!({ "type": "assistant_message", "messageId": "ma-live", "text": text, "streaming": true });
    let item = turn_item(
        LIVE_ITEM,
        &format!("r{}", items / 4 - 1),
        items as u64 + 1,
        "running",
        "2",
        reply,
    );
    chunk(
        request,
        &[
            json!({ "kind": "event", "sequence": 2_000_000, "event": event(0, "turn-item.updated", "2", item) }),
        ],
    )
}

/// A later flush as the server sends it: the text added to the reply, which
/// was `at` bytes long.
pub(super) fn flush_frame(request: &str, at: usize, k: u64) -> String {
    chunk(
        request,
        &[
            json!({ "kind": "append", "sequence": 2_000_000 + k, "threadId": "t1", "itemId": LIVE_ITEM, "at": at, "text": ADDED, "updatedAt": format!("2.{k}") }),
        ],
    )
}

/// A command of the open thread as it runs: started, then ended, in turn.
pub(super) fn tool_step_frame(request: &str, items: usize, k: u64) -> String {
    let item = turn_item(
        "ic-live",
        &format!("r{}", items / 4 - 1),
        items as u64 + 1,
        if k.is_multiple_of(2) {
            "running"
        } else {
            "completed"
        },
        &format!("2.{k}"),
        json!({ "type": "command_execution", "input": "cargo test", "output": "ok\n".repeat(20) }),
    );
    chunk(
        request,
        &[
            json!({ "kind": "event", "sequence": 2_000_000 + k, "event": event(k, "turn-item.updated", &format!("2.{k}"), item) }),
        ],
    )
}
