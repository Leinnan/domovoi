//! `bots.*`: making, changing and deleting bots, their `SOUL.md`, and their chats.

use super::ConnCtx;
use crate::bots::items::{self, ItemChange};
use crate::bots::{self, BotError, CreateInput, UpdateInput, loops, memory};
use domovoi_model::typed::{
    Bot, BotItem, BotList, BotLookAround, BotMemoryRevision, BotPastThread, BotSuggestion,
    BotTemplate, BotTidyUp,
};
use domovoi_rpc::Router;
use futures::stream::{BoxStream, StreamExt};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize)]
struct IdInput {
    id: String,
}

#[derive(Deserialize)]
struct ChatInput {
    id: String,
    /// Put the chat it has away and start another.
    #[serde(default)]
    fresh: bool,
}

#[derive(Deserialize)]
struct DeleteInput {
    id: String,
    /// Remove the home folder rather than move it to `bots/.trash`.
    #[serde(default)]
    purge: bool,
}

#[derive(Deserialize)]
struct SoulInput {
    id: String,
    content: String,
    /// What the editor started from: the bot may have written it since.
    expected: Option<String>,
}

#[derive(Deserialize)]
struct MemoryContent {
    id: String,
    content: String,
    expected: Option<String>,
}

#[derive(Deserialize)]
struct MemoryFact {
    id: String,
    fact: String,
}

#[derive(Deserialize)]
struct MemoryRevisionId {
    id: String,
    revision: String,
}

#[derive(Serialize)]
struct MemoryHistory {
    revisions: Vec<BotMemoryRevision>,
}

#[derive(Deserialize)]
struct ItemList {
    id: String,
    #[serde(default)]
    closed: bool,
}

#[derive(Deserialize)]
struct ItemAdd {
    id: String,
    #[serde(flatten)]
    change: ItemChange,
}

#[derive(Deserialize)]
struct ItemSet {
    id: String,
    #[serde(flatten)]
    change: ItemChange,
}

#[derive(Deserialize)]
struct ItemText {
    id: String,
    text: String,
}

#[derive(Deserialize)]
struct ItemLinkInput {
    id: String,
    kind: String,
    value: String,
}

#[derive(Deserialize)]
struct Snooze {
    id: String,
    until: Option<String>,
}

