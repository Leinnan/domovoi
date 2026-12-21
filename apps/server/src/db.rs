//! SQLite storage: one writer connection behind a mutex (writes are small and
//! serialized like t3code's orchestrator), and a pool of read-only connections
//! so a long read never holds up a write (WAL lets them run side by side).
//!
//! `Db::batch` runs a whole command in one transaction: every write inside it
//! (each its own savepoint) commits together or not at all, and the work
//! queued with `after_commit` (cache updates, broadcasts, effects) runs only
//! once the commit succeeds.

use parking_lot::ReentrantMutex;
use rusqlite::{Connection, OptionalExtension, params};
use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Work deferred until the open batch commits.
type Deferred = Box<dyn FnOnce() + Send>;

/// Which round of a commit's deferred work a closure runs in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Committed,
    Notify,
}

/// The writer connection. Re-entrant so the writes inside a batch, made by
/// code that does not know it runs in one, take the lock the batch holds.
struct Writer {
    conn: RefCell<Connection>,
    /// `Some` while a batch is open on the thread holding the lock.
    pending: RefCell<Option<Vec<(When, Deferred)>>>,
}

#[derive(Clone)]
pub struct Db {
    writer: Arc<ReentrantMutex<Writer>>,
    /// `None` for an in-memory database, whose readers use the writer.
    readers: Option<Arc<Readers>>,
}

/// Why a database did not open.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// A newer server wrote this database. Reading it with this build would
    /// skip the records it cannot decode and write back less than it found.
    #[error(
        "the database is at schema {found} and this build of domovoi-server knows schema {known}: it was written by a newer version. Start that version, or restore a backup made before the update"
    )]
    Newer { found: i64, known: usize },
}

/// Idle read-only connections to the database file.
struct Readers {
    path: std::path::PathBuf,
    idle: Mutex<Vec<Connection>>,
}

/// How many idle readers are kept; more are opened while reads overlap.
const IDLE_READERS: usize = 4;

/// Applied to every connection: wait for a lock instead of failing at once
/// (`domovoi-server pair` writes the same file from another process).
/// Every connection's: temporary b-trees (sorts, `DISTINCT`) in memory, and an
/// 8 MiB page cache (SQLite's default is 2 MiB).
const CONNECTION_PRAGMAS: &str =
    "PRAGMA busy_timeout=5000; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-8192;";

