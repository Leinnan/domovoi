//! Package Git state without changing the source index, branch or checkout.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(super) const MAX_BUNDLE: usize = 50 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    pub tip: String,
    pub staged: String,
    pub working: String,
    pub branch: Option<String>,
}

const CONFIG: &[&str] = &[
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.autocrlf=false",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.protectHFS=true",
    "-c",
    "core.protectNTFS=true",
    "-c",
    "submodule.recurse=false",
    "-c",
    "fetch.fsckObjects=true",
];

async fn run(
    cwd: &Path,
    args: &[&str],
    index: Option<&Path>,
    filters: &[String],
) -> Result<std::process::Output, String> {
    let mut command = crate::process::git(cwd);
    command
        .args(CONFIG)
        .args(filters)
        .args(args)
        .env("GIT_LFS_SKIP_SMUDGE", "1");
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    crate::process::output(command, crate::process::SLOW)
        .await
        .map_err(|e| e.to_string())
}

async fn git(cwd: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let output = run(cwd, args, index, &[]).await?;
    if !output.status.success() {
        return Err(format!(
            "Git {} failed.",
            args.first().copied().unwrap_or("operation")
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "Git returned a non-UTF-8 path or object name.".into())
}

fn line(s: &str) -> &str {
    crate::util::without_line_ending(s)
}

pub(super) fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

async fn check_tree(cwd: &Path, tree: &str) -> Result<(), String> {
    let listing = run(cwd, &["ls-tree", "-r", "-z", tree], None, &[]).await?;
    if !listing.status.success() {
        return Err("The Git tree could not be read.".into());
    }
    if listing
        .stdout
        .split(|b| *b == 0)
        .any(|entry| entry.starts_with(b"160000 "))
    {
        return Err("This workspace contains a submodule or nested Git repository.".into());
    }
    let lfs = run(
        cwd,
        &[
            "grep",
            "-q",
            "-e",
            "^version https://git-lfs.github.com/spec/v1$",
            tree,
            "--",
        ],
        None,
        &[],
    )
    .await?;
    match lfs.status.code() {
        Some(1) => Ok(()),
        Some(0) => Err("Git LFS files cannot be moved in a handoff.".into()),
        _ => Err("Git could not check the workspace for LFS files.".into()),
    }
}

async fn commit(cwd: &Path, tree: &str, tip: &str, message: &str) -> Result<String, String> {
    let mut command = crate::process::git(cwd);
    command
        .args(CONFIG)
        .args(["commit-tree", tree, "-p", tip, "-m", message]);
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env(format!("GIT_{role}_NAME"), "Domovoi")
            .env(format!("GIT_{role}_EMAIL"), "handoff@domovoi.invalid");
    }
    let output = crate::process::output(command, crate::process::SLOW)
        .await
        .map_err(|e| e.to_string())?;
    let id = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !oid(line(&id)) {
        return Err("Git could not record the handoff snapshot.".into());
    }
    Ok(line(&id).to_owned())
}

fn refs(id: &str) -> (String, String) {
    (
        format!("refs/domovoi/handoff/{id}/staged"),
        format!("refs/domovoi/handoff/{id}/working"),
    )
}

async fn remove_refs(cwd: &Path, refs: &(String, String)) {
    for name in [&refs.0, &refs.1] {
        let _ = git(cwd, &["update-ref", "-d", name], None).await;
    }
}

async fn trees(
    cwd: &Path,
    stage: &Path,
    work: &Path,
    tip: &str,
) -> Result<(String, String), String> {
    let index = git(
        cwd,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        None,
    )
    .await?;
    match tokio::fs::copy(line(&index), stage).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            git(cwd, &["read-tree", tip], Some(stage)).await?;
        }
        Err(e) => return Err(format!("The source index could not be read: {e}")),
    }
    let staged = git(cwd, &["write-tree"], Some(stage)).await?;
    git(cwd, &["read-tree", line(&staged)], Some(work)).await?;
    git(cwd, &["add", "-A", "--", "."], Some(work)).await?;
    let working = git(cwd, &["write-tree"], Some(work)).await?;
    Ok((line(&staged).to_owned(), line(&working).to_owned()))
}

