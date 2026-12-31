//! Live worktree identity: observe where an agent is working, follow strong
//! signals without restarting the conversation, offer Switch/Dismiss on weak
//! signals, keep thread branches synced, and restore missing Domovoi-owned
//! worktrees before a turn.

use crate::checkpoint;
use crate::orchestration::commands::{Orchestrator, scope_id};
use crate::orchestration::events::Origin;
use crate::store::Store;
use domovoi_model::typed::command::{ThreadDetectedWorkspaceSet, ThreadMetadataUpdate, ThreadWorkspaceAdopt};
use domovoi_model::typed::{
    Checkpoint, CheckpointScope, CheckpointScopeId, CheckpointScopeKind, CheckpointStatus,
    DetectedWorkspace, EventBody, ExecutionNode, Timestamp,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Where a workspace signal came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Claude `EnterWorktree` tool result.
    EnterWorktree,
    /// Claude `ExitWorktree` tool result.
    ExitWorktree,
    /// Claude transcript `worktree-state` / `relocated` record.
    TranscriptState,
    /// OpenCode native session directory.
    ProviderSessionDir,
    /// Shell/command `cwd` reported by an adapter.
    CommandCwd,
    /// Plain `cwd` on a transcript record.
    TranscriptCwd,
    /// Edited file paths from a turn's `FileChange` items.
    FileEdits,
}

impl Signal {
    pub fn is_strong(self) -> bool {
        matches!(
            self,
            Signal::EnterWorktree
                | Signal::ExitWorktree
                | Signal::TranscriptState
                | Signal::ProviderSessionDir
        )
    }
}

/// What `observe` decided to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ignored,
    Unchanged,
    Adopted {
        path: String,
        branch: Option<String>,
    },
    Suggested {
        path: String,
        branch: Option<String>,
    },
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn same_path(a: &Path, b: &Path) -> bool {
    canonical_or_self(a) == canonical_or_self(b)
}

fn plain_string(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.replace('\\', "/")
}