/// How often the background checkpoint copies the WAL into the database.
const CHECKPOINT_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// Copies committed WAL pages into the database file from a connection of its
/// own, every `CHECKPOINT_EVERY`, for as long as the database is open. Left to
/// SQLite, the commit that grows the WAL past 1000 pages checkpoints it itself,
/// holding the writer meanwhile: a launch or a flush now and then took several
/// times as long. A PASSIVE checkpoint waits on no writer or reader, so the
/// commit's own checkpoint is only a backstop.
fn checkpoint_in_background(
    path: std::path::PathBuf,
    open: std::sync::Weak<ReentrantMutex<Writer>>,
) {
    let spawned = std::thread::Builder::new()
        .name("db-checkpoint".into())
        .spawn(move || {
            let Ok(conn) = Connection::open(&path) else {
                return;
            };
            if conn.execute_batch(CONNECTION_PRAGMAS).is_err() {
                return;
            }
            while open.strong_count() > 0 {
                std::thread::sleep(CHECKPOINT_EVERY);
                if let Err(e) = conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())) {
                    tracing::debug!("background checkpoint: {e}");
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("no background checkpoint (commits checkpoint themselves): {e}");
    }
}

/// The database's three files (`path`, `-wal`, `-shm`).
pub fn files(path: &Path) -> [std::path::PathBuf; 3] {
    let beside = |suffix: &str| std::path::PathBuf::from(format!("{}{suffix}", path.display()));
    [path.to_owned(), beside("-wal"), beside("-shm")]
}

/// Makes an empty private file where a new database goes, and makes an
/// existing database's files private. A failure is logged and the database
/// opens all the same: a server that cannot change a mode still serves.
fn make_private(path: &Path) {
    match crate::util::create_private(path, true) {
        Ok(_) => return,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        // SQLite reports why the file cannot be made.
        Err(_) => return,
    }
    for file in files(path) {
        if let Err(e) = crate::util::tighten(&file) {
            tracing::warn!("{} could not be made private: {e}", file.display());
        }
    }
}

const MIGRATIONS: &[&str] = &[
    // 1: metadata, auth sessions, application event log, project projection.
    "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
     CREATE TABLE auth_sessions (
        token_hash TEXT PRIMARY KEY, subject TEXT NOT NULL, scopes TEXT NOT NULL,
        permissions TEXT NOT NULL, created_at TEXT NOT NULL, expires_at TEXT NOT NULL,
        expires_at_ms INTEGER NOT NULL);
     CREATE TABLE events (
        sequence INTEGER PRIMARY KEY AUTOINCREMENT, aggregate_kind TEXT NOT NULL,
        aggregate_id TEXT NOT NULL, type TEXT NOT NULL, payload TEXT NOT NULL,
        occurred_at TEXT NOT NULL, command_id TEXT);
     CREATE TABLE projects (id TEXT PRIMARY KEY, shell TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0);",
    // 2: orchestration v2 thread projection. Every entity is stored as its latest
    // full record (events carry whole records), ordered by first appearance.
    "CREATE TABLE threads (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL, record TEXT NOT NULL,
        last_sequence INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0);
     CREATE TABLE thread_entities (
        thread_id TEXT NOT NULL, kind TEXT NOT NULL, entity_id TEXT NOT NULL,
        record TEXT NOT NULL, first_sequence INTEGER NOT NULL,
        PRIMARY KEY (thread_id, kind, entity_id));
     CREATE INDEX events_aggregate ON events (aggregate_kind, aggregate_id, sequence);
     CREATE TABLE command_receipts (command_id TEXT PRIMARY KEY, result TEXT NOT NULL);",
    // 3: pairing grants live in the database so `domovoi-server pair` can mint a code
    // for a running server. Only hashes are stored; each code works once.
    "CREATE TABLE pairing_grants (
        code_hash TEXT PRIMARY KEY, scopes TEXT NOT NULL, permissions TEXT NOT NULL,
        created_at TEXT NOT NULL, expires_at_ms INTEGER NOT NULL, consumed_at TEXT);",
    // 4: scheduled tasks (t3code `scheduled_tasks`, without webhook delivery logs)
    // and the transcripts each agent-session import came from.
    "CREATE TABLE scheduled_tasks (
        task_id TEXT PRIMARY KEY, title TEXT NOT NULL, prompt TEXT NOT NULL,
        enabled INTEGER NOT NULL, schedule_json TEXT NOT NULL, project_id TEXT NOT NULL,
        thread_id TEXT, thread_mode TEXT NOT NULL, workspace_strategy_json TEXT NOT NULL,
        model_selection_json TEXT NOT NULL, runtime_mode TEXT NOT NULL, interaction_mode TEXT NOT NULL,
        created_by TEXT NOT NULL, creation_source TEXT NOT NULL, created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL, next_run_at TEXT, last_run_at TEXT,
        last_run_status TEXT NOT NULL DEFAULT 'never', last_run_error TEXT,
        run_count INTEGER NOT NULL DEFAULT 0, webhook_token TEXT, webhook_secret TEXT);
     CREATE TABLE agent_session_imports (
        thread_id TEXT PRIMARY KEY, cwd TEXT NOT NULL, sources TEXT NOT NULL);",
    // 5: bearer sessions for native clients, sessions bound to an iroh peer,
    // and what each client said about itself when pairing.
    "ALTER TABLE auth_sessions ADD COLUMN method TEXT NOT NULL DEFAULT 'browser-session-cookie';
     ALTER TABLE auth_sessions ADD COLUMN bound_endpoint TEXT;
     ALTER TABLE auth_sessions ADD COLUMN client TEXT NOT NULL DEFAULT '{}';",
    // 6: APNs device tokens, each tied to the session that registered it.
    "CREATE TABLE push_devices (
        token TEXT PRIMARY KEY, session_hash TEXT NOT NULL, environment TEXT NOT NULL, created_at TEXT NOT NULL);",
    // 7: pairing codes that only work on this machine (the one printed at
    // start), and indexes for the lookups every iroh request and push makes.
    "ALTER TABLE pairing_grants ADD COLUMN local_only INTEGER NOT NULL DEFAULT 0;
     CREATE INDEX auth_sessions_bound ON auth_sessions (bound_endpoint);
     CREATE INDEX push_devices_session ON push_devices (session_hash);",
    // 8: one phone paired twice registers the same APNs token for two
    // sessions; each owns its own row.
    "CREATE TABLE push_devices_v2 (
        token TEXT NOT NULL, session_hash TEXT NOT NULL, environment TEXT NOT NULL, created_at TEXT NOT NULL,
        PRIMARY KEY (token, session_hash));
     INSERT INTO push_devices_v2 SELECT token, session_hash, environment, created_at FROM push_devices;
     DROP TABLE push_devices;
     ALTER TABLE push_devices_v2 RENAME TO push_devices;
     CREATE INDEX push_devices_session ON push_devices (session_hash);",
    // 9: project folders the automatic session import has seen: 'present'
    // while a project has that root, 'removed' once it is gone, which keeps
    // the import from bringing back a project you removed.
    "CREATE TABLE agent_session_roots (
        root TEXT PRIMARY KEY, state TEXT NOT NULL, updated_at TEXT NOT NULL);",
    // 10: effects that must outlive a restart (a rollback, a title or branch
    // name, a settle script), replayed at startup until done; receipts get a
    // time so old ones can be pruned.
    "CREATE TABLE effect_outbox (key TEXT PRIMARY KEY, effect TEXT NOT NULL, created_at TEXT NOT NULL);
     ALTER TABLE command_receipts ADD COLUMN created_at TEXT;",
    // 11: webhook tasks' deliveries (the log, redacted), the replay keys they
    // claimed, and coalesce windows waiting to close.
    "CREATE TABLE scheduled_task_webhook_deliveries (
        delivery_id TEXT PRIMARY KEY, task_id TEXT NOT NULL, received_at TEXT NOT NULL, method TEXT NOT NULL,
        content_type TEXT, body_bytes INTEGER NOT NULL, outcome TEXT NOT NULL, signature_verified INTEGER NOT NULL,
        pending_window INTEGER, missing_json TEXT NOT NULL, error TEXT, query TEXT NOT NULL, headers_json TEXT NOT NULL,
        body TEXT NOT NULL, body_truncated INTEGER NOT NULL, rendered_prompt TEXT, bucket TEXT NOT NULL);
     CREATE INDEX scheduled_task_webhook_deliveries_by_task ON scheduled_task_webhook_deliveries (task_id, bucket, received_at);
     CREATE TABLE scheduled_task_webhook_replay_keys (
        task_id TEXT NOT NULL, replay_key TEXT NOT NULL, delivery_id TEXT NOT NULL, expires_at INTEGER NOT NULL,
        PRIMARY KEY (task_id, replay_key));
     CREATE TABLE scheduled_task_webhook_pending (
        delivery_id TEXT PRIMARY KEY, task_id TEXT NOT NULL, coalesce_key TEXT NOT NULL, due_at INTEGER NOT NULL,
        state TEXT NOT NULL, request_json TEXT NOT NULL, delivery_ids_json TEXT NOT NULL);",
    // 12: each scheduled task's last runs (t3code keeps only the latest): when,
    // what started it, the thread and message it went to, and why it failed.
    "CREATE TABLE scheduled_task_runs (
        run_key TEXT PRIMARY KEY, task_id TEXT NOT NULL, started_at TEXT NOT NULL, trigger TEXT NOT NULL,
        thread_id TEXT, message_id TEXT, status TEXT NOT NULL, error TEXT);
     CREATE INDEX scheduled_task_runs_by_task ON scheduled_task_runs (task_id, started_at);",
    // 13: what "Allow for Thread" allowed in a thread, given to each new
    // provider session of the thread (Claude: `--allowedTools`).
    "CREATE TABLE thread_permission_rules (
        thread_id TEXT NOT NULL, provider TEXT NOT NULL, rule TEXT NOT NULL, added_at TEXT NOT NULL,
        PRIMARY KEY (thread_id, provider, rule));",
    // 14: durable, versioned thread artifacts (MCP artifact_* tools and
    // captured Claude Code native Artifact calls).
    "CREATE TABLE artifacts (
        id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, project_id TEXT NOT NULL,
        title TEXT NOT NULL, kind TEXT NOT NULL, language TEXT,
        source_path TEXT, hosted_url TEXT, latest_version INTEGER NOT NULL DEFAULT 1,
        created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
     CREATE INDEX idx_artifacts_thread ON artifacts (thread_id, updated_at DESC);
     CREATE TABLE artifact_versions (
        artifact_id TEXT NOT NULL, version INTEGER NOT NULL, run_id TEXT,
        turn_item_id TEXT, summary TEXT, content TEXT NOT NULL,
        byte_length INTEGER NOT NULL, created_at TEXT NOT NULL,
        PRIMARY KEY (artifact_id, version));",
    // 15: which standalone issue tracker scope (Linear team) each project
    // reads beside its git host's issues.
    "CREATE TABLE IF NOT EXISTS issue_tracker_bindings (
        project_id TEXT PRIMARY KEY, tracker TEXT NOT NULL, scope TEXT NOT NULL, updated_at TEXT NOT NULL);",
    // 16: interactive terminal descriptors survive a server restart.
    "CREATE TABLE terminal_descriptors (
        thread_id TEXT NOT NULL, terminal_id TEXT NOT NULL,
        cwd TEXT NOT NULL, reported_cwd TEXT, shell TEXT NOT NULL, label TEXT NOT NULL, cols INTEGER NOT NULL, rows INTEGER NOT NULL,
        exit_code INTEGER, updated_at TEXT NOT NULL, screen TEXT,
        PRIMARY KEY (thread_id, terminal_id));",
    // 17: the sessions of the web client, which signed in with a cookie. No
    // request can present one any more.
    "DELETE FROM auth_sessions WHERE method = 'browser-session-cookie';",
    // 18: the MCP server is `domovoi` (was `t3`) and its tools lost their
    // `t3_` prefix: what a thread was allowed for good is kept under the
    // tool's new name.
    "UPDATE OR REPLACE thread_permission_rules SET rule = 'mcp__domovoi__' || substr(rule, length('mcp__t3__t3_') + 1) WHERE substr(rule, 1, length('mcp__t3__t3_')) = 'mcp__t3__t3_';
     UPDATE OR REPLACE thread_permission_rules SET rule = 'mcp__domovoi__' || substr(rule, length('mcp__t3__') + 1) WHERE substr(rule, 1, length('mcp__t3__')) = 'mcp__t3__';",
    // 19: keyset reads of a thread's transcript in insertion order.
    "CREATE INDEX thread_entities_history ON thread_entities (thread_id, first_sequence, entity_id)
     WHERE kind = 'turnItems';
     CREATE INDEX thread_entities_pending_items ON thread_entities (thread_id)
     WHERE kind = 'turnItems' AND CASE WHEN json_valid(record) THEN
       json_extract(record, '$.type') IN ('approval_request', 'user_input_request')
       OR (json_extract(record, '$.type') = 'secret_request' AND json_extract(record, '$.secretStatus') = 'pending')
     ELSE 0 END;",
    // 20: local codebase index, evidence-checked AI PR reviews, and PR watcher state.
    "CREATE TABLE repo_index_state (
        project_id TEXT PRIMARY KEY,
        base_ref TEXT NOT NULL,
        commit_sha TEXT NOT NULL,
        indexed_at TEXT NOT NULL,
        file_count INTEGER NOT NULL,
        package_count INTEGER NOT NULL,
        edge_count INTEGER NOT NULL,
        symbol_count INTEGER NOT NULL,
        convention_paths_json TEXT NOT NULL
    );
    CREATE TABLE repo_index_files (
        project_id TEXT NOT NULL,
        path TEXT NOT NULL,
        blob_sha TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        language TEXT,
        package_path TEXT,
        is_test INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (project_id, path)
    );
    CREATE TABLE repo_index_edges (
        project_id TEXT NOT NULL,
        source_path TEXT NOT NULL,
        target_path TEXT NOT NULL,
        kind TEXT NOT NULL,
        PRIMARY KEY (project_id, source_path, target_path, kind)
    );
    CREATE INDEX idx_repo_index_edges_target ON repo_index_edges (project_id, target_path);
    CREATE TABLE repo_index_symbols (
        project_id TEXT NOT NULL,
        path TEXT NOT NULL,
        name TEXT NOT NULL,
        kind TEXT NOT NULL,
        start_line INTEGER NOT NULL,
        end_line INTEGER NOT NULL,
        signature TEXT,
        is_exported INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX idx_repo_index_symbols_name ON repo_index_symbols (project_id, name);
    CREATE TABLE pr_review_runs (
        id TEXT PRIMARY KEY,
        pr_key TEXT NOT NULL,
        project_id TEXT NOT NULL,
        host TEXT NOT NULL,
        repository TEXT NOT NULL,
        number INTEGER NOT NULL,
        head_sha TEXT NOT NULL,
        base_ref TEXT NOT NULL,
        base_sha TEXT NOT NULL,
        merge_base_sha TEXT NOT NULL,
        scope_mode TEXT NOT NULL,
        source_run_id TEXT,
        status TEXT NOT NULL,
        phase TEXT NOT NULL,
        risk_score INTEGER NOT NULL DEFAULT 0,
        risk_drivers_json TEXT NOT NULL DEFAULT '[]',
        summary_markdown TEXT,
        model_selection_json TEXT,
        published_review_id TEXT,
        publish_lock_token TEXT,
        error_detail TEXT,
        usage_json TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE INDEX idx_pr_review_runs_pr ON pr_review_runs (pr_key, created_at DESC);
    CREATE TABLE pr_review_findings (
        id TEXT PRIMARY KEY,
        run_id TEXT NOT NULL REFERENCES pr_review_runs (id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        severity TEXT NOT NULL,
        title TEXT NOT NULL,
        detail TEXT NOT NULL,
        action TEXT NOT NULL,
        path TEXT,
        line INTEGER,
        side TEXT,
        evidence_json TEXT NOT NULL,
        counter_evidence_json TEXT NOT NULL,
        selected INTEGER NOT NULL DEFAULT 1,
        source_stage TEXT NOT NULL
    );
    CREATE INDEX idx_pr_review_findings_run ON pr_review_findings (run_id);
    CREATE TABLE pr_watcher_cursors (
        project_id TEXT PRIMARY KEY,
        last_polled_at TEXT NOT NULL,
        comment_cursor_since TEXT NOT NULL
    );
    CREATE TABLE pr_comment_activations (
        project_id TEXT NOT NULL,
        comment_id TEXT NOT NULL,
        pr_number INTEGER NOT NULL,
        run_id TEXT,
        processed_at TEXT NOT NULL,
        PRIMARY KEY (project_id, comment_id)
    );",
    // 21: Live Activity push tokens, each tied to the session that registered
    // it: a thread's activity, or (with an empty `thread_id`) the token that
    // starts activities on that device.
    "CREATE TABLE push_activities (
        token TEXT PRIMARY KEY, thread_id TEXT NOT NULL, session_hash TEXT NOT NULL, environment TEXT NOT NULL, created_at TEXT NOT NULL);
     CREATE INDEX push_activities_session ON push_activities (session_hash);",
    // 22: The model options from each model's last accepted user send.
    "CREATE TABLE last_used_model_selections (
        provider_instance_id TEXT NOT NULL, model TEXT NOT NULL, sequence INTEGER NOT NULL, selection TEXT NOT NULL,
        PRIMARY KEY (provider_instance_id, model)
    );",
    // 23: persistent identity and recovery journal for accepted peer imports.
    "CREATE TABLE machine_handoff_imports (
        command_id TEXT PRIMARY KEY, digest TEXT NOT NULL, workspace TEXT NOT NULL, error TEXT
    );
    CREATE INDEX machine_handoff_pending ON threads(id)
        WHERE deleted = 0 AND json_extract(record, '$.machineHandoff.phase') IN ('pending', 'preparing', 'transferring');
    CREATE INDEX machine_handoff_continuation ON thread_entities(thread_id)
        WHERE kind = 'runs' AND json_extract(record, '$.ordinal') = 1 AND json_extract(record, '$.status') = 'queued';",
    // 24: standalone shells the host keeps itself, keyed by the terminal alone.
    "CREATE TABLE host_terminal_descriptors (
        terminal_id TEXT PRIMARY KEY,
        cwd TEXT NOT NULL, reported_cwd TEXT, shell TEXT NOT NULL, label TEXT NOT NULL, cols INTEGER NOT NULL, rows INTEGER NOT NULL,
        exit_code INTEGER, updated_at TEXT NOT NULL, screen TEXT);",
    // 25: per-session push preferences, E2EE alert keys, and Live Activity kind.
    "CREATE TABLE push_device_prefs (
        session_hash TEXT PRIMARY KEY,
        prefs_json TEXT NOT NULL,
        e2ee_public_key TEXT,
        updated_at TEXT NOT NULL
    );
    ALTER TABLE push_activities ADD COLUMN kind TEXT NOT NULL DEFAULT 'thread';",
];

