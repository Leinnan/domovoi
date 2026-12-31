//! Opt-in retention for settled tool calls, reasoning, and pre-compaction tool
//! output (mirrors t3code #63120 and #63550). Off by default (`deleteOldToolCalls`).
//!
//! Format 3 already stopped storing execution nodes for turn items, so only
//! `thread_entities` rows with `kind = 'turnItems'` need pruning.

use super::item_storage;
use crate::store::{Store, StoreError};
use domovoi_model::typed::{RecordKind, StoredRecord};
use rusqlite::params;
use std::sync::Arc;

/// Subagent answers live in their parent thread, so their own steps age out first.
const SUBAGENT_IDLE_DAYS: i64 = 2;
const THREAD_IDLE_DAYS: i64 = 30;
/// Agents may still inspect output shortly after a compaction.
const COMPACTED_OUTPUT_DAYS: i64 = 2;

const THREAD_PAGE_SIZE: i64 = 500;
const STEP_BATCH_SIZE: i64 = 50;
const OUTPUT_PAGE_SIZE: i64 = 10;
/// Smaller items save less than the SQLite write costs.
const MIN_EXPIRED_ITEM_BYTES: i64 = 4 * 1024;

const STEP_ITEM_TYPES_SQL: &str =
    "('command_execution', 'dynamic_tool', 'reasoning', 'file_change', 'file_search', 'web_search')";

/// Threads whose history a live run fork (or fork of it), side chat, or pending
/// merge-back still depends on.
const PROTECTED_THREAD_SQL: &str = "(
    (json_valid(thread.record) AND json_extract(thread.record, '$.lineage.sideChat') IS 1)
    OR thread.id IN (
        WITH RECURSIVE shown(thread_id) AS (
            SELECT CASE WHEN json_valid(record) THEN json_extract(record, '$.forkedFrom.threadId') END
            FROM threads
            WHERE deleted = 0
              AND json_valid(record)
              AND json_extract(record, '$.forkedFrom.type') = 'run'
            UNION
            SELECT json_extract(transfer.record, '$.sourceThreadId')
            FROM thread_entities AS transfer
            JOIN threads AS target ON target.id = json_extract(transfer.record, '$.targetThreadId')
            WHERE transfer.kind = 'contextTransfers'
              AND json_valid(transfer.record)
              AND json_extract(transfer.record, '$.type') = 'merge_back'
              AND json_extract(transfer.record, '$.status') = 'pending'
              AND target.deleted = 0
            UNION
            SELECT json_extract(fork.record, '$.forkedFrom.threadId')
            FROM shown
            JOIN threads AS fork ON fork.id = shown.thread_id
            WHERE json_valid(fork.record)
              AND json_extract(fork.record, '$.forkedFrom.type') = 'run'
        )
        SELECT thread_id FROM shown WHERE thread_id IS NOT NULL
    )
)";

const WORKING_SQL: &str = "EXISTS (
    SELECT 1 FROM thread_entities AS run
    WHERE run.thread_id = thread.id AND run.kind = 'runs' AND json_valid(run.record)
      AND json_extract(run.record, '$.status') IN ('preparing', 'queued', 'starting', 'running', 'waiting')
)";

const UNREAD_ITEM_SQL: &str = "json_valid(record)
    AND json_extract(record, '$.status') IN ('completed', 'interrupted', 'cancelled')
    AND NOT (
        json_extract(record, '$.type') = 'dynamic_tool'
        AND COALESCE(json_extract(record, '$.toolName'), '') LIKE '%preview_recording_stop'
    )";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StepPruneSummary {
    pub deleted_steps: usize,
    pub expired_outputs: usize,
}

fn expired_output_mark_key(thread_id: &str) -> String {
    format!("expired-output:{thread_id}")
}

fn invalidate_thread(store: &Store, thread_id: &str) {
    store.thread_cache().remove(&[thread_id.to_owned()]);
    crate::util::locked(store.snapshot_shells()).remove(thread_id);
}

/// Runs both opt-in retention rules using `now_ms` as the reference clock.
pub fn prune_steps_at(store: &Store, now_ms: i64) -> Result<StepPruneSummary, StoreError> {
    let deleted_steps = delete_idle_steps(store, now_ms)?;
    let expired_outputs = expire_compacted_output(store, now_ms)?;
    Ok(StepPruneSummary {
        deleted_steps,
        expired_outputs,
    })
}

pub fn prune_steps(store: &Store) -> Result<StepPruneSummary, StoreError> {
    prune_steps_at(store, crate::time_fmt::now_millis())
}