/// Synchronous classification and dispatch for a workspace signal.
/// Strong signals adopt the checkout via `ThreadWorkspaceAdopt` (without
/// restarting the provider conversation). Weak signals record
/// `detected_workspace` for Switch / Dismiss. Sidechain/subagent signals and
/// other repositories are always ignored.
pub async fn observe(
    orch: &Orchestrator,
    thread_id: &str,
    path: &Path,
    signal: Signal,
    is_sidechain: bool,
) -> Outcome {
    if is_sidechain {
        return Outcome::Ignored;
    }
    let store = orch.store();
    let Ok(Some(thread)) = store.app_thread(thread_id) else {
        return Outcome::Ignored;
    };
    if thread.deleted_at.is_some() {
        return Outcome::Ignored;
    }
    let Ok(Some(project)) = store.get_project(thread.project_id.as_str()) else {
        return Outcome::Ignored;
    };
    let root_path = Path::new(&project.workspace_root);
    let Some(root_checkout) = domovoi_vcs::checkout_of(root_path) else {
        return Outcome::Ignored;
    };
    let Some(target) = domovoi_vcs::checkout_of(path) else {
        return Outcome::Ignored;
    };
    // Never cross repositories.
    if target.common_dir != root_checkout.common_dir {
        return Outcome::Ignored;
    }
    let current_path = thread
        .worktree_path
        .as_deref()
        .unwrap_or(&project.workspace_root);
    let target_str = plain_string(&target.top);
    let returning_to_root = !target.linked || same_path(&target.top, &root_checkout.top);
    let already_here = same_path(&target.top, Path::new(current_path));

    if signal.is_strong() {
        if already_here {
            // If we already sit in this checkout, clear any stale suggestion
            // and keep branch fresh.
            let stale_suggestion = thread.detected_workspace.as_ref().is_some_and(Option::is_some);
            let branch_diff = thread.branch != target.branch;
            if stale_suggestion || branch_diff {
                let cmd = ThreadWorkspaceAdopt {
                    command_id: format!("workspace-adopt:{}", crate::util::new_uuid()).into(),
                    thread_id: thread_id.into(),
                    worktree_path: Some(if returning_to_root {
                        None
                    } else {
                        Some(target_str.clone())
                    }),
                    branch: Some(target.branch.clone()),
                    session_cwd: Some(if returning_to_root {
                        project.workspace_root.clone()
                    } else {
                        target_str.clone()
                    }),
                    adopted: Some(!returning_to_root && thread.worktree_adopted == Some(true)),
                };
                let _ = orch.dispatch(cmd.into()).await;
            }
            return Outcome::Unchanged;
        }
        let adopted_flag = !returning_to_root;
        let new_wt = (!returning_to_root).then(|| target_str.clone());
        let new_cwd = if returning_to_root {
            project.workspace_root.clone()
        } else {
            target_str.clone()
        };
        let cmd = ThreadWorkspaceAdopt {
            command_id: format!("workspace-adopt:{}", crate::util::new_uuid()).into(),
            thread_id: thread_id.into(),
            worktree_path: Some(new_wt),
            branch: Some(target.branch.clone()),
            session_cwd: Some(new_cwd.clone()),
            adopted: Some(adopted_flag),
        };
        if let Err(e) = orch.dispatch(cmd.into()).await {
            tracing::warn!(%thread_id, error = %e, "could not adopt detected workspace");
            return Outcome::Ignored;
        }
        // Let any live agent process take the new folder without restarting it.
        if let Some(host) = crate::adapters::HOST.get() {
            host.set_session_cwd(thread_id, &new_cwd).await;
        }
        // Take a baseline checkpoint for the new folder so subsequent edits diff cleanly.
        adopt_baseline(store, thread_id, &new_cwd).await;
        tracing::info!(
            %thread_id,
            path = %new_cwd,
            branch = ?target.branch,
            signal = ?signal,
            "adopted workspace checkout"
        );
        return Outcome::Adopted {
            path: new_cwd,
            branch: target.branch,
        };
    }

    // Weak signal: ignore if already in this checkout.
    if already_here {
        return Outcome::Unchanged;
    }
    let suggestion = DetectedWorkspace {
        path: if returning_to_root {
            project.workspace_root.clone()
        } else {
            target_str.clone()
        },
        branch: target.branch.clone(),
    };
    if thread.detected_workspace.as_ref().and_then(Option::as_ref) == Some(&suggestion) {
        return Outcome::Unchanged;
    }
    let cmd = ThreadDetectedWorkspaceSet {
        command_id: format!("workspace-detected:{}", crate::util::new_uuid()).into(),
        thread_id: thread_id.into(),
        detected_workspace: Some(Some(suggestion.clone())),
    };
    if let Err(e) = orch.dispatch(cmd.into()).await {
        tracing::warn!(%thread_id, error = %e, "could not record detected workspace");
        return Outcome::Ignored;
    }
    Outcome::Suggested {
        path: suggestion.path,
        branch: suggestion.branch,
    }
}

/// Evaluates edited file paths for a turn: suggests another worktree only when
/// at least one edited file sits in another checkout of the same repository and
/// NONE sit in the thread's current checkout.
pub async fn observe_file_edits(
    orch: &Orchestrator,
    thread_id: &str,
    edited_paths: &[PathBuf],
) -> Outcome {
    if edited_paths.is_empty() {
        return Outcome::Ignored;
    }
    let store = orch.store();
    let Ok(Some(thread)) = store.app_thread(thread_id) else {
        return Outcome::Ignored;
    };
    let Ok(Some(project)) = store.get_project(thread.project_id.as_str()) else {
        return Outcome::Ignored;
    };
    let Some(root_checkout) = domovoi_vcs::checkout_of(Path::new(&project.workspace_root)) else {
        return Outcome::Ignored;
    };
    let current_path = thread
        .worktree_path
        .as_deref()
        .unwrap_or(&project.workspace_root);
    let mut others = BTreeSet::new();
    for raw in edited_paths {
        let candidate = if raw.is_absolute() {
            raw.clone()
        } else {
            Path::new(current_path).join(raw)
        };
        let Some(c) = domovoi_vcs::checkout_of(&candidate) else {
            continue;
        };
        if c.common_dir != root_checkout.common_dir {
            continue;
        }
        if same_path(&c.top, Path::new(current_path)) {
            return Outcome::Ignored;
        }
        others.insert(c.top);
    }
    let Some(first_other) = others.into_iter().next() else {
        return Outcome::Ignored;
    };
    observe(orch, thread_id, &first_other, Signal::FileEdits, false).await
}

