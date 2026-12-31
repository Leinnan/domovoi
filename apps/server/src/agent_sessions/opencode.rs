//! Discover terminal sessions through OpenCode's v2 API and import their visible history.
#![expect(
    clippy::disallowed_types,
    reason = "OpenCode's projected session messages"
)]

use super::{
    Failure, Identity, ImportSource, MAX_IMPORT_HISTORY_BYTES, MAX_IMPORT_TRANSCRIPTS,
    MAX_IMPORTED_MESSAGES, MAX_TRANSCRIPTS_PER_SOURCE, ParsedThread, RECENT_THREAD_WINDOW_MS,
    ScanEnv, SessionLocation, Source, ThreadMessage, ThreadPlacement, directory_identity,
    identified_message_events, normalize_for_comparison, recorded_imports, resolve,
    resolve_session_project, write_thread,
};
use crate::adapters::opencode::{NativeSession, OpenCodeServer, message_text};
use crate::orchestration::events::Origin;
use crate::settings::Settings;
use crate::store::{Store, StoreError};
use domovoi_model::typed::{
    AgentSessionImportResult, AppThread, ConversationMessage, EventBody, OptionSelection,
    OptionValue, Run, RuntimeMode, ThreadChange, Timestamp,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

const INSTANCE: &str = "opencode";
static IMPORT: Mutex<()> = Mutex::const_new(());

pub(crate) struct Snapshot {
    server: Arc<OpenCodeServer>,
    pub sessions: Vec<NativeSession>,
    pub truncated: bool,
}

impl Snapshot {
    pub async fn read(settings: &Settings) -> Option<Self> {
        if !crate::provider_switch::Switches::from_settings(settings)
            .of(INSTANCE)
            .import_sessions
        {
            return None;
        }
        crate::providers::executable(crate::adapters::opencode::OPENCODE_TOOL).ok()?;
        let host = crate::adapters::HOST.get()?;
        let server = host.opencode().await.ok()?;
        let now = crate::time_fmt::now_millis();
        match server
            .terminal_sessions(now - RECENT_THREAD_WINDOW_MS, MAX_TRANSCRIPTS_PER_SOURCE)
            .await
        {
            Ok((sessions, truncated)) => Some(Self {
                server,
                sessions,
                truncated,
            }),
            Err(error) => {
                tracing::debug!(%error, "could not list OpenCode terminal sessions");
                None
            }
        }
    }

    /// Fetch changed transcripts only. Database writes from background and manual imports share a lock.
    pub async fn import(
        &self,
        env: &ScanEnv,
        store: &Store,
        project_id: Option<&str>,
        expected_root: Option<&str>,
    ) -> Result<AgentSessionImportResult, Failure> {
        let _import = IMPORT.lock().await;
        let env = env.clone();
        let reader = store.clone();
        let sessions = self.sessions.clone();
        let project_id = project_id.map(str::to_owned);
        let expected_root = expected_root.map(str::to_owned);
        let candidates = tokio::task::spawn_blocking(move || {
            import_candidates(
                &env,
                &reader,
                &sessions,
                project_id.as_deref(),
                expected_root.as_deref(),
            )
        })
        .await
        .map_err(Failure::read_projects)??;
        let mut result = AgentSessionImportResult {
            imported_count: 0,
            skipped_count: 0,
        };
        for (session, project, worktree_path, branch) in candidates {
            let (thread, details) = match self.transcript(&session).await {
                Ok(Some(transcript)) => transcript,
                Ok(None) => continue,
                Err(error) => {
                    tracing::debug!(session = %session.id, %error, "could not read OpenCode terminal history");
                    result.skipped_count += 1;
                    continue;
                }
            };
            let source = ImportSource {
                identity: Identity {
                    file_path: format!("opencode:{}", session.id),
                    size: 0,
                    mtime_ms: Some(session.time.updated),
                    device: 0,
                    inode: None,
                    birthtime_ms: Some(session.time.created),
                },
                provider: INSTANCE.into(),
                provider_instance_id: INSTANCE.into(),
                provider_session_id: session.id.clone(),
                resolved_cwd: Some(session.location.directory.clone()),
            };
            let writer = store.clone();
            let wrote = tokio::task::spawn_blocking(move || {
                writer.db().batch(|| {
                    if writer
                        .get_project(&project.id)?
                        .is_none_or(|current| current.workspace_root != project.workspace_root)
                    {
                        return Ok(None);
                    }
                    write_thread(
                        &writer,
                        &project.id,
                        &project.workspace_root,
                        &thread,
                        &source,
                        RuntimeMode::ApprovalRequired,
                        Some(&details),
                        ThreadPlacement {
                            worktree_path: worktree_path.as_deref(),
                            branch: branch.as_deref(),
                            gone_worktree: None,
                        },
                    )
                    .map_err(StoreError::Invalid)
                })
            })
            .await
            .map_err(Failure::read_projects)?;
            match wrote {
                Ok(Some(true)) => result.imported_count += 1,
                Ok(_) => result.skipped_count += 1,
                Err(error) => {
                    tracing::warn!(session = %session.id, %error, "could not import OpenCode terminal history");
                    result.skipped_count += 1;
                }
            }
        }
        Ok(result)
    }

    async fn transcript(
        &self,
        session: &NativeSession,
    ) -> Result<Option<(ParsedThread, TranscriptDetails)>, String> {
        let mut messages = Vec::new();
        let mut bytes = 0;
        let mut cursor = None::<String>;
        let mut omitted = 0;
        let mut seen = HashSet::new();
        let mut more_history = false;
        // Most sessions need one page. Bound tool-only or unusually long histories too.
        for _ in 0..20 {
            let (page, next) = self
                .server
                .messages(&session.id, cursor.as_deref(), None)
                .await?;
            more_history = next.is_some() && next != cursor;
            for entry in &page {
                let Some((id, message)) = read_message(entry) else {
                    continue;
                };
                if !seen.insert(id.clone()) {
                    continue;
                }
                if messages.len() == MAX_IMPORTED_MESSAGES
                    || bytes + message.text.len() > MAX_IMPORT_HISTORY_BYTES
                {
                    omitted += 1;
                    break;
                }
                bytes += message.text.len();
                messages.push((id, message));
            }
            if omitted > 0 || !more_history {
                break;
            }
            cursor = next;
        }
        if more_history {
            omitted += 1;
        }
        let mut has_user = messages.iter().any(|(_, message)| message.role == "user");
        if (omitted > 0 || !has_user)
            && let Some(message) = self.server.first_user_message(&session.id).await?
            && let Some((id, mut first)) = read_message(&message)
            && !messages.iter().any(|(held, _)| held == &id)
        {
            if messages.len() == MAX_IMPORTED_MESSAGES
                && let Some((_, omitted_message)) = messages.pop()
            {
                bytes -= omitted_message.text.len();
            }
            let mut end = first
                .text
                .len()
                .min(MAX_IMPORT_HISTORY_BYTES.saturating_sub(bytes))
                .min(16 * 1024);
            while !first.text.is_char_boundary(end) {
                end -= 1;
            }
            if end > 0 {
                first.text.truncate(end);
                messages.push((id, first));
                has_user = true;
            }
        }
        if !has_user {
            return Ok(None);
        }
        messages.reverse();
        let (message_ids, messages) = messages.into_iter().unzip();
        let model = session.model.as_ref();
        let agent = session.agent.as_deref();
        let mut options = Vec::new();
        for (key, value) in [
            ("variant", model.and_then(|m| m.variant.as_deref())),
            (
                "agent",
                agent.filter(|agent| !matches!(*agent, "build" | "plan")),
            ),
        ] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                options.push(OptionSelection {
                    id: key.into(),
                    value: OptionValue::Choice(value.into()),
                });
            }
        }
        let thread = ParsedThread {
            source: Source::OpenCode,
            provider_instance_id: INSTANCE.into(),
            provider_session_id: session.id.clone(),
            native_id: None,
            title: session.title.clone(),
            model: model.map(|model| model.slug()),
            created_at: crate::time_fmt::iso_from_millis(session.time.created),
            updated_at: crate::time_fmt::iso_from_millis(session.time.updated),
            messages,
            omitted_message_count: omitted,
        };
        Ok(Some((
            thread,
            TranscriptDetails {
                message_ids,
                options,
                plan: agent == Some("plan"),
            },
        )))
    }
}

