//! `bot_*`: the bots of this server, for an agent.

use super::{Call, one_of, s, tool};
use crate::bots::items::{self, ItemChange};
use crate::bots::memory::{self, Actor};
use crate::bots::waits;
use crate::wire::shell::ProjectShell;
use domovoi_model::typed::{AppThread, Bot, RuntimeMode, WorkspaceStrategy};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn tools() -> Vec<Value> {
    vec![
        tool(
            "bot_list",
            "The bots of this server: persistent agents with a home folder, a persona and a memory of their own.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "bot_show",
            "One bot: how it runs, its chat, its home folder and its SOUL.md.",
            json!({ "botId": s("The bot's id or slug, from bot_list.") }),
            &["botId"],
            true,
        ),
        tool(
            "bot_item_add",
            "In a bot's chat: keep track of a piece of work. `needs_you` with `ask` puts it in the owner's inbox.",
            item_fields(),
            &["title"],
            false,
        ),
        tool(
            "bot_item_list",
            "In a bot's chat: your work items.",
            json!({ "closed": json!({ "type": "boolean", "description": "Include done and canceled ones." }) }),
            &[],
            true,
        ),
        tool(
            "bot_item_show",
            "In a bot's chat: one item with its history and links.",
            json!({ "item": s("Its id or #number.") }),
            &["item"],
            true,
        ),
        tool(
            "bot_item_set",
            "In a bot's chat: change an item, such as its status.",
            item_fields(),
            &["item"],
            false,
        ),
        tool(
            "bot_item_comment",
            "In a bot's chat: note progress on an item.",
            json!({ "item": s("Its id or #number."), "text": s("The note.") }),
            &["item", "text"],
            false,
        ),
        tool(
            "bot_item_link",
            "In a bot's chat: link an item to a thread, PR, URL, file or task.",
            json!({ "item": s("Its id or #number."), "kind": one_of(&["thread", "pr", "url", "file", "task"], "What it is."), "value": s("The id, URL or path.") }),
            &["item", "kind", "value"],
            false,
        ),
        tool(
            "bot_suggest",
            "In a bot's chat: propose work the owner can start with one tap. Something suggested before is not added again.",
            json!({ "title": s("Short."), "why": s("Why it matters."), "ask": s("The message that would start it."), "dedupeKey": s("A stable name for the thing."), "link": s("A URL or file.") }),
            &["title", "why", "ask"],
            false,
        ),
        tool(
            "bot_wait",
            "In a bot's chat: be woken here once something happens, instead of checking again and again: a `time`, a `thread` that stops working, or news of a `pull_request` (checks failed, a review, a merge) a thread is linked to. End your turn after it.",
            json!({
                "for": one_of(&["time", "thread", "pull_request"], "What to wait for."),
                "target": s("An ISO 8601 time with its offset, a thread's id, or owner/repository#12."),
                "note": s("What you mean to do then: you read it when you are woken."),
            }),
            &["for", "target", "note"],
            false,
        ),
        tool(
            "bot_wait_list",
            "In a bot's chat: what you wait for.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "bot_wait_cancel",
            "In a bot's chat: stop waiting for something.",
            json!({ "waitId": s("From bot_wait_list.") }),
            &["waitId"],
            false,
        ),
        tool(
            "project_list",
            "In a bot's chat: the projects you may start work in, with `delegate_task` and its `projectId`.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "bot_memory_read",
            "In a bot's chat: your MEMORY.md as it is now.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "bot_memory_add",
            "In a bot's chat: remember one durable fact or owner decision, newest first.",
            json!({ "fact": s("One line.") }),
            &["fact"],
            false,
        ),
        tool(
            "bot_memory_forget",
            "In a bot's chat: take a fact out of MEMORY.md into memory/archive.md. Deleting the line from the file does not: it is put back.",
            json!({ "fact": s("The line, or words only one line has.") }),
            &["fact"],
            false,
        ),
    ]
}

