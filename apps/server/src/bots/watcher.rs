//! Looks over a bot's memory once its chat stops working, so a fact removed
//! during a turn is back before anyone reads the file again.

use crate::state::SharedState;
use std::collections::HashSet;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// How long after a chat's last event its memory is looked at.
const DEBOUNCE: Duration = Duration::from_millis(800);

/// Checks the memory of the bot whose chat changed. `working` holds the chats
/// with a turn under way: what the memory says when one ends is what its
/// agent has seen, having written it.
fn check(state: &SharedState, thread_id: &str, working: &mut HashSet<String>) {
    let bot = match super::workspace::of_thread(&state.store, thread_id) {
        Ok(Some(bot)) => bot,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!(%thread_id, "could not read the thread's bot: {}", e.message);
            return;
        }
    };
    let busy = crate::orchestration::projection::thread_shell(&state.store, thread_id)
        .ok()
        .flatten()
        .is_some_and(|shell| shell.active_run_id.is_some());
    let ended = !busy && working.remove(thread_id);
    if busy {
        working.insert(thread_id.to_owned());
    }
    if ended && let Err(e) = super::first_run::settle(&state.store, thread_id) {
        tracing::warn!(bot = %bot.id, "could not end a bot's first conversation: {}", e.message);
    }
    let checked = super::memory::reconcile(&state.store, &bot).and_then(|content| {
        if ended {
            super::memory::record_seen(&state.store, &bot, thread_id, &content)
        } else {
            Ok(())
        }
    });
    if let Err(e) = checked {
        tracing::warn!(bot = %bot.id, "could not check a bot's memory: {}", e.message);
    }
}

/// How often a new bot whose agent could not run is tried again.
const GREET_AGAIN: Duration = Duration::from_secs(10);

/// Has new bots that wait for their agent say hello as soon as it can run:
/// signed in meanwhile, or the server started again before they did.
async fn greet_the_waiting(state: SharedState) {
    // The chats that need no more looking at.
    let mut greeted: HashSet<String> = HashSet::new();
    loop {
        for bot in super::list(&state.store).unwrap_or_default() {
            let Some(chat) = bot.home_thread_id.filter(|_| bot.first_run == Some(true)) else {
                continue;
            };
            if greeted.contains(chat.as_str()) {
                continue;
            }
            match super::first_run::greet(&state, &bot.id, false).await {
                Ok(true) => {}
                Ok(false) => {
                    greeted.insert(chat.as_str().to_owned());
                }
                Err(e) => {
                    tracing::warn!(bot = %bot.id, "a new bot could not say hello: {}", e.message);
                }
            }
        }
        tokio::select! {
            () = state.shutdown.cancelled() => return,
            () = tokio::time::sleep(GREET_AGAIN) => {}
        }
    }
}

pub fn spawn(state: SharedState) {
    tokio::spawn(greet_the_waiting(state.clone()));
    tokio::spawn(async move {
        let mut events = state.store.subscribe();
        let mut dirty: HashSet<String> = HashSet::new();
        let mut working: HashSet<String> = HashSet::new();
        let mut due: Option<tokio::time::Instant> = None;
        loop {
            let wait = async {
                match due {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = state.shutdown.cancelled() => return,
                event = events.recv() => match event {
                    Ok(e) if e.aggregate_kind == "thread" => {
                        dirty.insert(e.aggregate_id.clone());
                        due = Some(tokio::time::Instant::now() + DEBOUNCE);
                    }
                    // A missed event is caught by the next prompt or read.
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                },
                () = wait => {
                    due = None;
                    for thread_id in std::mem::take(&mut dirty) {
                        check(&state, &thread_id, &mut working);
                    }
                }
            }
        }
    });
}
