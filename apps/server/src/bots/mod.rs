//! Bots: persistent agents, each with a home folder (identity, persona,
//! memory and skills on disk, [`home`]), a row here for how it runs, and a
//! home chat that is an ordinary thread working in that folder.

pub mod events;
pub mod first_run;
pub mod home;
pub mod items;
pub mod loops;
pub mod memory;
pub mod prompt;
pub mod templates;
pub mod waits;
pub mod watcher;
pub mod workspace;

use crate::orchestration::commands::Orchestrator;
use crate::state::SharedState;
use crate::store::Store;
use crate::time_fmt::iso_from_millis;
use domovoi_model::typed::command::{
    Command, ThreadArchive, ThreadMetadataUpdate, ThreadModelSelectionSet, ThreadRuntimeModeSet,
    ThreadStop,
};
use domovoi_model::typed::{
    Bot, BotLook, CronSchedule, InteractionMode, ModelSelection, RuntimeMode,
    ScheduledTaskSchedule, ThreadLaunchInput, WorkspaceStrategy,
};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Deserializer, Serialize};
use std::path::Path;
use std::sync::LazyLock;
use tokio::sync::watch;

/// The longest name a bot takes, in characters.
const MAX_NAME: usize = 80;
/// The longest `SOUL.md` a client may save, in bytes.
const MAX_SOUL: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[error("{message}")]
#[serde(tag = "_tag", rename = "BotError", rename_all = "camelCase")]
pub struct BotError {
    pub message: String,
}

pub fn error(message: impl Into<String>) -> BotError {
    BotError {
        message: message.into(),
    }
}

impl From<rusqlite::Error> for BotError {
    fn from(e: rusqlite::Error) -> Self {
        error(format!("Could not save the bot: {e}"))
    }
}

fn failed(what: &str) -> impl FnOnce(rusqlite::Error) -> BotError {
    move |e| error(format!("{what}: {e}"))
}

fn io_failed(what: &str) -> impl FnOnce(std::io::Error) -> BotError {
    move |e| error(format!("{what}: {e}"))
}

/// Told whenever a bot is made, changed or deleted, and when its work, its
/// suggestions, its memory or a loop's outcome changes.
static CHANGES: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);

pub fn subscribe() -> watch::Receiver<()> {
    CHANGES.subscribe()
}

pub(crate) fn changed() {
    CHANGES.send_replace(());
}

fn userdata(store: &Store) -> Result<&Path, BotError> {
    store
        .userdata()
        .ok_or_else(|| error("This server keeps no bot homes."))
}

// ---- the rows ----

const COLUMNS: &str = "bot_id, slug, name, project_id, home_thread_id, model_selection_json, runtime_mode, \
    interaction_mode, look_json, paused, template_id, sidebar_order, created_at, updated_at, may_use_plan, \
    first_run, own_project_only";

fn from_row(r: &Row<'_>, userdata: &Path) -> rusqlite::Result<Bot> {
    let text = |column: usize| r.get::<_, String>(column);
    let bad = |column: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    };
    let slug = text(1)?;
    let model_selection: ModelSelection = serde_json::from_str(&text(5)?).map_err(|e| bad(5, e))?;
    let look: Option<BotLook> = r
        .get::<_, Option<String>>(8)?
        .map(|look| serde_json::from_str(&look).map_err(|e| bad(8, e)))
        .transpose()?;
    Ok(Bot {
        id: text(0)?,
        home_path: home::dir(userdata, &slug).display().to_string(),
        slug,
        name: text(2)?,
        project_id: r.get::<_, Option<String>>(3)?.map(Into::into),
        home_thread_id: r.get::<_, Option<String>>(4)?.map(Into::into),
        model_selection,
        runtime_mode: text(6)?.as_str().into(),
        interaction_mode: text(7)?.as_str().into(),
        look,
        paused: r.get::<_, i64>(9)? == 1,
        template_id: r.get(10)?,
        sidebar_order: r.get(11)?,
        created_at: text(12)?.into(),
        updated_at: text(13)?.into(),
        may_use_plan: (r.get::<_, i64>(14)? == 1).then_some(true),
        first_run: (r.get::<_, i64>(15)? == 1).then_some(true),
        own_project_only: (r.get::<_, i64>(16)? == 1).then_some(true),
    })
}

