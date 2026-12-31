//! What is kept on the device for a server: the drafts typed and the thread
//! that was open, and an offline copy of the thread list and the open
//! thread, shown at a launch until the server answers.
//!
//! This is the edge where the core's state is written to the shell's store
//! and read back from it. The open thread is saved as its projection, the
//! form the server sends it in, and read back the way a snapshot from the
//! server is.

use crate::app::Event;
use crate::environments::{store, value_of};
use crate::model::Model;
use crate::store::StoreOperation;
use crate::update::Cmd;
use crux_core::{Command, render::render};
use domovoi_model::typed::{Bot, ProjectShell, ThreadProjection, ThreadShell};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::{BTreeMap, HashMap};

pub fn drafts_key(environment_id: &str) -> String {
    format!("drafts:{environment_id}")
}

/// Saves the active server's drafts and open thread, so they outlive the
/// app (iOS ends it in the background).
pub fn save_drafts(model: &mut Model) -> Cmd {
    let Some(id) = model.active_env.clone() else {
        return Command::done();
    };
    model.drafts_dirty = false;
    let drafts: BTreeMap<&str, &str> = model
        .composer
        .drafts
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let thread = if model.route == "thread" {
        model.selected_thread.as_deref()
    } else {
        None
    };
    let stash = model.composer.stash.iter().map(String::as_str).collect();
    let kept = KeptDrafts {
        drafts,
        thread,
        stash,
    };
    store(StoreOperation::Save {
        key: drafts_key(&id),
        value: serde_json::to_string(&kept).expect("plain data serializes"),
    })
}

/// What `save_drafts` saves: the drafts by where they were typed, and the
/// thread that was open (`null` when none was).
#[derive(Serialize)]
struct KeptDrafts<'a> {
    drafts: BTreeMap<&'a str, &'a str>,
    thread: Option<&'a str>,
    stash: Vec<&'a str>,
}

/// Saved drafts are back: what isn't typed already goes in, and the thread
/// that was open opens again (once connected).
pub fn drafts_loaded(model: &mut Model, environment_id: String, value: Option<String>) -> Cmd {
    if model.active_env.as_deref() != Some(environment_id.as_str()) {
        return Command::done();
    }
    let Some(saved) = value.and_then(|v| serde_json::from_str::<SavedDrafts>(&v).ok()) else {
        return Command::done();
    };
    for (key, text) in saved.drafts {
        let current = model.composer.drafts.entry(key).or_default();
        if current.trim().is_empty() {
            *current = text;
        }
    }
    if model.composer.stash.is_empty() {
        model.composer.stash = saved.stash;
    }
    model.composer.draft_revision += 1;
    if model.selected_thread.is_none()
        && (model.route == crate::client::ScreenRoute::Empty || model.route == "new-thread")
        && let Some(thread) = saved.thread
    {
        model.open_thread(Some(thread));
        model.route = "thread".into();
    }
    render()
}

/// What `save_drafts` saved.
#[derive(Deserialize)]
struct SavedDrafts {
    #[serde(default)]
    drafts: HashMap<String, String>,
    #[serde(default)]
    thread: Option<String>,
    #[serde(default)]
    stash: Vec<String>,
}

/// How often a changed thread list is saved for offline use (and on suspend).
pub const CACHE_EVERY_MS: i64 = 120_000;
/// Short debounce after initial shell snapshot arrives so the cache is saved promptly.
pub const CACHE_DEBOUNCE_MS: i64 = 2_000;
/// Maximum number of archived thread shells stored offline for the Archived section.
const CACHED_ARCHIVED_MAX: usize = 100;
/// Per-thread projection limits for offline reading.
const CACHED_THREAD_MAX_DESKTOP: usize = 4 * 1024 * 1024;
const CACHED_THREAD_MAX_MOBILE: usize = 2 * 1024 * 1024;
const CACHED_THREADS_DESKTOP: usize = 24;
const CACHED_THREADS_BYTES_DESKTOP: usize = 24 * 1024 * 1024;
const CACHED_THREADS_MOBILE: usize = 6;
const CACHED_THREADS_BYTES_MOBILE: usize = 8 * 1024 * 1024;

/// The offline copy's key (the shell keeps `cache:` keys in a file, not the Keychain).
pub fn cache_key(environment_id: &str) -> String {
    format!("cache:shell:{environment_id}")
}

/// Key for an individual cached thread projection (`cache:thread:<env>:<threadId>`).
pub fn thread_cache_key(environment_id: &str, thread_id: &str) -> String {
    format!("cache:thread:{environment_id}:{thread_id}")
}