pub async fn call(c: &Call<'_>, name: &str) -> Option<Result<Value, String>> {
    Some(match name {
        "bot_list" => list(c),
        "bot_show" => show(c),
        "bot_item_add" => own(c).and_then(|bot| {
            let change = item_change(c)?;
            items::add(
                c.store(),
                &bot.id,
                Some(&c.caller.thread_id),
                change,
                items::BOT,
            )
            .map(|item| json!(item))
            .map_err(|e| e.message)
        }),
        "bot_item_list" => own(c).and_then(|bot| {
            let closed = c.args["closed"].as_bool() == Some(true);
            items::list(c.store(), &bot.id, closed)
                .map(|items| json!({ "items": items }))
                .map_err(|e| e.message)
        }),
        "bot_item_show" => own_item(c).and_then(|item| {
            items::show(c.store(), &item)
                .map(|detail| json!(detail))
                .map_err(|e| e.message)
        }),
        "bot_item_set" => own_item(c).and_then(|item| {
            items::set(c.store(), &item, item_change(c)?, items::BOT)
                .map(|item| json!(item))
                .map_err(|e| e.message)
        }),
        "bot_item_comment" => own_item(c).and_then(|item| {
            items::comment(c.store(), &item, &c.required("text")?, items::BOT)
                .map(|item| json!(item))
                .map_err(|e| e.message)
        }),
        "bot_item_link" => own_item(c).and_then(|item| {
            items::link(
                c.store(),
                &item,
                &c.required("kind")?,
                &c.required("value")?,
                items::BOT,
            )
            .map(|()| json!({ "linked": true }))
            .map_err(|e| e.message)
        }),
        "bot_suggest" => own(c).and_then(|bot| {
            let new = items::NewSuggestion::deserialize(c.args).map_err(|e| e.to_string())?;
            items::suggest(c.store(), &bot.id, new)
                .map(|added| json!({ "added": added }))
                .map_err(|e| e.message)
        }),
        "bot_wait" => own(c).and_then(|bot| {
            waits::add(
                c.store(),
                &bot.id,
                &c.caller.thread_id,
                &c.required("for")?,
                &c.required("target")?,
                &c.required("note")?,
                c.attended(),
            )
            .map(|wait| json!(wait))
            .map_err(|e| e.message)
        }),
        "bot_wait_list" => own(c).and_then(|bot| {
            waits::list(c.store(), &bot.id)
                .map(|waits| json!({ "waits": waits }))
                .map_err(|e| e.message)
        }),
        "bot_wait_cancel" => own(c).and_then(|bot| {
            waits::cancel(c.store(), &bot.id, &c.required("waitId")?)
                .map(|canceled| json!({ "canceled": canceled }))
                .map_err(|e| e.message)
        }),
        "project_list" => projects(c).await,
        "bot_memory_read" => own(c).and_then(|bot| {
            memory::read(c.store(), &bot)
                .map(|m| json!(m))
                .map_err(|e| e.message)
        }),
        "bot_memory_add" => own(c).and_then(|bot| {
            let fact = c.required("fact")?;
            let run = (!is_main(c, &bot)).then_some(c.caller.thread.title.as_str());
            memory::add(c.store(), &bot, &fact, Actor::Bot, run).map_err(|e| e.message)?;
            Ok(json!({ "added": true }))
        }),
        "bot_memory_forget" => own(c).and_then(|bot| {
            if !is_main(c, &bot) {
                return Err(
                    "Only your main chat can forget something. Say there what should go.".into(),
                );
            }
            let fact = c.required("fact")?;
            let line = memory::forget(c.store(), &bot, &fact, Actor::Bot).map_err(|e| e.message)?;
            Ok(json!({ "forgot": line }))
        }),
        _ => return None,
    })
}

/// The bot whose thread the caller is. Only it changes its own memory: another
/// thread's agent, which may have read anything, does not.
fn own(c: &Call<'_>) -> Result<Bot, String> {
    c.caller
        .bot
        .clone()
        .ok_or_else(|| "Only a bot's own threads can use its memory.".to_owned())
}

/// Whether the caller is the bot's main chat, not a run beside it.
fn is_main(c: &Call<'_>, bot: &Bot) -> bool {
    bot.home_thread_id
        .as_ref()
        .is_some_and(|chat| chat.as_str() == c.caller.thread_id)
}

fn item_fields() -> Value {
    json!({
        "item": s("For a change: its id or #number."),
        "title": s("Short."), "description": s("Detail."), "doneMeans": s("When it is done."),
        "status": one_of(&["planned", "working", "waiting", "needs_you", "done", "canceled"], "`waiting` needs `note`, `needs_you` needs `ask`."),
        "ask": s("What you need from the owner."),
        "options": json!({ "type": "array", "items": { "type": "string" }, "description": "Answers to pick from." }),
        "note": s("What it waits for, or why it closed."),
    })
}

