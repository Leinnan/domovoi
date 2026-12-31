//! The terminal sessions the panel attaches to.

use super::*;

/// Whose a diff of `source` is now: the open thread's (its own and its
/// turns' diffs), or the checkout's the panel shows.
pub fn diff_owner(model: &Model, source: &str) -> String {
    if source == "thread" || source.starts_with("turn:") {
        model.selected_thread.clone().unwrap_or_default()
    } else {
        model.active_cwd().unwrap_or_default()
    }
}

pub(super) fn new_terminal(model: &mut Model) -> Cmd {
    let Some(thread) = model.selected_thread.clone() else {
        model.toast("info", "Open a thread to use terminals.");
        return render();
    };
    let cwd = model.active_cwd().unwrap_or_default();
    new_terminal_in(model, &thread, &cwd)
}

pub(super) fn new_terminal_in(model: &mut Model, thread: &str, cwd: &str) -> Cmd {
    model.panel.terminal_counter += 1;
    let n = model.panel.terminal_counter;
    let id = format!("term-{n}");
    let preference = terminal_preference_key(model, thread, &id);
    model.panel.interactive_terminals.insert(preference);
    model
        .panel
        .terminals
        .push(Session::new(&id, &format!("Terminal {n}")));
    model.panel.terminal_owner = Some(thread.to_owned());
    model.panel.active_terminal = Some(id.clone());
    attach_terminal(model, thread, &id, cwd)
}

/// Claude Code runs in terminal `id` of `thread`: shown there, under control.
pub fn claude_code_opened(model: &mut Model, thread: &str, id: &str) -> Cmd {
    model.panel.opening_claude_code = false;
    if model.selected_thread.as_deref() != Some(thread) {
        return render();
    }
    let preference = terminal_preference_key(model, thread, id);
    model.panel.interactive_terminals.insert(preference);
    model.panel.open = true;
    model.panel.tab = "terminal".into();
    model.panel.active_terminal = Some(id.to_owned());
    if model.panel.terminals.iter().any(|t| t.id == id) {
        // Listed already, and watched since.
        return set_terminal_watch(model, id, false).and(render());
    }
    model.panel.terminals.push(Session::new(id, "Claude Code"));
    model.panel.terminal_owner = Some(thread.to_owned());
    let cwd = model.active_cwd().unwrap_or_default();
    attach_terminal(model, thread, id, &cwd).and(render())
}

pub(super) fn send_terminal_size(
    model: &mut Model,
    thread_id: String,
    id: &str,
    rows: u16,
    cols: u16,
) -> Cmd {
    let request = requests::terminal_resize(&ThreadId::from(thread_id.as_str()), id, cols, rows);
    call(
        model,
        request,
        Route::TerminalResize {
            thread_id: thread_id.into(),
            terminal_id: id.to_owned(),
            rows,
            cols,
        },
    )
}

pub fn terminal_resize_finished(
    model: &mut Model,
    thread_id: String,
    id: &str,
    sent: (u16, u16),
    ok: bool,
) -> Cmd {
    if model.panel.terminal_owner.as_deref() != Some(thread_id.as_str()) {
        return Command::done();
    }
    let Some(session) = model
        .panel
        .terminals
        .iter_mut()
        .find(|terminal| terminal.id == id && !terminal.watching)
    else {
        return Command::done();
    };
    let Some(requested) = session.requested_size else {
        return Command::done();
    };
    if requested != sent {
        send_terminal_size(model, thread_id, id, requested.0, requested.1)
    } else {
        if !ok {
            session.requested_size = None;
        }
        Command::done()
    }
}

pub(super) fn terminal_preference_key(
    model: &Model,
    thread: &str,
    id: &str,
) -> (String, String, String) {
    (
        model.active_env.clone().unwrap_or_default(),
        thread.to_owned(),
        id.to_owned(),
    )
}

pub(super) fn attach_terminal(model: &mut Model, thread: &str, id: &str, cwd: &str) -> Cmd {
    let route = Route::Terminal {
        thread_id: thread.into(),
        terminal_id: id.to_owned(),
    };
    let watch = !model
        .panel
        .interactive_terminals
        .contains(&terminal_preference_key(model, thread, id));
    let thread = ThreadId::from(thread);
    let request = if watch {
        requests::terminal_observe(&thread, id)
    } else {
        let (rows, cols) = model
            .panel
            .terminals
            .iter()
            .find(|terminal| terminal.id == id)
            .and_then(|terminal| terminal.requested_size)
            .unwrap_or((terminal::DEFAULT_ROWS, terminal::DEFAULT_COLS));
        requests::terminal_attach(&thread, id, cwd, cols, rows)
    };
    let session = model.panel.terminals.iter().find(|t| t.id == id);
    let request = request.resuming(session);
    subscribe(model, request, route)
}

pub(super) fn set_terminal_watch(model: &mut Model, id: &str, watching: bool) -> Cmd {
    let Some(thread) = model.panel.terminal_owner.clone() else {
        return Command::done();
    };
    let key = terminal_preference_key(model, &thread, id);
    let Some(session) = model
        .panel
        .terminals
        .iter_mut()
        .find(|terminal| terminal.id == id)
    else {
        return Command::done();
    };
    if session.watching == watching || !session.running() {
        return Command::done();
    }
    session.watching = watching;
    session.invalidate_view();
    if watching {
        model.panel.interactive_terminals.remove(&key);
    } else {
        model.panel.interactive_terminals.insert(key);
    }
    let route = Route::Terminal {
        thread_id: thread.as_str().into(),
        terminal_id: id.to_owned(),
    };
    let stop = unsubscribe(model, &route);
    let cwd = model.active_cwd().unwrap_or_default();
    stop.and(attach_terminal(model, &thread, id, &cwd))
        .and(render())
}

