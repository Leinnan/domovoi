//! VCS RPCs. Subscriptions are driven by the shared `WorkspaceWatcher`
//! (`notify` events debounced per workspace root, with automatic polling fallback).

use super::Never;
use crate::state::ConnCtx;
use crate::vcs;
use crate::vcs_ops::sent;
use crate::watcher::WorkspaceWatcher;
use domovoi_model::typed::{
    VcsBranchStatus, VcsStatusLocalUpdated, VcsStatusRemoteUpdated, VcsStatusSnapshot,
    VcsStatusStreamEvent,
};
use domovoi_rpc::Router;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::sync::Arc;

#[derive(Deserialize)]
struct CwdInput {
    cwd: String,
}

#[derive(Deserialize)]
struct ListRefsInput {
    cwd: String,
    query: Option<String>,
    limit: Option<usize>,
}

/// `ReviewBranchCommitsInput`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchCommitsInput {
    #[serde(default, deserialize_with = "sent::text")]
    cwd: String,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    base_ref: Option<String>,
}

fn branch_stream(
    watcher: Arc<WorkspaceWatcher>,
    input: CwdInput,
) -> BoxStream<'static, Result<VcsBranchStatus, Never>> {
    async_stream::stream! {
        let guard = watcher.acquire(&input.cwd).await;
        let mut rx = guard.subscribe_branch();
        let initial = guard.get_or_refresh_branch(false).await;
        let mut last = initial.branch.clone();
        yield Ok(initial.branch);
        loop {
            if rx.changed().await.is_err() {
                return;
            }
            let next = rx.borrow_and_update().clone();
            if let Some(now) = next
                && now.branch != last
            {
                last = now.branch.clone();
                yield Ok(now.branch);
            }
        }
    }
    .boxed()
}

fn status_stream(
    watcher: Arc<WorkspaceWatcher>,
    input: CwdInput,
) -> BoxStream<'static, Result<VcsStatusStreamEvent, Never>> {
    async_stream::stream! {
        let guard = watcher.acquire(&input.cwd).await;
        let mut rx = guard.subscribe_vcs();
        let initial = guard.get_or_refresh_vcs(false).await;
        let mut local = initial.local.clone();
        let mut remote = initial.remote.clone();
        yield Ok(VcsStatusStreamEvent::Snapshot(VcsStatusSnapshot {
            local: initial.local,
            remote: initial.remote,
        }));
        loop {
            if rx.changed().await.is_err() {
                return;
            }
            let next = rx.borrow_and_update().clone();
            if let Some(snapshot) = next {
                if snapshot.local != local {
                    local = snapshot.local.clone();
                    yield Ok(VcsStatusStreamEvent::LocalUpdated(VcsStatusLocalUpdated {
                        local: snapshot.local,
                    }));
                }
                if snapshot.remote != remote {
                    remote = snapshot.remote.clone();
                    yield Ok(VcsStatusStreamEvent::RemoteUpdated(VcsStatusRemoteUpdated {
                        remote: snapshot.remote,
                    }));
                }
            }
        }
    }
    .boxed()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WorktreeListEntry {
    path: String,
    branch: Option<String>,
    head: Option<String>,
    main: bool,
    detached: bool,
    prunable: bool,
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.stream(
        "subscribeVcsBranch",
        |ctx: Arc<ConnCtx>, input: CwdInput| branch_stream(ctx.state.watcher.clone(), input),
    )
    .stream(
        "subscribeVcsStatus",
        |ctx: Arc<ConnCtx>, input: CwdInput| status_stream(ctx.state.watcher.clone(), input),
    )
    .unary(
        "vcs.listRefs",
        |_: Arc<ConnCtx>, input: ListRefsInput| async move {
            Ok::<_, Never>(
                vcs::list_refs(
                    &input.cwd,
                    input.query.as_deref(),
                    input.limit.unwrap_or(100),
                )
                .await,
            )
        },
    )
    .unary(
        "vcs.listWorktrees",
        |_: Arc<ConnCtx>, input: CwdInput| async move {
            let entries = vcs::list_worktrees(&input.cwd)
                .await
                .into_iter()
                .map(|wt| WorktreeListEntry {
                    path: wt.path,
                    branch: wt.branch,
                    head: wt.head,
                    main: wt.main,
                    detached: wt.detached,
                    prunable: wt.prunable,
                })
                .collect::<Vec<_>>();
            Ok::<_, Never>(entries)
        },
    )
    .unary("server.discoverSourceControl", |_, _: IgnoredAny| async {
        Ok::<_, Never>(vcs::discover_source_control().await)
    })
    .unary(
        "review.getBranchCommits",
        |_: Arc<ConnCtx>, input: BranchCommitsInput| async move {
            Ok::<_, Never>(vcs::branch_commits(&input.cwd, input.base_ref.as_deref()).await)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The two later items of `subscribeVcsStatus`, which arrive only when a
    /// checkout changes while it is watched.
    #[tokio::test]
    async fn status_updates_are_written_as_their_tagged_events() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-vcs-events-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_string_lossy().into_owned();
        let local = vcs::local_status(&cwd).await;
        let local_json = json!({ "isRepo": false, "hasPrimaryRemote": false, "isDefaultRef": false, "refName": null, "hasWorkingTreeChanges": false,
            "workingTree": { "files": [], "insertions": 0, "deletions": 0 } });
        assert_eq!(
            json!(VcsStatusStreamEvent::Snapshot(VcsStatusSnapshot {
                local: local.clone(),
                remote: vcs::remote_status(&cwd).await
            })),
            json!({ "_tag": "snapshot", "local": local_json, "remote": null })
        );
        assert_eq!(
            json!(VcsStatusStreamEvent::LocalUpdated(VcsStatusLocalUpdated {
                local
            })),
            json!({ "_tag": "localUpdated", "local": local_json })
        );
        assert_eq!(
            json!(VcsStatusStreamEvent::RemoteUpdated(
                VcsStatusRemoteUpdated { remote: None }
            )),
            json!({ "_tag": "remoteUpdated", "remote": null })
        );
        let remote = domovoi_model::typed::VcsStatusRemote {
            has_upstream: true,
            ahead_count: 2,
            behind_count: 1,
            ahead_of_default_count: Some(0),
            pr: None,
        };
        assert_eq!(
            json!(VcsStatusStreamEvent::RemoteUpdated(
                VcsStatusRemoteUpdated {
                    remote: Some(remote)
                }
            )),
            json!({ "_tag": "remoteUpdated", "remote": { "hasUpstream": true, "aheadCount": 2, "behindCount": 1, "aheadOfDefaultCount": 0, "pr": null } })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
