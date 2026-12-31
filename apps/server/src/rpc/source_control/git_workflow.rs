//! `git.resolvePullRequest`, `git.preparePullRequestThread` and
//! `git.runStackedAction`, after t3code's `GitManager`.
//!
//! The source control provider of a checkout comes from its primary remote
//! (`origin`, else the first). GitHub is served through `gh`; a pull request
//! is also made on GitLab (gitlab.com, or a host whose name says it is one)
//! through `glab`; other hosts fail as t3code's unregistered providers do.
//!
//! `git.preparePullRequest` answers what a pull request from a checkout
//! would be, for a sheet a person reads before `git.runStackedAction` makes
//! it with the title, body, base and draft state they left (`pullRequest`).
//! With a `threadId` the pull request is linked to the thread (`created`),
//! and the issue the thread was started on is closed by a line in the body.
//!
//! Differences from t3code:
//! - a commit takes its message from the caller and never runs a model:
//!   `git.generateCommitMessage` drafts one when asked (`commit_draft`);
//! - pull request text comes from the local text generation CLI
//!   (`crate::text_gen`); one that can't be written is taken from the commits
//!   (`gh pr create --fill`);
//! - commit hooks run, but their output is not streamed as `hook_*` events;
//! - the project's worktree setup script is not run for a new pull request
//!   worktree;
//! - checking out a pull request in a worktree fetches GitHub's
//!   `refs/pull/<n>/head` into the local branch and adds a worktree; t3code's
//!   handling of reused worktrees and rewritten heads is not reproduced.

#![expect(
    clippy::disallowed_types,
    reason = "what `gh pr view` and `gh pr list` printed, read into private records"
)]

mod commit_draft;
mod templates;

use crate::gh;
use crate::orchestration::commands::Orchestrator;
use crate::orchestration::commands::pull_requests::{PullRequestKey, is_dismissed};
use crate::state::{AppState, ConnCtx};
use crate::text_gen::TextGenerationError;
use crate::vcs_ops::GitCommandError;
use domovoi_model::typed::command::{
    PullRequestToLink, ThreadPullRequestLink, ThreadPullRequestWatch,
};
use domovoi_model::typed::{
    GitActionFailed, GitActionFinished, GitActionPhaseStarted, GitActionProgressEvent,
    GitActionProgressPhase, GitActionStarted, GitActionToast, GitActionToastCta,
    GitActionToastNoCta, GitActionToastOpenPr, GitActionToastRun, GitActionToastRunAction,
    GitBranchStep, GitBranchStepStatus, GitCommitStep, GitCommitStepStatus,
    GitGenerateCommitMessageInput, GitPrStep, GitPrStepStatus, GitPreparePullRequestThreadResult,
    GitPullRequestState, GitPushStep, GitPushStepStatus, GitResolvePullRequestResult,
    GitResolvedPullRequest, GitRunStackedActionResult, GitStackedAction, PullRequestClosingRef,
    PullRequestDirtyFile, PullRequestExisting, PullRequestLinkSource, PullRequestPrepareInput,
    PullRequestPrepareResult, PullRequestUnavailable, PullRequestWatchPolicy,
    PullRequestWatchUntil, ServerSettings, SourceControlWritingStyle,
    SourceControlWritingStyleMode, SourceControlWritingStyleSettings, StackedPullRequest,
    ThreadIssueLink,
};
use domovoi_rpc::Router;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// failures
// ---------------------------------------------------------------------------

/// Why a `git.*` call failed, as the client is told: t3code's
/// `GitManagerServiceError`, each with the fields this server gives it.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "_tag")]
pub enum Failure {
    /// The git workflow refused, or could not go on.
    #[error("{detail}")]
    #[serde(rename = "GitManagerError")]
    Manager {
        operation: &'static str,
        cwd: String,
        detail: String,
    },

    /// The checkout's source control provider is not served, or its CLI failed.
    #[error("{detail}")]
    #[serde(rename = "SourceControlProviderError")]
    Provider {
        /// The provider kind (`github`, `gitlab`, `bitbucket`), or `unknown`.
        provider: &'static str,
        operation: &'static str,
        cwd: String,
        detail: String,
        /// The pull request or branch asked about, once one is.
        #[serde(skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },

    /// A pull request's head could not be fetched into a local branch.
    #[error(
        "Failed to materialize pull request #{pull_request_number} branch {head_branch} as {local_branch}."
    )]
    #[serde(
        rename = "GitPullRequestMaterializationError",
        rename_all = "camelCase"
    )]
    Materialization {
        cwd: String,
        pull_request_number: u64,
        /// `owner/name` of the repository the head is in, when `gh` named it.
        head_repository: Option<String>,
        head_branch: String,
        local_branch: String,
        cause: Box<GitCommandError>,
    },

    #[error(transparent)]
    #[serde(untagged)]
    Git(#[from] GitCommandError),

    #[error(transparent)]
    #[serde(untagged)]
    TextGeneration(#[from] TextGenerationError),
}

impl Failure {
    /// What a failed git action says went wrong: the failure's `detail`.
    fn detail(&self) -> Option<&str> {
        match self {
            Failure::Manager { detail, .. } | Failure::Provider { detail, .. } => Some(detail),
            Failure::Git(e) => Some(&e.detail),
            Failure::TextGeneration(e) => Some(&e.detail),
            Failure::Materialization { .. } => None,
        }
    }
}

// ---------------------------------------------------------------------------
// git helpers
// ---------------------------------------------------------------------------

struct GitOut {
    ok: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

async fn git(cwd: &str, args: &[&str]) -> GitOut {
    git_on(None, cwd, args).await
}

/// [`git`] on the index file `index` in place of the checkout's own.
async fn git_on(index: Option<&Path>, cwd: &str, args: &[&str]) -> GitOut {
    let mut cmd = crate::process::git(cwd);
    cmd.args(args);
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index);
    }
    match crate::process::output(cmd, crate::process::SLOW).await {
        Ok(o) => GitOut {
            ok: o.status.success(),
            code: o.status.code(),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => GitOut {
            ok: false,
            code: None,
            stdout: String::new(),
            stderr: e.to_string(),
        },
    }
}

fn command_error(
    operation: &str,
    cwd: &str,
    args: &[&str],
    detail: impl Into<String>,
    code: Option<i32>,
) -> GitCommandError {
    GitCommandError {
        operation: operation.to_owned(),
        command: format!(
            "git {}",
            args.iter()
                .copied()
                .find(|arg| *arg != "--literal-pathspecs")
                .unwrap_or("")
        ),
        cwd: cwd.to_owned(),
        detail: detail.into(),
        argument_count: Some(args.len()),
        exit_code: code,
    }
}

/// Runs git, mapping failure to `GitCommandError`.
async fn git_ok(operation: &str, cwd: &str, args: &[&str]) -> Result<String, GitCommandError> {
    git_ok_on(None, operation, cwd, args).await
}

async fn git_ok_on(
    index: Option<&Path>,
    operation: &str,
    cwd: &str,
    args: &[&str],
) -> Result<String, GitCommandError> {
    let out = git_on(index, cwd, args).await;
    if out.ok {
        Ok(out.stdout)
    } else {
        let detail = out
            .stderr
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("git failed")
            .to_owned();
        Err(command_error(operation, cwd, args, detail, out.code))
    }
}

fn manager_error(operation: &'static str, cwd: &str, detail: impl Into<String>) -> Failure {
    Failure::Manager {
        operation,
        cwd: cwd.to_owned(),
        detail: detail.into(),
    }
}

fn provider_error(
    provider: &'static str,
    operation: &'static str,
    cwd: &str,
    reference: Option<&str>,
    detail: impl Into<String>,
) -> Failure {
    Failure::Provider {
        provider,
        operation,
        cwd: cwd.to_owned(),
        detail: detail.into(),
        reference: reference.map(str::to_owned),
    }
}

/// `statusDetails`: branch, upstream, and the commits that has not got.
struct Status {
    branch: Option<String>,
    upstream_ref: Option<String>,
    ahead: u64,
}

async fn status_details(cwd: &str) -> Result<Status, GitCommandError> {
    let args = ["rev-parse", "--is-inside-work-tree"];
    if !Path::new(cwd).is_dir() || git(cwd, &args).await.stdout.trim() != "true" {
        return Err(command_error(
            "GitVcsDriver.statusDetails",
            cwd,
            &args,
            format!("{cwd} is not a git repository."),
            None,
        ));
    }
    let branch = git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
    let branch = branch
        .ok
        .then(|| branch.stdout.trim().to_owned())
        .filter(|b| !b.is_empty());
    let upstream_ref = match &branch {
        Some(branch) => upstream_of(cwd, branch).await,
        None => None,
    };
    let ahead = match (&branch, &upstream_ref) {
        (Some(branch), Some(_)) => divergence(cwd, branch).await.map_or(0, |(ahead, _)| ahead),
        _ => 0,
    };
    Ok(Status {
        branch,
        upstream_ref,
        ahead,
    })
}

/// The upstream of `branch` as this checkout names it (`origin/main`).
async fn upstream_of(cwd: &str, branch: &str) -> Option<String> {
    let upstream = format!("{branch}@{{upstream}}");
    let args = [
        "rev-parse",
        "--abbrev-ref",
        "--symbolic-full-name",
        &upstream,
    ];
    let out = git(cwd, &args).await;
    out.ok
        .then(|| out.stdout.trim().to_owned())
        .filter(|u| !u.is_empty())
}

/// How many commits `branch` is ahead of its upstream, and behind it.
async fn divergence(cwd: &str, branch: &str) -> Option<(u64, u64)> {
    let range = format!("refs/heads/{branch}...{branch}@{{upstream}}");
    let out = git(cwd, &["rev-list", "--left-right", "--count", &range]).await;
    let mut counts = out.stdout.split_whitespace().map(str::parse);
    match (counts.next(), counts.next()) {
        (Some(Ok(ahead)), Some(Ok(behind))) if out.ok => Some((ahead, behind)),
        _ => None,
    }
}

async fn primary_remote(cwd: &str) -> Option<(String, String)> {
    let remotes = git(cwd, &["remote"]).await.stdout;
    let name = remotes
        .lines()
        .find(|r| *r == "origin")
        .or_else(|| remotes.lines().next())?
        .to_owned();
    let url = git(cwd, &["remote", "get-url", &name]).await;
    url.ok.then(|| (name, url.stdout.trim().to_owned()))
}

/// The checkout's source control provider (`kind`, host, `owner/name`).
struct ProviderContext {
    kind: &'static str,
    host: String,
    repository: String,
}

fn provider_kind(host: &str) -> &'static str {
    match host {
        "github.com" => "github",
        "gitlab.com" => "gitlab",
        "bitbucket.org" => "bitbucket",
        // A self-managed GitLab, by its name.
        host if crate::glab::recognizes_host(host) => "gitlab",
        _ => "unknown",
    }
}

async fn detect_provider(cwd: &str) -> Result<Option<ProviderContext>, Failure> {
    let inside = git(cwd, &["rev-parse", "--is-inside-work-tree"]).await;
    if !Path::new(cwd).is_dir() || inside.stdout.trim() != "true" {
        return Err(provider_error(
            "unknown",
            "detectProvider",
            cwd,
            None,
            "Failed to detect source control provider.",
        ));
    }
    let Some((_, url)) = primary_remote(cwd).await else {
        return Ok(None);
    };
    Ok(
        crate::vcs::parse_remote(&url).map(|(host, owner, name)| ProviderContext {
            kind: provider_kind(&host),
            host,
            repository: format!("{owner}/{name}"),
        }),
    )
}

fn terms(kind: Option<&str>) -> (&'static str, &'static str, &'static str) {
    // (shortLabel, shortLabelWithArticle, singular)
    match kind {
        Some("github") => ("PR", "a PR", "pull request"),
        _ => ("change request", "a change request", "change request"),
    }
}

fn normalize_reference(reference: &str) -> String {
    let t = reference.trim();
    match t.strip_prefix('#') {
        Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => n.to_owned(),
        _ => t.to_owned(),
    }
}

const PR_FIELDS: &str = "number,title,url,baseRefName,headRefName,state,mergedAt,headRefOid,isCrossRepository,headRepository,headRepositoryOwner";

/// What `gh pr view` says of a pull request, as far as it is used here.
struct ViewedPullRequest {
    number: u64,
    head_branch: String,
    /// The commit its head is at.
    head_sha: Option<String>,
    cross_repository: bool,
    /// `owner/name` of the repository the head is in.
    head_repository: Option<String>,
    resolved: GitResolvedPullRequest,
}

impl ViewedPullRequest {
    /// Reads `gh`'s JSON; a key it left out reads as empty.
    fn of(raw: &Value) -> Self {
        let text = |key: &str| raw[key].as_str().unwrap_or("").to_owned();
        let number = raw["number"].as_u64().unwrap_or(0);
        ViewedPullRequest {
            number,
            head_branch: text("headRefName"),
            head_sha: raw["headRefOid"].as_str().map(str::to_owned),
            cross_repository: raw["isCrossRepository"].as_bool().unwrap_or(false),
            head_repository: match (
                raw["headRepositoryOwner"]["login"].as_str(),
                raw["headRepository"]["name"].as_str(),
            ) {
                (Some(owner), Some(name)) => Some(format!("{owner}/{name}")),
                _ => None,
            },
            resolved: GitResolvedPullRequest {
                number,
                title: text("title"),
                url: text("url"),
                base_branch: text("baseRefName"),
                head_branch: text("headRefName"),
                state: GitPullRequestState::from(
                    gh::state(raw["state"].as_str(), raw["mergedAt"].as_str()).as_str(),
                ),
            },
        }
    }
}

