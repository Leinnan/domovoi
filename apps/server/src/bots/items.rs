//! The work a bot keeps track of, the owner's inbox over all of it, and what
//! bots suggest doing.

use super::{BotError, error};
use crate::state::SharedState;
use crate::store::Store;
use domovoi_model::typed::{
    Bot, BotInbox, BotItem, BotItemDetail, BotItemEvent, BotItemLink, BotItemStatus, BotSuggestion,
    InitialMessage, InteractionMode, ThreadLaunchInput, WorkspaceStrategy,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use std::collections::HashSet;

/// Who did something to an item.
pub const OWNER: &str = "owner";
pub const BOT: &str = "bot";

const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 4_000;
/// Suggestions one look around may add.
pub const MAX_SUGGESTIONS: usize = 5;

fn db_failed(e: rusqlite::Error) -> BotError {
    error(format!("Could not use the bot's work list: {e}"))
}

fn now() -> String {
    crate::time_fmt::iso_from_millis(crate::time_fmt::now_millis())
}

fn clipped(text: &str, max: usize) -> String {
    crate::util::clip(text.trim(), max).to_owned()
}

/// The item as it now is, once whoever shows it has been told.
fn told(store: &Store, id: &str) -> Result<BotItem, BotError> {
    super::changed();
    get(store, id)
}

const COLUMNS: &str = "item_id, number, bot_id, thread_id, title, description, done_means, status, \
    ask, options_json, note, snoozed_until, last_event_id > owner_seen_event_id, last_activity_at, created_at";

fn item_row(r: &Row<'_>) -> rusqlite::Result<BotItem> {
    Ok(BotItem {
        id: r.get(0)?,
        number: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
        bot_id: r.get(2)?,
        thread_id: r.get::<_, Option<String>>(3)?.map(Into::into),
        title: r.get(4)?,
        description: r.get(5)?,
        done_means: r.get(6)?,
        status: r.get::<_, String>(7)?.as_str().into(),
        ask: r.get(8)?,
        options: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
        note: r.get(10)?,
        snoozed_until: r.get::<_, Option<String>>(11)?.map(Into::into),
        unseen: r.get(12)?,
        last_activity_at: r.get::<_, String>(13)?.into(),
        created_at: r.get::<_, String>(14)?.into(),
    })
}

/// The items `filter` (SQL over the columns) selects, latest first.
fn select(
    store: &Store,
    filter: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<BotItem>, BotError> {
    store
        .db()
        .with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM bot_items WHERE {filter} ORDER BY last_activity_at DESC, number DESC LIMIT 200"
            ))?;
            st.query_map(values, item_row)?.collect()
        })
        .map_err(db_failed)
}

/// An item by id, or by number as `#12` or `12`.
pub fn get(store: &Store, id: &str) -> Result<BotItem, BotError> {
    let number: i64 = id.trim().trim_start_matches('#').parse().unwrap_or(-1);
    select(store, "item_id = ?1 OR number = ?2", params![id, number])?
        .into_iter()
        .next()
        .ok_or_else(|| error(format!("There is no item {id}.")))
}

/// A bot's items; the closed ones only when asked for.
pub fn list(store: &Store, bot: &str, closed: bool) -> Result<Vec<BotItem>, BotError> {
    select(
        store,
        "bot_id = ?1 AND (?2 OR status NOT IN ('done', 'canceled'))",
        params![bot, closed],
    )
}

