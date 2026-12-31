//! Folders that hold a fork's code. A pull request from another repository,
//! checked out for a thread, brings that repository's hooks, skills, MCP
//! servers and `CLAUDE.md` along, and an agent that loads them runs what a
//! stranger wrote before anyone read it. Such a checkout is recorded here, and
//! Claude works in it with the user's own settings only until a person trusts
//! the folder (`git.trustFolder`). Worktrees made from the fork's commits are
//! recorded too.

use crate::db::Db;
use domovoi_model::typed::VcsUntrustedFolder;
use rusqlite::params;
use std::path::Path;

/// A checkout of a pull request from another repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// The folder's own path (its checkout's top).
    pub path: String,
    pub pull_request: u64,
    pub url: String,
    /// The branch the pull request was checked out as.
    pub branch: String,
    /// The pull request's commit it was checked out at.
    pub head: String,
    /// The branch it is for, as the remote has it: once that has the
    /// commit, the code is the repository's own.
    pub base: String,
    /// The folder was made for the pull request, and holds nothing else. The
    /// user's own checkout holds the fork's code only while it is on it.
    pub own_folder: bool,
}

/// `path` as it is compared: links and `..` resolved.
fn resolved(path: &str) -> String {
    std::fs::canonicalize(path).map_or_else(
        |_| path.to_owned(),
        |full| full.to_string_lossy().into_owned(),
    )
}

/// Records a checkout. A folder a person trusted stays trusted for the same
/// pull request: in the user's own checkout only at the same commit.
pub fn record(db: &Db, checkout: &Checkout) {
    let path = resolved(&checkout.path);
    let kept = db.with(|c| {
        c.execute(
            "INSERT INTO untrusted_folders (path, pull_request, url, branch, head, base, own_folder, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (path) DO UPDATE SET
                trusted_at = CASE WHEN url = excluded.url AND (excluded.own_folder = 1 OR head = excluded.head) THEN trusted_at END,
                pull_request = excluded.pull_request, url = excluded.url, branch = excluded.branch,
                head = excluded.head, base = excluded.base, own_folder = excluded.own_folder",
            params![
                path,
                i64::try_from(checkout.pull_request).unwrap_or_default(),
                checkout.url,
                checkout.branch,
                checkout.head,
                checkout.base,
                checkout.own_folder,
                crate::time_fmt::iso_now()
            ],
        )
    });
    if let Err(e) = kept {
        tracing::error!(%path, "could not record a folder that holds a fork's code: {e}");
    }
}

/// The recorded checkouts nobody has trusted.
fn held(db: &Db) -> rusqlite::Result<Vec<Checkout>> {
    db.read(|c| {
        let mut st = c.prepare(
            "SELECT path, pull_request, url, branch, head, base, own_folder FROM untrusted_folders WHERE trusted_at IS NULL",
        )?;
        st.query_map([], |r| {
            Ok(Checkout {
                path: r.get(0)?,
                pull_request: r.get::<_, i64>(1)?.unsigned_abs(),
                url: r.get(2)?,
                branch: r.get(3)?,
                head: r.get(4)?,
                base: r.get(5)?,
                own_folder: r.get(6)?,
            })
        })?
        .collect()
    })
}

/// Whether `at` has the checkout's commit and the branch it is for has not.
async fn holds_fork_code(cwd: &str, checkout: &Checkout, at: &str) -> bool {
    let has = async |tip: &str| {
        !checkout.head.is_empty() && crate::vcs_ops::holds_commit(cwd, &checkout.head, tip).await
    };
    has(at).await && !has(&checkout.base).await
}

/// The untrusted checkout that `cwd` works in, if it does.
async fn untrusted_in(db: &Db, cwd: &str) -> Option<Checkout> {
    let folder = resolved(cwd);
    let mut held = match held(db) {
        Ok(held) => held,
        // Better without the folder's own settings than with a stranger's.
        Err(e) => {
            tracing::error!("could not read which folders hold a fork's code: {e}");
            return Some(Checkout {
                path: folder,
                pull_request: 0,
                url: String::new(),
                branch: String::new(),
                head: String::new(),
                base: String::new(),
                own_folder: true,
            });
        }
    };
    held.retain(|c| Path::new(&folder).starts_with(&c.path));
    if let Some(own) = held.iter().find(|c| c.own_folder) {
        return Some(own.clone());
    }
    for checkout in held {
        // Another checkout inside the user's own (a worktree) is not it.
        let top = crate::vcs::toplevel(cwd).await;
        if top.is_none_or(|top| resolved(&top) != checkout.path) {
            continue;
        }
        let branch = crate::vcs::current_branch(cwd).await;
        if branch.as_ref() == Some(&checkout.branch)
            || holds_fork_code(cwd, &checkout, "HEAD").await
        {
            return Some(checkout);
        }
    }
    None
}

/// What `cwd` holds of a fork's that nobody has trusted.
pub async fn untrusted(db: &Db, cwd: &str) -> Option<VcsUntrustedFolder> {
    let checkout = untrusted_in(db, cwd).await?;
    Some(VcsUntrustedFolder {
        pull_request: checkout.pull_request,
        url: checkout.url,
    })
}

/// The database of the running server, for the git code that has no handle of
/// its own.
static DATABASE: std::sync::OnceLock<Db> = std::sync::OnceLock::new();

/// Says which database [`untrusted_here`] and [`worktree_made`] read.
pub fn set_database(db: Db) {
    let _ = DATABASE.set(db);
}

/// [`untrusted`] of the running server's folders.
pub async fn untrusted_here(cwd: &str) -> Option<VcsUntrustedFolder> {
    untrusted(DATABASE.get()?, cwd).await
}

