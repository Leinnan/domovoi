//! What a shell pays per render: `view()` plus the bincode encoding that
//! `CoreFfi::view` sends across FFI, on threads of 100, 500 and 2000 items
//! (markdown, a long command output and an edit per turn, as in
//! `tests/client_replay.rs`), cold and per streamed token.
//!
//! `socket_token` is the whole client cost of one streamed flush as a shell
//! pays it: the socket frame through `DomovoiApp.update` (decode, apply, ack),
//! then `FfiApp::view` and its encoding, on a model booted from the recorded
//! server config (11 providers) with 300 threads in the sidebar.
//!
//! `cargo bench -p domovoi_core --bench view`

use crux_core::App;
use crux_core::bridge::{BincodeFfiFormat, FfiFormat};
use domovoi_core::delta::FfiApp;
use domovoi_core::rpc::Route;
use domovoi_core::{DomovoiApp, Event, Model};
use domovoi_model::typed::DomainEvent;
use serde_json::{Value, json};

#[path = "support/thread_fixture.rs"]
mod thread_fixture;
use thread_fixture::*;

fn last_message_id(items: usize) -> String {
    format!("ma{}", items / 4 - 1)
}

/// `view()` and its bincode encoding: what one render costs the core.
fn render(model: &Model) -> usize {
    let mut out = Vec::new();
    BincodeFfiFormat::serialize(&mut out, &DomovoiApp.view(model)).expect("view model serializes");
    out.len()
}

const SIZES: [usize; 3] = [100, 500, 2000];

/// `FfiApp::view` (the delta against the last view) and its encoding: what
/// one render costs the core and the FFI since view deltas.
fn render_delta(app: &FfiApp, model: &Model) -> usize {
    let mut out = Vec::new();
    BincodeFfiFormat::serialize(&mut out, &app.view(model)).expect("view delta serializes");
    out.len()
}

/// One streamed token's model change.
fn stream_token(model: &mut Model, id: &str, text: &mut String, k: u64) {
    text.push_str("more words ");
    let event = event(
        k,
        "message.updated",
        "2",
        message(id, "assistant", text, true, &format!("2.{k}")),
    );
    model
        .thread
        .as_mut()
        .expect("thread")
        .apply(DomainEvent::from_value(event).expect("the event fits the schema"));
    // Changed by hand, not by an update: the view is built whole.
    model.changes.wide();
}

const SOCKET_SIZES: [usize; 3] = [500, 2000, 10_000];

fn main() {
    {
        let (mut model, request) = connected_thread(2000);
        let app = FfiApp::default();
        let first = render_delta(&app, &model);
        feed(&mut model, first_flush_frame(&request, 2000, ""));
        let _ = render_delta(&app, &model);
        feed(&mut model, flush_frame(&request, 0, 1));
        eprintln!(
            "2000 items, booted: first delta {first} bytes, then {} bytes per streamed flush",
            render_delta(&app, &model)
        );
    }
    for n in SIZES {
        let model = long_thread(n);
        let page = DomovoiApp.view(&model).thread.expect("thread page");
        assert_eq!(page.items.len(), n);
        eprintln!(
            "{n} items: {} bytes cross FFI per render (whole view model)",
            render(&model)
        );
        let (app, mut model) = (FfiApp::default(), model);
        let first = render_delta(&app, &model);
        let mut text = String::new();
        stream_token(&mut model, &last_message_id(n), &mut text, 1);
        eprintln!(
            "{n} items: first delta {first} bytes, then {} bytes per streamed token",
            render_delta(&app, &model)
        );
    }
    for models in [0, 600] {
        let mut model = with_many_models(500, models);
        let app = FfiApp::default();
        let _ = render_delta(&app, &model);
        let _ = DomovoiApp.update(Event::SetDraft { text: "a".into() }, &mut model);
        eprintln!(
            "500 items, {models} more models: {} bytes per composer keystroke",
            render_delta(&app, &model)
        );
    }
    divan::main();
}

/// First render of the thread: every row built.
#[divan::bench(args = SIZES)]
fn cold_render(b: divan::Bencher, n: usize) {
    b.with_inputs(|| long_thread(n))
        .bench_local_refs(|m| render(m));
}

/// `view()` alone with warm row caches (no streaming change).
#[divan::bench(args = SIZES)]
fn warm_view_only(b: divan::Bencher, n: usize) {
    let model = long_thread(n);
    let _ = render(&model);
    b.bench_local(|| DomovoiApp.view(&model).thread.map_or(0, |p| p.items.len()));
}