/// Convenience helper for adapters that do not carry an `Arc<Orchestrator>` directly.
pub fn observe_in_background(thread_id: &str, path: &str, signal: Signal, is_sidechain: bool) {
    if is_sidechain || path.trim().is_empty() {
        return;
    }
    let Some(host) = crate::adapters::HOST.get().cloned() else {
        return;
    };
    let tid = thread_id.to_owned();
    let p = PathBuf::from(path);
    tokio::spawn(async move {
        let _ = observe(host.orch(), &tid, &p, signal, false).await;
    });
}

/// Creates a checkpoint scope for `new_cwd` and captures a baseline checkpoint
/// right at the moment a checkout is adopted mid-session.
pub async fn adopt_baseline(store: &Store, thread_id: &str, new_cwd: &str) {
    let Ok(Some(thread)) = store.app_thread(thread_id) else {
        return;
    };
    if thread.lineage.side_chat == Some(true) {
        return;
    }
    if !checkpoint::is_git_repository(new_cwd).await {
        return;
    }
    let Ok(outline) = store.thread_outline(thread_id) else {
        return;
    };
    // Avoid duplicating a baseline if the newest scope already covers `new_cwd`.
    if let Some(newest) = outline
        .checkpoint_scopes
        .iter()
        .filter(|s| s.kind == CheckpointScopeKind::RootRun)
        .max_by_key(|s| s.ordinal_within_parent)
        && same_path(Path::new(&newest.cwd), Path::new(new_cwd))
    {
        return;
    }
    let latest_run = outline.runs.iter().max_by_key(|r| r.ordinal);
    let node_id = latest_run
        .and_then(|r| r.root_node_id.clone())
        .or_else(|| {
            store
                .records::<ExecutionNode>(thread_id)
                .ok()?
                .into_iter()
                .last()
                .map(|n| n.id.clone())
        });
    let Some(node_id) = node_id else {
        return;
    };
    let ordinal = outline
        .checkpoint_scopes
        .iter()
        .filter(|s| s.kind == CheckpointScopeKind::RootRun)
        .map(|s| s.ordinal_within_parent)
        .max()
        .map_or(0, |n| n + 1);
    let first = scope_id(thread_id);
    let id: CheckpointScopeId = match ordinal {
        0 => first.as_str().into(),
        n => format!("{first}:folder:{n}").as_str().into(),
    };
    let ts = Timestamp::from(crate::time_fmt::iso_now());
    let scope = CheckpointScope {
        id: id.clone(),
        thread_id: thread_id.into(),
        run_id: latest_run.map(|r| r.id.clone()),
        node_id: node_id.clone(),
        parent_scope_id: None,
        provider_thread_id: thread.active_provider_thread_id.clone(),
        kind: CheckpointScopeKind::RootRun,
        ordinal_within_parent: ordinal,
        advances_app_run_count: true,
        cwd: new_cwd.to_owned(),
        created_at: ts.clone(),
    };
    let n = store
        .records::<Checkpoint>(thread_id)
        .ok()
        .into_iter()
        .flatten()
        .filter(|c| c.status != CheckpointStatus::Stale)
        .map(|c| c.ordinal_within_scope)
        .max()
        .unwrap_or(0);
    let git_ref = checkpoint::checkpoint_ref(id.as_str(), n);
    let status = if checkpoint::capture(new_cwd, &git_ref).await.is_ok() {
        CheckpointStatus::Ready
    } else {
        CheckpointStatus::Error
    };
    let baseline = Checkpoint {
        id: crate::orchestration::checkpoints::checkpoint_id(id.as_str(), n).into(),
        thread_id: thread_id.into(),
        scope_id: id,
        run_id: None,
        node_id,
        parent_checkpoint_id: None,
        ordinal_within_scope: n,
        app_run_ordinal: latest_run.map(|r| r.ordinal),
        git_ref: git_ref.into(),
        status,
        files: Vec::new(),
        files_total: None,
        captured_at: ts,
    };
    let origin = Origin::default();
    let _ = store.append_event(
        thread_id,
        EventBody::CheckpointScopeCreated(Box::new(scope)),
        &origin,
    );
    let _ = store.append_event(
        thread_id,
        EventBody::CheckpointCaptured(Box::new(baseline)),
        &origin,
    );
}