fn delete_idle_steps(store: &Store, now_ms: i64) -> Result<usize, StoreError> {
    let subagent_cutoff = crate::time_fmt::iso_from_millis(now_ms - SUBAGENT_IDLE_DAYS * 86_400_000);
    let thread_cutoff = crate::time_fmt::iso_from_millis(now_ms - THREAD_IDLE_DAYS * 86_400_000);
    let list_sql = format!(
        "SELECT thread.rowid, thread.id,
                COALESCE(thread.updated_at, CASE WHEN json_valid(thread.record) THEN json_extract(thread.record, '$.updatedAt') END) AS eff_updated,
                thread.deleted = 0
                  AND json_valid(thread.record)
                  AND COALESCE(thread.updated_at, json_extract(thread.record, '$.updatedAt')) <= CASE
                        WHEN json_extract(thread.record, '$.lineage.relationshipToParent') = 'subagent'
                          OR json_type(thread.record, '$.delegatedFrom') = 'object'
                        THEN ?2 ELSE ?3
                      END
                  AND NOT {PROTECTED_THREAD_SQL}
                  AND NOT {WORKING_SQL} AS idle
         FROM threads AS thread
         WHERE thread.rowid > ?1
         ORDER BY thread.rowid LIMIT ?4"
    );
    let delete_sql = format!(
        "DELETE FROM thread_entities
         WHERE rowid IN (
             SELECT rowid FROM thread_entities
             WHERE thread_id = ?1 AND kind = 'turnItems'
               AND json_valid(record)
               AND json_extract(record, '$.type') IN {STEP_ITEM_TYPES_SQL}
               AND {UNREAD_ITEM_SQL}
             LIMIT ?3
         )
         AND EXISTS (
             SELECT 1 FROM threads AS thread
             WHERE thread.id = ?1 AND thread.deleted = 0
               AND COALESCE(thread.updated_at, json_extract(thread.record, '$.updatedAt')) = ?2
               AND NOT {PROTECTED_THREAD_SQL}
               AND NOT {WORKING_SQL}
         )"
    );
    let mut deleted = 0usize;
    let mut cursor: i64 = 0;
    loop {
        let threads: Vec<(i64, String, Option<String>, i64)> = store.db().read(|c| {
            let mut st = c.prepare_cached(&list_sql)?;
            let rows = st.query_map(
                params![cursor, subagent_cutoff, thread_cutoff, THREAD_PAGE_SIZE],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            rows.collect()
        })?;
        let fetched = threads.len();
        for (_, thread_id, eff_updated, idle) in threads {
            if idle != 1 {
                continue;
            }
            let Some(updated_at) = eff_updated else {
                continue;
            };
            let mut thread_changed = false;
            loop {
                let removed = store.db().with(|c| {
                    c.prepare_cached(&delete_sql)?
                        .execute(params![thread_id, updated_at, STEP_BATCH_SIZE])
                })?;
                deleted += removed;
                if removed > 0 {
                    thread_changed = true;
                }
                if (removed as i64) < STEP_BATCH_SIZE {
                    break;
                }
                std::thread::yield_now();
            }
            if thread_changed {
                invalidate_thread(store, &thread_id);
            }
        }
        if (fetched as i64) < THREAD_PAGE_SIZE {
            break;
        }
        cursor = store.db().read(|c| {
            c.query_row(
                "SELECT MAX(rowid) FROM (SELECT rowid FROM threads WHERE rowid > ?1 ORDER BY rowid LIMIT ?2)",
                params![cursor, THREAD_PAGE_SIZE],
                |r| r.get::<_, Option<i64>>(0),
            )
        })?.unwrap_or(cursor);
    }
    Ok(deleted)
}

fn expire_compacted_output(store: &Store, now_ms: i64) -> Result<usize, StoreError> {
    let cutoff = crate::time_fmt::iso_from_millis(now_ms - COMPACTED_OUTPUT_DAYS * 86_400_000);
    // A compaction only expires earlier output on the same provider thread,
    // and only items whose updatedAt <= compaction.updatedAt (t3code #63550).
    let old_compaction = "json_valid(compaction.record)
        AND json_extract(compaction.record, '$.type') = 'compaction'
        AND json_extract(compaction.record, '$.status') = 'completed'
        AND json_extract(compaction.record, '$.updatedAt') <= ?1
        AND NOT EXISTS (
            SELECT 1 FROM thread_entities AS run
            WHERE run.thread_id = compaction.thread_id AND run.kind = 'runs'
              AND run.entity_id = json_extract(compaction.record, '$.runId')
              AND json_valid(run.record)
              AND json_extract(run.record, '$.status') = 'rolled_back'
        )";
    let compacted_past = format!(
        "EXISTS (
            SELECT 1 FROM thread_entities AS compaction
            WHERE compaction.thread_id = item.thread_id AND compaction.kind = 'turnItems'
              AND {old_compaction}
              AND json_extract(compaction.record, '$.providerThreadId') IS json_extract(item.record, '$.providerThreadId')
              AND json_extract(compaction.record, '$.ordinal') > json_extract(item.record, '$.ordinal')
              AND json_extract(compaction.record, '$.updatedAt') >= json_extract(item.record, '$.updatedAt')
        )"
    );
    let candidate_threads_sql = format!(
        "SELECT thread.id,
                (
                    SELECT MAX(json_extract(compaction.record, '$.ordinal'))
                    FROM thread_entities AS compaction
                    WHERE compaction.thread_id = thread.id AND compaction.kind = 'turnItems'
                      AND {old_compaction}
                ) AS max_compaction
         FROM threads AS thread
         WHERE thread.deleted = 0 AND NOT {PROTECTED_THREAD_SQL}
           AND max_compaction IS NOT NULL"
    );
    let page_sql = format!(
        "SELECT item.rowid, json_extract(item.record, '$.ordinal') AS ord, item.record
         FROM thread_entities AS item
         WHERE item.thread_id = ?2 AND item.kind = 'turnItems'
           AND json_valid(item.record)
           AND json_extract(item.record, '$.type') IN ('command_execution', 'dynamic_tool')
           AND octet_length(item.record) > ?5
           AND json_extract(item.record, '$.ordinal') > ?3
           AND json_extract(item.record, '$.ordinal') < ?4
           AND {UNREAD_ITEM_SQL}
           AND {compacted_past}
         ORDER BY ord LIMIT ?6"
    );
    let update_sql = format!(
        "UPDATE thread_entities AS item
         SET record = ?2
         WHERE item.rowid = ?1 AND item.record = ?3
           AND EXISTS (
               SELECT 1 FROM threads AS thread
               WHERE thread.id = item.thread_id AND thread.deleted = 0
                 AND NOT {PROTECTED_THREAD_SQL}
           )"
    );
    let threads: Vec<(String, i64)> = store.db().read(|c| {
        let mut st = c.prepare_cached(&candidate_threads_sql)?;
        let rows = st.query_map(params![cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?;
    let mut expired = 0usize;
    for (thread_id, max_compaction) in threads {
        let mark_key = expired_output_mark_key(&thread_id);
        let after: i64 = store
            .db()
            .meta_get(&mark_key)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(-1);
        if max_compaction <= after {
            continue;
        }
        let mut cursor = after;
        let mut thread_changed = false;
        let mut skipped = false;
        loop {
            let rows: Vec<(i64, i64, String)> = store.db().read(|c| {
                let mut st = c.prepare_cached(&page_sql)?;
                let rows = st.query_map(
                    params![
                        cutoff,
                        thread_id,
                        cursor,
                        max_compaction,
                        MIN_EXPIRED_ITEM_BYTES,
                        OUTPUT_PAGE_SIZE
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                rows.collect()
            })?;
            let fetched = rows.len();
            if fetched == 0 {
                break;
            }
            for (rowid, ord, original) in rows {
                cursor = ord;
                let Ok(StoredRecord::TurnItem(item)) =
                    StoredRecord::from_json(RecordKind::TurnItem, &original)
                else {
                    skipped = true;
                    continue;
                };
                let mut updated = Arc::unwrap_or_clone(item);
                if !item_storage::expire_tool_item_output(&mut updated) {
                    continue;
                }
                let Ok(encoded) = serde_json::to_string(&updated) else {
                    skipped = true;
                    continue;
                };
                let changed = store.db().with(|c| {
                    c.prepare_cached(&update_sql)?
                        .execute(params![rowid, encoded, original])
                })?;
                if changed > 0 {
                    expired += changed;
                    thread_changed = true;
                } else {
                    skipped = true;
                }
            }
            if (fetched as i64) < OUTPUT_PAGE_SIZE {
                break;
            }
            std::thread::yield_now();
        }
        if thread_changed {
            invalidate_thread(store, &thread_id);
        }
        if !skipped {
            store.db().meta_set(&mark_key, &max_compaction.to_string())?;
        }
    }
    Ok(expired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::orchestration::events::Origin;
    use crate::test_records::{append, message, run, thread, with};
    use serde_json::json;

    #[test]
    fn idle_steps_and_compacted_output_respect_protections_and_timestamps() {
        let store = Store::new(Db::open_in_memory().unwrap());
        let o = Origin::default();
        let now_ms = 1_800_000_000_000i64;
        let old_ts = crate::time_fmt::iso_from_millis(now_ms - 40 * 86_400_000);
        let compaction_ts = crate::time_fmt::iso_from_millis(now_ms - 3 * 86_400_000);
        let after_compaction_ts = crate::time_fmt::iso_from_millis(now_ms - 86_400_000);

        // Idle thread with a completed command and a failed command.
        append(&store, "idle", "thread.created", thread("idle", "p"), &o).unwrap();
        append(
            &store,
            "idle",
            "message.updated",
            message("idle", "m1", "assistant", "kept answer", false),
            &o,
        )
        .unwrap();
        append(
            &store,
            "idle",
            "turn-item.updated",
            json!({
                "type": "command_execution", "id": "cmd-ok", "threadId": "idle", "ordinal": 1,
                "status": "completed", "updatedAt": old_ts, "input": "ls", "output": "ok"
            }),
            &o,
        )
        .unwrap();
        append(
            &store,
            "idle",
            "turn-item.updated",
            json!({
                "type": "command_execution", "id": "cmd-fail", "threadId": "idle", "ordinal": 2,
                "status": "failed", "updatedAt": old_ts, "input": "make", "output": "boom"
            }),
            &o,
        )
        .unwrap();
        store
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
                    params!["idle", old_ts],
                )
            })
            .unwrap();

        // Protected thread (parent of a live run fork).
        append(&store, "parent", "thread.created", thread("parent", "p"), &o).unwrap();
        append(
            &store,
            "parent",
            "turn-item.updated",
            json!({
                "type": "command_execution", "id": "p-cmd", "threadId": "parent", "ordinal": 1,
                "status": "completed", "updatedAt": old_ts, "input": "ls", "output": "ok"
            }),
            &o,
        )
        .unwrap();
        append(
            &store,
            "fork",
            "thread.created",
            with(
                thread("fork", "p"),
                json!({ "forkedFrom": { "type": "run", "threadId": "parent", "runId": "r1" } }),
            ),
            &o,
        )
        .unwrap();
        store
            .db()
            .with(|c| {
                c.execute(
                    "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
                    params!["parent", old_ts],
                )
            })
            .unwrap();

        // Active thread with a compaction: pre-compaction output expires,
        // while a command that finished AFTER the compaction stays whole (#63550).
        let huge = format!("{}exited with exit code 2", "x".repeat(8_000));
        append(&store, "comp", "thread.created", thread("comp", "p"), &o).unwrap();
        append(&store, "comp", "run.created", run("comp", "r1", "completed"), &o).unwrap();
        append(
            &store,
            "comp",
            "turn-item.updated",
            json!({
                "type": "command_execution", "id": "before-c", "threadId": "comp", "ordinal": 1,
                "providerThreadId": "pt1", "status": "completed", "updatedAt": old_ts,
                "input": "make", "output": huge
            }),
            &o,
        )
        .unwrap();
        append(
            &store,
            "comp",
            "turn-item.updated",
            json!({
                "type": "command_execution", "id": "after-c", "threadId": "comp", "ordinal": 2,
                "providerThreadId": "pt1", "status": "completed", "updatedAt": after_compaction_ts,
                "input": "make", "output": huge
            }),
            &o,
        )
        .unwrap();
        append(
            &store,
            "comp",
            "turn-item.updated",
            json!({
                "type": "compaction", "id": "c1", "threadId": "comp", "runId": "r1", "ordinal": 3,
                "providerThreadId": "pt1", "status": "completed", "updatedAt": compaction_ts
            }),
            &o,
        )
        .unwrap();

        let summary = prune_steps_at(&store, now_ms).unwrap();
        assert_eq!(summary.deleted_steps, 1);
        assert_eq!(summary.expired_outputs, 1);

        let idle_items: Vec<String> = store
            .db()
            .read(|c| {
                c.prepare("SELECT entity_id FROM thread_entities WHERE thread_id = 'idle' AND kind = 'turnItems' ORDER BY entity_id")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .unwrap();
        assert_eq!(idle_items, ["cmd-fail"]);
        assert!(store.record::<domovoi_model::typed::ConversationMessage>("idle", "m1").unwrap().is_some());

        let parent_items: Vec<String> = store
            .db()
            .read(|c| {
                c.prepare("SELECT entity_id FROM thread_entities WHERE thread_id = 'parent' AND kind = 'turnItems'")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .unwrap();
        assert_eq!(parent_items, ["p-cmd"]);

        let before_c = store
            .record::<domovoi_model::typed::TurnItem>("comp", "before-c")
            .unwrap()
            .unwrap();
        let after_c = store
            .record::<domovoi_model::typed::TurnItem>("comp", "after-c")
            .unwrap()
            .unwrap();
        let domovoi_model::typed::TurnItem::CommandExecution(b) = before_c else {
            panic!("before-c");
        };
        let domovoi_model::typed::TurnItem::CommandExecution(a) = after_c else {
            panic!("after-c");
        };
        assert_eq!(b.output_indicates_failure, Some(true));
        assert!(b.output.as_ref().unwrap().len() <= item_storage::MAX_EXPIRED_TEXT_BYTES);
        assert_eq!(a.output.as_ref().unwrap().len(), huge.len());

        // Second pass is a no-op.
        let second = prune_steps_at(&store, now_ms).unwrap();
        assert_eq!(second, StepPruneSummary::default());
    }
}