#[derive(Deserialize)]
struct MaybeBot {
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TidyInput {
    id: String,
    tidy_up: BotTidyUp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookInput {
    id: String,
    look_around: BotLookAround,
}

#[derive(Serialize)]
struct History {
    threads: Vec<BotPastThread>,
}

#[derive(Serialize)]
struct Items {
    items: Vec<BotItem>,
}

#[derive(Serialize)]
struct OneItem {
    item: BotItem,
}

#[derive(Serialize)]
struct Suggestions {
    suggestions: Vec<BotSuggestion>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    thread_id: String,
}

#[derive(Serialize)]
struct Done {}

#[derive(Serialize)]
struct OneBot {
    bot: Bot,
}

#[derive(Serialize)]
struct Deleted {
    id: String,
}

#[derive(Serialize)]
struct Soul {
    content: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Chat {
    thread_id: String,
}

#[derive(Serialize)]
struct Templates {
    templates: Vec<BotTemplate>,
}

/// The full list, then again after every change.
fn subscribe(ctx: Arc<ConnCtx>) -> BoxStream<'static, Result<BotList, BotError>> {
    async_stream::stream! {
        // Subscribe before reading so concurrent changes are not missed.
        let mut changes = bots::subscribe();
        loop {
            yield bots::list(&ctx.state.store).map(|bots| BotList { bots });
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
    .boxed()
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.stream("bots.subscribe", |ctx: Arc<ConnCtx>, _input: IgnoredAny| {
        subscribe(ctx)
    })
    .unary(
        "bots.create",
        |ctx: Arc<ConnCtx>, input: CreateInput| async move {
            bots::create(&ctx.state.store, input).map(|bot| OneBot { bot })
        },
    )
    .unary(
        "bots.update",
        |ctx: Arc<ConnCtx>, input: UpdateInput| async move {
            bots::change(&ctx.state, input)
                .await
                .map(|bot| OneBot { bot })
        },
    )
    .unary(
        "bots.delete",
        |ctx: Arc<ConnCtx>, input: DeleteInput| async move {
            bots::remove(&ctx.state, &input.id, input.purge)
                .await
                .map(|bot| Deleted { id: bot.id })
        },
    )
    .unary(
        "bots.getSoul",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            bots::soul(&ctx.state.store, &input.id).map(|content| Soul { content })
        },
    )
    .unary(
        "bots.setSoul",
        |ctx: Arc<ConnCtx>, input: SoulInput| async move {
            bots::set_soul(
                &ctx.state.store,
                &input.id,
                &input.content,
                input.expected.as_deref(),
            )?;
            Ok::<_, BotError>(Soul {
                content: input.content,
            })
        },
    )
    .unary(
        "bots.openChat",
        |ctx: Arc<ConnCtx>, input: ChatInput| async move {
            bots::open_chat(&ctx.state, &input.id, input.fresh)
                .await
                .map(|thread_id| Chat { thread_id })
        },
    )
    .unary(
        "bots.greet",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            bots::first_run::greet(&ctx.state, &input.id, true)
                .await
                .map(|_| Done {})
        },
    )
    .unary(
        "bots.history",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            bots::workspace::past(&ctx.state.store, &bot).map(|threads| History { threads })
        },
    )
    .unary(
        "bots.memory.read",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            memory::read(&ctx.state.store, &bot)
        },
    )
    .unary(
        "bots.memory.edit",
        |ctx: Arc<ConnCtx>, input: MemoryContent| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            match &input.expected {
                Some(expected) => {
                    memory::edit_from(&ctx.state.store, &bot, &input.content, expected)?
                }
                None => memory::edit(&ctx.state.store, &bot, &input.content)?,
            }
            memory::read(&ctx.state.store, &bot)
        },
    )
    .unary(
        "bots.memory.forget",
        |ctx: Arc<ConnCtx>, input: MemoryFact| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            memory::forget(&ctx.state.store, &bot, &input.fact, memory::Actor::Owner)?;
            memory::read(&ctx.state.store, &bot)
        },
    )
    .unary(
        "bots.memory.history",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            memory::history(&ctx.state.store, &bot, 50).map(|revisions| MemoryHistory { revisions })
        },
    )
    .unary(
        "bots.memory.undo",
        |ctx: Arc<ConnCtx>, input: MemoryRevisionId| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            memory::undo(&ctx.state.store, &bot, &input.revision)?;
            memory::read(&ctx.state.store, &bot)
        },
    )
    .unary(
        "bots.items.add",
        |ctx: Arc<ConnCtx>, input: ItemAdd| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            items::add(&ctx.state.store, &bot.id, None, input.change, items::OWNER)
                .map(|item| OneItem { item })
        },
    )
    .unary(
        "bots.items.answer",
        |ctx: Arc<ConnCtx>, input: ItemText| async move {
            items::answer(&ctx.state, &input.id, &input.text)
                .await
                .map(|item| OneItem { item })
        },
    )
    .unary(
        "bots.items.comment",
        |ctx: Arc<ConnCtx>, input: ItemText| async move {
            items::comment(&ctx.state.store, &input.id, &input.text, items::OWNER)
                .map(|item| OneItem { item })
        },
    )
    .unary(
        "bots.items.inbox",
        |ctx: Arc<ConnCtx>, _: MaybeBot| async move { items::inbox(&ctx.state.store) },
    )
    .unary(
        "bots.items.link",
        |ctx: Arc<ConnCtx>, input: ItemLinkInput| async move {
            items::link(
                &ctx.state.store,
                &input.id,
                &input.kind,
                &input.value,
                items::OWNER,
            )?;
            items::show(&ctx.state.store, &input.id)
        },
    )
    .unary(
        "bots.items.list",
        |ctx: Arc<ConnCtx>, input: ItemList| async move {
            items::list(&ctx.state.store, &input.id, input.closed).map(|items| Items { items })
        },
    )
    .unary(
        "bots.items.markSeen",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            items::mark_seen(&ctx.state.store, &input.id).map(|()| Done {})
        },
    )
    .unary(
        "bots.items.set",
        |ctx: Arc<ConnCtx>, input: ItemSet| async move {
            items::set(&ctx.state.store, &input.id, input.change, items::OWNER)
                .map(|item| OneItem { item })
        },
    )
    .unary(
        "bots.items.show",
        |ctx: Arc<ConnCtx>, input: IdInput| async move { items::show(&ctx.state.store, &input.id) },
    )
    .unary(
        "bots.items.snooze",
        |ctx: Arc<ConnCtx>, input: Snooze| async move {
            items::snooze(&ctx.state.store, &input.id, input.until.as_deref())
                .map(|item| OneItem { item })
        },
    )
    .unary(
        "bots.loops.get",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            let bot = bots::get(&ctx.state.store, &input.id)?;
            loops::get(&ctx.state.store, &bot.id)
        },
    )
    .unary(
        "bots.loops.lookNow",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            loops::look_now(&ctx.state, &input.id).map(|()| Done {})
        },
    )
    .unary(
        "bots.loops.setLookAround",
        |ctx: Arc<ConnCtx>, input: LookInput| async move {
            loops::set_look_around(&ctx.state.store, &input.id, input.look_around)?;
            loops::get(&ctx.state.store, &input.id)
        },
    )
    .unary(
        "bots.loops.setTidyUp",
        |ctx: Arc<ConnCtx>, input: TidyInput| async move {
            loops::set_tidy_up(&ctx.state.store, &input.id, input.tidy_up)?;
            loops::get(&ctx.state.store, &input.id)
        },
    )
    .unary(
        "bots.loops.tidyNow",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            loops::tidy_now(&ctx.state, &input.id).map(|()| Done {})
        },
    )
    .unary(
        "bots.loops.undoTidyUp",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            loops::undo_tidy_up(&ctx.state.store, &input.id)?;
            loops::get(&ctx.state.store, &input.id)
        },
    )
    .unary(
        "bots.suggestions.dismiss",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            items::dismiss(&ctx.state.store, &input.id).map(|()| Done {})
        },
    )
    .unary(
        "bots.suggestions.list",
        |ctx: Arc<ConnCtx>, input: MaybeBot| async move {
            items::suggestions(&ctx.state.store, input.id.as_deref())
                .map(|suggestions| Suggestions { suggestions })
        },
    )
    .unary(
        "bots.suggestions.start",
        |ctx: Arc<ConnCtx>, input: IdInput| async move {
            items::start(&ctx.state, &input.id)
                .await
                .map(|thread_id| Started { thread_id })
        },
    )
    .unary(
        "bots.templates",
        |_ctx: Arc<ConnCtx>, _input: IgnoredAny| async move {
            Ok::<_, BotError>(Templates {
                templates: bots::templates::all(),
            })
        },
    )
}
