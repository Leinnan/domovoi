//! A bot's own workspace: a project over its home folder, marked with the
//! bot's id and shown nowhere as a project. Its chat, its automations' runs
//! and its suggestions are threads there, so files, terminals and agent tools
//! find the bot's folder the way they find any project's.

use super::{BotError, error, one, save};
use crate::orchestration::commands::Orchestrator;
use crate::store::Store;
use crate::wire::shell::ProjectShell;
use domovoi_model::typed::command::ThreadProjectAdoptFolder;
use domovoi_model::typed::{
    AppThread, Bot, BotPastThread, ConversationMessage, ParentRelationship, Run,
};

fn unread(e: impl std::fmt::Display) -> BotError {
    error(format!("Could not use the bot's workspace: {e}"))
}

/// The bot's workspace, if it was made.
pub fn find(store: &Store, bot_id: &str) -> Result<Option<ProjectShell>, BotError> {
    let projects = store.list_projects().map_err(unread)?;
    Ok(projects
        .into_iter()
        .find(|p| p.bot_id.as_deref() == Some(bot_id)))
}

/// The bot's workspace, made when it has none and kept at its name and folder.
/// A project someone made over that folder becomes it.
pub fn ensure(store: &Store, bot: &Bot) -> Result<String, BotError> {
    let projects = store.list_projects().map_err(unread)?;
    let found = projects
        .iter()
        .find(|p| p.bot_id.as_deref() == Some(bot.id.as_str()))
        .or_else(|| {
            projects
                .iter()
                .find(|p| crate::util::same_folder(&p.workspace_root, &bot.home_path))
        });
    let command = |what: &str| format!("bot-workspace-{what}:{}", crate::util::new_uuid());
    let Some(found) = found else {
        let id = crate::util::new_uuid();
        let mut made = crate::rpc::projects::new_project_shell(
            id.clone(),
            bot.name.clone(),
            bot.home_path.clone(),
            None,
        );
        made.bot_id = Some(bot.id.clone());
        store
            .create_project(made, Some(&command("create")))
            .map_err(unread)?;
        return Ok(id);
    };
    let mut kept = found.clone();
    kept.bot_id = Some(bot.id.clone());
    kept.title.clone_from(&bot.name);
    kept.workspace_root.clone_from(&bot.home_path);
    if kept != *found {
        kept.updated_at = crate::time_fmt::iso_now();
        store
            .update_project(kept, Some(&command("update")))
            .map_err(unread)?;
    }
    Ok(found.id.clone())
}

/// Puts the workspace of a deleted bot away. Its record stays for the threads
/// that were in it, still hidden.
pub fn retire(store: &Store, bot_id: &str) {
    let retired = find(store, bot_id).and_then(|found| {
        let Some(mut project) = found else {
            return Ok(());
        };
        let now = crate::time_fmt::iso_now();
        project.archived_at = Some(now.clone());
        project.updated_at = now;
        let command = format!("bot-workspace-retire:{}", crate::util::new_uuid());
        store
            .update_project(project, Some(&command))
            .map(drop)
            .map_err(unread)
    });
    if let Err(e) = retired {
        tracing::warn!(%bot_id, "could not put a deleted bot's workspace away: {}", e.message);
    }
}

/// Whether the thread is work that was handed over, or a subagent's: whoever
/// does it is not the bot it came from.
fn is_handed_over(thread: &AppThread) -> bool {
    thread.delegated_from.clone().flatten().is_some()
        || thread.lineage.relationship_to_parent == Some(ParentRelationship::Subagent)
}

/// The bot whose thread this is: its chat, a run of an automation, a started
/// suggestion or a side chat. None for work it handed over.
pub fn of_thread(store: &Store, thread_id: &str) -> Result<Option<Bot>, BotError> {
    if let Some(bot) = super::by_thread(store, thread_id)? {
        return Ok(Some(bot));
    }
    let Some(thread) = store.app_thread(thread_id).map_err(unread)? else {
        return Ok(None);
    };
    if is_handed_over(&thread) {
        return Ok(None);
    }
    let project = store
        .get_project(thread.project_id.as_str())
        .map_err(unread)?;
    match project.and_then(|p| p.bot_id) {
        Some(bot) => one(store, "bot_id", &bot),
        None => Ok(None),
    }
}

