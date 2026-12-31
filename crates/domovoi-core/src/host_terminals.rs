//! A Terminals workspace for the selected server: every terminal it keeps,
//! the threads' terminals and standalone shells alike, found again after
//! detaching. A shell opened from another device starts in watch mode;
//! an explicit Take Control writes to it. The screens come from the same
//! emulator the thread panel draws.

#![expect(
    clippy::disallowed_types,
    reason = "a streamed chunk arrives as open JSON and is parsed once into the typed event"
)]

use crate::Event;
use crate::model::Model;
use crate::rpc::Route;
use crate::terminal::Session;
use crate::update::{self, Cmd};
use crate::view::{
    TerminalAgentView, TerminalScreenView, WorkspaceTerminalEntryView, WorkspaceTerminalsView,
};
use crux_core::{Command, render::render};
use domovoi_model::typed::{HostTerminal, TerminalAttachEvent, TerminalSessionSnapshot};

/// Whether the server keeps a host terminal catalog at all.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Availability {
    /// Nothing asked the server yet.
    #[default]
    Unknown,
    /// The catalog is there.
    Yes,
    /// The server predates it: the workspace says what it needs.
    No,
}

#[derive(Default)]
pub struct Workspace {
    pub available: Availability,
    /// The catalog as the server last listed it.
    pub entries: Vec<HostTerminal>,
    /// The terminals open here. Kept across a reconnect: the catalog tells
    /// which of them still exist, and their streams reattach then.
    pub open: Vec<Session>,
    /// The terminals taken control of on this device; the others open in
    /// watch mode.
    pub control: std::collections::HashSet<String>,
    pub selected: Option<String>,
    /// Whether the Terminals workspace UI is currently open on this client.
    pub is_open: bool,
    /// The new-terminal form: an optional name and starting directory.
    pub name: String,
    pub cwd: String,
}

impl Workspace {
    pub fn entry(&self, id: &str) -> Option<&HostTerminal> {
        self.entries.iter().find(|entry| entry.terminal_id == id)
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.open.iter().find(|session| session.id == id)
    }

    pub fn should_resubscribe(&self) -> bool {
        self.is_open || !self.open.is_empty()
    }
}

/// Returns `(cols, rows)` for attach requests from `Session::requested_size`,
/// which is stored as `(rows, cols)`.
fn attach_size(session: Option<&Session>) -> (u16, u16) {
    let (rows, cols) = session
        .and_then(|s| s.requested_size)
        .unwrap_or((crate::terminal::DEFAULT_ROWS, crate::terminal::DEFAULT_COLS));
    (cols, rows)
}

/// The workspace opened: ask the server for its catalog, unless it already
/// said it has none.
pub fn opened(model: &mut Model) -> Cmd {
    model.workspace.is_open = true;
    if model.workspace.available != Availability::No {
        update::subscribe(
            model,
            crate::requests::subscribe_host_terminal_catalog(),
            Route::HostTerminalCatalog,
        )
    } else {
        Command::done()
    }
}

/// The workspace closed: its catalog and every terminal it streams stop.
pub fn closed(model: &mut Model) -> Cmd {
    model.workspace.is_open = false;
    let mut routes: Vec<Route> = vec![Route::HostTerminalCatalog];
    for session in &model.workspace.open {
        routes.push(Route::HostTerminal(session.id.clone()));
    }
    let down = Command::all(
        routes
            .iter()
            .map(|route| update::unsubscribe(model, route))
            .collect::<Vec<_>>(),
    );
    down.and(render())
}