/// Syncs `thread.branch` for a single thread from its checkout's HEAD branch.
pub async fn sync_thread_branch(orch: &Orchestrator, thread_id: &str) {
    let store = orch.store();
    let Ok(Some(thread)) = store.app_thread(thread_id) else {
        return;
    };
    let Some(wt) = thread.worktree_path.as_deref() else {
        return;
    };
    let Some(checkout) = domovoi_vcs::checkout_of(Path::new(wt)) else {
        return;
    };
    if thread.branch == checkout.branch {
        return;
    }
    let cmd = ThreadMetadataUpdate {
        command_id: format!("branch-sync:{}", crate::util::new_uuid()).into(),
        thread_id: thread_id.into(),
        title: None,
        regenerate_title: None,
        branch: Some(checkout.branch),
        worktree_path: None,
        expected_worktree_path: Some(Some(wt.to_owned())),
        expected_branch: None,
        expected_empty: None,
        limit_recovery: None,
        linked_pull_request: None,
    };
    let _ = orch.dispatch(cmd.into()).await;
}

/// Syncs `branch` for every non-deleted thread whose `worktree_path` resolves
/// to `checkout_path` (called when the watcher sees a VCS refresh).
pub async fn sync_branches_for_checkout(orch: &Orchestrator, checkout_path: &Path) {
    let Some(checkout) = domovoi_vcs::checkout_of(checkout_path) else {
        return;
    };
    let threads = orch.store().app_threads().unwrap_or_default();
    for t in threads {
        if t.deleted_at.is_some() {
            continue;
        }
        let Some(wt) = t.worktree_path.as_deref() else {
            continue;
        };
        if !same_path(Path::new(wt), &checkout.top) || t.branch == checkout.branch {
            continue;
        }
        let cmd = ThreadMetadataUpdate {
            command_id: format!("branch-sync:{}", crate::util::new_uuid()).into(),
            thread_id: t.id.clone(),
            title: None,
            regenerate_title: None,
            branch: Some(checkout.branch.clone()),
            worktree_path: None,
            expected_worktree_path: Some(Some(wt.to_owned())),
            expected_branch: None,
            expected_empty: None,
            limit_recovery: None,
            linked_pull_request: None,
        };
        let _ = orch.dispatch(cmd.into()).await;
    }
}

