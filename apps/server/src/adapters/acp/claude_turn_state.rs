//! What a turn keeps of Claude's background work, children and tools.

use super::*;

impl TurnState {
    /// Work a tool of Claude's leaves behind other than a command: a monitor
    /// or workflow, whose call stays open until it ends, and what it
    /// scheduled for itself. Its process is kept for these.
    pub(super) fn claude_standing_work(
        &mut self,
        turn: &mut Turn,
        id: &str,
        name: &str,
        done: bool,
        failed: bool,
    ) {
        let known = &self.tools[id];
        let input = &known["rawInput"];
        let said = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
        let (kind, description, schedule) = match name {
            "Monitor" => (BackgroundTaskKind::Monitor, said("description"), None),
            "Workflow" => (BackgroundTaskKind::BackgroundTask, said("name"), None),
            "ScheduleWakeup" => (
                BackgroundTaskKind::BackgroundTask,
                format!("Wake-up: {}", said("reason")),
                Some(Schedule::Once),
            ),
            "CronCreate" => (
                BackgroundTaskKind::BackgroundTask,
                format!("Scheduled ({})", said("cron")),
                Some(if input["recurring"] == false {
                    Schedule::Once
                } else {
                    Schedule::Again
                }),
            ),
            "CronDelete" if done && !failed => {
                let job = said("id");
                let had = self.claude.background.len();
                self.claude
                    .background
                    .retain(|_, task| task.schedule.is_none() || task.shell.as_ref() != Some(&job));
                if self.claude.background.len() != had {
                    self.publish_claude_background(turn);
                }
                return;
            }
            _ => return,
        };
        // A schedule stands once made; the others while their call is open.
        let stands = if schedule.is_some() {
            done && !failed
        } else {
            !done
        };
        if !stands {
            if schedule.is_none() && self.claude.background.remove(id).is_some() {
                self.claude.command_ended = Some(std::time::Instant::now());
                self.publish_claude_background(turn);
            }
            return;
        }
        if self.claude.background.contains_key(id) {
            return;
        }
        let shell = known["_meta"]["claudeCode"]["toolResponse"]["id"]
            .as_str()
            .map(str::to_owned);
        let command = input["command"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_owned);
        self.claude.background.insert(
            id.to_owned(),
            ClaudeBackground {
                description,
                command,
                kind,
                shell,
                awaited: false,
                schedule,
                terminal: self.claude.terminals.get(id).cloned().unwrap_or_default(),
            },
        );
        self.publish_claude_background(turn);
    }

    /// What Claude runs in the background, as the run shows it.
    pub(super) fn publish_claude_background(&self, turn: &mut Turn) {
        let mut tasks = background_tasks(&self.claude.background);
        // A subagent is in the background once Claude replied without it.
        if self.claude.waiting {
            tasks.extend(self.claude.children_at_work().map(|(native, child)| {
                background_task(
                    native,
                    &child.title,
                    None,
                    BackgroundTaskKind::Subagent,
                    true,
                    self.subagents.child_of(native).map(ThreadId::from),
                )
            }));
        }
        turn.background_tasks(tasks);
    }

    /// Claude replied: the run waits for the commands and subagents that go on.
    pub(super) fn claude_waits(&mut self, turn: &mut Turn) {
        self.claude.waiting = true;
        self.claude.result_seen = false;
        self.close_message(turn);
        self.close_thought(turn);
        let working: Vec<String> = self
            .claude
            .children_at_work()
            .map(|(native, _)| native.clone())
            .collect();
        for native in working {
            self.subagents
                .progress(turn, &native, "Running in the background");
        }
        self.publish_claude_background(turn);
    }