impl Db {
    /// Opens the database at `path`, making it when missing. The file, its
    /// write-ahead log and its shared-memory file are this user's alone:
    /// SQLite gives the two it makes the mode of the database.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        make_private(path);
        let conn = Connection::open(path)?;
        // NORMAL is safe with WAL: a crash of the server loses nothing; only a
        // power loss can undo the last commits, never corrupt the file.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
        )?;
        conn.execute_batch(CONNECTION_PRAGMAS)?;
        let db = Db {
            writer: Arc::new(ReentrantMutex::new(Writer::new(conn))),
            readers: Some(Arc::new(Readers {
                path: path.to_owned(),
                idle: Mutex::new(Vec::new()),
            })),
        };
        db.migrate()?;
        checkpoint_in_background(path.to_owned(), Arc::downgrade(&db.writer));
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, OpenError> {
        let db = Db {
            writer: Arc::new(ReentrantMutex::new(Writer::new(
                Connection::open_in_memory()?,
            ))),
            readers: None,
        };
        db.migrate()?;
        Ok(db)
    }

    /// Runs a read on a read-only connection: it sees every write committed
    /// before it started and never waits for the writer.
    ///
    /// Inside a batch it reads on the writer instead, so the batch sees its
    /// own uncommitted writes.
    pub fn read<T>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        if self.readers.is_none() || self.writer.is_owned_by_current_thread() {
            let guard = self.writer.lock();
            // Borrowed already only when called from inside a `with` closure:
            // then a reader sees the same committed state.
            if let Ok(conn) = guard.conn.try_borrow() {
                return f(&conn);
            }
        }
        let Some(readers) = &self.readers else {
            return Err(rusqlite::Error::InvalidParameterName(
                "read from inside a write on an in-memory database".into(),
            ));
        };
        let idle = crate::util::locked(&readers.idle).pop();
        let conn = match idle {
            Some(c) => c,
            None => {
                let c = Connection::open_with_flags(
                    &readers.path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )?;
                c.execute_batch(CONNECTION_PRAGMAS)?;
                c
            }
        };
        let result = f(&conn);
        let mut idle = crate::util::locked(&readers.idle);
        if idle.len() < IDLE_READERS {
            idle.push(conn);
        }
        result
    }

    fn migrate(&self) -> Result<(), OpenError> {
        let guard = self.writer.lock();
        let mut conn = guard.conn.borrow_mut();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > MIGRATIONS.len() as i64 {
            return Err(OpenError::Newer {
                found: version,
                known: MIGRATIONS.len(),
            });
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Runs `f` on the writer. A transaction `f` opens must be a savepoint
    /// (`Connection::savepoint`): inside a batch it nests in the batch's.
    pub fn with<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let guard = self.writer.lock();
        let mut conn = guard.conn.try_borrow_mut().map_err(|_| {
            rusqlite::Error::InvalidParameterName(
                "the writer was used from inside a write on it".into(),
            )
        })?;
        f(&mut conn)
    }

    /// Runs `f` in one transaction: its writes commit together, or none do if
    /// it fails (or panics). Work queued with `after_commit` runs after the
    /// commit, in order, with the writer still held, so it sees commits in
    /// order; on failure it is dropped. A batch inside a batch joins it.
    ///
    /// `f` must not await or hand work to another thread that writes: the
    /// writer stays locked for the whole of it.
    pub fn batch<T, E: From<rusqlite::Error>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let guard = self.writer.lock();
        if guard.pending.borrow().is_some() {
            return f();
        }
        guard.conn.borrow().execute_batch("BEGIN IMMEDIATE")?;
        *guard.pending.borrow_mut() = Some(Vec::new());
        let open = OpenBatch {
            writer: &guard,
            done: false,
        };
        let result = f();
        open.finish(result.is_ok())?;
        result
    }

    /// Whether a batch is open on this thread: what it wrote is not committed yet.
    pub fn in_batch(&self) -> bool {
        self.writer.is_owned_by_current_thread() && self.writer.lock().pending.borrow().is_some()
    }

    /// Runs `f` once the batch open on this thread commits, or now if none is.
    pub fn after_commit(&self, f: impl FnOnce() + Send + 'static) {
        self.defer(When::Committed, Box::new(f));
    }

    /// Like `after_commit`, after all of the batch's `after_commit` work: for
    /// telling others, once everything the batch changed in memory is in place.
    pub fn after_commit_notify(&self, f: impl FnOnce() + Send + 'static) {
        self.defer(When::Notify, Box::new(f));
    }

    fn defer(&self, when: When, f: Deferred) {
        if self.writer.is_owned_by_current_thread() {
            let guard = self.writer.lock();
            if let Some(pending) = guard.pending.borrow_mut().as_mut() {
                pending.push((when, f));
                return;
            }
        }
        f();
    }

    /// Writes a compact copy of the whole database to `to` (`VACUUM INTO`):
    /// consistent as of one moment, without the write-ahead log, and readable
    /// by this user only. `to` must not exist. Other writers wait meanwhile.
    pub fn backup_to(&self, to: &Path) -> rusqlite::Result<()> {
        if to.exists() {
            return Err(rusqlite::Error::InvalidPath(to.to_owned()));
        }
        let Some(target) = to.to_str() else {
            return Err(rusqlite::Error::InvalidPath(to.to_owned()));
        };
        self.with(|c| c.execute("VACUUM INTO ?1", params![target]).map(|_| ()))?;
        if let Err(e) = crate::util::tighten(to) {
            tracing::warn!("{} could not be made private: {e}", to.display());
        }
        Ok(())
    }

    pub fn meta_get(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.with(|c| {
            c.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
        })
    }

    pub fn meta_set(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map(|_| ())
        })
    }
}