pub fn show(store: &Store, id: &str) -> Result<BotItemDetail, BotError> {
    let item = get(store, id)?;
    let (events, links) = store
        .db()
        .with(|c| {
            let mut st = c.prepare(
                "SELECT id, kind, actor, text, created_at FROM bot_item_events WHERE item_id = ?1 ORDER BY id",
            )?;
            let events = st
                .query_map(params![item.id], |r| {
                    Ok(BotItemEvent {
                        id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
                        kind: r.get(1)?,
                        actor: r.get(2)?,
                        text: r.get(3)?,
                        created_at: r.get::<_, String>(4)?.into(),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut st = c.prepare(
                "SELECT kind, value FROM bot_item_links WHERE item_id = ?1 ORDER BY rowid",
            )?;
            let links = st
                .query_map(params![item.id], |r| {
                    Ok(BotItemLink {
                        kind: r.get(0)?,
                        value: r.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((events, links))
        })
        .map_err(db_failed)?;
    Ok(BotItemDetail {
        item,
        events,
        links,
    })
}

/// Records what happened to an item; the owner has seen their own doing.
fn event(c: &Connection, item: &str, kind: &str, actor: &str, text: &str) -> rusqlite::Result<()> {
    let at = now();
    c.execute(
        "INSERT INTO bot_item_events (item_id, kind, actor, text, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![item, kind, actor, text, at],
    )?;
    c.execute(
        "UPDATE bot_items SET last_event_id = ?2, last_activity_at = ?3,
           owner_seen_event_id = CASE WHEN ?4 = 'owner' THEN ?2 ELSE owner_seen_event_id END
         WHERE item_id = ?1",
        params![item, c.last_insert_rowid(), at, actor],
    )?;
    Ok(())
}

/// What can be set on an item; what is left out stays.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemChange {
    pub title: Option<String>,
    pub description: Option<String>,
    pub done_means: Option<String>,
    pub status: Option<BotItemStatus>,
    pub ask: Option<String>,
    pub options: Option<Vec<String>>,
    pub note: Option<String>,
}

fn apply(item: &mut BotItem, change: ItemChange) -> Result<(), BotError> {
    if let Some(title) = change.title {
        item.title = clipped(&title, MAX_TITLE);
    }
    if let Some(text) = change.description {
        item.description = clipped(&text, MAX_TEXT);
    }
    if let Some(text) = change.done_means {
        item.done_means = clipped(&text, MAX_TEXT);
    }
    if let Some(status) = change.status {
        if matches!(status, BotItemStatus::Other(_)) {
            return Err(error(
                "A status is planned, working, waiting, needs_you, done or canceled.",
            ));
        }
        // What was asked or waited for belongs to the status it was said with.
        if status != item.status {
            item.ask.clear();
            item.options.clear();
            item.note.clear();
        }
        item.status = status;
    }
    if let Some(ask) = change.ask {
        item.ask = clipped(&ask, MAX_TEXT);
    }
    if let Some(options) = change.options {
        item.options = options
            .iter()
            .map(|o| clipped(o, MAX_TITLE))
            .filter(|o| !o.is_empty())
            .take(8)
            .collect();
    }
    if let Some(note) = change.note {
        item.note = clipped(&note, MAX_TEXT);
    }
    if item.title.is_empty() {
        return Err(error("An item needs a title."));
    }
    if item.status == BotItemStatus::NeedsYou && item.ask.is_empty() {
        return Err(error("Say in `ask` what you need from the owner."));
    }
    if item.status == BotItemStatus::Waiting && item.note.is_empty() {
        return Err(error("Say in `note` what it waits for."));
    }
    Ok(())
}

fn write(c: &Connection, item: &BotItem) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE bot_items SET title = ?2, description = ?3, done_means = ?4, status = ?5, ask = ?6,
           options_json = ?7, note = ?8 WHERE item_id = ?1",
        params![
            item.id,
            item.title,
            item.description,
            item.done_means,
            item.status.as_str(),
            item.ask,
            serde_json::to_string(&item.options).unwrap_or_else(|_| "[]".into()),
            item.note,
        ],
    )?;
    Ok(())
}

/// Makes an item, `planned` unless the change says otherwise.
pub fn add(
    store: &Store,
    bot: &str,
    thread: Option<&str>,
    change: ItemChange,
    actor: &str,
) -> Result<BotItem, BotError> {
    let mut item = BotItem {
        id: crate::util::new_uuid(),
        number: 0,
        bot_id: bot.to_owned(),
        thread_id: thread.map(Into::into),
        title: String::new(),
        description: String::new(),
        done_means: String::new(),
        status: BotItemStatus::Planned,
        ask: String::new(),
        options: Vec::new(),
        note: String::new(),
        snoozed_until: None,
        unseen: false,
        last_activity_at: now().into(),
        created_at: now().into(),
    };
    // The status is set first, so it does not clear what comes with it.
    if let Some(status) = change.status.clone() {
        item.status = status;
    }
    apply(&mut item, change)?;
    store
        .db()
        .with(|c| {
            c.execute(
                "INSERT INTO bot_items (item_id, bot_id, thread_id, title, status, last_activity_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![item.id, bot, thread, item.title, item.status.as_str(), item.created_at.as_str()],
            )?;
            write(c, &item)?;
            event(c, &item.id, "made", actor, &item.title)
        })
        .map_err(db_failed)?;
    told(store, &item.id)
}

pub fn set(store: &Store, id: &str, change: ItemChange, actor: &str) -> Result<BotItem, BotError> {
    let mut item = get(store, id)?;
    let before = item.status.clone();
    apply(&mut item, change)?;
    let (kind, text) = if item.status != before {
        let said = if item.ask.is_empty() {
            &item.note
        } else {
            &item.ask
        };
        (
            "status",
            format!("{} {said}", item.status.as_str()).trim().to_owned(),
        )
    } else {
        ("edited", String::new())
    };
    store
        .db()
        .with(|c| {
            write(c, &item)?;
            // A new status is news whatever was put off before.
            if item.status != before {
                c.execute(
                    "UPDATE bot_items SET snoozed_until = NULL WHERE item_id = ?1",
                    params![item.id],
                )?;
            }
            event(c, &item.id, kind, actor, &text)
        })
        .map_err(db_failed)?;
    told(store, &item.id)
}

pub fn comment(store: &Store, id: &str, text: &str, actor: &str) -> Result<BotItem, BotError> {
    let item = get(store, id)?;
    let text = clipped(text, MAX_TEXT);
    if text.is_empty() {
        return Err(error("Say something in the comment."));
    }
    store
        .db()
        .with(|c| event(c, &item.id, "commented", actor, &text))
        .map_err(db_failed)?;
    told(store, &item.id)
}

pub fn link(store: &Store, id: &str, kind: &str, value: &str, actor: &str) -> Result<(), BotError> {
    let item = get(store, id)?;
    if !["thread", "pr", "url", "file", "task"].contains(&kind) || value.trim().is_empty() {
        return Err(error(
            "A link is a thread, pr, url, file or task, with its value.",
        ));
    }
    let value = clipped(value, MAX_TEXT);
    store
        .db()
        .with(|c| {
            let added = c.execute(
                "INSERT OR IGNORE INTO bot_item_links (item_id, kind, value) VALUES (?1, ?2, ?3)",
                params![item.id, kind, value],
            )?;
            if added > 0 {
                event(c, &item.id, "linked", actor, &format!("{kind} {value}"))?;
            }
            Ok(())
        })
        .map_err(db_failed)?;
    super::changed();
    Ok(())
}

/// Puts an item off until a time, or (`None`) brings it back.
pub fn snooze(store: &Store, id: &str, until: Option<&str>) -> Result<BotItem, BotError> {
    let item = get(store, id)?;
    let until = until
        .map(|until| {
            crate::time_fmt::millis_from_iso(until)
                .map(crate::time_fmt::iso_from_millis)
                .ok_or_else(|| error("`until` is not a time."))
        })
        .transpose()?;
    store
        .db()
        .with(|c| {
            c.execute(
                "UPDATE bot_items SET snoozed_until = ?2 WHERE item_id = ?1",
                params![item.id, until],
            )?;
            event(
                c,
                &item.id,
                "snoozed",
                OWNER,
                until.as_deref().unwrap_or("woken"),
            )
        })
        .map_err(db_failed)?;
    told(store, &item.id)
}

pub fn mark_seen(store: &Store, id: &str) -> Result<(), BotError> {
    let item = get(store, id)?;
    store
        .db()
        .with(|c| {
            c.execute(
                "UPDATE bot_items SET owner_seen_event_id = last_event_id WHERE item_id = ?1",
                params![item.id],
            )
        })
        .map_err(db_failed)?;
    super::changed();
    Ok(())
}

pub fn inbox(store: &Store) -> Result<BotInbox, BotError> {
    let items = select(
        store,
        "status = 'needs_you' AND (snoozed_until IS NULL OR snoozed_until <= ?1)",
        params![now()],
    )?;
    let open_suggestions: i64 = store
        .db()
        .with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM bot_suggestions WHERE status = 'open'",
                [],
                |r| r.get(0),
            )
        })
        .map_err(db_failed)?;
    Ok(BotInbox {
        items,
        open_suggestions: u64::try_from(open_suggestions).unwrap_or(0),
    })
}

/// What a bot asks its owner, for a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub bot_name: String,
    pub thread_id: String,
    pub project_id: String,
    pub body: String,
}

/// The questions asked since `seen` was last brought up to date, which this
/// does.
pub fn newly_asked(store: &Store, seen: &mut HashSet<(String, String)>) -> Vec<Asking> {
    let Ok(waiting) = inbox(store) else {
        return vec![];
    };
    let now: HashSet<(String, String)> = waiting
        .items
        .iter()
        .map(|item| (item.id.clone(), item.ask.clone()))
        .collect();
    let new = waiting
        .items
        .into_iter()
        .filter(|item| !seen.contains(&(item.id.clone(), item.ask.clone())));
    let asked = new
        .filter_map(|item| {
            let bot = super::find(store, &item.bot_id).ok()??;
            // Muting a bot is muting its chat, so the notice is the chat's.
            let thread = bot.home_thread_id.as_ref().or(item.thread_id.as_ref())?;
            let project = store.app_thread(thread.as_str()).ok()??.project_id;
            Some(Asking {
                thread_id: thread.as_str().to_owned(),
                project_id: project.as_str().to_owned(),
                body: crate::util::clip(&format!("Needs you: {}", item.ask), 240).to_owned(),
                bot_name: bot.name,
            })
        })
        .collect();
    *seen = now;
    asked
}

/// The owner's answer: recorded, and sent to the thread that asked, waking it.
pub async fn answer(state: &SharedState, id: &str, text: &str) -> Result<BotItem, BotError> {
    let item = get(&state.store, id)?;
    let text = clipped(text, MAX_TEXT);
    if text.is_empty() {
        return Err(error("Say your answer."));
    }
    let thread = match item.thread_id.as_ref().filter(|t| {
        state
            .store
            .app_thread(t.as_str())
            .ok()
            .flatten()
            .is_some_and(|thread| thread.deleted_at.is_none() && thread.archived_at.is_none())
    }) {
        Some(thread) => thread.as_str().to_owned(),
        None => super::open_chat(state, &item.bot_id, false).await?,
    };
    let command = format!("bot-answer:{}", crate::util::new_uuid());
    #[expect(
        clippy::disallowed_types,
        clippy::disallowed_macros,
        reason = "a command in its wire form"
    )]
    let message = serde_json::json!({
        "type": "message.dispatch",
        "commandId": command,
        "threadId": thread,
        "messageId": format!("message:{command}"),
        "text": format!("My answer on item #{} ({}), which asked \"{}\":\n{text}", item.number, item.title, item.ask),
        "attachments": [],
        "createdBy": "user",
        "creationSource": "server",
        // The owner is behind it: it may run on their subscription.
        "attended": true,
        "dispatchMode": { "type": "queue_after_active" },
    });
    crate::rpc::shell::dispatch_command(&state.orchestrator, message)
        .await
        .map_err(|e| error(format!("Could not send the answer: {e:?}")))?;
    state
        .store
        .db()
        .with(|c| event(c, &item.id, "commented", OWNER, &text))
        .map_err(db_failed)?;
    set(
        &state.store,
        &item.id,
        ItemChange {
            status: Some(BotItemStatus::Working),
            ..ItemChange::default()
        },
        OWNER,
    )
}