fn one(store: &Store, column: &str, value: &str) -> Result<Option<Bot>, BotError> {
    let Some(userdata) = store.userdata() else {
        return Ok(None);
    };
    store
        .db()
        .with(|c| {
            c.query_row(
                &format!("SELECT {COLUMNS} FROM bots WHERE {column} = ?1"),
                params![value],
                |r| from_row(r, userdata),
            )
            .optional()
        })
        .map_err(failed("Could not load the bot"))
}

/// The bot with the id, or the slug, `id`.
pub fn find(store: &Store, id: &str) -> Result<Option<Bot>, BotError> {
    match one(store, "bot_id", id)? {
        Some(bot) => Ok(Some(bot)),
        None => one(store, "slug", id),
    }
}

pub fn get(store: &Store, id: &str) -> Result<Bot, BotError> {
    find(store, id)?.ok_or_else(|| error("Bot not found."))
}

/// The bot whose chat `thread_id` is.
pub fn by_thread(store: &Store, thread_id: &str) -> Result<Option<Bot>, BotError> {
    one(store, "home_thread_id", thread_id)
}

/// Every bot, in sidebar order.
pub fn list(store: &Store) -> Result<Vec<Bot>, BotError> {
    let userdata = userdata(store)?;
    store
        .db()
        .with(|c| {
            let mut st = c.prepare(&format!(
                "SELECT {COLUMNS} FROM bots ORDER BY sidebar_order, created_at, bot_id"
            ))?;
            st.query_map([], |r| from_row(r, userdata))?.collect()
        })
        .map_err(failed("Could not list the bots"))
}

// ---- changes ----

/// A home folder name from a bot's name: lowercase ASCII, digits and `-`.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() {
        return "bot".into();
    }
    // Names Windows keeps for devices.
    let reserved = matches!(slug.as_str(), "con" | "prn" | "aux" | "nul")
        || slug
            .strip_prefix("com")
            .or_else(|| slug.strip_prefix("lpt"))
            .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()));
    if reserved {
        format!("{slug}-bot")
    } else {
        slug
    }
}

/// The first of `slug`, `slug-2`, … that no bot and no folder has.
fn free_slug(store: &Store, userdata: &Path, slug: &str) -> Result<String, BotError> {
    for n in 1..1000 {
        let candidate = if n == 1 {
            slug.to_owned()
        } else {
            format!("{slug}-{n}")
        };
        if one(store, "slug", &candidate)?.is_none()
            && home::dir(userdata, &candidate).symlink_metadata().is_err()
        {
            return Ok(candidate);
        }
    }
    Err(error("Too many bots have that name."))
}

/// Whether a bot other than `but` is called `name`, however it is capitalised.
fn name_taken(store: &Store, name: &str, but: &str) -> Result<bool, BotError> {
    let name = name.to_lowercase();
    Ok(list(store)?
        .iter()
        .any(|bot| bot.id != but && bot.name.to_lowercase() == name))
}

/// The first of `name`, `name 2`, … that no bot is called.
fn free_name(store: &Store, name: &str) -> Result<String, BotError> {
    for n in 1..1000 {
        let candidate = if n == 1 {
            name.to_owned()
        } else {
            format!("{name} {n}")
        };
        if !name_taken(store, &candidate, "")? {
            return Ok(candidate);
        }
    }
    Err(error("Too many bots have that name."))
}

