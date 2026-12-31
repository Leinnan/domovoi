//! What a bot waits for: a time, a thread's work, or something happening to a
//! pull request. Looked at by the scheduled tasks' timer; when it came, the
//! thread that waits gets a message, and the wait is over.

use super::{BotError, error};
use crate::state::SharedState;
use crate::store::Store;
use domovoi_model::typed::command::MessageDispatch;
use domovoi_model::typed::{
    Actor, BOT_WAIT_MESSAGE, BotWait, CreationSource, PullRequestSeen, Run, pull_request_notices,
    pull_requests_seen,
};
use rusqlite::{Row, params};

/// What a bot may wait for at once.
const MOST: usize = 20;
const MAX_NOTE: usize = 1_000;

fn db_failed(e: rusqlite::Error) -> BotError {
    error(format!("Could not use what the bot waits for: {e}"))
}

struct Kept {
    wait: BotWait,
    /// The pull request as it was when the wait began.
    seen: Option<PullRequestSeen>,
    attended: bool,
}

fn row(r: &Row<'_>) -> rusqlite::Result<Kept> {
    let seen: Option<String> = r.get(7)?;
    Ok(Kept {
        wait: BotWait {
            id: r.get(0)?,
            bot_id: r.get(1)?,
            thread_id: r.get::<_, String>(2)?.into(),
            kind: r.get(3)?,
            target: r.get(4)?,
            note: r.get(5)?,
            created_at: r.get::<_, String>(6)?.into(),
        },
        seen: seen.and_then(|seen| serde_json::from_str(&seen).ok()),
        attended: r.get::<_, i64>(8)? == 1,
    })
}

fn all(store: &Store) -> Result<Vec<Kept>, BotError> {
    store
        .db()
        .with(|c| {
            let mut st = c.prepare(
                "SELECT wait_id, bot_id, thread_id, kind, target, note, created_at, seen_json, attended
                 FROM bot_waits ORDER BY created_at, wait_id",
            )?;
            st.query_map([], row)?.collect()
        })
        .map_err(db_failed)
}

/// What the bot waits for, oldest first.
pub fn list(store: &Store, bot: &str) -> Result<Vec<BotWait>, BotError> {
    Ok(all(store)?
        .into_iter()
        .map(|kept| kept.wait)
        .filter(|wait| wait.bot_id == bot)
        .collect())
}

/// The pull request `target` names (`owner/repository#12`, with or without
/// its host) as the threads linked to it last read it.
fn pull_request(store: &Store, target: &str) -> Option<PullRequestSeen> {
    let wanted = target.trim().to_lowercase();
    let ids = store.thread_ids().ok()?;
    ids.iter().rev().find_map(|(id, _)| {
        let shell = crate::orchestration::projection::thread_shell(store, id).ok()??;
        pull_requests_seen(&shell)
            .into_iter()
            .find(|pr| pr.key == wanted || pr.key.ends_with(&format!("/{wanted}")))
    })
}

/// Has the bot's thread woken by `kind` of `target`.
pub fn add(
    store: &Store,
    bot: &str,
    thread: &str,
    kind: &str,
    target: &str,
    note: &str,
    attended: bool,
) -> Result<BotWait, BotError> {
    let mut target = target.trim().to_owned();
    let mut seen = None;
    match kind {
        "time" => {
            let at: jiff::Timestamp = target.parse().map_err(|_| {
                error("A time is ISO 8601 with its offset, such as 2026-01-01T09:00:00+01:00.")
            })?;
            target = crate::time_fmt::iso_from_millis(at.as_millisecond());
        }
        "thread" => {
            if target == thread {
                return Err(error("A thread can't wait for itself."));
            }
            if !working(store, &target)? {
                return Err(error("That thread is not working."));
            }
        }
        "pull_request" => {
            let found = pull_request(store, &target).ok_or_else(|| {
                error("No thread is linked to that pull request yet: link_pull_request first, then wait.")
            })?;
            target.clone_from(&found.key);
            seen = Some(found);
        }
        _ => return Err(error("A bot waits for a time, a thread or a pull_request.")),
    }
    let note = crate::util::clip(note.trim(), MAX_NOTE).to_owned();
    if note.is_empty() {
        return Err(error("Say in `note` what to do then."));
    }
    if list(store, bot)?.len() >= MOST {
        return Err(error(format!("It already waits for {MOST} things.")));
    }
    let wait = BotWait {
        id: crate::util::new_uuid(),
        bot_id: bot.to_owned(),
        thread_id: thread.into(),
        kind: kind.to_owned(),
        target,
        note,
        created_at: crate::time_fmt::iso_now().into(),
    };
    let seen = seen.map(|seen| serde_json::to_string(&seen).unwrap_or_default());
    store
        .db()
        .with(|c| {
            c.execute(
                "INSERT INTO bot_waits (wait_id, bot_id, thread_id, kind, target, note, seen_json, attended, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![wait.id, bot, thread, wait.kind, wait.target, wait.note, seen, attended, wait.created_at.as_str()],
            )
        })
        .map_err(db_failed)?;
    Ok(wait)
}

