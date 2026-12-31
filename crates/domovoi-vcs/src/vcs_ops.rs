//! Git write operations and review diffs:
//! refs, worktrees, init, pull, the merged status snapshot, diff previews and
//! diff file expansion. Failures carry t3code's `GitCommandError` shape.

#![expect(
    clippy::disallowed_types,
    reason = "a request field of any JSON type, inside its reader"
)]

use domovoi_model::typed::{
    ReviewDiffFileChange, ReviewDiffFileStat, ReviewDiffPreviewResult, ReviewDiffPreviewSource,
    ReviewDiffPreviewSourceKind, VcsCreateRefResult, VcsPullResult, VcsPullStatus, VcsStatus,
    VcsStatusRemote, VcsSwitchRefResult,
};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `<home>/worktrees`, set once at startup.
pub static WORKTREES_DIR: OnceLock<PathBuf> = OnceLock::new();

const REVIEW_DIFF_PATCH_MAX_OUTPUT_BYTES: usize = 120_000;
const REVIEW_DIFF_FILE_MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const REVIEW_UNTRACKED_MAX_FILES: usize = 5_000;
const REVIEW_DIFF_ARGS: [&str; 10] = [
    "-c",
    "diff.suppressBlankEmpty=false",
    "diff",
    "--find-renames",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// A git command that did not do its work, as t3code's `GitCommandError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[error("{detail}")]
#[serde(tag = "_tag", rename = "GitCommandError", rename_all = "camelCase")]
pub struct GitCommandError {
    /// The step that ran it, such as `GitVcsDriver.createRef`.
    pub operation: String,
    /// `git` and its subcommand.
    pub command: String,
    pub cwd: String,
    /// What git wrote to stderr, or why it was not run.
    pub detail: String,
    /// How many arguments git was given; said by the git workflow only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument_count: Option<usize>,
    /// Absent when git was not run or did not start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

pub fn command_error(
    operation: &str,
    command: &str,
    cwd: &str,
    detail: impl Into<String>,
    exit_code: Option<i32>,
) -> GitCommandError {
    GitCommandError {
        operation: operation.to_owned(),
        command: command.to_owned(),
        cwd: cwd.to_owned(),
        detail: detail.into(),
        argument_count: None,
        exit_code,
    }
}

/// Why `vcs.init` made no repository: t3code's `VcsProcessSpawnError` and `VcsProcessExitError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "_tag")]
pub enum InitFailure {
    /// `git init` was not run, or did not start.
    #[error("{cause}")]
    #[serde(rename = "VcsProcessSpawnError")]
    Spawn {
        operation: &'static str,
        command: &'static str,
        cwd: String,
        cause: String,
    },
    /// `git init` ran and failed.
    #[error("{detail}")]
    #[serde(rename = "VcsProcessExitError", rename_all = "camelCase")]
    Exit {
        operation: &'static str,
        command: &'static str,
        cwd: String,
        exit_code: i32,
        detail: String,
    },
}

/// Readers of request fields, as forgiving as the handlers were when they
/// read the payload as JSON: a field that is absent, or not of its type, is
/// as if it had not been sent.
pub mod sent {
    use serde::{Deserialize, Deserializer};
    use serde_json::Value;

    /// The text sent, or the empty text.
    pub fn text<'de, D: Deserializer<'de>>(sent: D) -> Result<String, D::Error> {
        Ok(Value::deserialize(sent)?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// The text sent, if text was sent.
    pub fn text_if_any<'de, D: Deserializer<'de>>(sent: D) -> Result<Option<String>, D::Error> {
        Ok(Value::deserialize(sent)?.as_str().map(str::to_owned))
    }

    /// Whether `true` itself was sent.
    pub fn is_true<'de, D: Deserializer<'de>>(sent: D) -> Result<bool, D::Error> {
        Ok(Value::deserialize(sent)? == true)
    }
}

async fn run_bytes(
    cwd: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::io::Result<(i32, Vec<u8>, String)> {
    let mut cmd = crate::process::git(cwd);
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = crate::process::output(cmd, crate::process::SLOW).await?;
    Ok((
        out.status.code().unwrap_or(-1),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

async fn run(cwd: &str, args: &[&str], env: &[(&str, &str)]) -> std::io::Result<Output> {
    let (code, stdout, stderr) = run_bytes(cwd, args, env).await?;
    Ok(Output {
        code,
        stdout: crate::util::decode_output(&stdout),
        stderr,
    })
}

/// Raw bytes read from a git revision or working tree file for image diff previews.
#[derive(Debug, PartialEq, Eq)]
pub enum RepoRevisionBytes {
    Bytes(Vec<u8>),
    Missing,
    TooLarge,
}

/// Where one side of an image diff should be loaded from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffImageTarget {
    Revision { spec: String, path: String },
    WorkingTree { root: String, path: String },
}

fn normalize_repo_rel_path(path: &str) -> Option<String> {
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    let normalized = path.replace('\\', "/");
    let p = Path::new(&normalized);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_)))
    {
        return None;
    }
    Some(normalized)
}

/// Reads a single blob from git (`<rev>:<path>`), checking its size via `cat-file -s`
/// before buffering its contents into memory.
pub async fn read_revision_bytes(
    cwd: &str,
    spec: &str,
    max_bytes: usize,
) -> Result<RepoRevisionBytes, String> {
    let (code, size_out, _) = run_bytes(cwd, &["cat-file", "-s", spec], &[])
        .await
        .map_err(|e| e.to_string())?;
    if code != 0 {
        return Ok(RepoRevisionBytes::Missing);
    }
    let size_text = std::str::from_utf8(&size_out).map_err(|e| e.to_string())?;
    let size: u64 = size_text.trim().parse().map_err(|e: std::num::ParseIntError| e.to_string())?;
    if size > max_bytes as u64 {
        return Ok(RepoRevisionBytes::TooLarge);
    }
    let (code, bytes, stderr) = run_bytes(cwd, &["cat-file", "-p", spec], &[])
        .await
        .map_err(|e| e.to_string())?;
    if code != 0 {
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("does not exist") || lower.contains("not a valid object") {
            return Ok(RepoRevisionBytes::Missing);
        }
        return Err(stderr.trim().to_owned());
    }
    if bytes.len() > max_bytes {
        return Ok(RepoRevisionBytes::TooLarge);
    }
    Ok(RepoRevisionBytes::Bytes(bytes))
}

/// Reads a working-tree file strictly contained inside `root`, bounded to `max_bytes`.
pub async fn read_working_tree_bytes(
    root: &str,
    rel_path: &str,
    max_bytes: usize,
) -> Result<RepoRevisionBytes, String> {
    let Some(clean_rel) = normalize_repo_rel_path(rel_path) else {
        return Err("Invalid relative file path.".into());
    };
    let root_owned = root.to_owned();
    tokio::task::spawn_blocking(move || -> Result<RepoRevisionBytes, String> {
        use std::io::Read;
        let canon_root = std::fs::canonicalize(&root_owned).map_err(|e| e.to_string())?;
        let candidate = canon_root.join(&clean_rel);
        let resolved = match std::fs::canonicalize(&candidate) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(RepoRevisionBytes::Missing);
            }
            Err(e) => return Err(e.to_string()),
        };
        if !resolved.starts_with(&canon_root) {
            return Err("Path resolves outside the repository.".into());
        }
        let meta = std::fs::metadata(&resolved).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Ok(RepoRevisionBytes::Missing);
        }
        if meta.len() > max_bytes as u64 {
            return Ok(RepoRevisionBytes::TooLarge);
        }
        let mut buf = Vec::with_capacity(meta.len() as usize);
        std::fs::File::open(&resolved)
            .map_err(|e| e.to_string())?
            .take(max_bytes as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        if buf.len() > max_bytes {
            return Ok(RepoRevisionBytes::TooLarge);
        }
        Ok(RepoRevisionBytes::Bytes(buf))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Resolves the `before` and `after` targets for `review.getDiffImages`, matching
/// `diff_preview`'s revision semantics (`working-tree`, `branch`, or `commit`).
pub async fn resolve_diff_image_targets(
    cwd: &str,
    source_kind: Option<&str>,
    base_ref: Option<&str>,
    commit_sha: Option<&str>,
    path: &str,
    previous_path: Option<&str>,
) -> Result<(String, Option<DiffImageTarget>, Option<DiffImageTarget>), String> {
    let Some(clean_path) = normalize_repo_rel_path(path) else {
        return Err("Invalid file path.".into());
    };
    let Some(root) = crate::vcs::toplevel(cwd).await else {
        return Ok((cwd.to_owned(), None, None));
    };
    let clean_prev = match previous_path {
        Some(prev) => normalize_repo_rel_path(prev),
        None if source_kind.unwrap_or("working-tree") == "working-tree" && commit_sha.is_none() => {
            let only = vec![format!(":(top,literal){clean_path}")];
            let index = review_index(&root, &only, Some(&clean_path)).await;
            renamed_from(&root, &clean_path, index.as_ref())
                .await
                .and_then(|p| normalize_repo_rel_path(&p))
        }
        None => None,
    };
    let before_path = clean_prev.unwrap_or_else(|| clean_path.clone());

    if let Some(sha) = commit_sha.filter(|s| !s.is_empty()) {
        let resolved = run(
            &root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{sha}^{{commit}}"),
            ],
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        if resolved.code != 0 {
            return Err("Selected commit is no longer available.".into());
        }
        let sha = resolved.stdout.trim().to_owned();
        let before = match run(
            &root,
            &["rev-parse", "--verify", "--quiet", &format!("{sha}^")],
            &[],
        )
        .await
        {
            Ok(o) if o.code == 0 => {
                let parent = o.stdout.trim().to_owned();
                Some(DiffImageTarget::Revision {
                    spec: format!("{parent}:{before_path}"),
                    path: before_path,
                })
            }
            _ => None,
        };
        let after = Some(DiffImageTarget::Revision {
            spec: format!("{sha}:{clean_path}"),
            path: clean_path,
        });
        return Ok((root, before, after));
    }

    if source_kind == Some("branch") {
        let (_, mb) = merge_base(&root, base_ref).await;
        let before = Some(DiffImageTarget::Revision {
            spec: format!("{mb}:{before_path}"),
            path: before_path,
        });
        let after = Some(DiffImageTarget::WorkingTree {
            root: root.clone(),
            path: clean_path,
        });
        return Ok((root, before, after));
    }

    let before = if crate::vcs::has_head(&root).await {
        Some(DiffImageTarget::Revision {
            spec: format!("HEAD:{before_path}"),
            path: before_path,
        })
    } else {
        None
    };
    let after = Some(DiffImageTarget::WorkingTree {
        root: root.clone(),
        path: clean_path,
    });
    Ok((root, before, after))
}

/// Runs git; a non-zero exit is a `GitCommandError` whose detail is git's stderr.
pub async fn git_ok(
    operation: &str,
    cwd: &str,
    args: &[&str],
    fallback: &str,
) -> Result<Output, GitCommandError> {
    let command = format!(
        "git {}",
        args.iter()
            .find(|a| !a.starts_with('-') && !a.contains('='))
            .unwrap_or(&"")
    );
    let out = run(cwd, args, &[])
        .await
        .map_err(|e| command_error(operation, &command, cwd, e.to_string(), None))?;
    if out.code != 0 {
        let stderr = out.stderr.trim();
        return Err(command_error(
            operation,
            &command,
            cwd,
            if stderr.is_empty() { fallback } else { stderr },
            Some(out.code),
        ));
    }
    Ok(out)
}

/// The top folder of the checkout `cwd` is in, as git names it.
pub async fn checkout_root(cwd: &str) -> Option<String> {
    crate::vcs::toplevel(cwd).await
}

async fn succeeds(cwd: &str, args: &[&str]) -> bool {
    run(cwd, args, &[]).await.is_ok_and(|o| o.code == 0)
}

/// `refuseOptionLikeRefName`: ref names must not be read as options.
fn refuse_option_like(
    operation: &str,
    cwd: &str,
    name: Option<&str>,
) -> Result<(), GitCommandError> {
    match name {
        Some(n) if n.starts_with('-') => Err(command_error(
            operation,
            "git",
            cwd,
            format!("Refusing ref name that looks like an option: {n}"),
            None,
        )),
        _ => Ok(()),
    }
}

pub async fn create_ref(
    cwd: &str,
    ref_name: &str,
    switch: bool,
) -> Result<VcsCreateRefResult, GitCommandError> {
    refuse_option_like("GitVcsDriver.createRef", cwd, Some(ref_name))?;
    git_ok(
        "GitVcsDriver.createRef",
        cwd,
        &["branch", "--", ref_name],
        "git branch create failed",
    )
    .await?;
    if switch {
        switch_ref(cwd, ref_name).await?;
    }
    Ok(VcsCreateRefResult {
        ref_name: ref_name.to_owned(),
    })
}

/// `origin/feature` -> `feature`.
fn local_name_from_remote_ref(r: &str) -> Option<String> {
    r.split_once('/')
        .map(|(_, rest)| rest.to_owned())
        .filter(|s| !s.is_empty())
}

/// `switchRef`: local branches check out directly; a remote branch checks out
/// its tracking branch, creating one when none exists.
pub async fn switch_ref(cwd: &str, ref_name: &str) -> Result<VcsSwitchRefResult, GitCommandError> {
    let op = "GitVcsDriver.switchRef";
    refuse_option_like(op, cwd, Some(ref_name))?;
    let local = succeeds(
        cwd,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{ref_name}"),
        ],
    )
    .await;
    let remote = succeeds(
        cwd,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/remotes/{ref_name}"),
        ],
    )
    .await;
    let tracking = if remote && !local {
        run(
            cwd,
            &[
                "for-each-ref",
                "--format=%(refname:lstrip=2)\t%(upstream)",
                "refs/heads",
            ],
            &[],
        )
        .await
        .ok()
        .and_then(|o| {
            let want = format!("refs/remotes/{ref_name}");
            o.stdout.lines().find_map(|l| {
                l.split_once('\t')
                    .filter(|(_, up)| *up == want)
                    .map(|(b, _)| b.to_owned())
            })
        })
    } else {
        None
    };
    let candidate = local_name_from_remote_ref(ref_name);
    let candidate_exists = match (&candidate, remote && !local && tracking.is_none()) {
        (Some(c), true) => {
            succeeds(
                cwd,
                &[
                    "show-ref",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{c}"),
                ],
            )
            .await
        }
        _ => false,
    };
    let new_tracking = (!local && remote && tracking.is_none() && !candidate_exists)
        .then_some(candidate)
        .flatten();
    let target: Vec<String> = if local {
        vec!["checkout".into(), ref_name.into()]
    } else if let Some(b) = &new_tracking {
        vec!["checkout".into(), b.clone()]
    } else if remote && tracking.is_none() {
        vec!["checkout".into(), "--track".into(), ref_name.into()]
    } else if let Some(t) = &tracking {
        vec!["checkout".into(), t.clone()]
    } else {
        vec!["checkout".into(), ref_name.into()]
    };
    refuse_option_like(op, cwd, target.last().map(String::as_str))?;
    if let Some(b) = &new_tracking {
        let start = format!("refs/remotes/{ref_name}");
        git_ok(
            op,
            cwd,
            &["branch", "--no-track", "--", b, &start],
            "git branch create failed",
        )
        .await?;
        if let Err(e) = git_ok(
            op,
            cwd,
            &["branch", &format!("--set-upstream-to={start}"), "--", b],
            "git branch failed",
        )
        .await
        {
            let _ = run(
                cwd,
                &["update-ref", "-d", &format!("refs/heads/{b}"), &start],
                &[],
            )
            .await;
            return Err(e);
        }
    }
    let mut args: Vec<&str> = target.iter().map(String::as_str).collect();
    args.push("--");
    git_ok(op, cwd, &args, "git checkout failed").await?;
    let current = crate::vcs::current_branch(cwd).await;
    Ok(VcsSwitchRefResult { ref_name: current })
}

async fn git_common_dir(cwd: &str) -> String {
    if let Ok(dir) = crate::gix_repo::read(cwd, |r| Ok(crate::gix_repo::common_dir(r))).await {
        return crate::util::without_line_ending(&dir.to_string_lossy()).to_owned();
    }
    run(
        cwd,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        &[],
    )
    .await
    .ok()
    .filter(|o| o.code == 0)
    .map(|o| crate::util::without_line_ending(&o.stdout).to_owned())
    .unwrap_or_else(|| cwd.into())
}

/// The default worktree folder: `<worktrees>/<repo>/<branch prefix>-<hash>`.
async fn default_worktree_path(cwd: &str, branch: &str) -> PathBuf {
    let parent = WORKTREES_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| crate::util::home_dir().join(".domovoi").join("worktrees"));
    let repo = Path::new(cwd)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let identity = format!("{}\0{branch}", git_common_dir(cwd).await);
    let hash: String = Sha256::digest(identity.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut prefix = String::new();
    for c in branch.replace('/', "-").chars() {
        if prefix.len() + c.len_utf8() > 23 {
            break;
        }
        prefix.push(c);
    }
    let base = parent.join(repo).join(format!("{prefix}-{}", &hash[..16]));
    let mut path = base.clone();
    let mut suffix = 2;
    while path.exists() {
        path = PathBuf::from(format!("{}-{suffix}", base.display()));
        suffix += 1;
    }
    path
}

/// A worktree and the branch checked out in it (`VcsWorktree`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: String,
    pub ref_name: String,
}

/// `VcsCreateWorktreeResult`: the worktree made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatedWorktree {
    pub worktree: Worktree,
}

/// `createWorktree`: checks out `ref_name` (or a new branch from it) in a new folder.
pub async fn create_worktree(
    cwd: &str,
    ref_name: &str,
    new_ref_name: Option<&str>,
    path: Option<&str>,
) -> Result<CreatedWorktree, GitCommandError> {
    let op = "GitVcsDriver.createWorktree";
    refuse_option_like(op, cwd, Some(ref_name))?;
    refuse_option_like(op, cwd, new_ref_name)?;
    let target_branch = new_ref_name.unwrap_or(ref_name);
    let path = match path {
        Some(p) => PathBuf::from(p),
        None => default_worktree_path(cwd, target_branch).await,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| command_error(op, "git worktree add", cwd, e.to_string(), None))?;
    }
    if let Some(b) = new_ref_name {
        git_ok(op, cwd, &["branch", "--", b, ref_name], "git branch failed").await?;
    }
    let path_s = path.to_string_lossy().into_owned();
    let checkout = new_ref_name.unwrap_or(ref_name);
    if let Err(e) = git_ok(
        op,
        cwd,
        &["worktree", "add", "--", &path_s, checkout],
        "git worktree add failed",
    )
    .await
    {
        if let Some(b) = new_ref_name {
            let _ = run(cwd, &["branch", "-D", "--", b], &[]).await;
        }
        return Err(e);
    }
    crate::folder_trust::worktree_made(cwd, &path_s, checkout).await;
    Ok(CreatedWorktree {
        worktree: Worktree {
            path: path_s,
            ref_name: target_branch.to_owned(),
        },
    })
}