/// What `bots.create` is sent.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInput {
    pub name: String,
    /// What it is for, in the owner's words: the start of its `SOUL.md`.
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub model_selection: ModelSelection,
    #[serde(default)]
    pub runtime_mode: Option<RuntimeMode>,
    #[serde(default)]
    pub interaction_mode: Option<InteractionMode>,
    #[serde(default)]
    pub look: Option<BotLook>,
    #[serde(default)]
    pub template_id: Option<String>,
    #[serde(default)]
    pub may_use_plan: Option<bool>,
    #[serde(default)]
    pub own_project_only: Option<bool>,
}

/// Reads a field that may be left out (`None`) or sent as `null` (`Some(None)`).
fn sent_or_null<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    sent: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(sent).map(Some)
}

/// What `bots.update` is sent: what is left out stays.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInput {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// The project it is linked to; `null` unlinks it.
    #[serde(default, deserialize_with = "sent_or_null")]
    pub project_id: Option<Option<String>>,
    #[serde(default)]
    pub model_selection: Option<ModelSelection>,
    #[serde(default)]
    pub runtime_mode: Option<RuntimeMode>,
    #[serde(default)]
    pub interaction_mode: Option<InteractionMode>,
    /// `null` goes back to the look derived from the bot's id.
    #[serde(default, deserialize_with = "sent_or_null")]
    pub look: Option<Option<BotLook>>,
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub may_use_plan: Option<bool>,
    #[serde(default)]
    pub own_project_only: Option<bool>,
    #[serde(default)]
    pub sidebar_order: Option<i64>,
}

fn checked_name(name: &str) -> Result<String, BotError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match name.chars().count() {
        0 => Err(error("Name the bot.")),
        n if n > MAX_NAME => Err(error("That name is too long.")),
        _ => Ok(name),
    }
}

/// The project a bot may be linked to: one that is there, and no bot's.
fn linkable(store: &Store, project: &str) -> Result<(), BotError> {
    let found = store
        .get_project(project)
        .map_err(|e| error(format!("Could not read the project: {e}")))?
        .ok_or_else(|| error("That project no longer exists."))?;
    if found.bot_id.is_some() {
        return Err(error("That is a bot's own folder, not a project."));
    }
    Ok(())
}

fn check(bot: &Bot) -> Result<(), BotError> {
    if matches!(bot.runtime_mode, RuntimeMode::Other(_)) {
        return Err(error("That is not a runtime mode."));
    }
    if matches!(bot.interaction_mode, InteractionMode::Other(_)) {
        return Err(error("That is not an interaction mode."));
    }
    let long_look = bot.look.as_ref().is_some_and(|l| {
        [
            &l.body,
            &l.eye_shape,
            &l.pupil,
            &l.pupil_size,
            &l.ears,
            &l.energy,
            &l.blink,
        ]
        .iter()
        .any(|field| field.len() > 32)
    });
    if long_look {
        return Err(error("That look is not one of the mascot's."));
    }
    Ok(())
}

fn save(store: &Store, bot: &Bot) -> Result<(), BotError> {
    let json = |e: serde_json::Error| error(format!("Could not save the bot: {e}"));
    let model = serde_json::to_string(&bot.model_selection).map_err(json)?;
    let look = bot
        .look
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(json)?;
    store
        .db()
        .with(|c| {
            c.execute(
                &format!(
                    "INSERT INTO bots ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                     ON CONFLICT (bot_id) DO UPDATE SET name = excluded.name, project_id = excluded.project_id,
                        home_thread_id = excluded.home_thread_id, model_selection_json = excluded.model_selection_json,
                        runtime_mode = excluded.runtime_mode, interaction_mode = excluded.interaction_mode,
                        look_json = excluded.look_json, paused = excluded.paused,
                        sidebar_order = excluded.sidebar_order, updated_at = excluded.updated_at,
                        may_use_plan = excluded.may_use_plan, first_run = excluded.first_run,
                        own_project_only = excluded.own_project_only"
                ),
                params![
                    bot.id,
                    bot.slug,
                    bot.name,
                    bot.project_id.as_ref().map(|p| p.as_str()),
                    bot.home_thread_id.as_ref().map(|t| t.as_str()),
                    model,
                    bot.runtime_mode.as_str(),
                    bot.interaction_mode.as_str(),
                    look,
                    bot.paused,
                    bot.template_id,
                    bot.sidebar_order,
                    bot.created_at.as_str(),
                    bot.updated_at.as_str(),
                    bot.may_use_plan == Some(true),
                    bot.first_run == Some(true),
                    bot.own_project_only == Some(true),
                ],
            )
        })
        .map(|_| ())
        .map_err(failed("Could not save the bot"))
}

