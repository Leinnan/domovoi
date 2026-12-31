//! The Artifacts gallery: pages of a thread's artifact metadata from the
//! server, loaded on their own rather than by subscribing to more transcript.
//!
//! A thread in a window holds only some rows, so the artifacts panel used to
//! list only what those rows carried. The server can walk the whole thread
//! (`domovoi_model::artifacts`) and answer metadata pages. An older server
//! has no such method: the panel keeps the loaded rows' artifacts and offers
//! the transcript's Load Earlier.

use crate::model::Model;
use crate::rpc::Route;
use crate::update::{self, Cmd};
use crate::view::ArtifactSummaryView;
use crux_core::{Command, render::render};
use domovoi_model::artifacts::{GalleryArtifact, GalleryDetail, GalleryPage};
use domovoi_model::typed::ThreadId;

/// How many artifacts a page holds (the server caps it too).
pub const PAGE: u32 = 20;

#[derive(Default)]
pub struct State {
    /// The thread whose pages these are.
    pub thread_id: Option<ThreadId>,
    /// Numbers the pages of the current thread: a reply from an earlier
    /// load (or another thread) is discarded.
    pub generation: u64,
    /// The first page arrived for this thread (an empty thread is loaded too).
    pub loaded: bool,
    pub loading: bool,
    pub loading_more: bool,
    pub error: Option<String>,
    /// The server does not have the gallery method: keep the loaded rows.
    pub unsupported: bool,
    pub items: Vec<GalleryArtifact>,
    pub total: u32,
    pub next_cursor: Option<String>,
    pub active_summary: Option<GalleryArtifact>,
    /// The version source being read for the active artifact.
    pub detail: Option<GalleryDetail>,
    pub detail_loading: bool,
    pub detail_error: Option<String>,
    /// What `detail` is for: artifact id and version.
    pub detail_requested: Option<(String, u32)>,
    detail_generation: u64,
}

impl State {
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation,
            detail_generation: self.detail_generation,
            ..Self::default()
        };
    }

    /// This thread's gallery, if it belongs to `thread`.
    pub fn current(&self, thread: &str) -> bool {
        self.thread_id
            .as_ref()
            .is_some_and(|id| id.as_str() == thread)
    }

    pub fn summary_views(&self) -> Vec<ArtifactSummaryView> {
        self.items
            .iter()
            .cloned()
            .map(crate::artifacts::summary_view)
            .collect()
    }

    pub fn summary_for(&self, artifact_id: &str) -> Option<&GalleryArtifact> {
        self.items
            .iter()
            .find(|item| item.id == artifact_id)
            .or_else(|| {
                self.active_summary
                    .as_ref()
                    .filter(|item| item.id == artifact_id)
            })
    }

    pub fn clear_detail(&mut self) {
        self.detail = None;
        self.cancel_version_request();
    }

    pub fn cancel_version_request(&mut self) {
        self.detail_requested = None;
        self.detail_error = None;
        self.detail_loading = false;
    }

    pub fn version_status(&self, artifact_id: &str, version: u32) -> (bool, Option<String>) {
        if self
            .detail_requested
            .as_ref()
            .is_some_and(|(id, v)| id == artifact_id && *v == version)
        {
            (self.detail_loading, self.detail_error.clone())
        } else {
            (false, None)
        }
    }

    fn accepts_detail(
        &self,
        thread: &ThreadId,
        request: u64,
        artifact_id: &str,
        version: u32,
    ) -> bool {
        self.thread_id.as_ref() == Some(thread)
            && self.detail_generation == request
            && self.detail_loading
            && self
                .detail_requested
                .as_ref()
                .is_some_and(|(id, v)| id == artifact_id && *v == version)
    }

    pub fn detail_for(&self, artifact_id: &str, version: u32) -> Option<&GalleryDetail> {
        self.detail
            .as_ref()
            .filter(|detail| detail.artifact.id == artifact_id && detail.version == version)
    }
}

const PRESENCE_CACHE_LIMIT: usize = 64;

/// What the session has told us about its artifacts. The view also treats
/// an artifact already in the loaded transcript as present, so an older
/// answer can never hide one that has just arrived.
#[derive(Default)]
pub struct PresenceState {
    pub thread_id: Option<String>,
    pub generation: u64,
    pub loading: bool,
    pub value: crate::client::ArtifactPresence,
    /// Cached `(thread_sequence, present)` results so warm switches at the
    /// same sequence skip the `artifacts.presence` RPC.
    cache: std::collections::HashMap<String, (u64, bool)>,
    cache_order: std::collections::VecDeque<String>,
}