    /// `parent` said what became of its subagent `child`.
    pub(super) fn claude_child_state(
        &mut self,
        turn: &mut Turn,
        parent: &str,
        child: &str,
        u: &Value,
    ) {
        let known = self.claude.children.entry(child.to_owned()).or_default();
        known.parent = parent.to_owned();
        if let Some(title) = u["title"].as_str() {
            known.title = title.to_owned();
        }
        let state = &u["state"];
        match state["state"].as_str() {
            Some("running" | "requires_action") => {
                known.running = true;
                return;
            }
            Some("idle" | "unknown") => {}
            _ => return,
        }
        let ran = std::mem::take(&mut known.running);
        let awaited = ran && known.report.is_none();
        let (native, report, said) = (
            known.native.clone(),
            known.report.clone(),
            known.said.clone(),
        );
        let (Some(native), true) = (native, ran) else {
            return;
        };
        let error = state["error"]["message"].as_str().map(str::to_owned);
        let status = match state["stopReason"].as_str() {
            Some("cancelled") => "cancelled",
            Some("error" | "refusal") => "failed",
            Some(_) => "completed",
            // Its process ended, or it is lost sight of.
            None => "interrupted",
        };
        let result = error.or(report).unwrap_or(said);
        self.subagents.finish(turn, &native, status, Some(&result));
        if self.claude.waiting && awaited {
            self.claude.command_ended = Some(std::time::Instant::now());
            self.publish_claude_background(turn);
        }
    }

    /// A message between Claude and its subagents, or among those: what one is
    /// sent off with, or what it reports to the session that did.
    pub(super) fn claude_child_message(&mut self, turn: &mut Turn, u: &Value) {
        let text = blocks_text(&u["content"]);
        let (sender, recipient) = (
            u["senderSessionId"].as_str().unwrap_or_default(),
            u["recipientSessionId"].as_str().unwrap_or_default(),
        );
        if let Some(child) = self.claude.children.get_mut(sender)
            && child.parent == recipient
        {
            child.report = Some(text);
            return;
        }
        let Some(id) = u["messageId"].as_str() else {
            return;
        };
        self.send_claude_child(turn, recipient, id, &text);
    }

    /// The subagent `session` begins the work the call `native` gave it. Both
    /// ends of that message say so: the second changes nothing.
    pub(super) fn send_claude_child(
        &mut self,
        turn: &mut Turn,
        session: &str,
        native: &str,
        prompt: &str,
    ) {
        let Some(child) = self.claude.children.get_mut(session) else {
            return;
        };
        if child.native.as_deref() == Some(native) {
            return;
        }
        let before = child.native.replace(native.to_owned());
        child.report = None;
        let said = std::mem::take(&mut child.said);
        let title = Some(child.title.clone()).filter(|title| !title.is_empty());
        if let Some(before) = before {
            self.subagents
                .finish(turn, &before, "completed", Some(&said));
        }
        self.close_message(turn);
        self.close_thought(turn);
        self.subagents
            .start(turn, native, prompt, title.as_deref(), None);
        if self.claude.waiting {
            self.publish_claude_background(turn);
        }
    }

    /// The subagent of the turn that `session` works as. One that works
    /// without a word of what on is shown by its title.
    pub(super) fn claude_child_native(&mut self, turn: &mut Turn, session: &str) -> Option<String> {
        let child = self.claude.children.get(session)?;
        if child.native.is_none() && child.running {
            let title = child.title.clone();
            self.send_claude_child(turn, session, session, &title);
        }
        self.claude.children.get(session)?.native.clone()
    }

    /// A note of Claude Code's own to the reader, beside what Claude writes.
    pub(super) fn claude_notice(&mut self, turn: &mut Turn, message: String) {
        self.finish(turn);
        self.messages += 1;
        turn.item(
            &format!("notice-{}", self.messages),
            Work::ProviderNotice {
                message,
                source: "Claude Code".to_owned(),
            },
            TurnItemStatus::Completed,
        );
    }