fn now() -> domovoi_model::typed::Timestamp {
    iso_from_millis(crate::time_fmt::now_millis()).into()
}

pub fn create(store: &Store, input: CreateInput) -> Result<Bot, BotError> {
    let userdata = userdata(store)?;
    let name = free_name(store, &checked_name(&input.name)?)?;
    if let Some(template) = input.template_id.as_deref() {
        if !templates::known(template) {
            return Err(error("That template does not exist."));
        }
    }
    let slug = free_slug(store, userdata, &slugify(&name))?;
    let at = now();
    let bot = Bot {
        id: format!("bot:{}", crate::util::new_uuid()),
        home_path: home::dir(userdata, &slug).display().to_string(),
        slug,
        name,
        project_id: input.project_id.filter(|p| !p.is_empty()).map(Into::into),
        home_thread_id: None,
        model_selection: input.model_selection,
        // Nobody is there to answer an unattended run's questions, but a bot
        // gets no more than it is given: edits in its folder, asking past that.
        runtime_mode: input.runtime_mode.unwrap_or(RuntimeMode::AutoAcceptEdits),
        interaction_mode: input.interaction_mode.unwrap_or(InteractionMode::Default),
        look: input.look,
        paused: false,
        may_use_plan: input.may_use_plan.filter(|may| *may),
        first_run: Some(true),
        own_project_only: input.own_project_only.filter(|only| *only),
        template_id: input.template_id,
        sidebar_order: 0,
        created_at: at.clone(),
        updated_at: at,
    };
    check(&bot)?;
    if let Some(project) = &bot.project_id {
        linkable(store, project.as_str())?;
    }
    let soul = templates::soul_about(
        bot.template_id.as_deref(),
        input.about.as_deref().unwrap_or_default(),
    );
    if soul.len() > MAX_SOUL {
        return Err(error("That description is too long."));
    }
    home::ensure(userdata, &bot, &soul).map_err(io_failed("Could not make the bot's home"))?;
    // Both or neither: a bot is never without its workspace.
    let recorded = store.db().batch(|| {
        save(store, &bot)?;
        workspace::ensure(store, &bot).map(drop)
    });
    if let Err(e) = recorded {
        let _ = home::discard(userdata, &bot.slug, true);
        return Err(e);
    }
    // What the guard compares with from here on.
    memory::reconcile(store, &bot)?;
    if let Some(automation) = templates::automation(bot.template_id.as_deref()) {
        bring_along(store, &bot, automation);
    }
    changed();
    Ok(bot)
}

/// Makes the automation a template brings, turned off: its owner decides
/// whether the bot works unasked. The bot is made with or without it.
fn bring_along(store: &Store, bot: &Bot, automation: &templates::Automation) {
    let made = workspace::ensure(store, bot).and_then(|project| {
        let input = crate::scheduled_tasks::UpsertInput {
            id: None,
            command_id: Some(format!("bot-template:{}", bot.id)),
            require_existing: None,
            title: Some(automation.title.into()),
            prompt: Some(automation.prompt.into()),
            enabled: Some(false),
            schedule: crate::scheduled_tasks::UpsertSchedule::Other(ScheduledTaskSchedule::Cron(
                CronSchedule {
                    expression: automation.cron.into(),
                    time_zone: None,
                },
            )),
            project_id: Some(project),
            thread_id: None,
            thread_mode: None,
            workspace_strategy: None,
            model_selection: bot.model_selection.clone(),
            runtime_mode: Some(bot.runtime_mode.clone()),
            interaction_mode: Some(bot.interaction_mode.clone()),
            created_by: None,
            creation_source: None,
            bot_id: Some(Some(bot.id.clone())),
            precheck_command: None,
            precheck_timeout_secs: None,
            missed_run_grace_minutes: None,
            results_to: None,
            may_use_plan: None,
            by_agent: false,
        };
        crate::scheduled_tasks::upsert(store, input, &jiff::Zoned::now())
            .map(drop)
            .map_err(|e| error(e.message))
    });
    if let Err(e) = made {
        tracing::warn!(bot = %bot.id, "could not make a new bot's automation: {}", e.message);
    }
}