/// One streamed token into the last message: apply the event, `view()`, encode.
#[divan::bench(args = SIZES)]
fn streaming_token(b: divan::Bencher, n: usize) {
    let mut model = long_thread(n);
    let _ = render(&model);
    let id = last_message_id(n);
    let mut text = String::new();
    let mut k = 0u64;
    b.bench_local(|| {
        k += 1;
        text.push_str("more words ");
        let event = event(
            k,
            "message.updated",
            "2",
            message(&id, "assistant", &text, true, &format!("2.{k}")),
        );
        model
            .thread
            .as_mut()
            .expect("thread")
            .apply(DomainEvent::from_value(event).expect("the event fits the schema"));
        render(&model)
    });
}

/// A change that is not a reply's text growing (here: made by hand):
/// apply the event, `FfiApp::view` (the whole view, compared with the
/// last), encode the delta.
#[divan::bench(args = SIZES)]
fn streaming_token_delta(b: divan::Bencher, n: usize) {
    let mut model = long_thread(n);
    let app = FfiApp::default();
    let _ = render_delta(&app, &model);
    let id = last_message_id(n);
    let mut text = String::new();
    let mut k = 0u64;
    b.bench_local(|| {
        k += 1;
        stream_token(&mut model, &id, &mut text, k);
        render_delta(&app, &model)
    });
}

/// One streamed flush as a shell pays for it: the socket frame through
/// `update` (decode, apply, ack), `FfiApp::view`, the delta's encoding.
/// Building the frame is the server's work and is not timed.
fn socket_flushes(b: divan::Bencher, n: usize, start: &str) {
    let (mut model, request) = connected_thread(n);
    let app = FfiApp::default();
    feed(&mut model, first_flush_frame(&request, n, start));
    let _ = render_delta(&app, &model);
    let mut at = start.len();
    let mut k = 0u64;
    b.with_inputs(|| {
        k += 1;
        let frame = flush_frame(&request, at, k);
        at += ADDED.len();
        frame
    })
    .bench_local_values(|frame| {
        feed(&mut model, frame);
        render_delta(&app, &model)
    });
}

/// A flush early in a reply, by thread length.
#[divan::bench(args = SOCKET_SIZES)]
fn socket_token(b: divan::Bencher, n: usize) {
    socket_flushes(b, n, "");
}

/// A flush 20,000 characters into a reply.
#[divan::bench(args = [2000])]
fn socket_token_long_reply(b: divan::Bencher, n: usize) {
    socket_flushes(b, n, &"more words ".repeat(1818));
}

/// Opening a thread as a shell pays for it: the snapshot's socket frame, as
/// the server writes it for this thread, through `update` (decoded, the
/// thread built from it), `FfiApp::view`, the delta's encoding.
#[divan::bench(args = [500, 2000])]
fn socket_snapshot(b: divan::Bencher, n: usize) {
    let (mut model, request) = connected_thread(n);
    let app = FfiApp::default();
    let _ = render_delta(&app, &model);
    let projection = serde_json::to_value(model.thread.as_ref().expect("thread").projection())
        .expect("a projection is plain data");
    let frame = chunk(
        &request,
        &[json!({ "kind": "snapshot", "snapshotSequence": 3_000_000, "projection": projection })],
    );
    eprintln!(
        "PERF view.socket_snapshot.{n}.frame_bytes {} bytes",
        frame.len()
    );
    b.with_inputs(|| frame.clone()).bench_local_values(|frame| {
        feed(&mut model, frame);
        render_delta(&app, &model)
    });
}

/// Decoding a flush's frame alone (`RpcClient::receive`).
#[divan::bench]
fn receive_flush_frame(b: divan::Bencher) {
    let (mut model, request) = connected_thread(100);
    let frame = flush_frame(&request, 20_000, 1);
    b.bench_local(|| model.rpc.receive(&frame).len());
}

/// `connected_thread(items)` with `models` more models on the first enabled
/// provider (a pi or OpenCode install lists hundreds).
fn with_many_models(items: usize, models: usize) -> Model {
    let (mut model, _) = connected_thread(items);
    let provider = model
        .providers
        .iter_mut()
        .find(|p| p.enabled && !p.models.is_empty())
        .expect("a provider with models");
    let template = provider.models[0].clone();
    for i in 0..models {
        let mut m = template.clone();
        m.slug = format!("vendor/model-{i}");
        m.name = format!("Model {i}");
        m.is_default = None;
        provider.models.push(m);
    }
    model
}

/// One keystroke in the composer with many models listed: `update`, then
/// `FfiApp::view` and the delta's encoding (the composer part carries every
/// model row).
#[divan::bench(args = [0, 600])]
fn composer_keystroke(b: divan::Bencher, models: usize) {
    let mut model = with_many_models(500, models);
    let app = FfiApp::default();
    let _ = render_delta(&app, &model);
    let mut text = String::new();
    b.bench_local(|| {
        text.push('a');
        let _ = DomovoiApp.update(Event::SetDraft { text: text.clone() }, &mut model);
        render_delta(&app, &model)
    });
}