/// The GitHub pull request `reference` names in the checkout at `cwd`.
async fn resolve_change_request(
    cwd: &str,
    reference: &str,
) -> Result<(ProviderContext, ViewedPullRequest), Failure> {
    let ctx = match detect_provider(cwd).await? {
        Some(ctx) if ctx.kind == "github" => ctx,
        other => {
            let kind = other.map(|c| c.kind).unwrap_or("unknown");
            let detail = format!("No {kind} source control provider is registered.");
            return Err(provider_error(
                kind,
                "getChangeRequest",
                cwd,
                Some(reference),
                detail,
            ));
        }
    };
    // What `gh pr view` printed, read into a record by `ViewedPullRequest::of`.
    let raw = gh::run_json::<Value>(
        Some(cwd),
        &ctx.host,
        &[
            "pr",
            "view",
            reference,
            "--repo",
            &ctx.repository,
            "--json",
            PR_FIELDS,
        ],
    )
    .await
    .map_err(|e| provider_error("github", "getChangeRequest", cwd, Some(reference), e.detail))?;
    Ok((ctx, ViewedPullRequest::of(&raw)))
}

// ---------------------------------------------------------------------------
// resolvePullRequest / preparePullRequestThread
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ResolveInput {
    cwd: String,
    reference: String,
}

async fn resolve_pull_request(input: ResolveInput) -> Result<GitResolvePullRequestResult, Failure> {
    let (_, pr) =
        resolve_change_request(&input.cwd, &normalize_reference(&input.reference)).await?;
    Ok(GitResolvePullRequestResult {
        pull_request: pr.resolved,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrepareInput {
    cwd: String,
    reference: String,
    mode: String,
}

/// What `git.trustFolder` is asked with: a checkout that holds a fork's code.
#[derive(Deserialize)]
struct TrustInput {
    cwd: String,
}

/// Why the folder is still held back, after `git.trustFolder`: nothing, then.
#[derive(serde::Serialize)]
struct TrustAnswer {
    untrusted: Option<domovoi_model::typed::VcsUntrustedFolder>,
}

/// t3code's `sanitizeBranchFragment` (ASCII).
pub fn sanitize_branch_fragment(raw: &str) -> String {
    let trim_set = |c: char| matches!(c, '.' | '/' | '_' | '-') || c.is_whitespace();
    let lowered: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '`'))
        .collect();
    let lowered = lowered.trim_matches(trim_set);
    let mut out = String::new();
    for c in lowered.chars() {
        let mapped = if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '/' | '_' | '-')
        {
            c
        } else {
            '-'
        };
        let last = out.chars().last();
        if (mapped == '-' && last == Some('-')) || (mapped == '/' && last == Some('/')) {
            continue;
        }
        out.push(mapped);
    }
    let edge = |c: char| matches!(c, '.' | '/' | '_' | '-');
    let out: String = out.trim_matches(edge).chars().take(64).collect();
    let out = out.trim_end_matches(edge).to_owned();
    if out.is_empty() { "update".into() } else { out }
}

fn worktree_local_branch(
    number: u64,
    head_branch: &str,
    cross_repository: bool,
    local: &[String],
) -> String {
    if !cross_repository {
        return head_branch.to_owned();
    }
    let suffix = sanitize_branch_fragment(head_branch);
    let creatable = |name: &str| {
        let segments: Vec<&str> = name.split('/').collect();
        let parent_taken =
            (1..segments.len()).any(|i| local.iter().any(|b| *b == segments[..i].join("/")));
        !parent_taken && !local.iter().any(|b| b.starts_with(&format!("{name}/")))
    };
    let preferred = format!("domovoi/pr-{number}/{suffix}");
    if creatable(&preferred) {
        return preferred;
    }
    let flat = format!("domovoi-pr-{number}-{}", suffix.replace('/', "-"));
    let mut attempt = 1;
    loop {
        let candidate = if attempt == 1 {
            flat.clone()
        } else {
            format!("{flat}-{attempt}")
        };
        if creatable(&candidate) && !local.contains(&candidate) {
            return candidate;
        }
        attempt += 1;
    }
}

async fn head_sha(cwd: &str) -> Option<String> {
    let out = git(cwd, &["rev-parse", "HEAD"]).await;
    out.ok.then(|| out.stdout.trim().to_owned())
}

/// t3code's worktree folder: `<worktrees>/<repo>/<branch prefix>-<hash>`.
async fn worktree_path(state: &AppState, cwd: &str, branch: &str) -> std::path::PathBuf {
    let setting = state
        .settings
        .read()
        .await
        .worktrees_directory
        .clone()
        .unwrap_or_default();
    let parent = if setting.is_empty() {
        state.paths.home.join("worktrees")
    } else {
        std::path::PathBuf::from(setting)
    };
    let repo_name = Path::new(cwd)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let common = git(cwd, &["rev-parse", "--git-common-dir"])
        .await
        .stdout
        .trim()
        .to_owned();
    let hash = crate::util::sha256_hex(format!("{common}\0{branch}").as_bytes());
    let mut prefix = String::new();
    for c in branch.replace('/', "-").chars() {
        if prefix.len() + c.len_utf8() > 23 {
            break;
        }
        prefix.push(c);
    }
    let base = parent
        .join(repo_name)
        .join(format!("{prefix}-{}", &hash[..16]));
    let mut path = base.clone();
    let mut n = 2;
    while path.exists() {
        path = std::path::PathBuf::from(format!("{}-{n}", base.display()));
        n += 1;
    }
    path
}

async fn prepare_pull_request_thread(
    state: Arc<AppState>,
    input: PrepareInput,
) -> Result<GitPreparePullRequestThreadResult, Failure> {
    let reference = normalize_reference(&input.reference);
    let cwd = input.cwd.as_str();
    let (ctx, pr) = resolve_change_request(cwd, &reference).await?;
    let ViewedPullRequest {
        number,
        head_branch,
        head_sha: pr_head,
        cross_repository: cross,
        head_repository,
        resolved: pull_request,
    } = pr;
    let base_branch = pull_request.base_branch.clone();
    let url = pull_request.url.clone();
    // A fork's code: the folder's own hooks and instructions wait for a
    // person's trust.
    let hold = async |path: &str, branch: &str, own_folder: bool| {
        if !cross {
            return;
        }
        let remote = primary_remote(cwd)
            .await
            .map_or_else(|| "origin".to_owned(), |(name, _)| name);
        let head = match &pr_head {
            Some(head) => head.clone(),
            None => head_sha(path).await.unwrap_or_default(),
        };
        let checkout = crate::folder_trust::Checkout {
            path: path.to_owned(),
            pull_request: number,
            url: url.clone(),
            branch: branch.to_owned(),
            head,
            base: format!("refs/remotes/{remote}/{base_branch}"),
            own_folder,
        };
        crate::folder_trust::record(state.store.db(), &checkout);
    };
    let prepared = |branch: String, worktree_path: Option<String>, on_head: bool| {
        GitPreparePullRequestThreadResult {
            pull_request: pull_request.clone(),
            branch,
            worktree_path,
            is_on_pull_request_head: Some(on_head),
        }
    };
    if input.mode == "local" {
        let tracked = git_ok(
            "GitManager.preparePullRequestThread.trackedChanges",
            cwd,
            &["status", "--porcelain", "--untracked-files=no"],
        )
        .await?;
        if !tracked.trim().is_empty() {
            return Err(manager_error(
                "preparePullRequestThread",
                cwd,
                format!(
                    "This repository has uncommitted changes. Commit or stash them before checking out pull request #{number} here, or check it out in its own folder."
                ),
            ));
        }
        gh::run(
            Some(cwd),
            &ctx.host,
            &["pr", "checkout", &number.to_string()],
            None,
        )
        .await
        .map_err(|e| {
            provider_error(
                "github",
                "checkoutChangeRequest",
                cwd,
                Some(&reference),
                e.detail,
            )
        })?;
        let status = status_details(cwd).await?;
        let on_head = pr_head.is_some() && head_sha(cwd).await == pr_head;
        let branch = status.branch.unwrap_or(head_branch);
        let top = git(cwd, &["rev-parse", "--show-toplevel"]).await.stdout;
        hold(crate::util::without_line_ending(&top), &branch, false).await;
        return Ok(prepared(branch, None, on_head));
    }
    let local: Vec<String> = git(
        cwd,
        &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"],
    )
    .await
    .stdout
    .lines()
    .filter(|l| !l.is_empty())
    .map(str::to_owned)
    .collect();
    let branch = worktree_local_branch(number, &head_branch, cross, &local);
    // A worktree that already has the branch checked out is reused.
    let listing = git(cwd, &["worktree", "list", "--porcelain"]).await.stdout;
    let mut current: Option<String> = None;
    for line in listing.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            current = Some(p.to_owned());
        } else if line.strip_prefix("branch refs/heads/") == Some(branch.as_str()) {
            if let Some(path) = current.clone().filter(|p| Path::new(p) != Path::new(cwd)) {
                let on_head = pr_head.is_some() && head_sha(&path).await == pr_head;
                hold(&path, &branch, true).await;
                return Ok(prepared(branch, Some(path), on_head));
            }
        }
    }
    if !local.contains(&branch) {
        let (remote, _) = primary_remote(cwd).await.ok_or_else(|| {
            manager_error(
                "preparePullRequestThread",
                cwd,
                "This repository has no remote.",
            )
        })?;
        let refspec = format!("refs/pull/{number}/head:refs/heads/{branch}");
        git_ok(
            "GitManager.preparePullRequestThread.fetch",
            cwd,
            &["fetch", "--", &remote, &refspec],
        )
        .await
        .map_err(|cause| Failure::Materialization {
            cwd: cwd.to_owned(),
            pull_request_number: number,
            head_repository,
            head_branch: head_branch.clone(),
            local_branch: branch.clone(),
            cause: Box::new(cause),
        })?;
    }
    let path = worktree_path(&state, cwd, &branch).await;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let path_str = path.to_string_lossy().into_owned();
    git_ok(
        "GitVcsDriver.createWorktree",
        cwd,
        &["worktree", "add", &path_str, &branch],
    )
    .await?;
    let on_head = pr_head.is_some() && head_sha(&path_str).await == pr_head;
    hold(&path_str, &branch, true).await;
    Ok(prepared(branch, Some(path_str), on_head))
}

// ---------------------------------------------------------------------------
// runStackedAction
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct StackedInput {
    action_id: String,
    cwd: String,
    action: String,
    /// The whole message in one text, as clients from before `commitSubject`
    /// send it. Read only without one.
    #[serde(default)]
    commit_message: Option<String>,
    #[serde(default)]
    commit_subject: Option<String>,
    #[serde(default)]
    commit_description: Option<String>,
    #[serde(default)]
    feature_branch: Option<bool>,
    #[serde(default)]
    file_paths: Option<Vec<String>>,
    /// The thread the work is of: the pull request is linked to it.
    #[serde(default)]
    thread_id: Option<String>,
    /// The pull request as the sheet's reader left it; without one its text is generated.
    #[serde(default)]
    pull_request: Option<StackedPullRequest>,
}

fn is_commit_action(action: &str) -> bool {
    matches!(action, "commit" | "commit_push" | "commit_push_pr")
}

/// A description as it is committed: its lines as written, without the blank
/// ones around them. The first line keeps its indentation.
fn tidy_description(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n");
    let mut text = normalized.trim_end();
    while let Some((first, rest)) = text.split_once('\n')
        && first.trim().is_empty()
    {
        text = rest;
    }
    text.to_owned()
}

fn parse_commit_message(raw: &str) -> Option<(String, String)> {
    let normalized = raw.replace("\r\n", "\n");
    let (first, rest) = normalized
        .trim()
        .split_once('\n')
        .unwrap_or((normalized.trim(), ""));
    let subject = first.trim();
    (!subject.is_empty()).then(|| (subject.to_owned(), tidy_description(rest)))
}

/// The subject and description a commit is to have, or why it can't be made.
/// Nothing is written for a caller that gave no subject.
fn message_of(input: &StackedInput) -> Result<(String, String), &'static str> {
    const NO_SUBJECT: &str = "A commit needs a subject.";
    let Some(subject) = &input.commit_subject else {
        return input
            .commit_message
            .as_deref()
            .and_then(parse_commit_message)
            .ok_or(NO_SUBJECT);
    };
    let subject = subject.trim();
    if subject.is_empty() {
        return Err(NO_SUBJECT);
    }
    if subject.contains(['\n', '\r']) {
        return Err("A commit's subject is one line. Put the rest in the description.");
    }
    let description = input.commit_description.as_deref().unwrap_or_default();
    Ok((subject.to_owned(), tidy_description(description)))
}

/// The server's settings.
async fn writer_settings() -> crate::settings::Settings {
    match crate::state::STATE.get() {
        Some(s) => s.settings.read().await.clone(),
        None => Default::default(),
    }
}

/// The `sourceControlWritingStyle` setting, when it is the settings record
/// (the instructions alone, as older servers stored them, set neither a mode
/// nor a rule about templates).
fn writing_style(settings: &ServerSettings) -> Option<&SourceControlWritingStyleSettings> {
    match settings.source_control_writing_style.as_ref()? {
        SourceControlWritingStyle::Settings(style) => Some(style),
        SourceControlWritingStyle::Legacy(_) => None,
    }
}

/// The user's own writing rules, when `sourceControlWritingStyle` has them.
fn writing_instructions(settings: &ServerSettings) -> Option<String> {
    let style = writing_style(settings)
        .filter(|style| style.mode == Some(SourceControlWritingStyleMode::Custom))?;
    style
        .custom_instructions
        .clone()
        .filter(|s| !s.trim().is_empty())
}

/// What a pull request's text is written from.
struct PrSource<'a> {
    base: &'a str,
    head: &'a str,
    /// The commits it is written from: `head`'s own ref, or `HEAD` while
    /// `head` is still to be made.
    tip: &'a str,
    uncommitted: bool,
    file_paths: Option<&'a [String]>,
    issue: Option<&'a str>,
    template: Option<&'a str>,
}

/// `base` as this checkout knows the remote's: `origin/main`, else the local branch.
async fn base_ref_of(cwd: &str, base: &str) -> String {
    let remote = primary_remote(cwd)
        .await
        .map_or_else(|| "origin".to_owned(), |(name, _)| name);
    let remote_base = format!("refs/remotes/{remote}/{base}");
    if git(cwd, &["rev-parse", "--verify", "--quiet", &remote_base])
        .await
        .ok
    {
        remote_base
    } else {
        format!("refs/heads/{base}")
    }
}