fn item_change(c: &Call<'_>) -> Result<ItemChange, String> {
    ItemChange::deserialize(c.args).map_err(|e| e.to_string())
}

/// The id of the item the call names, one of the caller's bot's.
fn own_item(c: &Call<'_>) -> Result<String, String> {
    let bot = own(c)?;
    let named = c.required("item")?;
    let item = items::get(c.store(), &named).map_err(|e| e.message)?;
    if item.bot_id != bot.id {
        return Err(format!("There is no item {named}."));
    }
    Ok(item.id)
}

fn list(c: &Call<'_>) -> Result<Value, String> {
    let bots = crate::bots::list(c.store()).map_err(|e| e.message)?;
    let bots: Vec<Value> = bots
        .iter()
        .map(|b| json!({ "botId": b.id, "slug": b.slug, "name": b.name, "paused": b.paused, "chatThreadId": b.home_thread_id }))
        .collect();
    Ok(json!({ "bots": bots }))
}

fn show(c: &Call<'_>) -> Result<Value, String> {
    let id = c.required("botId")?;
    let bot = crate::bots::get(c.store(), &id).map_err(|e| e.message)?;
    let soul = crate::bots::soul(c.store(), &bot.id).map_err(|e| e.message)?;
    Ok(json!({ "bot": bot, "soul": soul }))
}

/// The projects a bot may start work in: the one it is linked to, or every
/// one, unless its owner keeps it to the first.
fn reachable(store: &crate::store::Store, bot: &Bot) -> Result<Vec<ProjectShell>, String> {
    let projects = store.list_projects().map_err(|e| e.to_string())?;
    let linked = bot.project_id.as_ref().map(|p| p.as_str());
    Ok(projects
        .into_iter()
        .filter(|p| p.bot_id.is_none() && p.archived_at.is_none())
        .filter(|p| bot.own_project_only != Some(true) || linked == Some(p.id.as_str()))
        .collect())
}

async fn projects(c: &Call<'_>) -> Result<Value, String> {
    let bot = own(c)?;
    let mut out = vec![];
    for p in reachable(c.store(), &bot)? {
        let repository = crate::vcs::default_branch_for(&p.workspace_root).await;
        let linked = bot.project_id.as_ref().is_some_and(|l| l.as_str() == p.id);
        out.push(
            json!({ "projectId": p.id, "title": p.title, "workspaceRoot": p.workspace_root,
            "repository": repository.is_some(), "linked": linked }),
        );
    }
    Ok(json!({ "projects": out }))
}

/// What a `projectId` says for the bot's own folder.
const OWN_FOLDER: &str = "own_folder";

/// Where the work a caller hands over goes: for a bot the project it names,
/// else the one it is linked to; for anyone else their own.
pub(super) fn target_project(
    store: &crate::store::Store,
    bot: Option<&Bot>,
    own: &str,
    asked: Option<&str>,
) -> Result<String, String> {
    let Some(bot) = bot else {
        return match asked {
            Some(asked) if asked != own => {
                Err("Only a bot can start work in another project.".into())
            }
            _ => Ok(own.to_owned()),
        };
    };
    if asked == Some(OWN_FOLDER) {
        return Ok(own.to_owned());
    }
    let may = reachable(store, bot)?;
    match asked.or_else(|| bot.project_id.as_ref().map(|p| p.as_str())) {
        Some(asked) => {
            let named: Vec<&ProjectShell> = may
                .iter()
                .filter(|p| p.id == asked || p.title.eq_ignore_ascii_case(asked))
                .collect();
            match named.as_slice() {
                [one] => Ok(one.id.clone()),
                [] if bot.own_project_only == Some(true) => Err(
                    "Your owner lets you start work only in the project you are linked to.".into(),
                ),
                [] => Err(format!("There is no project {asked}; see project_list.")),
                _ => Err(format!(
                    "Several projects are called {asked}: give its projectId from project_list."
                )),
            }
        }
        None => Err(format!(
            "Say which project: `projectId` from project_list, or \"{OWN_FOLDER}\" for work in your own folder. If it is not clear from the chat, ask your owner."
        )),
    }
}

/// Where a bot's worker works when the bot did not say: a worktree of its own
/// in a repository, else the project's folder.
pub(super) async fn worker_folder(folder: &str) -> WorkspaceStrategy {
    if crate::vcs::default_branch_for(folder).await.is_some() {
        WorkspaceStrategy::Worktree {
            base_ref: "HEAD".into(),
            branch: None,
            start_from_origin: None,
        }
    } else {
        WorkspaceStrategy::Root { branch: None }
    }
}

