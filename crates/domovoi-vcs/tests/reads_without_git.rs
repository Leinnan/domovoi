//! The status, ref and history reads ask no `git` process: a `git` on the
//! `PATH` that logs what it is run for sees none of them. Only the diff and
//! the list of untracked files, which gix does not make, still run it.

#![cfg(unix)]

use domovoi_vcs::vcs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn real_git() -> PathBuf {
    let out = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("sh runs");
    PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new(real_git())
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// What `git` was run for since the log was last emptied: each run's
/// subcommand.
fn runs(log: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    std::fs::write(log, "").expect("the log is emptied");
    text.lines()
        // The arguments `process::command` puts first: `-c name=value` twice.
        .map(|line| {
            line.split_whitespace()
                .skip(4)
                .next()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn reads_of_refs_remotes_and_history_start_no_git() {
    let root = std::env::temp_dir().join(format!("domovoi-no-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a folder");
    let remote = root.join("remote.git");
    git(&root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    git(
        &root,
        &["clone", "-q", remote.to_str().expect("text"), "theirs"],
    );
    let theirs = root.join("theirs");
    git(&theirs, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(
        &theirs,
        &["push", "-q", remote.to_str().expect("text"), "HEAD:main"],
    );
    git(
        &root,
        &["clone", "-q", remote.to_str().expect("text"), "ours"],
    );
    let ours = root.join("ours");
    git(
        &ours,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/owner/name.git",
        ],
    );
    git(
        &ours,
        &[
            "fetch",
            "-q",
            remote.to_str().expect("text"),
            "main:refs/remotes/origin/main",
        ],
    );
    git(&ours, &["branch", "--set-upstream-to=origin/main", "main"]);
    git(&ours, &["checkout", "-q", "-b", "topic"]);
    git(&ours, &["commit", "-q", "--allow-empty", "-m", "mine"]);
    git(&ours, &["config", "branch.topic.remote", "origin"]);
    git(&ours, &["config", "branch.topic.merge", "refs/heads/main"]);
    let ours_text = ours.to_str().expect("text");

    // A `git` that says what it is asked, then is the real one.
    let shim = root.join("bin");
    std::fs::create_dir_all(&shim).expect("a folder");
    let log = root.join("git.log");
    std::fs::write(&log, "").expect("a log");
    std::fs::write(
        shim.join("git"),
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real_git().display()
        ),
    )
    .expect("a shim");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(shim.join("git"), std::fs::Permissions::from_mode(0o755))
            .expect("executable");
    }
    let path = format!(
        "{}:{}",
        shim.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    // SAFETY: this test is the only one in its binary, and nothing else runs
    // while it sets the variable.
    unsafe { std::env::set_var("PATH", path) };

    assert!(vcs::is_repo(ours_text).await);
    assert_eq!(
        vcs::branch_status(ours_text).await.ref_name.as_deref(),
        Some("topic")
    );
    let identity = vcs::repository_identity(ours_text).await.expect("a remote");
    assert_eq!(identity.canonical_key, "github.com/owner/name");
    let remote_state = vcs::remote_status(ours_text).await.expect("a repository");
    assert!(remote_state.has_upstream);
    assert_eq!(
        (remote_state.ahead_count, remote_state.behind_count),
        (1, 0)
    );
    let refs = vcs::list_refs(ours_text, None, 100).await;
    let names: Vec<&str> = refs.refs.iter().map(|r| r.name.as_str()).collect();
    assert!(
        names.contains(&"topic") && names.contains(&"main") && names.contains(&"origin/main"),
        "{names:?}"
    );
    let commits = vcs::branch_commits(ours_text, Some("origin/main")).await;
    assert_eq!(commits.commits.len(), 1);
    assert_eq!(commits.commits[0].subject, "mine");
    assert_eq!(
        vcs::default_branch_for(ours_text).await.as_deref(),
        Some("origin/main")
    );
    assert_eq!(
        runs(&log),
        Vec::<String>::new(),
        "no git process for these reads"
    );

    // The status of the working tree still asks `git` for the two things gix
    // is not asked: the diff and the untracked files.
    std::fs::write(ours.join("new.txt"), "a\nb\n").expect("a file");
    let status = vcs::local_status(ours_text).await;
    assert!(status.is_repo && status.has_working_tree_changes);
    assert_eq!(status.working_tree.files.len(), 1);
    let mut asked = runs(&log);
    asked.sort();
    assert_eq!(asked, ["diff", "ls-files"]);
    let _ = std::fs::remove_dir_all(&root);
}