    /// A tool call of Claude's (or more of one): the adapter sends what
    /// changed, under the tool use's id, with the tool's name and (once it
    /// ran) its structured result beside ACP's own fields. It is recorded as
    /// Claude Code's tool call is ([`super::super::claude::tool_work`]); a
    /// subagent's (`owner`) goes to its thread.
    pub(super) fn claude_tool(&mut self, turn: &mut Turn, u: &Value, owner: Option<&str>) {
        if owner.is_none() {
            self.close_message(turn);
            self.close_thought(turn);
        }
        let Some(id) = u["toolCallId"].as_str().map(str::to_owned) else {
            return;
        };
        let took_terminal = self
            .claude
            .terminals
            .entry(id.clone())
            .or_default()
            .take(&u["_meta"]);
        if took_terminal && self.claude.background.contains_key(&id) {
            let terminal = self.claude.terminals[&id].clone();
            let command_input = self
                .claude
                .background
                .get(&id)
                .and_then(|task| {
                    task.command
                        .clone()
                        .or_else(|| Some(task.description.clone()))
                })
                .unwrap_or_default();
            if let Some(code) = terminal.exit {
                // Persist the background command's final output and exit code on its TurnItem.
                let status = if code.is_some_and(|c| c != 0) {
                    TurnItemStatus::Failed
                } else {
                    TurnItemStatus::Completed
                };
                turn.item(
                    &id,
                    Work::Command {
                        input: command_input,
                        output: terminal.output,
                        exit_code: code,
                    },
                    status,
                );
                if self.claude.background.remove(&id).is_some() {
                    self.claude.command_ended = Some(std::time::Instant::now());
                    self.publish_claude_background(turn);
                }
                return;
            }
            if let Some(written) = terminal.output {
                let len = written.len();
                if turn.may_flush(&id, len) {
                    turn.item_streaming(
                        &id,
                        Work::Command {
                            input: command_input,
                            output: Some(written),
                            exit_code: None,
                        },
                        len,
                    );
                }
                return;
            }
        }
        let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
        if let (Some(known), Some(fields)) = (known.as_object_mut(), u.as_object()) {
            for (key, value) in fields {
                if key == "_meta" {
                    // Each update names what it knows of the tool: together they say all of it.
                    let kept = known.entry("_meta").or_insert_with(|| json!({}));
                    if !kept["claudeCode"].is_object() {
                        kept["claudeCode"] = json!({});
                    }
                    if let (Some(kept), Some(sent)) = (
                        kept["claudeCode"].as_object_mut(),
                        value["claudeCode"].as_object(),
                    ) {
                        kept.extend(sent.iter().map(|(k, v)| (k.clone(), v.clone())));
                    }
                } else if !value.is_null() {
                    known.insert(key.clone(), value.clone());
                }
            }
        }
        let known = known.clone();
        let meta = &known["_meta"]["claudeCode"];
        let name = meta["toolName"]
            .as_str()
            .or(known["name"].as_str())
            .unwrap_or("tool")
            .to_owned();
        if let Some(kind) = known["kind"].as_str() {
            self.kinds.insert(id.clone(), kind.to_owned());
        }
        let (input, response) = (&known["rawInput"], &meta["toolResponse"]);
        let done = matches!(known["status"].as_str(), Some("completed" | "failed"));
        let terminal = &self.claude.terminals[&id];
        let (written, exit) = (terminal.output.clone(), terminal.exit);
        let output = done.then(|| {
            written
                .clone()
                .or_else(|| raw_text(&known["rawOutput"]))
                .unwrap_or_else(|| text_of(&known["content"]))
        });
        // `grep` finding nothing exits 1 and is no failure.
        let no_matches = name == "Bash"
            && response["returnCodeInterpretation"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("no matches found"));
        let failed = known["status"] == "failed" && !no_matches;
        let stopped = response["interrupted"] == true
            || matches!(
                meta["nonExecutionKind"].as_str(),
                Some("interrupted" | "cancelled")
            );
        let status = match (done, stopped, failed) {
            (false, _, _) => TurnItemStatus::Running,
            (true, true, _) => TurnItemStatus::Interrupted,
            (true, false, true) => TurnItemStatus::Failed,
            (true, false, false) => TurnItemStatus::Completed,
        };
        // Compaction is told as a tool call of the adapter's own.
        if name == "compact" {
            if owner.is_none() {
                let facts = &known["rawOutput"];
                turn.item(
                    &format!("compact:{id}"),
                    Work::Compaction {
                        before_token_count: facts["preTokens"].as_u64(),
                        after_token_count: facts["postTokens"].as_u64(),
                        // Why it failed: it is told nowhere else.
                        summary: failed
                            .then(|| facts["error"].as_str().map(str::to_owned))
                            .flatten(),
                    },
                    status,
                );
            }
            return;
        }
        // The plan it leaves plan mode with is taken when Claude asks to leave.
        if name == "ExitPlanMode" {
            return;
        }
        // Sending a subagent off is shown as the subagent. The call itself
        // comes only when it was asked about, or sent none off.
        if owner.is_none() && matches!(name.as_str(), "Task" | "Agent") {
            if let Some(prompt) = input["prompt"].as_str() {
                self.subagents.start(
                    turn,
                    &id,
                    prompt,
                    input["description"].as_str(),
                    input["model"].as_str(),
                );
            }
            if !self.subagents.knows(&id) {
                return;
            }
            // Started in the background: its result is only a receipt.
            let launched = response["status"] == "async_launched"
                || response["isAsync"] == true
                || output
                    .as_deref()
                    .is_some_and(super::super::claude::is_background_launch);
            if done && !launched {
                // Its report: what the agent said (the tool's own result wraps
                // that in a note to the model, which is not the user's to read).
                let said = response["content"].as_array().map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| block["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                let report = said
                    .filter(|report| !report.trim().is_empty())
                    .or_else(|| {
                        Some(text_of(&known["content"])).filter(|report| !report.trim().is_empty())
                    })
                    .or(output);
                self.subagents.finish(
                    turn,
                    &id,
                    if failed { "failed" } else { "completed" },
                    report.as_deref(),
                );
                for child in self.claude.children.values_mut() {
                    if child.native.as_ref() == Some(&id) {
                        child.report = Some(report.clone().unwrap_or_default());
                    }
                }
            }
            return;
        }
        // Nothing of the call is known yet but that it started.
        if !done && input.as_object().is_none_or(serde_json::Map::is_empty) {
            return;
        }
        let mut work = super::super::claude::tool_work(
            &name,
            input,
            output.as_deref().map(|text| (text, failed)),
            response,
        );
        // What it has written so far, or how it ended.
        let mut live = None;
        if let Work::Command {
            output, exit_code, ..
        } = &mut work
        {
            if done {
                if let Some(code) = exit.flatten() {
                    *exit_code = Some(code);
                }
            } else if let Some(written) = written {
                live = Some(written.len());
                *output = Some(written);
            }
        }
        if let Some(owner) = owner {
            if live.is_none_or(|len| turn.may_flush(&id, len)) {
                self.subagents.record_work(turn, owner, &id, work, status);
            }
            return;
        }
        if let Some(len) = live {
            self.active_tools.insert(id.clone());
            turn.item_streaming(&id, work, len);
            return;
        }
        self.claude_standing_work(turn, &id, &name, done, failed);
        if status == TurnItemStatus::Running {
            self.active_tools.insert(id.clone());
        } else {
            self.active_tools.remove(&id);
        }
        if done && !failed {
            if owner.is_none() {
                match name.as_str() {
                    "EnterWorktree" => {
                        if let Some(wt) = response["worktreePath"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                        {
                            crate::workspace_identity::observe_in_background(
                                turn.thread_id.as_str(),
                                wt,
                                crate::workspace_identity::Signal::EnterWorktree,
                                false,
                            );
                        }
                    }
                    "ExitWorktree" => {
                        if let Some(restored) = response["restoredCwd"]
                            .as_str()
                            .or_else(|| response["originalCwd"].as_str())
                            .filter(|s| !s.trim().is_empty())
                        {
                            crate::workspace_identity::observe_in_background(
                                turn.thread_id.as_str(),
                                restored,
                                crate::workspace_identity::Signal::ExitWorktree,
                                false,
                            );
                        }
                    }
                    _ => {}
                }
            }
            if name == "Artifact" {
                super::super::claude::capture_claude_artifact(
                    turn.thread_id.as_str(),
                    &id,
                    input,
                    output.as_deref().unwrap_or_default(),
                );
            }
            // A command Claude left running: the run waits a while for its report.
            let backgrounded = name == "Bash"
                && exit.is_none()
                && (!response["backgroundTaskId"].is_null() || input["run_in_background"] == true);
            if backgrounded && !self.claude.background.contains_key(&id) {
                let command = input["command"]
                    .as_str()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned);
                let description = input["description"]
                    .as_str()
                    .or(input["command"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                self.claude.background.insert(
                    id.clone(),
                    ClaudeBackground {
                        description,
                        command,
                        kind: BackgroundTaskKind::Command,
                        shell: response["backgroundTaskId"].as_str().map(str::to_owned),
                        awaited: true,
                        schedule: None,
                        terminal: self.claude.terminals.get(&id).cloned().unwrap_or_default(),
                    },
                );
                self.publish_claude_background(turn);
            }
        }
        turn.item(&id, work, status);
    }
}
