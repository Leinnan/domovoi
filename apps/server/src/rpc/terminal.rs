//! Terminal RPCs backed by `crate::terminal::Terminals`.

use super::Never;
use crate::state::ConnCtx;
use crate::terminal::{Failure, Grid, HOST_SCOPE, InteractiveViewer, Opening, Resume, Terminals};
use domovoi_model::typed::{HostTerminal, TerminalAttachEvent, TerminalMetadataEvent};
use domovoi_rpc::Router;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenInput {
    thread_id: String,
    terminal_id: String,
    cwd: String,
    cols: Option<u16>,
    rows: Option<u16>,
    #[serde(default)]
    env: HashMap<String, String>,
    #[serde(default)]
    resume: Option<Resume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObserveInput {
    thread_id: String,
    terminal_id: String,
    #[serde(default)]
    resume: Option<Resume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostObserveInput {
    terminal_id: String,
    #[serde(default)]
    resume: Option<Resume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalRef {
    thread_id: String,
    terminal_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteInput {
    thread_id: String,
    terminal_id: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeInput {
    thread_id: String,
    terminal_id: String,
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReopenInput {
    thread_id: String,
    terminal_id: String,
    new_terminal_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameInput {
    thread_id: String,
    terminal_id: String,
    label: String,
}

/// `domovoi.terminals.attach`: an interactive attach to a terminal that
/// exists. Unlike `terminal.attach` it never starts one, so a reconnect
/// cannot bring a closed or replaced shell back to life.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttachExistingInput {
    thread_id: String,
    terminal_id: String,
    cols: Option<u16>,
    rows: Option<u16>,
    #[serde(default)]
    resume: Option<Resume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostCreateInput {
    name: Option<String>,
    cwd: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostAttachInput {
    terminal_id: String,
    cols: Option<u16>,
    rows: Option<u16>,
    #[serde(default)]
    resume: Option<Resume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostRef {
    terminal_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostWriteInput {
    terminal_id: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostResizeInput {
    terminal_id: String,
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostRenameInput {
    terminal_id: String,
    label: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalActionError {
    message: String,
}

fn lookup_error(thread_id: &str, terminal_id: &str) -> Failure {
    Failure::SessionLookup {
        thread_id: thread_id.to_owned(),
        terminal_id: terminal_id.to_owned(),
    }
}

/// Why the terminal `input` names did not open.
fn open_error(input: &OpenInput, e: crate::terminal::TerminalError) -> Failure {
    Failure::Cwd {
        thread_id: input.thread_id.clone(),
        terminal_id: input.terminal_id.clone(),
        cwd: input.cwd.clone(),
        reason: e.0,
    }
}

/// The terminal as it is (or what a client that resumes missed), then what
/// happens to it after that, until it is closed.
fn follow(
    terminals: Terminals,
    Opening {
        key,
        events,
        mut after,
        receiver: mut rx,
    }: Opening,
    viewer: Option<InteractiveViewer>,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    async_stream::stream! {
        let _viewer = viewer;
        for event in events {
            yield Ok(event);
        }
        loop {
            match rx.recv().await {
                Ok(ev) if ev.sequence().unwrap_or(0) <= after => {}
                Ok(ev) => {
                    let closed = matches!(ev, TerminalAttachEvent::Closed { .. });
                    yield Ok(ev);
                    if closed { return; }
                }
                Err(RecvError::Lagged(_)) => {
                    let Some((snapshot, receiver)) = terminals.recover(&key, &rx) else { return };
                    after = snapshot.sequence.unwrap_or(0);
                    rx = receiver;
                    yield Ok(TerminalAttachEvent::Snapshot { snapshot: Box::new(snapshot) });
                }
                Err(RecvError::Closed) => return,
            }
        }
    }
    .boxed()
}

/// The stream `open` gives, opened when the stream is first read and not before.
fn once_read<T: Send + 'static>(
    open: impl FnOnce() -> BoxStream<'static, T> + Send + 'static,
) -> BoxStream<'static, T> {
    futures::stream::once(async move { open() })
        .flatten()
        .boxed()
}

fn attach(
    ctx: Arc<ConnCtx>,
    input: OpenInput,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    let terminals = ctx.state.terminals.clone();
    futures::stream::once(async move {
        let _lock = ctx.state.orchestrator.lock_thread(&input.thread_id).await;
        if handoff_locked(&ctx, &input.thread_id) {
            return futures::stream::iter([Err(open_error(
                &input,
                crate::terminal::TerminalError(
                    "This thread is read-only while moving or after it has moved.".into(),
                ),
            ))])
            .boxed();
        }
        let attached = Grid::new(input.cols, input.rows).and_then(|grid| {
            let attachment = terminals.open_sized(
                &input.thread_id,
                &input.terminal_id,
                &input.cwd,
                &input.env,
                grid,
            )?;
            let key = (attachment.0.thread_id, attachment.0.terminal_id);
            terminals.attach_viewer(
                key,
                Some(&attachment.1),
                ctx.connection_id,
                grid,
                input.resume.as_ref(),
            )
        });
        match attached {
            Ok((opening, viewer)) => follow(terminals, opening, Some(viewer)),
            Err(e) => futures::stream::iter([Err(open_error(&input, e))]).boxed(),
        }
    })
    .flatten()
    .boxed()
}

/// `terminal.observe`: a running terminal's snapshot and output, read-only.
fn observe(
    ctx: Arc<ConnCtx>,
    input: ObserveInput,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    let terminals = ctx.state.terminals.clone();
    once_read(move || {
        match terminals.watch(&input.thread_id, &input.terminal_id, input.resume.as_ref()) {
            Some(opening) => follow(terminals, opening, None),
            None => {
                futures::stream::iter([Err(lookup_error(&input.thread_id, &input.terminal_id))])
                    .boxed()
            }
        }
    })
}

/// `domovoi.terminals.attach`: a viewer of a thread terminal that exists,
/// with input and resize rights. Never starts one.
fn attach_existing(
    ctx: Arc<ConnCtx>,
    input: AttachExistingInput,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    let terminals = ctx.state.terminals.clone();
    futures::stream::once(async move {
        let _lock = ctx.state.orchestrator.lock_thread(&input.thread_id).await;
        if handoff_locked(&ctx, &input.thread_id) {
            return futures::stream::iter([Err(Failure::SessionLookup {
                thread_id: input.thread_id.clone(),
                terminal_id: input.terminal_id.clone(),
            })])
            .boxed();
        }
        let attached = Grid::new(input.cols, input.rows).and_then(|grid| {
            let key = (input.thread_id.clone(), input.terminal_id.clone());
            terminals.attach_viewer(key, None, ctx.connection_id, grid, input.resume.as_ref())
        });
        match attached {
            Ok((opening, viewer)) => follow(terminals, opening, Some(viewer)),
            Err(_) => futures::stream::iter([Err(Failure::SessionLookup {
                thread_id: input.thread_id,
                terminal_id: input.terminal_id,
            })])
            .boxed(),
        }
    })
    .flatten()
    .boxed()
}

/// `domovoi.terminals.host.catalog`: every terminal of the host, thread
/// terminals and standalone shells alike, as it is and as it changes.
fn host_catalog(ctx: Arc<ConnCtx>) -> BoxStream<'static, Result<Vec<HostTerminal>, Never>> {
    let terminals = ctx.state.terminals.clone();
    async_stream::stream! {
        let mut changes = terminals.details_updates();
        yield Ok(terminals.host_catalog());
        while changes.recv().await != Err(RecvError::Closed) {
            yield Ok(terminals.host_catalog());
        }
    }
    .boxed()
}

/// `domovoi.terminals.host.attach`: a viewer of a standalone shell that
/// exists, with input and resize rights. Never starts one.
fn host_attach(
    ctx: Arc<ConnCtx>,
    input: HostAttachInput,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    let terminals = ctx.state.terminals.clone();
    once_read(move || {
        let attached = Grid::new(input.cols, input.rows).and_then(|grid| {
            terminals.host_attach(
                &input.terminal_id,
                ctx.connection_id,
                grid,
                input.resume.as_ref(),
            )
        });
        match attached {
            Ok((opening, viewer)) => follow(terminals, opening, Some(viewer)),
            Err(_) => futures::stream::iter([Err(host_lookup_error(&input.terminal_id))]).boxed(),
        }
    })
}

/// `domovoi.terminals.host.observe`: a standalone shell's snapshot and
/// output, read-only.
fn host_observe(
    ctx: Arc<ConnCtx>,
    input: HostObserveInput,
) -> BoxStream<'static, Result<TerminalAttachEvent, Failure>> {
    let terminals = ctx.state.terminals.clone();
    once_read(move || {
        match terminals.watch(HOST_SCOPE, &input.terminal_id, input.resume.as_ref()) {
            Some(opening) => follow(terminals, opening, None),
            None => futures::stream::iter([Err(host_lookup_error(&input.terminal_id))]).boxed(),
        }
    })
}

fn host_lookup_error(terminal_id: &str) -> Failure {
    Failure::SessionLookup {
        thread_id: String::new(),
        terminal_id: terminal_id.to_owned(),
    }
}

fn metadata(ctx: Arc<ConnCtx>) -> BoxStream<'static, Result<TerminalMetadataEvent, Never>> {
    let terminals = ctx.state.terminals.clone();
    async_stream::stream! {
        let mut rx = terminals.metadata_updates();
        yield Ok(TerminalMetadataEvent::Snapshot { terminals: terminals.summaries() });
        loop {
            match rx.recv().await {
                Ok(ev) => yield Ok(ev),
                Err(RecvError::Lagged(_)) => yield Ok(TerminalMetadataEvent::Snapshot { terminals: terminals.summaries() }),
                Err(RecvError::Closed) => return,
            }
        }
    }
    .boxed()
}

fn details(
    ctx: Arc<ConnCtx>,
) -> BoxStream<'static, Result<Vec<crate::terminal::TerminalDetail>, Never>> {
    let terminals = ctx.state.terminals.clone();
    async_stream::stream! {
        let mut changes = terminals.details_updates();
        yield Ok(terminals.details());
        while changes.recv().await != Err(RecvError::Closed) {
            yield Ok(terminals.details());
        }
    }
    .boxed()
}

fn handoff_locked(ctx: &ConnCtx, thread_id: &str) -> bool {
    ctx.state
        .store
        .app_thread(thread_id)
        .ok()
        .flatten()
        .and_then(|thread| thread.machine_handoff)
        .is_some_and(|handoff| handoff.locked())
}

/// `domovoi.claude.continueInTerminal`'s input and answer.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContinueInput {
    thread_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Continued {
    terminal_id: String,
}

/// Why a thread does not go on in a terminal.
#[derive(Debug, thiserror::Error, Serialize)]
#[error("{message}")]
#[serde(tag = "_tag", rename = "ServerError")]
struct NotContinued {
    message: String,
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary(
        "terminal.open",
        |ctx: Arc<ConnCtx>, i: OpenInput| async move {
            let _lock = ctx.state.orchestrator.lock_thread(&i.thread_id).await;
            if handoff_locked(&ctx, &i.thread_id) {
                return Err(open_error(
                    &i,
                    crate::terminal::TerminalError(
                        "This thread is read-only while moving or after it has moved.".into(),
                    ),
                ));
            }
            Grid::new(i.cols, i.rows)
                .and_then(|grid| {
                    ctx.state.terminals.open_sized(
                        &i.thread_id,
                        &i.terminal_id,
                        &i.cwd,
                        &i.env,
                        grid,
                    )
                })
                .map(|(snapshot, _)| snapshot)
                .map_err(|e| open_error(&i, e))
        },
    )
    .stream("terminal.attach", attach)
    .stream("terminal.observe", observe)
    .stream("domovoi.terminals.attach", attach_existing)
    .unary(
        "domovoi.claude.continueInTerminal",
        |ctx: Arc<ConnCtx>, input: ContinueInput| async move {
            crate::claude_acp::terminal::open(&ctx.state, &input.thread_id)
                .await
                .map(|terminal_id| Continued { terminal_id })
                .map_err(|message| NotContinued { message })
        },
    )
    .stream("domovoi.terminals.host.catalog", |ctx, _: IgnoredAny| {
        host_catalog(ctx)
    })
    .stream("domovoi.terminals.host.attach", host_attach)
    .stream("domovoi.terminals.host.observe", host_observe)
    .unary(
        "domovoi.terminals.host.create",
        |ctx: Arc<ConnCtx>, input: HostCreateInput| async move {
            Grid::new(input.cols, input.rows)
                .and_then(|grid| {
                    ctx.state.terminals.host_create(
                        input.name.as_deref(),
                        input.cwd.as_deref(),
                        grid,
                    )
                })
                .map_err(|error| Failure::Cwd {
                    thread_id: String::new(),
                    terminal_id: String::new(),
                    cwd: input.cwd.clone().unwrap_or_default(),
                    reason: error.0,
                })
        },
    )
    .unary(
        "domovoi.terminals.host.write",
        |ctx: Arc<ConnCtx>, input: HostWriteInput| async move {
            ctx.state
                .terminals
                .host_write(&input.terminal_id, &input.data)
                .map_err(|_| host_lookup_error(&input.terminal_id))
        },
    )
    .unary(
        "domovoi.terminals.host.resize",
        |ctx: Arc<ConnCtx>, input: HostResizeInput| async move {
            ctx.state
                .terminals
                .host_resize(
                    &input.terminal_id,
                    input.cols,
                    input.rows,
                    Some(ctx.connection_id),
                )
                .map_err(|_| host_lookup_error(&input.terminal_id))
        },
    )
    .unary(
        "domovoi.terminals.host.rename",
        |ctx: Arc<ConnCtx>, input: HostRenameInput| async move {
            ctx.state
                .terminals
                .host_rename(&input.terminal_id, &input.label)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .unary(
        "domovoi.terminals.host.stop",
        |ctx: Arc<ConnCtx>, input: HostRef| async move {
            ctx.state
                .terminals
                .host_stop(&input.terminal_id)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .unary(
        "domovoi.terminals.host.remove",
        |ctx: Arc<ConnCtx>, input: HostRef| async move {
            ctx.state
                .terminals
                .host_remove(&input.terminal_id)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .unary(
        "domovoi.terminals.host.reopen",
        |ctx: Arc<ConnCtx>, input: HostRef| async move {
            ctx.state
                .terminals
                .host_reopen(&input.terminal_id)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .unary(
        "domovoi.terminals.reopen",
        |ctx: Arc<ConnCtx>, input: ReopenInput| async move {
            let _lock = ctx.state.orchestrator.lock_thread(&input.thread_id).await;
            if handoff_locked(&ctx, &input.thread_id) {
                return Err(TerminalActionError {
                    message: "This thread is read-only while moving or after it has moved.".into(),
                });
            }
            ctx.state
                .terminals
                .reopen(&input.thread_id, &input.terminal_id, &input.new_terminal_id)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .unary(
        "domovoi.terminals.rename",
        |ctx: Arc<ConnCtx>, input: RenameInput| async move {
            ctx.state
                .terminals
                .rename(&input.thread_id, &input.terminal_id, &input.label)
                .map_err(|error| TerminalActionError { message: error.0 })
        },
    )
    .stream("domovoi.terminals.subscribe", |ctx, _: IgnoredAny| {
        details(ctx)
    })
    .stream("subscribeTerminalMetadata", |ctx, _: IgnoredAny| {
        metadata(ctx)
    })
    // Writes and resizes run in the handler's synchronous part, which the
    // connection calls in arrival order; inside the spawned future, two writes
    // (a paste, then Enter) could reach the PTY reordered.
    .unary("terminal.write", |ctx: Arc<ConnCtx>, i: WriteInput| {
        let r = if handoff_locked(&ctx, &i.thread_id) {
            Err(lookup_error(&i.thread_id, &i.terminal_id))
        } else {
            ctx.state
                .terminals
                .write(&i.thread_id, &i.terminal_id, &i.data)
                .map_err(|_| lookup_error(&i.thread_id, &i.terminal_id))
        };
        async move { r }
    })
    .unary("terminal.resize", |ctx: Arc<ConnCtx>, i: ResizeInput| {
        let r = ctx
            .state
            .terminals
            .resize_viewer(
                &i.thread_id,
                &i.terminal_id,
                i.cols,
                i.rows,
                Some(ctx.connection_id),
            )
            .map_err(|_| lookup_error(&i.thread_id, &i.terminal_id));
        async move { r }
    })
    .unary(
        "terminal.clear",
        |ctx: Arc<ConnCtx>, i: TerminalRef| async move {
            ctx.state
                .terminals
                .clear(&i.thread_id, &i.terminal_id)
                .map_err(|_| lookup_error(&i.thread_id, &i.terminal_id))
        },
    )
    .unary(
        "terminal.close",
        |ctx: Arc<ConnCtx>, i: TerminalRef| async move {
            ctx.state
                .terminals
                .close(&i.thread_id, &i.terminal_id)
                .map_err(|_| lookup_error(&i.thread_id, &i.terminal_id))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lag_recovers_with_a_new_snapshot_and_does_not_follow_a_replacement() {
        let terminals = Terminals::default();
        let dir = std::env::temp_dir();
        let open = || {
            terminals
                .open("thread", "terminal", dir.to_str().unwrap(), &HashMap::new())
                .unwrap();
            terminals.watch("thread", "terminal", None).unwrap()
        };
        let mut stream = follow(terminals.clone(), open(), None);
        let Some(Ok(TerminalAttachEvent::Snapshot { snapshot })) = stream.next().await else {
            panic!("expected first snapshot");
        };
        // Generate enough ordered events to overrun the broadcast window
        // without relying on how a PTY splits writes into chunks.
        for _ in 0..1100 {
            terminals.clear("thread", "terminal").unwrap();
        }
        let Some(Ok(TerminalAttachEvent::Snapshot {
            snapshot: recovered,
        })) = stream.next().await
        else {
            panic!("expected replacement snapshot");
        };
        assert!(recovered.sequence > snapshot.sequence);
        terminals.clear("thread", "terminal").unwrap();
        let event = stream.next().await.unwrap().unwrap();
        assert!(event.sequence() > recovered.sequence);
        for _ in 0..1100 {
            terminals.clear("thread", "terminal").unwrap();
        }
        terminals.close("thread", "terminal").unwrap();
        let _replacement = open();
        assert!(stream.next().await.is_none());
        terminals.shutdown();
    }
}