pub fn update(store: &Store, input: UpdateInput) -> Result<Bot, BotError> {
    let userdata = userdata(store)?;
    let mut bot = get(store, &input.id)?;
    if let Some(name) = input.name {
        bot.name = checked_name(&name)?;
        if name_taken(store, &bot.name, &bot.id)? {
            return Err(error(format!("Another bot is called {}.", bot.name)));
        }
    }
    if let Some(project) = input.project_id {
        let project = project.filter(|p| !p.is_empty());
        if let Some(project) = &project {
            linkable(store, project)?;
        }
        bot.project_id = project.map(Into::into);
    }
    if let Some(model) = input.model_selection {
        bot.model_selection = model;
    }
    if let Some(mode) = input.runtime_mode {
        bot.runtime_mode = mode;
    }
    if let Some(mode) = input.interaction_mode {
        bot.interaction_mode = mode;
    }
    if let Some(look) = input.look {
        bot.look = look;
    }
    if let Some(may) = input.may_use_plan {
        bot.may_use_plan = may.then_some(true);
    }
    if let Some(only) = input.own_project_only {
        bot.own_project_only = only.then_some(true);
    }
    bot.paused = input.paused.unwrap_or(bot.paused);
    bot.sidebar_order = input.sidebar_order.unwrap_or(bot.sidebar_order);
    bot.updated_at = now();
    check(&bot)?;
    home::ensure(userdata, &bot, templates::soul(bot.template_id.as_deref()))
        .map_err(io_failed("Could not update the bot's home"))?;
    store.db().batch(|| {
        save(store, &bot)?;
        workspace::ensure(store, &bot).map(drop)
    })?;
    changed();
    Ok(bot)
}

/// Deletes the bot; its home moves to `bots/.trash`, or goes with `purge`.
pub fn delete(store: &Store, id: &str, purge: bool) -> Result<Bot, BotError> {
    let userdata = userdata(store)?;
    let bot = get(store, id)?;
    store
        .db()
        .with(|c| c.execute("DELETE FROM bots WHERE bot_id = ?1", params![bot.id]))
        .map_err(failed("Could not delete the bot"))?;
    memory::drop_bot(store, &bot.id);
    items::drop_bot(store, &bot.id);
    waits::drop_bot(store, &bot.id);
    crate::scheduled_tasks::detach_bot(store, &bot.id);
    workspace::retire(store, &bot.id);
    if let Err(e) = home::discard(userdata, &bot.slug, purge) {
        tracing::warn!(bot = %bot.id, "could not remove a deleted bot's home: {e}");
    }
    changed();
    Ok(bot)
}

/// Sends a command of the server's own to a bot's chat. A chat that refuses
/// it (gone meanwhile) does not undo what was done to the bot.
async fn tell_chat(orchestrator: &Orchestrator, bot: &Bot, command: impl Into<Command>) {
    if let Err(e) = orchestrator.dispatch(command.into()).await {
        tracing::warn!(bot = %bot.id, "could not change a bot's chat: {e:?}");
    }
}