/// Checks a thread's `worktree_path` before starting a turn.
/// - If missing and NOT adopted and its branch still exists locally: prunes stale
///   admin metadata, recreates the worktree at the exact same path, and runs the
///   project's setup script.
/// - If missing and adopted, OR its branch is gone: refuses with a clear message
///   offering "Move to project folder".
pub async fn ensure_worktree_before_turn(
    orch: &Orchestrator,
    thread_id: &str,
) -> Result<(), String> {
    let store = orch.store();
    let Some(thread) = store.app_thread(thread_id).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let Some(wt) = thread.worktree_path.as_deref() else {
        return Ok(());
    };
    if Path::new(wt).is_dir() {
        return Ok(());
    }
    if thread.worktree_adopted == Some(true) {
        return Err(format!(
            "The adopted worktree \"{wt}\" is missing. Use \"Move to project folder\" to continue."
        ));
    }
    let Some(project) = store
        .get_project(thread.project_id.as_str())
        .map_err(|e| e.to_string())?
    else {
        return Err(format!(
            "The worktree \"{wt}\" is missing and its project is no longer available. Use \"Move to project folder\" to continue."
        ));
    };
    let Some(branch) = thread.branch.as_deref().filter(|b| !b.trim().is_empty()) else {
        return Err(format!(
            "The worktree \"{wt}\" is missing and has no branch to recreate it from. Use \"Move to project folder\" to continue."
        ));
    };
    let full_ref = format!("refs/heads/{branch}");
    if !domovoi_vcs::vcs::ref_exists(&project.workspace_root, &full_ref).await {
        return Err(format!(
            "The worktree \"{wt}\" is missing and branch \"{branch}\" no longer exists. Use \"Move to project folder\" to continue."
        ));
    }
    let _ = domovoi_vcs::vcs::git(&project.workspace_root, &["worktree", "prune"]).await;
    domovoi_vcs::vcs_ops::create_worktree(&project.workspace_root, branch, None, Some(wt))
        .await
        .map_err(|e| {
            format!(
                "Could not recreate missing worktree \"{wt}\" for branch \"{branch}\": {}. Use \"Move to project folder\" to continue.",
                e.detail
            )
        })?;
    let scripts: Vec<crate::project_scripts::Script> = project
        .scripts
        .iter()
        .map(crate::project_scripts::Script::from)
        .collect();
    if let Some(script) = crate::project_scripts::setup_script(&scripts) {
        let terminal = format!("setup-{}", script.id());
        if let Err(e) = crate::project_scripts::run(
            thread_id,
            &terminal,
            script,
            &project.workspace_root,
            Some(wt),
            wt,
        ) {
            tracing::warn!(%thread_id, %wt, "setup script did not start after recreating worktree: {e}");
        }
    }
    tracing::info!(%thread_id, %wt, %branch, "recreated missing worktree before turn");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::orchestration::commands::Orchestrator;
    use domovoi_model::typed::{
        Actor, AppThread, CreationSource, InteractionMode, ModelSelection, ProviderDriverKind,
        ProviderInstanceId, ProviderRef, ProviderThread, ProviderThreadStatus, RuntimeMode,
        ThreadChange, ThreadLineage, NativeRefStrength,
    };

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn setup_repo() -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("domovoi-wi-{}", crate::util::new_uuid()));
        let main = base.join("repo");
        let wt = base.join("wt-a");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("f.txt"), "hello\n").unwrap();
        git(&main, &["add", "f.txt"]);
        git(&main, &["commit", "-q", "-m", "init"]);
        git(
            &main,
            &["worktree", "add", "-q", "-b", "feat/a", wt.to_str().unwrap()],
        );
        (
            base,
            std::fs::canonicalize(&main).unwrap(),
            std::fs::canonicalize(&wt).unwrap(),
        )
    }

    fn make_orch(root: &Path, wt: Option<&Path>) -> (Orchestrator, String) {
        let store = Store::new(Db::open_in_memory().unwrap());
        let proj = crate::wire::shell::ProjectShell {
            tag_ids: None,
            id: "p1".into(),
            title: "repo".into(),
            has_custom_title: false,
            workspace_root: root.to_string_lossy().into_owned(),
            repository_identity: None,
            default_model_selection: None,
            default_thread_env_mode: None,
            auto_pull: false,
            favicon_path: None,
            project_icon: None,
            scripts: vec![],
            pinned_at: None,
            archived_at: None,
            bot_id: None,
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        };
        store.create_project(proj, None).unwrap();
        let tid = "t1".to_owned();
        let pt_id = "pt1";
        let thread = AppThread {
            created_by: Actor::User,
            creation_source: CreationSource::Web,
            id: tid.as_str().into(),
            project_id: "p1".into(),
            title: "Test".into(),
            provider_instance_id: ProviderInstanceId::from("claudeAgent"),
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::from("claudeAgent"),
                model: "haiku".into(),
                options: None,
                model_service: None,
            },
            model_backend: None,
            runtime_mode: RuntimeMode::FullAccess,
            interaction_mode: InteractionMode::Default,
            branch: Some(if wt.is_some() { "feat/a" } else { "main" }.into()),
            worktree_path: wt.map(|p| p.to_string_lossy().into_owned()),
            worktree_adopted: None,
            detected_workspace: None,
            base_branch: None,
            linked_pull_request: None,
            pull_requests: Some(vec![]),
            issues: None,
            branch_pull_request: None,
            active_provider_thread_id: Some(pt_id.into()),
            history_origin: None,
            machine_handoff: None,
            tool_overrides: None,
            link_origin: None,
            delegated_from: None,
            lineage: ThreadLineage {
                parent_thread_id: None,
                relationship_to_parent: None,
                root_thread_id: tid.as_str().into(),
                side_chat: None,
            },
            forked_from: None,
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
            archived_at: None,
            settled_override: None,
            settled_at: None,
            unsettled_at: None,
            snoozed_until: None,
            snoozed_at: None,
            last_snooze_wake_at: None,
            limit_recovery: None,
            guest_share: None,
            pinned_at: None,
            auto_settle_disabled_at: None,
            pin_order_key: None,
            active_order_key: None,
            tags: None,
            tag_ids: None,
            last_visited_at: None,
            opens: None,
            title_regeneration: None,
            last_title_regeneration: None,
            rollback_request_id: None,
            rollback_failure: None,
            deleted_at: None,
        };
        let pt = ProviderThread {
            id: pt_id.into(),
            driver: ProviderDriverKind::from("claudeAgent"),
            provider_instance_id: ProviderInstanceId::from("claudeAgent"),
            model_service: domovoi_model::typed::ModelServiceRef::native(),
            provider_session_id: None,
            app_thread_id: Some(tid.as_str().into()),
            owner_node_id: None,
            native_thread_ref: Some(ProviderRef {
                driver: ProviderDriverKind::from("claudeAgent"),
                native_id: Some("sess-1".into()),
                strength: NativeRefStrength::Strong,
                fingerprint: None,
                ordinal: None,
            }),
            native_conversation_head_ref: None,
            status: ProviderThreadStatus::Idle,
            first_run_ordinal: Some(1),
            last_run_ordinal: Some(1),
            handoff_ids: vec![],
            forked_from: None,
            pending_background_tasks: Some(vec![]),
            context_usage: None,
            native_metadata: None,
            goal: None,
            session_cwd: None,
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        };
        let origin = Origin::default();
        store
            .append_event(
                &tid,
                EventBody::Thread {
                    change: ThreadChange::Created,
                    thread: Box::new(thread),
                },
                &origin,
            )
            .unwrap();
        store
            .append_event(&tid, EventBody::ProviderThreadUpdated(Box::new(pt)), &origin)
            .unwrap();
        let (orch, _rx) = Orchestrator::new(store);
        (orch, tid)
    }

    #[tokio::test]
    async fn adopt_keeps_provider_thread_and_exit_clears_it() {
        let (base, main, wt) = setup_repo();
        let (orch, tid) = make_orch(&main, None);

        // Sidechain signal is ignored.
        assert_eq!(
            observe(&orch, &tid, &wt, Signal::EnterWorktree, true).await,
            Outcome::Ignored
        );
        assert_eq!(orch.store().app_thread(&tid).unwrap().unwrap().worktree_path, None);

        // Strong EnterWorktree adopts the worktree and keeps active_provider_thread_id.
        let out = observe(&orch, &tid, &wt, Signal::EnterWorktree, false).await;
        assert_eq!(
            out,
            Outcome::Adopted {
                path: plain_string(&wt),
                branch: Some("feat/a".into())
            }
        );
        let thread = orch.store().app_thread(&tid).unwrap().unwrap();
        assert_eq!(thread.worktree_path.as_deref(), Some(plain_string(&wt).as_str()));
        assert_eq!(thread.branch.as_deref(), Some("feat/a"));
        assert_eq!(thread.worktree_adopted, Some(true));
        assert_eq!(thread.active_provider_thread_id.as_ref().map(|i| i.as_str()), Some("pt1"));

        let pt = orch.store().record::<ProviderThread>(&tid, "pt1").unwrap().unwrap();
        assert_eq!(pt.session_cwd.as_deref(), Some(plain_string(&wt).as_str()));

        // conversation_provider_thread keeps pt1 using session_cwd.
        let outline = orch.store().thread_outline(&tid).unwrap();
        let kept = crate::orchestration::commands::conversation_provider_thread(
            orch.store(),
            &tid,
            &outline,
            &thread,
            &ProviderInstanceId::from("claudeAgent"),
            &domovoi_model::typed::ModelServiceRef::native(),
        );
        assert_eq!(kept.map(|p| p.id.as_str().to_owned()), Some("pt1".into()));

        // ExitWorktree clears worktree_path, branch resets to main, worktree_adopted cleared.
        let out = observe(&orch, &tid, &main, Signal::ExitWorktree, false).await;
        assert_eq!(
            out,
            Outcome::Adopted {
                path: main.to_string_lossy().into_owned(),
                branch: Some("main".into()),
            }
        );
        let exited = orch.store().app_thread(&tid).unwrap().unwrap();
        assert_eq!(exited.worktree_path, None);
        assert_eq!(exited.worktree_adopted, None);
        assert_eq!(exited.branch.as_deref(), Some("main"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn weak_signals_suggest_without_adopting_and_ignore_other_repos() {
        let (base, main, wt) = setup_repo();
        let other = base.join("other-repo");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["init", "-q", "-b", "main"]);
        std::fs::write(other.join("x.txt"), "x").unwrap();
        git(&other, &["add", "x.txt"]);
        git(&other, &["commit", "-q", "-m", "init"]);

        let (orch, tid) = make_orch(&main, None);

        // Other repo ignored even for strong signal.
        assert_eq!(
            observe(&orch, &tid, &other, Signal::EnterWorktree, false).await,
            Outcome::Ignored
        );

        // Mixed edits (one in current, one in wt) ignored.
        assert_eq!(
            observe_file_edits(&orch, &tid, &[main.join("f.txt"), wt.join("f.txt")]).await,
            Outcome::Ignored
        );

        // Edits solely in wt produce a suggestion without changing worktree_path.
        assert_eq!(
            observe_file_edits(&orch, &tid, &[wt.join("f.txt")]).await,
            Outcome::Suggested {
                path: plain_string(&wt),
                branch: Some("feat/a".into())
            }
        );
        let thread = orch.store().app_thread(&tid).unwrap().unwrap();
        assert_eq!(thread.worktree_path, None);
        assert_eq!(
            thread.detected_workspace,
            Some(Some(DetectedWorkspace {
                path: plain_string(&wt),
                branch: Some("feat/a".into()),
            }))
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn missing_worktree_recreates_owned_and_refuses_adopted() {
        let (base, main, wt) = setup_repo();
        std::fs::remove_dir_all(&wt).unwrap();
        assert!(!wt.exists());

        // Owned missing worktree with existing branch is recreated at the same path.
        let (orch, tid) = make_orch(&main, Some(&wt));
        ensure_worktree_before_turn(&orch, &tid).await.unwrap();
        assert!(wt.is_dir());

        // Adopted missing worktree is never recreated silently.
        std::fs::remove_dir_all(&wt).unwrap();
        let adopt_cmd = ThreadWorkspaceAdopt {
            command_id: "c1".into(),
            thread_id: tid.as_str().into(),
            worktree_path: Some(Some(plain_string(&wt))),
            branch: Some(Some("feat/a".into())),
            session_cwd: None,
            adopted: Some(true),
        };
        orch.dispatch(adopt_cmd.into()).await.unwrap();
        let err = ensure_worktree_before_turn(&orch, &tid).await.unwrap_err();
        assert!(err.contains("Move to project folder"), "{err}");
        assert!(!wt.exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