/// Stops waiting; whether there was such a wait of the bot's.
pub fn cancel(store: &Store, bot: &str, id: &str) -> Result<bool, BotError> {
    store
        .db()
        .with(|c| {
            c.execute(
                "DELETE FROM bot_waits WHERE bot_id = ?1 AND wait_id = ?2",
                params![bot, id],
            )
        })
        .map(|gone| gone > 0)
        .map_err(db_failed)
}

pub fn drop_bot(store: &Store, bot: &str) {
    let dropped = store
        .db()
        .with(|c| c.execute("DELETE FROM bot_waits WHERE bot_id = ?1", params![bot]));
    if let Err(e) = dropped {
        tracing::warn!(%bot, "could not drop what a deleted bot waits for: {e}");
    }
}

fn working(store: &Store, thread: &str) -> Result<bool, BotError> {
    let runs = store
        .records::<Run>(thread)
        .map_err(|e| error(format!("Could not read that thread: {e}")))?;
    Ok(crate::mcp::work_status(&runs) == "working")
}

/// What happened, if the wait is over.
fn came(store: &Store, kept: &Kept, now_ms: i64) -> Option<String> {
    let wait = &kept.wait;
    match wait.kind.as_str() {
        "time" => crate::time_fmt::millis_from_iso(&wait.target)
            .is_none_or(|at| at <= now_ms)
            .then(|| "The time you waited for has come.".into()),
        "thread" => {
            let title = store.app_thread(&wait.target).ok()?.map(|t| t.title);
            let Some(title) = title else {
                return Some("The thread you waited for is gone.".into());
            };
            let runs = store.records::<Run>(&wait.target).ok()?;
            let status = crate::mcp::work_status(&runs);
            (status != "working").then(|| {
                format!("The thread \"{title}\" stopped working ({status}); read it with thread_read, threadId {}.", wait.target)
            })
        }
        _ => {
            let now = pull_request(store, &wait.target)?;
            let before = kept.seen.as_ref()?;
            let news =
                pull_request_notices(std::slice::from_ref(before), std::slice::from_ref(&now));
            (!news.is_empty()).then(|| format!("{}: {}.", wait.target, news.join(", ")))
        }
    }
}

/// The messages of the waits that are over at `now_ms`, each with its wait.
pub(super) fn due(store: &Store, now_ms: i64) -> Result<Vec<(BotWait, MessageDispatch)>, BotError> {
    let mut out = vec![];
    for kept in all(store)? {
        let Some(what) = came(store, &kept, now_ms) else {
            continue;
        };
        let Some(bot) = super::find(store, &kept.wait.bot_id)? else {
            continue;
        };
        // A paused bot does it when it goes on.
        if bot.paused {
            continue;
        }
        let command = format!("bot-wait:{}", kept.wait.id);
        let mut message = MessageDispatch::new(
            command.as_str(),
            kept.wait.thread_id.clone(),
            format!("{BOT_WAIT_MESSAGE}{}", kept.wait.id),
            format!("{what}\n\nYou meant to: {}", kept.wait.note),
            Actor::System,
            CreationSource::Server,
        );
        message.attended = kept.attended.then_some(true);
        message.plan_allowed = bot.may_use_plan;
        out.push((kept.wait, message));
    }
    Ok(out)
}

/// Wakes the bots whose wait is over. Called by the scheduled tasks' timer.
pub async fn tick(state: &SharedState) {
    let due = match due(&state.store, crate::time_fmt::now_millis()) {
        Ok(due) => due,
        Err(e) => return tracing::warn!("{}", e.message),
    };
    for (wait, message) in due {
        // The message's id is the wait's: one sent before a restart is not sent again.
        if let Err(e) = state.orchestrator.dispatch(message.into()).await {
            tracing::warn!(bot = %wait.bot_id, "could not wake a bot: {e:?}");
        }
        if let Err(e) = cancel(&state.store, &wait.bot_id, &wait.id) {
            tracing::warn!(bot = %wait.bot_id, "{}", e.message);
        }
    }
}