/// [`update`], with the bot's chat following: its name, its permissions and
/// its model. Another agent can't go on with the chat, so it gets a new one
/// and the old is archived.
pub async fn change(state: &SharedState, input: UpdateInput) -> Result<Bot, BotError> {
    let before = get(&state.store, &input.id)?;
    let bot = update(&state.store, input)?;
    // What the chat runs on, which its composer may have changed on its own.
    let chat = bot
        .home_thread_id
        .as_ref()
        .and_then(|id| state.store.app_thread(id.as_str()).ok().flatten());
    let changed_model = bot.model_selection != before.model_selection;
    let other_agent = changed_model
        && chat.is_some_and(|t| t.model_selection.instance_id != bot.model_selection.instance_id);
    if other_agent {
        open_chat(state, &bot.id, true).await?;
        return get(&state.store, &bot.id);
    }
    follow(&state.orchestrator, &before, &bot).await;
    Ok(bot)
}

/// Brings a bot's chat in line with what was changed about the bot.
async fn follow(orchestrator: &Orchestrator, before: &Bot, bot: &Bot) {
    let Some(thread_id) = bot.home_thread_id.clone() else {
        return;
    };
    let command_id = |what: &str| format!("bot-{what}:{}", crate::util::new_uuid()).into();
    if bot.name != before.name {
        let rename = ThreadMetadataUpdate {
            command_id: command_id("rename"),
            thread_id: thread_id.clone(),
            title: Some(bot.name.clone()),
            regenerate_title: None,
            branch: None,
            worktree_path: None,
            expected_worktree_path: None,
            expected_branch: None,
            expected_empty: None,
            limit_recovery: None,
            linked_pull_request: None,
        };
        tell_chat(orchestrator, bot, rename).await;
    }
    if bot.model_selection != before.model_selection {
        let model = ThreadModelSelectionSet {
            command_id: command_id("model"),
            thread_id: thread_id.clone(),
            model_selection: bot.model_selection.clone(),
        };
        tell_chat(orchestrator, bot, model).await;
    }
    if bot.runtime_mode != before.runtime_mode {
        let mode = ThreadRuntimeModeSet {
            command_id: command_id("mode"),
            thread_id,
            runtime_mode: bot.runtime_mode.clone(),
        };
        tell_chat(orchestrator, bot, mode).await;
    }
}

/// [`delete`], with what the bot was doing stopped and its threads archived.
/// Work it handed to a project goes on: that thread is the project's.
pub async fn remove(state: &SharedState, id: &str, purge: bool) -> Result<Bot, BotError> {
    let bot = get(&state.store, id)?;
    for thread in workspace::threads(&state.store, &bot.id)? {
        if thread.archived_at.is_none() {
            put_away(state, &bot, thread.id, "Its bot was deleted").await;
        }
    }
    delete(&state.store, id, purge)
}

/// Stops what a bot's thread does and archives it.
async fn put_away(
    state: &SharedState,
    bot: &Bot,
    thread_id: domovoi_model::typed::ThreadId,
    why: &str,
) {
    let command_id = |what: &str| format!("bot-{what}:{}", crate::util::new_uuid()).into();
    let stop = ThreadStop {
        command_id: command_id("stop"),
        thread_id: thread_id.clone(),
        reason: Some(why.into()),
        stop_delegated_tasks: None,
    };
    tell_chat(&state.orchestrator, bot, stop).await;
    let archive = ThreadArchive {
        command_id: command_id("archive"),
        thread_id,
    };
    tell_chat(&state.orchestrator, bot, archive).await;
}

pub(crate) const CHANGED_MEANWHILE: &str =
    "It changed while you were editing it. Copy your text, then open it again to see what is new.";

/// The bot's `SOUL.md`.
pub fn soul(store: &Store, id: &str) -> Result<String, BotError> {
    let bot = get(store, id)?;
    home::read(Path::new(&bot.home_path), "SOUL.md")
        .map(Option::unwrap_or_default)
        .map_err(io_failed("Could not read SOUL.md"))
}