fn import_candidates(
    env: &ScanEnv,
    store: &Store,
    sessions: &[NativeSession],
    project_id: Option<&str>,
    expected_root: Option<&str>,
) -> Result<
    Vec<(
        NativeSession,
        crate::wire::shell::ProjectShell,
        Option<String>,
        Option<String>,
    )>,
    Failure,
> {
    let projects = store.list_projects().map_err(Failure::read_projects)?;
    let known_roots = projects
        .iter()
        .filter(|project| project_id.is_none_or(|id| id == project.id))
        .map(|project| {
            (
                directory_identity(&resolve(&project.workspace_root)),
                project,
            )
        })
        .collect::<HashMap<_, _>>();
    let known_imports = recorded_imports(store)
        .map_err(Failure::read_projects)?
        .into_iter()
        .filter(|(_, _, source)| source.provider_instance_id == INSTANCE)
        .fold(
            HashMap::<String, Option<i64>>::new(),
            |mut imports, (_, _, source)| {
                let updated = source.identity.mtime_ms;
                let recorded = imports.entry(source.provider_session_id).or_default();
                *recorded = (*recorded).max(updated);
                imports
            },
        );
    let mut candidates = Vec::new();
    let mut counts = HashMap::<&str, usize>::new();
    let mut eligibility = HashMap::new();
    for session in sessions {
        if known_imports
            .get(&session.id)
            .is_some_and(|updated| *updated >= Some(session.time.updated))
        {
            continue;
        }
        let found = eligibility
            .entry(&session.location.directory)
            .or_insert_with(|| {
                if !Path::new(&session.location.directory).is_absolute() {
                    return None;
                }
                let rp = resolve_session_project(
                    env,
                    &SessionLocation::plain(session.location.directory.as_str()),
                )?;
                let project = known_roots.get(&rp.key).copied()?;
                Some((project, rp.worktree_path, rp.branch))
            });
        let Some((project, worktree_path, branch)) = found else {
            continue;
        };
        if expected_root.is_some_and(|root| {
            normalize_for_comparison(root) != normalize_for_comparison(&project.workspace_root)
        }) {
            return Err(Failure::ProjectChanged {
                project_id: project.id.clone(),
            });
        }
        let count = counts.entry(&project.id).or_default();
        if *count >= MAX_IMPORT_TRANSCRIPTS {
            continue;
        }
        let id = format!("import:{INSTANCE}:{}", session.id);
        match store.app_thread(&id).map_err(Failure::read_projects)? {
            Some(thread)
                if thread.deleted_at.is_some()
                    || !store
                        .records::<Run>(&id)
                        .map_err(Failure::read_projects)?
                        .is_empty() =>
            {
                continue;
            }
            None if super::native_thread_owned(store, INSTANCE, &session.id) => continue,
            _ => {}
        }
        *count += 1;
        candidates.push((
            session.clone(),
            (*project).clone(),
            worktree_path.clone(),
            branch.clone(),
        ));
    }
    Ok(candidates)
}

