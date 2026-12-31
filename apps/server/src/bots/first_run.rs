//! A new bot's first conversation: it says hello and asks one question, its
//! owner answers, and it does one small piece of the work. Over once that
//! answer was handled. What it is told then goes with the turns themselves,
//! so no later turn carries it.

use super::{BotError, error, templates};
use crate::state::SharedState;
use crate::store::Store;
use domovoi_model::typed::command::MessageDispatch;
use domovoi_model::typed::{
    Actor, BOT_FIRST_MESSAGE, Bot, ConversationMessage, CreationSource, MessageRole, Run,
    RunStatus, ServerProviderState,
};
use std::sync::Arc;

/// What a chat holds of its first conversation.
struct Talk {
    messages: Vec<Arc<ConversationMessage>>,
    runs: Vec<Arc<Run>>,
}

impl Talk {
    fn read(store: &Store, thread_id: &str) -> Result<Self, BotError> {
        fn failed(e: impl std::fmt::Display) -> BotError {
            error(format!("Could not read the bot's chat: {e}"))
        }
        Ok(Self {
            messages: store.records(thread_id).map_err(failed)?,
            runs: store.records(thread_id).map_err(failed)?,
        })
    }

    fn asked(&self) -> usize {
        let ids = self.messages.iter().map(|m| m.id.as_str());
        ids.filter(|id| id.starts_with(BOT_FIRST_MESSAGE)).count()
    }

    /// Whether the owner wrote anything.
    fn owner_spoke(&self) -> bool {
        self.messages
            .iter()
            .any(|m| m.role == MessageRole::User && m.created_by == Actor::User)
    }

    fn bot_spoke(&self) -> bool {
        self.messages
            .iter()
            .any(|m| m.role == MessageRole::Assistant && !m.text.trim().is_empty())
    }

    fn working(&self) -> bool {
        self.runs.iter().any(|run| {
            matches!(
                run.status,
                RunStatus::Queued
                    | RunStatus::Preparing
                    | RunStatus::Starting
                    | RunStatus::Running
                    | RunStatus::Waiting
            )
        })
    }

    /// Whether a run on something the owner wrote came to its end.
    fn owner_answered(&self) -> bool {
        let by_owner = |run: &Run| {
            self.messages.iter().any(|m| {
                m.role == MessageRole::User
                    && m.created_by == Actor::User
                    && m.id == run.user_message_id
            })
        };
        self.runs
            .iter()
            .any(|run| run.status == RunStatus::Completed && by_owner(run))
    }
}

/// The chat of a bot whose first conversation is not over.
fn new_chat(bot: &Bot) -> Option<&str> {
    let new = bot.first_run == Some(true);
    bot.home_thread_id
        .as_ref()
        .filter(|_| new)
        .map(|t| t.as_str())
}

/// Has a new bot say hello, once: not again after a restart, nor while it is
/// at it. `again` is the owner asking for it after it failed. Without an
/// agent that can run it waits, and [`super::watcher`] tries later: whether
/// it still waits is the answer.
pub async fn greet(state: &SharedState, id: &str, again: bool) -> Result<bool, BotError> {
    let bot = super::get(&state.store, id)?;
    let Some(thread_id) = new_chat(&bot) else {
        return Ok(false);
    };
    let provider = state
        .providers
        .cached_provider(bot.model_selection.instance_id.as_str())
        .await;
    let cannot = provider.is_some_and(|p| {
        !p.enabled
            || matches!(
                p.status,
                ServerProviderState::Error | ServerProviderState::Disabled
            )
    });
    if cannot {
        return if again {
            Err(error("Its agent can't run yet."))
        } else {
            Ok(true)
        };
    }
    let Some(ask) = asking(&state.store, &bot, thread_id, again)? else {
        return Ok(false);
    };
    state
        .orchestrator
        .dispatch(ask.into())
        .await
        .map(|_| false)
        .map_err(|e| error(format!("Could not start the first conversation: {e:?}")))
}

/// The hidden message that starts the conversation, unless it is under way.
/// Its id says which try it is, so the same one is never sent twice.
pub(super) fn asking(
    store: &Store,
    bot: &Bot,
    thread_id: &str,
    again: bool,
) -> Result<Option<MessageDispatch>, BotError> {
    let talk = Talk::read(store, thread_id)?;
    let tries = talk.asked();
    if talk.owner_spoke() || talk.bot_spoke() || talk.working() || (tries > 0 && !again) {
        return Ok(None);
    }
    let command = format!("bot-first:{thread_id}:{tries}");
    let mut message = MessageDispatch::new(
        command.as_str(),
        thread_id,
        format!("{BOT_FIRST_MESSAGE}{thread_id}:{tries}"),
        format!("Say hello to your owner as {}.", bot.name),
        Actor::System,
        CreationSource::Server,
    );
    // The owner made the bot just now.
    message.attended = Some(true);
    Ok(Some(message))
}

/// What the bot is told ahead of a turn of its first conversation, the turn
/// that answers the message `asked`. Its owner may have written before it
/// said hello, so what is in the chat by now does not tell.
pub(super) fn note(store: &Store, thread_id: &str, asked: &str) -> Option<String> {
    let bot = super::by_thread(store, thread_id).ok().flatten()?;
    if new_chat(&bot) != Some(thread_id) {
        return None;
    }
    Some(if !asked.starts_with(BOT_FIRST_MESSAGE) {
        "[This is your first conversation, and your owner has written to you. Do one small piece of what they want now, reading only, and show what came of it. Then write what you learned about your job and how they like it into SOUL.md, and say so in one line. If the work repeats, offer one automation and set it up only when they agree.]".into()
    } else {
        format!(
            "[This is your first conversation, and you begin it. Greet your owner in two or three short sentences, in the voice your SOUL.md gives you, and end with exactly one question: {} Use no tools, run no commands, and do not list what you can do.]",
            question(&store_soul(store, &bot), bot.template_id.as_deref())
        )
    })
}

fn store_soul(store: &Store, bot: &Bot) -> String {
    super::soul(store, &bot.id).unwrap_or_default()
}

/// What it asks first: its template's question, the one thing it needs to
/// start on what the owner described, or what it is for.
fn question(soul: &str, template: Option<&str>) -> String {
    if let Some(opening) = templates::opening(template) {
        return format!("\"{opening}\", or what you need more, going by your SOUL.md.");
    }
    if soul == templates::soul(None) {
        "what they would like you to take care of.".into()
    } else {
        "the one thing you most need to know to start on what your SOUL.md describes.".into()
    }
}

/// Ends the first conversation once the owner's first message was handled.
pub(super) fn settle(store: &Store, thread_id: &str) -> Result<(), BotError> {
    let Some(mut bot) = super::by_thread(store, thread_id)? else {
        return Ok(());
    };
    if new_chat(&bot).is_none() || !Talk::read(store, thread_id)?.owner_answered() {
        return Ok(());
    }
    bot.first_run = None;
    super::save(store, &bot)?;
    super::changed();
    Ok(())
}
