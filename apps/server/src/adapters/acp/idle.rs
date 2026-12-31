//! What an agent sends between turns.

use super::*;

impl AcpSession {
    /// Between turns Claude can still work: a command it left in the
    /// background ends, and it reports in a turn it begins itself. That turn
    /// gets a run of the thread's, which is given what came of it so far.
    /// The next `run_turn` stops this.
    pub fn start_idle_drain(self: &Arc<Self>) {
        if let Some(a) = &self.antigravity {
            let mut between = crate::util::locked(&a.between);
            between.ended = Some(std::time::Instant::now());
            between.step =
                crate::antigravity::child_work::latest_step_idx(&a.profile_home, &self.session_id);
        } else if self.claude.is_none() {
            return;
        }
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let weak = Arc::downgrade(self);
        let receiver = self.events.clone();
        let task = tokio::spawn(async move {
            let mut events = receiver.lock().await;
            loop {
                tokio::select! {
                    _ = &mut stopped => break,
                    ev = events.recv() => {
                        let Some(me) = weak.upgrade() else { break };
                        match ev {
                            None | Some(Incoming::Closed) => {
                                me.broken.store(true, Ordering::SeqCst);
                                if let Some(c) = &me.claude {
                                    me.background_gone(c);
                                }
                                break;
                            }
                            Some(ev) => me.idle_event(ev).await,
                        }
                    },
                }
            }
        });
        *crate::util::locked(&self.idle) = Some((stop, task));
    }

    /// One message of Antigravity's between turns. It can wake itself (a
    /// timer, a command it left running): that is shown by a run of its own.
    /// What it asks outside one is declined, never left waiting.
    pub(super) async fn idle_antigravity(self: &Arc<Self>, a: &Antigravity, ev: Incoming) {
        let begins = {
            let mut between = crate::util::locked(&a.between);
            let going = !between.begun.is_empty();
            if going
                || (between.ended.is_some_and(|at| at.elapsed() >= LATE_TRAFFIC)
                    && self.antigravity_begins(&ev))
            {
                between.begun.push(ev);
                (!going).then_some(None)
            } else {
                Some(Some(ev))
            }
        };
        match begins {
            None => {}
            Some(None) => {
                let attended = a.attended.load(Ordering::SeqCst);
                let weak = Arc::downgrade(self);
                tokio::spawn(async move { Self::show_begun(weak, attended.into()).await });
            }
            Some(Some(Incoming::Request { id, method, params })) => {
                self.decline_idle(id, &method, &params).await;
            }
            Some(Some(Incoming::Notification { method, params }))
                if method == "session/update" && self.current_turn_event(&params) =>
            {
                self.idle_antigravity_update(&params["update"]);
            }
            Some(Some(_)) => {}
        }
    }

    /// Whether `ev` begins a turn of Antigravity's own: words, thoughts or a
    /// tool of its session, not of a subagent of the last one.
    pub(super) fn antigravity_begins(&self, ev: &Incoming) -> bool {
        let Incoming::Notification { method, params } = ev else {
            return false;
        };
        method == "session/update"
            && self.current_turn_event(params)
            && !self.child_event(params)
            && matches!(
                params["update"]["sessionUpdate"].as_str(),
                Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call")
            )
    }

