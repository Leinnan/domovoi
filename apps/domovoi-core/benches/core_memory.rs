//! Requested heap bytes in a headless client, excluding allocator and OS overhead.
use crux_core::App;
use crux_core::bridge::{BincodeFfiFormat, FfiFormat};
use domovoi_core::{DomovoiApp, Event, Model, delta::FfiApp, rpc::Route, socket::SocketEvent};
use serde_json::json;

#[path = "support/thread_fixture.rs"]
mod thread_fixture;
use thread_fixture::*;

const SIZES: [usize; 3] = [100, 500, 2000];

/// `FfiApp::view` (the delta against the last view) and its encoding: what
/// one render costs the core and the FFI since view deltas.
fn render_delta(app: &FfiApp, model: &Model) -> usize {
    let mut out = Vec::new();
    BincodeFfiFormat::serialize(&mut out, &app.view(model)).expect("view delta serializes");
    out.len()
}

// The memory scenarios run before divan starts and are single-threaded.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct CountingAllocator;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

impl CountingAllocator {
    fn add(bytes: usize) {
        let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
        PEAK.fetch_max(live, Relaxed);
    }
}

// Each operation forwards the pointer and layout unchanged to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            Self::add(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(ptr, layout, size) };
        if !ptr.is_null() {
            if size > layout.size() {
                Self::add(size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - size, Relaxed);
            }
        }
        ptr
    }
}

fn memory_measure(case: &str, action: impl FnOnce()) {
    let before = LIVE.load(Relaxed);
    PEAK.store(before, Relaxed);
    action();
    let retained = LIVE.load(Relaxed);
    let live = retained as i64 - before as i64;
    let peak = PEAK.load(Relaxed) - before;
    eprintln!("PERF mem.core.{case}.live {retained} bytes");
    eprintln!("PERF mem.core.{case}.live_delta {live} bytes");
    eprintln!("PERF mem.core.{case}.peak_above_start {peak} bytes");
}

fn released(case: &str, owner: &str, drop_owner: impl FnOnce()) {
    let before = LIVE.load(Relaxed);
    drop_owner();
    eprintln!(
        "PERF mem.core.{case}.{owner} {} bytes",
        before - LIVE.load(Relaxed)
    );
}

fn memory_owners(case: &str, app: FfiApp, mut model: Model) {
    // Shared allocations are attributed to the last owner that releases them.
    released(case, "sent", || drop(app));
    released(case, "item_cache", || {
        drop(std::mem::take(
            model.transcript_cache.item_cache.get_mut().unwrap(),
        ));
    });
    released(case, "thread", || drop(model.thread.take()));
    released(case, "recent_threads", || {
        drop(std::mem::take(&mut model.transcript_cache.recent_threads))
    });
}

fn main() {
    for n in SIZES {
        let (mut model, request) = connected_thread(4);
        model.thread = None;
        let app = FfiApp::default();
        render_delta(&app, &model);
        let frame = chunk(
            &request,
            &[json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection(n) })],
        );
        memory_measure(&format!("open.{n}"), || {
            feed(&mut model, frame);
            render_delta(&app, &model);
        });
        assert_eq!(model.thread.as_ref().unwrap().turn_items.len(), n);
        if n == 2000 {
            memory_measure("stream_20k", || {
                feed(&mut model, first_flush_frame(&request, n, ""));
                render_delta(&app, &model);
                for k in 1..=20_000usize.div_ceil(ADDED.len()) {
                    feed(
                        &mut model,
                        flush_frame(&request, (k - 1) * ADDED.len(), k as u64),
                    );
                    render_delta(&app, &model);
                }
            });
            let sequence = model.thread_sequence;
            memory_measure("reconnect", || {
                for event in [
                    SocketEvent::Closed {
                        reason: "lost".into(),
                    },
                    SocketEvent::Opened,
                ] {
                    let attempt = model.attempt;
                    let mut command =
                        DomovoiApp.update(Event::Socket { attempt, event }, &mut model);
                    command.effects().for_each(drop);
                    render_delta(&app, &model);
                }
                let resumed = model
                    .rpc
                    .id_of(&Route::Thread("t1".into()))
                    .expect("resumed thread");
                feed(
                    &mut model,
                    chunk(&resumed, &[json!({ "kind": "synchronized" })]),
                );
                render_delta(&app, &model);
                assert_eq!(model.thread_sequence, sequence);
            });
        }
        memory_owners(&format!("open.{n}"), app, model);
    }
    for surface in ["mobile", "desktop"] {
        let n = 500;
        let (mut model, request) = connected_thread(4);
        model.surface = surface.into();
        let app = FfiApp::default();
        let snapshot =
            json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection(n) });
        feed(&mut model, chunk(&request, &[snapshot.clone()]));
        render_delta(&app, &model);
        let frames: Vec<_> = (0..10)
            .map(|i| {
                let id = format!("s{i}");
                let value = snapshot.to_string().replace("\"t1\"", &format!("\"{id}\""));
                (id, value)
            })
            .collect();
        let case = format!("switch_10.{surface}");
        memory_measure(&case, || {
            for (id, snapshot) in &frames {
                let mut command = DomovoiApp.update(
                    Event::SelectThread {
                        thread_id: id.clone(),
                    },
                    &mut model,
                );
                command.effects().for_each(drop);
                let request = model
                    .rpc
                    .id_of(&Route::Thread(id.clone().into()))
                    .expect("open thread");
                feed(
                    &mut model,
                    format!(r#"{{"_tag":"Chunk","requestId":"{request}","values":[{snapshot}]}}"#),
                );
                render_delta(&app, &model);
                assert_eq!(model.thread.as_ref().unwrap().turn_items.len(), n);
            }
        });
        memory_owners(&case, app, model);
    }
}