pub async fn remove_worktree(cwd: &str, path: &str, force: bool) -> Result<(), GitCommandError> {
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.extend(["--", path]);
    git_ok(
        "GitVcsDriver.removeWorktree",
        cwd,
        &args,
        "git worktree remove failed",
    )
    .await?;
    Ok(())
}

/// `vcs.init`: `VcsProcessExitError` / `VcsProcessSpawnError` on failure.
pub async fn init(cwd: &str, kind: Option<&str>) -> Result<(), InitFailure> {
    let (operation, command) = ("VcsProvisioning.initRepository", "git init");
    let spawn = |cause: String| InitFailure::Spawn {
        operation,
        command,
        cwd: cwd.to_owned(),
        cause,
    };
    if kind.is_some_and(|k| k == "jj") {
        return Err(spawn(
            "jj repositories are not supported by this server.".into(),
        ));
    }
    match run(cwd, &["init"], &[]).await {
        Ok(o) if o.code == 0 => Ok(()),
        Ok(o) => Err(InitFailure::Exit {
            operation,
            command,
            cwd: cwd.to_owned(),
            exit_code: o.code,
            detail: o.stderr.trim().to_owned(),
        }),
        Err(err) => Err(spawn(err.to_string())),
    }
}

/// `pullCurrentBranch`: fast-forward only, from the branch's upstream.
pub async fn pull(cwd: &str) -> Result<VcsPullResult, GitCommandError> {
    let op = "GitVcsDriver.pullCurrentBranch";
    let err = |detail: &str| command_error(op, "git pull", cwd, detail, None);
    let branch = run(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"], &[])
        .await
        .ok()
        .filter(|o| o.code == 0)
        .map(|o| o.stdout.trim().to_owned());
    let Some(branch) = branch else {
        return Err(err("Cannot pull from detached HEAD."));
    };
    let upstream = run(
        cwd,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        &[],
    )
    .await
    .ok()
    .filter(|o| o.code == 0)
    .map(|o| o.stdout.trim().to_owned());
    let Some(upstream) = upstream else {
        return Err(err(
            "Current branch has no upstream configured. Push with upstream first.",
        ));
    };
    let before = run(cwd, &["rev-parse", "HEAD"], &[])
        .await
        .map(|o| o.stdout.trim().to_owned())
        .unwrap_or_default();
    git_ok(op, cwd, &["pull", "--ff-only"], "git pull failed").await?;
    let after = run(cwd, &["rev-parse", "HEAD"], &[])
        .await
        .map(|o| o.stdout.trim().to_owned())
        .unwrap_or_default();
    let status = if before == after {
        VcsPullStatus::SkippedUpToDate
    } else {
        VcsPullStatus::Pulled
    };
    Ok(VcsPullResult {
        status,
        ref_name: branch,
        upstream_ref: Some(upstream),
    })
}

/// `vcs.refreshStatus`: the local and remote halves of the status stream,
/// merged into a `VcsStatusResult`. A folder that is no repository has no
/// upstream: it is neither ahead nor behind, and has no pull request.
pub async fn refresh_status(cwd: &str, local_only: bool) -> VcsStatus {
    let local = crate::vcs::local_status(cwd).await;
    let none = || VcsStatusRemote {
        has_upstream: false,
        ahead_count: 0,
        behind_count: 0,
        ahead_of_default_count: None,
        pr: None,
    };
    let remote = if local_only {
        none()
    } else {
        crate::vcs::remote_status(cwd).await.unwrap_or_else(none)
    };
    VcsStatus {
        is_repo: local.is_repo,
        source_control_provider: local.source_control_provider,
        has_primary_remote: local.has_primary_remote,
        is_default_ref: local.is_default_ref,
        ref_name: local.ref_name,
        has_working_tree_changes: local.has_working_tree_changes,
        working_tree: local.working_tree,
        branch_changes: local.branch_changes,
        has_upstream: remote.has_upstream,
        ahead_count: remote.ahead_count,
        behind_count: remote.behind_count,
        ahead_of_default_count: remote.ahead_of_default_count,
        pr: remote.pr,
        untrusted: local.untrusted,
    }
}

// ---- review ----

/// `parseReviewNumstat` for `--numstat -z` output (renames take two extra
/// fields). The `--raw` records git writes ahead of it say which files are on
/// one side only.
pub fn parse_numstat(stdout: &str) -> Vec<ReviewDiffFileStat> {
    let fields: Vec<&str> = stdout.split('\0').collect();
    let mut files = vec![];
    let mut changes = std::collections::HashMap::new();
    let mut i = 0;
    while i < fields.len() {
        let f = fields[i];
        if f.starts_with(':') {
            let status = f.rsplit(' ').next().unwrap_or_default();
            let path = fields.get(i + 1).copied().unwrap_or_default();
            match status.chars().next() {
                Some('A') => {
                    changes.insert(path, ReviewDiffFileChange::Added);
                }
                Some('D') => {
                    changes.insert(path, ReviewDiffFileChange::Deleted);
                }
                _ => {}
            }
            // A rename or copy names both paths.
            i += if status.starts_with(['R', 'C']) { 3 } else { 2 };
            continue;
        }
        let mut parts = f.splitn(3, '\t');
        let (Some(a), Some(d), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
            i += 1;
            continue;
        };
        let num = |s: &str| {
            if s == "-" {
                Some(0)
            } else {
                s.parse::<u64>().ok()
            }
        };
        let (Some(additions), Some(deletions)) = (num(a), num(d)) else {
            i += 1;
            continue;
        };
        let (path, previous) = if rest.is_empty() {
            let prev = fields.get(i + 1).copied().unwrap_or_default();
            let path = fields.get(i + 2).copied().unwrap_or_default();
            i += 2;
            (path, Some(prev))
        } else {
            (rest, None)
        };
        files.push(ReviewDiffFileStat {
            path: path.to_owned(),
            previous_path: previous.map(str::to_owned),
            additions: Number::from(additions),
            deletions: Number::from(deletions),
            change: changes.get(path).copied(),
        });
        i += 1;
    }
    files
}

/// The hash a client compares to tell whether a diff changed: of the JSON
/// text of `[diff, files]`.
fn diff_hash(diff: &str, files: &[ReviewDiffFileStat]) -> String {
    let mut hasher = Sha256::new();
    struct DigestWriter<'a>(&'a mut Sha256);
    impl std::io::Write for DigestWriter<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.update(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let _ = serde_json::to_writer(DigestWriter(&mut hasher), &(diff, files));
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn truncate_output(mut s: String, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s, false);
    }
    let mut cut = max;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    s.push_str("\n[truncated]\n");
    (s, true)
}