/// The threads in a bot's workspace that are not deleted.
pub fn threads(store: &Store, bot_id: &str) -> Result<Vec<AppThread>, BotError> {
    let Some(project) = find(store, bot_id)? else {
        return Ok(Vec::new());
    };
    let threads = store.app_threads().map_err(unread)?;
    Ok(threads
        .into_iter()
        .filter(|t| t.deleted_at.is_none() && t.project_id.as_str() == project.id)
        .collect())
}

/// Threads [`past`] lists.
const MAX_PAST: usize = 100;

/// What the bot did beside its chat, and its earlier chats, latest first.
pub fn past(store: &Store, bot: &Bot) -> Result<Vec<BotPastThread>, BotError> {
    let mut found: Vec<AppThread> = threads(store, &bot.id)?
        .into_iter()
        .filter(|t| bot.home_thread_id.as_ref() != Some(&t.id) && !is_handed_over(t))
        .collect();
    found.sort_by(|a, b| b.updated_at.as_str().cmp(a.updated_at.as_str()));
    found.truncate(MAX_PAST);
    found
        .into_iter()
        .map(|t| {
            let runs = store.records::<Run>(t.id.as_str()).map_err(unread)?;
            let messages = store
                .records::<ConversationMessage>(t.id.as_str())
                .map_err(unread)?;
            let said = crate::mcp::latest_reply(&messages).unwrap_or_default();
            Ok(BotPastThread {
                // Before chats had ids that say so, their title did.
                chat: t.id.as_str().contains(":chat-") || t.title == bot.name,
                status: crate::mcp::work_status(&runs).into(),
                said: crate::util::clip(crate::util::first_line(said.trim()), 200).to_owned(),
                archived: t.archived_at.is_some(),
                updated_at: t.updated_at.clone(),
                thread_id: t.id,
                title: t.title,
            })
        })
        .collect()
}

/// Gives every bot of an older server its workspace, and moves its chats and
/// automations there with their ids, their history and their folder. A chat
/// that worked in a project's own folder stays that project's thread, and the
/// bot opens a new one. Done again at every start: what is settled stays.
pub async fn settle_in(store: &Store, orchestrator: &Orchestrator) {
    let bots = match super::list(store) {
        Ok(bots) => bots,
        Err(e) => {
            tracing::warn!("could not look for bots to settle in: {}", e.message);
            return;
        }
    };
    for bot in bots {
        if let Err(e) = settle(store, orchestrator, bot.clone()).await {
            tracing::error!(bot = %bot.id, "could not give a bot its workspace: {}", e.message);
        }
    }
}

async fn settle(store: &Store, orchestrator: &Orchestrator, mut bot: Bot) -> Result<(), BotError> {
    let userdata = super::userdata(store)?;
    super::home::ensure(
        userdata,
        &bot,
        super::templates::soul(bot.template_id.as_deref()),
    )
    .map_err(super::io_failed("Could not make the bot's home"))?;
    let workspace = ensure(store, &bot)?;
    let outside: Vec<AppThread> = store
        .app_threads()
        .map_err(unread)?
        .into_iter()
        .filter(|t| t.deleted_at.is_none() && t.project_id.as_str() != workspace)
        .filter(|t| {
            t.worktree_path
                .as_deref()
                .is_some_and(|folder| crate::util::same_folder(folder, &bot.home_path))
        })
        .collect();
    for thread in outside {
        // The folder is the workspace's now: spelled as it is there.
        let adopt = ThreadProjectAdoptFolder {
            command_id: format!("bot-settle-in:{}", crate::util::new_uuid()).into(),
            thread_id: thread.id.clone(),
            project_id: workspace.as_str().into(),
        };
        match orchestrator.dispatch(adopt.into()).await {
            Ok(_) => {
                tracing::info!(bot = %bot.id, thread = %thread.id, "moved a bot's chat to its workspace")
            }
            Err(e) => {
                tracing::error!(bot = %bot.id, thread = %thread.id, "could not move a bot's chat to its workspace: {e:?}");
            }
        }
    }
    crate::scheduled_tasks::move_bot_tasks(store, &bot.id, &workspace);
    if let Some(chat) = bot.home_thread_id.clone() {
        let settled = store
            .app_thread(chat.as_str())
            .map_err(unread)?
            .is_some_and(|t| t.project_id.as_str() == workspace);
        if !settled {
            bot.home_thread_id = None;
            save(store, &bot)?;
        }
    }
    Ok(())
}