/// The catalog arrived: the server has the workspace, and what it lists
/// decides which of the open terminals are still what they were.
pub fn catalog_arrived(model: &mut Model, entries: Vec<HostTerminal>) -> Vec<Cmd> {
    model.workspace.available = Availability::Yes;
    model.workspace.entries = entries;
    let mut cmds = vec![];
    // A terminal that is gone, or was replaced while this device was away,
    // is closed here: its last screen stays until the tab is put away.
    let ids: Vec<String> = model.workspace.open.iter().map(|s| s.id.clone()).collect();
    for id in ids {
        let entry = model.workspace.entry(&id).cloned();
        let replaced = match (&entry, model.workspace.session(&id)) {
            (None, _) => true,
            (Some(entry), Some(session)) => session
                .instance_id
                .as_deref()
                .is_some_and(|seen| seen != entry.instance_id),
            (Some(_), None) => false,
        };
        if replaced {
            if let Some(session) = model
                .workspace
                .open
                .iter_mut()
                .find(|session| session.id == id)
            {
                session.apply(&TerminalAttachEvent::Closed {
                    thread_id: String::new(),
                    terminal_id: id.clone(),
                    sequence: None,
                });
            }
            model.workspace.control.remove(&id);
            cmds.push(update::unsubscribe(model, &Route::HostTerminal(id)));
        } else {
            // Still there: make sure its stream is up (a reconnect tore the
            // old one down, and nothing else reattaches a workspace shell).
            let watch = !model.workspace.control.contains(&id);
            let route = Route::HostTerminal(id.clone());
            if !model.rpc.has(&route) {
                let request = if watch {
                    crate::requests::host_terminal_observe(&id)
                } else {
                    let (cols, rows) = attach_size(model.workspace.session(&id));
                    crate::requests::host_terminal_attach(&id, cols, rows)
                };
                let request = request.resuming(model.workspace.session(&id));
                cmds.push(update::subscribe(model, request, route));
            }
        }
    }
    cmds.push(render());
    cmds
}

/// The catalog failed. An unknown method means the server predates the
/// workspace; anything else is a hiccup the next attempt answers.
pub fn catalog_failed(model: &mut Model, message: String) -> Cmd {
    let unknown = message.contains("Unknown method domovoi.terminals.host.catalog")
        || message.contains("Unknown request tag: domovoi.terminals.host.catalog");
    if unknown {
        model.workspace.available = Availability::No;
        render()
    } else {
        Command::done()
    }
}

/// Opens a terminal (in watch mode, unless this device controls it) and
/// selects it.
pub fn select(model: &mut Model, id: &str) -> Cmd {
    let label = model
        .workspace
        .entry(id)
        .map(|entry| entry.label.clone())
        .unwrap_or_else(|| id.to_owned());
    if !model.workspace.open.iter().any(|session| session.id == id) {
        let session = Session::new(id, &label);
        model.workspace.open.push(session);
    }
    model.workspace.selected = Some(id.to_owned());
    let watch = !model.workspace.control.contains(id);
    open_stream(model, id, watch)
}

/// Opens a terminal this client started, with control from the start.
pub fn open_controlled(model: &mut Model, id: &str) -> Cmd {
    if !model.workspace.open.iter().any(|session| session.id == id) {
        model.workspace.control.insert(id.to_owned());
        return select(model, id);
    }
    model.workspace.selected = Some(id.to_owned());
    take_control(model, id).and(render())
}

/// Take Control: an interactive attach to the session that exists, with
/// input and resize rights.
pub fn take_control(model: &mut Model, id: &str) -> Cmd {
    let (already_open, watching) = match model.workspace.open.iter().find(|s| s.id == id) {
        Some(session) => (true, session.watching),
        None => (false, true),
    };
    if !already_open {
        return select(model, id);
    }
    if !watching {
        return Command::done();
    }
    let (cols, rows) = attach_size(model.workspace.session(id));
    if let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    {
        session.watching = false;
        session.invalidate_view();
    }
    model.workspace.control.insert(id.to_owned());
    let down = update::unsubscribe(model, &Route::HostTerminal(id.to_owned()));
    let request =
        crate::requests::host_terminal_attach(id, cols, rows).resuming(model.workspace.session(id));
    let up = update::subscribe(model, request, Route::HostTerminal(id.to_owned()));
    down.and(up).and(render())
}