/// Saves the bot's `SOUL.md`, unless it is no longer what the editor started
/// from: the bot writes it too.
pub fn set_soul(
    store: &Store,
    id: &str,
    content: &str,
    expected: Option<&str>,
) -> Result<(), BotError> {
    if content.len() > MAX_SOUL {
        return Err(error("SOUL.md is too long."));
    }
    let bot = get(store, id)?;
    if let Some(expected) = expected
        && soul(store, id)? != expected
    {
        return Err(error(CHANGED_MEANWHILE));
    }
    home::write(Path::new(&bot.home_path), "SOUL.md", content)
        .map_err(io_failed("Could not save SOUL.md"))?;
    changed();
    Ok(())
}

// ---- the home chat ----

/// Two opens at once must not make two chats.
static OPENING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

/// The bot's chat: the one it has, or a new one when it has none or its
/// thread is gone or archived. `fresh` archives the one it has.
pub async fn open_chat(state: &SharedState, id: &str, fresh: bool) -> Result<String, BotError> {
    let _opening = OPENING.lock().await;
    let store = &state.store;
    let mut bot = get(store, id)?;
    if let Some(thread) = &bot.home_thread_id {
        let alive = store
            .app_thread(thread.as_str())
            .map_err(|e| error(e.to_string()))?
            .is_some_and(|t| t.deleted_at.is_none() && t.archived_at.is_none());
        if alive && !fresh {
            return Ok(thread.as_str().to_owned());
        }
    }
    let userdata = userdata(store)?;
    home::ensure(userdata, &bot, templates::soul(bot.template_id.as_deref()))
        .map_err(io_failed("Could not make the bot's home"))?;
    let project_id = workspace::ensure(store, &bot)?;
    let thread_id = format!(
        "thread:project:{project_id}:chat-{}",
        crate::util::new_uuid()
    );
    let launch = ThreadLaunchInput {
        command_id: format!("bot-chat:{}", crate::util::new_uuid()).into(),
        creation_source: None,
        thread_id: Some(thread_id.as_str().into()),
        reuse_existing_thread: None,
        project_id: project_id.into(),
        title: bot.name.clone(),
        generate_title: None,
        model_selection: bot.model_selection.clone(),
        runtime_mode: bot.runtime_mode.clone(),
        interaction_mode: bot.interaction_mode.clone(),
        workspace_strategy: WorkspaceStrategy::Root { branch: None },
        initial_message: None,
        issue: None,
        created_by: None,
        delegated_from: None,
    };
    state
        .orchestrator
        .launch_thread_attended(launch, true)
        .await
        .map_err(|e| error(e.to_string()))?;
    // Only now: a chat that could not be made leaves the bot with the one it has.
    if fresh && let Some(old) = bot.home_thread_id.clone() {
        put_away(state, &bot, old, "A new chat was started").await;
    }
    bot.home_thread_id = Some(thread_id.as_str().into());
    save(store, &bot)?;
    changed();
    drop(_opening);
    if let Err(e) = first_run::greet(state, &bot.id, false).await {
        tracing::warn!(bot = %bot.id, "a new bot could not say hello: {}", e.message);
    }
    Ok(thread_id)
}

/// What a bot's chat is told ahead of the turn on the message `asked`, if anything.
pub fn turn_note(store: &Store, thread_id: &str, asked: &str) -> Option<String> {
    let noted = workspace::of_thread(store, thread_id).and_then(|bot| {
        bot.map(|bot| memory::changed_since_seen(store, &bot, thread_id))
            .transpose()
    });
    let memory = match noted {
        Ok(note) => note.flatten(),
        Err(e) => {
            tracing::warn!(%thread_id, "could not check a bot's memory: {}", e.message);
            None
        }
    };
    let notes = [first_run::note(store, thread_id, asked), memory];
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    (!notes.is_empty()).then(|| notes.join("\n\n"))
}

#[cfg(test)]
mod tests;