/// A person trusts what `cwd` holds.
pub async fn trust(db: &Db, cwd: &str) -> rusqlite::Result<()> {
    let Some(checkout) = untrusted_in(db, cwd).await else {
        return Ok(());
    };
    db.with(|c| {
        c.execute(
            "UPDATE untrusted_folders SET trusted_at = ?2 WHERE path = ?1",
            params![checkout.path, crate::time_fmt::iso_now()],
        )
        .map(drop)
    })
}

/// A worktree was made at `path` from `at`: a fork's commits there are as
/// untrusted as where they came from. What was known of an earlier folder at
/// the same path is forgotten.
pub async fn worktree_made(cwd: &str, path: &str, at: &str) {
    let Some(db) = DATABASE.get() else {
        return;
    };
    made(db, cwd, path, at).await;
}

async fn made(db: &Db, cwd: &str, path: &str, at: &str) {
    forget(db, path);
    for checkout in held(db).unwrap_or_default() {
        if holds_fork_code(cwd, &checkout, at).await {
            record(
                db,
                &Checkout {
                    path: path.to_owned(),
                    own_folder: true,
                    ..checkout
                },
            );
            return;
        }
    }
}

fn forget(db: &Db, path: &str) {
    let gone = db.with(|c| {
        c.execute(
            "DELETE FROM untrusted_folders WHERE path = ?1",
            params![resolved(path)],
        )
    });
    if let Err(e) = gone {
        tracing::warn!(%path, "could not forget a folder that held a fork's code: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cwd: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// The user's checkout with a fork's branch `theirs` in it, and the
    /// checkout's record.
    fn repository() -> (std::path::PathBuf, Checkout) {
        let dir =
            std::env::temp_dir().join(format!("domovoi-folder-trust-{}", crate::util::new_uuid()));
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        run(&root, &["commit", "-q", "--allow-empty", "-m", "ours"]);
        run(&root, &["checkout", "-q", "-b", "theirs"]);
        run(&root, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
        let checkout = Checkout {
            path: root.to_string_lossy().into_owned(),
            pull_request: 7,
            url: "https://github.com/o/r/pull/7".into(),
            branch: "theirs".into(),
            head: run(&root, &["rev-parse", "HEAD"]),
            base: "refs/heads/main".into(),
            own_folder: false,
        };
        (dir, checkout)
    }

    async fn number(db: &Db, cwd: &str) -> Option<u64> {
        untrusted(db, cwd).await.map(|u| u.pull_request)
    }

    #[tokio::test]
    async fn the_users_own_checkout_is_untrusted_while_it_holds_the_forks_code() {
        let db = Db::open_in_memory().unwrap();
        let (_dir, checkout) = repository();
        let root = Path::new(&checkout.path);
        assert_eq!(number(&db, &checkout.path).await, None, "not recorded");
        record(&db, &checkout);
        assert_eq!(number(&db, &checkout.path).await, Some(7));
        let sub = root.join("sub");
        std::fs::create_dir(&sub).unwrap();
        assert_eq!(number(&db, &sub.to_string_lossy()).await, Some(7));
        // Another name for the same commits is no way out; the user's own branch is.
        run(root, &["checkout", "-q", "-b", "renamed"]);
        assert_eq!(number(&db, &checkout.path).await, Some(7));
        run(root, &["checkout", "-q", "main"]);
        assert_eq!(number(&db, &checkout.path).await, None);
        // Merged: the code is the repository's own.
        run(root, &["merge", "-q", "--ff-only", "theirs"]);
        assert_eq!(number(&db, &checkout.path).await, None);
    }

    #[tokio::test]
    async fn trust_is_for_the_pull_request_a_person_saw() {
        let db = Db::open_in_memory().unwrap();
        let (_dir, checkout) = repository();
        record(&db, &checkout);
        trust(&db, &checkout.path).await.unwrap();
        assert_eq!(number(&db, &checkout.path).await, None);
        record(&db, &checkout);
        assert_eq!(number(&db, &checkout.path).await, None, "checked out again");
        let moved = Checkout {
            head: "0".repeat(40),
            ..checkout.clone()
        };
        record(&db, &moved);
        assert_eq!(number(&db, &checkout.path).await, Some(7), "new commits");
    }

    #[tokio::test]
    async fn a_worktree_of_the_forks_commits_is_as_untrusted() {
        let db = Db::open_in_memory().unwrap();
        let (dir, checkout) = repository();
        let root = Path::new(&checkout.path);
        record(&db, &checkout);
        let tree = |name: &str, at: &str| {
            let path = dir.join(name).to_string_lossy().into_owned();
            run(root, &["worktree", "add", "-q", "-b", name, &path, at]);
            path
        };
        let (theirs, ours) = (tree("a", "theirs"), tree("b", "main"));
        made(&db, &checkout.path, &theirs, "theirs").await;
        made(&db, &checkout.path, &ours, "main").await;
        assert_eq!(number(&db, &theirs).await, Some(7));
        assert_eq!(number(&db, &ours).await, None);
        // Its folder was made for that code: it stays untrusted whatever is checked out.
        run(Path::new(&theirs), &["checkout", "-q", "--detach", "main"]);
        assert_eq!(number(&db, &theirs).await, Some(7));
        // The user's own checkout is judged apart.
        trust(&db, &theirs).await.unwrap();
        assert_eq!(number(&db, &theirs).await, None);
        assert_eq!(number(&db, &checkout.path).await, Some(7));
        made(&db, &checkout.path, &theirs, "main").await;
        assert_eq!(number(&db, &theirs).await, None);
    }
}