impl Writer {
    fn new(conn: Connection) -> Self {
        Writer {
            conn: RefCell::new(conn),
            pending: RefCell::new(None),
        }
    }
}

/// The batch open on the writer. Rolls back if dropped unfinished (a panic).
struct OpenBatch<'a> {
    writer: &'a Writer,
    done: bool,
}

impl OpenBatch<'_> {
    /// Commits (or rolls back) and runs the deferred work of a commit.
    fn finish(mut self, commit: bool) -> rusqlite::Result<()> {
        self.done = true;
        let deferred = self.writer.pending.borrow_mut().take().unwrap_or_default();
        let conn = self.writer.conn.borrow();
        if !commit {
            return conn.execute_batch("ROLLBACK");
        }
        if let Err(e) = conn.execute_batch("COMMIT") {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e);
        }
        drop(conn);
        // In order, the notifications last.
        let (committed, notify): (Vec<_>, Vec<_>) = deferred
            .into_iter()
            .partition(|(when, _)| *when == When::Committed);
        for (_, f) in committed.into_iter().chain(notify) {
            f();
        }
        Ok(())
    }
}

impl Drop for OpenBatch<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.writer.pending.borrow_mut().take();
            if let Ok(conn) = self.writer.conn.try_borrow() {
                let _ = conn.execute_batch("ROLLBACK");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Migration 18: what a thread was allowed for good follows its tools to
    /// their new names; a rule for anything else is left as it is.
    #[test]
    fn allowed_tools_are_kept_under_the_tools_new_names() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[12]).unwrap();
        for rule in [
            "mcp__t3__t3_thread_read",
            "mcp__t3__html_render",
            "mcp__domovoi__html_render",
            "Bash(ls)",
            "mcp__other__t3_thing",
        ] {
            conn.execute(
                "INSERT INTO thread_permission_rules VALUES ('t1', 'claudeAgent', ?1, 'now')",
                [rule],
            )
            .unwrap();
        }
        conn.execute_batch(MIGRATIONS[17]).unwrap();
        let mut rules: Vec<String> = conn
            .prepare("SELECT rule FROM thread_permission_rules")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rules.sort();
        assert_eq!(
            rules,
            [
                "Bash(ls)",
                "mcp__domovoi__html_render",
                "mcp__domovoi__thread_read",
                "mcp__other__t3_thing"
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_database_files_are_private_new_or_old() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir =
            std::env::temp_dir().join(format!("domovoi-db-private-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("domovoi.sqlite");

        // A new database: all three files are made private.
        let db = Db::open(&path).unwrap();
        db.meta_set("k", "v").unwrap();
        for file in files(&path) {
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }

        // One an older server made, opened while its WAL files are there:
        // what `domovoi-server pair` does beside a running server.
        for file in files(&path) {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let again = Db::open(&path).unwrap();
        assert_eq!(again.meta_get("k").unwrap().as_deref(), Some("v"));
        for file in files(&path) {
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }
        drop((db, again));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn meta(db: &Db) -> Option<String> {
        db.read(|c| {
            c.query_row("SELECT value FROM meta WHERE key = 'k'", [], |r| r.get(0))
                .optional()
        })
        .unwrap()
    }

    #[test]
    fn a_database_from_a_newer_server_does_not_open() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-db-newer-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("domovoi.sqlite");
        drop(Db::open(&path).unwrap());
        let newer = MIGRATIONS.len() as i64 + 1;
        Connection::open(&path)
            .unwrap()
            .execute_batch(&format!("PRAGMA user_version = {newer}"))
            .unwrap();
        match Db::open(&path) {
            Err(OpenError::Newer { found, known }) => {
                assert_eq!((found, known), (newer, MIGRATIONS.len()))
            }
            other => panic!("opened a newer database: {:?}", other.err()),
        }
        // Nothing was changed: the version is still the newer one.
        let version: i64 = Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, newer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_backup_is_a_whole_private_copy_and_never_replaces_a_file() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-db-backup-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("domovoi.sqlite")).unwrap();
        db.meta_set("k", "v").unwrap();
        let copy = dir.join("copy.sqlite");
        db.backup_to(&copy).unwrap();
        db.meta_set("k", "later").unwrap();
        assert_eq!(
            meta(&Db::open(&copy).unwrap()).as_deref(),
            Some("v"),
            "the copy is as of the backup"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(
            db.backup_to(&copy).is_err(),
            "an existing file is not written over"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_batch_leaves_nothing_and_runs_no_deferred_work() {
        let db = Db::open_in_memory().unwrap();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r: Result<(), rusqlite::Error> = db.batch(|| {
            db.meta_set("k", "v")?;
            let ran = ran.clone();
            db.after_commit(move || ran.store(true, std::sync::atomic::Ordering::SeqCst));
            assert_eq!(
                meta(&db).as_deref(),
                Some("v"),
                "the batch sees its own write"
            );
            Err(rusqlite::Error::QueryReturnedNoRows)
        });
        assert!(r.is_err());
        assert_eq!(meta(&db), None);
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn a_batch_commits_its_savepoints_together_and_then_runs_deferred_work_in_order() {
        let db = Db::open_in_memory().unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        db.batch(|| {
            for i in 0..3 {
                db.with(|c| {
                    let sp = c.savepoint()?;
                    sp.execute(
                        "INSERT OR REPLACE INTO meta (key, value) VALUES ('k', ?1)",
                        params![i.to_string()],
                    )?;
                    sp.commit()
                })?;
                let order = order.clone();
                db.after_commit(move || order.lock().unwrap().push(i));
            }
            assert!(
                order.lock().unwrap().is_empty(),
                "nothing runs before the commit"
            );
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
        assert_eq!(meta(&db).as_deref(), Some("2"));
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn a_batchs_notifications_run_after_all_its_other_deferred_work() {
        let db = Db::open_in_memory().unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let note = |what: &'static str| {
            let order = order.clone();
            move || order.lock().unwrap().push(what)
        };
        db.batch(|| {
            db.after_commit(note("state 1"));
            db.after_commit_notify(note("tell 1"));
            db.after_commit(note("state 2"));
            db.after_commit_notify(note("tell 2"));
            Ok::<_, rusqlite::Error>(())
        })
        .unwrap();
        assert_eq!(
            *order.lock().unwrap(),
            vec!["state 1", "state 2", "tell 1", "tell 2"]
        );
        // With no batch open, each runs at once.
        db.after_commit_notify(note("now"));
        assert_eq!(order.lock().unwrap().last(), Some(&"now"));
    }

    #[test]
    fn a_panicking_batch_rolls_back_and_the_writer_stays_usable() {
        let db = Db::open_in_memory().unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), rusqlite::Error> = db.batch(|| {
                db.meta_set("k", "v").unwrap();
                panic!("handler bug");
            });
        }));
        assert!(caught.is_err());
        assert_eq!(meta(&db), None);
        db.meta_set("k", "after").unwrap();
        assert_eq!(meta(&db).as_deref(), Some("after"));
    }

    #[test]
    fn a_long_read_does_not_hold_up_a_write() {
        let dir = std::env::temp_dir().join(format!("domovoi-db-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("t.sqlite")).unwrap();
        db.meta_set("k", "before").unwrap();
        let (reading, read_started) = std::sync::mpsc::channel();
        let (written, write_done) = std::sync::mpsc::channel::<()>();
        let reader = db.clone();
        let seen = std::thread::spawn(move || {
            reader.read(|c| {
                let before: String =
                    c.query_row("SELECT value FROM meta WHERE key = 'k'", [], |r| r.get(0))?;
                reading.send(()).unwrap();
                // Still inside the read while the write happens.
                write_done
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("the write went ahead");
                Ok(before)
            })
        });
        read_started.recv().unwrap();
        db.meta_set("k", "after").unwrap();
        written.send(()).unwrap();
        assert_eq!(
            seen.join().unwrap().unwrap(),
            "before",
            "a read sees the database as it started"
        );
        assert_eq!(
            db.read(
                |c| c.query_row("SELECT value FROM meta WHERE key = 'k'", [], |r| r
                    .get::<_, String>(0))
            )
            .unwrap(),
            "after"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