/// A temporary index where untracked files are intent-to-add, so `git diff`
/// shows them as new files.
struct ReviewIndex {
    path: PathBuf,
}

impl Drop for ReviewIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

async fn review_index(cwd: &str, path_args: &[String], only: Option<&str>) -> Option<ReviewIndex> {
    let mut args = vec!["ls-files", "--others", "--exclude-standard", "-z", "--"];
    args.extend(path_args.iter().map(String::as_str));
    let out = run(cwd, &args, &[]).await.ok().filter(|o| o.code == 0)?;
    let paths: Vec<&str> = out
        .stdout
        .split('\0')
        .filter(|p| !p.is_empty())
        .filter(|p| only.is_none_or(|o| *p == o || *p == format!("{o}/")))
        .collect();
    if paths.is_empty() || paths.len() > REVIEW_UNTRACKED_MAX_FILES {
        return None;
    }
    let index = run(
        cwd,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        &[],
    )
    .await
    .ok()
    .filter(|o| o.code == 0)?;
    let git_index = crate::util::without_line_ending(&index.stdout).to_owned();
    let tmp = tokio::task::spawn_blocking(move || {
        let tmp =
            std::env::temp_dir().join(format!("domovoi-review-index-{}", crate::util::new_uuid()));
        if std::fs::copy(&git_index, &tmp).is_err() {
            // An unborn repository has no index yet; start from an empty one.
            let _ = std::fs::remove_file(&tmp);
        }
        tmp
    })
    .await
    .ok()?;
    let tmp_s = tmp.to_string_lossy().into_owned();
    let review = ReviewIndex { path: tmp };
    // A sparse checkout refuses files outside of it, and then none is added.
    // Git before 2.34 has no `--sparse`: there the rule is turned off, which
    // a newer git's sparse index would not survive.
    for (config, sparse) in [
        (None, Some("--sparse")),
        (Some("core.sparseCheckout=false"), None),
    ] {
        let mut add: Vec<&str> = config.iter().flat_map(|config| ["-c", config]).collect();
        add.extend(["--literal-pathspecs", "add"]);
        add.extend(sparse);
        add.extend(["--intent-to-add", "--force", "--"]);
        add.extend(paths.iter().copied());
        match run(cwd, &add, &[("GIT_INDEX_FILE", &tmp_s)]).await {
            Ok(out) if out.code == 0 => return Some(review),
            // An option this git does not know.
            Ok(out) if out.code == 129 => {}
            _ => return None,
        }
    }
    None
}

