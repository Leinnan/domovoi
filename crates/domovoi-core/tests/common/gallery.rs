//! The chat gallery: one conversation with everything a transcript draws, for
//! comparing the clients side by side. `views_for_the_shells` writes its views;
//! every client can show them (see "The gallery" in `docs/chat-design.md`).

use serde_json::{Value, json};

pub const TITLE: &str = "Chat gallery";

const PROSE: &str = "## How the rows are measured

Each reply goes through `present.rs` (`item_view`), which builds one `ItemView` per row. The Mac draws plain prose with one engine and the rest with another, so `measureHeight` must agree with `layout()`: a wrong height shows as a gap.

### What to check

- The gap between two items, in `Space.xs`
- A longer item that wraps onto a second line, to see that the hanging indent and the tile behind `MacTranscriptColumn.contentWidth(cellWidth:)` stay right
  - A nested item
- **Bold**, *italic*, ~~struck~~ and a [link](https://example.com)

1. First, run `cargo test`
2. Then look at the result

- [x] Measure the rows
- [ ] Compare the clients

> A quote, which may run over more than one line in a narrow window and keeps its bar beside all of them.

The last paragraph closes the reply.";

const BLOCKS: &str = "A table, and code after it:

| Client | Body | Line |
|---|---:|---:|
| Mac | 14 | 22 |
| iPhone | 17 | 24 |
| Raven | 14 | 22 |

```rust
/// The row's height at `width`.
fn height(row: &Row, width: f32) -> f32 {
    row.lines(width) as f32 * LINE + 2.0 * PADDING // and a comment long enough to need scrolling sideways
}
```

---

#### A small heading

Text after a rule and a small heading.";

const LONG: &str = "The rows of a long thread jump when I scroll up quickly, but only on the Mac and only in threads with many tables.

What I tried:
1. A thread without tables: no jump.
2. The same thread with the window at half its width: it jumps more.

Please find out which height is wrong, fix it, and add a test that fails without the fix. Do not change how tables look.";

struct Thread<'a> {
    id: &'a str,
    provider_thread: Value,
    selection: Value,
    /// When the gallery is looked at, in milliseconds.
    now: i64,
    ordinal: u64,
    runs: Vec<Value>,
    messages: Vec<Value>,
    items: Vec<Value>,
    requests: Vec<Value>,
    checkpoints: Vec<Value>,
}