    /// What Antigravity says between turns that is kept: its commands, options and mode.
    pub(super) fn idle_antigravity_update(&self, u: &Value) {
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "available_commands_update" => crate::antigravity::commands_listed(
                &self.instance,
                &self.cwd(),
                listed_commands_detailed(u),
            ),
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
                }
            }
            "config_option_update" => {
                if let Some(options) = u["configOptions"].as_array() {
                    let options = Value::Array(options.clone());
                    crate::util::locked(&self.session)["configOptions"] = options.clone();
                    crate::antigravity::config_options_changed(&self.instance, &options);
                }
            }
            _ => {}
        }
    }

    /// One message of the agent's between turns.
    pub(super) async fn idle_event(self: &Arc<Self>, ev: Incoming) {
        if let Some(a) = &self.antigravity {
            return self.idle_antigravity(a, ev).await;
        }
        let Some(c) = &self.claude else { return };
        let begins = {
            let between = crate::util::locked(&c.between);
            !between.begun.is_empty() || begins_a_turn(&ev, &self.session_id)
        };
        if !begins {
            match ev {
                Incoming::Request { id, method, params } => {
                    self.decline_idle(id, &method, &params).await
                }
                Incoming::Notification { method, params } if method == "session/update" => {
                    self.idle_update(&params)
                }
                Incoming::Notification { method, params } if method == SIGNED_IN => {
                    crate::util::locked(&c.between)
                        .sign_ins
                        .retain(|sign_in| params["elicitationId"] != sign_in.id.as_str());
                }
                _ => {}
            }
            return;
        }
        let (first, behind) = {
            let mut between = crate::util::locked(&c.between);
            let first = between.begun.is_empty();
            between.begun.push(ev);
            // A turn that no background work accounts for is one it had
            // scheduled: nobody is there for that.
            let reports = between.due()
                || between
                    .background
                    .values()
                    .any(|task| task.schedule.is_none());
            if first && !between.due() {
                between
                    .background
                    .retain(|_, task| task.schedule != Some(Schedule::Once));
            }
            let behind = crate::claude_acp::background::Behind {
                attended: reports && c.attended.load(Ordering::SeqCst),
                plan_allowed: reports && c.plan_allowed.load(Ordering::SeqCst),
            };
            (first, behind)
        };
        if first {
            let weak = Arc::downgrade(self);
            tokio::spawn(async move { Self::show_begun(weak, behind).await });
        }
    }

    /// What came so far of the turn the agent began itself, taken for its run.
    pub(super) fn take_begun(&self) -> Vec<Incoming> {
        match (&self.claude, &self.antigravity) {
            (Some(c), _) => std::mem::take(&mut crate::util::locked(&c.between).begun),
            (_, Some(a)) => std::mem::take(&mut crate::util::locked(&a.between).begun),
            _ => vec![],
        }
    }

    /// The thread to show such a turn in, and what its message says. `None`
    /// when there is none (any more).
    pub(super) fn begun_for(&self) -> Option<(&str, &'static str)> {
        if let Some(a) = &self.antigravity {
            return (!crate::util::locked(&a.between).begun.is_empty())
                .then_some((a.thread_id.as_str(), "Antigravity continued by itself."));
        }
        let c = self.claude.as_ref()?;
        let between = crate::util::locked(&c.between);
        if between.begun.is_empty() {
            return None;
        }
        let text = if between.due() {
            "Background work finished."
        } else {
            "Claude continued by itself."
        };
        Some((c.thread_id.as_str(), text))
    }

    /// Has a run opened for the turn the agent began. While the thread still
    /// closes the last one it waits; a run the user started meanwhile shows
    /// the turn instead.
    pub(super) async fn show_begun(
        weak: std::sync::Weak<Self>,
        behind: crate::claude_acp::background::Behind,
    ) {
        loop {
            let (Some(me), Some(host)) = (weak.upgrade(), super::super::HOST.get()) else {
                return;
            };
            let Some((thread, text)) = me.begun_for().filter(|_| me.usable()) else {
                return;
            };
            match host
                .agent_began(thread, &me.instance, text.to_owned(), behind)
                .await
            {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => {
                    tracing::info!(%thread, "a turn the agent began is not shown: {e}");
                    for ev in me.take_begun() {
                        if let Incoming::Request { id, method, params } = ev {
                            me.decline_idle(id, &method, &params).await;
                        }
                    }
                    return;
                }
            }
            drop(me);
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    /// The process ends, and what it ran in the background with it.
    pub(super) fn background_gone(&self, c: &Claude) {
        let had = {
            let mut between = crate::util::locked(&c.between);
            between.ended = None;
            !std::mem::take(&mut between.background).is_empty()
        };
        if had && let Some(host) = super::super::HOST.get() {
            host.background_between_turns(&c.thread_id, &self.session_id, vec![]);
        }
    }

    pub(super) async fn stop_idle_drain(&self) {
        let running = crate::util::locked(&self.idle).take();
        if let Some((stop, task)) = running {
            let _ = stop.send(());
            task.abort();
            let _ = task.await;
        }
    }

    /// A request the agent made that no run can show: answered as cancelled, in the shape its kind takes.
    pub(super) async fn decline_idle(&self, id: Value, method: &str, params: &Value) {
        if mcp_sign_in::is_one(method, params)
            && let Some(c) = &self.claude
            && let Some(sign_in) = McpSignIn::read(id.clone(), params)
        {
            crate::util::locked(&c.between).sign_ins.push(sign_in);
            return;
        }
        tracing::info!(session = %self.session_id, %method, "declined a request the agent made outside a turn");
        let sent = match method {
            "session/request_permission" => {
                self.rpc
                    .respond(id, json!({ "outcome": { "outcome": "cancelled" } }))
                    .await
            }
            "elicitation/create" => self.rpc.respond(id, json!({ "action": "cancel" })).await,
            other => {
                self.rpc
                    .respond_error(
                        id,
                        -32601,
                        &format!("domovoi-server does not offer {other}"),
                    )
                    .await
            }
        };
        if sent.is_err() {
            self.broken.store(true, Ordering::SeqCst);
        }
    }

    /// What Claude says between turns that is kept: its commands, its mode
    /// and options, and the end of a command it had left running.
    pub(super) fn idle_update(&self, params: &Value) {
        // A subagent's last words, after the turn it worked for.
        if params["sessionId"] != self.session_id.as_str() {
            return;
        }
        let u = &params["update"];
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "available_commands_update" => crate::providers::remember_claude_commands_listed(
                &self.instance,
                &self.cwd(),
                listed_commands(u),
            ),
            // Updates to a command left running between turns: accumulate output and persist its end.
            "tool_call_update" => {
                let (Some(c), Some(id)) = (&self.claude, u["toolCallId"].as_str()) else {
                    return;
                };
                let finished_status = matches!(u["status"].as_str(), Some("completed" | "failed"));
                let (ended, left) = {
                    let mut between = crate::util::locked(&c.between);
                    let Some(task) = between.background.get_mut(id) else {
                        return;
                    };
                    task.terminal.take(&u["_meta"]);
                    let exited = task.terminal.exit.is_some();
                    if !exited && !finished_status {
                        return;
                    }
                    let removed = between.background.remove(id);
                    between.ended = Some(std::time::Instant::now());
                    let failed = u["status"] == "failed"
                        || removed
                            .as_ref()
                            .and_then(|t| t.terminal.exit.flatten())
                            .is_some_and(|code| code != 0);
                    let outcome =
                        removed.map(|t| (t.terminal.output, t.terminal.exit.flatten(), failed));
                    (outcome, background_tasks(&between.background))
                };
                if let Some(host) = super::super::HOST.get() {
                    if let Some((output, exit_code, failed)) = ended {
                        host.background_command_finished(
                            &c.thread_id,
                            id,
                            output,
                            exit_code,
                            failed,
                        );
                    }
                    host.background_between_turns(&c.thread_id, &self.session_id, left);
                }
            }
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
                }
            }
            "config_option_update" => {
                if let Some(options) = u["configOptions"].as_array() {
                    crate::util::locked(&self.session)["configOptions"] =
                        Value::Array(options.clone());
                }
            }
            "notice" => {
                if let Some(c) = &self.claude {
                    crate::util::locked(&c.between).keep_notice(u);
                }
            }
            _ => {}
        }
    }
}
