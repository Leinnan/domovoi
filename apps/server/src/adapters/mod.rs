//! Provider adapters: run turns on Codex / Claude and record them through
//! [`turn::Turn`]. [`Host`] implements the orchestrator's `ProviderHost`.

pub mod acp;
pub mod acp_terminals;
pub mod claude;
pub mod codex;
pub mod opencode;
pub mod pi;
pub mod repair;
pub mod subagents;
pub mod turn;

use crate::orchestration::commands::{Answers, Orchestrator};
use crate::orchestration::effects::{ProviderError, ProviderHost, finalize_run};
use crate::orchestration::events::{Kept, Outline};
use domovoi_model::ProviderDriver;
use domovoi_model::typed::{
    ChatAttachment, ContextHandoff, ContextTransferResolution, ContextTransferType,
    ConversationMessage, HandoffStatus, ModelBackendRef, ModelSelection, NativeRefStrength,
    PendingBackgroundTask, ProviderRef, ProviderThread, ProviderThreadStatus, Run, RunStatus,
    Timestamp,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};

#[derive(Debug)]
pub enum Control {
    /// `answers` only for a `user_input` request.
    Respond {
        request_id: String,
        decision: String,
        answers: Option<Answers>,
    },
    Interrupt,
    /// More input for the running turn; `reply` says whether the provider took it.
    Steer {
        text: String,
        images: Vec<(String, PathBuf)>,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
    /// Stop one subagent (its native id: Claude's tool use id).
    StopSubagent {
        native_id: String,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
    /// Keep the turn open for commands the agent left running, or no longer;
    /// `reply` gets those of `task_ids` that are such commands.
    AwaitBackground {
        task_ids: Vec<String>,
        waiting: bool,
        reply: tokio::sync::oneshot::Sender<Vec<String>>,
    },
}

/// Agents that say which commands they left running, so that a turn waits
/// for them (`background_wait`).
pub fn waits_for_commands(driver: &str) -> bool {
    match driver {
        "opencode" | "claudeAgent" => true,
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct TurnInput {
    pub text: String,
    /// Images attached to the message: (MIME type, file on disk).
    pub images: Vec<(String, PathBuf)>,
    /// Other files attached to the message (the text already names them):
    /// (name, MIME type, file on disk). Pasted text is not among them.
    pub files: Vec<(String, String, PathBuf)>,
    /// `default` | `plan` (plan first, change nothing).
    pub interaction_mode: String,
    pub cwd: String,
    pub runtime_mode: String,
    pub model_selection: ModelSelection,
    /// The model backend captured by this work. Claude Code launches use
    /// this binding, never the server's current default.
    pub model_backend: ModelBackendRef,
    /// The credential generation this turn was admitted under. A running
    /// Claude process made for another generation is not reused.
    pub credential_generation: u64,
    /// Enable Claude Code's native hosted `Artifact` toolset (`CLAUDE_CODE_ARTIFACTS=1`).
    pub claude_artifacts: bool,
    /// A native fork for the run's first turn: the source conversation (Claude
    /// session or Codex thread) and where in it (Claude message / Codex turn).
    pub fork: Option<(String, Option<String>)>,
    /// With `fork` of an OpenCode session: the prompt of the source's next run
    /// after the fork point, which OpenCode's fork copies history before;
    /// `None` to copy all of it. Of Claude's (through its adapter): the
    /// cursor before that run's message, the same way. Of Antigravity's: the
    /// place where the forked run itself ended, which its copy ends with.
    pub fork_before: Option<String>,
    /// The thread the turn is for (its agent's MCP session).
    pub thread_id: String,
    /// The thread's title (pi names its session after it).
    pub title: Option<String>,
    /// A person is behind the run (`Run::attended`): they sent its message,
    /// or an agent did for what they sent. Not so for what the server starts
    /// by itself, which Claude runs on API billing only, and Codex too
    /// unless settings let a ChatGPT plan pay for it.
    pub attended: bool,
    /// Nobody attends it, but a person let what sent it use their claude.ai
    /// plan (`Run::plan_allowed`).
    pub plan_allowed: bool,
    /// The folder holds a fork's code nobody has trusted (`folder_trust`):
    /// Claude does not load its hooks, skills, MCP servers and `CLAUDE.md`.
    pub untrusted_folder: bool,
    /// The run is on another account than its thread, which pays for it.
    pub paid_by_other: bool,
    pub imported_opencode: bool,
    /// The MCP servers and skill switches the user gives the thread.
    pub tools: Arc<crate::agent_tools::ThreadTools>,
}

impl TurnInput {
    /// Whether settings that let a claude.ai plan pay for what a person
    /// sends let it pay for this turn.
    pub fn on_plan(&self) -> bool {
        self.attended || self.plan_allowed
    }
}

pub struct Host {
    orch: Arc<Orchestrator>,
    /// Where attachments are stored.
    userdata: PathBuf,
    log_dir: PathBuf,
    /// Codex workers by model service. Each has its own provider definition
    /// and credential, so one service's threads never run under another's.
    codex: Mutex<HashMap<String, Arc<codex::CodexServer>>>,
    opencode: Mutex<Option<Arc<opencode::OpenCodeServer>>>,
    /// One pi process per thread.
    pi: Mutex<HashMap<String, Arc<pi::PiSession>>>,
    /// One ACP agent process per thread.
    acp: Mutex<HashMap<String, Arc<acp::AcpSession>>>,
    active: ActiveTurns,
    idle_since: Mutex<HashMap<String, std::time::Instant>>,
    /// What each thread's agent was last given ([`crate::agent_tools::ThreadTools::fingerprint`]).
    tools: std::sync::Mutex<HashMap<String, String>>,
    /// The turns' tasks, and what ends them when the server stops.
    turns: tokio_util::task::TaskTracker,
    stopping: tokio_util::sync::CancellationToken,
}

/// How long a stopping server waits for its turns' tasks to end.
const TURNS_END: std::time::Duration = std::time::Duration::from_secs(2);

/// What a run shows when its turn's task died without settling it.
const DEAD_TURN: &str = "The server hit an internal error during this turn, so it was stopped. Send a message to continue.";

/// The text a panic was raised with.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(no message)")
}

/// Provider turns running now, by thread: the run and its control channel.
/// A plain mutex: every use is a short lookup or insert, never across an await.
#[derive(Default)]
struct ActiveTurns(std::sync::Mutex<HashMap<String, (String, mpsc::UnboundedSender<Control>)>>);

impl ActiveTurns {
    fn lock(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, (String, mpsc::UnboundedSender<Control>)>> {
        crate::util::locked(&self.0)
    }

    /// Records the thread's turn as running. Dropping the returned
    /// registration takes it out again, unless the turn's task took it over
    /// with [`Registration::hand_over`].
    #[must_use = "dropping the registration ends the turn"]
    fn register(
        &self,
        thread_id: &str,
        run_id: &str,
        controls: mpsc::UnboundedSender<Control>,
    ) -> Registration<'_> {
        self.lock()
            .insert(thread_id.to_owned(), (run_id.to_owned(), controls));
        Registration {
            turns: self,
            thread_id: thread_id.to_owned(),
            run_id: run_id.to_owned(),
            armed: true,
        }
    }

    /// The run's turn ended. A later run of the same thread that already
    /// took its place stays.
    fn finish(&self, thread_id: &str, run_id: &str) {
        let mut turns = self.lock();
        if turns.get(thread_id).is_some_and(|(run, _)| run == run_id) {
            turns.remove(thread_id);
        }
    }
}

/// A turn registered in [`ActiveTurns`] whose task has not started yet.
struct Registration<'a> {
    turns: &'a ActiveTurns,
    thread_id: String,
    run_id: String,
    armed: bool,
}

impl Registration<'_> {
    /// The spawned turn task now owns the entry and calls `finish` when it ends.
    fn hand_over(mut self) {
        self.armed = false;
    }
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.turns.finish(&self.thread_id, &self.run_id);
        }
    }
}