/// What is saved for a launch without the server (sidebar shells only, plus newest archived).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OfflineCopy<'a> {
    version: u32,
    saved_at: i64,
    projects: &'a [ProjectShell],
    threads: &'a [ThreadShell],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    archived: Vec<&'a ThreadShell>,
    /// So a bot's chat is shown as one before the server answers.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    bots: &'a [Bot],
    #[serde(skip_serializing_if = "Option::is_none")]
    thread: Option<&'a ThreadProjection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history_before: Option<&'a str>,
}

/// Per-thread offline projection stored independently of the shell cache.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OfflineThread<'a> {
    version: u32,
    saved_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    history_before: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedThread<'a> {
    version: u32,
    #[serde(borrow)]
    thread: Option<&'a RawValue>,
    #[serde(default)]
    history_before: Option<String>,
}

/// An offline copy as it is read back: the thread list as the records the
/// server sent. A copy holding anything that is not such a record (one saved
/// by a version of this app that kept other shapes) does not read, and is
/// left alone until the next save replaces it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedCopy<'a> {
    version: u32,
    projects: Vec<ProjectShell>,
    threads: Vec<ThreadShell>,
    #[serde(default)]
    archived: Vec<ThreadShell>,
    #[serde(default)]
    bots: Vec<Bot>,
    /// Legacy embedded thread projection (version 1/2); newer caches store threads separately.
    #[serde(borrow)]
    thread: Option<&'a RawValue>,
    #[serde(default)]
    history_before: Option<String>,
}

/// Saves the thread list (projects, threads, newest 100 archived) separately from
/// per-thread projections so cold launch never parses a multi-MB thread blob to show the sidebar.
pub fn save_cache(model: &mut Model) -> Cmd {
    let Some(id) = model.active_env.clone() else {
        return Command::done();
    };
    if model.threads.is_empty() || model.from_cache {
        return Command::done();
    }
    model.cache_dirty = false;
    model.cache_flush_at_ms = 0;
    model.cache_saved_ms = model.now_ms;

    let mut archived: Vec<&ThreadShell> = model
        .archived
        .iter()
        .filter(|t| t.deleted_at.is_none())
        .collect();
    archived.sort_by(|a, b| {
        b.archived_at
            .as_ref()
            .map_or("", domovoi_model::typed::Timestamp::as_str)
            .cmp(
                a.archived_at
                    .as_ref()
                    .map_or("", domovoi_model::typed::Timestamp::as_str),
            )
    });
    archived.truncate(CACHED_ARCHIVED_MAX);

    let copy = OfflineCopy {
        version: 3,
        saved_at: model.now_ms,
        projects: &model.projects,
        threads: &model.threads,
        archived,
        bots: &model.pages.bots.list,
        thread: None,
        history_before: None,
    };
    let value = serde_json::to_string(&copy).expect("records and JSON serialize");
    let shell_cmd = store(StoreOperation::Save {
        key: cache_key(&id),
        value,
    });
    let thread_cmd = save_open_thread_cache(model);
    shell_cmd.and(thread_cmd)
}

/// Persists the currently open thread's projection into `cache:thread:<env>:<id>`
/// and enforces the platform LRU count/byte budget (desktop 24/24 MB, mobile 6/8 MB).
pub fn save_open_thread_cache(model: &mut Model) -> Cmd {
    let (Some(env_id), Some(thread_id)) = (model.active_env.clone(), model.selected_thread.clone())
    else {
        return Command::done();
    };
    if model.from_cache {
        return Command::done();
    }
    let is_mobile = model.surface == "mobile";
    let per_thread_max = if is_mobile {
        CACHED_THREAD_MAX_MOBILE
    } else {
        CACHED_THREAD_MAX_DESKTOP
    };
    let max_threads = if is_mobile {
        CACHED_THREADS_MOBILE
    } else {
        CACHED_THREADS_DESKTOP
    };
    let max_bytes = if is_mobile {
        CACHED_THREADS_BYTES_MOBILE
    } else {
        CACHED_THREADS_BYTES_DESKTOP
    };
    let Some(thread) = model.held_thread(&thread_id) else {
        return Command::done();
    };
    let Ok(thread_json) = serde_json::to_string(&thread.projection()) else {
        return Command::done();
    };
    if thread_json.len() > per_thread_max {
        return Command::done();
    }
    let history_before = model.history_before.as_deref();
    let header = OfflineThread {
        version: 1,
        saved_at: model.now_ms,
        history_before,
    };
    let mut value = serde_json::to_string(&header).expect("plain metadata serializes");
    if value.ends_with('}') {
        value.pop();
        value.push_str(",\"thread\":");
        value.push_str(&thread_json);
        value.push('}');
    }
    let bytes_len = value.len();
    let mut cmds = vec![store(StoreOperation::Save {
        key: thread_cache_key(&env_id, &thread_id),
        value,
    })];
    model.offline_thread_lru.retain(|(id, _)| id != &thread_id);
    model.offline_thread_lru.push((thread_id, bytes_len));
    let mut total_bytes: usize = model.offline_thread_lru.iter().map(|(_, n)| *n).sum();
    while model.offline_thread_lru.len() > max_threads || total_bytes > max_bytes {
        let (evicted, len) = model.offline_thread_lru.remove(0);
        total_bytes = total_bytes.saturating_sub(len);
        cmds.push(store(StoreOperation::Delete {
            key: thread_cache_key(&env_id, &evicted),
        }));
    }
    Command::all(cmds)
}