pub(super) struct TranscriptDetails {
    pub message_ids: Vec<String>,
    pub options: Vec<OptionSelection>,
    pub plan: bool,
}

fn read_message(entry: &Value) -> Option<(String, ThreadMessage)> {
    let (role, text) = message_text(entry)?;
    if role == "summary" || (role == "assistant" && entry["time"]["completed"].is_null()) {
        return None;
    }
    let id = entry["id"].as_str()?.to_owned();
    let timestamp = entry["time"]["created"].as_i64()?;
    Some((
        id,
        ThreadMessage {
            role: role.into(),
            text,
            created_at: crate::time_fmt::iso_from_millis(timestamp),
        },
    ))
}

pub(super) fn append_messages(
    store: &Store,
    id: &str,
    mut record: AppThread,
    thread: &ParsedThread,
    native_ids: &[String],
) -> Result<bool, String> {
    if !store
        .records::<Run>(id)
        .map_err(|error| error.to_string())?
        .is_empty()
    {
        return Ok(false);
    }
    let known = store
        .records::<ConversationMessage>(id)
        .map_err(|error| error.to_string())?;
    let prefix = format!("{id}:native:");
    let imported: HashSet<&str> = known
        .iter()
        .filter_map(|message| message.id.as_str().strip_prefix(&prefix))
        .collect();
    let origin = Origin {
        driver: None,
        provider_instance_id: Some(INSTANCE.into()),
        command_id: None,
    };
    let mut seen = HashSet::new();
    let mut events = thread
        .messages
        .iter()
        .zip(native_ids)
        .filter(|(_, native)| !imported.contains(native.as_str()) && seen.insert(native.as_str()))
        .enumerate()
        .flat_map(|(index, (message, native))| {
            identified_message_events(id, known.len() + index, message, Some(native))
        })
        .map(|event| (event, origin.clone()))
        .collect::<Vec<_>>();
    if !events.is_empty() {
        record.updated_at = Timestamp::from(thread.updated_at.as_str());
        if record.settled_override == Some(Some(domovoi_model::typed::SettledOverride::Settled)) {
            record.settled_at = Some(Some(record.updated_at.clone()));
        }
        events.push((
            EventBody::Thread {
                change: ThreadChange::MetadataUpdated,
                thread: Box::new(record),
            },
            origin,
        ));
        store
            .append_events(id, events)
            .map_err(|error| error.to_string())?;
    }
    Ok(true)
}
