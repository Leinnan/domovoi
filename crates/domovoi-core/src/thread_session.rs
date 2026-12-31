//! Selection and retention of thread records across navigation.

use crate::Model;
use domovoi_model::typed::{ConversationMessage, Thread, TurnItem, TurnItemId};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
struct StashedRendered {
    item_cache: rustc_hash::FxHashMap<TurnItemId, BuiltRow>,
    approval_diffs: HashMap<String, (Vec<Arc<TurnItem>>, Vec<crate::view::DiffFileView>)>,
    markdown_prefixes: rustc_hash::FxHashMap<String, crate::markdown::Prefix>,
}

#[derive(Default)]
pub struct TranscriptCache {
    /// Rows already built for the transcript, by item id with what each was
    /// built from: a render only builds the rows that changed (markdown
    /// parsing and edit diffs are the costly part).
    pub item_cache: std::sync::Mutex<rustc_hash::FxHashMap<TurnItemId, BuiltRow>>,
    /// The change an edit waiting for approval would make, by request, with
    /// the edits it was worked out from (a line diff is costly).
    pub approval_diffs:
        std::sync::Mutex<HashMap<String, (Vec<Arc<TurnItem>>, Vec<crate::view::DiffFileView>)>>,
    /// The settled start of each streaming reply's markdown, by item id.
    pub markdown_prefixes: std::sync::Mutex<rustc_hash::FxHashMap<String, crate::markdown::Prefix>>,
    /// Rendered caches for threads kept in `recent_threads`, keyed by thread id.
    stashed_rendered: HashMap<String, StashedRendered>,
    /// Threads opened lately, newest last, with the sequence to resume from.
    pub recent_threads: std::collections::VecDeque<RecentThread>,
}