async fn pr_diff(cwd: &str, format: &str, revisions: &[&str], paths: &[String]) -> String {
    let mut args = vec![
        "diff",
        format,
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
    ];
    args.extend_from_slice(revisions);
    args.push("--");
    args.extend(paths.iter().map(String::as_str));
    git(cwd, &args).await.stdout
}

/// Include the final working-tree version of selected paths, alongside the
/// committed versions of every other path. Pathspecs are always literal.
async fn pr_changes(cwd: &str, base_ref: &str, source: &PrSource<'_>) -> (String, String) {
    let range = format!("{base_ref}...{}", source.tip);
    let committed = || async {
        (
            pr_diff(cwd, "--stat", &[&range], &[]).await,
            pr_diff(cwd, "--patch", &[&range], &[]).await,
        )
    };
    if !source.uncommitted || source.file_paths.is_some_and(<[String]>::is_empty) {
        return committed().await;
    }
    let fork = git(cwd, &["merge-base", base_ref, source.tip]).await;
    if !fork.ok || fork.stdout.trim().is_empty() {
        return committed().await;
    }
    let fork = fork.stdout.trim();
    let selected: Vec<_> = source
        .file_paths
        .into_iter()
        .flatten()
        .map(|path| format!(":(top,literal){path}"))
        .collect();
    let excluded: Vec<_> = source
        .file_paths
        .into_iter()
        .flatten()
        .map(|path| format!(":(top,exclude,literal){path}"))
        .collect();
    let diff = |format: &'static str| async {
        let mut output = String::new();
        if !excluded.is_empty() {
            output = pr_diff(cwd, format, &[fork, source.tip], &excluded).await;
        }
        output.push_str(&pr_diff(cwd, format, &[fork], &selected).await);
        output
    };
    let mut untracked_args = vec!["ls-files", "-z", "--others", "--exclude-standard", "--"];
    untracked_args.extend(selected.iter().map(String::as_str));
    let untracked = git(cwd, &untracked_args).await.stdout;
    let (mut stat, mut patch) = (diff("--stat").await, diff("--patch").await);
    let mut untracked_budget = 20_000u64;
    for path in untracked.split('\0').filter(|path| !path.is_empty()) {
        stat.push_str(&format!("\nNew file: {path}"));
        if source.file_paths.is_some()
            && untracked_budget > 0
            && let Some(contents) = templates::local_text(Path::new(cwd), path, untracked_budget)
        {
            untracked_budget -= contents.len() as u64;
            patch.push_str(&format!("\nNew file: {path}\n{contents}\n"));
        }
    }
    (stat, patch)
}

/// A pull request title and body from the branch's commits and diff.
async fn generate_pr_content(
    cwd: &str,
    source: PrSource<'_>,
    settings: &ServerSettings,
) -> Result<(String, String), TextGenerationError> {
    let base_ref = base_ref_of(cwd, source.base).await;
    let commits = git(
        cwd,
        &[
            "log",
            "--format=- %s%n%b",
            &format!("{base_ref}..{}", source.tip),
        ],
    )
    .await
    .stdout;
    let (stat, patch) = pr_changes(cwd, &base_ref, &source).await;
    let prompt = crate::text_gen::pr_content_prompt(
        source.base,
        source.head,
        &commits,
        &stat,
        &patch,
        source.template,
        writing_instructions(settings).as_deref(),
        source.issue,
    );
    let answer = crate::text_gen::generate(crate::text_gen::Request {
        operation: "generatePrContent",
        cwd: Some(cwd),
        prompt,
        model: crate::text_gen::model_for(settings, crate::text_gen::Writer::SourceControl),
        model_backend: crate::model_services::claude::default_binding(),
        investigate: false,
        attended: true,
        plan_allowed: false,
    })
    .await?;
    let title = answer
        .title
        .as_deref()
        .and_then(|t| t.lines().next())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            crate::text_gen::error("generatePrContent", "The model returned no title.")
        })?;
    let body = answer.body.as_deref().unwrap_or_default().trim();
    if body.is_empty() {
        return Err(crate::text_gen::error(
            "generatePrContent",
            "The model returned no description.",
        ));
    }
    Ok((title.to_owned(), body.to_owned()))
}

/// Stages the commit's paths; false when there is nothing to commit. `index`
/// remembers what that staged.
async fn stage(
    cwd: &str,
    file_paths: Option<&[String]>,
    index: &mut Option<IndexSnapshot>,
) -> Result<bool, GitCommandError> {
    let has_changes = stage_on(None, cwd, file_paths).await?;
    if let Some(index) = index {
        index.staged = Some(index_entries(cwd).await?);
    }
    Ok(has_changes)
}

async fn index_entries(cwd: &str) -> Result<String, GitCommandError> {
    let args = ["ls-files", "--stage", "-z", "--", ":/"];
    git_ok("GitVcsDriver.commit", cwd, &args).await
}

/// The index before an action staged anything, to put back when its commit is
/// rejected: otherwise the rejected files stay staged.
struct IndexSnapshot {
    path: std::path::PathBuf,
    /// `None` in a repository nothing was ever staged in.
    before: Option<(Vec<u8>, std::fs::Metadata)>,
    head: Option<String>,
    /// The entries once the action staged its own.
    staged: Option<String>,
}

impl IndexSnapshot {
    async fn take(cwd: &str) -> Result<Self, Failure> {
        let args = ["rev-parse", "--path-format=absolute", "--git-path", "index"];
        let path = git_ok("GitVcsDriver.commit", cwd, &args).await?;
        let path = std::path::PathBuf::from(crate::util::without_line_ending(&path));
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let before = match std::fs::metadata(&path)
            .and_then(|metadata| Ok((std::fs::read(&path)?, metadata)))
        {
            Ok(before) => Some(before),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(manager_error(
                    "runCommitStep",
                    cwd,
                    format!("The repository's index could not be read: {e}"),
                ));
            }
        };
        Ok(IndexSnapshot {
            path,
            before,
            head: head_sha(cwd).await,
            staged: None,
        })
    }

    /// Puts the index back. One that changed since the action staged its
    /// files, or that is of another commit by now, is left alone: somebody
    /// else's work is in it.
    async fn restore(&self, cwd: &str) {
        let Some(staged) = &self.staged else { return };
        let mut lock = self.path.clone().into_os_string();
        lock.push(".lock");
        let lock = std::path::PathBuf::from(lock);
        // Git's own lock: no other process writes the index while it is held.
        let mut file = match std::fs::File::create_new(&lock) {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(%cwd, "the index is not put back after a rejected commit: {e}");
                return;
            }
        };
        let untouched = head_sha(cwd).await == self.head
            && index_entries(cwd).await.is_ok_and(|now| now == *staged);
        let restored = if !untouched {
            Ok(false)
        } else if let Some((bytes, metadata)) = &self.before {
            // Git compares the index's own time with the files', to know which to read again.
            std::io::Write::write_all(&mut file, bytes)
                .and_then(|()| file.set_permissions(metadata.permissions()))
                .and_then(|()| file.set_modified(metadata.modified()?))
                .and_then(|()| std::fs::rename(&lock, &self.path))
                .map(|()| true)
        } else {
            std::fs::remove_file(&self.path).map(|()| false)
        };
        drop(file);
        if let Err(e) = &restored {
            tracing::warn!(%cwd, "the index is not put back after a rejected commit: {e}");
        }
        // The rename took the lock file with it.
        if !matches!(restored, Ok(true)) {
            let _ = std::fs::remove_file(&lock);
        }
    }
}

/// What an action found checked out when it started.
struct Checkout {
    branch: Option<String>,
    /// `None` before the first commit.
    commit: Option<String>,
}

fn moved_error(cwd: &str, branch: Option<&str>) -> Failure {
    let what = branch.unwrap_or("The starting commit");
    manager_error(
        "runStackedAction",
        cwd,
        format!("{what} is no longer checked out at {cwd}. Nothing was committed."),
    )
}

impl Checkout {
    async fn read(cwd: &str) -> Result<Self, Failure> {
        let branch = git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
        // 1: HEAD is detached. Anything else is git failing.
        if !branch.ok && branch.code != Some(1) {
            return Err(manager_error(
                "runStackedAction",
                cwd,
                "The branch that is checked out could not be read.",
            ));
        }
        Ok(Checkout {
            branch: Some(branch.stdout.trim().to_owned()).filter(|b| !b.is_empty()),
            commit: head_sha(cwd).await,
        })
    }

    /// Fails when something else is checked out by now.
    async fn still(&self, cwd: &str) -> Result<(), Failure> {
        let now = Checkout::read(cwd).await?;
        if now.branch != self.branch || (self.branch.is_none() && now.commit != self.commit) {
            return Err(moved_error(cwd, self.branch.as_deref()));
        }
        Ok(())
    }

    /// The ref a commit moves.
    fn tip(&self) -> String {
        match &self.branch {
            Some(branch) => format!("refs/heads/{branch}"),
            None => "HEAD".into(),
        }
    }

    /// Cuts the branch `name` from what the action started on, and checks it out.
    async fn switch_to_new(&mut self, cwd: &str, name: &str) -> Result<(), Failure> {
        self.still(cwd).await?;
        let (tip, args);
        if self.commit.is_some() {
            tip = self.tip();
            args = vec!["switch", "--no-track", "-c", name, &tip];
        } else {
            args = vec!["switch", "-c", name];
        }
        git_ok("GitVcsDriver.switchRef", cwd, &args).await?;
        self.branch = Some(name.to_owned());
        Ok(())
    }
}

/// Said when git recorded the commit and then failed.
const INDEX_UNSAVED: &str =
    "Git reported an error after the commit. Check git status before your next commit.";

struct Committed {
    sha: String,
    /// Git recorded the commit, but could not write its index afterwards.
    index_unsaved: bool,
}

/// Commits what is staged, to the branch the action started on.
async fn commit(
    cwd: &str,
    start: &Checkout,
    paths: Option<&[String]>,
    subject: &str,
    body: &str,
) -> Result<Committed, Failure> {
    let tip = start.tip();
    let tip_commit = async || {
        let out = git(cwd, &["rev-parse", "--verify", "--quiet", &tip]).await;
        out.ok.then(|| out.stdout.trim().to_owned())
    };
    // Staging can take a while.
    start.still(cwd).await?;
    let before = tip_commit().await;
    // `whitespace`: the user's own `commit.cleanup` could take a description's `#` headings for comments.
    let mut args = vec![
        "--literal-pathspecs",
        "commit",
        "--cleanup=whitespace",
        "-m",
        subject,
    ];
    if !body.is_empty() {
        args.extend(["-m", body]);
    }
    if let Some(paths) = paths {
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
    }
    let outcome = git_ok("GitVcsDriver.commit", cwd, &args).await;
    let made = tip_commit()
        .await
        .filter(|sha| Some(sha) != before.as_ref());
    match (outcome, made) {
        (Ok(_), Some(sha)) => Ok(Committed {
            sha,
            index_unsaved: false,
        }),
        // A hook, or somebody else, switched the branch while git ran.
        (Ok(_), None) => Err(manager_error(
            "runCommitStep",
            cwd,
            format!(
                "The commit was made, but not on {}: another branch was checked out meanwhile. Nothing was pushed.",
                start.branch.as_deref().unwrap_or("the starting commit")
            ),
        )),
        // Git can fail after it recorded the commit, when it writes its index.
        (Err(e), Some(sha)) => {
            let ours = git(cwd, &["log", "-1", "--format=%P%n%s", &sha])
                .await
                .stdout;
            let (parents, made_subject) = ours.split_once('\n').unwrap_or_default();
            let parent = parents.split(' ').next().unwrap_or_default();
            if parent != before.as_deref().unwrap_or_default() || made_subject.trim() != subject {
                return Err(e.into());
            }
            tracing::warn!(%cwd, "git failed after it recorded the commit: {}", e.detail);
            Ok(Committed {
                sha,
                index_unsaved: true,
            })
        }
        (Err(e), None) => Err(e.into()),
    }
}