impl Thread<'_> {
    fn at(&self, ago: i64) -> String {
        domovoi_core::app::iso_from_millis(self.now - ago * 1000)
    }

    /// A turn that began `began` seconds ago and, unless it still runs, `ended`.
    fn turn(&mut self, text: &str, attachments: Value, began: i64, ended: Option<i64>) {
        let message = format!("question-{}", self.runs.len() + 1);
        self.turn_for(&message, text, attachments, began, ended);
    }

    /// [`Self::turn`], asked by the message with this id.
    fn turn_for(
        &mut self,
        message: &str,
        text: &str,
        attachments: Value,
        began: i64,
        ended: Option<i64>,
    ) {
        let n = self.runs.len() + 1;
        let (began, ended) = (self.at(began), ended.map(|ago| self.at(ago)));
        self.ordinal = n as u64 * 1_000_000;
        self.runs.push(json!({
            "id": format!("run-{n}"), "threadId": self.id, "ordinal": n, "providerInstanceId": self.selection["instanceId"],
            "modelSelection": self.selection, "providerThreadId": self.provider_thread, "userMessageId": message,
            "rootNodeId": null, "activeAttemptId": null, "status": if ended.is_some() { "completed" } else { "running" },
            "requestedAt": began, "startedAt": began, "completedAt": ended, "checkpointId": null, "contextHandoffId": null,
        }));
        self.message(message, "user", text, attachments.clone(), &began, false);
        self.item(
            "user_message",
            "completed",
            json!({
                "createdBy": "user", "creationSource": "web", "messageId": message, "inputIntent": "turn_start",
                "text": text, "attachments": attachments, "startedAt": began, "completedAt": began, "updatedAt": began,
            }),
        );
    }

    fn message(
        &mut self,
        id: &str,
        role: &str,
        text: &str,
        attachments: Value,
        at: &str,
        streaming: bool,
    ) {
        self.messages.push(json!({
            "createdBy": if role == "user" { "user" } else { "agent" }, "creationSource": if role == "user" { "web" } else { "provider" },
            "id": id, "threadId": self.id, "runId": format!("run-{}", self.runs.len()), "nodeId": null, "role": role, "text": text,
            "attachments": attachments, "streaming": streaming, "createdAt": at, "updatedAt": at,
        }));
    }

    fn item(&mut self, kind: &str, status: &str, fields: Value) {
        self.ordinal += 1;
        let run = self.runs.last().expect("a turn");
        let mut item = json!({
            "type": kind, "id": format!("item-{}", self.ordinal), "threadId": self.id, "runId": run["id"], "nodeId": null,
            "providerThreadId": self.provider_thread, "providerTurnId": null, "nativeItemRef": null, "parentItemId": null,
            "ordinal": self.ordinal, "status": status, "title": null, "startedAt": run["startedAt"], "completedAt": run["completedAt"],
            "updatedAt": run["startedAt"],
        });
        for (key, value) in fields.as_object().into_iter().flatten() {
            item[key] = value.clone();
        }
        self.items.push(item);
    }

    fn reply(&mut self, text: &str, streaming: bool) {
        let id = format!("reply-{}", self.ordinal + 1);
        let run = self.runs.last().expect("a turn");
        let at = run["completedAt"]
            .as_str()
            .or(run["startedAt"].as_str())
            .unwrap_or_default()
            .to_owned();
        self.message(&id, "assistant", text, json!([]), &at, streaming);
        self.item(
            "assistant_message",
            if streaming { "running" } else { "completed" },
            json!({ "messageId": id, "text": text, "streaming": streaming }),
        );
    }

    fn command(&mut self, input: &str, output: &str, exit: i64) {
        self.item(
            "command_execution",
            if exit == 0 { "completed" } else { "failed" },
            json!({ "input": input, "output": output, "exitCode": exit }),
        );
    }

    fn checkpoint(&mut self, files: Value) {
        let n = self.runs.len();
        let id = format!("checkpoint-{n}");
        self.item(
            "checkpoint",
            "completed",
            json!({ "checkpointId": id, "scopeId": "scope", "files": files }),
        );
        let run = self.runs.last_mut().expect("a turn");
        run["checkpointId"] = json!(id);
        self.checkpoints.push(json!({
            "id": id, "threadId": self.id, "scopeId": "scope", "runId": run["id"], "nodeId": "root", "parentCheckpointId": null,
            "ordinalWithinScope": n, "appRunOrdinal": n, "ref": format!("refs/gallery/{n}"), "status": "ready", "files": files,
            "capturedAt": run["completedAt"],
        }));
    }
}

