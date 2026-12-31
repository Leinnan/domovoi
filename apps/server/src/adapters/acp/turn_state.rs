//! What a turn has seen so far, turned into the thread's records.

use super::*;

/// What one turn has received.
#[derive(Default)]
pub(super) struct TurnState {
    /// The assistant message being written, and its text.
    pub(super) message: Option<(String, String)>,
    pub(super) messages: u32,
    /// The thought being written, and its text.
    pub(super) thought: Option<(String, String)>,
    /// Tool calls by id: what is known of each so far.
    pub(super) tools: HashMap<String, Value>,
    pub(super) kinds: HashMap<String, String>,
    /// Non-subagent tool calls currently running in this turn.
    pub(super) active_tools: HashSet<String>,
    /// `update_steps` call ids whose follow-up status-only updates should be dropped.
    pub(super) update_steps_ids: HashSet<String>,
    /// Detailed slash commands (preserving `input.hint`) for Antigravity.
    pub(super) detailed_commands: Option<Vec<domovoi_model::typed::ServerProviderSlashCommand>>,
    /// Permissions asked, by Domovoi request id: the JSON-RPC id and the options.
    pub(super) asked: HashMap<String, (Value, Value)>,
    /// Antigravity's questions asked, by Domovoi request id: the JSON-RPC id and the request.
    pub(super) questions: HashMap<String, (Value, Value)>,
    /// Antigravity's permissions asked, by Domovoi request id: what "Allow for
    /// this thread" would allow (the tool and its input).
    pub(super) antigravity_asked: HashMap<String, (String, Value)>,
    /// Antigravity's `elicitation/create` forms, by Domovoi request id.
    pub(super) antigravity_forms: HashMap<String, (Value, Value)>,
    /// Grok's questions (`ask_user_question`), the same way.
    pub(super) xai_questions: HashMap<String, (Value, Value)>,
    /// What each permission asked is for: its tool kind, session allowance, and tool-call id.
    pub(super) asked_kinds: HashMap<String, (String, bool, String)>,
    pub(super) message_questions:
        std::collections::BTreeMap<String, Vec<domovoi_model::typed::UserInputQuestion>>,
    /// The context window as the agent last reported it (used, size).
    pub(super) window: Option<(u64, Option<u64>)>,
    /// Antigravity's turn: its tool calls read its way.
    pub(super) antigravity: bool,
    pub(super) activity: Activity,
    /// Antigravity's reads the client served, reported done.
    pub(super) repair: crate::antigravity::protocol::ReadRepair,
    /// Antigravity's edits, placed when first seen (before they change the file).
    pub(super) patches: HashMap<String, Option<crate::antigravity::protocol::EditPatch>>,
    /// Antigravity's subagents, each a subagent of the turn.
    pub(super) subagents: super::super::subagents::Subagents,
    /// Which subagent asked, by Domovoi request id: its session, or
    /// Antigravity's conversation.
    pub(super) child_requests: HashMap<String, String>,
    /// Antigravity's subagents by conversation, once it is known.
    pub(super) antigravity_children: HashMap<String, AntigravityChild>,
    /// Tool calls of a conversation no subagent is known by yet, in order.
    pub(super) unclaimed_calls: Vec<(String, Value)>,
    /// Antigravity conversations that ended with the last poll.
    pub(super) ended_children: Vec<String>,
    /// Antigravity's currently active background/in-flight subagents, by tool call id.
    pub(super) bg_subagents: BTreeMap<String, BgSubagent>,
    /// Antigravity background shell commands still running while the turn moved on (`tool_call_id -> command`).
    pub(super) bg_commands: BTreeMap<String, String>,
    /// The agent's slash commands, when it said.
    pub(super) commands: Option<Vec<(String, Option<String>)>>,
    /// The thread's interaction mode for this turn (`default` or `plan`).
    pub(super) interaction_mode: String,
    /// Native item key for an Antigravity proposed plan in this run.
    pub(super) plan_key: String,
    /// Un-truncated plan signals seen per tool call id (merged across updates).
    pub(super) plan_signals: HashMap<String, crate::antigravity::plan::PlanSignal>,
    /// The latest Antigravity plan artifact captured in this turn: (path, markdown).
    pub(super) plan: Option<(Option<std::path::PathBuf>, String)>,
    /// Completed assistant messages in this turn, scanned for brain plan links on finish.
    pub(super) assistant_texts: Vec<String>,
    /// Claude's turn: what it keeps beyond this.
    pub(super) claude: ClaudeTurn,
    /// Message ids already used for an item: a message that goes on after a
    /// tool call is another item, under an id of its own.
    pub(super) message_ids: HashSet<String>,
}