/// [`stage`] in the index file `index`: what a commit would hold, without
/// staging it.
async fn stage_on(
    index: Option<&Path>,
    cwd: &str,
    file_paths: Option<&[String]>,
) -> Result<bool, GitCommandError> {
    let mut add = vec!["--literal-pathspecs", "add", "-A", "--"];
    let mut check = vec!["--literal-pathspecs", "diff", "--cached", "--quiet", "--"];
    if let Some(paths) = file_paths {
        add.extend(paths.iter().map(String::as_str));
        check.extend(paths.iter().map(String::as_str));
    }
    git_ok_on(index, "GitVcsDriver.prepareCommitContext", cwd, &add).await?;
    let has_head = git(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .ok;
    if !has_head {
        return Ok(!git_on(index, cwd, &["ls-files", "--cached"])
            .await
            .stdout
            .trim()
            .is_empty());
    }
    Ok(git_on(index, cwd, &check).await.code == Some(1))
}

fn sanitize_feature_branch(raw: &str) -> String {
    let s = sanitize_branch_fragment(raw);
    if s.contains('/') {
        s
    } else {
        format!("feature/{s}")
    }
}

fn resolve_feature_branch(existing: &[String], preferred: &str) -> String {
    let base = sanitize_feature_branch(if preferred.trim().is_empty() {
        "feature/update"
    } else {
        preferred
    });
    let names: Vec<String> = existing.iter().map(|b| b.to_lowercase()).collect();
    let parts: Vec<&str> = base.split('/').collect();
    let mut resolved = String::new();
    for (i, part) in parts.iter().enumerate() {
        let stem = if resolved.is_empty() {
            part.to_string()
        } else {
            format!("{resolved}/{part}")
        };
        let mut candidate = stem.clone();
        let mut suffix = 2;
        while names.contains(&candidate)
            || (i == parts.len() - 1
                && names
                    .iter()
                    .any(|n| n.starts_with(&format!("{candidate}/"))))
        {
            candidate = format!("{stem}-{suffix}");
            suffix += 1;
        }
        resolved = candidate;
    }
    resolved
}

fn short_sha(sha: Option<&str>) -> Option<String> {
    sha.map(|s| s.chars().take(7).collect())
}

fn truncate_text(v: Option<&str>) -> Option<String> {
    let v = v.filter(|s| !s.is_empty())?;
    if v.chars().count() <= 72 {
        return Some(v.to_owned());
    }
    Some(format!(
        "{}...",
        v.chars().take(69).collect::<String>().trim_end()
    ))
}

/// t3code's `summarizeGitActionResult` + `buildCompletionToast` (without the open-PR lookup).
fn completion_toast(
    action: &GitStackedAction,
    commit: &GitCommitStep,
    push: &GitPushStep,
    pr: &GitPrStep,
    short_label: &str,
    on_default_branch: bool,
) -> GitActionToast {
    let has_pr = matches!(
        pr.status,
        GitPrStepStatus::Created | GitPrStepStatus::OpenedExisting
    );
    let committed = commit.status == GitCommitStepStatus::Created;
    let pushed = push.status == GitPushStepStatus::Pushed;
    let (title, description) = if has_pr {
        let n = pr.number.map(|n| format!(" #{n}")).unwrap_or_default();
        let verb = if pr.status == GitPrStepStatus::Created {
            "Created"
        } else {
            "Opened"
        };
        (
            format!("{verb} {short_label}{n}"),
            truncate_text(pr.title.as_deref()),
        )
    } else if pushed {
        let sha = short_sha(commit.commit_sha.as_deref())
            .map(|s| format!(" {s}"))
            .unwrap_or_default();
        let target = push
            .upstream_branch
            .as_deref()
            .or(push.branch.as_deref())
            .map(|b| format!(" to {b}"))
            .unwrap_or_default();
        (
            format!("Pushed{sha}{target}"),
            truncate_text(commit.subject.as_deref()),
        )
    } else if committed {
        let title = short_sha(commit.commit_sha.as_deref())
            .map(|s| format!("Committed {s}"))
            .unwrap_or_else(|| "Committed changes".into());
        (title, truncate_text(commit.subject.as_deref()))
    } else {
        ("Done".to_owned(), None)
    };
    let open_pr = if has_pr { pr.url.as_deref() } else { None };
    let run = |label: String, kind: GitStackedAction| {
        GitActionToastCta::RunAction(GitActionToastRun {
            label,
            action: GitActionToastRunAction { kind },
        })
    };
    let cta = if *action == GitStackedAction::Commit && committed {
        run("Push".into(), GitStackedAction::Push)
    } else if let (false, Some(url)) = (*action == GitStackedAction::Commit, open_pr) {
        GitActionToastCta::OpenPr(GitActionToastOpenPr {
            label: format!("View {short_label}"),
            url: url.to_owned(),
        })
    } else if matches!(
        action,
        GitStackedAction::Push | GitStackedAction::CommitPush
    ) && pushed
        && !on_default_branch
    {
        run(format!("Create {short_label}"), GitStackedAction::CreatePr)
    } else {
        GitActionToastCta::None(GitActionToastNoCta {})
    };
    GitActionToast {
        title,
        description,
        cta,
    }
}

/// Pushes `branch` by its own name, whatever is checked out by now.
async fn push_branch(cwd: &str, branch: &str) -> Result<GitPushStep, GitCommandError> {
    let op = "GitVcsDriver.pushCurrentBranch";
    let refuse = |detail: String| command_error(op, cwd, &["push"], detail, None);
    let source = format!("refs/heads/{branch}");
    let fields = git_ok(
        op,
        cwd,
        &[
            "for-each-ref",
            "--format=%(upstream:remotename)%00%(upstream:remoteref)%00%(push:remotename)",
            &source,
        ],
    )
    .await?;
    let mut fields = fields.lines().next().unwrap_or_default().split('\0');
    let mut field = || fields.next().filter(|f| !f.is_empty());
    let (upstream_remote, upstream_branch, push_remote) = (field(), field(), field());
    // An upstream in this same repository (remote `.`) is no place to push to.
    let upstream_ref = match upstream_remote {
        None | Some(".") => None,
        Some(_) => upstream_of(cwd, branch).await,
    };
    if let (Some(upstream), Some(remote)) = (upstream_ref, push_remote.or(upstream_remote)) {
        if divergence(cwd, branch).await == Some((0, 0)) {
            return Ok(GitPushStep {
                status: GitPushStepStatus::SkippedUpToDate,
                branch: Some(branch.to_owned()),
                upstream_branch: Some(upstream),
                set_upstream: None,
            });
        }
        // As a plain `git push` decides: a branch cut from `origin/main` has
        // it as its upstream, and must not be sent there unless
        // `push.default` says so. A fork to push to gets the branch's name.
        let target = match upstream_branch {
            Some(target) if target != source && Some(remote) == upstream_remote => {
                let default = git(cwd, &["config", "--get", "push.default"]).await.stdout;
                match default.trim() {
                    "upstream" | "tracking" => target,
                    "current" => &source,
                    _ => {
                        return Err(refuse(format!(
                            "The upstream of {branch} is {upstream}, which has another name. Give {branch} its own upstream, then push again."
                        )));
                    }
                }
            }
            _ => &source,
        };
        let refspec = format!("{source}:{target}");
        git_ok(op, cwd, &["push", "--", remote, &refspec]).await?;
        return Ok(GitPushStep {
            status: GitPushStepStatus::Pushed,
            branch: Some(branch.to_owned()),
            upstream_branch: Some(upstream),
            set_upstream: Some(false),
        });
    }
    let Some((remote, _)) = primary_remote(cwd).await else {
        return Err(refuse(
            "Cannot push because no git remote is configured for this repository.".into(),
        ));
    };
    let refspec = format!("{source}:{source}");
    git_ok(op, cwd, &["push", "-u", "--", &remote, &refspec]).await?;
    Ok(GitPushStep {
        status: GitPushStepStatus::Pushed,
        branch: Some(branch.to_owned()),
        upstream_branch: Some(format!("{remote}/{branch}")),
        set_upstream: Some(true),
    })
}

/// Has the remote say again which branch is its default, if it has not lately.
async fn refresh_default_branch(cwd: &str) {
    if let Some((remote, _)) = primary_remote(cwd).await {
        crate::vcs::refresh_remote_head(cwd, &remote).await;
    }
}

async fn default_branch(cwd: &str) -> Option<String> {
    let (remote, _) = primary_remote(cwd).await?;
    let out = git(
        cwd,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            &format!("refs/remotes/{remote}/HEAD"),
        ],
    )
    .await;
    out.ok
        .then(|| {
            crate::util::without_line_ending(&out.stdout)
                .strip_prefix(&format!("{remote}/"))
                .map(str::to_owned)
        })
        .flatten()
}

/// An open pull request as `gh pr list` names it; a key it left out, or one
/// not of its type, is absent.
struct ListedPullRequest {
    number: Option<u64>,
    url: Option<String>,
    title: Option<String>,
    base_branch: Option<String>,
    head_branch: Option<String>,
}

impl ListedPullRequest {
    fn step(self, status: GitPrStepStatus) -> GitPrStep {
        GitPrStep {
            status,
            url: self.url,
            number: self.number,
            base_branch: self.base_branch,
            head_branch: self.head_branch,
            title: self.title,
        }
    }
}

/// The branch's open pull request, or why the host could not be asked.
async fn open_change_request(
    ctx: &ProviderContext,
    cwd: &str,
    branch: &str,
) -> Result<Option<ListedPullRequest>, gh::GhError> {
    if ctx.kind == "gitlab" {
        let found =
            super::gitlab::find_open_merge_request(Some(cwd), &ctx.host, &ctx.repository, branch)
                .await?;
        return Ok(found.map(ListedPullRequest::of_merge_request));
    }
    // What `gh pr list` printed, read into a record here.
    let raw = gh::run_json::<Value>(
        Some(cwd),
        &ctx.host,
        &[
            "pr",
            "list",
            "--repo",
            &ctx.repository,
            "--head",
            branch,
            "--state",
            "open",
            "--limit",
            "1",
            "--json",
            "number,url,title,baseRefName,headRefName",
        ],
    )
    .await?;
    let Some(first) = raw.as_array().and_then(|rows| rows.first()) else {
        return Ok(None);
    };
    let text = |key: &str| first[key].as_str().map(str::to_owned);
    Ok(Some(ListedPullRequest {
        number: first["number"].as_u64(),
        url: text("url"),
        title: text("title"),
        base_branch: text("baseRefName"),
        head_branch: text("headRefName"),
    }))
}

async fn find_open_pr(ctx: &ProviderContext, cwd: &str, branch: &str) -> Option<ListedPullRequest> {
    open_change_request(ctx, cwd, branch).await.ok().flatten()
}

impl ListedPullRequest {
    fn of_merge_request(made: super::gitlab::MadeMergeRequest) -> Self {
        ListedPullRequest {
            number: Some(made.number),
            url: Some(made.url),
            title: Some(made.title),
            base_branch: made.base_branch,
            head_branch: made.head_branch,
        }
    }
}

// ---------------------------------------------------------------------------
// The thread a pull request is made from
// ---------------------------------------------------------------------------

/// What a pull request takes from the thread it is made from.
#[derive(Default)]
struct ThreadContext {
    /// The branch the thread's worktree was cut from.
    base_branch: Option<String>,
    /// The issues the thread was started on.
    focus: Vec<ThreadIssueLink>,
    /// The pull requests it links already.
    linked: Vec<u64>,
}

fn thread_context(orchestrator: Option<&Orchestrator>, thread_id: Option<&str>) -> ThreadContext {
    let thread = orchestrator
        .zip(thread_id)
        .and_then(|(orchestrator, id)| orchestrator.store().app_thread(id).ok().flatten());
    let Some(thread) = thread else {
        return ThreadContext::default();
    };
    ThreadContext {
        base_branch: thread.base_branch.clone(),
        focus: thread
            .issues
            .iter()
            .flatten()
            .filter(|link| link.is_focus())
            .cloned()
            .collect(),
        linked: crate::orchestration::commands::pull_requests::links_of(&thread)
            .iter()
            .filter(|link| crate::orchestration::commands::pull_requests::is_visible(link))
            .map(|link| link.number)
            .collect(),
    }
}

impl ThreadContext {
    /// The issue the work is on, as the text generation model is told: `#12 Title`.
    fn issue_hint(&self) -> Option<String> {
        self.focus
            .first()
            .map(|link| format!("{} {}", link.display_key, link.title))
    }
}

fn manual_ticket(raw: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(key) = raw.map(str::trim).filter(|key| !key.is_empty()) else {
        return Ok(None);
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|byte| byte.is_ascii_digit());
    if key.len() <= 64 {
        let number = key.strip_prefix('#').unwrap_or(key);
        if digits(number) {
            return Ok(Some(format!("#{number}")));
        }
        if let Some((project, number)) = key.rsplit_once('-')
            && !project.is_empty()
            && project
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            && digits(number)
        {
            return Ok(Some(key.to_owned()));
        }
    }
    Err("Enter a ticket number such as #123 or ENG-123.")
}

fn mentions_ticket(text: &str, key: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let key = key.to_ascii_lowercase();
    let key_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(&key).any(|(start, _)| {
        (key.starts_with('#') || !text[..start].chars().next_back().is_some_and(key_char))
            && !text[start + key.len()..]
                .chars()
                .next()
                .is_some_and(key_char)
    })
}

/// The line that closes `issue` when a pull request in `repository` on
/// `host` merges. An issue of the same repository is `Closes #12`; one of
/// another repository of the host names it; Linear reads `Fixes ENG-12`; an
/// issue on another host is cited by its URL (nothing closes it by itself).
fn closing_reference(
    issue: &ThreadIssueLink,
    host: &str,
    repository: &str,
) -> PullRequestClosingRef {
    let key = &issue.key;
    let reference = if key.tracker == "linear" {
        format!("Fixes {}", issue.display_key)
    } else if !key.host.eq_ignore_ascii_case(host) {
        format!("Closes {}", issue.url)
    } else if key.scope.eq_ignore_ascii_case(repository) {
        format!("Closes #{}", key.key)
    } else {
        format!("Closes {}#{}", key.scope, key.key)
    };
    PullRequestClosingRef {
        display_key: issue.display_key.clone(),
        reference,
        url: issue.url.clone(),
    }
}

/// `body` ending with the closing lines it does not have yet.
fn with_closing(body: &str, closing: &[PullRequestClosingRef]) -> String {
    let missing: Vec<&str> = closing
        .iter()
        .map(|c| c.reference.as_str())
        .filter(|line| !mentions_ticket(body, line))
        .collect();
    match (body.trim().is_empty(), missing.is_empty()) {
        (_, true) => body.trim().to_owned(),
        (true, false) => missing.join("\n"),
        (false, false) => format!("{}\n\n{}", body.trim(), missing.join("\n")),
    }
}

/// Links a pull request a git action made, or found open, to its thread,
/// and has the thread follow it until it merges: what it shows stays
/// current, and the agent is woken to fix checks that fail when the settings
/// say so (`prWatchWakeOnFailedChecks`, at most `prWatchMaxFixAttempts`
/// times in a row). A thread that cannot watch (it is settled, or a
/// subagent's) is only linked.
async fn link_to_thread(
    orchestrator: &Orchestrator,
    thread_id: &str,
    ctx: &ProviderContext,
    step: &GitPrStep,
) {
    let (Some(number), Some(url)) = (step.number, step.url.as_deref()) else {
        return;
    };
    let source = if step.status == GitPrStepStatus::Created {
        PullRequestLinkSource::Created
    } else {
        // Found open, not made: one the user unlinked stays unlinked.
        let key = PullRequestKey::new(&ctx.host, &ctx.repository, number);
        let thread = orchestrator.store().app_thread(thread_id).ok().flatten();
        if thread.is_some_and(|thread| is_dismissed(&thread, &key)) {
            return;
        }
        PullRequestLinkSource::Manual
    };
    let repository_web_url = Some(format!("https://{}/{}", ctx.host, ctx.repository));
    let settings = writer_settings().await;
    let policy = PullRequestWatchPolicy::following(
        settings.pr_watch_wake_on_failed_checks != Some(false),
        settings
            .pr_watch_max_fix_attempts
            .as_ref()
            .and_then(serde_json::Number::as_u64)
            .unwrap_or(DEFAULT_FIX_ATTEMPTS),
    );
    let watch = ThreadPullRequestWatch {
        command_id: format!("git-action-pr-watch:{}", crate::util::new_uuid()).into(),
        thread_id: thread_id.into(),
        host: ctx.host.clone(),
        repository: ctx.repository.clone(),
        number,
        watching: true,
        until: Some(PullRequestWatchUntil::Merged),
        checks_pending: Some(true),
        link: Some(PullRequestToLink {
            url: url.to_owned(),
            source: source.clone(),
            repository_web_url: repository_web_url.clone(),
        }),
        policy: Some(policy),
    };
    match orchestrator.dispatch(watch.into()).await {
        Ok(_) => crate::pr_watcher::wake_now(),
        Err(refused) => {
            tracing::info!(%thread_id, number, "the pull request is linked without a watch: {refused}");
            let link = ThreadPullRequestLink {
                command_id: format!("git-action-pr:{}", crate::util::new_uuid()).into(),
                thread_id: thread_id.into(),
                host: ctx.host.clone(),
                repository: ctx.repository.clone(),
                number,
                url: url.to_owned(),
                source,
                repository_web_url,
            };
            if let Err(e) = orchestrator.dispatch(link.into()).await {
                tracing::warn!(%thread_id, number, "the pull request was not linked to its thread: {e}");
            }
        }
    }
}