/// A bot's chat over three days: what its owner says, what its automations
/// asked, runs that found nothing, and work another thread handed it.
pub fn bot_snapshot(mut snapshot: Value, now: i64) -> Value {
    let projection = &mut snapshot["projection"];
    let id = projection["thread"]["id"]
        .as_str()
        .expect("a thread")
        .to_owned();
    let mut thread = Thread {
        id: &id,
        provider_thread: projection["providerThreads"][0]["id"].clone(),
        selection: projection["thread"]["modelSelection"].clone(),
        now,
        ordinal: 0,
        runs: vec![],
        messages: vec![],
        items: vec![],
        requests: vec![],
        checkpoints: vec![],
    };
    const DAY: i64 = 86_400;
    let asks = |thread: &mut Thread<'_>, ago: i64, reply: &str| {
        thread.turn(
            "Look for new releases of what we depend on, and say what is worth taking.",
            json!([]),
            ago,
            Some(ago - 40),
        );
        thread.messages.last_mut().expect("a message")["scheduledTaskId"] = json!(BOT_TASK);
        thread.command("cargo outdated", "3 behind", 0);
        thread.reply(reply, false);
    };
    thread.turn(
        "Tell me every week which of our dependencies have new releases.",
        json!([]),
        3 * DAY,
        Some(3 * DAY - 30),
    );
    thread.reply(
        "I will look every Friday at noon. Shall I count betas too?",
        false,
    );
    for ago in [2 * DAY, 2 * DAY - 7200, DAY] {
        asks(&mut thread, ago, "NO_REPLY");
    }
    asks(
        &mut thread,
        4000,
        "Found **3 new releases** this week:\n\n- `serde` 1.0.230\n- `tokio` 1.49\n- `iced` 0.14, a beta",
    );
    thread.turn("Thanks, skip betas.", json!([]), 1800, Some(1790));
    thread.reply("Noted. I only name stable releases from now on.", false);
    thread.turn(
        "Does iced 0.14 change its text widget?",
        json!([]),
        900,
        Some(880),
    );
    thread.messages.last_mut().expect("a message")["senderThreadId"] = json!("thread:elsewhere");
    thread.reply("Yes: `text` takes a `Content` now.", false);
    asks(&mut thread, 600, "NO_REPLY");
    let last = thread.at(560);
    finish(projection, &thread, BOT_NAME, &last);
    snapshot
}

pub const BOT_NAME: &str = "Andrzej";
const BOT_TASK: &str = "scheduled-task:digest";

/// The bots beside it: one of each state a row can be in.
pub fn bots(thread_id: &str, project_id: &str, now: i64) -> Value {
    let at = domovoi_core::app::iso_from_millis(now);
    let bot = |id: &str, name: &str| {
        json!({
            "id": id, "slug": id, "name": name, "modelSelection": { "instanceId": "claude", "model": "claude-opus-5-6" },
            "runtimeMode": "auto-accept-edits", "interactionMode": "default",
            "paused": false, "sidebarOrder": 0, "homePath": format!("/userdata/bots/{id}"), "createdAt": at, "updatedAt": at,
        })
    };
    let mut andrzej = bot("andrzej", BOT_NAME);
    andrzej["homeThreadId"] = json!(thread_id);
    andrzej["projectId"] = json!(project_id);
    let mut paused = bot(
        "writer",
        "Release notes writer for every one of our products",
    );
    paused["paused"] = json!(true);
    json!({ "bots": [andrzej, bot("maintainer", "Maintainer"), paused, bot("watcher", "CI watcher"), bot("new", "Scout")] })
}

