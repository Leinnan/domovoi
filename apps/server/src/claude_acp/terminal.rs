//! Going on with a thread in Claude Code itself: `claude --resume` in a
//! terminal of the thread, where the user works as in any other.
//!
//! One program at a time holds a Claude session. The thread's agent is closed
//! first and the thread takes no messages until the terminal ends; what was
//! said there is then read from the session's transcript into the thread.
//! Domovoi types nothing into that terminal.

use super::CLOSE_GRACE;
use crate::agent_sessions;
use crate::orchestration::commands::Orchestrator;
use crate::providers::{CLAUDE, CLAUDE_TOOL};
use crate::state::AppState;
use crate::terminal::Program;
use domovoi_model::typed::{ProviderThread, Run};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A thread whose session a terminal has.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    terminal_id: String,
    instance_id: String,
    transcript: PathBuf,
    /// How long the transcript was when the terminal took it.
    from: u64,
}

/// By thread; kept in a file too, so that what was said is read even when the
/// server stopped meanwhile.
static HELD: Mutex<BTreeMap<String, Held>> = Mutex::new(BTreeMap::new());

const FILE: &str = "claude-terminals.json";

/// Why the thread takes no message now, if a terminal has its session.
pub fn refusal(thread_id: &str) -> Option<&'static str> {
    crate::util::locked(&HELD).contains_key(thread_id).then_some(
        "This thread goes on in Claude Code in its terminal. Leave Claude Code there (/exit), then send from here again.",
    )
}

fn save(userdata: &Path) {
    let written = serde_json::to_vec(&*crate::util::locked(&HELD))
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::util::write_secret(userdata, &userdata.join(FILE), &bytes));
    if let Err(e) = written {
        tracing::warn!("the threads that go on in a terminal were not saved: {e}");
    }
}

/// `domovoi.claude.continueInTerminal`: the id of the terminal thread
/// `thread_id` goes on in, a new one unless it has one.
pub async fn open(state: &Arc<AppState>, thread_id: &str) -> Result<String, String> {
    let host = crate::adapters::HOST
        .get()
        .ok_or("The server is still starting.")?;
    let orch = &state.orchestrator;
    let _guard = orch.lock_thread(thread_id).await;
    if let Some(held) = crate::util::locked(&HELD).get(thread_id) {
        return Ok(held.terminal_id.clone());
    }
    let store = orch.store();
    let thread = store
        .app_thread(thread_id)
        .map_err(|e| e.to_string())?
        .ok_or("Unknown thread.")?;
    let runs = store.records::<Run>(thread_id).map_err(|e| e.to_string())?;
    if runs
        .iter()
        .any(|run| crate::orchestration::commands::ACTIVE_RUN.contains(&run.status.as_str()))
    {
        return Err("Claude is working. Stop the turn or let it finish first.".into());
    }
    let provider_threads = store
        .records::<ProviderThread>(thread_id)
        .map_err(|e| e.to_string())?;
    let current = provider_threads
        .iter()
        .find(|pt| Some(&pt.id) == thread.active_provider_thread_id.as_ref())
        .filter(|pt| pt.driver.as_str() == CLAUDE)
        .ok_or("This thread is not Claude's.")?;
    if !current.model_service.is_native() {
        return Err("This thread runs on another model service, which Claude Code in a terminal does not know.".into());
    }
    if current
        .pending_background_tasks
        .as_ref()
        .is_some_and(|tasks| !tasks.is_empty())
    {
        return Err("Claude still has work in the background, which this would end. Stop it or let it finish first.".into());
    }
    let session = current
        .native_thread_ref
        .as_ref()
        .and_then(|native| native.native_id.as_deref())
        .ok_or("Claude has not worked in this thread yet.")?
        .to_owned();
    let instance = current.provider_instance_id.to_string();
    let transcript = transcript(&super::config_dir(&instance), &session)
        .ok_or("Claude Code has no record of this thread's session.")?;
    let cwd = host.thread_cwd(thread_id)?;
    let program = program(&instance, &session)?;

    host.drop_thread_process(thread_id).await;
    let from = std::fs::metadata(&transcript)
        .map_err(|e| format!("Claude Code's record of this thread is not readable: {e}"))?
        .len();
    let terminal_id = format!("claude-{}", crate::util::new_uuid());
    let (_, mut events) = state
        .terminals
        .run(
            Some(thread_id),
            &terminal_id,
            "Claude Code",
            Some(&cwd),
            &program,
        )
        .map_err(|e| format!("Claude Code did not start: {}", e.0))?;
    crate::util::locked(&HELD).insert(
        thread_id.to_owned(),
        Held {
            terminal_id: terminal_id.clone(),
            instance_id: instance,
            transcript,
            from,
        },
    );
    save(&state.paths.userdata);
    let (state, thread_id) = (state.clone(), thread_id.to_owned());
    tokio::spawn(async move {
        super::sign_in::ended(&mut events).await;
        // Its last lines are on disk once it is gone; the pump says so as soon
        // as the terminal closes.
        tokio::time::sleep(CLOSE_GRACE.min(std::time::Duration::from_millis(500))).await;
        bring_back(&state.orchestrator, &state.paths.userdata, &thread_id).await;
    });
    Ok(terminal_id)
}