/// How many times in a row an agent is woken to fix a pull request's failed checks, unless the settings say.
const DEFAULT_FIX_ATTEMPTS: u64 = 3;

// ---------------------------------------------------------------------------
// preparePullRequest
// ---------------------------------------------------------------------------

/// The most changed files a sheet lists.
const MOST_DIRTY_FILES: usize = 200;
/// The most base branches it offers.
const MOST_BASE_BRANCHES: usize = 20;

/// `git.preparePullRequest`. What stands in the way of a pull request is
/// answered (`unavailable`), not failed: the sheet shows it.
async fn prepare_pull_request(
    orchestrator: &Orchestrator,
    input: PullRequestPrepareInput,
) -> Result<PullRequestPrepareResult, Failure> {
    let cwd = input.cwd.as_str();
    let mut out = PullRequestPrepareResult {
        provider: "unknown".into(),
        ..Default::default()
    };
    let unavailable = |mut out: PullRequestPrepareResult, reason: &str, detail: String| {
        out.unavailable = Some(PullRequestUnavailable {
            reason: reason.to_owned(),
            detail,
        });
        Ok(out)
    };
    let Ok(status) = status_details(cwd).await else {
        return unavailable(
            out,
            "not-a-repository",
            "This folder is not a git repository.".into(),
        );
    };
    out.branch = status.branch.clone();
    out.has_upstream = status.upstream_ref.is_some();
    let changes = crate::vcs::local_status(cwd).await.working_tree;
    let root = changes.root_path.as_deref().unwrap_or(cwd);
    let files = changes.files;
    out.dirty_truncated = files.len() > MOST_DIRTY_FILES;
    out.dirty_files = files
        .into_iter()
        .take(MOST_DIRTY_FILES)
        .map(|f| PullRequestDirtyFile {
            path: f.path,
            insertions: f.insertions,
            deletions: f.deletions,
        })
        .collect();
    let thread = thread_context(
        Some(orchestrator),
        input.thread_id.as_ref().map(|id| id.as_str()),
    );

    let Some((remote, _)) = primary_remote(cwd).await else {
        return unavailable(
            out,
            "no-remote",
            "This repository has no remote to push to.".into(),
        );
    };
    let Some(ctx) = detect_provider(cwd).await.ok().flatten() else {
        return unavailable(
            out,
            "unsupported",
            "The repository's remote is not one a pull request can be made on from here.".into(),
        );
    };
    out.provider = ctx.kind.to_owned();
    out.repository = Some(ctx.repository.clone());
    if !matches!(ctx.kind, "github" | "gitlab") {
        return unavailable(
            out,
            "unsupported",
            format!(
                "Pull requests cannot be made on {} from here yet.",
                ctx.host
            ),
        );
    }
    out.supports_draft = true;
    out.closing = thread
        .focus
        .iter()
        .map(|issue| closing_reference(issue, &ctx.host, &ctx.repository))
        .collect();

    // The bases: the one asked for, the thread's own, the default, then the remote's other branches by latest commit.
    refresh_default_branch(cwd).await;
    let default = default_branch(cwd).await;
    out.on_default_branch = match (&status.branch, &default) {
        (Some(branch), Some(default)) => default == branch,
        (Some(branch), None) => branch == "main" || branch == "master",
        (None, _) => false,
    };
    // The branch the pull request comes from is no base for it; work on the default branch leaves it first.
    let head = status.branch.as_deref().filter(|_| !out.on_default_branch);
    let mut bases: Vec<String> = vec![];
    for wanted in [
        input.base_branch.clone(),
        thread.base_branch.clone(),
        default.clone(),
    ]
    .into_iter()
    .flatten()
    {
        let on_remote = git(
            cwd,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/remotes/{remote}/{wanted}"),
            ],
        )
        .await
        .ok;
        if on_remote && Some(wanted.as_str()) != head && !bases.contains(&wanted) {
            bases.push(wanted);
        }
    }
    let others = git(
        cwd,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:lstrip=3)",
            &format!("refs/remotes/{remote}"),
        ],
    )
    .await
    .stdout;
    for branch in others.lines().filter(|b| !b.is_empty() && *b != "HEAD") {
        if bases.len() >= MOST_BASE_BRANCHES {
            break;
        }
        if Some(branch) != head && !bases.iter().any(|b| b == branch) {
            bases.push(branch.to_owned());
        }
    }
    out.base_branch = bases
        .first()
        .cloned()
        .or(default.clone())
        .unwrap_or_else(|| "main".into());
    out.base_branches = bases;

    let Some(branch) = status.branch.clone() else {
        return unavailable(
            out,
            "detached",
            "No branch is checked out here: a pull request needs one.".into(),
        );
    };
    let base_ref = base_ref_of(cwd, &out.base_branch).await;
    let count = |args: Vec<String>| async move {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        git(cwd, &args)
            .await
            .stdout
            .trim()
            .parse::<u64>()
            .unwrap_or(0)
    };
    out.commits_ahead_of_base = count(vec![
        "rev-list".into(),
        "--count".into(),
        format!("{base_ref}..HEAD"),
    ])
    .await;
    out.unpushed = match status.upstream_ref {
        Some(_) => status.ahead,
        None => {
            count(vec![
                "rev-list".into(),
                "--count".into(),
                "HEAD".into(),
                "--not".into(),
                format!("--remotes={remote}"),
            ])
            .await
        }
    };
    if out.on_default_branch {
        // The work leaves the default branch for one of its own, named for the issue when there is one.
        let naming = writer_settings().await;
        out.new_branch = match issue_branch_of(&naming, &thread) {
            Some(wanted) => Some(crate::vcs_ops::free_branch_name(cwd, &wanted).await),
            None => None,
        };
        if out.dirty_files.is_empty() {
            return unavailable(
                out,
                "no-changes",
                format!(
                    "{branch} is the repository's default branch and nothing here is changed: there is nothing to open a pull request for yet."
                ),
            );
        }
    } else {
        match open_change_request(&ctx, cwd, &branch).await {
            Ok(Some(open)) => {
                if let (Some(number), Some(url)) = (open.number, open.url.clone()) {
                    out.existing = Some(PullRequestExisting {
                        number,
                        url,
                        title: open.title.clone().unwrap_or_default(),
                        linked: thread.linked.contains(&number),
                    });
                }
            }
            Ok(None) => {}
            Err(e) if e.is_unusable() => {
                let reason = if e.reason == gh::GhReason::MissingTool {
                    "tool-missing"
                } else {
                    "unauthenticated"
                };
                let detail = match (ctx.kind, reason) {
                    ("gitlab", "tool-missing") => crate::glab::REQUIREMENT_MISSING,
                    ("gitlab", _) => crate::glab::REQUIREMENT_UNAUTHENTICATED,
                    (_, "tool-missing") => gh::REQUIREMENT_MISSING,
                    _ => gh::REQUIREMENT_UNAUTHENTICATED,
                };
                return unavailable(out, reason, detail.to_owned());
            }
            // Any other failure of the lookup: making the pull request will say what is wrong.
            Err(e) => {
                tracing::info!(%cwd, "the branch's open pull request was not looked up: {}", e.detail)
            }
        }
        if out.existing.is_none() && out.dirty_files.is_empty() && out.commits_ahead_of_base == 0 {
            let detail = format!(
                "{branch} has no commits ahead of {} and nothing here is changed: there is nothing to open a pull request for yet.",
                out.base_branch
            );
            return unavailable(out, "no-changes", detail);
        }
    }

    if out.existing.is_some() {
        return Ok(out);
    }
    let settings = writer_settings().await;
    let template = if writing_style(&settings)
        .and_then(|style| style.follow_change_request_templates)
        != Some(false)
    {
        let resolved = templates::discover(
            root,
            ctx.kind,
            default.as_deref(),
            input.template_path.as_deref(),
        )
        .await;
        out.template_paths = resolved.paths;
        out.template_path = resolved.selected;
        resolved.body
    } else {
        None
    };
    let issue = thread.focus.first();
    out.title = match issue
        .map(|issue| issue.title.trim())
        .filter(|title| !title.is_empty())
    {
        Some(title) => Some(title.to_owned()),
        None => {
            let subject = git(
                root,
                &["log", "-1", "--format=%s", &format!("{base_ref}..HEAD")],
            )
            .await;
            let subject = subject.stdout.trim();
            (!subject.is_empty()).then(|| subject.to_owned())
        }
    };
    out.body = Some(with_closing(
        template.as_deref().unwrap_or_default(),
        &out.closing,
    ));

    if input.generate == Some(true) {
        if input
            .base_branch
            .as_ref()
            .is_some_and(|base| base != &out.base_branch)
        {
            out.generation_error = Some("The selected base branch is no longer available.".into());
            return Ok(out);
        }
        let manual = if issue.is_none() {
            match manual_ticket(input.ticket_reference.as_deref()) {
                Ok(ticket) => ticket,
                Err(detail) => {
                    out.generation_error = Some(detail.to_owned());
                    return Ok(out);
                }
            }
        } else {
            None
        };
        // Older callers may omit templatePath even when several choices exist.
        if let Some(path) = input.template_path.as_ref()
            && out.template_path.as_ref() != Some(path)
        {
            out.generation_error =
                Some("The selected pull request template is no longer available.".into());
            return Ok(out);
        }
        let hint = thread.issue_hint().or_else(|| manual.clone());
        let key = issue
            .map(|issue| issue.display_key.as_str())
            .or(manual.as_deref())
            .filter(|key| !key.is_empty());
        let head = out.new_branch.as_deref().unwrap_or(&branch);
        let selected = input.file_paths.map(|paths| {
            out.dirty_files
                .iter()
                .filter(|file| paths.contains(&file.path))
                .map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        let source = PrSource {
            base: &out.base_branch,
            head,
            tip: "HEAD",
            uncommitted: true,
            file_paths: selected.as_deref(),
            issue: hint.as_deref(),
            template: template.as_deref(),
        };
        match generate_pr_content(root, source, &settings).await {
            Ok((title, mut body)) => {
                out.title = Some(match key.filter(|key| !mentions_ticket(&title, key)) {
                    Some(key) => format!("[{key}] {title}"),
                    None => title,
                });
                if let Some(key) = manual {
                    // A typed key is a reference only, even if the writer emits a closing phrase.
                    let closing = format!(
                        r"(?i)\b(?:closes?|closed|fix(?:es|ed)?|resolves?|resolved):?[ \t]+{}\b",
                        regex::escape(&key)
                    );
                    if let Ok(pattern) = regex::Regex::new(&closing) {
                        body = pattern
                            .replace_all(&body, format!("Ticket: {key}"))
                            .into_owned();
                    }
                    if !mentions_ticket(&body, &key) {
                        body.push_str(&format!("\n\nTicket: {key}"));
                    }
                }
                out.body = Some(with_closing(&body, &out.closing));
            }
            Err(e) => out.generation_error = Some(e.detail),
        }
    }
    Ok(out)
}

/// The branch a thread started on an issue commits to when its work is on the default branch.
fn issue_branch_of(settings: &ServerSettings, thread: &ThreadContext) -> Option<String> {
    let issue = thread.focus.first()?;
    let mode = settings
        .branch_naming_mode
        .as_ref()
        .map_or("static", |mode| mode.as_str());
    Some(crate::orchestration::naming::issue_branch(
        &issue.display_key,
        &issue.title,
        mode,
        settings.branch_name_prefix.as_deref().unwrap_or("dev"),
    ))
}

/// What the pull request step takes from the action it is a step of.
struct PrStep<'a> {
    /// The branch the action is of, whatever is checked out by now.
    branch: &'a str,
    /// The pull request as the sheet's reader left it.
    sheet: Option<&'a StackedPullRequest>,
    thread: &'a ThreadContext,
}