pub(super) async fn checkout_root(cwd: &Path) -> Result<(), String> {
    let top = git(cwd, &["rev-parse", "--show-toplevel"], None)
        .await
        .map_err(|_| "Handoff requires a Git checkout.".to_owned())?;
    let root = tokio::fs::canonicalize(line(&top))
        .await
        .map_err(|e| e.to_string())?;
    if tokio::fs::canonicalize(cwd)
        .await
        .map_err(|e| e.to_string())?
        != root
    {
        return Err("Handoff requires the thread to use the root of its Git checkout.".into());
    }
    Ok(())
}

pub(super) async fn pack(
    cwd: &Path,
    spool: &Path,
    id: &str,
    remote: &str,
) -> Result<Snapshot, String> {
    checkout_root(cwd).await?;
    let tip = git(cwd, &["rev-parse", "--verify", "HEAD^{commit}"], None)
        .await
        .map_err(|_| "Commit the Git workspace before moving it.".to_owned())?;
    let tip = line(&tip);
    let branch = git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"], None)
        .await
        .ok()
        .map(|s| line(&s).to_owned());
    let stage = spool.join("stage.index");
    let work = spool.join("work.index");
    let first = trees(cwd, &stage, &work, tip).await?;
    check_tree(cwd, tip).await?;
    check_tree(cwd, &first.0).await?;
    check_tree(cwd, &first.1).await?;
    let staged = commit(cwd, &first.0, tip, "Domovoi handoff index").await?;
    let working = commit(cwd, &first.1, tip, "Domovoi handoff working tree").await?;
    let second = trees(cwd, &stage, &work, tip).await?;
    if first != second || tip != line(&git(cwd, &["rev-parse", "--verify", "HEAD"], None).await?) {
        return Err(
            "The source checkout changed while it was being packaged. Try again when it is idle."
                .into(),
        );
    }
    let names = refs(id);
    let bundle = spool.join("work.bundle");
    let bundle_path = bundle
        .to_str()
        .ok_or("The handoff storage path is not UTF-8.")?;
    let result = async {
        git(cwd, &["update-ref", &names.0, &staged], None).await?;
        git(cwd, &["update-ref", &names.1, &working], None).await?;
        let base = git(
            cwd,
            &[
                "for-each-ref",
                "--count=1",
                "--sort=-committerdate",
                &format!("--merged={tip}"),
                "--format=%(objectname)",
                &format!("refs/remotes/{remote}/"),
            ],
            None,
        )
        .await?;
        let mut args = vec!["bundle", "create", bundle_path, &names.0, &names.1];
        let exclusion = format!("^{}", line(&base));
        if oid(line(&base)) {
            args.push(&exclusion);
        }
        git(cwd, &args, None).await?;
        let size = tokio::fs::metadata(&bundle)
            .await
            .map_err(|e| e.to_string())?
            .len();
        if size > MAX_BUNDLE as u64 {
            return Err(
                "The Git bundle exceeds 50 MiB. Push the branch, then try again.".to_owned(),
            );
        }
        Ok(Snapshot {
            tip: tip.to_owned(),
            branch,
            staged,
            working,
        })
    }
    .await;
    remove_refs(cwd, &names).await;
    let _ = tokio::fs::remove_file(stage).await;
    let _ = tokio::fs::remove_file(work).await;
    result
}

async fn checkout_filters(cwd: &Path) -> Result<Vec<String>, String> {
    let keys = run(
        cwd,
        &[
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            "^filter\\.",
        ],
        None,
        &[],
    )
    .await?;
    if !matches!(keys.status.code(), Some(0 | 1)) {
        return Err("Git could not inspect the destination's checkout filters.".into());
    }
    let keys =
        String::from_utf8(keys.stdout).map_err(|_| "Git filter configuration is not UTF-8.")?;
    let names: std::collections::BTreeSet<_> = keys
        .split('\0')
        .filter_map(|key| key.rsplit_once('.').map(|(name, _)| name))
        .collect();
    let mut disabled = Vec::new();
    for name in names {
        for setting in ["process=", "smudge=", "required=false"] {
            disabled.push("-c".to_owned());
            disabled.push(format!("{name}.{setting}"));
        }
    }
    Ok(disabled)
}