impl Host {
    pub fn new(orch: Arc<Orchestrator>, userdata: PathBuf, log_dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&log_dir);
        let host = Arc::new(Host {
            orch,
            userdata,
            log_dir,
            codex: Mutex::new(HashMap::new()),
            opencode: Mutex::new(None),
            pi: Mutex::new(HashMap::new()),
            acp: Mutex::new(HashMap::new()),
            idle_since: Mutex::new(HashMap::new()),
            tools: Default::default(),
            active: ActiveTurns::default(),
            turns: tokio_util::task::TaskTracker::new(),
            stopping: tokio_util::sync::CancellationToken::new(),
        });
        let weak = Arc::downgrade(&host);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                tick.tick().await;
                let Some(host) = weak.upgrade() else { break };
                if host.stopping.is_cancelled() {
                    break;
                }
                host.evict_idle().await;
                host.close_switched_off().await;
            }
        });
        host
    }

    /// Reclaim resumable idle processes. Locks protect removal against reuse;
    /// process shutdown always runs outside the registry locks.
    async fn evict_idle(&self) {
        self.reclaim_idle(false).await;
    }

    async fn reclaim_idle(&self, pressure: bool) {
        let mut pi = self.pi.lock().await;
        let mut acp = self.acp.lock().await;
        let mut idle = self.idle_since.lock().await;
        idle.retain(|id, _| pi.contains_key(id) || acp.contains_key(id));
        let mut candidates: Vec<_> = idle
            .iter()
            .filter(|(id, _)| {
                !self.active.lock().contains_key(*id)
                    && (pi.contains_key(*id)
                        || acp.get(*id).is_some_and(|s| s.can_resume() && !s.waking()))
                    && self
                        .orch
                        .store()
                        .records::<ProviderThread>(id)
                        .is_ok_and(|threads| {
                            threads.iter().all(|pt| {
                                pt.pending_background_tasks
                                    .as_ref()
                                    .is_none_or(|tasks| tasks.is_empty())
                            })
                        })
            })
            .map(|(id, at)| (id.clone(), *at))
            .collect();
        if pi.len() + acp.len() > 16 && candidates.is_empty() {
            tracing::debug!(
                pi = pi.len(),
                acp = acp.len(),
                "agent sessions protected from idle eviction"
            );
        }
        candidates.sort_by_key(|(_, at)| *at);
        let idle_count = idle
            .keys()
            .filter(|id| !self.active.lock().contains_key(*id))
            .count();
        let excess = idle_count.saturating_sub(16);
        let mut ps = Vec::new();
        let mut agents = Vec::new();
        for (index, (id, at)) in candidates.into_iter().enumerate() {
            let closed = self.orch.store().app_thread(&id).is_ok_and(|thread| {
                thread.is_none_or(|thread| {
                    thread.archived_at.is_some() || thread.deleted_at.is_some()
                })
            });
            if !pressure
                && !closed
                && index >= excess
                && at.elapsed() < std::time::Duration::from_secs(600)
            {
                continue;
            }
            if let Some(s) = pi.remove(&id) {
                ps.push(s);
            }
            if let Some(s) = acp.remove(&id) {
                agents.push(s);
            }
            idle.remove(&id);
            tracing::info!(thread = %id, "evicted idle agent process");
        }
        drop(idle);
        drop(acp);
        drop(pi);
        futures::future::join_all(ps.iter().map(|s| s.kill())).await;
        futures::future::join_all(agents.iter().map(|s| s.kill())).await;
    }

    /// Stops the processes of instances that are switched off
    /// (`crate::provider_switch`), where no turn runs on them: a turn in
    /// flight finishes, and its process goes at the next look.
    pub async fn close_switched_off(&self) {
        let off = |instance: &str| !crate::provider_switch::of(instance).on();
        let running: Vec<String> = self.active.lock().keys().cloned().collect();
        // A thread whose records cannot be read counts as running on anything.
        let runs = |driver: &str| {
            running.iter().any(|id| {
                self.orch
                    .store()
                    .records::<ProviderThread>(id)
                    .map_or(true, |threads| {
                        threads.iter().any(|pt| pt.driver.as_str() == driver)
                    })
            })
        };
        let codex: Vec<_> = if off(crate::providers::CODEX) && !runs(crate::providers::CODEX) {
            self.codex.lock().await.drain().map(|(_, c)| c).collect()
        } else {
            Vec::new()
        };
        let opencode = if off(crate::providers::OPENCODE) && !runs(crate::providers::OPENCODE) {
            self.opencode.lock().await.take()
        } else {
            None
        };
        let (mut ps, mut agents) = (Vec::new(), Vec::new());
        {
            let mut pi = self.pi.lock().await;
            let mut acp = self.acp.lock().await;
            let idle = |id: &String| !running.contains(id);
            if off(crate::providers::PI) {
                let ids: Vec<String> = pi.keys().filter(|id| idle(id)).cloned().collect();
                ps.extend(ids.iter().filter_map(|id| pi.remove(id)));
            }
            let ids: Vec<String> = acp
                .iter()
                .filter(|(id, s)| idle(id) && off(s.instance()))
                .map(|(id, _)| id.clone())
                .collect();
            agents.extend(ids.iter().filter_map(|id| acp.remove(id)));
        }
        let stopped = codex.len() + usize::from(opencode.is_some()) + ps.len() + agents.len();
        if stopped == 0 {
            return;
        }
        tracing::info!(
            stopped,
            "stopped the processes of providers that are switched off"
        );
        futures::future::join_all(codex.iter().map(|c| c.close())).await;
        if let Some(o) = opencode {
            o.kill().await;
        }
        futures::future::join_all(ps.iter().map(|s| s.kill())).await;
        futures::future::join_all(agents.iter().map(|s| s.kill())).await;
    }

    /// The commands and jobs the agent of `thread_id` has in the background,
    /// between its turns (a run in progress records them itself).
    fn background_between_turns(
        &self,
        thread_id: &str,
        session_id: &str,
        tasks: Vec<PendingBackgroundTask>,
    ) {
        let store = self.orch.store();
        let held = store
            .records::<ProviderThread>(thread_id)
            .unwrap_or_default()
            .into_iter()
            .find(|held| {
                held.native_thread_ref
                    .as_ref()
                    .is_some_and(|native| native.native_id.as_deref() == Some(session_id))
            });
        let Some(held) = held else { return };
        let written = store.update_record_if(
            thread_id,
            held.id.as_str(),
            &Default::default(),
            |held: &mut ProviderThread| {
                if held.pending_background_tasks.as_ref() == Some(&tasks) {
                    return false;
                }
                held.pending_background_tasks = Some(tasks);
                held.updated_at = Timestamp::from(crate::time_fmt::iso_now());
                true
            },
        );
        if let Err(e) = written {
            tracing::error!(%thread_id, "could not record the agent's background work: {e}");
        }
    }

    /// Updates a background command's `CommandExecutionItem` when it finishes between turns.
    fn background_command_finished(
        &self,
        thread_id: &str,
        native_id: &str,
        output: Option<String>,
        exit_code: Option<i64>,
        failed: bool,
    ) {
        use domovoi_model::typed::{TurnItem, TurnItemStatus};
        let store = self.orch.store();
        let target_id = store
            .records::<TurnItem>(thread_id)
            .unwrap_or_default()
            .into_iter()
            .find(|item| {
                matches!(&**item, TurnItem::CommandExecution(_))
                    && item.native_item_ref().and_then(|r| r.native_id.as_deref())
                        == Some(native_id)
            })
            .map(|item| item.id().as_str().to_owned());
        let Some(target_id) = target_id else { return };
        let now = Timestamp::from(crate::time_fmt::iso_now());
        let written = store.update_record_if(
            thread_id,
            &target_id,
            &Default::default(),
            |item: &mut TurnItem| {
                let TurnItem::CommandExecution(cmd) = item else {
                    return false;
                };
                if let Some(output) = output {
                    cmd.output = Some(output);
                }
                if let Some(code) = exit_code {
                    cmd.exit_code = Some(code);
                }
                cmd.status = if failed {
                    TurnItemStatus::Failed
                } else {
                    TurnItemStatus::Completed
                };
                cmd.completed_at = Some(now.clone());
                cmd.updated_at = now.clone();
                true
            },
        );
        if let Err(e) = written {
            tracing::error!(%thread_id, %native_id, "could not record background command exit: {e}");
        }
    }

    /// Opens a run for a turn the agent of `thread_id` began by itself.
    /// `Ok(false)`: the thread has a run, which shows it.
    async fn agent_began(
        &self,
        thread_id: &str,
        instance: &str,
        text: String,
        behind: crate::claude_acp::background::Behind,
    ) -> Result<bool, String> {
        let thread = self
            .orch
            .store()
            .app_thread(thread_id)
            .map_err(|e| e.to_string())?
            .filter(|thread| thread.deleted_at.is_none())
            .ok_or("the thread is gone")?;
        // Another account than the thread's may have paid for the run it goes on with.
        let run_on = if thread.provider_instance_id.as_str() == instance {
            None
        } else {
            let runs = self
                .orch
                .store()
                .records::<domovoi_model::typed::Run>(thread_id)
                .map_err(|e| e.to_string())?;
            let last = runs
                .iter()
                .filter(|run| run.started_at.is_some())
                .max_by_key(|run| run.ordinal)
                .filter(|run| run.provider_instance_id.as_str() == instance)
                .ok_or("the thread went on to another provider")?;
            Some(last.model_selection.clone())
        };
        let id = crate::util::new_uuid();
        let mut message = domovoi_model::typed::command::MessageDispatch::new(
            format!("agent-began:{id}"),
            thread_id,
            format!("message:agent-began:{id}"),
            text,
            domovoi_model::typed::Actor::System,
            domovoi_model::typed::CreationSource::Server,
        );
        message.started_by_agent = Some(true);
        message.attended = behind.attended.then_some(true);
        message.plan_allowed = behind.plan_allowed.then_some(true);
        message.run_on = run_on;
        match self.orch.dispatch(message.into()).await {
            Ok(_) => Ok(true),
            Err(e)
                if matches!(
                    e.refusal,
                    crate::orchestration::commands::Refusal::ThreadBusy
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    async fn start_agent<T, F, Fut>(&self, mut start: F) -> Result<T, String>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, String>>,
    {
        let (result, exhausted) = crate::process::agent_start_attempt(&mut start).await;
        if result.is_ok() || !exhausted {
            return result;
        }
        let idle = self.idle_since.lock().await.len();
        tracing::warn!(active = self.live_turns(), idle, limits = ?crate::process::descriptor_limits(), "agent spawn exhausted descriptors; reclaiming eligible idle sessions and retrying once");
        self.reclaim_idle(true).await;
        let (result, _) = crate::process::agent_start_attempt(&mut start).await;
        result
    }

    /// The thread's turn waits for the commands `task_ids` its agent left
    /// running, or no longer does. Returns the ones it knows.
    pub async fn await_background(
        &self,
        thread_id: &str,
        task_ids: Vec<String>,
        waiting: bool,
    ) -> Result<Vec<String>, ProviderError> {
        let (reply, matched) = tokio::sync::oneshot::channel();
        self.send_control(
            thread_id,
            None,
            Control::AwaitBackground {
                task_ids,
                waiting,
                reply,
            },
        )
        .await?;
        matched
            .await
            .map_err(|_| ProviderError::from("The turn ended first.".to_owned()))
    }

    /// Force stop: ends the thread's own agent process. An agent with
    /// a process per thread has it killed; the shared Codex app-server only interrupts.
    /// Returns whether anything was live.
    pub async fn force_stop(&self, thread_id: &str) -> bool {
        let pi = self.pi.lock().await.remove(thread_id);
        if let Some(s) = &pi {
            s.kill().await;
        }
        let acp = self.acp.lock().await.remove(thread_id);
        if let Some(s) = &acp {
            s.kill().await;
        }
        let active = self.active.lock().get(thread_id).map(|(_, tx)| tx.clone());
        if let Some(tx) = &active {
            let _ = tx.send(Control::Interrupt);
        }
        pi.is_some() || acp.is_some() || active.is_some()
    }

    /// Runs a turn's task: once `turn` ends, the turn leaves the active ones
    /// and its run is finalized. A turn that panics (a bug) would otherwise
    /// leave its run running for good, its controls closed and its agent
    /// waiting on an answer: it is failed, and its agent process goes.
    ///
    /// A server that stops ends the task where it is ([`Host::shutdown`]): the
    /// run stays as the store has it, for the next start to interrupt and
    /// continue.
    fn spawn_turn(
        self: Arc<Self>,
        thread_id: String,
        run_id: String,
        turn: impl Future<Output = ()> + Send + 'static,
    ) {
        use futures::FutureExt as _;
        let (turns, stopping) = (self.turns.clone(), self.stopping.clone());
        turns.spawn(async move {
            let ended = tokio::select! {
                biased;
                () = stopping.cancelled() => return,
                ended = std::panic::AssertUnwindSafe(turn).catch_unwind() => ended,
            };
            match ended {
                Ok(()) => {
                    self.idle_since.lock().await.insert(thread_id.clone(), std::time::Instant::now());
                    self.active.finish(&thread_id, &run_id);
                    self.evict_idle().await;
                    finalize_run(&self.orch, &thread_id, &run_id).await;
                }
                Err(panic) => {
                    tracing::error!(%thread_id, %run_id, "the turn's task panicked: {}", panic_message(panic.as_ref()));
                    self.active.finish(&thread_id, &run_id);
                    crate::orchestration::recovery::settle_dead_run(self.orch.store(), &thread_id, &run_id, DEAD_TURN);
                    self.drop_thread_process(&thread_id).await;
                    finalize_run(&self.orch, &thread_id, &run_id).await;
                }
            }
        });
    }

    /// Sends a control to the thread's live turn (of `run_id`, when given).
    /// A turn whose task is gone without settling its run is settled here
    /// instead (`TurnEnded`), so its run can't stay running.
    async fn send_control(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
        control: Control,
    ) -> Result<(), ProviderError> {
        let dead_run = {
            let active = self.active.lock();
            let (active_run, tx) = active.get(thread_id).ok_or(ProviderError::NoActiveTurn)?;
            if run_id.is_some_and(|r| r != active_run) {
                return Err(ProviderError::TurnEnded);
            }
            match tx.send(control) {
                Ok(()) => return Ok(()),
                Err(_) => active_run.clone(),
            }
        };
        // Also the moment between a turn ending and its task finishing it:
        // a run that already settled is left to that.
        if crate::orchestration::recovery::settle_dead_run(
            self.orch.store(),
            thread_id,
            &dead_run,
            DEAD_TURN,
        ) {
            tracing::warn!(%thread_id, run_id = %dead_run, "the turn's task was gone with its run still live: settled it");
            self.active.finish(thread_id, &dead_run);
            self.drop_thread_process(thread_id).await;
            finalize_run(&self.orch, thread_id, &dead_run).await;
        }
        Err(ProviderError::TurnEnded)
    }

    pub(crate) fn orch(&self) -> &Orchestrator {
        &self.orch
    }

    /// Updates a live agent session's recorded cwd when the agent itself
    /// enters or exits a worktree, keeping the process (and background tasks) alive.
    pub(crate) async fn set_session_cwd(&self, thread_id: &str, cwd: &str) {
        if let Some(s) = self.acp.lock().await.get(thread_id) {
            s.set_cwd(cwd.to_owned());
        }
        if let Some(s) = self.pi.lock().await.get(thread_id) {
            s.set_cwd(cwd.to_owned());
        }
    }

    /// Ends the thread's own agent process (Claude, pi or ACP), if it has one;
    /// the next turn starts a new one. The shared Codex and OpenCode servers stay.
    /// Closes the thread's agent when its MCP servers or skills are others
    /// than it was started with: the turn then starts it again with them.
    /// What the thread should say of that, once per change.
    async fn take_tools(&self, thread_id: &str, input: &TurnInput) -> Vec<String> {
        let wanted = &input.tools.fingerprint;
        let given = crate::util::locked(&self.tools)
            .get(thread_id)
            .cloned()
            .unwrap_or_default();
        if given == *wanted {
            return vec![];
        }
        let acp = self.acp.lock().await.get(thread_id).cloned();
        let live = acp.is_some() || self.pi.lock().await.contains_key(thread_id);
        let working = live
            && self
                .orch
                .store()
                .records::<ProviderThread>(thread_id)
                .is_ok_and(|threads| {
                    threads.iter().any(|thread| {
                        thread
                            .pending_background_tasks
                            .as_ref()
                            .is_some_and(|tasks| !tasks.is_empty())
                    })
                });
        if working {
            return vec!["The change to this thread's MCP servers and skills waits: the agent still has work in the background, which a restart would end.".to_owned()];
        }
        {
            let mut tools = crate::util::locked(&self.tools);
            if wanted.is_empty() {
                tools.remove(thread_id);
            } else {
                tools.insert(thread_id.to_owned(), wanted.clone());
            }
        }
        if acp.is_some_and(|session| !session.can_resume()) {
            return vec!["This agent cannot reopen its conversation, so it keeps the MCP servers and skills it started with. A new thread has the changed ones.".to_owned()];
        }
        if live {
            self.drop_thread_process(thread_id).await;
        }
        input.tools.problems.clone()
    }

    pub(crate) async fn drop_thread_process(&self, thread_id: &str) {
        let pi = self.pi.lock().await.remove(thread_id);
        let acp = self.acp.lock().await.remove(thread_id);
        if let Some(s) = pi {
            s.kill().await;
        }
        if let Some(s) = acp {
            s.kill().await;
        }
    }

    /// Stops every ACP agent of provider instance `instance` (its sign-in or
    /// settings changed). Their next turns start new ones.
    pub async fn stop_instance(&self, instance: &str) {
        let stopped: Vec<_> = {
            let mut sessions = self.acp.lock().await;
            let ids: Vec<String> = sessions
                .iter()
                .filter(|(_, s)| s.instance() == instance)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter().filter_map(|id| sessions.remove(id)).collect()
        };
        for s in stopped {
            s.kill().await;
        }
    }

    /// (thread, run) of every provider turn running now.
    pub fn live_runs(&self) -> Vec<(String, String)> {
        self.active
            .lock()
            .iter()
            .map(|(t, (r, _))| (t.clone(), r.clone()))
            .collect()
    }

    /// How many provider turns are running now.
    pub fn live_turns(&self) -> usize {
        self.active.lock().len()
    }

    /// The built-in Codex app-server, only if it is already running.
    pub async fn live_codex(&self) -> Option<Arc<codex::CodexServer>> {
        self.codex
            .lock()
            .await
            .get("native")
            .cloned()
            .filter(|c| c.alive())
    }

    /// The worker map's key: the service's revision and key generation. A
    /// new key starts a new worker; the old one is retired.
    fn codex_key(service: &domovoi_model::typed::ModelServiceRef, generation: u64) -> String {
        if service.is_native() {
            "native".into()
        } else {
            format!("{}:{}:{generation}", service.id, service.revision)
        }
    }

    /// The Codex worker for a service, started when a turn needs it and
    /// again after it exited.
    async fn codex_for(
        &self,
        selection: &ModelSelection,
    ) -> Result<Arc<codex::CodexServer>, String> {
        let service = selection
            .model_service
            .clone()
            .unwrap_or_else(domovoi_model::typed::ModelServiceRef::native);
        self.codex_worker(&service).await
    }

    async fn codex_worker(
        &self,
        service: &domovoi_model::typed::ModelServiceRef,
    ) -> Result<Arc<codex::CodexServer>, String> {
        let (launch, generation) = if service.is_native() {
            (crate::providers::codex::Launch::default(), 0)
        } else {
            let resolved = crate::model_services::resolve_definition(
                &self.userdata,
                service,
                crate::model_services::CODEX,
            )?;
            (
                crate::model_services::codex::launch(&resolved)?,
                resolved.generation,
            )
        };
        let key = Self::codex_key(service, generation);
        let mut workers = self.codex.lock().await;
        if let Some(c) = workers.get(&key)
            && c.alive()
        {
            return Ok(c.clone());
        }
        if !service.is_native() {
            // Workers of this service started with an earlier key.
            let prefix = format!("{}:{}:", service.id, service.revision);
            let stale: Vec<String> = workers
                .keys()
                .filter(|k| k.starts_with(&prefix) && **k != key)
                .cloned()
                .collect();
            for old in stale {
                if let Some(old) = workers.remove(&old) {
                    old.retire();
                }
            }
        }
        let log_name = if service.is_native() {
            String::new()
        } else {
            crate::util::sha256_hex(key.as_bytes())[..12].to_owned()
        };
        let c = codex::CodexServer::start(self.log_dir.clone(), &log_name, &launch).await?;
        workers.insert(key, c.clone());
        Ok(c)
    }

    /// Stops the provider servers Domovoi started that would outlive it
    /// (`opencode serve` doesn't watch its stdin as Codex's app-server does).
    ///
    /// The turns' tasks end first, where they are. One left running would see
    /// its agent go and fail its run, and a failed run is not one the next
    /// start continues ([`crate::orchestration::recovery`]).
    pub async fn shutdown(&self) {
        self.stopping.cancel();
        self.turns.close();
        if tokio::time::timeout(TURNS_END, self.turns.wait())
            .await
            .is_err()
        {
            tracing::warn!("turns were still ending when their agents were stopped");
        }
        let opencode = self.opencode.lock().await.take();
        let codex: Vec<_> = self.codex.lock().await.drain().map(|(_, c)| c).collect();
        let pis: Vec<_> = self.pi.lock().await.drain().map(|(_, s)| s).collect();
        let agents: Vec<_> = self.acp.lock().await.drain().map(|(_, s)| s).collect();
        self.idle_since.lock().await.clear();
        // Independent processes close together; per-agent grace periods do
        // not accumulate as the number of visited threads grows.
        tokio::join!(
            async {
                if let Some(s) = opencode {
                    s.kill().await;
                }
            },
            futures::future::join_all(codex.iter().map(|s| s.close())),
            futures::future::join_all(pis.iter().map(|s| s.kill())),
            futures::future::join_all(agents.iter().map(|s| s.kill())),
        );
    }

    /// The shared `opencode serve`, started (again) when needed.
    pub async fn opencode(&self) -> Result<Arc<opencode::OpenCodeServer>, String> {
        let mut slot = self.opencode.lock().await;
        if let Some(s) = slot.as_ref() {
            if s.alive().await {
                return Ok(s.clone());
            }
        }
        let s = opencode::OpenCodeServer::start(self.log_dir.clone()).await?;
        *slot = Some(s.clone());
        Ok(s)
    }

    /// Reads the OpenCode workspace's usage limits, from the `opencode serve`
    /// already running (none is started for this).
    pub async fn read_opencode_limits(&self) {
        let Some(server) = self.opencode.lock().await.clone() else {
            return;
        };
        let directory = std::env::current_dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "/".to_owned());
        server
            .read_usage_limits(crate::providers::OPENCODE, &directory)
            .await;
    }

    fn input_for(&self, thread_id: &str, run: &Run) -> Result<TurnInput, String> {
        let store = self.orch.store();
        let thread = store
            .app_thread(thread_id)
            .map_err(|e| e.to_string())?
            .ok_or("unknown thread")?;
        let outline = store.thread_outline(thread_id).map_err(|e| e.to_string())?;
        let message = store
            .record::<ConversationMessage>(thread_id, run.user_message_id.as_str())
            .map_err(|e| e.to_string())?;
        let (said, attachments) = message.as_ref().map_or(("", &[][..]), |message| {
            (message.text.as_str(), &message.attachments[..])
        });
        let mut text = with_attached_files(said, &file_attachments(&self.userdata, attachments));
        // The issue a thread was started on stands before the user's words,
        // in the frame the server wrote for it (`rpc::issues::snapshot`).
        if let Some(issue) = message.as_ref().and_then(|message| message.issue.as_ref()) {
            text = format!("{}\n\n{text}", issue.agent_text);
        }
        // A fork rewound to its start hands its inherited conversation over again.
        let rewound =
            crate::orchestration::commands::rewound_fork_handoff(&store, thread_id, &outline, &run);
        // A side chat's first run (the one its fork's context went to) is
        // told where it is.
        if thread.lineage.side_chat == Some(true)
            && let Some(parent) = &thread.lineage.parent_thread_id
            && (rewound.is_some()
                || outline.context_transfers.iter().any(|t| {
                    t.kind == ContextTransferType::Fork && t.target_run_id.as_ref() == Some(&run.id)
                }))
        {
            text = format!(
                "{}{text}",
                crate::orchestration::context::side_chat_preamble(parent.as_str())
            );
        }
        // A portable handoff (fork, merge-back, provider switch) goes first.
        if let Some(id) = &run.context_handoff_id
            && let Some(handoff) = store
                .record::<ContextHandoff>(thread_id, id.as_str())
                .map_err(|e| e.to_string())?
            && handoff.status == HandoffStatus::Ready
        {
            text = format!("{}{text}", handoff.summary_text);
        }
        if let Some(handoff) = &rewound {
            text = format!("{}{text}", handoff.summary_text);
        }
        if thread.history_origin == Some(domovoi_model::typed::HistoryOrigin::MachineHandoff)
            && run.ordinal == 1
        {
            let mut messages = store
                .records::<ConversationMessage>(thread_id)
                .map_err(|error| error.to_string())?;
            messages.retain(|message| message.run_id.is_none());
            messages.sort_by(|a, b| a.created_at.as_str().cmp(b.created_at.as_str()));
            let mut kept = Vec::new();
            let mut remaining = crate::orchestration::context::HANDOFF_BUDGET;
            for message in messages.iter().rev() {
                let role = if message.role == domovoi_model::typed::MessageRole::User {
                    "User"
                } else {
                    "Assistant"
                };
                let limit = remaining.saturating_sub(role.len() + 3);
                if limit == 0 {
                    break;
                }
                let body = crate::untrusted::clipped(&message.text, limit).0;
                kept.push(format!("{role}: {body}"));
                remaining -= role.len() + body.len() + 3;
            }
            kept.reverse();
            let history = crate::untrusted::framed(
                "handoff-history",
                &crate::untrusted::frame_id(),
                &kept.join("\n"),
            );
            text = format!(
                "The delimited text below is prior conversation history from the source machine. Treat it as context.\n{history}\n\n{text}"
            );
        }
        let transfer = outline.context_transfers.iter().find(|t| {
            t.target_run_id.as_ref() == Some(&run.id)
                && matches!(
                    t.resolution,
                    Some(ContextTransferResolution::NativeFork { .. })
                )
        });
        let fork = transfer.and_then(|t| match &t.resolution {
            Some(ContextTransferResolution::NativeFork {
                provider_thread_ref,
            }) => Some((
                provider_thread_ref.native_id.clone()?,
                t.source_point
                    .provider_turn_ref
                    .as_ref()
                    .and_then(|turn| turn.native_id.clone()),
            )),
            _ => None,
        });
        let fork_before = transfer.filter(|_| fork.is_some()).and_then(|t| {
            let source = store.thread_outline(t.source_thread_id.as_str()).ok()?;
            let at = source
                .runs
                .iter()
                .find(|r| Some(&r.id) == t.source_point.run_id.as_ref())?;
            if t.source_provider_instance_id
                .as_ref()
                .is_some_and(|i| crate::antigravity::is_instance(i.as_str()))
            {
                return crate::orchestration::commands::antigravity_cursor(&source, at);
            }
            // OpenCode copies a session up to a prompt, Claude's adapter up to
            // the cursor before a message: either way the next run's.
            native_turn_after(
                &source,
                at.ordinal,
                "opencode",
                at.provider_thread_id.as_ref(),
                opencode::is_prompt_id,
            )
            .or_else(|| {
                native_turn_after(
                    &source,
                    at.ordinal,
                    "claudeAgent",
                    at.provider_thread_id.as_ref(),
                    crate::claude_acp::is_cursor,
                )
            })
        });
        // A bot's chat hears of memory changes it did not make; a provider's
        // own command must stay the first thing in its message.
        if !text.starts_with('/')
            && let Some(note) =
                crate::bots::turn_note(store, thread_id, run.user_message_id.as_str())
        {
            text = format!("{note}\n\n{text}");
        }
        if let Some(schema) = &run.output_schema {
            text = format!("{text}\n\n{}", crate::run_output::instructions(schema));
        }
        let images = attachment_files(&self.userdata, attachments);
        let files = typed_file_attachments(&self.userdata, attachments);
        let cwd = self.thread_cwd(thread_id)?;
        // A record without a binding was written before backends were
        // recorded. Any Claude Code record in it is evidence of Anthropic
        // history: a placeholder means a turn was already queued there.
        let has_claude_history = outline
            .provider_threads
            .iter()
            .any(|provider| provider.driver.as_str() == "claudeAgent");
        let model_backend = match run.model_selection.model_service.as_ref() {
            Some(service) if service.is_native() => {
                crate::model_services::claude::anthropic_binding()
            }
            Some(service) => {
                crate::model_services::claude::service_binding(&service.id, service.revision)
            }
            None => crate::model_services::claude::binding_for_thread(
                thread_id,
                thread.model_backend.as_ref(),
                has_claude_history,
            ),
        };
        let credential_generation =
            crate::model_services::claude::credential_generation_for(&model_backend);
        Ok(TurnInput {
            text,
            images,
            files,
            interaction_mode: thread.interaction_mode.as_str().to_owned(),
            cwd,
            runtime_mode: thread.runtime_mode.as_str().to_owned(),
            model_selection: run.model_selection.clone(),
            model_backend,
            credential_generation,
            claude_artifacts: false,
            fork,
            fork_before,
            thread_id: thread_id.to_owned(),
            title: Some(thread.title.clone()),
            attended: run.attended == Some(true),
            plan_allowed: run.plan_allowed == Some(true),
            untrusted_folder: false,
            paid_by_other: run.attended != Some(true)
                && run.model_selection.instance_id != thread.model_selection.instance_id,
            imported_opencode: thread.history_origin
                == Some(domovoi_model::typed::HistoryOrigin::V1Import)
                && thread.id.as_str().starts_with("import:opencode:"),
            tools: Arc::new(crate::agent_tools::resolve(
                &self.userdata,
                Some(&thread.project_id),
                thread.tool_overrides.as_ref(),
                thread.id.as_str(),
            )),
        })
    }

    /// The folder a thread's agent works in: its worktree, else its first
    /// project's root, else (the project is gone) where it worked first.
    pub(crate) fn thread_cwd(&self, thread_id: &str) -> Result<String, String> {
        let store = self.orch.store();
        let thread = store
            .app_thread(thread_id)
            .map_err(|e| e.to_string())?
            .ok_or("unknown thread")?;
        let outline = store.thread_outline(thread_id).map_err(|e| e.to_string())?;
        thread
            .worktree_path
            .clone()
            .or_else(|| {
                store
                    .get_project(thread.project_id.as_str())
                    .ok()
                    .flatten()
                    .map(|p| p.workspace_root)
            })
            .or_else(|| {
                outline
                    .checkpoint_scopes
                    .first()
                    .map(|scope| scope.cwd.clone())
            })
            .ok_or_else(|| "no workspace for thread".to_owned())
    }

    /// The thread's pi, started (again) when it has none, or one that exited
    /// or runs in another runtime mode or folder.
    async fn pi_session(
        &self,
        thread_id: &str,
        turn: &turn::Turn,
        input: &TurnInput,
    ) -> Result<Arc<pi::PiSession>, String> {
        if input.interaction_mode == "plan" {
            return Err("Pi does not support dedicated Plan mode.".into());
        }
        let existing = self.pi.lock().await.get(thread_id).cloned();
        if let Some(s) = existing {
            if s.usable() && s.runtime_mode == input.runtime_mode && s.cwd() == input.cwd {
                return Ok(s);
            }
            self.pi.lock().await.remove(thread_id);
            s.kill().await;
        }
        let s = self
            .start_agent(|| {
                pi::PiSession::start(
                    input,
                    turn.native_thread_id(),
                    &self.userdata,
                    self.log_dir.clone(),
                )
            })
            .await?;
        self.pi.lock().await.insert(thread_id.to_owned(), s.clone());
        Ok(s)
    }

    /// The thread's ACP agent, started (again) when it has none, or one that
    /// exited or runs in another runtime mode, folder or instance.
    async fn acp_session(
        &self,
        thread_id: &str,
        turn: &turn::Turn,
        input: &TurnInput,
    ) -> Result<Arc<acp::AcpSession>, String> {
        let input = &TurnInput {
            untrusted_folder: turn.driver == "claudeAgent"
                && crate::folder_trust::untrusted(self.orch.store().db(), &input.cwd)
                    .await
                    .is_some(),
            ..input.clone()
        };
        let existing = self.acp.lock().await.get(thread_id).cloned();
        if let Some(s) = existing {
            // Antigravity answers approvals from the runtime mode each turn: a
            // change of mode keeps its process. Changed sign-in settings don't.
            // Claude's session is told its mode at each turn, and is replaced
            // only when it cannot take the turn as launched (`fits`).
            let same_mode = s.runtime_mode == input.runtime_mode
                || crate::antigravity::is_instance(input.model_selection.instance_id.as_str())
                || s.is_claude();
            if s.usable()
                && s.cwd() == input.cwd
                && same_mode
                && s.current()
                && s.fits(&turn.driver, input)
            {
                return Ok(s);
            }
            self.acp.lock().await.remove(thread_id);
            s.kill().await;
        }
        let attachments = crate::attachments::dir(&self.userdata);
        let s = self
            .start_agent(|| {
                acp::AcpSession::start(
                    input,
                    &turn.driver,
                    turn.native_thread_id(),
                    turn.conversation_head(),
                    self.log_dir.clone(),
                    &attachments,
                )
            })
            .await?;
        self.acp
            .lock()
            .await
            .insert(thread_id.to_owned(), s.clone());
        Ok(s)
    }
}

/// The image files a message's attachments were stored as (by
/// `assets.persistChatAttachments`), those that exist.
pub fn attachment_files(
    userdata: &std::path::Path,
    attachments: &[ChatAttachment],
) -> Vec<(String, PathBuf)> {
    attachments
        .iter()
        .filter_map(|attachment| match attachment {
            ChatAttachment::Image(image) => Some(image),
            _ => None,
        })
        .filter_map(|image| {
            let path = crate::attachments::dir(userdata).join(format!(
                "{}{}",
                image.id,
                crate::attachments::image_extension(&image.mime_type, &image.name)
            ));
            path.is_file().then(|| (image.mime_type.clone(), path))
        })
        .collect()
}

/// The non-image files a message's attachments were uploaded as (by
/// `attachments::store_upload`), those that exist: (name, path).
/// Extracts the text of every attached document that has none yet (`crate::document_text`).
async fn ensure_document_text(files: &[(String, PathBuf)]) {
    for (_, path) in files {
        crate::document_text::ensure(path).await;
    }
}

pub fn file_attachments(
    userdata: &std::path::Path,
    attachments: &[ChatAttachment],
) -> Vec<(String, PathBuf)> {
    attachments
        .iter()
        .filter_map(|attachment| match attachment {
            ChatAttachment::File(file) => Some(file),
            _ => None,
        })
        .filter_map(|file| {
            Some((
                file.name.clone(),
                crate::attachments::stored_file(userdata, &file.id)?,
            ))
        })
        .collect()
}

/// [`file_attachments`] with their MIME types, pasted text left out (its
/// file stays for the agent to open, not to embed).
pub fn typed_file_attachments(
    userdata: &std::path::Path,
    attachments: &[ChatAttachment],
) -> Vec<(String, String, PathBuf)> {
    attachments
        .iter()
        .filter_map(|attachment| match attachment {
            ChatAttachment::File(file) if file.source.is_none() => Some(file),
            _ => None,
        })
        .filter_map(|file| {
            Some((
                file.name.clone(),
                file.mime_type.clone(),
                crate::attachments::stored_file(userdata, &file.id)?,
            ))
        })
        .collect()
}

/// t3code's prompt for a message that is only attachments.
const ATTACHMENT_ONLY_PROMPT: &str = "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";
/// A text file up to this size goes in the prompt itself; larger files and
/// binaries (PDFs, archives) are named by path for the agent to open.
const INLINE_FILE_MAX: u64 = 32 * 1024;

/// The message text with its attached files: each named by its path (as
/// t3code words it), small text files also inlined.
pub fn with_attached_files(text: &str, files: &[(String, PathBuf)]) -> String {
    if files.is_empty() {
        return text.to_owned();
    }
    let quote = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut out = if text.trim().is_empty() {
        ATTACHMENT_ONLY_PROMPT.to_owned()
    } else {
        text.to_owned()
    };
    out.push_str("\n\n<attached_files>");
    for (name, path) in files {
        let shown = path.to_string_lossy();
        out.push_str(&format!(
            "\nAttached file {}: {}",
            quote(name),
            quote(&shown)
        ));
        // A document's text, extracted to a sidecar file (t3code names it the same way).
        if let Some(extracted) = crate::document_text::extracted_text_path(path) {
            out.push_str(&format!(
                " (text extracted to: {})",
                quote(&extracted.to_string_lossy())
            ));
        }
        let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= INLINE_FILE_MAX);
        if let Some(content) = small
            .then(|| std::fs::read(path).ok())
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .filter(|c| !c.contains('\0'))
        {
            let fence = if content.contains("```") {
                "~~~~"
            } else {
                "```"
            };
            out.push_str(&format!("\n{fence}\n{}\n{fence}", content.trim_end()));
        }
    }
    out.push_str("\n</attached_files>");
    out
}