async fn empty_tree(cwd: &str) -> String {
    run(cwd, &["hash-object", "-t", "tree", "/dev/null"], &[])
        .await
        .map(|o| o.stdout.trim().to_owned())
        .unwrap_or_else(|_| "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into())
}

/// The merge base with `explicit` (or the repository's default branch).
async fn merge_base(cwd: &str, explicit: Option<&str>) -> (Option<String>, String) {
    let base = match explicit {
        Some(b) => Some(b.to_owned()),
        None => crate::vcs::default_branch_for(cwd).await,
    };
    let Some(base) = base else {
        return (None, "HEAD".into());
    };
    let comparison = if !base.starts_with("refs/")
        && crate::vcs::ref_exists(cwd, &format!("refs/heads/{base}")).await
    {
        format!("refs/heads/{base}")
    } else {
        base.clone()
    };
    let named = comparison.clone();
    let read = crate::gix_repo::read(cwd, move |r| {
        use crate::gix_repo::{merge_base, resolve};
        let (Some(a), Some(b)) = (resolve(r, &named)?, resolve(r, "HEAD")?) else {
            return Ok(None);
        };
        merge_base(r, a, b)
    })
    .await;
    if let Ok(found) = read {
        return (Some(base), found.map_or("HEAD".into(), |id| id.to_string()));
    }
    match run(
        cwd,
        &["merge-base", "--end-of-options", &comparison, "HEAD"],
        &[],
    )
    .await
    {
        Ok(o) if o.code == 0 && !o.stdout.trim().is_empty() => {
            (Some(base), o.stdout.trim().to_owned())
        }
        _ => (Some(base), "HEAD".into()),
    }
}

async fn tracked_diff(
    cwd: &str,
    reference: &str,
    path_args: &[String],
    extra: &[&str],
    index: Option<&ReviewIndex>,
    patch_limit: usize,
    metadata_only: bool,
    context: Option<&str>,
) -> (String, bool, Vec<ReviewDiffFileStat>) {
    let env_owned = index.map(|i| i.path.to_string_lossy().into_owned());
    let env: Vec<(&str, &str)> = env_owned
        .as_deref()
        .map(|p| vec![("GIT_INDEX_FILE", p)])
        .unwrap_or_default();
    let mut base: Vec<&str> = REVIEW_DIFF_ARGS.to_vec();
    base.extend(extra);
    let stat_args = |r: &str| -> Vec<String> {
        let mut a: Vec<String> = base.iter().map(|s| s.to_string()).collect();
        a.extend(["--raw", "--numstat", "-z", r, "--"].map(String::from));
        a.extend(path_args.iter().cloned());
        a
    };
    let mut reference = reference.to_owned();
    let args = stat_args(&reference);
    let mut stat = run(
        cwd,
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        &env,
    )
    .await
    .ok();
    if stat.as_ref().is_some_and(|o| o.code != 0) && reference == "HEAD" {
        // Unborn HEAD: compare against the empty tree.
        reference = empty_tree(cwd).await;
        let args = stat_args(&reference);
        stat = run(
            cwd,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
            &env,
        )
        .await
        .ok();
    }
    let files = stat
        .filter(|o| o.code == 0)
        .map(|o| parse_numstat(&o.stdout))
        .unwrap_or_default();
    if metadata_only || files.is_empty() {
        return (String::new(), false, files);
    }
    let mut patch_args = base;
    // `-U` implies a patch, so only this call takes it.
    patch_args.extend(context);
    patch_args.extend(["--patch", &reference, "--"]);
    patch_args.extend(path_args.iter().map(String::as_str));
    let patch = run(cwd, &patch_args, &env)
        .await
        .map(|o| o.stdout)
        .unwrap_or_default();
    let (diff, truncated) = truncate_output(patch, patch_limit);
    (diff, truncated, files)
}

/// The one file a diff preview is asked for (`ReviewDiffPreviewInput.file`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffPreviewFile {
    #[serde(default, deserialize_with = "sent::text")]
    pub path: String,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    pub previous_path: Option<String>,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    pub source_kind: Option<String>,
}

/// A `file` that is not an object is as if none had been sent.
fn file_if_any<'de, D: serde::Deserializer<'de>>(
    sent: D,
) -> Result<Option<DiffPreviewFile>, D::Error> {
    let sent = Value::deserialize(sent)?;
    if !sent.is_object() {
        return Ok(None);
    }
    DiffPreviewFile::deserialize(sent)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// `ReviewDiffPreviewInput`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffPreviewInput {
    #[serde(default, deserialize_with = "sent::text")]
    pub cwd: String,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    pub base_ref: Option<String>,
    #[serde(default, deserialize_with = "sent::text_if_any")]
    pub commit_sha: Option<String>,
    #[serde(default, deserialize_with = "sent::is_true")]
    pub ignore_whitespace: bool,
    /// The one kind of source wanted.
    #[serde(default, deserialize_with = "sent::text_if_any")]
    pub source_kind: Option<String>,
    #[serde(default, deserialize_with = "sent::is_true")]
    pub tracked_only: bool,
    #[serde(default, deserialize_with = "sent::is_true")]
    pub metadata_only: bool,
    #[serde(default, deserialize_with = "file_if_any")]
    pub file: Option<DiffPreviewFile>,
    /// Every unchanged line of `file`, not only those around its changes.
    #[serde(default, deserialize_with = "sent::is_true")]
    pub full_context: bool,
}

/// The path a working-tree file was renamed from, when only its new path is
/// known. Read from the same comparison the preview uses, so both agree.
async fn renamed_from(root: &str, path: &str, index: Option<&ReviewIndex>) -> Option<String> {
    let index_path = index.map(|index| index.path.to_string_lossy().into_owned());
    let env: Vec<(&str, &str)> = index_path
        .as_deref()
        .map(|path| vec![("GIT_INDEX_FILE", path)])
        .unwrap_or_default();
    let out = run(root, &["diff", "--name-status", "-z", "-M", "HEAD"], &env)
        .await
        .ok()?;
    if out.code != 0 {
        return None;
    }
    let fields: Vec<&str> = out.stdout.split('\0').collect();
    let mut at = 0;
    while at < fields.len() {
        let status = fields[at];
        at += 1;
        if status.is_empty() {
            continue;
        }
        let renamed = status.starts_with('R') && fields.len() >= at + 2;
        if renamed {
            let (old, new) = (fields[at], fields[at + 1]);
            if new == path {
                return Some(old.to_owned());
            }
            at += 2;
        } else {
            at += 1;
        }
    }
    None
}