/// Detach: this viewer goes away, the shell keeps running, the entry stays
/// listed for the next time.
pub fn detach(model: &mut Model, id: &str) -> Cmd {
    model.workspace.open.retain(|session| session.id != id);
    model.workspace.control.remove(id);
    if model.workspace.selected.as_deref() == Some(id) {
        model.workspace.selected = model
            .workspace
            .open
            .first()
            .map(|session| session.id.clone());
    }
    let down = update::unsubscribe(model, &Route::HostTerminal(id.to_owned()));
    down.and(render())
}

/// New Terminal: the server's default shell in its home directory, with
/// the form's name and starting directory when they are filled in.
pub fn new_terminal(model: &mut Model) -> Cmd {
    if model.workspace.available != Availability::Yes {
        return Command::done();
    }
    let name = model.workspace.name.trim().to_owned();
    let cwd = model.workspace.cwd.trim().to_owned();
    update::call(
        model,
        crate::requests::host_terminal_create(
            (!name.is_empty()).then_some(name.as_str()),
            (!cwd.is_empty()).then_some(cwd.as_str()),
        ),
        Route::HostTerminalCreated,
    )
    .and(render())
}

/// The created (or reopened) shell is there: control it from the start.
pub fn created(model: &mut Model, snapshot: TerminalSessionSnapshot) -> Vec<Cmd> {
    let id = snapshot.terminal_id.clone();
    let label = snapshot.label.clone();
    let existing = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id);
    match existing {
        Some(session) => session.apply(&TerminalAttachEvent::Snapshot {
            snapshot: Box::new(snapshot),
        }),
        None => {
            let mut session = Session::new(&id, &label);
            session.apply(&TerminalAttachEvent::Snapshot {
                snapshot: Box::new(snapshot),
            });
            model.workspace.open.push(session);
        }
    }
    model.workspace.control.insert(id.clone());
    model.workspace.selected = Some(id.clone());
    vec![
        update::subscribe(
            model,
            crate::requests::host_terminal_attach(
                &id,
                crate::terminal::DEFAULT_COLS,
                crate::terminal::DEFAULT_ROWS,
            ),
            Route::HostTerminal(id),
        ),
        render(),
    ]
}

/// Stop: the shell ends, its record stays for the next time.
pub fn stop(model: &mut Model, id: &str) -> Cmd {
    update::call(
        model,
        crate::requests::host_terminal_stop(id),
        Route::Command("Stop terminal".into()),
    )
    .and(render())
}

/// Remove: an ended record is deleted, here and on every device.
pub fn remove(model: &mut Model, id: &str) -> Cmd {
    model.workspace.control.remove(id);
    update::call(
        model,
        crate::requests::host_terminal_remove(id),
        Route::Command("Remove terminal".into()),
    )
    .and(render())
}

/// Open Fresh Shell: a new session with the previous name and last reported
/// directory; the reply opens it under control.
pub fn reopen_fresh(model: &mut Model, id: &str) -> Cmd {
    update::call(
        model,
        crate::requests::host_terminal_reopen(id),
        Route::HostTerminalReopened,
    )
    .and(render())
}

/// Rename a terminal of the workspace.
pub fn rename(model: &mut Model, id: &str, label: &str) -> Cmd {
    update::call(
        model,
        crate::requests::host_terminal_rename(id, label),
        Route::Command("Rename terminal".into()),
    )
    .and(render())
}

/// A thread terminal's row opened its thread: the thread comes up with the
/// terminal on top, in watch mode, and lands when the details stream lists
/// it (a `pending_terminal_target` opens it then).
pub fn open_thread_terminal(model: &mut Model, thread_id: &str, terminal_id: &str) -> Cmd {
    model.pending_terminal_target = Some((
        model.active_env.clone().unwrap_or_default(),
        thread_id.to_owned(),
        terminal_id.to_owned(),
    ));
    update::update(
        Event::OpenTerminalAttention {
            thread_id: thread_id.to_owned(),
            terminal_id: terminal_id.to_owned(),
        },
        model,
    )
}

