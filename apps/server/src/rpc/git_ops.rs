//! Git writes, review diffs, worktree setup progress and opening a folder in
//! an editor (t3code `GitWorkflowService`, `ReviewService`,
//! `WorktreeSetupTracker`, `externalLauncher`).

use super::Never;
use crate::state::ConnCtx;
use crate::store::Store;
use crate::vcs_ops::{self, DiffFileContentsInput, DiffPreviewInput, GitCommandError, sent};
use crate::worktree_setup::Snapshot;
use domovoi_model::typed::Run;
use domovoi_rpc::Router;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefInput {
    cwd: String,
    ref_name: String,
    #[serde(default)]
    switch_ref: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateWorktreeInput {
    cwd: String,
    ref_name: String,
    new_ref_name: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoveWorktreeInput {
    cwd: String,
    path: String,
    #[serde(default)]
    force: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadOnly {
    thread_id: String,
}

/// `VcsInitInput`.
#[derive(Deserialize)]
struct InitInput {
    #[serde(default, deserialize_with = "sent::text")]
    cwd: String,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    kind: Option<String>,
}

/// `VcsPullInput`.
#[derive(Deserialize)]
struct PullInput {
    #[serde(default, deserialize_with = "sent::text")]
    cwd: String,
}

/// What `vcs.refreshStatus` is asked with: a checkout, and whether to leave its upstream out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshStatusInput {
    #[serde(default, deserialize_with = "sent::text")]
    cwd: String,
    #[serde(default, deserialize_with = "sent::is_true")]
    local_only: bool,
}

/// `WorktreeSetupCancelResult`.
#[derive(Serialize)]
struct Cancelled {
    cancelled: bool,
}

/// `subscribeWorktreeSetup`: the thread's current setup (or null), then updates.
fn worktree_setup_stream(input: ThreadOnly) -> BoxStream<'static, Result<Option<Snapshot>, Never>> {
    let tracker = crate::worktree_setup::tracker();
    async_stream::stream! {
        let mut rx = tracker.subscribe();
        let current = tracker.current(&input.thread_id);
        let mut last = current.as_ref().map_or(0, |r| r.sequence);
        yield Ok(current);
        loop {
            match rx.recv().await {
                Ok((tid, record)) if tid == input.thread_id => {
                    let seq = record.sequence;
                    if seq > last || seq == 1 {
                        last = seq;
                        yield Ok(Some(record));
                    }
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => {
                    if let Some(r) = tracker.current(&input.thread_id) {
                        last = r.sequence;
                        yield Ok(Some(r));
                    }
                }
                Err(RecvError::Closed) => return,
            }
        }
    }
    .boxed()
}

// ---- switching a shared checkout ----

/// Refuses while a thread works in the checkout `cwd` is in: a switch would
/// move its files in the middle of a run. Other worktrees do not count.
async fn assert_checkout_idle(
    store: &Store,
    operation: &str,
    cwd: &str,
) -> Result<(), GitCommandError> {
    // Not a checkout: git says so itself.
    let Some(root) = vcs_ops::checkout_root(cwd).await else {
        return Ok(());
    };
    let unread = |e: crate::store::StoreError| {
        vcs_ops::command_error(operation, "git checkout", cwd, e.to_string(), None)
    };
    let projects: HashMap<String, String> = store
        .list_projects()
        .map_err(unread)?
        .into_iter()
        .map(|project| (project.id.to_string(), project.workspace_root))
        .collect();
    let mut shared: HashMap<String, bool> = HashMap::new();
    let mut busy = vec![];
    for thread in store.app_threads().map_err(unread)? {
        let Some(folder) = thread
            .worktree_path
            .as_ref()
            .or_else(|| projects.get(thread.project_id.as_str()))
        else {
            continue;
        };
        let shares = match shared.get(folder) {
            Some(shares) => *shares,
            None => {
                let shares = is_in_checkout(folder, &root).await;
                shared.insert(folder.clone(), shares);
                shares
            }
        };
        if shares
            && crate::mcp::active_run(&store.records::<Run>(thread.id.as_str()).map_err(unread)?)
                .is_some()
        {
            busy.push(format!("'{}'", thread.title));
        }
    }
    let names = match busy.as_slice() {
        [] => return Ok(()),
        [one] => format!("{one} is"),
        [one, two] => format!("{one} and {two} are"),
        [one, two, more @ ..] => format!("{one}, {two} and {} more are", more.len()),
    };
    Err(vcs_ops::command_error(
        operation,
        "git checkout",
        cwd,
        format!(
            "{names} still working in this checkout. Wait until that is done, or use a worktree for the other branch."
        ),
        None,
    ))
}

/// Whether `folder` belongs to the checkout at `root`, as a package in a
/// monorepo does, and not to a repository of its own inside it.
async fn is_in_checkout(folder: &str, root: &str) -> bool {
    let Ok(real) = tokio::fs::canonicalize(folder).await else {
        return false;
    };
    let Ok(root_path) = tokio::fs::canonicalize(Path::new(root)).await else {
        return false;
    };
    real == root_path
        || (real.starts_with(&root_path)
            && vcs_ops::checkout_root(folder).await.as_deref() == Some(root))
}

// ---- registration ----

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary(
        "vcs.createRef",
        |ctx: Arc<ConnCtx>, i: RefInput| async move {
            let switch = i.switch_ref.unwrap_or(false);
            if switch {
                assert_checkout_idle(&ctx.state.store, "GitVcsDriver.createRef", &i.cwd).await?;
            }
            vcs_ops::create_ref(&i.cwd, &i.ref_name, switch).await
        },
    )
    .unary(
        "vcs.switchRef",
        |ctx: Arc<ConnCtx>, i: RefInput| async move {
            assert_checkout_idle(&ctx.state.store, "GitVcsDriver.switchRef", &i.cwd).await?;
            vcs_ops::switch_ref(&i.cwd, &i.ref_name).await
        },
    )
    .unary(
        "vcs.createWorktree",
        |_ctx: Arc<ConnCtx>, i: CreateWorktreeInput| async move {
            vcs_ops::create_worktree(
                &i.cwd,
                &i.ref_name,
                i.new_ref_name.as_deref(),
                i.path.as_deref(),
            )
            .await
        },
    )
    .unary(
        "vcs.removeWorktree",
        |_ctx: Arc<ConnCtx>, i: RemoveWorktreeInput| async move {
            vcs_ops::remove_worktree(&i.cwd, &i.path, i.force.unwrap_or(false)).await
        },
    )
    .unary("vcs.init", |_ctx: Arc<ConnCtx>, i: InitInput| async move {
        vcs_ops::init(&i.cwd, i.kind.as_deref()).await
    })
    .unary("vcs.pull", |_ctx: Arc<ConnCtx>, i: PullInput| async move {
        vcs_ops::pull(&i.cwd).await
    })
    .unary(
        "vcs.refreshStatus",
        |_ctx: Arc<ConnCtx>, i: RefreshStatusInput| async move {
            Ok::<_, Never>(vcs_ops::refresh_status(&i.cwd, i.local_only).await)
        },
    )
    .unary(
        "review.getDiffPreview",
        |_ctx: Arc<ConnCtx>, i: DiffPreviewInput| async move { vcs_ops::diff_preview(&i).await },
    )
    .unary(
        "review.getDiffFileContents",
        |_ctx: Arc<ConnCtx>, i: DiffFileContentsInput| async move {
            vcs_ops::diff_file_contents(&i).await
        },
    )
    .stream(
        "subscribeWorktreeSetup",
        |_ctx: Arc<ConnCtx>, i: ThreadOnly| worktree_setup_stream(i),
    )
    .unary(
        "worktreeSetup.cancel",
        |_ctx: Arc<ConnCtx>, i: ThreadOnly| async move {
            Ok::<_, Never>(Cancelled {
                cancelled: crate::worktree_setup::tracker().cancel(&i.thread_id),
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::orchestration::commands::Orchestrator;
    use domovoi_model::typed::ThreadLaunchInput;
    use serde_json::json;

    #[tokio::test]
    async fn a_checkout_is_not_switched_while_a_thread_works_in_it() {
        let dir = std::env::temp_dir().join(format!("domovoi-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = dir.join("repo");
        std::fs::create_dir_all(repo.join("package")).unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status();
            assert!(status.unwrap().success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@t"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Initial"]);
        git(&["worktree", "add", "-q", "-b", "side", "../side"]);

        // The project is a folder inside the checkout.
        let store = Store::new(Db::open_in_memory().unwrap());
        let shell = json!({
            "id": "p", "title": "p", "hasCustomTitle": false, "autoPull": false, "workspaceRoot": repo.join("package"), "defaultModelSelection": null,
            "scripts": [], "createdAt": "t", "updatedAt": "t",
        });
        store
            .create_project(serde_json::from_value(shell).unwrap(), None)
            .unwrap();
        let (orchestrator, _effects) = Orchestrator::new(store);
        let store = orchestrator.store();
        let idle = async |cwd: &Path| {
            assert_checkout_idle(store, "GitVcsDriver.switchRef", &cwd.to_string_lossy()).await
        };
        assert_eq!(idle(&repo).await, Ok(()));

        let input: ThreadLaunchInput = serde_json::from_value(json!({
            "commandId": "c", "creationSource": "web", "threadId": "t1", "projectId": "p", "title": "Do it",
            "generateTitle": false, "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" },
            "runtimeMode": "approval-required", "interactionMode": "default",
            "workspaceStrategy": { "type": "root" },
            "initialMessage": { "messageId": "m1", "text": "hello", "attachments": [] },
        }))
        .unwrap();
        orchestrator.launch_thread(input).await.unwrap();
        let refused = idle(&repo).await.unwrap_err().detail;
        assert!(refused.contains("'Do it' is still working"), "{refused}");
        assert_eq!(idle(&dir.join("side")).await, Ok(()), "another worktree");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