/// `review.getDiffPreview`: uncommitted changes and the branch range (or one commit).
pub async fn diff_preview(
    input: &DiffPreviewInput,
) -> Result<ReviewDiffPreviewResult, GitCommandError> {
    let cwd = input.cwd.as_str();
    let preview =
        |sources: Vec<ReviewDiffPreviewSource>, incomplete: Option<bool>| ReviewDiffPreviewResult {
            cwd: cwd.to_owned(),
            generated_at: crate::time_fmt::iso_now().into(),
            sources,
            incomplete,
        };
    let Some(root) = crate::vcs::toplevel(cwd).await else {
        return Ok(preview(vec![], None));
    };
    let file = input.file.as_ref();
    let file_source_kind = file
        .and_then(|f| f.source_kind.as_deref())
        .or(input.source_kind.as_deref());
    let resolve_rename = file.is_some_and(|f| {
        f.previous_path.is_none()
            && file_source_kind == Some("working-tree")
            && input.commit_sha.is_none()
    });
    // An unstaged rename's new path is untracked, which only the temporary
    // index can show to the comparison that detects the rename.
    let rename_index = match (resolve_rename, file) {
        (true, Some(f)) => {
            let only = vec![format!(":(top,literal){}", f.path)];
            review_index(&root, &only, Some(&f.path)).await
        }
        _ => None,
    };
    let previous_path = match file {
        Some(f) => match f.previous_path.clone() {
            Some(previous) => Some(previous),
            // A caller that only knows the new path still needs both sides in
            // the pathspec, or Git reports a rename as an addition.
            None if resolve_rename => renamed_from(&root, &f.path, rename_index.as_ref()).await,
            None => None,
        },
        None => None,
    };
    let path_args: Vec<String> = file
        .map(|f| {
            let mut v = vec![format!(":(top,literal){}", f.path)];
            if let Some(p) = &previous_path {
                v.push(format!(":(top,literal){p}"));
            }
            v
        })
        .unwrap_or_default();
    let patch_limit = if file.is_some() {
        REVIEW_DIFF_FILE_MAX_OUTPUT_BYTES
    } else {
        REVIEW_DIFF_PATCH_MAX_OUTPUT_BYTES
    };
    let ignore_ws: Vec<&str> = if input.ignore_whitespace {
        vec!["--ignore-all-space"]
    } else {
        vec![]
    };
    let context = (file.is_some() && input.full_context).then_some("-U1000000");
    let metadata_only = input.metadata_only && file.is_none();
    let patches_deferred = metadata_only.then_some(true);
    let commit_err = |d: &str| {
        command_error(
            "GitVcsDriver.getReviewDiffPreview.commit",
            "git",
            &root,
            d,
            None,
        )
    };

    if let Some(sha) = input.commit_sha.as_deref().or_else(|| {
        file.filter(|f| f.source_kind.as_deref() == Some("commit"))
            .and(Some(""))
    }) {
        if sha.is_empty() {
            return Err(commit_err("Selected commit request is invalid."));
        }
        let resolved = git_ok(
            "GitVcsDriver.getReviewDiffPreview.commit",
            &root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{sha}^{{commit}}"),
            ],
            "Selected commit is no longer available.",
        )
        .await?;
        let sha = resolved.stdout.trim().to_owned();
        let parent = match run(
            &root,
            &["rev-parse", "--verify", "--quiet", &format!("{sha}^")],
            &[],
        )
        .await
        {
            Ok(o) if o.code == 0 => o.stdout.trim().to_owned(),
            _ => empty_tree(&root).await,
        };
        let subject = run(&root, &["log", "-1", "--format=%s", &sha], &[])
            .await
            .map(|o| o.stdout.trim().to_owned())
            .unwrap_or_default();
        let mut args: Vec<&str> = REVIEW_DIFF_ARGS.to_vec();
        args.extend(&ignore_ws);
        let mut stat = args.clone();
        stat.extend(["--raw", "--numstat", "-z", &parent, &sha, "--"]);
        stat.extend(path_args.iter().map(String::as_str));
        let files = parse_numstat(
            &git_ok(
                "GitVcsDriver.getReviewDiffPreview.commitStat",
                &root,
                &stat,
                "git diff failed",
            )
            .await?
            .stdout,
        );
        let (diff, truncated) = if metadata_only {
            (String::new(), false)
        } else {
            let mut p = args.clone();
            p.extend(context);
            p.extend(["--patch", &parent, &sha, "--"]);
            p.extend(path_args.iter().map(String::as_str));
            truncate_output(
                git_ok(
                    "GitVcsDriver.getReviewDiffPreview.commitPatch",
                    &root,
                    &p,
                    "git diff failed",
                )
                .await?
                .stdout,
                patch_limit,
            )
        };
        let source = ReviewDiffPreviewSource {
            id: sha.clone(),
            kind: ReviewDiffPreviewSourceKind::Commit,
            title: format!("Commit {}", &sha[..7.min(sha.len())]),
            commit_subject: Some(subject).filter(|s| !s.is_empty()),
            base_ref: Some(parent),
            head_ref: Some(sha),
            diff_hash: diff_hash(&diff, &files),
            diff,
            truncated,
            patches_deferred,
            files: Some(files),
        };
        return Ok(preview(vec![source], None));
    }

    let source_kind = file
        .and_then(|f| f.source_kind.as_deref())
        .or(input.source_kind.as_deref());
    let want_working_tree = source_kind != Some("branch-range");
    let want_branch_range = source_kind != Some("working-tree");

    // Fast path: metadata-only listing needs no temp index copy or `git add --intent-to-add`.
    if metadata_only && !input.tracked_only && want_working_tree && !want_branch_range {
        let mut extra = ignore_ws.clone();
        extra.push("--minimal");
        let numstat_fut = tracked_diff(&root, "HEAD", &path_args, &extra, None, 0, true, None);
        let untracked_fut = run(
            &root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            &[],
        );
        let ((_, _, mut files), untracked_out) = tokio::join!(numstat_fut, untracked_fut);
        let mut truncated = false;
        if let Ok(out) = untracked_out
            && out.code == 0
        {
            let existing: std::collections::HashSet<String> =
                files.iter().map(|f| f.path.clone()).collect();
            let mut new_paths = out
                .stdout
                .split('\0')
                .filter(|p| !p.is_empty() && !existing.contains(*p));
            let untracked: Vec<String> = new_paths
                .by_ref()
                .take(REVIEW_UNTRACKED_MAX_FILES)
                .map(str::to_owned)
                .collect();
            truncated = new_paths.next().is_some();
            for (path, lines) in crate::vcs::count_untracked_batch(&root, untracked).await {
                files.push(ReviewDiffFileStat {
                    path,
                    previous_path: None,
                    additions: Number::from(lines),
                    deletions: Number::from(0u64),
                    change: Some(ReviewDiffFileChange::Added),
                });
            }
            files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        return Ok(preview(
            vec![ReviewDiffPreviewSource {
                id: ReviewDiffPreviewSourceKind::WorkingTree.as_str().to_owned(),
                kind: ReviewDiffPreviewSourceKind::WorkingTree,
                title: "Uncommitted".into(),
                commit_subject: None,
                base_ref: Some("HEAD".into()),
                head_ref: None,
                diff_hash: diff_hash("", &files),
                diff: String::new(),
                truncated,
                patches_deferred,
                files: Some(files),
            }],
            None,
        ));
    }

    // Fast path: single untracked file diff uses `git diff --no-index` (no temp index copy).
    if let Some(f) = file
        && want_working_tree
        && !want_branch_range
        && previous_path.is_none()
        && !input.tracked_only
    {
        let lit = format!(":(top,literal){}", f.path);
        let is_untracked = run(
            &root,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                &lit,
            ],
            &[],
        )
        .await
        .ok()
        .is_some_and(|o| o.code == 0 && o.stdout.split('\0').any(|p| p == f.path));
        if is_untracked {
            let mut args = vec![
                "diff",
                "--no-index",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
            ];
            args.extend(&ignore_ws);
            args.extend(context);
            args.extend(["--", "/dev/null", f.path.as_str()]);
            let patch_out = run(&root, &args, &[])
                .await
                .map(|o| o.stdout)
                .unwrap_or_default();
            let (diff, truncated) = truncate_output(patch_out, patch_limit);
            let lines = crate::vcs::count_untracked_batch(&root, vec![f.path.clone()])
                .await
                .into_iter()
                .next()
                .map(|(_, n)| n)
                .unwrap_or(0);
            let files = vec![ReviewDiffFileStat {
                path: f.path.clone(),
                previous_path: None,
                additions: Number::from(lines),
                deletions: Number::from(0u64),
                change: Some(ReviewDiffFileChange::Added),
            }];
            return Ok(preview(
                vec![ReviewDiffPreviewSource {
                    id: ReviewDiffPreviewSourceKind::WorkingTree.as_str().to_owned(),
                    kind: ReviewDiffPreviewSourceKind::WorkingTree,
                    title: "Uncommitted".into(),
                    commit_subject: None,
                    base_ref: Some("HEAD".into()),
                    head_ref: None,
                    diff_hash: diff_hash(&diff, &files),
                    diff,
                    truncated,
                    patches_deferred,
                    files: Some(files),
                }],
                None,
            ));
        }
    }

    // Reuse `rename_index` when already built instead of copying `.git/index` twice.
    let index = if input.tracked_only {
        None
    } else if rename_index.is_some() {
        rename_index
    } else {
        review_index(&root, &path_args, file.map(|f| f.path.as_str())).await
    };
    let (base_ref, mb) = if !want_branch_range {
        (input.base_ref.clone(), "HEAD".to_owned())
    } else {
        merge_base(&root, input.base_ref.as_deref()).await
    };
    let mut extra = ignore_ws.clone();
    extra.push("--minimal");
    let source =
        |kind: ReviewDiffPreviewSourceKind,
         title: String,
         base_ref: Option<String>,
         head_ref: Option<String>,
         (diff, truncated, files): (String, bool, Vec<ReviewDiffFileStat>)| {
            ReviewDiffPreviewSource {
                id: kind.as_str().to_owned(),
                kind,
                title,
                commit_subject: None,
                base_ref,
                head_ref,
                diff_hash: diff_hash(&diff, &files),
                diff,
                truncated,
                patches_deferred,
                files: Some(files),
            }
        };
    let mut sources = Vec::with_capacity(2);
    if want_working_tree && want_branch_range {
        let dirty = tracked_diff(
            &root,
            "HEAD",
            &path_args,
            &extra,
            index.as_ref(),
            patch_limit,
            metadata_only,
            context,
        )
        .await;
        let base = if mb == "HEAD" {
            dirty.clone()
        } else {
            tracked_diff(
                &root,
                &mb,
                &path_args,
                &extra,
                index.as_ref(),
                patch_limit,
                metadata_only,
                context,
            )
            .await
        };
        let branch = crate::vcs::current_branch(&root).await;
        sources.push(source(
            ReviewDiffPreviewSourceKind::WorkingTree,
            "Uncommitted".into(),
            Some("HEAD".into()),
            None,
            dirty,
        ));
        sources.push(source(
            ReviewDiffPreviewSourceKind::BranchRange,
            base_ref
                .as_ref()
                .map(|b| format!("Changes vs {b}"))
                .unwrap_or_else(|| "Changes".into()),
            base_ref,
            Some(branch.unwrap_or_else(|| "HEAD".into())),
            base,
        ));
    } else if want_working_tree {
        let dirty = tracked_diff(
            &root,
            "HEAD",
            &path_args,
            &extra,
            index.as_ref(),
            patch_limit,
            metadata_only,
            context,
        )
        .await;
        sources.push(source(
            ReviewDiffPreviewSourceKind::WorkingTree,
            "Uncommitted".into(),
            Some("HEAD".into()),
            None,
            dirty,
        ));
    } else {
        // Branch-range only: skip the unused HEAD diff completely!
        let (base, branch) = tokio::join!(
            tracked_diff(
                &root,
                &mb,
                &path_args,
                &extra,
                index.as_ref(),
                patch_limit,
                metadata_only,
                context,
            ),
            crate::vcs::current_branch(&root)
        );
        sources.push(source(
            ReviewDiffPreviewSourceKind::BranchRange,
            base_ref
                .as_ref()
                .map(|b| format!("Changes vs {b}"))
                .unwrap_or_else(|| "Changes".into()),
            base_ref,
            Some(branch.unwrap_or_else(|| "HEAD".into())),
            base,
        ));
    }
    if let Some(k) = input.source_kind.as_deref() {
        sources.retain(|s| s.kind.as_str() == k);
    }
    Ok(preview(sources, input.tracked_only.then_some(true)))
}