/// A workspace terminal's stream delivered something.
pub fn stream_event(model: &mut Model, id: &str, value: serde_json::Value) -> Vec<Cmd> {
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return vec![];
    };
    match TerminalAttachEvent::from_value(value) {
        Ok(event) => {
            session.apply(&event);
            // A taken-over shell is running: its first snapshot says so.
            vec![render()]
        }
        Err(why) => {
            model.left_out("a workspace terminal's output", &why);
            vec![]
        }
    }
}

/// A workspace terminal's stream failed: closed, replaced or gone.
pub fn stream_failed(model: &mut Model, id: &str) -> Cmd {
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    if !session.running() {
        // An ended shell's stream ends with it; nothing to say.
        return Command::done();
    }
    session.apply(&TerminalAttachEvent::Closed {
        thread_id: String::new(),
        terminal_id: id.to_owned(),
        sequence: None,
    });
    render()
}

/// Typing into the selected workspace terminal.
pub fn key(model: &mut Model, key: &str, text: &str, ctrl: bool, alt: bool) -> Cmd {
    let Some(id) = model.workspace.selected.clone() else {
        return Command::done();
    };
    let Some(session) = model.workspace.session(&id) else {
        return Command::done();
    };
    if session.watching
        || !session.running()
        || session.reattaching
        || !model.rpc.has(&Route::HostTerminal(id.clone()))
    {
        // Watch mode, an ended shell, or a stream not ready yet: input is
        // dropped, never queued for whatever answers next.
        return Command::done();
    }
    let app_cursor = session.screen().application_cursor();
    let bytes = crate::terminal::key_bytes(key, text, ctrl, alt, app_cursor);
    if bytes.is_empty() {
        return Command::done();
    }
    let data = String::from_utf8_lossy(&bytes).into_owned();
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    session.scroll_to_bottom();
    update::call(
        model,
        crate::requests::host_terminal_write(&id, &data),
        Route::Command("Terminal".into()),
    )
}

pub fn paste(model: &mut Model, text: &str) -> Cmd {
    let Some(id) = model.workspace.selected.clone() else {
        return Command::done();
    };
    let Some(session) = model.workspace.session(&id) else {
        return Command::done();
    };
    if session.watching
        || !session.running()
        || session.reattaching
        || !model.rpc.has(&Route::HostTerminal(id.clone()))
    {
        return Command::done();
    }
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    session.scroll_to_bottom();
    update::call(
        model,
        crate::requests::host_terminal_write(&id, text),
        Route::Command("Terminal".into()),
    )
}

pub fn scroll(model: &mut Model, lines: i32) -> Cmd {
    let Some(id) = model.workspace.selected.clone() else {
        return Command::done();
    };
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    session.scroll(lines);
    render()
}

/// A workspace terminal's grid changed (a window moved, a pane slid).
pub fn resize(model: &mut Model, id: &str, rows: u32, cols: u32) -> Cmd {
    let (rows, cols) = (rows.clamp(1, 500) as u16, cols.clamp(1, 1000) as u16);
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    if session.watching
        || !session.running()
        || session.reattaching
        || session.requested_size == Some((rows, cols))
    {
        return Command::done();
    }
    session.requested_size = Some((rows, cols));
    let route = Route::HostTerminalResize {
        terminal_id: id.to_owned(),
        rows,
        cols,
    };
    if model.rpc_routes().contains(&route) {
        return Command::done();
    }
    update::call(
        model,
        crate::requests::host_terminal_resize(id, cols, rows),
        route,
    )
}

/// A resize that went through lets the next one go out.
pub fn resize_done(model: &mut Model, terminal_id: &str, rows: u16, cols: u16, ok: bool) -> Cmd {
    let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == terminal_id)
    else {
        return Command::done();
    };
    let Some(requested) = session.requested_size else {
        return Command::done();
    };
    if requested != (rows, cols) {
        return update::call(
            model,
            crate::requests::host_terminal_resize(terminal_id, requested.1, requested.0),
            Route::HostTerminalResize {
                terminal_id: terminal_id.to_owned(),
                rows: requested.0,
                cols: requested.1,
            },
        );
    }
    if !ok {
        session.requested_size = None;
    }
    Command::done()
}