async fn run_pr_step(cwd: &str, step: PrStep<'_>) -> Result<(GitPrStep, ProviderContext), Failure> {
    let ctx = match detect_provider(cwd).await? {
        Some(ctx) if matches!(ctx.kind, "github" | "gitlab") => ctx,
        other => {
            let kind = other.map(|c| c.kind).unwrap_or("unknown");
            return Err(provider_error(
                kind,
                "createChangeRequest",
                cwd,
                None,
                format!("No {kind} source control provider is registered."),
            ));
        }
    };
    let branch = step.branch;
    let tip = format!("refs/heads/{branch}");
    if upstream_of(cwd, branch).await.is_none() {
        return Err(manager_error(
            "runPrStep",
            cwd,
            "Current branch has not been pushed. Push before creating a PR.",
        ));
    }
    if let Some(existing) = find_open_pr(&ctx, cwd, branch).await {
        return Ok((existing.step(GitPrStepStatus::OpenedExisting), ctx));
    }
    let closing: Vec<PullRequestClosingRef> = step
        .thread
        .focus
        .iter()
        .map(|issue| closing_reference(issue, &ctx.host, &ctx.repository))
        .collect();
    let asked_base = step
        .sheet
        .and_then(|sheet| sheet.base_branch.to_owned())
        .filter(|b| !b.trim().is_empty());
    let base = match asked_base {
        Some(base) => Some(base),
        None => {
            refresh_default_branch(cwd).await;
            default_branch(cwd).await
        }
    };
    let content = match step.sheet {
        // As the person left it: nothing is added to what they read.
        Some(sheet) => {
            if sheet.title.trim().is_empty() {
                return Err(manager_error(
                    "runPrStep",
                    cwd,
                    "A pull request needs a title.",
                ));
            }
            Some((sheet.title.trim().to_owned(), sheet.body.trim().to_owned()))
        }
        None => {
            let hint = step.thread.issue_hint();
            let settings = writer_settings().await;
            let template = if writing_style(&settings)
                .and_then(|style| style.follow_change_request_templates)
                != Some(false)
            {
                let default = default_branch(cwd).await;
                templates::discover(cwd, ctx.kind, default.as_deref(), None)
                    .await
                    .body
            } else {
                None
            };
            let source = PrSource {
                base: base.as_deref().unwrap_or("main"),
                head: branch,
                tip: &tip,
                uncommitted: false,
                file_paths: None,
                issue: hint.as_deref(),
                template: template.as_deref(),
            };
            match generate_pr_content(cwd, source, &settings).await {
                Ok((title, body)) => Some((title, with_closing(&body, &closing))),
                Err(e) => {
                    tracing::info!(%cwd, "pull request text not generated, using the commits: {}", e.detail);
                    None
                }
            }
        }
    };
    let draft = step.sheet.is_some_and(|sheet| sheet.draft == Some(true));
    if ctx.kind == "gitlab" {
        let target = base.clone().unwrap_or_else(|| "main".into());
        let subject = git(cwd, &["log", "-1", "--format=%s", &tip])
            .await
            .stdout
            .trim()
            .to_owned();
        let (title, description) = content.unwrap_or_else(|| {
            (
                if subject.is_empty() {
                    branch.to_owned()
                } else {
                    subject
                },
                with_closing("", &closing),
            )
        });
        let new = super::gitlab::MergeRequestDraft {
            source_branch: branch,
            target_branch: &target,
            title: &title,
            description: &description,
            draft,
        };
        let made = super::gitlab::create_merge_request(Some(cwd), &ctx.host, &ctx.repository, &new)
            .await
            .map_err(|e| {
                provider_error("gitlab", "createChangeRequest", cwd, Some(branch), e.detail)
            })?;
        return Ok((
            ListedPullRequest::of_merge_request(made).step(GitPrStepStatus::Created),
            ctx,
        ));
    }
    let mut args = vec![
        "pr",
        "create",
        "--repo",
        ctx.repository.as_str(),
        "--head",
        branch,
    ];
    match &content {
        Some((title, body)) => args.extend(["--title", title.as_str(), "--body", body.as_str()]),
        None => args.push("--fill"),
    }
    if let Some(b) = &base {
        args.extend(["--base", b.as_str()]);
    }
    if draft {
        args.push("--draft");
    }
    gh::run(Some(cwd), &ctx.host, &args, None)
        .await
        .map_err(|e| {
            provider_error("github", "createChangeRequest", cwd, Some(branch), e.detail)
        })?;
    let made = match find_open_pr(&ctx, cwd, branch).await {
        Some(created) => created.step(GitPrStepStatus::Created),
        None => GitPrStep {
            status: GitPrStepStatus::Created,
            url: None,
            number: None,
            base_branch: None,
            head_branch: None,
            title: None,
        },
    };
    Ok((made, ctx))
}