/// What Andrzej's own page is made of, by the request each part answers.
pub fn bot_page(now: i64) -> [(&'static str, Value); 7] {
    let at = |ms: i64| json!(domovoi_core::app::iso_from_millis(now + ms));
    const HOUR: i64 = 3_600_000;
    let state = |summary: &str, failed: Value| json!({ "lastRunAt": at(-9 * HOUR), "lastOkAt": at(-9 * HOUR), "lastError": failed, "failures": 0, "lastSummary": summary, "revision": null, "nextRunAt": at(15 * HOUR) });
    [
        (
            "soul",
            json!({ "content": "You keep an eye on what we depend on.\n\n- Name **stable** releases only.\n- One line each." }),
        ),
        (
            "memory",
            json!({ "content": "- Skip betas.\n- `serde` updates are always wanted.", "linesOver": 0 }),
        ),
        ("history", json!({ "revisions": [] })),
        (
            "items",
            json!({ "items": [{
            "id": "item-7", "botId": "andrzej", "number": 7, "title": "Move to tokio 1.49", "status": "working",
            "description": "", "doneMeans": "The tests pass", "threadId": null, "snoozedUntil": null,
            "ask": "", "options": [], "note": "Two crates still pin 1.47", "unseen": false,
            "createdAt": at(-30 * HOUR), "lastActivityAt": at(-2 * HOUR),
        }] }),
        ),
        (
            "loops",
            json!({
                "tidyUp": { "on": true, "at": "03:00", "timeZone": "Europe/Warsaw", "ownModel": false },
                "tidyUpState": state("Merged two notes about betas", Value::Null),
                "lookAround": { "on": false, "every": "mornings", "weekdaysOnly": true, "focus": "", "ownModel": false },
                "lookAroundState": { "lastRunAt": null, "lastOkAt": null, "lastError": null, "failures": 0, "lastSummary": null, "revision": null },
            }),
        ),
        (
            "past",
            json!({ "threads": [{
            "threadId": "thread:digest-1", "title": "Weekly digest", "chat": false, "status": "idle",
            "said": "2 new releases this week", "archived": false, "updatedAt": at(-7 * 24 * HOUR),
        }] }),
        ),
        (
            "templates",
            json!({ "templates": [
            { "id": "digest", "name": "Dependency digest", "summary": "Tells you which dependencies have new releases.", "soul": "You watch dependencies.",
              "category": "Code", "sample": "3 new releases: serde, tokio, iced.", "opening": "Which project should I watch?", "needs": "A project", "automation": "Fridays at 12:00" },
            { "id": "notes", "name": "Note keeper", "summary": "Keeps what you tell it and finds it again.", "soul": "You keep notes.", "category": "Everyday" },
        ] }),
        ),
    ]
}

/// The chat of a bot that was just made, waiting for its first words.
pub fn bot_first_run(mut snapshot: Value, now: i64) -> Value {
    let projection = &mut snapshot["projection"];
    let id = projection["thread"]["id"]
        .as_str()
        .expect("a thread")
        .to_owned();
    let empty = Thread {
        id: &id,
        provider_thread: Value::Null,
        selection: Value::Null,
        now,
        ordinal: 0,
        runs: vec![],
        messages: vec![],
        items: vec![],
        requests: vec![],
        checkpoints: vec![],
    };
    let last = empty.at(5);
    finish(projection, &empty, "Scout", &last);
    snapshot
}

/// What one of them asks its owner.
pub fn bot_inbox(now: i64) -> Value {
    let at = domovoi_core::app::iso_from_millis(now);
    json!({ "openSuggestions": 0, "items": [{
        "id": "item-1", "botId": "maintainer", "number": 1, "title": "Triage new issues", "status": "needs_you",
        "description": "", "doneMeans": "", "threadId": null, "snoozedUntil": null,
        "ask": "Which repository should I watch?", "options": ["domovoi", "raven"], "note": "", "unseen": true,
        "createdAt": at, "lastActivityAt": at,
    }] })
}

/// Andrzej's digest, which runs next Friday, and one that failed.
pub fn bot_tasks(mut task: Value, now: i64) -> Value {
    let at = |ms: i64| json!(domovoi_core::app::iso_from_millis(now + ms));
    task["title"] = json!("Weekly digest");
    task["enabled"] = json!(true);
    task["threadId"] = Value::Null;
    let mut failed = task.clone();
    task["id"] = json!(BOT_TASK);
    task["botId"] = json!("andrzej");
    task["nextRunAt"] = at(3 * 86_400_000);
    task["lastRunStatus"] = json!("succeeded");
    failed["id"] = json!("scheduled-task:ci");
    failed["title"] = json!("Check the builds");
    failed["botId"] = json!("watcher");
    failed["nextRunAt"] = at(3_600_000);
    failed["lastRunAt"] = at(-600_000);
    failed["lastRunStatus"] = json!("failed");
    json!([task, failed])
}

/// The finished conversation, or with `working` one more turn that runs, in the
/// place of the recorded thread in `snapshot`.
pub fn snapshot(mut snapshot: Value, now: i64, working: bool) -> Value {
    let projection = &mut snapshot["projection"];
    let id = projection["thread"]["id"]
        .as_str()
        .expect("a thread")
        .to_owned();
    let mut thread = Thread {
        id: &id,
        provider_thread: projection["providerThreads"][0]["id"].clone(),
        selection: projection["thread"]["modelSelection"].clone(),
        now,
        ordinal: 0,
        runs: vec![],
        messages: vec![],
        items: vec![],
        requests: vec![],
        checkpoints: vec![],
    };

    thread.turn(LONG, json!([]), 900, Some(812));
    thread.item(
        "reasoning",
        "completed",
        json!({ "text": "The heights come from two places.", "streaming": false }),
    );
    thread.reply(
        "I'll read the row code first, starting with `present.rs`.",
        false,
    );
    thread.command(
        "rg -n height apps/domovoi-core/src",
        "present.rs:12: height",
        0,
    );
    thread.command(
        "sed -n '1,40p' apps/domovoi-core/src/present.rs",
        "fn height()",
        0,
    );
    thread.reply(
        "The table is measured without its header. Fixing that, then a test.",
        false,
    );
    thread.item(
        "file_change",
        "completed",
        json!({ "fileName": "present.rs", "changes": [{ "path": "present.rs", "operation": "update" }], "oldStr": "rows\n", "newStr": "rows + 1\n" }),
    );
    thread.command(
        "cargo test -p domovoi_core table",
        "test table_height ... FAILED",
        101,
    );
    thread.command(
        "cargo test -p domovoi_core table",
        "test table_height ... ok",
        0,
    );
    thread.reply(PROSE, false);
    thread.checkpoint(json!([
        { "path": "apps/domovoi-core/src/present.rs", "kind": "modified", "additions": 12, "deletions": 3 },
        { "path": "apps/domovoi-core/tests/table.rs", "kind": "added", "additions": 40, "deletions": 0 },
    ]));

    thread.turn(
        "And with a table?",
        json!([{ "type": "image", "id": "picture", "name": "table.png", "mimeType": "image/png", "sizeBytes": 20480 }]),
        700,
        Some(684),
    );
    thread.reply(BLOCKS, false);

    thread.turn("Publish it.", json!([]), 600, Some(590));
    thread.item(
        "error",
        "failed",
        json!({ "failure": { "class": "provider_error", "message": "The provider closed the connection. Try again.", "code": null, "retryable": true } }),
    );

    if working {
        thread.turn("Try again, and run every test first.", json!([]), 75, None);
        thread.command("just parity", "every client up to date", 0);
        thread.item(
            "command_execution",
            "running",
            json!({ "input": "cargo test --workspace", "output": "running 412 tests\n" }),
        );
        thread.item(
            "approval_request",
            "waiting",
            json!({ "requestId": "approve", "requestKind": "command", "prompt": "git push origin main" }),
        );
        let at = thread.at(5);
        thread.requests.push(json!({
            "id": "approve", "nodeId": "root", "providerTurnId": null, "nativeRequestRef": null, "kind": "command", "status": "pending",
            "responseCapability": { "type": "message" }, "createdAt": at, "resolvedAt": null,
        }));
        thread.reply(
            "The checks run now. While they do, the change is ready to be",
            true,
        );
    }

    let last = thread.at(if working { 0 } else { 590 });
    finish(projection, &thread, TITLE, &last);
    snapshot
}

/// How many steps [`replay`] has.
pub const REPLAY_STEPS: usize = 18;
/// The step at which the person sends a message: nothing new from the server,
/// the client sends it. The steps after are the server's answer.
pub const REPLAY_SEND: usize = 14;

/// A long thread whose last turns happen a piece at a time, up to `step`: what
/// a transcript must follow without moving the reader
/// (`tools/apple/transcript-check.sh`).
///
/// `sent` is the id the client gave the message it sent.
pub fn replay(mut snapshot: Value, now: i64, step: usize, sent: Option<&str>) -> Value {
    let projection = &mut snapshot["projection"];
    let id = projection["thread"]["id"]
        .as_str()
        .expect("a thread")
        .to_owned();
    let mut thread = Thread {
        id: &id,
        provider_thread: projection["providerThreads"][0]["id"].clone(),
        selection: projection["thread"]["modelSelection"].clone(),
        now,
        ordinal: 0,
        runs: vec![],
        messages: vec![],
        items: vec![],
        requests: vec![],
        checkpoints: vec![],
    };

    // Some 2,000 rows: a table that long works out its rows' places lazily, and
    // a fault in how it is answered only shows there.
    const HISTORY: i64 = 400;
    for n in 0..HISTORY {
        let began = 100 + (HISTORY - n) * 50;
        thread.turn(
            &format!("Question {n}: which height is wrong?"),
            json!([]),
            began,
            Some(began - 40),
        );
        thread.command("rg -n height src", "present.rs:12: height", 0);
        thread.command("sed -n '1,40p' src/present.rs", "fn height()", 0);
        thread.command("cargo test -p domovoi_core table", "ok", 0);
        thread.reply(if n % 3 == 2 { BLOCKS } else { PROSE }, false);
    }

    // The turn that happens: it ends at step 10.
    let done = step >= 10;
    thread.turn(
        "Now fix it and run the tests.",
        json!([]),
        100,
        done.then_some(40),
    );
    if step >= 1 {
        thread.item(
            "reasoning",
            if step == 1 { "running" } else { "completed" },
            json!({ "text": "The heights come from two places.", "streaming": step == 1 }),
        );
    }
    if step >= 2 {
        thread.reply("I'll look at the row code first.", step == 2);
    }
    for (at, command) in [
        (3, "rg -n measureHeight"),
        (4, "sed -n '40,90p' src/present.rs"),
        (5, "cargo test -p domovoi_core"),
    ] {
        if step == at {
            thread.item(
                "command_execution",
                "running",
                json!({ "input": command, "output": "running 12 tests\n" }),
            );
        } else if step > at {
            thread.command(command, "running 12 tests\ntest height ... ok", 0);
        }
    }
    if step >= 6 {
        let paragraph = "The table is measured without its header, so every thread with a table is short by one line. I fixed the measure and added a test for it.";
        let list = "\n\n- The header is measured with the body\n- A test fails without the fix\n- Nothing else about tables changes";
        let text = match step {
            6 => paragraph.to_owned(),
            7 => format!("{paragraph}{list}"),
            8 => format!("{paragraph}{list}\n\n{BLOCKS}"),
            _ => format!("{paragraph}{list}\n\n{BLOCKS}\n\n{PROSE}"),
        };
        thread.reply(&text, !done);
    }
    if done {
        thread.checkpoint(json!([
            { "path": "src/present.rs", "kind": "modified", "additions": 12, "deletions": 3 },
        ]));
    }
    // The next message folds the turn above.
    if step >= 11 {
        thread.turn(
            "And on the phone?",
            json!([]),
            20,
            (step >= 13).then_some(10),
        );
    }
    if step >= 12 {
        thread.reply("The phone measures the same header.", step == 12);
    }
    // The server's copy of what was sent, and the reply to it: short, then
    // longer than any view.
    if step > REPLAY_SEND {
        let sent = sent.expect("the id of the message sent");
        thread.turn_for(sent, "Once more, please.", json!([]), 5, None);
        if step >= 16 {
            let text = match step {
                16 => "Running it again now.".to_owned(),
                _ => format!("Running it again now.\n\n{PROSE}\n\n{BLOCKS}\n\n{PROSE}"),
            };
            thread.reply(&text, true);
        }
    }

    let last = thread.at(0);
    finish(projection, &thread, TITLE, &last);
    snapshot
}

fn finish(projection: &mut Value, thread: &Thread<'_>, title: &str, last: &str) {
    projection["runs"] = json!(thread.runs);
    projection["messages"] = json!(thread.messages);
    projection["turnItems"] = json!(thread.items);
    projection["checkpoints"] = json!(thread.checkpoints);
    projection["runtimeRequests"] = json!(thread.requests);
    for kind in [
        "attempts",
        "nodes",
        "subagents",
        "providerTurns",
        "plans",
        "checkpointScopes",
        "contextHandoffs",
        "contextTransfers",
    ] {
        projection[kind] = json!([]);
    }
    projection["thread"]["title"] = json!(title);
    projection["thread"]["updatedAt"] = json!(last);
    projection["updatedAt"] = json!(last);
}