/// Opens (or switches) a workspace terminal's stream.
fn open_stream(model: &mut Model, id: &str, watch: bool) -> Cmd {
    let route = Route::HostTerminal(id.to_owned());
    let already = model.rpc.has(&route);
    if already {
        let same_mode = model
            .workspace
            .session(id)
            .is_some_and(|session| session.watching == watch);
        if same_mode {
            return render();
        }
        return take_control_or_watch(model, id, watch);
    }
    let request = if watch {
        crate::requests::host_terminal_observe(id)
    } else {
        let (cols, rows) = attach_size(model.workspace.session(id));
        crate::requests::host_terminal_attach(id, cols, rows)
    };
    let request = request.resuming(model.workspace.session(id));
    if let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    {
        session.watching = watch;
        session.invalidate_view();
    }
    update::subscribe(model, request, route)
}

/// Watch to control, or back: the stream is replaced with the other kind.
fn take_control_or_watch(model: &mut Model, id: &str, watch: bool) -> Cmd {
    let down = update::unsubscribe(model, &Route::HostTerminal(id.to_owned()));
    let (cols, rows) = attach_size(model.workspace.session(id));
    let request = if watch {
        crate::requests::host_terminal_observe(id)
    } else {
        crate::requests::host_terminal_attach(id, cols, rows)
    };
    let request = request.resuming(model.workspace.session(id));
    if let Some(session) = model
        .workspace
        .open
        .iter_mut()
        .find(|session| session.id == id)
    {
        session.watching = watch;
        session.invalidate_view();
    }
    if watch {
        model.workspace.control.remove(id);
    } else {
        model.workspace.control.insert(id.to_owned());
    }
    down.and(update::subscribe(
        model,
        request,
        Route::HostTerminal(id.to_owned()),
    ))
    .and(render())
}

/// Back to watch mode: an explicit Detach of input, not of the viewer.
pub fn watch(model: &mut Model, id: &str) -> Cmd {
    let already_watching = model
        .workspace
        .session(id)
        .is_none_or(|session| session.watching);
    if already_watching {
        return Command::done();
    }
    take_control_or_watch(model, id, true)
}

/// The view the shells draw.
pub fn view(model: &Model) -> WorkspaceTerminalsView {
    let workspace = &model.workspace;
    let entries = workspace
        .entries
        .iter()
        .map(|entry| WorkspaceTerminalEntryView {
            id: entry.terminal_id.clone(),
            name: entry.label.clone(),
            title: entry.title.clone(),
            thread_id: (!entry.thread_id.is_empty()).then_some(entry.thread_id.clone()),
            subtitle: entry
                .reported_cwd
                .clone()
                .unwrap_or_else(|| entry.cwd.clone()),
            running: entry.running,
            exit_code: entry.exit_code,
            has_saved_screen: entry.has_saved_screen,
            restored: entry.restored,
            agent: entry.agent.as_ref().map(|agent| TerminalAgentView {
                agent: agent.agent.clone(),
                activity: agent.activity.clone(),
                revision: agent.revision,
            }),
            agent_thread_id: entry.agent_thread_id.clone(),
            open: workspace
                .open
                .iter()
                .any(|session| session.id == entry.terminal_id),
            watching: workspace
                .session(&entry.terminal_id)
                .is_some_and(|session| session.watching),
            selected: workspace.selected.as_deref() == Some(entry.terminal_id.as_str()),
            updated_at: entry.updated_at.clone(),
        })
        .collect();
    let screens: Vec<TerminalScreenView> = workspace
        .open
        .iter()
        .filter(|session| Some(session.id.as_str()) == workspace.selected.as_deref())
        .map(|session| {
            let mut view = session.screen_view();
            if let Some(entry) = workspace.entry(&session.id) {
                view.restored = entry.restored;
                view.has_saved_screen = entry.has_saved_screen;
            }
            view
        })
        .collect();
    WorkspaceTerminalsView {
        available: workspace.available == Availability::Yes,
        asked: workspace.available != Availability::Unknown,
        entries,
        selected: workspace.selected.clone(),
        screens,
    }
}
