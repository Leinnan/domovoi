//! A turn: the prompt, what comes back, steering.

use super::*;

impl AcpSession {
    /// The prompt's content blocks: images the agent takes, then the text
    /// (with the instructions about Domovoi's tools on the session's first).
    pub(super) fn prompt(&self, input: &TurnInput) -> Vec<Value> {
        use base64::Engine as _;
        let mut blocks = vec![];
        if self.antigravity.is_some() {
            blocks = crate::antigravity::protocol::attachment_blocks(
                &input.images,
                &input.files,
                &self.prompt_caps,
            );
        } else if self.prompt_caps["image"] == true || self.cli == Some(crate::acp_cli::Kind::Grok)
        {
            // Grok takes images though it says it doesn't.
            for (mime, path) in &input.images {
                if let Ok(bytes) = std::fs::read(path) {
                    blocks.push(json!({ "type": "image", "mimeType": mime, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
                }
            }
        }
        if self.claude.is_some() {
            // A `$skill` mention: Claude expands `/skill` at the start of the last text block.
            let mut texts =
                crate::skills::claude_dispatch(&input.text, &crate::skills::claude(&self.instance))
                    .unwrap_or_else(|| vec![input.text.clone()]);
            super::super::claude::ask_ultrathink(&input.model_selection, &mut texts);
            blocks.extend(
                texts
                    .into_iter()
                    .map(|text| json!({ "type": "text", "text": text })),
            );
            return blocks;
        }
        let leading_command = input.text.trim_start().starts_with('/');
        let mut instructions = Vec::new();
        let legacy_antigravity = self.antigravity.is_some() && !self.appends_system_prompt;
        if legacy_antigravity && !leading_command {
            instructions.push(crate::agent_instructions::question_guidance(
                "ask_question",
                Some(&input.interaction_mode),
            ));
        }
        let tools = crate::mcp::session_for(&input.thread_id).is_some();
        if !leading_command
            && !self.instructed.load(Ordering::SeqCst)
            && let Some(text) = crate::agent_instructions::for_thread(&input.thread_id, tools)
        {
            self.instructed.store(true, Ordering::SeqCst);
            instructions.push(text);
        }
        let text = if instructions.is_empty() {
            input.text.clone()
        } else {
            format!(
                "<domovoi_instructions>\n{}\n</domovoi_instructions>\n\n<user_request>\n{}\n</user_request>",
                instructions.join("\n\n"),
                input.text
            )
        };
        blocks.push(json!({ "type": "text", "text": text }));
        blocks
    }

    /// Whether a claude.ai plan that pays for a run nobody attends keeps
    /// enough of its week for its owner. Its limits are read now: a run that
    /// cannot tell does not start.
    pub(super) async fn plan_has_room(&self, input: &TurnInput) -> Result<(), String> {
        let on_plan = self.claude.is_some()
            && !input.attended
            && !crate::model_services::claude::is_direct_api(&input.model_backend);
        if !on_plan {
            return Ok(());
        }
        let account = crate::claude_acp::account::read(&self.instance, false).await?;
        if account.verdict != crate::claude_acp::account::Verdict::Subscription {
            return Ok(());
        }
        let read = self.rpc.request("quota/status", json!({}));
        let windows = match tokio::time::timeout(QUOTA_LIMIT, read).await {
            Ok(Ok(status)) => crate::usage_limits::claude_quota_windows(&status),
            _ => vec![],
        };
        crate::usage_limits::merge(&self.instance, windows.clone());
        crate::claude_acp::background::has_room(&windows, &input.model_selection.model)
    }

    /// Runs one turn. Returns the turn and whether the agent is still usable.
    pub async fn run_turn(
        &self,
        mut turn: Turn,
        mut input: TurnInput,
        mut controls: mpsc::UnboundedReceiver<Control>,
    ) -> (Turn, bool) {
        turn.session(
            ProviderSessionStatus::Ready,
            &input.cwd,
            &input.model_selection.model,
            None,
        );
        turn.thread_status(ProviderThreadStatus::Active, Some(&self.session_id));
        self.stop_idle_drain().await;
        // The run shows a turn Claude began itself: it is at work already.
        let begun = turn.run.started_by_agent == Some(true);
        // What came of such a turn so far. A run the user started meanwhile shows it too.
        let mut replay = std::collections::VecDeque::new();
        let mut background = BTreeMap::new();
        let mut children = HashMap::new();
        if let Some(c) = &self.claude {
            let mut between = crate::util::locked(&c.between);
            replay.extend(std::mem::take(&mut between.begun));
            background = std::mem::take(&mut between.background);
            children = std::mem::take(&mut between.children);
            between.ended = None;
            c.attended.store(input.attended, Ordering::SeqCst);
            c.plan_allowed.store(input.plan_allowed, Ordering::SeqCst);
        }
        let mut step_before_begun = None;
        if let Some(a) = &self.antigravity {
            replay.extend(self.take_begun());
            step_before_begun = crate::util::locked(&a.between).step;
            a.attended.store(input.attended, Ordering::SeqCst);
        }
        let mut events = self.events.lock().await;
        while let Ok(ev) = events.try_recv() {
            match ev {
                ev if !matches!(ev, Incoming::Closed)
                    && (!replay.is_empty()
                        || (self.claude.is_some() && begins_a_turn(&ev, &self.session_id))) =>
                {
                    replay.push_back(ev)
                }
                Incoming::Closed => {
                    self.broken.store(true, Ordering::SeqCst);
                    turn.complete(
                        TurnEnd::Failed,
                        Some(if self.claude.is_some() {
                            "Claude Code exited."
                        } else {
                            "The ACP agent exited."
                        }),
                    );
                    return (turn, false);
                }
                // What the agent asked since the last turn was never shown: declined, not left waiting.
                Incoming::Request { id, method, params }
                    if self.claude.is_some() || self.antigravity.is_some() =>
                {
                    self.decline_idle(id, &method, &params).await
                }
                Incoming::Notification { method, params }
                    if self.claude.is_some() && method == "session/update" =>
                {
                    self.idle_update(&params)
                }
                Incoming::Notification { method, params }
                    if self.antigravity.is_some()
                        && method == "session/update"
                        && self.current_turn_event(&params) =>
                {
                    self.idle_antigravity_update(&params["update"])
                }
                // A terminal asked about between turns is answered still.
                Incoming::Request { id, method, params }
                    if method.starts_with("terminal/") && self.terminals.is_some() =>
                {
                    self.terminal_request(
                        id,
                        &method,
                        params,
                        turn.run.id.as_str(),
                        &input.runtime_mode,
                    )
                    .await;
                }
                _ => {}
            }
        }
        // `/logout` alone: Domovoi signs no account out (the Google one is the
        // machine's shared agy sign-in); the turn says where to do it.
        if self.antigravity.is_some()
            && crate::antigravity::auth::is_logout_prompt(&input.text, !input.images.is_empty())
        {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.item(
                "logout",
                Work::Notice {
                    message: crate::antigravity::auth::sign_out_answer(&self.instance),
                },
                TurnItemStatus::Completed,
            );
            turn.complete(TurnEnd::Completed, None);
            return (turn, self.usable());
        }
        if self.antigravity.is_some()
            && let Some(refused) = crate::antigravity::protocol::goal_control(
                &input.text,
                !input.images.is_empty() || !input.files.is_empty(),
            )
        {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(refused));
            return (turn, self.usable());
        }
        if self.antigravity.is_some() {
            let trimmed = input.text.trim_start();
            let is_goal = trimmed
                .strip_prefix("/goal")
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
            if is_goal {
                let acct = crate::antigravity::account(&self.instance);
                let cwd = self.cwd();
                let has_catalog =
                    acct.commands_by_cwd.contains_key(&cwd) || !acct.slash_commands.is_empty();
                if has_catalog
                    && !crate::antigravity::supports_native_goals(&self.instance, Some(&cwd))
                {
                    turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
                    turn.complete(
                        TurnEnd::Failed,
                        Some("This Antigravity runtime does not advertise native /goal support."),
                    );
                    return (turn, self.usable());
                }
            }
        }
        if !begun && let Err(e) = self.apply_selection(&input).await {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(&e));
            return (turn, self.usable());
        }
        let elsewhere = match &self.claude {
            Some(_) if !begun => {
                let config = crate::claude_acp::config_dir(&self.instance);
                crate::claude_acp::writers::other(config, self.session_id.clone()).await
            }
            _ => None,
        };
        if elsewhere == Some(crate::claude_acp::writers::Other::Busy) {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(crate::claude_acp::writers::BUSY));
            return (turn, self.usable());
        }
        if !begun && let Err(e) = self.plan_has_room(&input).await {
            turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
            turn.complete(TurnEnd::Failed, Some(&e));
            return (turn, self.usable());
        }
        turn.turn_started(&format!("pending:{}", crate::util::new_uuid()));
        if elsewhere.is_some() {
            turn.item(
                "open-elsewhere",
                Work::Notice {
                    message: crate::claude_acp::writers::OPEN_ELSEWHERE.to_owned(),
                },
                TurnItemStatus::Completed,
            );
        }
        if self.claude.is_some() && input.paid_by_other {
            turn.item(
                "paid-by",
                Work::Notice {
                    message: format!(
                        "This run is on {}, the account for background work. The thread stays on its own.",
                        crate::provider_switch::label(&self.instance)
                    ),
                },
                TurnItemStatus::Completed,
            );
        }
        if self
            .claude
            .as_ref()
            .is_some_and(|c| c.untrusted_folder && !c.untrusted_told.swap(true, Ordering::SeqCst))
        {
            let message = "This folder holds a pull request from another repository. Claude does not load the hooks, skills, MCP servers and CLAUDE.md that came with it until you trust the folder.".to_owned();
            turn.item(
                "untrusted-folder",
                Work::Notice { message },
                TurnItemStatus::Completed,
            );
        }
        if self
            .claude
            .as_ref()
            .is_some_and(|c| c.lost.swap(false, Ordering::SeqCst))
        {
            let message = "Claude Code no longer has this conversation's session, so it started a new one: it does not remember the earlier turns.".to_owned();
            turn.item(
                "claude-session-lost",
                Work::Notice { message },
                TurnItemStatus::Completed,
            );
        }
        if let Some(c) = &self.claude {
            let notes = std::mem::take(&mut crate::util::locked(&c.notes).waiting);
            turn.notices("claude-session", notes);
        }
        // A new session in a conversation that went on before is told of it. A
        // command must stay the first thing in its message: the next one tells.
        if !begun
            && let Some(a) = &self.antigravity
            && !crate::orchestration::commands::is_slash_command(&input.text, &[])
            && a.untold.swap(false, Ordering::SeqCst)
            && let Some(context) = crate::orchestration::commands::lost_session_context(
                turn.store(),
                &a.thread_id,
                &turn.run,
            )
        {
            input.text = format!("{context}{}", input.text);
            let message = if a.lost.swap(false, Ordering::SeqCst) {
                "Antigravity could not go on in this conversation's session, so it started a new one. It was given the conversation so far as text."
            } else {
                "Antigravity started a new session here. It was given the conversation so far as text."
            };
            turn.item(
                "antigravity-session-new",
                Work::Notice {
                    message: message.to_owned(),
                },
                TurnItemStatus::Completed,
            );
        }
        let prompt = self.prompt(&input);
        // Where the agent's session log stands, to read what this prompt adds to it.
        let log_snapshot = self.antigravity.as_ref().and_then(|a| {
            crate::antigravity::protocol::log_snapshot(&a.profile_home, &self.session_id)
        });
        let log_mark = log_snapshot.map(|m| m.idx);
        if !begun
            && let Some(ag) = &self.antigravity
            && !ag.mcp_waited.swap(true, Ordering::SeqCst)
        {
            crate::antigravity::launch::wait_for_profile_mcp_servers(
                &ag.profile_home,
                ag.spawned_at,
            )
            .await;
        }
        let rpc = self.rpc.clone();
        let session_id = self.session_id.clone();
        let (done_tx, mut done) = tokio::sync::oneshot::channel();
        if !begun {
            tokio::spawn(async move {
                let _ = done_tx.send(
                    rpc.request(
                        "session/prompt",
                        json!({ "sessionId": session_id, "prompt": prompt }),
                    )
                    .await,
                );
            });
        }
        let antigravity = self.antigravity.is_some();
        let claude = self.claude.is_some();
        let mut state = TurnState {
            antigravity,
            interaction_mode: input.interaction_mode.clone(),
            plan_key: if claude {
                format!("claude-plan:{}", turn.run.id)
            } else {
                format!("antigravity-plan:{}", turn.run.id)
            },
            ..TurnState::default()
        };
        state.claude.background = background;
        state.claude.children = children;
        state.claude.waiting = begun && claude;
        if claude {
            state.publish_claude_background(&mut turn);
        }
        if let Some(c) = &self.claude {
            for said in std::mem::take(&mut crate::util::locked(&c.between).notices) {
                state.claude_notice(&mut turn, said);
            }
            let waiting = std::mem::take(&mut crate::util::locked(&c.between).sign_ins);
            for sign_in in waiting.into_iter().filter(McpSignIn::still_open) {
                self.ask_to_sign_in(&mut state, &mut turn, sign_in, None);
            }
        }
        let steers: Arc<std::sync::Mutex<SteerWaits>> = Arc::default();
        let mut interrupted = false;
        let mut prompt_done = begun;
        let mut message_questions_ready = false;
        let mut ag_usage_limit_hit = false;
        // The session is of no more use: the next turn opens another.
        let mut poisoned = false;
        let mut awaiting_background = begun;
        // Claude is in a turn it began itself, which its result ends.
        let mut own_turn = begun && claude;
        let mut wake_activity_seen = begun;
        let mut parent_step_before_wake: Option<i64> = step_before_begun;
        let mut wake_deadline: Option<tokio::time::Instant> =
            (begun && claude).then(|| tokio::time::Instant::now() + claude_command_wait());
        let mut settle_deadline: Option<tokio::time::Instant> = None;
        let mut poll = tokio::time::interval(antigravity_poll_interval());
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let inactivity_limit = crate::antigravity::activity::inactivity_limit();
        let mut timed_out = false;
        let mut queued_at_deadline: Option<usize> = None;
        let grace = tokio::time::sleep(std::time::Duration::MAX / 4);
        tokio::pin!(grace);
        let sign_in = async {
            match &self.antigravity {
                Some(a) => a.auth_url.wait().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(sign_in);
        let (end, error) = loop {
            // A subagent that ended waits for no answer.
            for child in std::mem::take(&mut state.ended_children) {
                state
                    .cancel_child_requests(&self.rpc, &mut turn, &child)
                    .await;
            }
            let watch_quiet = antigravity
                && !interrupted
                && !timed_out
                && state.asked.is_empty()
                && state.questions.is_empty();
            let quiet_deadline = state.activity.deadline(inactivity_limit);
            if watch_quiet && tokio::time::Instant::now() >= quiet_deadline {
                if queued_at_deadline.is_none() {
                    if let Some(ag) = &self.antigravity {
                        state.poll_antigravity_activity(
                            &mut turn,
                            ag,
                            &self.session_id,
                            log_mark,
                            self.rpc.pid(),
                        );
                    }
                    if tokio::time::Instant::now() < state.activity.deadline(inactivity_limit) {
                        continue;
                    }
                    // Process the ACP updates already queued. New traffic
                    // must show progress to postpone the deadline.
                    queued_at_deadline = Some(events.len());
                }
                if queued_at_deadline == Some(0)
                    && !events.is_closed()
                    && controls.is_empty()
                    && (prompt_done || done.is_empty())
                {
                    let now = tokio::time::Instant::now();
                    tracing::warn!(thread = %turn.thread_id, run = %turn.run.id, session = %self.session_id,
                        last_progress = state.activity.source, quiet_ms = now.duration_since(state.activity.last_progress).as_millis() as u64,
                        running_commands = state.activity.running_commands(), "Antigravity turn reached the inactivity limit");
                    self.broken.store(true, Ordering::SeqCst);
                    timed_out = true;
                    let deadline = now + cancel_grace();
                    let cancel = self.rpc.notify(
                        "session/cancel",
                        Some(json!({ "sessionId": self.session_id })),
                    );
                    if !matches!(tokio::time::timeout_at(deadline, cancel).await, Ok(Ok(()))) {
                        break inactivity_failure(&turn, "send_failed");
                    }
                    grace.as_mut().reset(deadline);
                    continue;
                }
            } else {
                queued_at_deadline = None;
            }
            tokio::select! {
                answer = &mut done, if !prompt_done => {
                    // The reader passed on what came before the answer first: take it in.
                    while let Ok(ev) = events.try_recv() {
                        if claude && matches!(ev, Incoming::Request { .. }) {
                            // A subagent that goes on asks already: answered in its turn.
                            replay.push_back(ev);
                            break;
                        }
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    if let Ok(Ok(r)) = &answer
                        && antigravity
                        && let Some((input_tokens, cached, output, reasoning)) = crate::antigravity::acp::prompt_usage(&r["usage"])
                    {
                        let window = state.window.clone();
                        turn.token_usage(WindowUse {
                            used_tokens: window.as_ref().map_or(input_tokens, |w| w.0),
                            max_tokens: window.and_then(|w| w.1),
                            input_tokens,
                            cached_input_tokens: cached,
                            output_tokens: output,
                            reasoning_output_tokens: reasoning,
                        });
                    }
                    if timed_out {
                        break inactivity_failure(&turn, match &answer {
                            Ok(Ok(r)) if r["stopReason"] == "cancelled" => "acknowledged",
                            Ok(Ok(_)) => "prompt_finished",
                            _ => "prompt_failed",
                        });
                    }
                    if let (Ok(Ok(r)), Some(a)) = (&answer, &self.antigravity)
                        && !interrupted
                        && r["stopReason"] != "cancelled"
                        && let Some(failure) = crate::antigravity::protocol::outcome_for_mark(
                            &a.profile_home,
                            &self.session_id,
                            log_snapshot,
                            r["stopReason"].as_str(),
                            false,
                        )
                    {
                        if failure.broken_session {
                            self.broken.store(true, Ordering::SeqCst);
                        }
                        poisoned = failure.poisoned;
                        if failure.usage_limit {
                            let reset = failure
                                .reset_at
                                .map(domovoi_model::typed::Timestamp::from)
                                .or_else(|| {
                                    crate::usage_limits::exhausted_reset_at_for_model(
                                        &self.instance,
                                        Some(&input.model_selection.model),
                                    )
                                });
                            turn.usage_limited(reset);
                            ag_usage_limit_hit = true;
                        }
                        break (TurnEnd::Failed, Some(failure.message));
                    }
                    message_questions_ready = matches!(&answer, Ok(Ok(r)) if r["stopReason"] == "end_turn");
                    if let (Ok(Ok(r)), true) = (&answer, claude) {
                        // What the turn's model calls took, against the window last reported.
                        let n = |key: &str| r["usage"][key].as_u64().unwrap_or(0);
                        let input_tokens = n("inputTokens") + n("cachedReadTokens") + n("cachedWriteTokens");
                        if input_tokens > 0 {
                            let window = state.window.clone();
                            turn.token_usage(WindowUse {
                                used_tokens: window.as_ref().map_or(input_tokens + n("outputTokens"), |w| w.0),
                                max_tokens: window.and_then(|w| w.1),
                                input_tokens,
                                cached_input_tokens: n("cachedReadTokens"),
                                output_tokens: n("outputTokens"),
                                reasoning_output_tokens: 0,
                            });
                        }
                    }
                    let outcome = match answer {
                        // Claude's plan was taken and it was told to keep planning,
                        // which ends its turn as a stop: the plan is the turn's result.
                        Ok(Ok(r)) if claude && state.claude.plan_captured && !interrupted && r["stopReason"] == "cancelled" => (TurnEnd::Completed, None),
                        Ok(Ok(r)) => match r["stopReason"].as_str() {
                            Some("cancelled") => (TurnEnd::Interrupted, None),
                            Some("refusal") => (TurnEnd::Failed, Some("The agent refused to go on.".to_owned())),
                            _ if interrupted => (TurnEnd::Interrupted, None),
                            _ => (TurnEnd::Completed, None),
                        },
                        Ok(Err(_)) if interrupted => (TurnEnd::Interrupted, None),
                        Ok(Err(e)) if antigravity && crate::antigravity::launch::sign_in_required(&e) => {
                            self.signed_out();
                            (TurnEnd::Failed, Some(crate::antigravity::SIGN_IN_REQUIRED.to_owned()))
                        }
                        Ok(Err(e)) if antigravity => {
                            let explained = crate::antigravity::launch::explain(&e);
                            if let Some(failure) = crate::antigravity::protocol::session_failure(&format!("{explained} {e}")) {
                                self.broken.store(true, Ordering::SeqCst);
                                poisoned = failure.poisoned;
                                break (TurnEnd::Failed, Some(failure.message));
                            }
                            if let Some(parsed_reset) = crate::failover::classify_usage_limit_error(&explained) {
                                let reset = parsed_reset
                                    .map(domovoi_model::typed::Timestamp::from)
                                    .or_else(|| {
                                        crate::usage_limits::exhausted_reset_at_for_model(
                                            &self.instance,
                                            Some(&input.model_selection.model),
                                        )
                                    });
                                turn.usage_limited(reset);
                                ag_usage_limit_hit = true;
                            }
                            (TurnEnd::Failed, Some(format!("Antigravity failed the turn: {explained}")))
                        }
                        Ok(Err(e)) if claude => {
                            use crate::claude_acp::Refusal;
                            let claude = self.claude.as_ref();
                            if crate::model_services::failures::suggests_balance(
                                crate::claude_acp::classify(&e).0.as_ref(),
                            ) {
                                if let Some(id) = claude.and_then(|c| c.service_id.as_deref())
                                    && let Some(state) = crate::state::STATE.get()
                                {
                                    crate::model_services::balance::note_usage(
                                        &state.paths.userdata,
                                        id,
                                        true,
                                    );
                                }
                            }
                            let (refusal, said) = crate::claude_acp::classify_for(
                                claude.and_then(|claude| claude.service.as_deref()),
                                &e,
                            );
                            match refusal {
                                // The latest reset: resuming then finds every limit open again.
                                Some(Refusal::UsageLimit(reset)) => turn.usage_limited(state.claude.limit_reset().or(reset)),
                                Some(Refusal::Subscription | Refusal::SignedOut) => crate::claude_acp::account::forget(&self.instance),
                                _ if !state.claude.rejected_limits.is_empty() => turn.usage_limited(state.claude.limit_reset()),
                                _ => {}
                            }
                            (TurnEnd::Failed, Some(said))
                        }
                        // Grok's and Kiro's prompt errors carry a message meant for the user.
                        Ok(Err(crate::jsonrpc::RpcError::Remote(e))) if self.cli.is_some() && e["message"].as_str().is_some_and(|m| !m.trim().is_empty()) => {
                            if self.cli == Some(crate::acp_cli::Kind::Grok) && e["code"] == crate::acp_cli::grok::RATE_LIMITED {
                                turn.usage_limited(None);
                            }
                            (TurnEnd::Failed, Some(bounded(e["message"].as_str().unwrap_or_default().trim(), 2000)))
                        }
                        Ok(Err(e)) => (TurnEnd::Failed, Some(format!("The ACP agent failed the turn: {e}"))),
                        Err(_) => (TurnEnd::Failed, Some("The ACP agent stopped answering.".to_owned())),
                    };
                    // Claude replied but commands it left in the background go on:
                    // the run waits for its report (a turn Claude starts by
                    // itself, whose result ends it), a while and not forever.
                    if outcome.0 == TurnEnd::Completed && !interrupted && claude && state.claude.awaited() > 0 {
                        prompt_done = true;
                        awaiting_background = true;
                        state.claude_waits(&mut turn);
                        wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                        continue;
                    }
                    if outcome.0 == TurnEnd::Completed
                        && !interrupted
                        && let Some(ag) = &self.antigravity
                    {
                        let _ = state.poll_antigravity_subagents(&mut turn, ag, &self.session_id);
                        if state.has_awaitable_background(ag, &self.session_id) {
                            prompt_done = true;
                            awaiting_background = true;
                            parent_step_before_wake = crate::antigravity::child_work::latest_step_idx(&ag.profile_home, &self.session_id);
                            state.activity.progress("background work started");
                            continue;
                        }
                    }
                    break outcome;
                }
                _ = poll.tick(), if antigravity && !timed_out && (!state.bg_subagents.is_empty() || awaiting_background || state.activity.running_commands() > 0) => {
                    if let Some(ag) = &self.antigravity {
                        state.poll_antigravity_activity(
                            &mut turn,
                            ag,
                            &self.session_id,
                            log_mark,
                            self.rpc.pid(),
                        );
                        if awaiting_background {
                            if !state.bg_subagents.is_empty() {
                                wake_deadline = None;
                                settle_deadline = None;
                            } else if !wake_activity_seen {
                                wake_deadline.get_or_insert_with(|| tokio::time::Instant::now() + wake_start_deadline());
                            } else if state.active_tools.is_empty() && state.asked.is_empty() && state.questions.is_empty() {
                                if crate::antigravity::child_work::parent_turn_settled(&ag.profile_home, &self.session_id, parent_step_before_wake) {
                                    while let Ok(ev) = events.try_recv() {
                                        if let Incoming::Notification { method, params } = ev
                                            && method == "session/update" && self.current_turn_event(&params)
                                        {
                                            self.update(&mut state, &mut turn, &params, &steers);
                                        }
                                    }
                                    break (TurnEnd::Completed, None);
                                }
                                settle_deadline.get_or_insert_with(|| tokio::time::Instant::now() + wake_settle_deadline());
                            } else {
                                settle_deadline = None;
                            }
                        }
                    }
                }
                _ = tokio::time::sleep_until(wake_deadline.unwrap_or_else(tokio::time::Instant::now)), if wake_deadline.is_some() && !timed_out && (!claude || interrupted || (state.asked.is_empty() && state.claude.forms.is_empty() && state.claude.children_at_work().next().is_none())) => {
                    // What came as the wait ran out is taken in first: it may go on.
                    if claude && !interrupted && !events.is_empty() {
                        wake_deadline = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(1));
                        continue;
                    }
                    while let Ok(ev) = events.try_recv() {
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    break (if interrupted { TurnEnd::Interrupted } else { TurnEnd::Completed }, None);
                }
                _ = tokio::time::sleep_until(settle_deadline.unwrap_or_else(tokio::time::Instant::now)), if settle_deadline.is_some() && !timed_out => {
                    while let Ok(ev) = events.try_recv() {
                        if let Incoming::Notification { method, params } = ev
                            && method == "session/update" && self.current_turn_event(&params)
                        {
                            self.update(&mut state, &mut turn, &params, &steers);
                        }
                    }
                    break (TurnEnd::Completed, None);
                }
                Some(c) = controls.recv() => match c {
                    Control::Respond { request_id, decision, answers } => {
                        let pending = state.asked.len() + state.questions.len();
                        if let Some((rpc_id, params)) = state.questions.remove(&request_id) {
                            let reply = crate::antigravity::acp::question_answer(&params, answers.as_ref()).filter(|_| decision != "cancel" && decision != "decline");
                            let _ = self.rpc.respond(rpc_id, reply.unwrap_or_else(|| json!({ "outcome": { "outcome": "cancelled" } }))).await;
                            turn.resolve_request(&request_id, &decision, answers.as_ref());
                        } else if let Some((rpc_id, params)) = state.xai_questions.remove(&request_id) {
                            let given = answers.as_ref().filter(|_| decision != "cancel" && decision != "decline");
                            let _ = self.rpc.respond(rpc_id, crate::acp_cli::grok::question_answer(&params, given)).await;
                            turn.resolve_request(&request_id, &decision, answers.as_ref());
                        } else if let Some(sign_in) = state.claude.sign_ins.remove(&request_id) {
                            let given = answers.as_ref()
                                .filter(|_| super::super::turn::decision_allows(&decision))
                                .and_then(|a| a.get(mcp_sign_in::QUESTION))
                                .and_then(Value::as_str);
                            // The address holds a code: what is kept is that it was answered.
                            turn.resolve_request(&request_id, &decision, None);
                            match sign_in.answered(given).await {
                                mcp_sign_in::Answer::Opened => {
                                    let _ = self.rpc.respond(sign_in.request, json!({ "action": "accept" })).await;
                                }
                                mcp_sign_in::Answer::Declined => {
                                    let _ = self.rpc.respond(sign_in.request, json!({ "action": "decline" })).await;
                                }
                                mcp_sign_in::Answer::Again(problem) => self.ask_to_sign_in(&mut state, &mut turn, sign_in, Some(problem)),
                            }
                        } else if let Some((rpc_id, params)) = state.antigravity_forms.remove(&request_id) {
                            let given = answers.as_ref().filter(|a| !a.is_empty()).filter(|_| super::super::turn::decision_allows(&decision));
                            let reply = given.map_or_else(|| json!({ "action": "decline" }), |a| crate::antigravity::acp::elicitation_answer(&params, a));
                            let _ = self.rpc.respond(rpc_id, reply).await;
                        } else if let Some((rpc_id, params)) = state.claude.forms.remove(&request_id) {
                            let given = answers.as_ref().filter(|a| !a.is_empty()).filter(|_| super::super::turn::decision_allows(&decision));
                            let reply = given.map_or_else(|| json!({ "action": "decline" }), |a| crate::claude_acp::forms::answer(&params, a));
                            let _ = self.rpc.respond(rpc_id, reply).await;
                            turn.resolve_request(&request_id, &decision, given);
                        } else if let Some((rpc_id, options)) = state.asked.remove(&request_id) {
                            let (kind, session_offered, item) = state.asked_kinds.remove(&request_id).unwrap_or_default();
                            // A card that never offered "this session" is not answered with it.
                            let decision = if decision == "acceptForSession" && !session_offered { "accept".to_owned() } else { decision };
                            // Claude's "always" writes rules of its own choosing, some into
                            // the user's settings files. Allowed for the thread is kept by
                            // Domovoi instead, and Claude is answered for this once.
                            let mut answered = decision.as_str();
                            if let (Some(c), Some((tool, tool_input))) = (&self.claude, state.claude.asked.remove(&request_id))
                                && matches!(decision.as_str(), "acceptForSession" | "acceptAlways")
                            {
                                c.allow_for_thread(&input.thread_id, &tool, &tool_input);
                                answered = "accept";
                            }
                            // `agy` offers no lasting answer: Domovoi keeps it.
                            if let (Some(a), Some((tool, tool_input))) = (&self.antigravity, state.antigravity_asked.remove(&request_id))
                                && matches!(decision.as_str(), "acceptForSession" | "acceptAlways")
                            {
                                let lasting = !matches!(kind.as_str(), "edit" | "delete" | "move");
                                crate::thread_permissions::ANTIGRAVITY_RULES.allow(&a.granted, &input.thread_id, &tool, &tool_input, lasting);
                                answered = "accept";
                            }
                            if kind == "execute" && matches!(decision.as_str(), "accept" | "acceptForSession") {
                                let mut grants = crate::util::locked(&self.grants);
                                if decision == "acceptForSession" {
                                    grants.session = true;
                                } else {
                                    grants.turn = Some(turn.run.id.as_str().to_owned());
                                }
                            }
                            let outcome = permission_outcome(&options, answered);
                            if antigravity {
                                state.activity.permission_answered(&item, super::super::turn::decision_allows(answered) && outcome["outcome"]["outcome"] == "selected");
                            }
                            let _ = self.rpc.respond(rpc_id, outcome).await;
                            turn.resolve_request(&request_id, &decision, None);
                        }
                        if claude && awaiting_background {
                            wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                        }
                        if antigravity && pending > state.asked.len() + state.questions.len() {
                            state.activity.progress("user response");
                        }
                    }
                    Control::Interrupt => {
                        if timed_out {
                            continue;
                        }
                        interrupted = true;
                        let mut cancel = json!({ "sessionId": self.session_id });
                        if let Some(meta) = self.cli.and_then(crate::acp_cli::Kind::cancel_meta) {
                            cancel["_meta"] = meta;
                        }
                        let _ = self.rpc.notify("session/cancel", Some(cancel)).await;
                        // A cancelled turn answers what it asked as cancelled (ACP).
                        state.cancel_requests(&self.rpc, &mut turn).await;
                        if own_turn {
                            // Its last words are this run's, not the start of another.
                            wake_deadline = Some(tokio::time::Instant::now() + CLAUDE_STOP_WAIT);
                            continue;
                        }
                        if awaiting_background {
                            break (TurnEnd::Interrupted, None);
                        }
                        if antigravity {
                            grace.as_mut().reset(tokio::time::Instant::now() + cancel_grace());
                        } else if claude {
                            grace.as_mut().reset(tokio::time::Instant::now() + CLAUDE_CANCEL_GRACE);
                        }
                    }
                    // Claude replied and only waits: it is told in a prompt of its own, which goes on with this run.
                    Control::Steer { text, images, reply } if claude && awaiting_background && !own_turn && !interrupted => {
                        let (done_tx, next) = tokio::sync::oneshot::channel();
                        done = next;
                        prompt_done = false;
                        awaiting_background = false;
                        wake_deadline = None;
                        state.claude.waiting = false;
                        state.claude.command_ended = None;
                        state.publish_claude_background(&mut turn);
                        let params = json!({ "sessionId": self.session_id, "prompt": message_blocks(&text, &images) });
                        let rpc = self.rpc.clone();
                        tokio::spawn(async move {
                            let _ = done_tx.send(rpc.request("session/prompt", params).await);
                        });
                        let _ = reply.send(Ok(()));
                    }
                    Control::Steer { text, images, reply } if antigravity => {
                        let waits = !state.asked.is_empty() || !state.questions.is_empty() || !state.child_requests.is_empty();
                        if interrupted || timed_out || waits || !self.usable() {
                            // It goes back in the queue.
                            let _ = reply.send(Err("Antigravity takes no message now.".into()));
                            continue;
                        }
                        let mut prompt = crate::antigravity::protocol::attachment_blocks(&images, &[], &self.prompt_caps);
                        prompt.push(json!({ "type": "text", "text": text }));
                        let earlier = std::mem::replace(&mut done, tokio::sync::oneshot::channel().1);
                        done = self.prompt_again(prompt, (!prompt_done).then_some(earlier), reply);
                        prompt_done = false;
                        awaiting_background = false;
                        wake_activity_seen = false;
                        wake_deadline = None;
                        settle_deadline = None;
                        state.activity.progress("message during the turn");
                    }
                    Control::Steer { text, images, reply } => self.steer(text, images, reply, &steers),
                    Control::AwaitBackground { task_ids, waiting, reply } => {
                        let _ = reply.send(state.claude.await_commands(task_ids, waiting));
                        if claude {
                            state.publish_claude_background(&mut turn);
                            // It had replied, and only that kept the run open.
                            if awaiting_background && !own_turn && state.claude.awaited() == 0 {
                                break (TurnEnd::Completed, None);
                            }
                        }
                    }
                    // Claude's works in a session of its own, which is cancelled alone.
                    Control::StopSubagent { native_id, reply } if claude => {
                        let session = state.claude.children.iter()
                            .find(|(_, child)| child.running && child.native.as_deref() == Some(native_id.as_str()))
                            .map(|(session, _)| session.clone());
                        let stopped = match session {
                            Some(session) => {
                                state.cancel_child_requests(&self.rpc, &mut turn, &session).await;
                                state.claude.stopped_one = awaiting_background;
                                self.rpc.notify("session/cancel", Some(json!({ "sessionId": session }))).await
                                    .map_err(|e| format!("Claude Code did not take the stop: {e}"))
                            }
                            None => Err("This subagent is not running any more.".to_owned()),
                        };
                        let _ = reply.send(stopped);
                    }
                    Control::StopSubagent { reply, .. } => {
                        let _ = reply.send(Err("ACP agents' subagents can't be stopped one by one.".into()));
                    }
                },
                ev = async {
                    match replay.pop_front() {
                        Some(ev) => Some(ev),
                        None => events.recv().await,
                    }
                } => {
                    if let Some(queued) = &mut queued_at_deadline {
                        *queued = queued.saturating_sub(1);
                    }
                    if let Some(Incoming::Notification { params, .. }) = &ev
                        && !self.current_turn_event(params)
                    {
                        continue;
                    }
                    // Claude's wait for its background commands ends at their
                    // report, or when it has been quiet for long enough.
                    if awaiting_background && claude && !interrupted {
                        own_turn |= ev.as_ref().is_some_and(|ev| begins_a_turn(ev, &self.session_id));
                        wake_deadline = Some(tokio::time::Instant::now() + claude_command_wait());
                    }
                    // A subagent's calls are not the agent coming back to its own turn.
                    let of_a_child = antigravity && matches!(&ev, Some(Incoming::Notification { params, .. } | Incoming::Request { params, .. }) if self.child_event(params));
                    if awaiting_background && !claude && !of_a_child {
                        wake_activity_seen = true;
                        wake_deadline = None;
                        settle_deadline = None;
                    }
                    match ev {
                        None | Some(Incoming::Closed) => {
                            self.broken.store(true, Ordering::SeqCst);
                            if timed_out {
                                break inactivity_failure(&turn, "agent_exited");
                            }
                            let exited = if claude { "Claude Code exited." } else { "The ACP agent exited." };
                            break if interrupted { (TurnEnd::Interrupted, None) } else { (TurnEnd::Failed, Some(exited.to_owned())) };
                        }
                        Some(Incoming::Notification { method, params }) if method == "session/update" => {
                            let running = state.claude.awaited();
                            self.update(&mut state, &mut turn, &params, &steers);
                            if claude && awaiting_background {
                                let left = state.claude.awaited();
                                // The turn Claude began for a report ended: with
                                // others still running, it goes on waiting.
                                if std::mem::take(&mut state.claude.result_seen) {
                                    own_turn = false;
                                    state.claude.command_ended = None;
                                    if interrupted {
                                        break (TurnEnd::Interrupted, None);
                                    }
                                    if left == 0 {
                                        break (TurnEnd::Completed, None);
                                    }
                                    state.claude_waits(&mut turn);
                                } else if left == 0 && running > 0 && !own_turn {
                                    let wait = if std::mem::take(&mut state.claude.stopped_one) { CLAUDE_STOPPED_REPORT_WAIT } else { CLAUDE_REPORT_WAIT };
                                    wake_deadline = Some(tokio::time::Instant::now() + wait);
                                }
                            }
                        }
                        Some(Incoming::Notification { method, params })
                            if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_prompt_complete(&method) && params["sessionId"] == self.session_id.as_str() && !prompt_done =>
                        {
                            // Grok can say a prompt is done without answering it.
                            break match params["stopReason"].as_str() {
                                Some("cancelled") => (TurnEnd::Interrupted, None),
                                Some("refusal") => (TurnEnd::Failed, Some("The agent refused to go on.".to_owned())),
                                _ if interrupted => (TurnEnd::Interrupted, None),
                                _ => (TurnEnd::Completed, None),
                            };
                        }
                        Some(Incoming::Notification { method, params }) if claude && method == SIGNED_IN => {
                            let done: Vec<String> = state.claude.sign_ins.iter()
                                .filter(|(_, sign_in)| params["elicitationId"] == sign_in.id.as_str())
                                .map(|(rid, _)| rid.clone())
                                .collect();
                            for rid in done {
                                state.claude.sign_ins.remove(&rid);
                                turn.resolve_request(&rid, "accept", None);
                            }
                        }
                        Some(Incoming::Notification { .. }) => {}
                        Some(Incoming::Request { .. }) if timed_out => {}
                        Some(Incoming::Request { id, method, params }) if method == "session/request_permission" => {
                            if antigravity && self.current_turn_event(&params) {
                                state.activity.progress("ACP permission request");
                            }
                            self.ask(&mut turn, &mut state, id, &params, &input).await;
                        }
                        Some(Incoming::Request { id, method, params }) if method == "fs/read_text_file" && antigravity => {
                            if self.current_turn_event(&params) {
                                state.activity.progress("ACP file read");
                            }
                            let roots = self.antigravity.as_ref().map(|a| a.roots.clone()).unwrap_or_default();
                            let read = crate::antigravity::acp::read_text_file(
                                &params,
                                &roots,
                                Some(std::path::Path::new(&self.cwd())),
                            );
                            let served = state.repair.attempted(params["path"].as_str().unwrap_or_default(), read.is_ok());
                            let _ = match read {
                                Ok(content) => self.rpc.respond(id, content).await,
                                Err((code, message)) => self.rpc.respond_error(id, code, &message).await,
                            };
                            // The agent never completes a read it had the client serve: Domovoi does.
                            if let Some(call) = served {
                                state.update(
                                    &mut turn,
                                    &json!({ "sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed" }),
                                    self.antigravity.as_ref().map(|a| (a, self.session_id.as_str())),
                                    None,
                                );
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if method.starts_with("terminal/") && self.terminals.is_some() => {
                            self.terminal_request(id, &method, params, turn.run.id.as_str(), &input.runtime_mode).await;
                        }
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && self.url_auth => {
                            self.url_elicitation(id, &params);
                        }
                        // An MCP server's sign-in: Claude goes on meanwhile.
                        Some(Incoming::Request { id, method, params }) if claude && mcp_sign_in::is_one(&method, &params) => {
                            match McpSignIn::read(id.clone(), &params) {
                                Some(sign_in) => self.ask_to_sign_in(&mut state, &mut turn, sign_in, None),
                                None => {
                                    let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                                }
                            }
                        }
                        // Antigravity's `ask_question` elicitation form (`qN` / `qN_other`).
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && antigravity => {
                            let questions = crate::antigravity::acp::elicitation_questions(&params);
                            if questions.is_empty() {
                                let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                            } else {
                                let item = params["toolCallId"].as_str().map_or_else(crate::util::new_uuid, str::to_owned);
                                let native = format!("{}:question:{item}", self.session_id);
                                let rid = turn.open_user_input(&native, &item, questions);
                                state.antigravity_forms.insert(rid, (id, params));
                            }
                        }
                        // Claude's questions: a form the user answers (anything else asked as a form is declined).
                        Some(Incoming::Request { id, method, params }) if method == "elicitation/create" && claude => {
                            let questions = if params["mode"] == "form" { crate::claude_acp::forms::questions(&params) } else { vec![] };
                            if questions.is_empty() {
                                let _ = self.rpc.respond(id, json!({ "action": "decline" })).await;
                            } else {
                                let item = params["toolCallId"].as_str().map_or_else(crate::util::new_uuid, str::to_owned);
                                let native = format!("{}:question:{item}", self.session_id);
                                let rid = turn.open_user_input(&native, &item, questions);
                                if let Some(child) = params["sessionId"].as_str().filter(|s| state.claude.children.contains_key(*s)) {
                                    state.child_requests.insert(rid.clone(), child.to_owned());
                                }
                                state.claude.forms.insert(rid, (id, params));
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_question(&method) => {
                            match crate::acp_cli::grok::questions(&params) {
                                Some((call, questions)) => {
                                    let native = format!("{}:xai-question:{call}", self.session_id);
                                    let rid = turn.open_user_input(&native, &native, questions);
                                    state.xai_questions.insert(rid, (id, params));
                                }
                                None => {
                                    let _ = self.rpc.respond(id, json!({ "outcome": "cancelled" })).await;
                                }
                            }
                        }
                        Some(Incoming::Request { id, method, params }) if self.cli == Some(crate::acp_cli::Kind::Grok) && crate::acp_cli::grok::is_plan_exit(&method) => {
                            state.finish(&mut turn);
                            let markdown = crate::acp_cli::grok::plan_markdown(&params, None);
                            turn.plan(&format!("grok-plan:{}", turn.run.id), Plan::Proposed { markdown }, true);
                            let _ = self.rpc.respond(id, crate::acp_cli::grok::plan_captured()).await;
                        }
                        Some(Incoming::Request { id, method, .. }) => {
                            let _ = self.rpc.respond_error(id, -32601, &format!("domovoi-server does not offer {method}")).await;
                        }
                    }
                }
                _ = tokio::time::sleep_until(quiet_deadline), if watch_quiet && queued_at_deadline.is_none() => {}
                () = &mut grace, if interrupted || timed_out => {
                    if timed_out {
                        break inactivity_failure(&turn, "grace_expired");
                    }
                    // It did not end the stopped turn: the process goes, so the next turn starts clean.
                    self.broken.store(true, Ordering::SeqCst);
                    break (TurnEnd::Interrupted, Some("The ACP agent did not finish cancellation".to_owned()));
                }
                _ = &mut sign_in, if !interrupted && !timed_out => {
                    self.signed_out();
                    self.broken.store(true, Ordering::SeqCst);
                    break (TurnEnd::Failed, Some(crate::antigravity::SIGN_IN_REQUIRED.to_owned()));
                }
            }
        };
        drop(events);
        // A sign-in outlives the turn: the next one asks again.
        let mut sign_ins = vec![];
        for (rid, sign_in) in std::mem::take(&mut state.claude.sign_ins) {
            turn.resolve_request(&rid, "cancel", None);
            sign_ins.push(sign_in);
        }
        if let Some(c) = &self.claude {
            crate::util::locked(&c.between).sign_ins.extend(sign_ins);
        }
        state.cancel_requests(&self.rpc, &mut turn).await;
        crate::util::locked(&steers).fail_all();
        if let Some(ag) = &self.antigravity {
            state.show_unclaimed_calls(&mut turn, ag, &self.session_id);
        }
        state.finish(&mut turn);
        if end == TurnEnd::Completed
            && let Some(ag) = &self.antigravity
        {
            let _ = state.poll_antigravity_subagents(&mut turn, ag, &self.session_id);
            state.finalize_antigravity_plan(&mut turn, ag, &self.session_id);
        }
        state.bg_subagents.clear();
        state.bg_commands.clear();
        // Commands go on without the run, as long as their process does; subagents end with it.
        let mut left = std::mem::take(&mut state.claude.background);
        left.retain(|_, _| self.usable());
        for (id, task) in &mut left {
            task.awaited = false;
            if let Some(terminal) = state.claude.terminals.remove(id) {
                task.terminal = terminal;
            }
        }
        turn.background_tasks(background_tasks(&left));
        let mut children = std::mem::take(&mut state.claude.children);
        for child in children.values_mut() {
            *child = ClaudeChild {
                parent: std::mem::take(&mut child.parent),
                title: std::mem::take(&mut child.title),
                ..ClaudeChild::default()
            };
        }
        if let Some(c) = &self.claude {
            let mut between = crate::util::locked(&c.between);
            between.ended = std::mem::take(&mut state.claude.command_ended);
            between.background = left;
            between.children = children;
        }
        // Subagents still open end with the turn.
        state.subagents.end(&turn, end == TurnEnd::Completed);
        let commands = std::mem::take(&mut state.commands);
        let detailed_commands = std::mem::take(&mut state.detailed_commands);
        if antigravity {
            if let Some(list) = detailed_commands {
                crate::antigravity::commands_listed(&self.instance, &self.cwd(), list);
            }
        } else if claude {
            if let Some(list) = commands {
                crate::providers::remember_claude_commands_listed(&self.instance, &self.cwd(), list);
            }
        } else if self.cli.is_none() {
            crate::providers::remember_acp_commands(&self.instance, commands);
        }
        if end == TurnEnd::Completed && message_questions_ready {
            for (id, questions) in std::mem::take(&mut state.message_questions) {
                turn.open_message_question(&id, questions);
            }
        }
        if poisoned {
            turn.clear_native_thread();
        }
        turn.complete(end, error.as_deref());
        // After a Claude turn finishes, inspect the transcript tail for strong
        // `worktree-state` / `relocated` records (or weak plain `cwd` drift).
        if claude {
            let config_dir = crate::claude_acp::config_dir(&self.instance);
            let session_id = self.session_id.clone();
            let thread_id = turn.thread_id.as_str().to_owned();
            if let Some(host) = crate::adapters::HOST.get().cloned() {
                tokio::spawn(async move {
                    let loc = tokio::task::spawn_blocking(move || {
                        crate::agent_sessions::read_claude_transcript_location(
                            &config_dir,
                            &session_id,
                        )
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(loc) = loc {
                        let signal = if loc.explicit_state {
                            crate::workspace_identity::Signal::TranscriptState
                        } else {
                            crate::workspace_identity::Signal::TranscriptCwd
                        };
                        let _ = crate::workspace_identity::observe(
                            host.orch(),
                            &thread_id,
                            std::path::Path::new(&loc.cwd),
                            signal,
                            false,
                        )
                        .await;
                    }
                });
            }
        }
        if end == TurnEnd::Completed
            && let Some(id) = self.claude.as_ref().and_then(|c| c.service_id.as_deref())
            && let Some(state) = crate::state::STATE.get()
        {
            crate::model_services::balance::note_usage(&state.paths.userdata, id, false);
        }
        let usable = self.usable();
        if antigravity {
            if usable {
                // What the turn used of the account's quota (the agent is still running to say).
                let wait = if ag_usage_limit_hit {
                    std::time::Duration::ZERO
                } else {
                    crate::antigravity::limits::AFTER_TURN
                };
                crate::antigravity::limits::refresh(&self.instance, wait);
            } else {
                // Read before killing the process so the final reading is not lost.
                let _ = crate::antigravity::limits::refresh_now(
                    &self.instance,
                    std::time::Duration::ZERO,
                    std::time::Duration::from_secs(4),
                )
                .await;
            }
        }
        if !usable {
            self.kill().await;
        }
        (turn, usable)
    }

    /// Another prompt while Antigravity still works on `earlier`. The agent
    /// takes it into the turn under way: it answers the earlier prompt at
    /// that point, and this one when the turn ends. What comes back is the
    /// answer to the last of them, once all are in. A message the agent
    /// refuses at once was not taken, and the turn goes on without it.
    pub(super) fn prompt_again(
        &self,
        prompt: Vec<Value>,
        earlier: Option<PromptAnswer>,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
    ) -> PromptAnswer {
        let (done, all) = tokio::sync::oneshot::channel();
        let rpc = self.rpc.clone();
        let params = json!({ "sessionId": self.session_id, "prompt": prompt });
        tokio::spawn(async move {
            let sent = async move {
                let request = rpc.request("session/prompt", params);
                tokio::pin!(request);
                match tokio::time::timeout(STEER_REFUSAL_WAIT, &mut request).await {
                    Ok(Err(e)) => {
                        let _ = reply.send(Err(format!(
                            "Antigravity did not take the message: {}",
                            crate::antigravity::launch::explain(&e)
                        )));
                        (true, Err(e))
                    }
                    Ok(answer) => {
                        let _ = reply.send(Ok(()));
                        (false, answer)
                    }
                    Err(_) => {
                        let _ = reply.send(Ok(()));
                        (false, request.await)
                    }
                }
            };
            let before = async move {
                match earlier {
                    Some(earlier) => earlier.await.ok(),
                    None => None,
                }
            };
            let (before, (refused, answer)) = tokio::join!(before, sent);
            let _ = done.send(match (before, answer) {
                (Some(before), _) if refused => before,
                (Some(Ok(before)), Ok(last)) => {
                    Ok(crate::antigravity::acp::merged_answer(&before, last))
                }
                (_, answer) => answer,
            });
        });
        all
    }

    /// More input for the running turn: Grok's `_x.ai/interject` (taken once
    /// queued), Kiro's `_session/steer` (text only, taken once Kiro reports
    /// it read). Other ACP agents have no way to take it: the message waits
    /// for the turn's end.
    pub(super) fn steer(
        &self,
        text: String,
        images: Vec<(String, std::path::PathBuf)>,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
        steers: &Arc<std::sync::Mutex<SteerWaits>>,
    ) {
        use crate::acp_cli::{Kind, grok, kiro};
        let rpc = self.rpc.clone();
        let session_id = self.session_id.clone();
        match self.cli {
            Some(Kind::Grok) => {
                use base64::Engine as _;
                let content: Vec<Value> = images
                    .iter()
                    .filter_map(|(mime, path)| Some(json!({ "type": "image", "mimeType": mime, "data": base64::engine::general_purpose::STANDARD.encode(std::fs::read(path).ok()?) })))
                    .collect();
                let mut params = json!({ "sessionId": session_id, "text": text });
                if !content.is_empty() {
                    params["content"] = json!(content);
                }
                tokio::spawn(async move {
                    let taken = match rpc.request(grok::INTERJECT, params).await {
                        Ok(answer) if answer["status"] == "queued" => Ok(()),
                        Ok(_) => Err("Grok did not queue the interjection.".to_owned()),
                        Err(e) => Err(format!("Grok did not take the message: {e}")),
                    };
                    let _ = reply.send(taken);
                });
            }
            Some(Kind::Kiro) if images.is_empty() => {
                let steers = steers.clone();
                tokio::spawn(async move {
                    match rpc
                        .request(
                            kiro::STEER,
                            json!({ "sessionId": session_id, "message": text }),
                        )
                        .await
                    {
                        Ok(answer) => match kiro::steer_queued(&answer) {
                            Some(id) => crate::util::locked(&steers).queued(id, reply),
                            None => {
                                let _ = reply
                                    .send(Err("Kiro did not queue the steering message.".into()));
                            }
                        },
                        Err(e) => {
                            let _ = reply.send(Err(format!("Kiro did not take the message: {e}")));
                        }
                    }
                });
            }
            Some(Kind::Kiro) => {
                let _ = reply.send(Err(
                    "Kiro takes a message during a turn as text only.".into()
                ));
            }
            // Claude takes it into the turn it is working on (the adapter's
            // `_session/steering`); with no turn running it says so, and the
            // message waits its turn instead.
            _ if self.claude.is_some() => {
                let prompt = message_blocks(&text, &images);
                let params = json!({ "sessionId": session_id, "prompt": prompt, "_meta": { "steering": { "idleBehavior": "promptRequired" } } });
                tokio::spawn(async move {
                    let taken = match rpc.request("_session/steering", params).await {
                        Ok(answer) if answer["outcome"] == "injected" => Ok(()),
                        Ok(_) => {
                            Err("Claude Code had no turn running to take the message.".to_owned())
                        }
                        Err(e) => Err(format!(
                            "Claude Code did not take the message: {}",
                            crate::claude_acp::classify(&e).1
                        )),
                    };
                    let _ = reply.send(taken);
                });
            }
            _ => {
                let _ = reply.send(Err("ACP agents take more input once the turn ends.".into()));
            }
        }
    }
}