impl PresenceState {
    /// The answer for `thread` if one was asked for that session.
    pub fn for_thread(&self, thread: &str) -> crate::client::ArtifactPresence {
        if self.thread_id.as_deref() == Some(thread) {
            self.value
        } else {
            crate::client::ArtifactPresence::Unknown
        }
    }

    pub fn forget(&mut self, thread: &str) {
        self.cache.remove(thread);
        self.cache_order.retain(|id| id != thread);
    }

    fn remember(&mut self, thread: &str, sequence: u64, present: bool) {
        if sequence == 0 {
            return;
        }
        self.cache_order.retain(|id| id != thread);
        self.cache.insert(thread.to_owned(), (sequence, present));
        self.cache_order.push_back(thread.to_owned());
        while self.cache_order.len() > PRESENCE_CACHE_LIMIT {
            if let Some(oldest) = self.cache_order.pop_front() {
                self.cache.remove(&oldest);
            }
        }
    }
}

/// Asks the server whether a session has any artifacts at all. This is the
/// same discovery as the gallery, without fetching its pages, so the shells
/// do not have to open the gallery to know whether to offer it.
pub fn ensure_presence(model: &mut Model) -> Cmd {
    if model.connection != crate::model::Connection::Connected {
        return Command::done();
    }
    let Some(thread) = model.selected_thread.clone() else {
        return Command::done();
    };
    let held_seq = model
        .held_thread(&thread)
        .map(|_| model.thread_sequence)
        .unwrap_or(0);
    let state = &mut model.panel.artifacts.presence;
    if state.thread_id.as_deref() != Some(thread.as_str()) {
        state.thread_id = Some(thread.clone());
        state.generation = state.generation.wrapping_add(1);
        state.loading = false;
        state.value = crate::client::ArtifactPresence::Unknown;
    }
    if state.value == crate::client::ArtifactPresence::Unknown
        && held_seq > 0
        && let Some(&(cached_seq, cached_present)) = state.cache.get(&thread)
        && cached_seq == held_seq
    {
        state.value = if cached_present {
            crate::client::ArtifactPresence::Present
        } else {
            crate::client::ArtifactPresence::Absent
        };
        if !cached_present {
            stand_down_gallery(model);
        }
        return Command::done();
    }
    if state.loading || state.value != crate::client::ArtifactPresence::Unknown {
        return Command::done();
    }
    state.generation = state.generation.wrapping_add(1);
    state.loading = true;
    let generation = state.generation;
    let thread_id = ThreadId::from(thread);
    let request = crate::requests::artifacts_presence(&thread_id);
    update::call(
        model,
        request,
        Route::ArtifactPresence {
            thread_id,
            generation,
        },
    )
}

/// The server's answer. A reply for a session or request since left is ignored.
pub fn presence_arrived(model: &mut Model, thread: &str, generation: u64, present: bool) -> bool {
    if model.selected_thread.as_deref() != Some(thread) {
        return false;
    }
    let held_seq = model
        .held_thread(thread)
        .map(|_| model.thread_sequence)
        .unwrap_or(0);
    let state = &mut model.panel.artifacts.presence;
    if state.thread_id.as_deref() != Some(thread)
        || state.generation != generation
        || !state.loading
    {
        return false;
    }
    state.loading = false;
    state.remember(thread, held_seq, present);
    let mut became_absent = false;
    if present {
        state.value = crate::client::ArtifactPresence::Present;
    } else if state.value == crate::client::ArtifactPresence::Unknown {
        state.value = crate::client::ArtifactPresence::Absent;
        became_absent = true;
    }
    if became_absent {
        stand_down_gallery(model);
    }
    true
}

/// An empty gallery is not a place to leave someone: the workspace's Files
/// view is still useful. A specific artifact they asked for stays open.
fn stand_down_gallery(model: &mut Model) {
    let artifacts_empty = model.panel.artifacts.active_id.is_none()
        && model.panel.artifacts.gallery.total == 0
        && model.panel.artifacts.gallery.items.is_empty();
    if model.panel.open && model.panel.tab == "artifacts" && artifacts_empty {
        model.panel.tab = "files".into();
        model.panel.files_mode = if crate::update::diff_is_known_empty(model) {
            crate::client::FilesMode::AllFiles
        } else {
            crate::client::FilesMode::Changes
        };
    }
}

