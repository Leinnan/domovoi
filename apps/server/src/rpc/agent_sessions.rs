//! `agentSessions.scan` / `agentSessions.import` over [`crate::agent_sessions`].
//! Both read files, so they run on the blocking pool.
//! `agentSessions.removeImported` deletes the threads an instance's import made.

use crate::agent_sessions::{self as sessions, Failure, ScanEnv};
use crate::state::ConnCtx;
use domovoi_model::typed::AgentSessionRemoveImportedResult;
use domovoi_model::typed::command::{Command, ThreadDelete};
use domovoi_rpc::Router;
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportInput {
    project_id: String,
    expected_workspace_root: Option<String>,
}

/// `agentSessions.removeImported`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoveImportedInput {
    instance_id: String,
    /// Also the threads work went on in here. Without it they are kept.
    #[serde(default)]
    include_continued: bool,
    /// Count only; nothing is removed.
    #[serde(default)]
    dry_run: bool,
}

/// Deletes the imported threads of an instance as `thread.delete` does (they
/// can no longer be opened, and a later import does not bring them back).
/// Those work went on in here are kept unless `include_continued`; a
/// `dry_run` only counts.
pub(crate) async fn remove_imported_of(
    state: &crate::state::SharedState,
    instance: &str,
    include_continued: bool,
    dry_run: bool,
) -> Result<AgentSessionRemoveImportedResult, Failure> {
    let store = state.store.clone();
    let of = instance.to_owned();
    let threads = tokio::task::spawn_blocking(move || sessions::imported_threads(&store, &of))
        .await
        .map_err(Failure::read_projects)??;
    let kept = if include_continued {
        0
    } else {
        threads.iter().filter(|(_, continued)| *continued).count()
    };
    let chosen: Vec<&String> = threads
        .iter()
        .filter(|(_, continued)| include_continued || !continued)
        .map(|(id, _)| id)
        .collect();
    if dry_run {
        return Ok(AgentSessionRemoveImportedResult {
            removed_count: chosen.len() as u64,
            kept_continued_count: kept as u64,
        });
    }
    let mut removed = 0;
    for id in chosen {
        let command = Command::ThreadDelete(Box::new(ThreadDelete {
            command_id: format!("remove-imported:{}", crate::util::new_uuid()).into(),
            thread_id: id.as_str().into(),
            only_if_unused: None,
        }));
        match state.orchestrator.dispatch(command).await {
            Ok(_) => removed += 1,
            Err(refused) => {
                tracing::warn!(thread = %id, "an imported thread was not removed: {refused:?}")
            }
        }
    }
    tracing::info!(instance, removed, kept, "removed imported sessions");
    Ok(AgentSessionRemoveImportedResult {
        removed_count: removed,
        kept_continued_count: kept as u64,
    })
}

async fn remove_imported(
    ctx: Arc<ConnCtx>,
    input: RemoveImportedInput,
) -> Result<AgentSessionRemoveImportedResult, Failure> {
    remove_imported_of(
        &ctx.state,
        &input.instance_id,
        input.include_continued,
        input.dry_run,
    )
    .await
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary(
        "agentSessions.scan",
        |ctx: Arc<ConnCtx>, _input: IgnoredAny| async move {
            let settings = ctx.state.settings.read().await.clone();
            let env = ScanEnv::new(&settings, &ctx.state.paths.home);
            let open_code = sessions::opencode::Snapshot::read(&settings).await;
            let store = ctx.state.store.clone();
            // A scan that did not end (it panicked) is told as one that could not read.
            tokio::task::spawn_blocking(move || {
                sessions::scan_with_opencode(&env, &store, open_code.as_ref())
            })
            .await
            .map_err(Failure::read_projects)?
        },
    )
    .unary(
        "agentSessions.import",
        |ctx: Arc<ConnCtx>, input: ImportInput| async move {
            let settings = ctx.state.settings.read().await.clone();
            let env = ScanEnv::new(&settings, &ctx.state.paths.home);
            let file_env = env.clone();
            let store = ctx.state.store.clone();
            let project_id = input.project_id.clone();
            let expected = input.expected_workspace_root.clone();
            let mut result = tokio::task::spawn_blocking(move || {
                sessions::import_recent(&file_env, &store, &project_id, expected.as_deref())
            })
            .await
            .map_err(Failure::read_projects)??;
            if let Some(snapshot) = sessions::opencode::Snapshot::read(&settings).await {
                let imported = snapshot
                    .import(
                        &env,
                        &ctx.state.store,
                        Some(&input.project_id),
                        input.expected_workspace_root.as_deref(),
                    )
                    .await?;
                result.imported_count += imported.imported_count;
                result.skipped_count += imported.skipped_count;
            }
            Ok::<_, Failure>(result)
        },
    )
    .unary("agentSessions.removeImported", remove_imported)
}