pub(super) fn branch(id: &str) -> String {
    format!("handoff/{id}")
}

pub(super) async fn clean(cwd: &Path, worktree: &Path, worktree_id: &str) {
    if let Some(path) = worktree.to_str() {
        let _ = git(cwd, &["worktree", "remove", "--force", path], None).await;
    }
    let _ = git(
        cwd,
        &[
            "update-ref",
            "-d",
            &format!("refs/heads/{}", branch(worktree_id)),
        ],
        None,
    )
    .await;
    remove_refs(cwd, &refs(worktree_id)).await;
}

pub(super) async fn restore(
    cwd: &Path,
    worktree: &Path,
    bundle: &Path,
    worktree_id: &str,
    id: &str,
    snapshot: &Snapshot,
    remote: &str,
) -> Result<(), String> {
    checkout_root(cwd).await?;
    let names = refs(id);
    let bundle = bundle
        .to_str()
        .ok_or("The received bundle path is not UTF-8.")?;
    let path = worktree
        .to_str()
        .ok_or("The destination worktree path is not UTF-8.")?;
    if ![&snapshot.tip, &snapshot.staged, &snapshot.working]
        .into_iter()
        .all(|v| oid(v))
    {
        return Err("The handoff has invalid Git object IDs.".into());
    }
    if git(cwd, &["bundle", "verify", bundle], None).await.is_err() {
        git(cwd, &["fetch", "--no-tags", "--", remote], None)
            .await
            .map_err(|_| "The destination could not fetch the commits required by the handoff.")?;
        git(cwd, &["bundle", "verify", bundle], None)
            .await
            .map_err(|_| "The destination is missing commits required by the handoff.")?;
    }
    let advertised = git(cwd, &["bundle", "list-heads", bundle], None).await?;
    if advertised.lines().count() != 2
        || ![(&names.0, &snapshot.staged), (&names.1, &snapshot.working)]
            .iter()
            .all(|(name, hash)| {
                advertised
                    .lines()
                    .any(|line| line.split_once(' ') == Some((hash.as_str(), name.as_str())))
            })
    {
        return Err("The Git bundle refs do not match the handoff.".into());
    }
    let incoming = refs(worktree_id);
    git(
        cwd,
        &[
            "fetch",
            "--no-write-fetch-head",
            "--no-tags",
            "--",
            bundle,
            &format!("{}:{}", names.0, incoming.0),
            &format!("{}:{}", names.1, incoming.1),
        ],
        None,
    )
    .await?;
    for commit in [&snapshot.staged, &snapshot.working] {
        let parents = git(
            cwd,
            &["rev-list", "--parents", "--max-count=1", commit],
            None,
        )
        .await?;
        if line(&parents) != format!("{commit} {}", snapshot.tip) {
            return Err("The Git snapshot does not match the source tip.".into());
        }
    }
    if let Some(branch) = &snapshot.branch {
        let branch = format!("refs/heads/{branch}");
        let verified = run(
            cwd,
            &["show-ref", "--verify", "--quiet", &branch],
            None,
            &[],
        )
        .await?;
        if verified.status.success()
            && git(
                cwd,
                &["merge-base", "--is-ancestor", &branch, &snapshot.tip],
                None,
            )
            .await
            .is_err()
        {
            return Err("The destination branch has commits absent from the source.".into());
        }
    }
    for tree in [&snapshot.tip, &snapshot.staged, &snapshot.working] {
        check_tree(cwd, tree).await?;
    }
    git(
        cwd,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "-b",
            &branch(worktree_id),
            "--",
            path,
            &snapshot.tip,
        ],
        None,
    )
    .await?;
    let filters = checkout_filters(worktree).await?;
    git(worktree, &["read-tree", &snapshot.working], None).await?;
    let checked = run(
        worktree,
        &["checkout-index", "--all", "--force"],
        None,
        &filters,
    )
    .await?;
    if !checked.status.success() {
        return Err("Git could not write the handoff files in the destination worktree.".into());
    }
    git(worktree, &["read-tree", &snapshot.staged], None).await?;
    remove_refs(cwd, &incoming).await;
    Ok(())
}