/// A keystroke in the composer, then a streamed flush: the flush should cost
/// what `socket_token` costs, not a whole view (typing reaches the composer only).
#[divan::bench(args = [2000])]
fn keystroke_then_token(b: divan::Bencher, n: usize) {
    let (mut model, request) = connected_thread(n);
    let app = FfiApp::default();
    feed(&mut model, first_flush_frame(&request, n, ""));
    let _ = render_delta(&app, &model);
    let mut at = 0;
    let mut k = 0u64;
    b.with_inputs(|| {
        k += 1;
        let draft = if k % 2 == 0 { "a reply" } else { "a reply." };
        let frame = flush_frame(&request, at, k);
        at += ADDED.len();
        (draft, frame)
    })
    .bench_local_values(|(draft, frame)| {
        let _ = DomovoiApp.update(Event::SetDraft { text: draft.into() }, &mut model);
        feed(&mut model, frame);
        render_delta(&app, &model)
    });
}

/// Opening a thread once its snapshot is in: the snapshot frame through
/// `update`, then the first view of the page. (Fetching it is the network's.)
#[divan::bench(args = [200, 2000])]
fn thread_open_snapshot(b: divan::Bencher, n: usize) {
    let frame_of = |request: &str| {
        chunk(
            request,
            &[json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection(n) })],
        )
    };
    b.with_inputs(|| {
        let (mut model, _) = connected_thread(4);
        model.thread = None;
        let app = FfiApp::default();
        let _ = render_delta(&app, &model);
        let (request, _) = model.rpc.request(
            "orchestration.subscribeThread",
            &json!({ "threadId": "t1" }),
            Route::Thread("t1".into()),
        );
        let frame = frame_of(&request);
        (model, app, frame)
    })
    .bench_local_values(|(mut model, app, frame)| {
        feed(&mut model, frame);
        render_delta(&app, &model)
    });
}

/// The shell stream's first snapshot with 1,000 threads: decode, apply, view.
#[divan::bench]
fn shell_snapshot_apply_1000(b: divan::Bencher) {
    let (_, shell, template) = recorded_boot();
    // The recorded snapshot was sent before the session made its project: the project is in the item after it.
    let projects: Vec<Value> = shell
        .iter()
        .filter(|v| v["kind"] == "project.updated")
        .map(|v| v["project"].clone())
        .collect();
    assert!(!projects.is_empty(), "the recording holds a project");
    let project = projects
        .first()
        .map(|p| p["id"].clone())
        .unwrap_or(Value::Null);
    let threads: Vec<Value> = (0..1000)
        .map(|i| {
            let mut thread = template.clone();
            thread["id"] = json!(format!("s{i}"));
            thread["projectId"] = project.clone();
            thread
        })
        .collect();
    let snapshot = json!({ "kind": "snapshot", "snapshot": { "schemaVersion": 1, "snapshotSequence": 5, "projects": projects, "threads": threads, "archivedThreads": [] } });
    b.with_inputs(|| {
        let (mut model, _) = connected_thread(4);
        let app = FfiApp::default();
        let _ = render_delta(&app, &model);
        let (request, _) =
            model
                .rpc
                .request("orchestration.subscribeShell", &json!({}), Route::Shell);
        let frame = chunk(&request, std::slice::from_ref(&snapshot));
        (model, app, frame)
    })
    .bench_local_values(|(mut model, app, frame)| {
        feed(&mut model, frame);
        assert!(model.threads.len() >= 1000);
        render_delta(&app, &model)
    });
}

/// Opening a thread opened lately: shown from the recent threads with its
/// rows, then the first view of the page, before anything arrives.
#[divan::bench(args = [200, 2000])]
fn thread_open_cached(b: divan::Bencher, n: usize) {
    b.with_inputs(|| {
        let (mut model, request) = connected_thread(n);
        let app = FfiApp::default();
        // Built once, as when it was read; its stream had a snapshot.
        feed(&mut model, chunk(&request, &[json!({ "kind": "snapshot", "snapshotSequence": 7, "projection": projection(n) })]));
        let _ = render_delta(&app, &model);
        // Another thread opened meanwhile.
        let _ = DomovoiApp.update(Event::SelectThread { thread_id: "s0".into() }, &mut model);
        let _ = render_delta(&app, &model);
        (model, app)
    })
    .bench_local_values(|(mut model, app)| {
        let _ = DomovoiApp.update(Event::SelectThread { thread_id: "t1".into() }, &mut model);
        assert!(model.thread.is_some(), "shown at once");
        render_delta(&app, &model)
    });
}