/// `orchestrator` is where the action's thread is read and its pull request
/// linked; without one the action knows no thread.
fn run_stacked_action(
    orchestrator: Option<Arc<Orchestrator>>,
    input: StackedInput,
) -> BoxStream<'static, Result<GitActionProgressEvent, Failure>> {
    async_stream::stream! {
        let cwd = input.cwd.clone();
        let thread = thread_context(orchestrator.as_deref(), input.thread_id.as_deref());
        let action = GitStackedAction::from(input.action.as_str());
        let (action_id, of_cwd, of_action) = (input.action_id.clone(), cwd.clone(), action.clone());
        let phase_started = move |phase: GitActionProgressPhase, label: String| {
            GitActionProgressEvent::PhaseStarted(GitActionPhaseStarted { action_id: action_id.clone(), cwd: of_cwd.clone(), action: of_action.clone(), phase, label })
        };
        let mut phase: Option<GitActionProgressPhase> = None;
        // The steps run inline so each progress event is yielded as it happens.
        let failure: Failure;
        'run: {
            let status = match status_details(&cwd).await {
                Ok(s) => s,
                Err(e) => { failure = e.into(); break 'run; }
            };
            // A commit of chosen files that chooses none commits nothing (and must not take everything).
            let wants_commit = is_commit_action(&input.action) && !input.file_paths.as_ref().is_some_and(Vec::is_empty);
            let wants_push = matches!(action, GitStackedAction::Push | GitStackedAction::CommitPush | GitStackedAction::CommitPushPr)
                || (action == GitStackedAction::CreatePr && (status.upstream_ref.is_none() || status.ahead > 0));
            let wants_pr = matches!(action, GitStackedAction::CreatePr | GitStackedAction::CommitPushPr);
            let feature_branch = input.feature_branch == Some(true);
            if feature_branch && !wants_commit {
                failure = manager_error("runStackedAction", &cwd, "Feature-branch checkout is only supported for commit actions.");
                break 'run;
            }
            // Asked before anything is staged or a branch is made.
            let message = match wants_commit.then(|| message_of(&input)).transpose() {
                Ok(message) => message,
                Err(detail) => { failure = manager_error("runStackedAction", &cwd, detail); break 'run; }
            };
            let mut phases = vec![];
            if feature_branch { phases.push(GitActionProgressPhase::Branch); }
            if wants_commit { phases.push(GitActionProgressPhase::Commit); }
            if wants_push { phases.push(GitActionProgressPhase::Push); }
            if wants_pr { phases.push(GitActionProgressPhase::Pr); }
            yield Ok(GitActionProgressEvent::ActionStarted(GitActionStarted { action_id: input.action_id.clone(), cwd: cwd.clone(), action: action.clone(), phases }));
            if !feature_branch && (wants_push || wants_pr) && status.branch.is_none() {
                let what = if wants_push { "Cannot push from detached HEAD." } else { "Cannot create a pull request from detached HEAD." };
                failure = manager_error("runStackedAction", &cwd, what);
                break 'run;
            }
            let provider_kind = detect_provider(&cwd).await.ok().flatten().map(|c| c.kind);
            let (short_label, _, _) = terms(provider_kind);
            let paths = input.file_paths.as_deref();

            // Another client can switch the branch while the steps run: each one is of the branch the action started on.
            let mut start = match Checkout::read(&cwd).await {
                Ok(start) if start.branch == status.branch => start,
                Ok(_) => { failure = moved_error(&cwd, status.branch.as_deref()); break 'run; }
                Err(e) => { failure = e; break 'run; }
            };
            let mut index = None;
            if wants_commit {
                match IndexSnapshot::take(&cwd).await {
                    Ok(snapshot) => index = Some(snapshot),
                    Err(e) => { failure = e; break 'run; }
                }
            }

            let mut branch_step = GitBranchStep { status: GitBranchStepStatus::SkippedNotRequested, name: None };
            let mut current_branch = status.branch.clone();
            if feature_branch {
                phase = Some(GitActionProgressPhase::Branch);
                yield Ok(phase_started(GitActionProgressPhase::Branch, "Preparing feature branch...".into()));
                match stage(&cwd, paths, &mut index).await {
                    Ok(true) => {}
                    Ok(false) => { failure = manager_error("runFeatureBranchStep", &cwd, "Cannot create a feature branch because there are no changes to commit."); break 'run; }
                    Err(e) => { failure = e.into(); break 'run; }
                }
                // A thread started on an issue commits to a branch named for it; any other is named after the subject.
                let naming = writer_settings().await;
                let name = match issue_branch_of(&naming, &thread) {
                    Some(wanted) => crate::vcs_ops::free_branch_name(&cwd, &wanted).await,
                    None => {
                        let subject = message.as_ref().map_or("", |(subject, _)| subject);
                        let existing: Vec<String> = git(&cwd, &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"]).await.stdout.lines().map(str::to_owned).collect();
                        resolve_feature_branch(&existing, &sanitize_feature_branch(subject))
                    }
                };
                if let Err(e) = start.switch_to_new(&cwd, &name).await {
                    failure = e;
                    if let Some(index) = &index { index.restore(&cwd).await; }
                    break 'run;
                }
                branch_step = GitBranchStep { status: GitBranchStepStatus::Created, name: Some(name.clone()) };
                current_branch = Some(name);
            }

            let mut commit_step = GitCommitStep { status: GitCommitStepStatus::SkippedNotRequested, commit_sha: None, subject: None };
            let mut index_unsaved = false;
            if let Some((subject, body)) = message {
                phase = Some(GitActionProgressPhase::Commit);
                let has_changes = match stage(&cwd, paths, &mut index).await {
                    Ok(c) => c,
                    Err(e) => { failure = e.into(); break 'run; }
                };
                if !has_changes {
                    commit_step.status = GitCommitStepStatus::SkippedNoChanges;
                } else {
                    yield Ok(phase_started(GitActionProgressPhase::Commit, "Committing...".into()));
                    match commit(&cwd, &start, paths, &subject, &body).await {
                        Ok(made) => {
                            index_unsaved = made.index_unsaved;
                            commit_step = GitCommitStep { status: GitCommitStepStatus::Created, commit_sha: Some(made.sha), subject: Some(subject) };
                        }
                        Err(e) => {
                            failure = e;
                            if let Some(index) = &index { index.restore(&cwd).await; }
                            break 'run;
                        }
                    }
                }
            }

            let mut push_step = GitPushStep { status: GitPushStepStatus::SkippedNotRequested, branch: None, upstream_branch: None, set_upstream: None };
            if wants_push {
                yield Ok(phase_started(GitActionProgressPhase::Push, "Pushing...".into()));
                phase = Some(GitActionProgressPhase::Push);
                let branch = current_branch.as_deref().unwrap_or_default();
                match push_branch(&cwd, branch).await {
                    Ok(p) => push_step = p,
                    Err(e) => { failure = e.into(); break 'run; }
                }
            }

            let mut pr_step = GitPrStep { status: GitPrStepStatus::SkippedNotRequested, url: None, number: None, base_branch: None, head_branch: None, title: None };
            if wants_pr {
                yield Ok(phase_started(GitActionProgressPhase::Pr, format!("Preparing {short_label}...")));
                phase = Some(GitActionProgressPhase::Pr);
                match run_pr_step(&cwd, PrStep { branch: current_branch.as_deref().unwrap_or_default(), sheet: input.pull_request.as_ref(), thread: &thread }).await {
                    Ok((made, ctx)) => {
                        if let (Some(orchestrator), Some(thread_id)) = (orchestrator.as_deref(), input.thread_id.as_deref()) {
                            link_to_thread(orchestrator, thread_id, &ctx, &made).await;
                        }
                        pr_step = made;
                    }
                    Err(e) => { failure = e; break 'run; }
                }
            }

            let on_default = match (current_branch, default_branch(&cwd).await) {
                (Some(b), Some(d)) => b == d,
                (Some(b), None) => b == "main" || b == "master",
                _ => false,
            };
            let mut toast = completion_toast(&action, &commit_step, &push_step, &pr_step, short_label, on_default);
            if index_unsaved { toast.description = Some(INDEX_UNSAVED.into()); }
            let result = GitRunStackedActionResult { action: action.clone(), branch: branch_step, commit: commit_step, push: push_step, pr: pr_step, toast };
            yield Ok(GitActionProgressEvent::ActionFinished(Box::new(GitActionFinished { action_id: input.action_id.clone(), cwd, action, result })));
            return;
        }
        let message = failure.detail().unwrap_or("The action failed.").to_owned();
        yield Ok(GitActionProgressEvent::ActionFailed(GitActionFailed { action_id: input.action_id.clone(), cwd, action, phase, message }));
        yield Err(failure);
    }
    .boxed()
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary("git.resolvePullRequest", |_, input: ResolveInput| {
        resolve_pull_request(input)
    })
    .unary(
        "git.preparePullRequestThread",
        |ctx: Arc<ConnCtx>, input: PrepareInput| {
            prepare_pull_request_thread(ctx.state.clone(), input)
        },
    )
    .unary(
        "git.trustFolder",
        |ctx: Arc<ConnCtx>, input: TrustInput| async move {
            crate::folder_trust::trust(ctx.state.store.db(), &input.cwd)
                .await
                .map_err(|e| manager_error("trustFolder", &input.cwd, e.to_string()))?;
            let untrusted = crate::folder_trust::untrusted(ctx.state.store.db(), &input.cwd).await;
            Ok::<_, Failure>(TrustAnswer { untrusted })
        },
    )
    .unary(
        "git.generateCommitMessage",
        |ctx: Arc<ConnCtx>, input: GitGenerateCommitMessageInput| async move {
            commit_draft::generate(&ctx.state, input).await
        },
    )
    .unary(
        "git.preparePullRequest",
        |ctx: Arc<ConnCtx>, input: PullRequestPrepareInput| async move {
            prepare_pull_request(&ctx.state.orchestrator, input).await
        },
    )
    .stream(
        "git.runStackedAction",
        |ctx: Arc<ConnCtx>, input: StackedInput| {
            run_stacked_action(Some(ctx.state.orchestrator.clone()), input)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writing_rules_are_read_from_the_settings_record() {
        let of = |style: Value| -> ServerSettings {
            serde_json::from_value(json!({ "sourceControlWritingStyle": style })).unwrap()
        };
        let templates = |settings: &ServerSettings| {
            writing_style(settings).and_then(|style| style.follow_change_request_templates)
                != Some(false)
        };
        let custom = of(
            json!({ "mode": "custom", "customInstructions": "Use emoji", "followChangeRequestTemplates": false }),
        );
        assert_eq!(
            (writing_instructions(&custom).as_deref(), templates(&custom)),
            (Some("Use emoji"), false)
        );
        // Instructions count only in the custom mode, and only when they say something.
        assert_eq!(
            writing_instructions(&of(
                json!({ "mode": "repo_conventions", "customInstructions": "Use emoji" })
            )),
            None
        );
        assert_eq!(
            writing_instructions(&of(json!({ "mode": "custom", "customInstructions": "  " }))),
            None
        );
        assert_eq!(writing_instructions(&of(json!({ "mode": "custom" }))), None);
        // The instructions alone, as older servers stored them, and no setting at all: the defaults.
        for settings in [of(json!("Use emoji")), ServerSettings::default()] {
            assert_eq!(
                (writing_instructions(&settings), templates(&settings)),
                (None, true)
            );
        }
    }

    #[test]
    fn the_line_that_closes_an_issue_says_where_the_issue_is() {
        use domovoi_model::typed::{ThreadIssueKey, ThreadIssueLinkSource, ThreadIssueRole};
        let issue =
            |tracker: &str, host: &str, scope: &str, key: &str, display: &str| ThreadIssueLink {
                key: ThreadIssueKey {
                    tracker: tracker.into(),
                    host: host.into(),
                    scope: scope.into(),
                    key: key.into(),
                },
                project_id: "p".into(),
                url: format!("https://{host}/{scope}/issues/{key}"),
                source: ThreadIssueLinkSource::Manual,
                linked_at: "t".into(),
                display_key: display.into(),
                title: "A bug".into(),
                role: Some(ThreadIssueRole::Focus),
            };
        let line =
            |issue: &ThreadIssueLink| closing_reference(issue, "github.com", "acme/app").reference;
        assert_eq!(
            line(&issue("github", "GitHub.com", "Acme/App", "12", "#12")),
            "Closes #12"
        );
        assert_eq!(
            line(&issue("github", "github.com", "acme/upstream", "12", "#12")),
            "Closes acme/upstream#12",
            "a fork's issue lives upstream"
        );
        assert_eq!(
            line(&issue("linear", "linear.app", "ENG", "ENG-4", "ENG-4")),
            "Fixes ENG-4"
        );
        assert_eq!(
            line(&issue("gitlab", "gitlab.com", "g/p", "3", "#3")),
            "Closes https://gitlab.com/g/p/issues/3",
            "another host is cited"
        );
        assert_eq!(
            closing_reference(
                &issue("gitlab", "gitlab.com", "g/p", "3", "#3"),
                "gitlab.com",
                "g/p"
            )
            .reference,
            "Closes #3"
        );
    }

    #[test]
    fn closing_lines_end_a_body_once() {
        let closing = |lines: &[&str]| -> Vec<PullRequestClosingRef> {
            lines
                .iter()
                .map(|line| PullRequestClosingRef {
                    display_key: "#1".into(),
                    reference: (*line).to_owned(),
                    url: "u".into(),
                })
                .collect()
        };
        assert_eq!(
            with_closing("## Summary\n- x\n", &closing(&["Closes #12"])),
            "## Summary\n- x\n\nCloses #12"
        );
        assert_eq!(
            with_closing("", &closing(&["Closes #12", "Fixes ENG-4"])),
            "Closes #12\nFixes ENG-4"
        );
        assert_eq!(
            with_closing("Done.\n\ncloses #12", &closing(&["Closes #12"])),
            "Done.\n\ncloses #12",
            "the model wrote it anyway"
        );
        assert_eq!(with_closing("  Done.  ", &[]), "Done.");
    }

    #[test]
    fn a_gitlab_named_host_is_a_gitlab() {
        assert_eq!(provider_kind("gitlab.example.com"), "gitlab");
        assert_eq!(provider_kind("github.com"), "github");
        assert_eq!(provider_kind("git.example.com"), "unknown");
    }

    #[test]
    fn sanitizes_branch_names() {
        assert_eq!(
            sanitize_branch_fragment("  Fix the 'Login' bug!  "),
            "fix-the-login-bug"
        );
        assert_eq!(sanitize_branch_fragment("..."), "update");
        assert_eq!(sanitize_feature_branch("Add tests"), "feature/add-tests");
        assert_eq!(
            resolve_feature_branch(&["feature/add-tests".into()], "feature/add-tests"),
            "feature/add-tests-2"
        );
        assert_eq!(normalize_reference(" #42 "), "42");
        assert_eq!(
            normalize_reference("https://github.com/o/r/pull/1"),
            "https://github.com/o/r/pull/1"
        );
    }

    #[test]
    fn names_cross_repository_worktree_branches() {
        assert_eq!(worktree_local_branch(5, "main", false, &[]), "main");
        assert_eq!(
            worktree_local_branch(5, "fix/x", true, &[]),
            "domovoi/pr-5/fix/x"
        );
        assert_eq!(
            worktree_local_branch(5, "x", true, &["domovoi".into()]),
            "domovoi-pr-5-x"
        );
    }

    #[test]
    fn parses_commit_messages() {
        assert_eq!(
            parse_commit_message("Subject\r\n\r\nBody line"),
            Some(("Subject".into(), "Body line".into()))
        );
        assert_eq!(parse_commit_message("  \n"), None);
    }

    #[test]
    fn failures_are_written_as_tagged_errors() {
        assert_eq!(
            json!(manager_error(
                "runStackedAction",
                "/repo",
                "Cannot push from detached HEAD."
            )),
            json!({ "_tag": "GitManagerError", "operation": "runStackedAction", "cwd": "/repo", "detail": "Cannot push from detached HEAD." })
        );
        assert_eq!(
            json!(provider_error(
                "unknown",
                "detectProvider",
                "/repo",
                None,
                "Failed to detect source control provider."
            )),
            json!({ "_tag": "SourceControlProviderError", "provider": "unknown", "operation": "detectProvider", "cwd": "/repo", "detail": "Failed to detect source control provider." })
        );
        assert_eq!(
            json!(provider_error(
                "github",
                "getChangeRequest",
                "/repo",
                Some("7"),
                "not found"
            )),
            json!({ "_tag": "SourceControlProviderError", "provider": "github", "operation": "getChangeRequest", "cwd": "/repo", "detail": "not found", "reference": "7" })
        );
        let fetch = command_error(
            "GitManager.preparePullRequestThread.fetch",
            "/repo",
            &["fetch", "--", "origin", "refs/pull/7/head:refs/heads/x"],
            "fatal: couldn't find remote ref",
            Some(128),
        );
        let fetch_json = json!({ "_tag": "GitCommandError", "operation": "GitManager.preparePullRequestThread.fetch", "command": "git fetch", "cwd": "/repo",
            "detail": "fatal: couldn't find remote ref", "argumentCount": 4, "exitCode": 128 });
        assert_eq!(json!(Failure::from(fetch.clone())), fetch_json);
        let materialization = |head_repository: Option<&str>| Failure::Materialization {
            cwd: "/repo".into(),
            pull_request_number: 7,
            head_repository: head_repository.map(str::to_owned),
            head_branch: "fix".into(),
            local_branch: "domovoi/pr-7/fix".into(),
            cause: Box::new(fetch.clone()),
        };
        assert_eq!(
            json!(materialization(None)),
            json!({ "_tag": "GitPullRequestMaterializationError", "cwd": "/repo", "pullRequestNumber": 7, "headRepository": null, "headBranch": "fix",
                "localBranch": "domovoi/pr-7/fix", "cause": fetch_json })
        );
        assert_eq!(
            json!(materialization(Some("forker/widgets")))["headRepository"],
            "forker/widgets"
        );
        assert_eq!(
            json!(command_error(
                "GitVcsDriver.pushCurrentBranch",
                "/repo",
                &["push"],
                "Cannot push from detached HEAD.",
                None
            )),
            json!({ "_tag": "GitCommandError", "operation": "GitVcsDriver.pushCurrentBranch", "command": "git push", "cwd": "/repo", "detail": "Cannot push from detached HEAD.", "argumentCount": 1 })
        );
        let unwritten = Failure::from(crate::text_gen::error(
            "generateCommitMessage",
            "The model returned no subject.",
        ));
        assert_eq!(
            json!(unwritten),
            json!({ "_tag": "TextGenerationError", "operation": "generateCommitMessage", "detail": "The model returned no subject." })
        );
        assert_eq!(
            (unwritten.detail(), materialization(None).detail()),
            (Some("The model returned no subject."), None)
        );
    }

    #[test]
    fn a_pull_request_is_read_from_what_gh_says() {
        let pr = ViewedPullRequest::of(
            &json!({ "number": 8, "title": "Eight", "url": "https://github.com/o/r/pull/8", "baseRefName": "main", "headRefName": "Fix/Thing",
            "state": "OPEN", "mergedAt": "2024-02-03T04:05:06Z", "headRefOid": "abc", "isCrossRepository": true, "headRepositoryOwner": { "login": "forker" }, "headRepository": { "name": "r" } }),
        );
        assert_eq!(
            json!(pr.resolved),
            json!({ "number": 8, "title": "Eight", "url": "https://github.com/o/r/pull/8", "baseBranch": "main", "headBranch": "Fix/Thing", "state": "merged" })
        );
        assert_eq!(
            (
                pr.number,
                pr.head_branch.as_str(),
                pr.head_sha.as_deref(),
                pr.cross_repository,
                pr.head_repository.as_deref()
            ),
            (8, "Fix/Thing", Some("abc"), true, Some("forker/r"))
        );
        let bare = ViewedPullRequest::of(&json!({ "number": 9 }));
        assert_eq!(
            json!(bare.resolved),
            json!({ "number": 9, "title": "", "url": "", "baseBranch": "", "headBranch": "", "state": "open" })
        );
        assert_eq!(
            (bare.head_sha, bare.cross_repository, bare.head_repository),
            (None, false, None)
        );
    }

    #[test]
    fn builds_completion_toasts() {
        let commit = GitCommitStep {
            status: GitCommitStepStatus::Created,
            commit_sha: Some("abcdef1234".into()),
            subject: Some("Add x".into()),
        };
        let not_pushed = GitPushStep {
            status: GitPushStepStatus::SkippedNotRequested,
            branch: None,
            upstream_branch: None,
            set_upstream: None,
        };
        let no_pr = GitPrStep {
            status: GitPrStepStatus::SkippedNotRequested,
            url: None,
            number: None,
            base_branch: None,
            head_branch: None,
            title: None,
        };
        let t = completion_toast(
            &GitStackedAction::Commit,
            &commit,
            &not_pushed,
            &no_pr,
            "PR",
            false,
        );
        assert_eq!(
            json!(t),
            json!({ "title": "Committed abcdef1", "description": "Add x", "cta": { "kind": "run_action", "label": "Push", "action": { "kind": "push" } } })
        );
        let pushed = GitPushStep {
            status: GitPushStepStatus::Pushed,
            branch: Some("feat".into()),
            upstream_branch: Some("origin/feat".into()),
            set_upstream: None,
        };
        let t = completion_toast(
            &GitStackedAction::CommitPush,
            &commit,
            &pushed,
            &no_pr,
            "PR",
            false,
        );
        assert_eq!(
            json!(t),
            json!({ "title": "Pushed abcdef1 to origin/feat", "description": "Add x", "cta": { "kind": "run_action", "label": "Create PR", "action": { "kind": "create_pr" } } })
        );
        let t = completion_toast(
            &GitStackedAction::CommitPush,
            &commit,
            &pushed,
            &no_pr,
            "PR",
            true,
        );
        assert_eq!(
            json!(t.cta),
            json!({ "kind": "none" }),
            "nothing to open from the default branch"
        );
        let pr = GitPrStep {
            status: GitPrStepStatus::Created,
            url: Some("https://github.com/o/r/pull/3".into()),
            number: Some(3),
            base_branch: None,
            head_branch: None,
            title: Some("Three".into()),
        };
        let t = completion_toast(
            &GitStackedAction::CommitPushPr,
            &commit,
            &pushed,
            &pr,
            "PR",
            false,
        );
        assert_eq!(
            json!(t),
            json!({ "title": "Created PR #3", "description": "Three", "cta": { "kind": "open_pr", "label": "View PR", "url": "https://github.com/o/r/pull/3" } })
        );
        let nothing = GitCommitStep {
            status: GitCommitStepStatus::SkippedNoChanges,
            commit_sha: None,
            subject: None,
        };
        assert_eq!(
            json!(completion_toast(
                &GitStackedAction::Commit,
                &nothing,
                &not_pushed,
                &no_pr,
                "PR",
                false
            )),
            json!({ "title": "Done", "cta": { "kind": "none" } })
        );
    }

    fn temp_repo(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-gw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "t"],
            &["config", "user.email", "t@t"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&dir)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        dir
    }

    /// The events of a git action as JSON, and the failure it ended with.
    async fn collect(input: StackedInput) -> (Vec<Value>, Option<Value>) {
        let items: Vec<Result<GitActionProgressEvent, Failure>> =
            run_stacked_action(None, input).collect().await;
        let mut events = vec![];
        let mut failure = None;
        for item in items {
            match item {
                Ok(event) => events.push(json!(event)),
                Err(e) => failure = Some(json!(e)),
            }
        }
        (events, failure)
    }

    fn stacked(cwd: &std::path::Path, action: &str, message: Option<&str>) -> StackedInput {
        StackedInput {
            action_id: "a".into(),
            cwd: cwd.to_string_lossy().into_owned(),
            action: action.into(),
            commit_message: message.map(str::to_owned),
            commit_subject: None,
            commit_description: None,
            feature_branch: None,
            file_paths: None,
            thread_id: None,
            pull_request: None,
        }
    }

    #[tokio::test]
    async fn commits_then_fails_to_push_without_a_remote() {
        let dir = temp_repo("push");
        let (events, failure) = collect(stacked(&dir, "commit_push", Some("Add a\n\nBody"))).await;
        let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            [
                "action_started",
                "phase_started",
                "phase_started",
                "action_failed"
            ]
        );
        let cwd = dir.to_string_lossy();
        assert_eq!(
            events[0],
            json!({ "actionId": "a", "cwd": cwd, "action": "commit_push", "kind": "action_started", "phases": ["commit", "push"] })
        );
        assert_eq!(
            events[1],
            json!({ "actionId": "a", "cwd": cwd, "action": "commit_push", "kind": "phase_started", "phase": "commit", "label": "Committing..." })
        );
        assert_eq!(
            events[3],
            json!({ "actionId": "a", "cwd": cwd, "action": "commit_push", "kind": "action_failed", "phase": "push",
                "message": "Cannot push because no git remote is configured for this repository." })
        );
        let err = failure.unwrap();
        assert_eq!(err["_tag"], "GitCommandError");
        assert_eq!(
            err["detail"],
            "Cannot push because no git remote is configured for this repository."
        );
        let log = std::process::Command::new("git")
            .args(["log", "--format=%s%n%b", "-1"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "Add a\nBody");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_reviewed_file_name_is_literal_when_staged_and_committed() {
        let dir = temp_repo("literal");
        let cwd = dir.to_string_lossy();
        let (_, initial_failure) = collect(stacked(&dir, "commit", Some("Initial"))).await;
        assert!(initial_failure.is_none());

        std::fs::write(dir.join("notes[1].txt"), "selected\n").unwrap();
        std::fs::write(dir.join("notes1.txt"), "unselected\n").unwrap();
        let (_, failure) = collect(StackedInput {
            file_paths: Some(vec!["notes[1].txt".into()]),
            ..stacked(&dir, "commit", Some("Add notes"))
        })
        .await;
        assert!(failure.is_none(), "{failure:?}");
        assert_eq!(
            git(&cwd, &["show", "--format=", "--name-only", "HEAD"])
                .await
                .stdout
                .trim(),
            "notes[1].txt"
        );
        assert_eq!(
            git(&cwd, &["status", "--porcelain"]).await.stdout.trim(),
            "?? notes1.txt"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_commit_takes_its_message_from_the_caller() {
        let of = |fields: Value| {
            let mut input = json!({ "actionId": "a", "cwd": "/", "action": "commit" });
            for (key, value) in fields.as_object().unwrap() {
                input[key] = value.clone();
            }
            message_of(&serde_json::from_value(input).unwrap())
        };
        let message = |s: &str, d: &str| Ok((s.to_owned(), d.to_owned()));
        assert_eq!(of(json!({ "commitSubject": " Fix " })), message("Fix", ""));
        assert_eq!(
            of(
                json!({ "commitMessage": "Old\n\nText", "commitSubject": "New", "commitDescription": "\r\n  a\r\n\r\nb \r\n" })
            ),
            message("New", "  a\n\nb")
        );
        assert_eq!(
            of(json!({ "commitMessage": "Old\n\nText" })),
            message("Old", "Text")
        );
        assert_eq!(
            of(json!({ "commitMessage": "Old", "commitDescription": "x" })),
            message("Old", "")
        );
        for refused in [
            json!({}),
            json!({ "commitMessage": " \n " }),
            json!({ "commitMessage": "Old", "commitSubject": " " }),
            json!({ "commitSubject": "a\nb" }),
        ] {
            assert!(of(refused.clone()).is_err(), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_description_keeps_its_headings() {
        let dir = temp_repo("headings");
        let cwd = dir.to_string_lossy().into_owned();
        git(&cwd, &["config", "commit.cleanup", "strip"]).await;
        let (_, failure) = collect(StackedInput {
            commit_subject: Some("Subject".into()),
            commit_description: Some("# Why\n\n- a\n  - b".into()),
            ..stacked(&dir, "commit", None)
        })
        .await;
        assert!(failure.is_none(), "{failure:?}");
        let log = git(&cwd, &["log", "-1", "--format=%B"]).await.stdout;
        assert_eq!(log.trim(), "Subject\n\n# Why\n\n- a\n  - b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn commit_reports_created_and_no_changes() {
        let dir = temp_repo("commit");
        let (events, failure) = collect(stacked(&dir, "commit", Some("First"))).await;
        assert!(failure.is_none());
        let finished = events.last().unwrap();
        assert_eq!(finished["kind"], "action_finished");
        let result = &finished["result"];
        assert_eq!(result["commit"]["status"], "created");
        assert_eq!(result["commit"]["subject"], "First");
        assert_eq!(result["toast"]["cta"]["kind"], "run_action");
        assert_eq!(
            (
                &result["action"],
                &result["branch"],
                &result["push"],
                &result["pr"]
            ),
            (
                &json!("commit"),
                &json!({ "status": "skipped_not_requested" }),
                &json!({ "status": "skipped_not_requested" }),
                &json!({ "status": "skipped_not_requested" })
            )
        );
        let (again, _) = collect(stacked(&dir, "commit", Some("Second"))).await;
        assert_eq!(
            again.last().unwrap()["result"]["commit"],
            json!({ "status": "skipped_no_changes" })
        );
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        let (_, unwritten) = collect(stacked(&dir, "commit", None)).await;
        let unwritten = unwritten.unwrap();
        assert_eq!(
            (&unwritten["_tag"], &unwritten["detail"]),
            (
                &json!("GitManagerError"),
                &json!("A commit needs a subject.")
            )
        );
        let (feature, _) = collect(StackedInput {
            feature_branch: Some(true),
            ..stacked(&dir, "commit", Some("Two"))
        })
        .await;
        let result = &feature.last().unwrap()["result"];
        assert_eq!(
            result["branch"],
            json!({ "status": "created", "name": "feature/two" })
        );
        let (refused, failure) = collect(StackedInput {
            feature_branch: Some(true),
            ..stacked(&dir, "push", None)
        })
        .await;
        assert_eq!(refused[0]["kind"], "action_failed");
        assert_eq!(refused[0]["phase"], json!(null));
        assert_eq!(failure.unwrap()["_tag"], "GitManagerError");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn run_git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// A repository whose `a.txt` is committed on `main`, with a branch
    /// `other` at the same commit, and an uncommitted edit.
    fn edited_repo(name: &str) -> std::path::PathBuf {
        let dir = temp_repo(name);
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-qm", "Initial"]);
        run_git(&dir, &["branch", "other"]);
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        dir
    }

    /// A bare repository `dir` pushes to as `origin`.
    fn add_remote(dir: &std::path::Path) -> std::path::PathBuf {
        let remote = dir.with_extension("remote");
        let _ = std::fs::remove_dir_all(&remote);
        run_git(dir, &["init", "-q", "--bare", &remote.to_string_lossy()]);
        run_git(dir, &["remote", "add", "origin", &remote.to_string_lossy()]);
        remote
    }

    /// Writes a hook that runs `script`.
    #[cfg(unix)]
    fn hook(dir: &std::path::Path, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(".git/hooks").join(name);
        let hooks = path.parent().unwrap();
        std::fs::create_dir_all(hooks).unwrap();
        // The machine's own `core.hooksPath` would hide it.
        run_git(dir, &["config", "core.hooksPath", &hooks.to_string_lossy()]);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// [`collect`], with `at_phase` run once the action says it starts `phase`.
    async fn collect_with(
        input: StackedInput,
        phase: &str,
        at_phase: impl Fn(),
    ) -> (Vec<Value>, Option<Value>) {
        let mut items = run_stacked_action(None, input);
        let (mut events, mut failure) = (vec![], None);
        while let Some(item) = items.next().await {
            match item {
                Ok(event) => {
                    let event = json!(event);
                    if event["kind"] == "phase_started" && event["phase"] == phase {
                        at_phase();
                    }
                    events.push(event);
                }
                Err(e) => failure = Some(json!(e)),
            }
        }
        (events, failure)
    }

    #[tokio::test]
    async fn a_commit_stops_when_another_branch_is_checked_out_meanwhile() {
        let dir = edited_repo("moved-commit");
        let (_, failure) = collect_with(stacked(&dir, "commit", Some("Two")), "commit", || {
            run_git(&dir, &["switch", "-q", "other"]);
        })
        .await;
        let detail = failure.unwrap()["detail"].as_str().unwrap().to_owned();
        assert!(
            detail.contains("main is no longer checked out") && detail.contains("Nothing was"),
            "{detail}"
        );
        assert_eq!(
            run_git(&dir, &["log", "--format=%s", "other"]),
            "Initial",
            "nothing lands on the other branch"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_feature_branch_is_cut_from_the_branch_the_action_started_on() {
        let dir = edited_repo("moved-feature");
        let input = StackedInput {
            feature_branch: Some(true),
            ..stacked(&dir, "commit", Some("Two"))
        };
        let (_, failure) = collect_with(input, "branch", || {
            run_git(&dir, &["switch", "-q", "other"]);
        })
        .await;
        let detail = failure.unwrap()["detail"].as_str().unwrap().to_owned();
        assert!(detail.contains("main is no longer checked out"), "{detail}");
        assert_eq!(
            run_git(&dir, &["branch", "--format=%(refname:short)"]),
            "main\nother"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_push_sends_the_branch_the_action_started_on() {
        let dir = edited_repo("moved-push");
        let remote = add_remote(&dir);
        run_git(&dir, &["push", "-qu", "origin", "main", "other"]);
        let switch = || {
            run_git(&dir, &["switch", "-q", "other"]);
        };
        let input = || stacked(&dir, "commit_push", Some("Two"));
        let (events, failure) = collect_with(input(), "push", switch).await;
        assert!(failure.is_none(), "{failure:?}");
        let push = &events.last().unwrap()["result"]["push"];
        assert_eq!(
            (&push["status"], &push["branch"]),
            (&json!("pushed"), &json!("main"))
        );
        assert_eq!(
            run_git(&remote, &["log", "-1", "--format=%s", "main"]),
            "Two"
        );
        assert_eq!(
            run_git(&remote, &["log", "-1", "--format=%s", "other"]),
            "Initial"
        );

        // The same for a branch the remote does not have yet.
        run_git(&dir, &["switch", "-qc", "fresh"]);
        std::fs::write(dir.join("a.txt"), "three\n").unwrap();
        let (_, failure) =
            collect_with(stacked(&dir, "commit_push", Some("Three")), "push", switch).await;
        assert!(failure.is_none(), "{failure:?}");
        assert_eq!(
            run_git(&remote, &["log", "-1", "--format=%s", "fresh"]),
            "Three"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&remote);
    }

    /// `git switch -c x origin/main` makes `origin/main` the upstream of `x`.
    /// Like a plain `git push`, the action does not send `x` to `main`.
    #[tokio::test]
    async fn a_push_never_goes_to_an_upstream_of_another_name() {
        let dir = edited_repo("other-upstream");
        let remote = add_remote(&dir);
        run_git(&dir, &["push", "-qu", "origin", "main"]);
        run_git(&dir, &["switch", "-qc", "x", "origin/main"]);
        let (_, failure) = collect(stacked(&dir, "commit_push", Some("Two"))).await;
        assert!(failure.is_some());
        assert_eq!(
            run_git(&remote, &["log", "-1", "--format=%s", "main"]),
            "Initial"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&remote);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_rejected_commit_leaves_the_index_as_it_was() {
        let dir = edited_repo("rejected");
        std::fs::write(dir.join("staged.txt"), "mine\n").unwrap();
        run_git(&dir, &["add", "staged.txt"]);
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        hook(&dir, "pre-commit", "exit 1");
        let before = run_git(&dir, &["status", "--porcelain"]);
        for feature_branch in [None, Some(true)] {
            let (_, failure) = collect(StackedInput {
                feature_branch,
                ..stacked(&dir, "commit", Some("Two"))
            })
            .await;
            assert!(failure.is_some());
            assert_eq!(run_git(&dir, &["status", "--porcelain"]), before);
        }
        let _ = std::fs::remove_dir_all(&dir);

        // A repository nothing was ever staged in.
        let dir = temp_repo("rejected-first");
        hook(&dir, "pre-commit", "exit 1");
        let (_, failure) = collect(stacked(&dir, "commit", Some("First"))).await;
        assert!(failure.is_some());
        assert_eq!(run_git(&dir, &["status", "--porcelain"]), "?? a.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What somebody stages while the hooks run is theirs to keep.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_rejected_commit_keeps_what_was_staged_meanwhile() {
        let dir = edited_repo("staged-meanwhile");
        hook(
            &dir,
            "pre-commit",
            "echo late > late.txt; git add late.txt; exit 1",
        );
        let (_, failure) = collect(stacked(&dir, "commit", Some("Two"))).await;
        assert!(failure.is_some());
        assert!(run_git(&dir, &["status", "--porcelain"]).contains("A  late.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_commit_git_recorded_is_reported_as_made() {
        let dir = edited_repo("recorded");
        // Without its lock file Git cannot write the index after the commit.
        hook(&dir, "commit-msg", "rm -f .git/index.lock");
        let (events, failure) = collect(StackedInput {
            file_paths: Some(vec!["a.txt".into()]),
            ..stacked(&dir, "commit", Some("Two"))
        })
        .await;
        assert_eq!(run_git(&dir, &["log", "-1", "--format=%s"]), "Two");
        assert!(failure.is_none(), "{failure:?}");
        let result = &events.last().unwrap()["result"];
        assert_eq!(
            (&result["commit"]["status"], &result["commit"]["commitSha"]),
            (
                &json!("created"),
                &json!(run_git(&dir, &["rev-parse", "HEAD"]))
            )
        );
        let said = result["toast"]["description"].as_str().unwrap();
        assert!(said.contains("git status"), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_commit_a_hook_moved_to_another_branch_is_not_pushed() {
        let dir = edited_repo("hook-switch");
        let remote = add_remote(&dir);
        run_git(&dir, &["push", "-qu", "origin", "main", "other"]);
        hook(&dir, "pre-commit", "git symbolic-ref HEAD refs/heads/other");
        let (_, failure) = collect(stacked(&dir, "commit_push", Some("Two"))).await;
        let detail = failure.unwrap()["detail"].as_str().unwrap().to_owned();
        assert!(detail.contains("not on main"), "{detail}");
        assert_eq!(
            run_git(&remote, &["log", "-1", "--format=%s", "other"]),
            "Initial"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&remote);
    }
}