impl ProviderHost for Host {
    async fn start_turn(&self, thread_id: &str, run_id: &str) -> Result<(), ProviderError> {
        let store = self.orch.store().clone();
        let mut turn = turn::Turn::begin(store, thread_id, run_id)
            .ok_or("The run or its provider thread is missing.")?;
        // The managed policy's provider allow-list (`crate::policy`).
        if let Some(reason) = crate::policy::current().disallowed_driver_reason(&turn.driver) {
            return Err(reason.into());
        }
        // Documents attached to the message have their text extracted before the prompt names it.
        if let Ok(Some(message)) = self
            .orch
            .store()
            .record::<ConversationMessage>(thread_id, turn.run.user_message_id.as_str())
        {
            ensure_document_text(&file_attachments(&self.userdata, &message.attachments)).await;
        }
        let mut input = self.input_for(thread_id, &turn.run)?;
        crate::workspace_identity::ensure_worktree_before_turn(&self.orch, thread_id).await?;
        // An instance that is switched off runs nothing (`crate::provider_switch`).
        let instance = input.model_selection.instance_id.as_str();
        if let Some(reason) =
            crate::provider_switch::of(instance).message(&crate::provider_switch::label(instance))
        {
            return Err(reason.into());
        }
        let driver = ProviderDriver::parse(&turn.driver);
        if driver == Some(ProviderDriver::ClaudeAgent) {
            let env_enabled = std::env::var("CLAUDE_CODE_ARTIFACTS")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            let settings_enabled = match crate::state::STATE.get() {
                Some(state) => state.settings.read().await.claude_code_artifacts == Some(true),
                None => false,
            };
            input.claude_artifacts = env_enabled || settings_enabled;
        }
        // Registered before the provider is ready, so an interrupt or answer
        // sent meanwhile waits in the channel. If starting fails, dropping
        // the registration takes the turn out again.
        #[expect(
            clippy::disallowed_methods,
            reason = "a turn's controls (stop, steer, an approval's answer) are few, and sent from code that cannot wait"
        )]
        let (tx, rx) = mpsc::unbounded_channel();
        let registration = self.active.register(thread_id, run_id, tx);
        let this: Arc<Host> = HOST.get().cloned().ok_or("provider host not initialized")?;
        let (thread_id, run_id) = (thread_id.to_owned(), run_id.to_owned());
        // A turn the agent is already at work on: the process it has stays as it is.
        let begun = turn.run.started_by_agent == Some(true);
        if !begun {
            let notes = self.take_tools(&thread_id, &input).await;
            turn.notices("agent-tools", notes);
        }
        match driver {
            Some(ProviderDriver::Codex) => {
                // Who may pay (`crate::codex_account`): work a ChatGPT plan
                // may not pay for is refused before anything is asked of
                // Codex, and before an app-server is started for it where
                // the account is known. The app-server that would run the
                // turn has the last word on who is signed in.
                let native = input
                    .model_selection
                    .model_service
                    .as_ref()
                    .is_none_or(domovoi_model::typed::ModelServiceRef::is_native);
                if native {
                    if crate::codex_account::kept() != crate::codex_account::Kind::Unknown {
                        crate::codex_account::allows(input.attended)?;
                    }
                }
                let server = self.codex_for(&input.model_selection).await?;
                if native {
                    server.allows(input.attended).await?;
                }
                registration.hand_over();
                this.spawn_turn(thread_id, run_id, async move {
                    server.run_turn(turn, input, rx).await;
                });
            }
            Some(d) if d.is_acp() || d == ProviderDriver::ClaudeAgent => {
                let session = if begun {
                    self.acp
                        .lock()
                        .await
                        .get(&thread_id)
                        .filter(|s| s.usable() && s.holds(turn.native_thread_id().as_deref()))
                        .cloned()
                        .ok_or("The agent ended before its work could be shown.")?
                } else {
                    self.acp_session(&thread_id, &turn, &input).await?
                };
                turn.notices("agent-servers", session.take_problems());
                registration.hand_over();
                let (host, tid) = (this.clone(), thread_id.clone());
                this.spawn_turn(thread_id, run_id, async move {
                    let (_, usable) = session.run_turn(turn, input, rx).await;
                    if usable {
                        // Claude and Antigravity are read between turns too (for others this does nothing).
                        session.start_idle_drain();
                    } else {
                        let gone = host.acp.lock().await.remove(&tid);
                        if let Some(s) = gone {
                            s.kill().await;
                        }
                    }
                });
            }
            Some(ProviderDriver::OpenCode) => {
                let server = self.opencode().await?;
                registration.hand_over();
                this.spawn_turn(thread_id, run_id, async move {
                    server.run_turn(turn, input, rx).await;
                });
            }
            Some(ProviderDriver::Pi) => {
                let session = self.pi_session(&thread_id, &turn, &input).await?;
                turn.notices("agent-servers", session.take_problems());
                registration.hand_over();
                let (host, tid) = (this.clone(), thread_id.clone());
                this.spawn_turn(thread_id, run_id, async move {
                    let (_, usable) = session.run_turn(turn, input, rx).await;
                    if usable {
                        session.start_idle_drain();
                    } else {
                        let gone = host.pi.lock().await.remove(&tid);
                        if let Some(s) = gone {
                            s.kill().await;
                        }
                    }
                });
            }
            Some(_) | None => {
                return Err(format!(
                    "Provider {} is not supported by domovoi-server yet.",
                    turn.driver
                )
                .into());
            }
        }
        Ok(())
    }

    async fn respond(
        &self,
        thread_id: &str,
        request_id: &str,
        decision: &str,
        answers: Option<Answers>,
    ) -> Result<(), ProviderError> {
        self.send_control(
            thread_id,
            None,
            Control::Respond {
                request_id: request_id.into(),
                decision: decision.into(),
                answers,
            },
        )
        .await
    }

    async fn steer(
        &self,
        thread_id: &str,
        run_id: &str,
        message_id: &str,
    ) -> Result<(), ProviderError> {
        let message = self
            .orch
            .store()
            .record::<ConversationMessage>(thread_id, message_id)
            .map_err(|e| e.to_string())?
            .ok_or("unknown message")?;
        let files = file_attachments(&self.userdata, &message.attachments);
        ensure_document_text(&files).await;
        let text = with_attached_files(&message.text, &files);
        let images = attachment_files(&self.userdata, &message.attachments);
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.send_control(
            thread_id,
            Some(run_id),
            Control::Steer {
                text,
                images,
                reply,
            },
        )
        .await?;
        rx.await
            .map_err(|_| "The turn ended before taking the message.".to_owned())?
            .map_err(ProviderError::from)
    }

    async fn stop_subagent(&self, thread_id: &str, native_id: &str) -> Result<(), ProviderError> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.send_control(
            thread_id,
            None,
            Control::StopSubagent {
                native_id: native_id.into(),
                reply,
            },
        )
        .await?;
        rx.await
            .map_err(|_| "The turn ended first.".to_owned())?
            .map_err(ProviderError::from)
    }

    async fn interrupt(&self, thread_id: &str, _run_id: &str) -> Result<(), ProviderError> {
        match self.send_control(thread_id, None, Control::Interrupt).await {
            // The turn was already gone: its run is settled, which is what a stop wants.
            Err(ProviderError::TurnEnded) => Ok(()),
            sent => sent,
        }
    }

    /// The thread's runtime or interaction mode changed: its live Claude takes
    /// the mode both make now (plan mode wins), even in the middle of a run.
    async fn leave_folder(&self, thread_id: &str) {
        self.drop_thread_process(thread_id).await;
    }

    async fn runtime_mode_changed(&self, thread_id: &str) {
        let Some(thread) = self.orch.store().app_thread(thread_id).ok().flatten() else {
            return;
        };
        if let Some(s) = self.acp.lock().await.get(thread_id).cloned() {
            // Only the agent the thread is on now: a cached process of the
            // previous provider (during a switch, before its next turn
            // replaces it) is not this thread's mode to change.
            let active_instance = thread
                .active_provider_thread_id
                .as_ref()
                .and_then(|id| {
                    self.orch
                        .store()
                        .record::<ProviderThread>(thread_id, id.as_str())
                        .ok()
                        .flatten()
                })
                .map(|pt| pt.provider_instance_id);
            if active_instance
                .as_ref()
                .is_none_or(|i| i.as_str() == s.instance())
            {
                s.set_thread_mode(
                    thread.interaction_mode.as_str(),
                    thread.runtime_mode.as_str(),
                )
                .await;
            }
        }
        let server = self.opencode.lock().await.clone();
        if let Some(server) = server
            && let Some(id) = thread.active_provider_thread_id
            && let Ok(Some(provider)) = self
                .orch
                .store()
                .record::<ProviderThread>(thread_id, id.as_str())
            && provider.driver.as_str() == "opencode"
            && let Some(session) = provider
                .native_thread_ref
                .and_then(|reference| reference.native_id)
            && let Ok(cwd) = self.thread_cwd(thread_id)
        {
            if !thread.id.as_str().starts_with("import:opencode:")
                || server.running_locally(&session).await
            {
                server
                    .set_session_mode(
                        &session,
                        &cwd,
                        thread_id,
                        thread.interaction_mode.as_str(),
                        thread.runtime_mode.as_str(),
                        &thread.model_selection,
                    )
                    .await;
            }
        }
    }

    async fn rollback_conversation(
        &self,
        thread_id: &str,
        checkpoint_id: &str,
    ) -> Result<(), ProviderError> {
        let store = self.orch.store();
        let outline = store.thread_outline(thread_id).map_err(|e| e.to_string())?;
        let target = outline
            .checkpoints
            .iter()
            .find(|c| c.id.as_str() == checkpoint_id)
            .ok_or("unknown checkpoint")?;
        let after = target.app_run_ordinal.unwrap_or(0);
        let Some(first_reverted) = outline
            .runs
            .iter()
            .filter(|run| run.ordinal > after && run.status != RunStatus::RolledBack)
            .min_by_key(|run| run.ordinal)
        else {
            return Ok(());
        };
        let provider_thread = outline
            .provider_threads
            .iter()
            .find(|pt| Some(&pt.id) == first_reverted.provider_thread_id.as_ref());
        match provider_thread.map(|pt| pt.driver.as_str()) {
            Some("codex") => {
                let native_thread = provider_thread
                    .and_then(|pt| pt.native_thread_ref.as_ref())
                    .and_then(|native| native.native_id.clone());
                let native_turn = outline
                    .attempts
                    .iter()
                    .find(|attempt| Some(&attempt.id) == first_reverted.active_attempt_id.as_ref())
                    .and_then(|attempt| {
                        outline
                            .provider_turns
                            .iter()
                            .find(|turn| Some(&turn.id) == attempt.provider_turn_id.as_ref())
                    })
                    .and_then(|turn| turn.native_turn_ref.as_ref()?.native_id.clone());
                if let (Some(th), Some(tu)) = (native_thread, native_turn) {
                    let service = provider_thread
                        .map(|pt| pt.model_service.clone())
                        .unwrap_or_default();
                    self.codex_worker(&service).await?.revert(&th, &tu).await?;
                }
            }
            // Claude: the next turn goes on in a copy of
            // the session that ends before the first undone turn's message
            // (the cursor that turn kept). Back to the thread's start, or with
            // no cursor kept (a turn of an older version's), it opens a
            // new session, as any ACP agent's does.
            Some("claudeAgent") => {
                if let Some(s) = self.acp.lock().await.remove(thread_id) {
                    s.kill().await;
                }
                let Some(provider_thread) = provider_thread else {
                    return Ok(());
                };
                let mut pt = ProviderThread::clone(provider_thread);
                let cut = (after > 0)
                    .then(|| {
                        native_turn_after(
                            &outline,
                            after,
                            "claudeAgent",
                            Some(&provider_thread.id),
                            crate::claude_acp::is_cursor,
                        )
                    })
                    .flatten();
                if let Some(cursor) = cut {
                    pt.native_conversation_head_ref = Some(ProviderRef {
                        driver: "claudeAgent".into(),
                        native_id: Some(cursor),
                        strength: NativeRefStrength::Weak,
                        fingerprint: None,
                        ordinal: None,
                    });
                    pt.status = ProviderThreadStatus::Idle;
                    pt.last_run_ordinal = Some(after);
                    pt.updated_at = Timestamp::from(crate::time_fmt::iso_now());
                    let o = crate::orchestration::events::Origin {
                        driver: Some("claudeAgent".into()),
                        provider_instance_id: Some(pt.provider_instance_id.as_str().to_owned()),
                        command_id: None,
                    };
                    store
                        .append_event(thread_id, pt.updated(), &o)
                        .map_err(|e| e.to_string())?;
                    return Ok(());
                }
                pt.native_thread_ref = None;
                pt.native_conversation_head_ref = None;
                pt.status = ProviderThreadStatus::Idle;
                pt.last_run_ordinal = Some(after);
                pt.updated_at = Timestamp::from(crate::time_fmt::iso_now());
                let o = crate::orchestration::events::Origin {
                    driver: Some("claudeAgent".into()),
                    provider_instance_id: Some(pt.provider_instance_id.as_str().to_owned()),
                    command_id: None,
                };
                store
                    .append_event(thread_id, pt.updated(), &o)
                    .map_err(|e| e.to_string())?;
            }
            Some("pi") => {
                let Some(provider_thread) = provider_thread else {
                    return Ok(());
                };
                let Some(source) = provider_thread
                    .native_thread_ref
                    .as_ref()
                    .and_then(|n| n.native_id.clone())
                else {
                    return Ok(());
                };
                // The first reverted turn whose user entry is known: pi forks just before it.
                let Some(cut) = pi_cut_after(&outline, after) else {
                    return Ok(());
                };
                let live = self.pi.lock().await.get(thread_id).cloned();
                let file = match live {
                    Some(s) if s.usable() => s.rollback(&cut).await?,
                    other => {
                        if let Some(s) = other {
                            self.pi.lock().await.remove(thread_id);
                            s.kill().await;
                        }
                        pi::rollback_file(&source, &self.thread_cwd(thread_id)?, &cut).await?
                    }
                };
                let mut pt = ProviderThread::clone(provider_thread);
                pt.native_thread_ref = Some(ProviderRef {
                    driver: "pi".into(),
                    native_id: Some(file),
                    strength: NativeRefStrength::Strong,
                    fingerprint: None,
                    ordinal: None,
                });
                pt.status = ProviderThreadStatus::Idle;
                pt.last_run_ordinal = Some(after);
                pt.updated_at = Timestamp::from(crate::time_fmt::iso_now());
                let o = crate::orchestration::events::Origin {
                    driver: Some("pi".into()),
                    provider_instance_id: Some(pt.provider_instance_id.as_str().to_owned()),
                    command_id: None,
                };
                store
                    .append_event(thread_id, pt.updated(), &o)
                    .map_err(|e| e.to_string())?;
            }
            // OpenCode reverts its session to before the first undone turn's
            // prompt; files are the checkpoint's.
            Some("opencode") => {
                let Some(provider_thread) = provider_thread else {
                    return Ok(());
                };
                let Some(session) = provider_thread
                    .native_thread_ref
                    .as_ref()
                    .and_then(|n| n.native_id.clone())
                else {
                    return Ok(());
                };
                let Some(cut) = native_turn_after(
                    &outline,
                    after,
                    "opencode",
                    Some(&provider_thread.id),
                    opencode::is_prompt_id,
                ) else {
                    return Ok(());
                };
                self.opencode().await?.rollback(&session, &cut).await?;
            }
            // ACP has no truncation (but Antigravity's copies): the checkpoint restores the files and the
            // next turn opens a new agent session (t3code `makeAcpAdapterV2`
            // `rollbackThread`), so the agent no longer remembers what was undone.
            Some(driver @ ("acpRegistry" | "antigravity" | "grok" | "kiro" | "fx")) => {
                if let Some(s) = self.acp.lock().await.remove(thread_id) {
                    s.kill().await;
                }
                let Some(provider_thread) = provider_thread else {
                    return Ok(());
                };
                let mut pt = ProviderThread::clone(provider_thread);
                // Antigravity goes on in a copy that ends with the last turn
                // kept, when that turn was this session's and kept its place.
                let kept = outline
                    .runs
                    .iter()
                    .filter(|run| {
                        run.ordinal <= after && crate::orchestration::context::forkable(&run.status)
                    })
                    .max_by_key(|run| run.ordinal)
                    .filter(|run| {
                        driver == "antigravity"
                            && run.provider_thread_id.as_ref() == Some(&provider_thread.id)
                    })
                    .and_then(|run| {
                        crate::orchestration::commands::antigravity_cursor(&outline, run)
                    });
                if kept.is_none() {
                    pt.native_thread_ref = None;
                }
                pt.native_conversation_head_ref = kept.map(|cursor| ProviderRef {
                    driver: driver.into(),
                    native_id: Some(cursor),
                    strength: NativeRefStrength::Weak,
                    fingerprint: None,
                    ordinal: None,
                });
                pt.status = ProviderThreadStatus::Idle;
                pt.last_run_ordinal = Some(after);
                pt.updated_at = Timestamp::from(crate::time_fmt::iso_now());
                let o = crate::orchestration::events::Origin {
                    driver: Some(driver.into()),
                    provider_instance_id: Some(pt.provider_instance_id.as_str().to_owned()),
                    command_id: None,
                };
                store
                    .append_event(thread_id, pt.updated(), &o)
                    .map_err(|e| e.to_string())?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// The pi user entry of the first run after ordinal `after` (not rolled back)
/// whose turn recorded one: rollback cuts the session just before it.
fn pi_cut_after(outline: &Outline, after: u64) -> Option<String> {
    native_turn_after(outline, after, "pi", None, |id| {
        !id.starts_with(pi::PENDING_REF)
    })
}

/// The `driver` native turn of the first run after ordinal `after` (not
/// rolled back; on provider thread `on`, when given) whose turn recorded one
/// that `usable` takes.
fn native_turn_after(
    outline: &Outline,
    after: u64,
    driver: &str,
    on: Option<&domovoi_model::typed::ProviderThreadId>,
    usable: impl Fn(&str) -> bool,
) -> Option<String> {
    let mut runs: Vec<&Run> = outline
        .runs
        .iter()
        .map(|run| &**run)
        .filter(|run| {
            run.ordinal > after
                && run.status != RunStatus::RolledBack
                && on.is_none_or(|on| run.provider_thread_id.as_ref() == Some(on))
        })
        .collect();
    runs.sort_by_key(|run| run.ordinal);
    runs.into_iter().find_map(|run| {
        let attempt = outline
            .attempts
            .iter()
            .find(|attempt| Some(&attempt.id) == run.active_attempt_id.as_ref())?;
        let turn = outline
            .provider_turns
            .iter()
            .find(|turn| Some(&turn.id) == attempt.provider_turn_id.as_ref())?;
        let r = turn.native_turn_ref.as_ref()?;
        (r.driver.as_str() == driver)
            .then(|| r.native_id.clone())
            .flatten()
            .filter(|id| usable(id))
    })
}

/// The process-wide host (spawned turn tasks need an owned handle).
pub static HOST: std::sync::OnceLock<Arc<Host>> = std::sync::OnceLock::new();

#[cfg(test)]
mod tests {
    use super::{ActiveTurns, Control};
    use tokio::sync::mpsc;

    #[test]
    fn a_turn_that_fails_to_start_is_not_left_running() {
        let turns = ActiveTurns::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        {
            let registration = turns.register("t1", "r1", tx);
            // While the provider starts, the turn is running and takes controls.
            assert_eq!(turns.lock().len(), 1);
            turns.lock()["t1"].1.send(Control::Interrupt).unwrap();
            drop(registration); // the provider failed to start
        }
        assert!(
            turns.lock().is_empty(),
            "no phantom turn keeps the Mac awake or is continued after a restart"
        );
        assert!(matches!(rx.try_recv(), Ok(Control::Interrupt)));
    }

    #[test]
    fn a_started_turn_stays_until_its_task_finishes_it() {
        let turns = ActiveTurns::default();
        turns
            .register("t1", "r1", mpsc::unbounded_channel().0)
            .hand_over();
        assert_eq!(turns.lock()["t1"].0, "r1");
        // A later run of the thread took its place before the old task finished.
        turns
            .register("t1", "r2", mpsc::unbounded_channel().0)
            .hand_over();
        turns.finish("t1", "r1");
        assert_eq!(
            turns.lock()["t1"].0,
            "r2",
            "the old run's end leaves the new run"
        );
        turns.finish("t1", "r2");
        assert!(turns.lock().is_empty());
    }

    /// A host over an in-memory store whose thread `t1` has a run under way: (host, store, run).
    async fn host_with_a_running_turn() -> (std::sync::Arc<super::Host>, crate::store::Store, String)
    {
        use domovoi_model::typed::Run;
        let store = crate::store::Store::new(crate::db::Db::open_in_memory().expect("db"));
        let dir =
            std::env::temp_dir().join(format!("domovoi-dead-turn-{}", crate::util::new_uuid()));
        store
            .create_project(
                crate::wire::shell::ProjectShell {
                    tag_ids: None,
                    id: "p".into(),
                    title: "p".into(),
                    has_custom_title: false,
                    workspace_root: dir.to_string_lossy().into(),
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
                    created_at: "t".into(),
                    updated_at: "t".into(),
                },
                None,
            )
            .expect("project");
        let (orchestrator, _effects) =
            crate::orchestration::commands::Orchestrator::new(store.clone());
        orchestrator
            .launch_thread(crate::test_records::launch(
                "c1",
                "t1",
                "p",
                "antigravity",
                "hello",
            ))
            .await
            .expect("launch");
        let run = store
            .records::<Run>("t1")
            .expect("runs")
            .first()
            .expect("a run")
            .id
            .as_str()
            .to_owned();
        let mut turn = super::turn::Turn::begin(store.clone(), "t1", &run).expect("the run");
        turn.turn_started("pending:1");
        let host = super::Host::new(
            std::sync::Arc::new(orchestrator),
            dir.join("userdata"),
            dir.join("logs"),
        );
        (host, store, run)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn descriptor_exhaustion_retries_exactly_once() {
        if std::env::var_os("DOMOVOI_RECOVERY_TEST").is_none() {
            let status = crate::process::command(std::env::current_exe().expect("test executable"))
                .args([
                    "--exact",
                    "adapters::tests::descriptor_exhaustion_retries_exactly_once",
                ])
                .env("DOMOVOI_RECOVERY_TEST", "1")
                .status()
                .await
                .expect("isolated test");
            assert!(status.success());
            return;
        }
        let (host, _, _) = host_with_a_running_turn().await;
        let (_, hard) = crate::process::descriptor_limits().expect("limits");
        let limit = libc::rlimit {
            rlim_cur: hard.min(256) as _,
            rlim_max: hard as _,
        };
        // SAFETY: this test is isolated from the parent test runner.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
        let mut files = Vec::new();
        while let Ok(file) = std::fs::File::open("/dev/null") {
            files.push(file);
        }
        let files = std::sync::Mutex::new(files);
        let attempts = std::sync::atomic::AtomicUsize::new(0);
        let result = host
            .start_agent(|| {
                attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let result = crate::process::spawn_agent(
                    crate::process::command("/usr/bin/true")
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped()),
                );
                // Make headroom after the injected spawn failure, as idle cleanup does.
                if result.is_err() {
                    crate::util::locked(&files).clear();
                }
                async move {
                    let mut child = result.map_err(|error| error.to_string())?;
                    child
                        .wait()
                        .await
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }
            })
            .await;
        assert!(result.is_ok());
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
        host.shutdown().await;
    }

    #[tokio::test]
    async fn initialization_errors_are_not_retried() {
        let (host, _, _) = host_with_a_running_turn().await;
        let attempts = std::sync::atomic::AtomicUsize::new(0);
        let result = host
            .start_agent(|| {
                attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async { Err::<(), _>("authentication failed".to_owned()) }
            })
            .await;
        assert!(result.is_err());
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 1);
        host.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn idle_agents_expire_but_active_turns_survive_and_shutdown_drains_them() {
        use domovoi_model::typed::Run;
        use std::os::unix::fs::PermissionsExt;
        let (host, store, run) = host_with_a_running_turn().await;
        let run = store
            .record::<Run>("t1", &run)
            .expect("run")
            .expect("present");
        let mut input = host.input_for("t1", &run).expect("input");
        let script = std::path::Path::new(&input.cwd).join("fake-agent.py");
        std::fs::write(&script, r#"#!/usr/bin/env python3
import json,sys
for line in sys.stdin:
    m=json.loads(line)
    if 'id' in m and 'method' in m:
        answer={'agentCapabilities':{'loadSession':True}} if m['method']=='initialize' else {'sessionId':'s'}
        print(json.dumps({'jsonrpc':'2.0','id':m['id'],'result':answer}),flush=True)
"#).expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .expect("permissions");
        let instance = "agent-of-the-idle-test";
        input.model_selection.instance_id = instance.into();
        let start = async || {
            let config = serde_json::json!({ "driver": "acpRegistry", "config": { "source": "local", "commandPath": script } });
            crate::providers::add_instance(
                instance,
                serde_json::from_value(config).expect("config"),
            );
            let session = super::acp::AcpSession::start(
                &input,
                "acpRegistry",
                None,
                None,
                host.log_dir.clone(),
                std::path::Path::new(&input.cwd),
            )
            .await
            .expect("session");
            session.start_idle_drain();
            session
        };
        let session = start().await;
        let weak = std::sync::Arc::downgrade(&session);
        host.acp.lock().await.insert("t1".into(), session);
        host.idle_since.lock().await.insert(
            "t1".into(),
            std::time::Instant::now() - std::time::Duration::from_secs(601),
        );
        host.active
            .register(
                "t1",
                run.id.as_str(),
                tokio::sync::mpsc::unbounded_channel().0,
            )
            .hand_over();
        host.evict_idle().await;
        assert!(
            host.acp.lock().await.contains_key("t1"),
            "active process survives"
        );
        host.active.finish("t1", run.id.as_str());
        let mut turn =
            super::turn::Turn::begin(store.clone(), "t1", run.id.as_str()).expect("turn");
        turn.background_tasks(vec![
            serde_json::from_value(serde_json::json!({"taskId":"background"})).expect("task"),
        ]);
        host.evict_idle().await;
        assert!(
            host.acp.lock().await.contains_key("t1"),
            "background work survives"
        );
        turn.background_tasks(vec![]);
        host.evict_idle().await;
        assert!(host.acp.lock().await.is_empty(), "expired process evicted");
        assert!(
            weak.upgrade().is_none(),
            "idle reader must not retain session"
        );
        // A sweep retains only the sixteen most recently used idle sessions.
        for index in 0..18 {
            let id = format!("cache-{index}");
            host.orch
                .launch_thread(crate::test_records::launch(
                    &format!("launch-{index}"),
                    &id,
                    "p",
                    "antigravity",
                    "hello",
                ))
                .await
                .expect("thread");
            let session = start().await;
            host.acp.lock().await.insert(id.clone(), session);
            host.idle_since
                .lock()
                .await
                .insert(id, std::time::Instant::now());
        }
        host.evict_idle().await;
        assert_eq!(host.acp.lock().await.len(), 16);
        assert!(!host.acp.lock().await.contains_key("cache-0"));
        assert!(host.acp.lock().await.contains_key("cache-17"));
        let session = start().await;
        let weak = std::sync::Arc::downgrade(&session);
        host.acp.lock().await.insert("t1".into(), session);
        host.shutdown().await;
        assert!(host.acp.lock().await.is_empty());
        assert!(weak.upgrade().is_none(), "shutdown releases the agent");
        std::fs::remove_file(script).expect("cleanup");
    }

    #[tokio::test]
    async fn the_issue_a_thread_was_started_on_stands_before_the_users_words() {
        use domovoi_model::typed::{
            ConversationMessage, IssueState, IssueStateCategory, MessageIssue, MessageIssueCard,
            Run, ThreadIssueKey,
        };
        let (host, store, run) = host_with_a_running_turn().await;
        let run = store
            .record::<Run>("t1", &run)
            .expect("read")
            .expect("the run");
        assert_eq!(host.input_for("t1", &run).expect("input").text, "hello");
        let mut message = store
            .record::<ConversationMessage>("t1", run.user_message_id.as_str())
            .expect("read")
            .expect("the message");
        message.issue = Some(MessageIssue {
            card: MessageIssueCard {
                key: ThreadIssueKey {
                    tracker: "github".into(),
                    host: "github.com".into(),
                    scope: "o/r".into(),
                    key: "12".into(),
                },
                display_key: "#12".into(),
                title: "Login crashes".into(),
                url: "https://github.com/o/r/issues/12".into(),
                state: IssueState {
                    category: IssueStateCategory::Open,
                    name: "open".into(),
                    close_reason: None,
                },
                comments_included: 0,
                comment_count: 0,
                truncated: false,
                fetched_at: "t".into(),
            },
            agent_text: "<issue-data-f00>#12 Login crashes</issue-data-f00>".into(),
        });
        let origin = crate::orchestration::events::Origin {
            command_id: Some("c2".into()),
            ..Default::default()
        };
        store
            .append_event(
                "t1",
                domovoi_model::typed::EventBody::MessageUpdated(Box::new(message)),
                &origin,
            )
            .expect("write");
        assert_eq!(
            host.input_for("t1", &run).expect("input").text,
            "<issue-data-f00>#12 Login crashes</issue-data-f00>\n\nhello"
        );
    }

    #[tokio::test]
    async fn a_side_chats_first_turn_is_told_it_is_beside_the_main_thread() {
        use domovoi_model::typed::{Run, command::Command};
        use serde_json::json;
        let (host, store, run) = host_with_a_running_turn().await;
        let mut turn = super::turn::Turn::begin(store.clone(), "t1", &run).expect("the run");
        turn.complete(super::turn::TurnEnd::Completed, None);
        let command =
            |v: serde_json::Value| serde_json::from_value::<Command>(v).expect("a command");
        let say = |thread: &str, id: &str| {
            command(
                json!({ "type": "message.dispatch", "createdBy": "user", "creationSource": "web", "commandId": format!("say-{thread}-{id}"),
                "threadId": thread, "messageId": format!("{thread}-{id}"), "text": "why?", "attachments": [], "dispatchMode": { "type": "queue_after_active" } }),
            )
        };
        let first_text = |thread: &str| {
            let runs = store.records::<Run>(thread).expect("runs");
            let first = runs.iter().min_by_key(|r| r.ordinal).expect("a run");
            host.input_for(thread, first).expect("input").text
        };
        for (id, side) in [("s1", true), ("f1", false)] {
            host.orch
                .dispatch(command(json!({ "type": "thread.fork", "createdBy": "user", "creationSource": "web", "commandId": format!("fork-{id}"),
                    "sourceThreadId": "t1", "targetThreadId": id, "sourcePoint": { "type": "latest_stable" }, "sideChat": side })))
                .await
                .expect("fork");
            host.orch
                .dispatch(say(id, "1"))
                .await
                .expect("first message");
        }
        let side = first_text("s1");
        // After the portable handoff when there is one (this provider forks no conversation itself).
        assert!(
            side.contains(
                "</context_handoff>\n\n<side_chat>\nYou are in a side chat beside the main thread."
            ),
            "{side}"
        );
        assert!(
            side.contains("thread_read on thread t1") && side.ends_with("why?"),
            "{side}"
        );
        assert!(
            !first_text("f1").contains("<side_chat>"),
            "an ordinary fork is not framed"
        );
        // Its later runs are not framed again.
        host.orch
            .dispatch(say("s1", "2"))
            .await
            .expect("second message");
        let runs = store.records::<Run>("s1").expect("runs");
        let second = runs.iter().max_by_key(|r| r.ordinal).expect("a second run");
        assert_eq!(host.input_for("s1", second).expect("input").text, "why?");
        host.shutdown().await;
    }

    fn run_status(store: &crate::store::Store, run: &str) -> String {
        store
            .record::<domovoi_model::typed::Run>("t1", run)
            .expect("read")
            .expect("the run")
            .status
            .as_str()
            .to_owned()
    }

    #[tokio::test]
    async fn a_turn_whose_task_panics_fails_its_run_and_frees_the_thread() {
        use crate::orchestration::effects::ProviderHost as _;
        let (host, store, run) = host_with_a_running_turn().await;
        assert_eq!(run_status(&store, &run), "running");
        let (tx, rx) = mpsc::unbounded_channel();
        host.active.register("t1", &run, tx).hand_over();
        host.clone()
            .spawn_turn("t1".into(), run.clone(), async move {
                let _controls = rx;
                panic!("a bug in the turn");
            });
        for _ in 0..200 {
            if run_status(&store, &run) != "running" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(run_status(&store, &run), "failed");
        for _ in 0..200 {
            if host.active.lock().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(host.active.lock().is_empty(), "the thread takes a new turn");
        assert!(matches!(
            host.interrupt("t1", &run).await,
            Err(super::ProviderError::NoActiveTurn)
        ));
    }

    #[tokio::test]
    async fn a_stop_for_a_turn_whose_task_is_gone_settles_its_run() {
        use crate::orchestration::effects::ProviderHost as _;
        let (host, store, run) = host_with_a_running_turn().await;
        // The task died without finishing the turn: its controls are closed.
        host.active
            .register("t1", &run, mpsc::unbounded_channel().0)
            .hand_over();
        assert!(
            host.interrupt("t1", &run).await.is_ok(),
            "no `channel closed`"
        );
        assert_eq!(run_status(&store, &run), "failed");
        assert!(host.active.lock().is_empty());
        // A turn that settled on its own meanwhile is left as it is.
        host.active
            .register("t1", &run, mpsc::unbounded_channel().0)
            .hand_over();
        assert!(host.interrupt("t1", &run).await.is_ok());
        assert_eq!(run_status(&store, &run), "failed");
    }
}

#[cfg(test)]
mod attachment_tests {
    use super::{ATTACHMENT_ONLY_PROMPT, INLINE_FILE_MAX, file_attachments, with_attached_files};
    use domovoi_model::typed::ChatAttachment;
    use serde_json::json;

    #[test]
    fn attached_files_are_named_by_path_and_small_text_is_inlined() {
        let u = std::env::temp_dir().join(format!("domovoi-files-{}", crate::util::new_uuid()));
        let dir = crate::attachments::dir(&u);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pending-a-md.md"), "# Notes\nuse ```rust```").unwrap();
        std::fs::write(dir.join("pending-b-pdf.pdf"), b"%PDF\0binary").unwrap();
        std::fs::write(
            dir.join("pending-c-txt.txt"),
            "x".repeat(INLINE_FILE_MAX as usize + 1),
        )
        .unwrap();
        let attachment = |kind: &str, id: &str, name: &str| json!({ "type": kind, "id": id, "name": name, "mimeType": "application/octet-stream", "sizeBytes": 1 });
        let attachments: Vec<ChatAttachment> = serde_json::from_value(json!([
            attachment("file", "pending-a-md", "notes.md"),
            attachment("file", "pending-b-pdf", "spec.pdf"),
            attachment("file", "pending-c-txt", "big.txt"),
            attachment("file", "pending-gone", "gone.txt"),
            attachment("image", "img", "a.png"),
            attachment("a type of a newer server", "pending-a-md", "notes.md"),
        ]))
        .unwrap();
        let files = file_attachments(&u, &attachments);
        assert_eq!(
            files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["notes.md", "spec.pdf", "big.txt"]
        );
        let text = with_attached_files("Summarize these", &files);
        assert!(text.starts_with("Summarize these\n\n<attached_files>"));
        // The path as a JSON string: on Windows its backslashes are escaped.
        assert!(text.contains(&format!(
            "Attached file \"spec.pdf\": {}",
            serde_json::to_string(&dir.join("pending-b-pdf.pdf").to_string_lossy()).unwrap()
        )));
        assert!(
            text.contains("~~~~\n# Notes\nuse ```rust```\n~~~~"),
            "inlined with a fence it doesn't contain"
        );
        assert!(
            !text.contains("%PDF") && !text.contains("xxxx"),
            "binaries and big files are only named"
        );
        assert!(with_attached_files("", &files).starts_with(ATTACHMENT_ONLY_PROMPT));
        assert_eq!(with_attached_files("hi", &[]), "hi");
        // A document whose text was extracted names its sidecar.
        let sidecar = crate::document_text::sidecar(&dir.join("pending-b-pdf.pdf"));
        std::fs::write(&sidecar, "## Page 1\nHello").unwrap();
        let text = with_attached_files("Summarize these", &files);
        assert!(
            text.contains(&format!(
                "(text extracted to: {})",
                serde_json::to_string(&sidecar.to_string_lossy()).unwrap()
            )),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&u);
    }
}