/// The user's own `claude`, else the one in Domovoi's runtime, with the
/// instance's environment. The billing guard is for what Domovoi runs; this
/// is the user's own session.
fn program(instance: &str, session: &str) -> Result<Program, String> {
    let launch = super::launch_for(
        &crate::model_services::claude::anthropic_binding(),
        instance,
        false,
        false,
    )?;
    let resume = ["--resume", session].map(str::to_owned);
    let (path, args) = match crate::providers::executable(CLAUDE_TOOL) {
        Ok(claude) => (claude.to_string_lossy().into_owned(), resume.to_vec()),
        Err(_) => (
            launch.program,
            std::iter::once("--cli".to_owned()).chain(resume).collect(),
        ),
    };
    Ok(Program {
        path,
        args,
        env: launch.env,
        remove_env: launch.remove_env,
    })
}

/// The transcript of `session` under the config folder: Claude Code names its
/// folder after the project's path, in a way of its own.
fn transcript(config_dir: &Path, session: &str) -> Option<PathBuf> {
    // The id is the agent's: it names a file, never a path.
    if session.is_empty()
        || !session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let name = format!("{session}.jsonl");
    std::fs::read_dir(config_dir.join("projects"))
        .ok()?
        .flatten()
        .map(|project| project.path().join(&name))
        .find(|path| path.is_file())
}

/// Reads what was said in the thread's terminal into the thread, which takes
/// messages again.
async fn bring_back(orch: &Orchestrator, userdata: &Path, thread_id: &str) {
    let _guard = orch.lock_thread(thread_id).await;
    let Some(held) = crate::util::locked(&HELD).get(thread_id).cloned() else {
        return;
    };
    let read = {
        let held = held.clone();
        tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::open(&held.transcript)?;
            file.seek(std::io::SeekFrom::Start(held.from))?;
            let mut said = Vec::new();
            file.read_to_end(&mut said)?;
            std::io::Result::Ok(String::from_utf8_lossy(&said).into_owned())
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)))
    };
    let written = read.map_err(|e| e.to_string()).and_then(|said| {
        agent_sessions::add_from_terminal(
            orch.store(),
            thread_id,
            &held.instance_id,
            &format!("terminal:{}", held.from),
            &said,
        )
    });
    match written {
        Ok(count) => tracing::info!(%thread_id, count, "messages brought back from Claude Code"),
        Err(e) => {
            tracing::warn!(%thread_id, "what was said in Claude Code was not brought back: {e}");
        }
    }
    // Check the transcript tail for worktree changes made while in the terminal.
    let transcript_path = held.transcript.clone();
    if let Ok(Some(loc)) = tokio::task::spawn_blocking(move || {
        agent_sessions::read_location_from_path(&transcript_path, agent_sessions::Source::Claude)
    })
    .await
    {
        let signal = if loc.explicit_state {
            crate::workspace_identity::Signal::TranscriptState
        } else {
            crate::workspace_identity::Signal::TranscriptCwd
        };
        let _ = crate::workspace_identity::observe(
            orch,
            thread_id,
            Path::new(&loc.cwd),
            signal,
            false,
        )
        .await;
    }
    crate::util::locked(&HELD).remove(thread_id);
    save(userdata);
}

/// At startup: the terminals went with the last server; what was said in them
/// is read now.
pub async fn recover(orch: &Orchestrator, userdata: &Path) {
    let Ok(bytes) = std::fs::read(userdata.join(FILE)) else {
        return;
    };
    let held: BTreeMap<String, Held> = serde_json::from_slice(&bytes).unwrap_or_default();
    let threads: Vec<String> = held.keys().cloned().collect();
    *crate::util::locked(&HELD) = held;
    for thread in threads {
        bring_back(orch, userdata, &thread).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transcript_is_found_by_its_session_alone() {
        let dir = std::env::temp_dir().join(format!("domovoi-{}", crate::util::new_uuid()));
        let project = dir.join("projects").join("-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("s-1.jsonl"), "").unwrap();
        assert_eq!(transcript(&dir, "s-1"), Some(project.join("s-1.jsonl")));
        assert_eq!(transcript(&dir, "s-2"), None);
        assert_eq!(transcript(&dir, "../-w/s-1"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
