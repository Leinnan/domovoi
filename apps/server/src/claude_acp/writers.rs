//! Another Claude Code that has a thread's session open. Each running Claude
//! Code writes `<config>/sessions/<pid>.json` with its session and what it
//! does; two that write to one session lose parts of it. The format is Claude
//! Code's own and not documented, so what cannot be read counts as nobody.
//!
//! Only `<pid>.json` is read. The `.key` files beside them are secrets of the
//! processes there and are never opened, and nothing is written.

use serde::Deserialize;
use std::path::Path;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// How much later than its record says a process may have started: the two
/// clocks round differently. A process that took over the number of one that
/// ended started later than that.
const CLOCK_SLACK_SECS: u64 = 2;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    session_id: String,
    /// When the process started, in ms.
    started_at: u64,
    #[serde(default)]
    status: Option<String>,
    /// How it was started: `cli` in a terminal, `sdk-ts` by the adapter.
    #[serde(default)]
    entrypoint: Option<String>,
}

/// What another Claude Code does with a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    /// It works, or waits for an answer in the middle of a turn.
    Busy,
    /// It has the session open.
    Idle,
}

/// Why a turn does not start while another Claude Code works on its session.
pub const BUSY: &str = "Another Claude Code is working in this conversation right now, and two at once would lose parts of it. Send this again when it is done, or fork this thread to go on in a copy.";

/// What a turn says that goes on while another Claude Code has the session open.
pub const OPEN_ELSEWHERE: &str = "Another Claude Code also has this conversation open. It does not see what is said here: leave it there before you write to it again, or parts of the conversation may be lost.";

/// The live process `pid` as far as a record of it is judged.
struct Process {
    started_secs: u64,
    /// This server started it, or something it started did.
    ours: bool,
}

/// What another Claude Code does with `session`, whose account is in the
/// folder `config`.
pub async fn other(config: std::path::PathBuf, session: String) -> Option<Other> {
    tokio::task::spawn_blocking(move || other_in(&config.join("sessions"), &session, live))
        .await
        .ok()
        .flatten()
}

fn other_in(
    dir: &Path,
    session: &str,
    live: impl Fn(&[u32]) -> Vec<(u32, Process)>,
) -> Option<Other> {
    let records: Vec<(u32, Record)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|file| {
            let name = file.file_name();
            let pid = name.to_str()?.strip_suffix(".json")?.parse().ok()?;
            let record: Record = serde_json::from_slice(&std::fs::read(file.path()).ok()?).ok()?;
            (record.session_id == session).then_some((pid, record))
        })
        .collect();
    if records.is_empty() {
        return None;
    }
    let pids: Vec<u32> = records.iter().map(|(pid, _)| *pid).collect();
    let live = live(&pids);
    let doing = records.iter().filter_map(|(pid, record)| {
        let (_, process) = live.iter().find(|(p, _)| p == pid)?;
        if process.started_secs > record.started_at / 1000 + CLOCK_SLACK_SECS {
            return None;
        }
        // A terminal of this server's is the user's, not the thread's agent.
        if process.ours && record.entrypoint.as_deref() != Some("cli") {
            return None;
        }
        Some(match record.status.as_deref() {
            None | Some("idle") => Other::Idle,
            Some(_) => Other::Busy,
        })
    });
    doing.reduce(|a, b| if a == Other::Busy { a } else { b })
}

/// The processes of `pids` that live.
fn live(pids: &[u32]) -> Vec<(u32, Process)> {
    let Ok(mut system) = System::new() else {
        return vec![];
    };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let server = Pid::from_u32(std::process::id());
    pids.iter()
        .filter_map(|&pid| {
            let process = system.process(Pid::from_u32(pid))?;
            let mut above = process.parent();
            // As deep as a tree of processes goes: a loop in it ends too.
            let mut left = 64;
            while let Some(parent) = above.filter(|p| *p != server && left > 0) {
                above = system.process(parent).and_then(|p| p.parent());
                left -= 1;
            }
            Some((
                pid,
                Process {
                    started_secs: process.start_time(),
                    ours: above == Some(server),
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn folder(files: &[(&str, Value)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-writers-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, content) in files {
            std::fs::write(dir.join(name), content.to_string()).unwrap();
        }
        dir
    }

    fn record(session: &str, status: &str, entrypoint: &str) -> Value {
        json!({ "pid": 1, "sessionId": session, "startedAt": 1_000_000, "status": status, "entrypoint": entrypoint, "cwd": "/w" })
    }

    fn processes(all: &[(u32, u64, bool)]) -> impl Fn(&[u32]) -> Vec<(u32, Process)> {
        move |pids| {
            all.iter()
                .filter(|(pid, ..)| pids.contains(pid))
                .map(|&(pid, started_secs, ours)| (pid, Process { started_secs, ours }))
                .collect()
        }
    }

    #[test]
    fn a_live_claude_of_someone_elses_has_the_session() {
        let dir = folder(&[
            ("10.json", record("s", "idle", "cli")),
            ("11.json", record("s", "waiting", "claude-desktop")),
            ("12.json", record("other", "busy", "cli")),
            ("13.json", json!("not a record")),
            ("10.abc.key", json!("secret")),
        ]);
        let of = |all: &[(u32, u64, bool)]| other_in(&dir, "s", processes(all));
        assert_eq!(of(&[(10, 1000, false)]), Some(Other::Idle));
        assert_eq!(
            of(&[(10, 1000, false), (11, 1000, false)]),
            Some(Other::Busy),
            "one that works is what matters"
        );
        assert_eq!(of(&[(12, 1000, false)]), None, "another session");
        assert_eq!(of(&[]), None, "no longer running");
        assert_eq!(of(&[(11, 9000, false)]), None, "a reused process number");
        assert_eq!(of(&[(11, 1000, true)]), None, "the thread's own agent");
        assert_eq!(
            of(&[(10, 1000, true)]),
            Some(Other::Idle),
            "a terminal of this server's"
        );
        let nowhere = dir.join("missing");
        assert_eq!(other_in(&nowhere, "s", processes(&[])), None);
    }

    #[cfg(unix)]
    #[test]
    fn this_machines_processes_are_told_apart() {
        let mut child = crate::process::blocking_command("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let (own, parent) = (child.id(), std::os::unix::process::parent_id());
        let found = live(&[own, parent, u32::MAX - 1]);
        let _ = child.kill();
        let _ = child.wait();
        let of = |pid| found.iter().find(|(p, _)| *p == pid).map(|(_, p)| p);
        assert!(of(own).unwrap().ours);
        assert!(!of(parent).unwrap().ours);
        assert!(of(own).unwrap().started_secs > 1_700_000_000);
        assert_eq!(found.len(), 2);
    }
}