/// Refuses a bot that would give a worker more than it has itself.
pub(super) fn within_reach(
    bot: Option<&Bot>,
    has: &RuntimeMode,
    asked: &RuntimeMode,
) -> Result<(), String> {
    let rank = super::tasks::runtime_rank;
    let Some(bot) = bot else {
        return Ok(());
    };
    let most = if rank(has) < rank(&bot.runtime_mode) {
        has
    } else {
        &bot.runtime_mode
    };
    if rank(asked) > rank(most) {
        return Err(format!(
            "A worker may do no more than you may: runtimeMode can be at most {}.",
            most.as_str()
        ));
    }
    Ok(())
}

/// Whether `thread_id` is a bot's chat, which any thread may hand something
/// to, unless the bot may do more than the thread that asks. `None` for any
/// other thread.
pub(super) fn may_be_told(
    store: &crate::store::Store,
    asking: &AppThread,
    thread_id: &str,
) -> Result<Option<()>, String> {
    let Some(bot) = crate::bots::by_thread(store, thread_id).map_err(|e| e.message)? else {
        return Ok(None);
    };
    if bot.paused {
        return Err(format!("{} is paused.", bot.name));
    }
    let rank = super::tasks::runtime_rank;
    if rank(&bot.runtime_mode) > rank(&asking.runtime_mode) {
        return Err(format!(
            "{} may do more than this thread may, so it takes requests from its owner only.",
            bot.name
        ));
    }
    Ok(Some(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::{CreateInput, UpdateInput, create, update};

    fn project(store: &crate::store::Store, id: &str, title: &str) {
        let shell = crate::rpc::projects::new_project_shell(
            id.into(),
            title.into(),
            format!("/code/{id}"),
            None,
        );
        store.create_project(shell, None).unwrap();
    }

    #[test]
    fn a_bot_works_where_its_owner_lets_it() {
        let userdata =
            std::env::temp_dir().join(format!("domovoi-reach-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&userdata).unwrap();
        let store = crate::store::Store::new(crate::db::Db::open_in_memory().unwrap())
            .with_blobs(&userdata);
        project(&store, "site", "Site");
        project(&store, "api", "API");
        let input: CreateInput = serde_json::from_value(json!({
            "name": "Hand", "modelSelection": { "instanceId": "codex", "model": "gpt-6" },
        }))
        .unwrap();
        let bot = create(&store, input).unwrap();
        let target = |bot: &Bot, asked| target_project(&store, Some(bot), "home", asked);
        assert!(
            target(&bot, None).unwrap_err().contains("project_list"),
            "it asks"
        );
        assert_eq!(target(&bot, Some("site")).unwrap(), "site");
        assert_eq!(target(&bot, Some("Api")).unwrap(), "api", "by its name");
        assert_eq!(target(&bot, Some(OWN_FOLDER)).unwrap(), "home");
        assert!(target(&bot, Some("nowhere")).is_err());

        let change =
            |v: Value| update(&store, serde_json::from_value::<UpdateInput>(v).unwrap()).unwrap();
        let bot = change(json!({ "id": bot.id, "projectId": "site", "ownProjectOnly": true }));
        assert_eq!(target(&bot, None).unwrap(), "site");
        assert!(
            target(&bot, Some("api"))
                .unwrap_err()
                .contains("only in the project")
        );
        assert_eq!(target_project(&store, None, "home", None).unwrap(), "home");
        assert!(
            target_project(&store, None, "home", Some("api")).is_err(),
            "no bot"
        );

        let (asks, edits, full) = (
            RuntimeMode::ApprovalRequired,
            RuntimeMode::AutoAcceptEdits,
            RuntimeMode::FullAccess,
        );
        assert!(within_reach(Some(&bot), &edits, &edits).is_ok());
        assert!(within_reach(Some(&bot), &edits, &full).is_err());
        assert!(
            within_reach(Some(&bot), &full, &full).is_err(),
            "the bot's own is the limit too"
        );
        assert!(within_reach(Some(&bot), &asks, &edits).is_err());
        assert!(within_reach(None, &asks, &full).is_ok());
        let _ = std::fs::remove_dir_all(&userdata);
    }
}