/// A failed probe leaves the answer unknown, which keeps the offer visible.
pub fn presence_failed(model: &mut Model, thread: &str, generation: u64) {
    let state = &mut model.panel.artifacts.presence;
    if state.thread_id.as_deref() == Some(thread) && state.generation == generation {
        state.loading = false;
    }
}

/// Refreshes the first page when an Apple or Android gallery is presented.
pub fn ensure(model: &mut Model) -> Cmd {
    let Some(thread) = model.selected_thread.as_deref() else {
        return Command::done();
    };
    let gallery = &mut model.panel.artifacts.gallery;
    if !gallery.current(thread) {
        gallery.reset();
        gallery.thread_id = Some(thread.into());
    }
    if gallery.loading || gallery.unsupported {
        return Command::done();
    }
    load(model, None)
}

fn load(model: &mut Model, cursor: Option<String>) -> Cmd {
    if model.connection != crate::model::Connection::Connected {
        return Command::done();
    }
    let Some(thread) = model.selected_thread.as_deref() else {
        return Command::done();
    };
    let gallery = &mut model.panel.artifacts.gallery;
    if !gallery.current(thread) || gallery.loading || gallery.loading_more || gallery.unsupported {
        return Command::done();
    }
    gallery.generation = gallery.generation.wrapping_add(1);
    gallery.loading = cursor.is_none();
    gallery.loading_more = cursor.is_some();
    gallery.error = None;
    let thread_id = ThreadId::from(thread);
    let request = crate::requests::artifacts_gallery(&thread_id, cursor.as_deref());
    let route = Route::ArtifactGallery {
        thread_id,
        generation: gallery.generation,
        cursor,
    };
    update::call(model, request, route).and(render())
}

pub fn load_more(model: &mut Model) -> Cmd {
    let Some(cursor) = model.panel.artifacts.gallery.next_cursor.clone() else {
        return Command::done();
    };
    load(model, Some(cursor))
}

pub fn request_version(model: &mut Model, artifact_id: String, version: u32) -> Cmd {
    if model.connection != crate::model::Connection::Connected {
        return Command::done();
    }
    let Some(thread) = model.selected_thread.as_deref() else {
        return Command::done();
    };
    let gallery = &mut model.panel.artifacts.gallery;
    if !gallery.current(thread)
        || gallery.detail_for(&artifact_id, version).is_some()
        || gallery.version_status(&artifact_id, version).0
    {
        return Command::done();
    }
    gallery.detail_generation = gallery.detail_generation.wrapping_add(1);
    gallery.cancel_version_request();
    gallery.detail_loading = true;
    gallery.detail_requested = Some((artifact_id.clone(), version));
    let thread_id = ThreadId::from(thread);
    let request = crate::requests::artifacts_gallery_version(&thread_id, &artifact_id, version);
    let route = Route::ArtifactGalleryVersion {
        thread_id,
        generation: gallery.detail_generation,
        artifact_id,
        version,
    };
    update::call(model, request, route)
}

pub fn page_arrived(
    model: &mut Model,
    thread: &ThreadId,
    generation: u64,
    cursor: Option<&str>,
    page: GalleryPage,
) -> bool {
    let gallery = &mut model.panel.artifacts.gallery;
    if model.selected_thread.as_deref() != Some(thread.as_str())
        || gallery.thread_id.as_ref() != Some(thread)
        || gallery.generation != generation
        || !(gallery.loading || gallery.loading_more)
    {
        return false;
    }
    if cursor.is_none() {
        gallery.items = page.artifacts;
    } else {
        let mut ids: std::collections::HashSet<_> =
            gallery.items.iter().map(|item| item.id.clone()).collect();
        gallery.items.extend(
            page.artifacts
                .into_iter()
                .filter(|item| ids.insert(item.id.clone())),
        );
    }
    if let Some(active) = model.panel.artifacts.active_id.as_deref()
        && let Some(summary) = gallery.items.iter().find(|item| item.id == active)
    {
        gallery.active_summary = Some(summary.clone());
    }
    gallery.total = page.total;
    gallery.next_cursor = page.next_cursor;
    gallery.loading = false;
    gallery.loading_more = false;
    gallery.loaded = true;
    gallery.error = None;
    let total = gallery.total;
    let held_seq = model
        .held_thread(thread.as_str())
        .map(|_| model.thread_sequence)
        .unwrap_or(0);
    let presence = &mut model.panel.artifacts.presence;
    let current = presence.thread_id.as_deref() == Some(thread.as_str());
    let mut became_absent = false;
    if current {
        presence.loading = false;
        presence.remember(thread.as_str(), held_seq, total > 0);
        if total > 0 {
            presence.value = crate::client::ArtifactPresence::Present;
        } else if presence.value == crate::client::ArtifactPresence::Unknown {
            presence.value = crate::client::ArtifactPresence::Absent;
            became_absent = true;
        }
    }
    if became_absent {
        stand_down_gallery(model);
    }
    true
}