/// Asks the shell to load a cached thread projection for offline display.
pub fn load_thread_cache(model: &Model, thread_id: &str) -> Cmd {
    let Some(env_id) = model.active_env.clone() else {
        return Command::done();
    };
    let tid = thread_id.to_owned();
    Command::request_from_shell(StoreOperation::Load {
        key: thread_cache_key(&env_id, thread_id),
    })
    .then_send(move |out| Event::ThreadCacheLoaded {
        environment_id: env_id,
        thread_id: tid,
        value: value_of(out),
    })
}

/// Flushes drafts and offline shell/thread caches immediately.
pub fn flush_now(model: &mut Model) -> Cmd {
    let drafts = if model.drafts_dirty {
        save_drafts(model)
    } else {
        Command::done()
    };
    let cache = if !model.from_cache && !model.threads.is_empty() {
        save_cache(model)
    } else {
        Command::done()
    };
    drafts.and(cache)
}

/// Applies a loaded per-thread offline projection if that thread is still selected and empty.
pub fn thread_cache_loaded(
    model: &mut Model,
    environment_id: String,
    thread_id: String,
    value: Option<String>,
) -> Cmd {
    if model.active_env.as_deref() != Some(environment_id.as_str())
        || model.selected_thread.as_deref() != Some(thread_id.as_str())
        || model.thread.is_some()
    {
        return Command::done();
    }
    let Some(saved) = value
        .as_deref()
        .and_then(|v| serde_json::from_str::<SavedThread<'_>>(v).ok())
        .filter(|s| s.version == 1)
    else {
        return Command::done();
    };
    let Some(raw) = saved.thread else {
        return Command::done();
    };
    let Ok(mut projection) = serde_json::from_str::<ThreadProjection>(raw.get()) else {
        return Command::done();
    };
    if projection.thread.id.as_str() != thread_id {
        return Command::done();
    }
    projection.strip_inline_images();
    model.thread = Some(domovoi_model::typed::Thread::from_projection(projection));
    model.history_before = saved.history_before;
    render()
}

/// The offline copy is back: shown until the server's own list arrives.
pub fn cache_loaded(model: &mut Model, environment_id: String, value: Option<String>) -> Cmd {
    if model.active_env.as_deref() != Some(environment_id.as_str()) || !model.threads.is_empty() {
        return Command::done();
    }
    let Some(saved) = value
        .as_deref()
        .and_then(|v| serde_json::from_str::<SavedCopy<'_>>(v).ok())
        .filter(|saved| matches!(saved.version, 1 | 2 | 3))
    else {
        return Command::done();
    };
    model.projects = saved.projects;
    model.threads = saved.threads;
    if model.pages.bots.list.is_empty() {
        model.pages.bots.list = saved.bots;
    }
    if !saved.archived.is_empty() {
        model.archived = saved.archived;
    }
    model.from_cache = !model.threads.is_empty();
    if model.selected_project.is_none() {
        model.selected_project = crate::sidebar::first_project(model);
    }
    // Legacy v1/v2 embedded projection support; v3 loads per-thread cache separately.
    if model.thread.is_none()
        && let Some(projection) = saved.thread
        && let Ok(mut projection) = serde_json::from_str::<ThreadProjection>(projection.get())
        && model.selected_thread.as_deref() == Some(projection.thread.id.as_str())
    {
        projection.strip_inline_images();
        model.thread = Some(domovoi_model::typed::Thread::from_projection(projection));
        model.history_before = saved.history_before;
        return render();
    }
    if model.thread.is_none()
        && let Some(selected) = model.selected_thread.clone()
    {
        return render().and(load_thread_cache(model, &selected));
    }
    render()
}