/// The text of a content block or a list of them.
pub(super) fn text_of(content: &Value) -> String {
    match content {
        Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(""),
        Value::Object(_) if content["type"] == "content" => text_of(&content["content"]),
        Value::Object(_) if content["type"] == "text" => {
            content["text"].as_str().unwrap_or_default().to_owned()
        }
        _ => String::new(),
    }
}

impl TurnState {
    /// Answers what the agent asked and no one answered as cancelled.
    pub(super) async fn cancel_requests(&mut self, rpc: &RpcClient, turn: &mut Turn) {
        for (id, (rpc_id, _)) in std::mem::take(&mut self.asked)
            .into_iter()
            .chain(std::mem::take(&mut self.questions))
        {
            let _ = rpc
                .respond(rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
                .await;
            turn.resolve_request(&id, "cancel", None);
        }
        for (id, (rpc_id, _)) in std::mem::take(&mut self.xai_questions) {
            let _ = rpc.respond(rpc_id, json!({ "outcome": "cancelled" })).await;
            turn.resolve_request(&id, "cancel", None);
        }
        for (id, (rpc_id, _)) in std::mem::take(&mut self.antigravity_forms)
            .into_iter()
            .chain(std::mem::take(&mut self.claude.forms))
        {
            let _ = rpc.respond(rpc_id, json!({ "action": "cancel" })).await;
            turn.resolve_request(&id, "cancel", None);
        }
        self.claude.asked.clear();
        self.antigravity_asked.clear();
        self.asked_kinds.clear();
    }

    /// What the subagent `session` asked is answered as cancelled: it stops.
    pub(super) async fn cancel_child_requests(
        &mut self,
        rpc: &RpcClient,
        turn: &mut Turn,
        session: &str,
    ) {
        let asked: Vec<String> = self
            .child_requests
            .iter()
            .filter(|(_, child)| *child == session)
            .map(|(id, _)| id.clone())
            .collect();
        for id in asked {
            self.child_requests.remove(&id);
            self.claude.asked.remove(&id);
            self.antigravity_asked.remove(&id);
            self.asked_kinds.remove(&id);
            let (rpc_id, answer) = if let Some((rpc_id, _)) = self.asked.remove(&id) {
                (rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
            } else if let Some((rpc_id, _)) = self.claude.forms.remove(&id) {
                (rpc_id, json!({ "action": "cancel" }))
            } else {
                continue;
            };
            let _ = rpc.respond(rpc_id, answer).await;
            turn.resolve_request(&id, "cancel", None);
        }
    }

    pub(super) fn close_message(&mut self, turn: &mut Turn) {
        if let Some((id, text)) = self.message.take() {
            if !text.trim().is_empty() {
                self.assistant_texts.push(text.clone());
            }
            turn.assistant(&id, &text, false, None);
        }
    }

    pub(super) fn close_thought(&mut self, turn: &mut Turn) {
        if let Some((id, text)) = self.thought.take() {
            turn.item(
                &id,
                Work::Reasoning {
                    text,
                    streaming: false,
                },
                TurnItemStatus::Completed,
            );
        }
    }

    pub(super) fn capture_antigravity_plan(
        &mut self,
        turn: &mut Turn,
        id: &str,
        status: &TurnItemStatus,
        ag: &Antigravity,
        session_id: &str,
        signal: Option<crate::antigravity::plan::PlanSignal>,
    ) -> bool {
        use crate::antigravity::plan;
        if let Some(sig) = signal {
            self.plan_signals
                .entry(id.to_owned())
                .and_modify(|e| e.merge(sig.clone()))
                .or_insert(sig);
        }
        let Some(sig) = self.plan_signals.get(id).cloned() else {
            return false;
        };
        if !sig.is_edit_tool {
            return false;
        }
        let Some(raw_path) = sig.path.as_deref() else {
            return false;
        };
        let Some(scoped) = plan::in_brain_scope(&ag.profile_home, session_id, raw_path) else {
            return false;
        };
        let canonical = std::fs::canonicalize(&scoped).ok();
        let tracked = {
            let files = crate::util::locked(&ag.plan_files);
            files.contains(&scoped) || canonical.as_ref().is_some_and(|c| files.contains(c))
        };
        if !plan::should_capture(&scoped, Some(&sig), &self.interaction_mode, tracked) {
            return false;
        }
        if *status == TurnItemStatus::Failed {
            return false;
        }
        match status {
            TurnItemStatus::Completed => {
                let captured = plan::read_brain_markdown(&ag.profile_home, session_id, raw_path)
                    .map(|(path, md)| (Some(path), md))
                    .or_else(|| {
                        sig.inline_markdown
                            .clone()
                            .map(|md| (Some(scoped.clone()), md))
                    });
                if let Some((path, markdown)) = captured {
                    if let Some(p) = &path {
                        crate::util::locked(&ag.plan_files).insert(p.clone());
                    }
                    self.plan = Some((path, markdown.clone()));
                    turn.plan(&self.plan_key, Plan::Proposed { markdown }, false);
                }
            }
            TurnItemStatus::Running => {
                if let Some(markdown) = sig.inline_markdown.clone() {
                    self.plan = Some((Some(scoped), markdown.clone()));
                    turn.plan(&self.plan_key, Plan::Proposed { markdown }, false);
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn finalize_antigravity_plan(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
    ) {
        use crate::antigravity::plan;
        if self.plan.is_none() {
            'scan: for text in self.assistant_texts.iter().rev() {
                for linked in plan::markdown_file_links(text) {
                    let Some((canonical, markdown)) = plan::read_brain_markdown(
                        &ag.profile_home,
                        session_id,
                        &linked.to_string_lossy(),
                    ) else {
                        continue;
                    };
                    let tracked = crate::util::locked(&ag.plan_files).contains(&canonical);
                    if plan::should_capture(&canonical, None, &self.interaction_mode, tracked) {
                        crate::util::locked(&ag.plan_files).insert(canonical.clone());
                        self.plan = Some((Some(canonical), markdown));
                        break 'scan;
                    }
                }
            }
        }
        if let Some((path, fallback)) = self.plan.take() {
            let markdown = path
                .as_deref()
                .and_then(|p| {
                    plan::read_brain_markdown(&ag.profile_home, session_id, &p.to_string_lossy())
                })
                .map_or(fallback, |(_, md)| md);
            if !markdown.trim().is_empty() {
                turn.plan(&self.plan_key, Plan::Proposed { markdown }, true);
            }
        }
    }

    pub(super) fn publish_background_tasks(&self, turn: &mut Turn) {
        let mut tasks: Vec<PendingBackgroundTask> = self
            .bg_subagents
            .iter()
            .map(|(tool_id, bg)| PendingBackgroundTask {
                command: None,
                item_id: None,
                source_thread_id: None,
                task_id: bg
                    .conversation_id
                    .clone()
                    .unwrap_or_else(|| tool_id.clone()),
                description: Some(bg.title.trim().to_owned()).filter(|d| !d.is_empty()),
                parent_task_id: None,
                native_item_id: Some(tool_id.clone()),
                awaited: Some(bg.is_async),
                kind: Some(BackgroundTaskKind::Subagent),
                provider_instance_id: None,
                child_thread_id: self.subagents.child_of(tool_id).map(ThreadId::from),
            })
            .collect();
        for (tool_id, command) in &self.bg_commands {
            tasks.push(PendingBackgroundTask {
                command: Some(command.clone()),
                item_id: None,
                source_thread_id: None,
                task_id: tool_id.clone(),
                description: Some(command.clone()),
                parent_task_id: None,
                native_item_id: Some(tool_id.clone()),
                awaited: Some(false),
                kind: Some(BackgroundTaskKind::Command),
                provider_instance_id: None,
                child_thread_id: None,
            });
        }
        turn.background_tasks(tasks);
    }

    pub(super) fn has_awaitable_background(&self, ag: &Antigravity, session_id: &str) -> bool {
        let has_db =
            crate::antigravity::child_work::session_db_exists(&ag.profile_home, session_id);
        self.bg_subagents
            .values()
            .any(|bg| bg.is_async && (bg.conversation_id.is_some() || has_db))
    }

    pub(super) fn poll_antigravity_activity(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
        log_mark: Option<i64>,
        agent_pid: Option<u32>,
    ) {
        self.activity
            .poll_commands(&ag.profile_home, session_id, log_mark);
        if let Some(pid) = agent_pid {
            self.activity.poll_command_cpu(pid);
        }
        if self.poll_antigravity_subagents(turn, ag, session_id) {
            self.activity.progress("native subagent progress");
        }
    }

    /// Takes a tool call of a subagent's own (`<conversation>:<call>`): it goes
    /// to the subagent's thread, not among the agent's own work. Whether it was one.
    pub(super) fn antigravity_child_call(
        &mut self,
        turn: &mut Turn,
        u: &Value,
        ag: &Antigravity,
        session_id: &str,
    ) -> bool {
        let Some(id) = u["toolCallId"].as_str() else {
            return false;
        };
        let Some(child) = crate::antigravity::child_calls::child_of(session_id, id) else {
            return false;
        };
        let known = self.tools.entry(id.to_owned()).or_insert_with(|| json!({}));
        let changed = merge_call(known, u);
        self.activity.tool_update(id, known, changed);
        let known = known.clone();
        if !self.antigravity_children.contains_key(child) {
            let _ = self.poll_antigravity_subagents(turn, ag, session_id);
        }
        if self.antigravity_children.contains_key(child) {
            self.show_child_call(turn, child, &known, ag);
        } else if self.unclaimed_calls.len() < UNCLAIMED_CALLS {
            self.unclaimed_calls.push((child.to_owned(), known));
        }
        true
    }

    pub(super) fn show_child_call(
        &mut self,
        turn: &Turn,
        child: &str,
        call: &Value,
        ag: &Antigravity,
    ) {
        use crate::antigravity::protocol;
        let (Some(id), Some(child)) = (
            call["toolCallId"].as_str(),
            self.antigravity_children.get_mut(child),
        ) else {
            return;
        };
        let name = call["name"]
            .as_str()
            .or(call["title"].as_str())
            .unwrap_or("Tool");
        let (name, input) = child_tool(name, &call["rawInput"], &ag.servers);
        let item = child.calls.live(id, &name, &input);
        let work = protocol::tool_work(call, None, &ag.servers);
        let status = match call["status"].as_str() {
            Some("completed") => TurnItemStatus::Completed,
            Some("failed") => TurnItemStatus::Failed,
            _ => TurnItemStatus::Running,
        };
        let status = match protocol::work_status(&work, status) {
            TurnItemStatus::Completed => "completed",
            TurnItemStatus::Failed => "failed",
            _ => "running",
        };
        let output = match &work {
            Work::Command { output, .. } => output.clone(),
            Work::Tool {
                output: Some(output),
                ..
            } => Some(
                output
                    .as_str()
                    .map_or_else(|| output.to_string(), str::to_owned),
            ),
            _ => None,
        };
        if status != "running" {
            child.calls.ended(&item, status, output.is_some());
        }
        self.subagents.tool(
            turn,
            &child.tool_id,
            &item,
            &name,
            &input,
            output.as_deref(),
            status,
        );
        if status == "running" {
            self.subagents
                .progress(turn, &child.tool_id, &tool_progress_label(&name, &input));
        }
    }

    /// Calls whose subagent never became known are shown as the turn's: better
    /// there than nowhere.
    pub(super) fn show_unclaimed_calls(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
    ) {
        for (_, call) in std::mem::take(&mut self.unclaimed_calls) {
            self.update(turn, &call, Some((ag, session_id)), None);
        }
    }

    /// Reads Antigravity's session DB and child `transcript.jsonl` files for
    /// active background subagents, mirroring their tool calls and messages
    /// into their child threads and completing any that finished.
    pub(super) fn poll_antigravity_subagents(
        &mut self,
        turn: &mut Turn,
        ag: &Antigravity,
        session_id: &str,
    ) -> bool {
        use crate::antigravity::child_work::{self, ChildState};
        if self.bg_subagents.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut finished: Vec<(String, &'static str, Option<String>)> = vec![];
        let mut tasks_dirty = false;
        let ids: Vec<String> = self.bg_subagents.keys().cloned().collect();
        for tool_id in ids {
            let Some(bg) = self.bg_subagents.get_mut(&tool_id) else {
                continue;
            };
            if bg.conversation_id.is_none()
                && let Some(found) =
                    child_work::lookup_spawned_child(&ag.profile_home, session_id, &tool_id)
            {
                bg.conversation_id = Some(found.conversation_id);
                bg.log_uri = Some(found.log_uri);
                tasks_dirty = true;
                changed = true;
            }
            let (Some(conv_id), Some(log_uri)) = (bg.conversation_id.clone(), bg.log_uri.clone())
            else {
                continue;
            };
            let child = self
                .antigravity_children
                .entry(conv_id.clone())
                .or_insert_with(|| AntigravityChild {
                    tool_id: tool_id.clone(),
                    title: bg.title.clone(),
                    calls: Default::default(),
                });
            // What the transcript says of a call that did not come over ACP too.
            let close = |subagents: &mut super::super::subagents::Subagents,
                         turn: &Turn,
                         child: &AntigravityChild,
                         (tid, name, input): (String, String, Value),
                         output: Option<&str>,
                         status: &str| {
                if let Some(status) = child.calls.close(&tid, status, output.is_some()) {
                    subagents.tool(turn, &tool_id, &tid, &name, &input, output, status);
                }
            };
            let Some(snapshot) = child_work::inspect_child(
                &ag.profile_home,
                session_id,
                &conv_id,
                &log_uri,
                &bg.prompt,
            ) else {
                continue;
            };
            if snapshot.status == ChildState::Completed && !snapshot.replied {
                let since = *bg
                    .done_unreplied
                    .get_or_insert_with(std::time::Instant::now);
                if since.elapsed() < REPLY_GRACE {
                    continue;
                }
            }

            let terminal_result = snapshot.result.as_deref().map(str::trim);
            for step in &snapshot.steps {
                let sig = (step.status.clone(), step.text_len, step.tool_calls.len());
                if bg.synced_steps.get(&step.index) == Some(&sig) {
                    continue;
                }
                bg.synced_steps.insert(step.index, sig);
                changed = true;
                match step.kind.as_str() {
                    "PLANNER_RESPONSE" => {
                        // A new planner turn closes any unpaired prior tool calls rather than mis-pairing later results.
                        while let Some(open) = bg.open_tools.pop_front() {
                            close(&mut self.subagents, turn, child, open, None, "completed");
                        }
                        for (ti, tc) in step.tool_calls.iter().enumerate() {
                            let tid = format!("{tool_id}:s{}:t{ti}", step.index);
                            if bg.started_tools.insert(tid.clone()) {
                                let (name, input) = child_tool(&tc.name, &tc.input, &ag.servers);
                                let (tid, shown) = child.calls.listed(&tid, &name, &input);
                                if !shown {
                                    self.subagents
                                        .tool(turn, &tool_id, &tid, &name, &input, None, "running");
                                }
                                bg.open_tools.push_back((tid, name, input));
                                self.subagents.progress(
                                    turn,
                                    &tool_id,
                                    &tool_progress_label(&tc.name, &tc.input),
                                );
                            }
                        }
                        if let Some(text) = step
                            .text
                            .as_deref()
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                        {
                            let is_final_dup =
                                snapshot.status.is_terminal() && terminal_result == Some(text);
                            if !is_final_dup {
                                self.subagents.text(
                                    turn,
                                    &tool_id,
                                    &format!("{tool_id}:s{}", step.index),
                                    text,
                                );
                            }
                        }
                    }
                    "GENERIC" => {
                        if let Some(open) = bg.open_tools.pop_front() {
                            let tstatus =
                                if matches!(step.status.as_deref(), Some("ERROR" | "FAILED")) {
                                    "failed"
                                } else {
                                    "completed"
                                };
                            let output = step.text.as_deref();
                            close(&mut self.subagents, turn, child, open, output, tstatus);
                        }
                    }
                    "USER_INPUT" | "ERROR_MESSAGE" | "SYSTEM_MESSAGE" | "CHECKPOINT" => {
                        let close_status = if step.kind == "ERROR_MESSAGE" {
                            "failed"
                        } else {
                            "completed"
                        };
                        let output = (step.kind == "ERROR_MESSAGE")
                            .then_some(step.text.as_deref())
                            .flatten();
                        while let Some(open) = bg.open_tools.pop_front() {
                            close(&mut self.subagents, turn, child, open, output, close_status);
                        }
                    }
                    _ => {}
                }
            }

            if snapshot.status.is_terminal() {
                let close_status = if snapshot.status == ChildState::Failed {
                    "failed"
                } else {
                    "completed"
                };
                while let Some(open) = bg.open_tools.pop_front() {
                    close(&mut self.subagents, turn, child, open, None, close_status);
                }
                self.ended_children.push(conv_id);
                finished.push((tool_id, snapshot.status.as_str(), snapshot.result));
            }
        }
        // Calls that came before their subagent was known go to it now, before it ends.
        for (child, call) in std::mem::take(&mut self.unclaimed_calls) {
            if self.antigravity_children.contains_key(&child) {
                self.show_child_call(turn, &child, &call, ag);
            } else {
                self.unclaimed_calls.push((child, call));
            }
        }
        for (tool_id, status, result) in finished {
            self.bg_subagents.remove(&tool_id);
            self.subagents
                .finish(turn, &tool_id, status, result.as_deref());
            tasks_dirty = true;
            changed = true;
        }
        if tasks_dirty {
            self.publish_background_tasks(turn);
        }
        changed
    }

    pub(super) fn update(
        &mut self,
        turn: &mut Turn,
        u: &Value,
        ag: Option<(&Antigravity, &str)>,
        signal: Option<crate::antigravity::plan::PlanSignal>,
    ) {
        // The turn keeps its last message: a copy of the session can end there.
        if let Some((_, session)) = ag
            && matches!(
                u["sessionUpdate"].as_str(),
                Some("agent_message_chunk" | "agent_thought_chunk")
            )
            && let Some(cursor) = u["messageId"]
                .as_str()
                .and_then(|id| crate::antigravity::protocol::cursor(session, id))
        {
            turn.set_turn_cursor(&cursor);
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                self.close_thought(turn);
                let delta = text_of(&u["content"]);
                // agy numbers its messages anew in each session, and undone
                // turns leave the thread with another one.
                let named = u["messageId"].as_str().map(|id| match ag {
                    Some((_, session)) => format!("{session}:{id}"),
                    None => id.to_owned(),
                });
                if named.is_some() && self.message.as_ref().map(|(id, _)| id) != named.as_ref() {
                    self.close_message(turn);
                }
                if self.message.is_none() {
                    self.messages += 1;
                    let id = match named {
                        Some(id) if self.message_ids.insert(id.clone()) => id,
                        Some(id) => format!("{id}:{}", self.messages),
                        None => format!("message-{}-{}", turn.run.ordinal, self.messages),
                    };
                    self.message = Some((id, String::new()));
                }
                if let Some((id, text)) = self.message.as_mut() {
                    turn.assistant_delta(id, text, &delta);
                }
            }
            "agent_thought_chunk" => {
                self.close_message(turn);
                let delta = text_of(&u["content"]);
                if self.thought.is_none() {
                    self.messages += 1;
                    let id = format!("thought-{}-{}", turn.run.ordinal, self.messages);
                    self.thought = Some((id, String::new()));
                }
                if let Some((id, text)) = self.thought.as_mut() {
                    text.push_str(&delta);
                    let len = text.len();
                    turn.item_streaming(
                        id,
                        Work::Reasoning {
                            text: text.clone(),
                            streaming: true,
                        },
                        len,
                    );
                }
            }
            "tool_call" | "tool_call_update" => {
                self.close_message(turn);
                self.close_thought(turn);
                let Some(id) = u["toolCallId"].as_str().map(str::to_owned) else {
                    return;
                };
                if let Some(cwd) = u["rawInput"]["cwd"]
                    .as_str()
                    .or_else(|| u["rawInput"]["Cwd"].as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    crate::workspace_identity::observe_in_background(
                        turn.thread_id.as_str(),
                        cwd,
                        crate::workspace_identity::Signal::CommandCwd,
                        false,
                    );
                }
                let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
                let changed = merge_call(known, u);
                if self.antigravity {
                    self.activity.tool_update(&id, known, changed);
                }
                let known = known.clone();
                if self.antigravity && known["name"] == "ask_question" {
                    if let Some(questions) = crate::antigravity::acp::message_questions(&known) {
                        self.message_questions.insert(id.clone(), questions);
                    } else if matches!(known["status"].as_str(), Some("completed" | "failed")) {
                        self.message_questions.remove(&id);
                    }
                }
                if let Some(k) = known["kind"].as_str() {
                    self.kinds.insert(id.clone(), k.to_owned());
                }
                let status = match known["status"].as_str() {
                    Some("completed") => TurnItemStatus::Completed,
                    Some("failed") => TurnItemStatus::Failed,
                    _ => TurnItemStatus::Running,
                };
                if let Some((ag, session_id)) = ag
                    && self.capture_antigravity_plan(turn, &id, &status, ag, session_id, signal)
                {
                    return;
                }
                if self.antigravity && crate::antigravity::child_work::is_subagent_call(&known) {
                    use crate::antigravity::child_work;
                    let (title, prompt) = child_work::batch(&known);
                    let model = child_work::model_of(&known);
                    let is_async = !child_work::is_batch_call(&known);
                    self.subagents
                        .start(turn, &id, &prompt, Some(&title), model.as_deref());
                    if status == TurnItemStatus::Failed {
                        self.bg_subagents.remove(&id);
                        self.subagents.finish(
                            turn,
                            &id,
                            "failed",
                            child_work::failure_output(&known).as_deref(),
                        );
                        self.publish_background_tasks(turn);
                        return;
                    }
                    if is_async {
                        let newly_added = !self.bg_subagents.contains_key(&id);
                        if newly_added {
                            self.bg_subagents.insert(
                                id.clone(),
                                BgSubagent {
                                    title: title.clone(),
                                    prompt: prompt.clone(),
                                    conversation_id: None,
                                    log_uri: None,
                                    is_async: true,
                                    synced_steps: HashMap::new(),
                                    started_tools: HashSet::new(),
                                    open_tools: std::collections::VecDeque::new(),
                                    done_unreplied: None,
                                },
                            );
                        }
                        if status == TurnItemStatus::Completed {
                            self.subagents
                                .progress(turn, &id, "Running in the background");
                            self.publish_background_tasks(turn);
                            if let Some((ag, session_id)) = ag {
                                let _ = self.poll_antigravity_subagents(turn, ag, session_id);
                            }
                        } else if newly_added {
                            self.publish_background_tasks(turn);
                        }
                    } else if status == TurnItemStatus::Completed {
                        self.bg_subagents.remove(&id);
                        self.subagents.finish(turn, &id, "completed", None);
                        self.publish_background_tasks(turn);
                    } else if !self.bg_subagents.contains_key(&id) {
                        self.bg_subagents.insert(
                            id.clone(),
                            BgSubagent {
                                title,
                                prompt,
                                conversation_id: None,
                                log_uri: None,
                                is_async: false,
                                synced_steps: HashMap::new(),
                                started_tools: HashSet::new(),
                                open_tools: std::collections::VecDeque::new(),
                                done_unreplied: None,
                            },
                        );
                        self.publish_background_tasks(turn);
                    }
                    return;
                }
                if status == TurnItemStatus::Running {
                    self.active_tools.insert(id.clone());
                } else {
                    self.active_tools.remove(&id);
                    if self.bg_commands.remove(&id).is_some() {
                        self.publish_background_tasks(turn);
                    }
                }
                // When Antigravity calls `manage_task`, any other `run_command` still in progress is running in the background.
                if self.antigravity && known["name"].as_str() == Some("manage_task") {
                    let mut promoted = false;
                    for active_id in &self.active_tools {
                        if active_id == &id || self.bg_commands.contains_key(active_id) {
                            continue;
                        }
                        if let Some(tool) = self.tools.get(active_id)
                            && (tool["name"].as_str() == Some("run_command")
                                || tool["kind"].as_str() == Some("execute"))
                        {
                            let cmd = tool["rawInput"]["CommandLine"]
                                .as_str()
                                .or_else(|| tool["args"]["CommandLine"].as_str())
                                .or_else(|| tool["title"].as_str())
                                .unwrap_or("Background command")
                                .to_owned();
                            self.bg_commands.insert(active_id.clone(), cmd);
                            promoted = true;
                        }
                    }
                    if promoted {
                        self.publish_background_tasks(turn);
                    }
                }
                if let Some(steps) = steps_from_update_steps(&known) {
                    self.update_steps_ids.insert(id.clone());
                    turn.plan(
                        "acp-plan",
                        Plan::Todo {
                            steps,
                            explanation: None,
                        },
                        false,
                    );
                    return;
                }
                if self.update_steps_ids.contains(&id) {
                    return;
                }
                let work = if self.antigravity {
                    let has_diff = known["content"]
                        .as_array()
                        .is_some_and(|c| c.iter().any(|b| b["type"] == "diff"));
                    if has_diff && !self.patches.contains_key(&id) {
                        self.patches
                            .insert(id.clone(), crate::antigravity::protocol::patch_for(&known));
                    }
                    crate::antigravity::protocol::tool_work(
                        &known,
                        self.patches.get(&id).and_then(Option::as_ref),
                        ag.map_or(&[], |(a, _)| a.servers.as_slice()),
                    )
                } else {
                    tool_work(&known)
                };
                let status = if self.antigravity {
                    crate::antigravity::protocol::work_status(&work, status)
                } else {
                    status
                };
                turn.item(&id, work, status);
            }
            "plan" => {
                let steps = u["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, e)| PlanStep {
                        id: format!("step-{}", i + 1),
                        text: e["content"].as_str().unwrap_or_default().to_owned(),
                        status: match e["status"].as_str() {
                            Some("completed") => PlanStepStatus::Completed,
                            Some("in_progress") => PlanStepStatus::Running,
                            _ => PlanStepStatus::Pending,
                        },
                        duration_anchor_at: None,
                        duration_ms: None,
                    })
                    .collect();
                turn.plan(
                    "acp-plan",
                    Plan::Todo {
                        steps,
                        explanation: None,
                    },
                    false,
                );
            }
            "usage_update" => {
                if let Some(used) = u["used"].as_u64() {
                    self.window = Some((used, u["size"].as_u64()));
                    turn.token_usage(WindowUse {
                        used_tokens: used,
                        max_tokens: u["size"].as_u64(),
                        input_tokens: 0,
                        cached_input_tokens: 0,
                        output_tokens: 0,
                        reasoning_output_tokens: 0,
                    });
                }
            }
            "available_commands_update" => self.commands = Some(listed_commands(u)),
            _ => {}
        }
    }

    pub(super) fn finish(&mut self, turn: &mut Turn) {
        self.close_message(turn);
        self.close_thought(turn);
    }
}