pub fn page_failed(model: &mut Model, thread: &ThreadId, generation: u64, message: String) -> Cmd {
    let gallery = &mut model.panel.artifacts.gallery;
    if model.selected_thread.as_deref() != Some(thread.as_str())
        || gallery.thread_id.as_ref() != Some(thread)
        || gallery.generation != generation
        || !(gallery.loading || gallery.loading_more)
    {
        return Command::done();
    }
    let restart = gallery.loading_more
        && message == "The artifact gallery changed. Reload from the first page.";
    gallery.loading = false;
    gallery.loading_more = false;
    if restart {
        gallery.next_cursor = None;
        return load(model, None);
    }
    gallery.unsupported = matches!(
        message.as_str(),
        "Unknown request tag: artifacts.gallery" | "Unknown method artifacts.gallery"
    );
    gallery.error = (!gallery.unsupported).then_some(message);
    if gallery.unsupported
        && model.panel.open
        && model.panel.tab == "artifacts"
        && !model.defer_artifact_history
    {
        return update::load_full_transcript(model);
    }
    Command::done()
}

pub fn version_arrived(
    model: &mut Model,
    thread: &ThreadId,
    generation: u64,
    artifact_id: &str,
    version: u32,
    detail: GalleryDetail,
) -> Cmd {
    let gallery = &mut model.panel.artifacts.gallery;
    if !gallery.accepts_detail(thread, generation, artifact_id, version) {
        return Command::done();
    }
    if detail.artifact.id != artifact_id || detail.version != version {
        version_failed(
            model,
            thread,
            generation,
            artifact_id,
            version,
            "The server returned a different artifact version.".into(),
        );
        return Command::done();
    }
    gallery.detail = Some(detail);
    gallery.detail_loading = false;
    gallery.detail_error = None;
    update::load_active_artifact(model)
}

pub fn version_failed(
    model: &mut Model,
    thread: &ThreadId,
    generation: u64,
    artifact_id: &str,
    version: u32,
    message: String,
) {
    let gallery = &mut model.panel.artifacts.gallery;
    if gallery.accepts_detail(thread, generation, artifact_id, version) {
        gallery.detail_loading = false;
        gallery.detail_error = Some(message);
    }
}

pub fn disconnected(model: &mut Model) {
    let gallery = &mut model.panel.artifacts.gallery;
    gallery.unsupported = false;
    if gallery.loading || gallery.loading_more {
        gallery.error = Some("The connection dropped while loading artifacts.".into());
        gallery.loading = false;
        gallery.loading_more = false;
    }
    if let Some(read) = model
        .panel
        .artifacts
        .file_read
        .as_mut()
        .filter(|read| read.preview.loading)
    {
        read.preview.loading = false;
        read.preview.error = Some("The connection dropped while reading the artifact file.".into());
    }
    if model
        .panel
        .artifacts
        .preview_url
        .as_ref()
        .is_some_and(|preview| preview.loading)
    {
        model.panel.artifacts.preview_url = None;
    }
    if gallery.detail_loading {
        gallery.detail_loading = false;
        gallery.detail_error =
            Some("The connection dropped while loading the artifact's source.".into());
    }
}

pub fn reconnected(model: &mut Model) -> Cmd {
    if model
        .selected_thread
        .as_deref()
        .is_none_or(|thread| !model.panel.artifacts.gallery.current(thread))
    {
        return Command::done();
    }
    let gallery = &model.panel.artifacts.gallery;
    let retry_page = gallery.error.is_some() && gallery.next_cursor.is_some();
    let page = if retry_page {
        load_more(model)
    } else {
        ensure(model)
    };
    page.and(update::refresh_gallery_version(model))
        .and(update::load_active_artifact(model))
}