pub(super) async fn clone_checkout(parent: &Path, path: &Path, remote: &str) -> Result<(), String> {
    let path_name = path.to_str().ok_or("The clone destination is not UTF-8.")?;
    git(
        parent,
        &["clone", "--no-checkout", "--", remote, path_name],
        None,
    )
    .await
    .map_err(|_| {
        "The destination could not clone the repository. Check its source-control credentials."
            .to_owned()
    })?;
    check_tree(path, "HEAD").await?;
    let filters = checkout_filters(path).await?;
    git(path, &["read-tree", "HEAD"], None).await?;
    let checkout = run(
        path,
        &["checkout-index", "--all", "--force"],
        None,
        &filters,
    )
    .await?;
    if !checkout.status.success() {
        return Err("The destination could not check out the cloned repository.".into());
    }
    Ok(())
}

pub(super) fn bundle_path(spool: &Path) -> PathBuf {
    spool.join("work.bundle")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    async fn yes(cwd: &Path, args: &[&str]) -> String {
        git(cwd, args, None)
            .await
            .unwrap_or_else(|e| panic!("{args:?}: {e}"))
    }

    #[tokio::test]
    async fn handoff_preserves_index_worktree_commits_and_ignores() {
        let root =
            std::env::temp_dir().join(format!("domovoi-handoff-test-{}", crate::util::new_uuid()));
        let source = root.join("source");
        let target = root.join("target");
        let moved = root.join("moved");
        let spool = root.join("spool");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&spool).unwrap();
        yes(&source, &["init", "-b", "main"]).await;
        fs::write(source.join("message.txt"), "base\n").unwrap();
        fs::write(source.join(".gitignore"), "*.secret\n").unwrap();
        yes(&source, &["add", "--", "."]).await;
        yes(
            &source,
            &[
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=test@example.test",
                "commit",
                "-m",
                "base",
            ],
        )
        .await;
        clone_checkout(&root, &target, source.to_str().unwrap())
            .await
            .unwrap();
        fs::write(source.join("committed.txt"), "unpublished commit\n").unwrap();
        yes(&source, &["add", "--", "committed.txt"]).await;
        yes(
            &source,
            &[
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=test@example.test",
                "commit",
                "-m",
                "work",
            ],
        )
        .await;
        fs::write(source.join("message.txt"), "staged change\n").unwrap();
        yes(&source, &["add", "--", "message.txt"]).await;
        fs::write(source.join("message.txt"), "unstaged change\n").unwrap();
        fs::write(source.join("new.bin"), [0, 0xFF, 0x0A]).unwrap();
        fs::write(source.join("test.secret"), "local only").unwrap();
        let status = yes(&source, &["status", "--porcelain=v1"]).await;
        let id = crate::util::new_uuid();
        let snapshot = pack(&source, &spool, &id, "origin").await.unwrap();
        restore(
            &target,
            &moved,
            &bundle_path(&spool),
            "worktree-id",
            &id,
            &snapshot,
            "origin",
        )
        .await
        .unwrap();
        assert_eq!(yes(&source, &["status", "--porcelain=v1"]).await, status);
        assert_eq!(yes(&moved, &["status", "--porcelain=v1"]).await, status);
        assert_eq!(
            yes(&moved, &["rev-parse", "HEAD"]).await.trim(),
            snapshot.tip
        );
        assert_eq!(
            yes(&moved, &["show", ":message.txt"]).await,
            "staged change\n"
        );
        assert_eq!(fs::read(moved.join("new.bin")).unwrap(), [0, 0xFF, 0x0A]);
        assert!(!moved.join("test.secret").exists());
        assert_eq!(
            yes(&target, &["branch", "--show-current"]).await.trim(),
            "main"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