// ---- temporary worktree branches ----

/// The branch a new worktree starts on, until it is named: `domovoi/<8 hex>`.
pub fn temporary_branch_name() -> String {
    format!("domovoi/{}", &crate::util::new_uuid().replace('-', "")[..8])
}

/// A branch `a/b` cannot exist when a branch `a` does: flatten it to `a-b`.
pub async fn usable_branch_name(cwd: &str, branch: &str) -> String {
    let parts: Vec<&str> = branch.split('/').collect();
    for depth in 1..parts.len() {
        if crate::vcs::ref_exists(cwd, &format!("refs/heads/{}", parts[..depth].join("/"))).await {
            return branch.replace('/', "-");
        }
    }
    branch.to_owned()
}

/// Whether some remote has a branch called `name` that this checkout has seen.
async fn remote_branch_named(cwd: &str, name: &str) -> bool {
    let wanted = name.to_owned();
    if let Ok(found) = crate::gix_repo::read(cwd, move |r| {
        crate::gix_repo::has_remote_branch_named(r, &wanted)
    })
    .await
    {
        return found;
    }
    run(
        cwd,
        &[
            "for-each-ref",
            "--count=1",
            "--format=%(refname)",
            &format!("refs/remotes/*/{name}"),
        ],
        &[],
    )
    .await
    .is_ok_and(|o| !o.stdout.trim().is_empty())
}

/// `wanted`, or `wanted-2`, … when a branch of that name exists here or on a
/// remote this checkout has seen.
pub async fn free_branch_name(cwd: &str, wanted: &str) -> String {
    let base = usable_branch_name(cwd, wanted).await;
    let mut name = base.clone();
    for n in 2..50 {
        let local = crate::vcs::ref_exists(cwd, &format!("refs/heads/{name}")).await;
        let remote = remote_branch_named(cwd, &name).await;
        if !local && !remote {
            break;
        }
        name = format!("{base}-{n}");
    }
    name
}

// ---- where a new worktree starts ----

/// How long a new worktree waits for its remote before starting from what is here.
const ORIGIN_FETCH_LIMIT: std::time::Duration = std::time::Duration::from_secs(90);

/// Where a new worktree starts when it is to start from origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginBase {
    /// The remote's branch as just fetched: the commit to start from.
    Fetched { commit: String },
    /// Nothing to fetch: the base is not a local branch, or there is no remote.
    NotOnARemote,
    /// The local branch has commits its remote does not: the worktree keeps them.
    LocalAhead,
    /// The remote did not answer; the text is git's.
    Unreachable(String),
}

/// The local branch `base` names: `HEAD` is the branch checked out.
async fn local_base_branch(cwd: &str, base: &str) -> Option<String> {
    if base == "HEAD" {
        return crate::vcs::checked_out_branch(cwd).await;
    }
    crate::vcs::ref_exists(cwd, &format!("refs/heads/{base}"))
        .await
        .then(|| base.to_owned())
}

/// The branch a worktree cut from `base` is a change to: the local branch
/// `base` names, or the branch of a remote ref (`origin/main` is `main`).
pub async fn base_branch_name(cwd: &str, base: &str) -> Option<String> {
    if let Some(local) = local_base_branch(cwd, base).await {
        return Some(local);
    }
    let (remote, branch) = base.split_once('/')?;
    let remotes = crate::vcs::remote_names(cwd).await?;
    (remotes.iter().any(|name| name == remote)
        && crate::vcs::ref_exists(cwd, &format!("refs/remotes/{base}")).await)
        .then(|| branch.to_owned())
}

/// Whether `commit` has everything the revision `ancestor` has.
pub(crate) async fn holds_commit(cwd: &str, ancestor: &str, commit: &str) -> bool {
    let (a, b) = (ancestor.to_owned(), commit.to_owned());
    let read = crate::gix_repo::read(cwd, move |r| {
        match (
            crate::gix_repo::resolve(r, &a)?,
            crate::gix_repo::resolve(r, &b)?,
        ) {
            (Some(a), Some(b)) => crate::gix_repo::is_ancestor(r, a, b),
            _ => Ok(false),
        }
    })
    .await;
    if let Ok(held) = read {
        return held;
    }
    succeeds(cwd, &["merge-base", "--is-ancestor", ancestor, commit]).await
}