fn suggestion_row(r: &Row<'_>) -> rusqlite::Result<BotSuggestion> {
    Ok(BotSuggestion {
        id: r.get(0)?,
        bot_id: r.get(1)?,
        title: r.get(2)?,
        why: r.get(3)?,
        ask: r.get(4)?,
        link: r.get(5)?,
        status: r.get(6)?,
        started_thread_id: r.get::<_, Option<String>>(7)?.map(Into::into),
        created_at: r.get::<_, String>(8)?.into(),
    })
}

const SUGGESTION: &str = "id, bot_id, title, why, ask, link, status, started_thread_id, created_at";

/// The suggestions still open, of one bot or of all.
pub fn suggestions(store: &Store, bot: Option<&str>) -> Result<Vec<BotSuggestion>, BotError> {
    store
        .db()
        .with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {SUGGESTION} FROM bot_suggestions WHERE status = 'open' AND (?1 IS NULL OR bot_id = ?1)
                 ORDER BY created_at DESC, rowid DESC LIMIT 100"
            ))?;
            st.query_map(params![bot], suggestion_row)?.collect()
        })
        .map_err(db_failed)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewSuggestion {
    pub title: String,
    pub why: String,
    pub ask: String,
    /// The same thing suggested again has the same key.
    pub dedupe_key: Option<String>,
    pub link: Option<String>,
}