/// Detaches the current thread's terminals (they keep running on the server).
pub(super) fn detach_terminals(model: &mut Model) -> Cmd {
    let routes: Vec<Route> = model
        .rpc_routes()
        .into_iter()
        .filter(|r| matches!(r, Route::Terminal { .. }))
        .collect();
    model.panel.terminals.clear();
    model.panel.active_terminal = None;
    model.panel.terminal_owner = None;
    model.panel.focus_terminal = None;
    Command::all(
        routes
            .iter()
            .map(|r| unsubscribe(model, r))
            .collect::<Vec<_>>(),
    )
}

/// Reattaches a session the reconnect kept: watch streams read again, and a
/// controlled one attaches to the session that exists — never a replacement.
pub(super) fn reattach_terminal(model: &mut Model, thread: &str, id: &str) -> Cmd {
    let route = Route::Terminal {
        thread_id: thread.into(),
        terminal_id: id.to_owned(),
    };
    if model.rpc.has(&route) {
        return Command::done();
    }
    let (watch, requested) = model
        .panel
        .terminals
        .iter()
        .find(|t| t.id == id)
        .map(|t| (t.watching, t.requested_size))
        .unwrap_or((true, None));
    let (rows, cols) = requested.unwrap_or((terminal::DEFAULT_ROWS, terminal::DEFAULT_COLS));
    let thread_id = ThreadId::from(thread);
    let request = if watch {
        requests::terminal_observe(&thread_id, id)
    } else {
        requests::terminals_attach_existing(&thread_id, id, cols, rows)
    };
    let session = model.panel.terminals.iter().find(|t| t.id == id);
    let request = request.resuming(session);
    subscribe(model, request, route)
}

/// A session the server no longer holds as it was: shown ended, and never
/// mistaken for a shell to start again.
pub fn session_ended(model: &mut Model, thread: &str, id: &str) {
    if let Some(session) = model.panel.terminals.iter_mut().find(|t| t.id == id) {
        session.status = "closed".into();
        session.reattaching = false;
        session.invalidate_view();
    }
    model
        .panel
        .interactive_terminals
        .remove(&terminal_preference_key(model, thread, id));
}

/// The existing-only attach on a server that predates it: attach the way
/// clients always did, which starts a shell when the terminal is gone.
pub fn reattach_terminal_legacy(model: &mut Model, thread_id: &str, terminal_id: &str) -> Cmd {
    let cwd = model.active_cwd().unwrap_or_default();
    attach_terminal(model, thread_id, terminal_id, &cwd)
}

/// Reattaches the selected thread's server-side terminals from the metadata stream.
pub fn adopt_terminals(model: &mut Model) -> Cmd {
    let Some(thread) = model.selected_thread.clone() else {
        return Command::done();
    };
    let cwd = model.active_cwd().unwrap_or_default();
    let mut cmds = vec![];
    // What the server keeps for this thread now, by instance id.
    let listed: std::collections::HashMap<String, Option<String>> = model
        .panel
        .terminal_summaries
        .iter()
        .filter(|s| s.thread_id == thread)
        .map(|s| (s.terminal_id.clone(), s.instance_id.clone()))
        .collect();
    // The sessions a reconnect kept are reattached only while the server
    // still holds the very session they drew. Older servers name no
    // instance; they are taken at their word.
    let kept: Vec<String> = model
        .panel
        .terminals
        .iter()
        .filter(|t| t.reattaching)
        .map(|t| t.id.clone())
        .collect();
    for id in kept {
        let seen = model
            .panel
            .terminals
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.instance_id.clone());
        let matches = match (seen.as_deref(), listed.get(&id)) {
            // The server still holds the session this one drew.
            (Some(seen), Some(Some(server))) => seen == server.as_str(),
            // An older server names no instance: it is taken at its word.
            (_, Some(None)) => true,
            // The stream never showed a snapshot, and the server still lists it.
            (None, Some(_)) => true,
            // Gone, or replaced while this device was away.
            (_, None) => false,
        };
        if matches {
            cmds.push(reattach_terminal(model, &thread, &id));
        } else {
            session_ended(model, &thread, &id);
        }
    }
    let running: Vec<(String, String)> = model
        .panel
        .terminal_summaries
        .iter()
        .filter(|s| s.thread_id == thread)
        .map(|s| (s.terminal_id.clone(), s.label.clone()))
        .collect();
    for (id, label) in running {
        if model.panel.terminals.iter().any(|t| t.id == id) || id.is_empty() {
            continue;
        }
        let label = if label.is_empty() { id.clone() } else { label };
        let mut session = Session::new(&id, &label);
        session.watching = !model
            .panel
            .interactive_terminals
            .contains(&terminal_preference_key(model, &thread, &id));
        model.panel.terminals.push(session);
        if let Some(n) = id.strip_prefix("term-").and_then(|n| n.parse::<u32>().ok()) {
            model.panel.terminal_counter = model.panel.terminal_counter.max(n);
        }
        model.panel.terminal_owner = Some(thread.clone());
        if model.panel.focus_terminal.as_deref() == Some(id.as_str()) {
            model.panel.active_terminal = Some(id.clone());
            model.panel.focus_terminal = None;
        } else {
            model.panel.active_terminal.get_or_insert(id.clone());
        }
        cmds.push(attach_terminal(model, &thread, &id, &cwd));
    }
    Command::all(cmds)
}