/// Fetches the remote's version of the branch `base` names and says where a
/// new worktree is to start. The remote's commit is taken only when it holds
/// everything the local branch does: a stale local branch starts fresh, and
/// one with commits of its own that were never pushed keeps them.
pub async fn origin_base(cwd: &str, base: &str) -> OriginBase {
    let Some(branch) = local_base_branch(cwd, base).await else {
        return OriginBase::NotOnARemote;
    };
    let configured = |key: String| async move {
        crate::vcs::config_value(cwd, &key)
            .await
            .filter(|v| !v.is_empty())
    };
    let remote = match configured(format!("branch.{branch}.remote"))
        .await
        .filter(|remote| remote != ".")
    {
        Some(remote) => remote,
        None => {
            let Some(remotes) = crate::vcs::remote_names(cwd).await else {
                return OriginBase::NotOnARemote;
            };
            match remotes
                .iter()
                .find(|name| *name == "origin")
                .or_else(|| remotes.first())
            {
                Some(name) => name.to_owned(),
                None => return OriginBase::NotOnARemote,
            }
        }
    };
    let theirs = configured(format!("branch.{branch}.merge"))
        .await
        .and_then(|merge| merge.strip_prefix("refs/heads/").map(str::to_owned))
        .unwrap_or_else(|| branch.clone());
    if remote.starts_with('-') || theirs.starts_with('-') {
        return OriginBase::NotOnARemote;
    }
    let mut fetch = crate::process::git(cwd);
    fetch.args(["fetch", "--no-tags", "--quiet", &remote, &theirs]);
    match crate::process::output(fetch, ORIGIN_FETCH_LIMIT).await {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            return OriginBase::Unreachable(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        Err(e) => return OriginBase::Unreachable(e.to_string()),
    }
    let (folder, asked) = (cwd.to_owned(), remote.clone());
    tokio::spawn(async move { crate::vcs::refresh_remote_head(&folder, &asked).await });
    let Ok(fetched) = run(
        cwd,
        &["rev-parse", "--verify", "--quiet", "FETCH_HEAD^{commit}"],
        &[],
    )
    .await
    else {
        return OriginBase::NotOnARemote;
    };
    let commit = fetched.stdout.trim().to_owned();
    if fetched.code != 0 || commit.is_empty() {
        return OriginBase::NotOnARemote;
    }
    if holds_commit(cwd, &format!("refs/heads/{branch}"), &commit).await {
        OriginBase::Fetched { commit }
    } else {
        OriginBase::LocalAhead
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of a test's own, and `git` run in a folder of it.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-{name}-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    fn git_in(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[tokio::test]
    async fn a_new_worktree_starts_from_the_remote_unless_the_local_branch_is_ahead() {
        let root = scratch("origin-base");
        let (remote, theirs, ours) = (
            root.join("remote.git"),
            root.join("theirs"),
            root.join("ours"),
        );
        git_in(&root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git_in(&root, &["clone", "-q", remote.to_str().unwrap(), "theirs"]);
        git_in(&theirs, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git_in(&theirs, &["push", "-q", "origin", "HEAD:main"]);
        git_in(&root, &["clone", "-q", remote.to_str().unwrap(), "ours"]);
        let cwd = ours.to_str().unwrap();
        // Up to date: the remote's commit is the local one.
        let here = git_in(&ours, &["rev-parse", "HEAD"]);
        assert_eq!(
            origin_base(cwd, "HEAD").await,
            OriginBase::Fetched {
                commit: here.clone()
            }
        );
        // Someone pushed: the worktree starts from their commit, which this checkout had not seen.
        git_in(&theirs, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git_in(&theirs, &["push", "-q", "origin", "HEAD:main"]);
        let pushed = git_in(&theirs, &["rev-parse", "HEAD"]);
        assert_eq!(
            origin_base(cwd, "main").await,
            OriginBase::Fetched {
                commit: pushed.clone()
            }
        );
        assert_eq!(
            git_in(&ours, &["rev-parse", "main"]),
            here,
            "the local branch is left where it was"
        );
        // A local commit that was never pushed stays in what the worktree starts from.
        git_in(&ours, &["commit", "-q", "--allow-empty", "-m", "mine"]);
        assert_eq!(origin_base(cwd, "HEAD").await, OriginBase::LocalAhead);
        // Not a local branch, or no remote that answers.
        assert_eq!(
            origin_base(cwd, "origin/main").await,
            OriginBase::NotOnARemote
        );
        assert_eq!(origin_base(cwd, &pushed).await, OriginBase::NotOnARemote);
        git_in(
            &ours,
            &[
                "remote",
                "set-url",
                "origin",
                root.join("gone.git").to_str().unwrap(),
            ],
        );
        assert!(matches!(
            origin_base(cwd, "main").await,
            OriginBase::Unreachable(_)
        ));
        // What a pull request from such a worktree targets.
        assert_eq!(base_branch_name(cwd, "HEAD").await.as_deref(), Some("main"));
        assert_eq!(
            base_branch_name(cwd, "origin/main").await.as_deref(),
            Some("main")
        );
        assert_eq!(base_branch_name(cwd, &pushed).await, None);
        let alone = scratch("origin-base-alone");
        git_in(&alone, &["init", "-q", "-b", "main"]);
        git_in(&alone, &["commit", "-q", "--allow-empty", "-m", "one"]);
        assert_eq!(
            origin_base(alone.to_str().unwrap(), "HEAD").await,
            OriginBase::NotOnARemote
        );
        let _ = (
            std::fs::remove_dir_all(&root),
            std::fs::remove_dir_all(&alone),
        );
    }

    #[tokio::test]
    async fn a_branch_name_that_is_taken_here_or_on_a_remote_gets_a_number() {
        let root = scratch("free-branch");
        git_in(&root, &["init", "-q", "-b", "main"]);
        git_in(&root, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let cwd = root.to_str().unwrap();
        assert_eq!(
            free_branch_name(cwd, "domovoi/12-login").await,
            "domovoi/12-login"
        );
        git_in(&root, &["branch", "domovoi/12-login"]);
        assert_eq!(
            free_branch_name(cwd, "domovoi/12-login").await,
            "domovoi/12-login-2"
        );
        git_in(
            &root,
            &[
                "update-ref",
                "refs/remotes/origin/domovoi/12-login-2",
                "HEAD",
            ],
        );
        assert_eq!(
            free_branch_name(cwd, "domovoi/12-login").await,
            "domovoi/12-login-3"
        );
        // A branch `domovoi` leaves no room for `domovoi/x`.
        git_in(&root, &["branch", "-D", "domovoi/12-login"]);
        git_in(&root, &["branch", "domovoi"]);
        assert_eq!(free_branch_name(cwd, "domovoi/9-x").await, "domovoi-9-x");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn preview_input(sent: Value) -> DiffPreviewInput {
        serde_json::from_value(sent).unwrap()
    }

    #[test]
    fn failures_are_written_as_tagged_errors() {
        assert_eq!(
            json!(command_error(
                "GitVcsDriver.createRef",
                "git branch",
                "/repo",
                "fatal: a branch named 'x' already exists",
                Some(128)
            )),
            json!({ "_tag": "GitCommandError", "operation": "GitVcsDriver.createRef", "command": "git branch", "cwd": "/repo",
                "detail": "fatal: a branch named 'x' already exists", "exitCode": 128 })
        );
        assert_eq!(
            json!(command_error(
                "GitVcsDriver.pullCurrentBranch",
                "git pull",
                "/repo",
                "Cannot pull from detached HEAD.",
                None
            )),
            json!({ "_tag": "GitCommandError", "operation": "GitVcsDriver.pullCurrentBranch", "command": "git pull", "cwd": "/repo", "detail": "Cannot pull from detached HEAD." })
        );
        assert_eq!(
            json!(GitCommandError {
                argument_count: Some(4),
                ..command_error(
                    "GitVcsDriver.commit",
                    "git commit",
                    "/repo",
                    "nothing to commit",
                    Some(1)
                )
            }),
            json!({ "_tag": "GitCommandError", "operation": "GitVcsDriver.commit", "command": "git commit", "cwd": "/repo", "detail": "nothing to commit",
                "argumentCount": 4, "exitCode": 1 })
        );
        let (operation, command) = ("VcsProvisioning.initRepository", "git init");
        assert_eq!(
            json!(InitFailure::Spawn {
                operation,
                command,
                cwd: "/gone".into(),
                cause: "No such file or directory (os error 2)".into()
            }),
            json!({ "_tag": "VcsProcessSpawnError", "operation": "VcsProvisioning.initRepository", "command": "git init", "cwd": "/gone",
                "cause": "No such file or directory (os error 2)" })
        );
        assert_eq!(
            json!(InitFailure::Exit {
                operation,
                command,
                cwd: "/ro".into(),
                exit_code: 1,
                detail: "/ro/.git: Permission denied".into()
            }),
            json!({ "_tag": "VcsProcessExitError", "operation": "VcsProvisioning.initRepository", "command": "git init", "cwd": "/ro",
                "exitCode": 1, "detail": "/ro/.git: Permission denied" })
        );
    }

    #[test]
    fn request_fields_not_of_their_type_are_as_if_not_sent() {
        let input = preview_input(
            json!({ "cwd": 7, "baseRef": null, "commitSha": ["x"], "ignoreWhitespace": "yes", "trackedOnly": true, "file": "a.txt" }),
        );
        assert_eq!(
            (
                input.cwd.as_str(),
                input.base_ref,
                input.commit_sha,
                input.ignore_whitespace,
                input.tracked_only,
                input.metadata_only
            ),
            ("", None, None, false, true, false)
        );
        assert!(input.file.is_none());
        let input = preview_input(
            json!({ "cwd": "/repo", "file": { "path": "a.txt", "previousPath": null } }),
        );
        let file = input.file.unwrap();
        assert_eq!(
            (file.path.as_str(), file.previous_path, file.source_kind),
            ("a.txt", None, None)
        );
    }

    #[tokio::test]
    async fn a_status_outside_a_repository_is_whole_and_has_no_upstream() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-ops-plain-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_string_lossy().into_owned();
        let whole = json!({ "isRepo": false, "hasPrimaryRemote": false, "isDefaultRef": false, "refName": null, "hasWorkingTreeChanges": false,
            "workingTree": { "files": [], "insertions": 0, "deletions": 0 }, "hasUpstream": false, "aheadCount": 0, "behindCount": 0, "pr": null });
        assert_eq!(json!(refresh_status(&cwd, false).await), whole);
        assert_eq!(json!(refresh_status(&cwd, true).await), whole);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn repo() -> String {
        let d = std::env::temp_dir().join(format!("domovoi-ops-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&d).unwrap();
        let g = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&d)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "{args:?}"
            )
        };
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), "one\ntwo\n").unwrap();
        g(&["add", "-A"]);
        g(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "first",
        ]);
        d.canonicalize().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn numstat_parses_renames() {
        let out = "3\t1\tsrc/a.rs\0-\t-\t\0old.bin\0new.bin\0";
        assert_eq!(
            json!(parse_numstat(out)),
            json!([
                { "path": "src/a.rs", "previousPath": null, "additions": 3, "deletions": 1 },
                { "path": "new.bin", "previousPath": "old.bin", "additions": 0, "deletions": 0 },
            ])
        );
        // The hash is of the JSON text of the diff and its files, fields in this order.
        let hashed = r#"["d",[{"path":"src/a.rs","previousPath":null,"additions":3,"deletions":1},{"path":"new.bin","previousPath":"old.bin","additions":0,"deletions":0}]]"#;
        let expected: String = Sha256::digest(hashed.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(diff_hash("d", &parse_numstat(out)), expected);
    }

    /// A repository holding `lines.txt`, forty numbered lines, and `gone.txt`.
    fn committed_lines() -> std::path::PathBuf {
        let root = scratch("preview");
        git_in(&root, &["init", "-q", "-b", "main"]);
        let lines: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        std::fs::write(root.join("lines.txt"), lines).unwrap();
        std::fs::write(root.join("gone.txt"), "old\n").unwrap();
        git_in(&root, &["add", "-A"]);
        git_in(&root, &["commit", "-q", "-m", "one"]);
        root
    }

    async fn working_tree(sent: Value) -> Value {
        let mut input = json!({ "sourceKind": "working-tree" });
        input
            .as_object_mut()
            .unwrap()
            .extend(sent.as_object().unwrap().clone());
        let preview = diff_preview(&preview_input(input)).await.unwrap();
        json!(preview)["sources"][0].clone()
    }

    #[tokio::test]
    async fn a_listed_file_says_whether_it_was_added_or_deleted() {
        let root = committed_lines();
        std::fs::remove_file(root.join("gone.txt")).unwrap();
        std::fs::write(root.join("lines.txt"), "changed\n").unwrap();
        std::fs::write(root.join("staged.txt"), "new\n").unwrap();
        git_in(&root, &["add", "staged.txt"]);
        std::fs::write(root.join("loose.txt"), "new\n").unwrap();
        let expected = [
            ("gone.txt", json!("deleted")),
            ("lines.txt", Value::Null),
            ("loose.txt", json!("added")),
            ("staged.txt", json!("added")),
        ];
        // The listing on its own, and the one that also carries the patch.
        for metadata_only in [true, false] {
            let source = working_tree(json!({ "cwd": root, "metadataOnly": metadata_only })).await;
            let listed: Vec<(String, Value)> = source["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| (f["path"].as_str().unwrap().to_owned(), f["change"].clone()))
                .collect();
            let listed: Vec<(&str, Value)> = listed
                .iter()
                .map(|(p, c)| (p.as_str(), c.clone()))
                .collect();
            assert_eq!(listed, expected, "metadata only: {metadata_only}");
        }
        let one = working_tree(json!({ "cwd": root, "file": { "path": "loose.txt" } })).await;
        assert_eq!(one["files"][0]["change"], json!("added"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_listing_counts_without_whitespace_when_asked() {
        let root = committed_lines();
        let spaced: String = (1..=40).map(|n| format!("line  {n}\n")).collect();
        std::fs::write(root.join("lines.txt"), spaced).unwrap();
        let source =
            working_tree(json!({ "cwd": root, "metadataOnly": true, "ignoreWhitespace": true }))
                .await;
        let counted: u64 = source["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["additions"].as_u64().unwrap())
            .sum();
        assert_eq!(counted, 0, "{source}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_listing_cut_at_the_untracked_cap_says_so() {
        let root = committed_lines();
        for n in 0..=REVIEW_UNTRACKED_MAX_FILES {
            std::fs::write(root.join(format!("loose-{n}")), "").unwrap();
        }
        let source = working_tree(json!({ "cwd": root, "metadataOnly": true })).await;
        assert_eq!(source["truncated"], json!(true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn one_file_can_be_asked_for_with_every_unchanged_line() {
        let root = committed_lines();
        let lines: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        std::fs::write(
            root.join("lines.txt"),
            lines.replace("line 30\n", "thirty\n"),
        )
        .unwrap();
        let file = json!({ "path": "lines.txt" });
        let short = working_tree(json!({ "cwd": root, "file": file })).await;
        assert!(!short["diff"].as_str().unwrap().contains("\n line 1\n"));
        let full = working_tree(json!({ "cwd": root, "file": file, "fullContext": true })).await;
        let diff = full["diff"].as_str().unwrap();
        assert!(
            diff.contains("\n line 1\n") && diff.contains("+thirty"),
            "{diff}"
        );
        assert_eq!(full["files"][0]["additions"], json!(1));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn refs_and_worktrees() {
        let r = repo();
        let dir = std::env::temp_dir().join(format!("domovoi-wt-{}", crate::util::new_uuid()));
        let _ = WORKTREES_DIR.set(dir.clone());
        assert_eq!(
            json!(create_ref(&r, "feature", true).await.unwrap()),
            json!({ "refName": "feature" })
        );
        assert_eq!(
            json!(switch_ref(&r, "main").await.unwrap()),
            json!({ "refName": "main" })
        );
        assert_eq!(
            create_ref(&r, "-x", false).await.unwrap_err().exit_code,
            None,
            "refused before git ran"
        );
        let e = create_ref(&r, "feature", false).await.unwrap_err();
        assert!(e.detail.contains("already exists"), "{e}");
        let wt = create_worktree(&r, "main", Some("t3/abcd1234"), None)
            .await
            .unwrap();
        assert_eq!(
            json!(wt),
            json!({ "worktree": { "path": wt.worktree.path, "refName": "t3/abcd1234" } })
        );
        let path = wt.worktree.path;
        assert!(
            Path::new(&path).join("a.txt").is_file() && path.contains("t3-abcd1234-"),
            "{path}"
        );
        assert_eq!(usable_branch_name(&r, "other/x").await, "other/x");
        assert_eq!(
            usable_branch_name(&r, "feature/x").await,
            "feature-x",
            "a branch `feature` exists"
        );
        remove_worktree(&r, &path, true).await.unwrap();
        assert!(!Path::new(&path).exists());
        let e = pull(&r).await.unwrap_err();
        assert!(e.detail.contains("no upstream"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[tokio::test]
    async fn a_one_file_preview_resolves_a_rename_from_its_new_path() {
        let r = repo();
        std::fs::rename(Path::new(&r).join("a.txt"), Path::new(&r).join("b.txt")).unwrap();
        let full = diff_preview(&preview_input(
            json!({ "cwd": r, "sourceKind": "working-tree" }),
        ))
        .await
        .unwrap();
        let expected = full.sources[0]
            .files
            .as_ref()
            .unwrap()
            .iter()
            .find(|file| file.path == "b.txt")
            .unwrap();
        assert_eq!(expected.previous_path.as_deref(), Some("a.txt"));

        let one = diff_preview(&preview_input(json!({
            "cwd": r,
            "sourceKind": "working-tree",
            "file": { "path": "b.txt" }
        })))
        .await
        .unwrap();
        let source = &one.sources[0];
        assert_eq!(
            source
                .files
                .as_ref()
                .unwrap()
                .iter()
                .find(|f| f.path == "b.txt"),
            Some(expected)
        );
        assert!(source.diff.contains("rename from a.txt"), "{}", source.diff);
        assert!(source.diff.contains("rename to b.txt"), "{}", source.diff);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[tokio::test]
    async fn diff_preview_includes_untracked_files_and_expands_contents() {
        let r = repo();
        std::fs::write(Path::new(&r).join("a.txt"), "one\nTWO\n").unwrap();
        std::fs::write(Path::new(&r).join("new.txt"), "fresh\n").unwrap();
        let p = diff_preview(&preview_input(
            json!({ "cwd": r, "sourceKind": "working-tree" }),
        ))
        .await
        .unwrap();
        let s = &p.sources[0];
        assert_eq!(s.kind, ReviewDiffPreviewSourceKind::WorkingTree);
        let paths: Vec<&str> = s.files.iter().flatten().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "new.txt"], "{s:?}");
        assert!(s.diff.contains("+++ b/new.txt"));
        let head = run(&r, &["rev-parse", "HEAD"], &[])
            .await
            .unwrap()
            .stdout
            .trim()
            .to_owned();
        let p = diff_preview(&preview_input(json!({ "cwd": r, "commitSha": head })))
            .await
            .unwrap();
        assert_eq!(
            (&p.sources[0].kind, p.sources[0].commit_subject.as_deref()),
            (&ReviewDiffPreviewSourceKind::Commit, Some("first"))
        );
        let _ = std::fs::remove_dir_all(&r);
    }

    #[tokio::test]
    async fn a_review_of_a_sparse_checkout_has_its_untracked_files() {
        let r = repo();
        let dir = Path::new(&r);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("[id]")).unwrap();
        std::fs::write(dir.join("in/kept.txt"), "kept\n").unwrap();
        git_in(dir, &["add", "-A"]);
        git_in(dir, &["commit", "-qm", "folder"]);
        for sparse_index in ["--no-sparse-index", "--sparse-index"] {
            git_in(
                dir,
                &["sparse-checkout", "set", "--cone", sparse_index, "in"],
            );
            std::fs::create_dir_all(dir.join("[id]")).unwrap();
            std::fs::write(dir.join("in/new.txt"), "new\n").unwrap();
            std::fs::write(dir.join("[id]/page.txt"), "page\n").unwrap();
            let asked = json!({ "cwd": r, "sourceKind": "working-tree" });
            let p = diff_preview(&preview_input(asked)).await.unwrap();
            let files = p.sources[0].files.iter().flatten();
            let paths: Vec<&str> = files.map(|f| f.path.as_str()).collect();
            assert_eq!(paths, ["[id]/page.txt", "in/new.txt"], "{sparse_index}");
        }
        let _ = std::fs::remove_dir_all(&r);
    }

    #[tokio::test]
    async fn read_revision_bytes_reads_binary_missing_and_enforces_limit() {
        let r = repo();
        let dir = Path::new(&r);
        let png: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        std::fs::write(dir.join("img.png"), png).unwrap();
        git_in(dir, &["add", "img.png"]);
        git_in(dir, &["commit", "-qm", "add image"]);

        assert_eq!(
            read_revision_bytes(&r, "HEAD:img.png", 64).await.unwrap(),
            RepoRevisionBytes::Bytes(png.to_vec())
        );
        assert_eq!(
            read_revision_bytes(&r, "HEAD:img.png", 4).await.unwrap(),
            RepoRevisionBytes::TooLarge
        );
        assert_eq!(
            read_revision_bytes(&r, "HEAD:missing.png", 64).await.unwrap(),
            RepoRevisionBytes::Missing
        );
        assert!(read_working_tree_bytes(&r, "../escape.png", 64).await.is_err());
        assert_eq!(
            read_working_tree_bytes(&r, "img.png", 64).await.unwrap(),
            RepoRevisionBytes::Bytes(png.to_vec())
        );
        let _ = std::fs::remove_dir_all(&r);
    }
}

/// Why a project's checkout isn't pulled automatically, if it isn't:
/// not a repository, not on its default
/// branch, no upstream, local changes, or local commits.
pub async fn auto_pull_blocker(cwd: &str) -> Option<&'static str> {
    let status = crate::vcs::local_status(cwd).await;
    if !status.is_repo {
        return Some("not-a-repository");
    }
    if !status.is_default_ref {
        return Some("not-on-default-branch");
    }
    let Some((ahead, _)) = crate::vcs::upstream_counts(cwd).await else {
        return Some("no-upstream");
    };
    if status.has_working_tree_changes {
        return Some("working-tree-changes");
    }
    // A branch with no commits has nothing to take, as the count of none says.
    (ahead > 0 || !crate::vcs::has_head(cwd).await).then_some("local-commits")
}

/// Fast-forwards each of `roots` that can be: nothing else is touched.
pub async fn auto_pull(mut roots: Vec<&str>) {
    roots.sort_unstable();
    roots.dedup();
    for cwd in roots {
        match auto_pull_blocker(cwd).await {
            Some(reason) => tracing::debug!(%cwd, reason, "skipped automatic project pull"),
            None => match pull(cwd).await {
                Ok(r) => tracing::info!(%cwd, status = r.status.as_str(), "automatic project pull"),
                Err(e) => tracing::warn!(%cwd, "automatic project pull failed: {}", e.detail),
            },
        }
    }
}