/// Adds a suggestion, unless its key or link was suggested before (whatever
/// the owner did with it). `false` then.
pub fn suggest(store: &Store, bot: &str, new: NewSuggestion) -> Result<bool, BotError> {
    let title = clipped(&new.title, MAX_TITLE);
    let ask = clipped(&new.ask, MAX_TEXT);
    if title.is_empty() || ask.is_empty() {
        return Err(error(
            "A suggestion needs a title and what to ask if started.",
        ));
    }
    let given = |text: Option<String>| {
        text.map(|t| clipped(&t, MAX_TITLE))
            .filter(|t| !t.is_empty())
    };
    let key = given(new.dedupe_key).or_else(|| Some(title.to_lowercase()));
    let link = given(new.link);
    let added = store
        .db()
        .with(|c| {
            let known: Option<i64> = c
                .query_row(
                    "SELECT 1 FROM bot_suggestions WHERE bot_id = ?1 AND (dedupe_key = ?2 OR (?3 IS NOT NULL AND link = ?3))",
                    params![bot, key, link],
                    |r| r.get(0),
                )
                .optional()?;
            if known.is_some() {
                return Ok(false);
            }
            c.execute(
                "INSERT INTO bot_suggestions (id, bot_id, title, why, ask, dedupe_key, link, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8)",
                params![crate::util::new_uuid(), bot, title, clipped(&new.why, MAX_TEXT), ask, key, link, now()],
            )?;
            Ok(true)
        })
        .map_err(db_failed)?;
    if added {
        super::changed();
    }
    Ok(added)
}