impl TranscriptCache {
    pub(crate) fn clear_rendered(&mut self) {
        self.item_cache
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.markdown_prefixes
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.approval_diffs
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    pub(crate) fn forget_thread(&mut self, thread_id: &str) {
        self.recent_threads.retain(|held| held.id != thread_id);
        self.stashed_rendered.remove(thread_id);
    }

    fn stash_rendered(&mut self, thread_id: String) {
        let item_cache = std::mem::take(
            self.item_cache
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let approval_diffs = std::mem::take(
            self.approval_diffs
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let markdown_prefixes = std::mem::take(
            self.markdown_prefixes
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if item_cache.is_empty() && approval_diffs.is_empty() && markdown_prefixes.is_empty() {
            self.stashed_rendered.remove(&thread_id);
        } else {
            self.stashed_rendered.insert(
                thread_id,
                StashedRendered {
                    item_cache,
                    approval_diffs,
                    markdown_prefixes,
                },
            );
        }
    }

    fn restore_rendered(&mut self, thread_id: &str) {
        if let Some(stashed) = self.stashed_rendered.remove(thread_id) {
            *self
                .item_cache
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = stashed.item_cache;
            *self
                .approval_diffs
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = stashed.approval_diffs;
            *self
                .markdown_prefixes
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = stashed.markdown_prefixes;
        } else {
            self.clear_rendered();
        }
    }
}

/// A transcript row as it was last built, with what it was built from.
///
/// A record that changes is replaced in its thread by a new one, so a row is
/// current exactly while the thread still holds the records named here.
/// They are kept, not just their addresses: a record that left the thread
/// stays where it is, and no later one can be mistaken for it.
pub struct BuiltRow {
    pub item: Arc<TurnItem>,
    /// The message the item shows, if it shows one the thread holds.
    pub message: Option<Arc<ConversationMessage>>,
    /// Whether the row's long output was shown in full.
    pub expanded: bool,
    /// The row, before what the page writes on it from the rows around it.
    pub row: Arc<crate::view::ItemView>,
}

/// A thread no longer open, as it was when it was left (`TranscriptCache::recent_threads`).
pub struct RecentThread {
    pub id: String,
    pub thread: Thread,
    /// The last event of it applied: the stream resumes after it.
    pub sequence: u64,
    pub windowed: bool,
    pub history_before: Option<String>,
    pub cache_weight: usize,
}

const DESKTOP_LIMITS: (usize, usize) = (24, 48 * 1024 * 1024);
const MOBILE_LIMITS: (usize, usize) = (4, 8 * 1024 * 1024);

impl Model {
    /// Keeps the open thread’s records among the recent ones before
    /// another is opened. One with gaps in its events, or not from a stream,
    /// is not kept: it would be shown as it should not be.
    pub fn keep_open_thread(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        // Kept under its own id, and only if it is the one selected: a thread
        // held under another's selection is not that thread.
        let id = thread.record.id.as_str().to_owned();
        if self.selected_thread.as_deref() != Some(id.as_str())
            || self.thread_sequence == 0
            || self.thread_gaps > 0
        {
            return;
        }
        self.transcript_cache.recent_threads.retain(|r| r.id != id);
        let (max_threads, max_bytes) = if self.surface == "mobile" {
            MOBILE_LIMITS
        } else {
            DESKTOP_LIMITS
        };
        let cache_weight = thread.approx_bytes();
        if cache_weight > max_bytes {
            self.transcript_cache.stashed_rendered.remove(&id);
            return;
        }
        self.transcript_cache.stash_rendered(id.clone());
        self.transcript_cache
            .recent_threads
            .push_back(RecentThread {
                id,
                thread,
                sequence: self.thread_sequence,
                windowed: self.thread_windowed,
                history_before: self.history_before.take(),
                cache_weight,
            });
        let mut bytes: usize = self
            .transcript_cache
            .recent_threads
            .iter()
            .map(|recent| recent.cache_weight)
            .sum();
        while self.transcript_cache.recent_threads.len() > max_threads || bytes > max_bytes {
            let oldest = self
                .transcript_cache
                .recent_threads
                .pop_front()
                .expect("over-budget cache is nonempty");
            self.transcript_cache.stashed_rendered.remove(&oldest.id);
            bytes -= oldest.cache_weight;
        }
    }

    /// Makes `id` (or none) the open thread. This is the one way the
    /// selection changes: everything held for the thread left goes with it
    /// (kept among the recent ones when it can be), so nothing of it is shown
    /// as, or resumed into, the next one. One opened lately comes back as it
    /// was, with the sequence to resume its stream after.
    pub fn open_thread(&mut self, id: Option<String>) {
        self.keep_open_thread();
        self.history_before = None;
        self.thread_windowed = false;
        self.thread_force_full = false;
        self.defer_artifact_history = false;
        self.defer_artifact_presence = false;
        self.pending_thread_visit = None;
        self.invalidate_history_requests();
        let (thread, sequence) = match id.as_deref().and_then(|id| self.take_recent_thread(id)) {
            Some((thread, sequence)) => (Some(thread), sequence),
            None => (None, 0),
        };
        match (id.as_deref(), thread.is_some()) {
            (Some(new_id), true) => self.transcript_cache.restore_rendered(new_id),
            _ => self.transcript_cache.clear_rendered(),
        }
        if self.selected_thread != id {
            self.asset_urls.clear();
            self.asset_details.clear();
            self.asset_url_expiries.clear();
            self.rpc.retain_asset_requests(|_| false);
        }
        self.selected_thread = id;
        self.thread = thread;
        self.thread_sequence = sequence;
        self.thread_gaps = 0;
        self.find = Default::default();
        self.panel.diff = Default::default();
        // The artifact gallery belongs to the thread: a page for the one
        // left is not shown in the next, and its replies are discarded.
        self.panel.artifacts.gallery.reset();
        self.panel.artifacts.active_id = None;
        self.panel.artifacts.active_version = None;
        self.panel.artifacts.file_read = None;
        self.panel.artifacts.preview_url = None;
        self.composer.steer_next = false;
        self.composer.recall = None;
    }

    pub fn invalidate_history_requests(&mut self) {
        self.history_generation = self.history_generation.wrapping_add(1);
        self.history_loading = false;
    }

    /// The open thread, if what is held is `id`'s own.
    pub fn held_thread(&self, id: &str) -> Option<&Thread> {
        self.thread.as_ref().filter(|thread| {
            thread.record.id.as_str() == id && self.selected_thread.as_deref() == Some(id)
        })
    }

    /// The thread `id` as it was left, with its resume cursor.
    pub fn take_recent_thread(&mut self, id: &str) -> Option<(Thread, u64)> {
        let at = self
            .transcript_cache
            .recent_threads
            .iter()
            .position(|r| r.id == id)?;
        let recent = self.transcript_cache.recent_threads.remove(at)?;
        self.thread_windowed = recent.windowed;
        self.history_before = recent.history_before;
        Some((recent.thread, recent.sequence))
    }
}