fn suggestion(store: &Store, id: &str) -> Result<BotSuggestion, BotError> {
    store
        .db()
        .with(|c| {
            c.query_row(
                &format!("SELECT {SUGGESTION} FROM bot_suggestions WHERE id = ?1"),
                params![id],
                suggestion_row,
            )
            .optional()
        })
        .map_err(db_failed)?
        .ok_or_else(|| error("That suggestion is gone."))
}

fn decide(store: &Store, id: &str, status: &str, thread: Option<&str>) -> Result<(), BotError> {
    store
        .db()
        .with(|c| {
            c.execute(
                "UPDATE bot_suggestions SET status = ?2, started_thread_id = ?3 WHERE id = ?1",
                params![id, status, thread],
            )
        })
        .map_err(db_failed)?;
    super::changed();
    Ok(())
}

pub fn dismiss(store: &Store, id: &str) -> Result<(), BotError> {
    suggestion(store, id)?;
    decide(store, id, "dismissed", None)
}

/// Starts a suggestion in a thread of the bot's own.
pub async fn start(state: &SharedState, id: &str) -> Result<String, BotError> {
    let one = suggestion(&state.store, id)?;
    if one.status != "open" {
        return Err(error("That suggestion was already decided."));
    }
    let bot: Bot = super::get(&state.store, &one.bot_id)?;
    let project_id = super::workspace::ensure(&state.store, &bot)?.into();
    let launched = state
        .orchestrator
        .launch_thread_attended(
            ThreadLaunchInput {
                command_id: format!("bot-suggestion:{id}").into(),
                creation_source: None,
                thread_id: None,
                reuse_existing_thread: None,
                project_id,
                title: one.title.clone(),
                generate_title: None,
                model_selection: bot.model_selection.clone(),
                runtime_mode: bot.runtime_mode.clone(),
                interaction_mode: InteractionMode::Default,
                workspace_strategy: WorkspaceStrategy::Root { branch: None },
                initial_message: Some(InitialMessage {
                    message_id: None,
                    text: one.ask.clone(),
                    context: None,
                    attachments: vec![],
                    output_schema: None,
                }),
                issue: None,
                created_by: None,
                delegated_from: None,
            },
            true,
        )
        .await
        .map_err(|e| error(format!("Could not start it: {e}")))?;
    let thread = launched.thread_id.as_str().to_owned();
    decide(&state.store, id, "started", Some(&thread))?;
    Ok(thread)
}

/// Forgets a deleted bot's work.
pub fn drop_bot(store: &Store, bot: &str) {
    let dropped = store.db().with(|c| {
        for table in ["bot_item_events", "bot_item_links"] {
            c.execute(
                &format!("DELETE FROM {table} WHERE item_id IN (SELECT item_id FROM bot_items WHERE bot_id = ?1)"),
                params![bot],
            )?;
        }
        for table in ["bot_items", "bot_suggestions", "bot_loops"] {
            c.execute(&format!("DELETE FROM {table} WHERE bot_id = ?1"), params![bot])?;
        }
        Ok(())
    });
    if let Err(e) = dropped {
        tracing::warn!(%bot, "could not drop a deleted bot's work: {e}");
    }
}
