//! What the agent asks of the server, and its updates.

use super::*;

impl AcpSession {
    /// A `terminal/*` request. Opening one needs the runtime mode's leave
    /// to run commands, or a command approved in the turn (or for the
    /// session); waiting and releasing are answered when the command ends.
    pub(super) async fn terminal_request(
        &self,
        id: Value,
        method: &str,
        params: Value,
        run_id: &str,
        runtime_mode: &str,
    ) {
        let Some(terminals) = self.terminals.clone() else {
            return;
        };
        let answer = match method {
            "terminal/create" => {
                let allowed = crate::acp_cli::disposition(runtime_mode, "execute")
                    == crate::acp_cli::Disposition::Allow
                    || {
                        let grants = crate::util::locked(&self.grants);
                        grants.session || grants.turn.as_deref() == Some(run_id)
                    };
                if allowed {
                    terminals.create(&params)
                } else {
                    Err(super::super::acp_terminals::Refused(
                        "The active Domovoi runtime policy requires approval for terminal/create. Request permission with session/request_permission before retrying.".into(),
                    ))
                }
            }
            "terminal/output" => terminals.output(&params),
            "terminal/kill" => terminals.kill(&params),
            "terminal/wait_for_exit" | "terminal/release" => {
                let (rpc, method) = (self.rpc.clone(), method.to_owned());
                tokio::spawn(async move {
                    let answer = if method == "terminal/release" {
                        terminals.release(&params).await
                    } else {
                        terminals.wait_for_exit(&params).await
                    };
                    let _ = match answer {
                        Ok(v) => rpc.respond(id, v).await,
                        Err(e) => rpc.respond_error(id, -32603, &e.0).await,
                    };
                });
                return;
            }
            other => Err(super::super::acp_terminals::Refused(format!(
                "domovoi-server does not offer {other}"
            ))),
        };
        let _ = match answer {
            Ok(v) => self.rpc.respond(id, v).await,
            Err(e) => self.rpc.respond_error(id, -32603, &e.0).await,
        };
    }

    /// Asks the user to sign in to an MCP server, in the thread.
    pub(super) fn ask_to_sign_in(
        &self,
        state: &mut TurnState,
        turn: &mut Turn,
        sign_in: McpSignIn,
        problem: Option<&str>,
    ) {
        let native = format!("{}:sign-in:{}", self.session_id, crate::util::new_uuid());
        let rid = turn.open_user_input(&native, &native, vec![sign_in.question(problem)]);
        state.claude.sign_ins.insert(rid, sign_in);
    }

    /// `elicitation/create`: a URL sign-in is shown on the instance's entry
    /// until the user opens it (`server.acceptAcpRegistryUrlAuth`) or it
    /// expires; anything else is declined (Domovoi has no elicitation forms).
    pub(super) fn url_elicitation(&self, id: Value, params: &Value) {
        let rpc = self.rpc.clone();
        let url = (params["mode"] == "url")
            .then(|| params["url"].as_str().and_then(web_url))
            .flatten();
        let elicitation = params["elicitationId"]
            .as_str()
            .map(str::trim)
            .filter(|e| !e.is_empty());
        let (Some(url), Some(elicitation)) = (url, elicitation) else {
            tokio::spawn(async move {
                let _ = rpc.respond(id, json!({ "action": "decline" })).await;
            });
            return;
        };
        let consent = url_auth::request(
            &self.instance,
            bounded(elicitation, 256),
            url,
            bounded(params["message"].as_str().unwrap_or_default().trim(), 1024),
        );
        tokio::spawn(async move {
            let accepted = matches!(
                tokio::time::timeout(url_auth::TTL, consent).await,
                Ok(Ok(true))
            );
            let _ = rpc
                .respond(
                    id,
                    json!({ "action": if accepted { "accept" } else { "decline" } }),
                )
                .await;
        });
    }

    /// The account needs signing in again.
    pub(super) fn signed_out(&self) {
        if let Some(a) = &self.antigravity {
            crate::antigravity::signed_out(&self.instance, a.method);
        }
    }

    pub(super) fn current_turn_event(&self, params: &Value) -> bool {
        self.antigravity.is_none()
            || params["sessionId"]
                .as_str()
                .is_none_or(|session| session == self.session_id)
    }

    /// Whether an update or a request is about a tool call of an Antigravity subagent's.
    pub(super) fn child_event(&self, params: &Value) -> bool {
        params["update"]["toolCallId"]
            .as_str()
            .or(params["toolCall"]["toolCallId"].as_str())
            .is_some_and(|id| {
                crate::antigravity::child_calls::child_of(&self.session_id, id).is_some()
            })
    }

    /// One `session/update`, recorded; Antigravity's config options kept.
    pub(super) fn update(
        &self,
        state: &mut TurnState,
        turn: &mut Turn,
        params: &Value,
        steers: &std::sync::Mutex<SteerWaits>,
    ) {
        let u = &params["update"];
        if self.claude.is_some() && self.claude_child_update(state, turn, params) {
            return;
        }
        if self.antigravity.is_some()
            && !matches!(
                u["sessionUpdate"].as_str(),
                Some("tool_call" | "tool_call_update")
            )
        {
            state.activity.progress("ACP session update");
        }
        if u["sessionUpdate"] == "available_commands_update" && self.antigravity.is_some() {
            let list = listed_commands_detailed(u);
            crate::antigravity::commands_listed(&self.instance, &self.cwd(), list.clone());
            state.detailed_commands = Some(list);
            return;
        }
        if u["sessionUpdate"] == "config_option_update"
            && let Some(options) = u["configOptions"].as_array()
        {
            let options = Value::Array(options.clone());
            crate::util::locked(&self.session)["configOptions"] = options.clone();
            if self.antigravity.is_some() {
                crate::antigravity::config_options_changed(&self.instance, &options);
            }
            if self.claude.as_ref().is_some_and(|c| c.service_id.is_none()) {
                crate::claude_acp::models::learn(&self.instance, &options);
            }
            return;
        }
        if self.claude.is_some() && self.claude_update(state, turn, u) {
            return;
        }
        if self.cli.is_some() || self.terminals.is_some() {
            let mut u = u.clone();
            if self.cli == Some(crate::acp_cli::Kind::Kiro) {
                let mut kiro = crate::util::locked(&self.kiro);
                if kiro.cloud_config.ignore(&u) {
                    return;
                }
                if let Some(("steering_injected", Some(id))) =
                    crate::acp_cli::kiro::steering_info(&u)
                {
                    crate::util::locked(steers).injected(id);
                }
                kiro.notes.filter(&mut u);
            }
            if let Some(t) = &self.terminals {
                t.embed(&self.session_id, &mut u);
            }
            state.update(turn, &u, None, None);
            return;
        }
        if let Some(ag) = &self.antigravity {
            let signal = crate::antigravity::plan::extract_signal(u);
            let mut u = u.clone();
            crate::antigravity::protocol::normalize_update(&mut u);
            state.repair.repair(&mut u);
            if state.antigravity_child_call(turn, &u, ag, &self.session_id) {
                return;
            }
            state.update(turn, &u, Some((ag, &self.session_id)), signal);
            return;
        }
        state.update(turn, u, None, None);
    }

    /// What an update says of Claude's subagents; `true` when it is of one.
    /// Each works in a session of its own, which its parent's `subagent_update`
    /// names. What it is sent off with (a `session_message`, under the id of
    /// the call that did) begins a subagent of the turn, whose thread gets all
    /// that its session says; sent on again, it begins another.
    pub(super) fn claude_child_update(
        &self,
        state: &mut TurnState,
        turn: &mut Turn,
        params: &Value,
    ) -> bool {
        let u = &params["update"];
        let session = params["sessionId"].as_str().unwrap_or(&self.session_id);
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "subagent_update" => {
                if let Some(child) = u["sessionId"].as_str() {
                    state.claude_child_state(turn, session, child, u);
                }
                return true;
            }
            "session_message" => {
                state.claude_child_message(turn, u);
                return true;
            }
            _ if session == self.session_id => return false,
            _ => {}
        }
        let Some(owner) = state.claude_child_native(turn, session) else {
            return true;
        };
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "notice" => {
                if let Some(message) = notice_text(u) {
                    state.messages += 1;
                    let id = format!("notice-{}", state.messages);
                    state.subagents.record_work(
                        turn,
                        &owner,
                        &id,
                        Work::ProviderNotice {
                            message,
                            source: "Claude Code".to_owned(),
                        },
                        TurnItemStatus::Completed,
                    );
                }
            }
            "agent_message_chunk" => {
                let message = u["messageId"].as_str().unwrap_or("message").to_owned();
                let text = state
                    .claude
                    .child_text
                    .entry((owner.clone(), message.clone()))
                    .or_default();
                text.push_str(&text_of(&u["content"]));
                let text = text.clone();
                state
                    .subagents
                    .text(turn, &owner, &format!("{message}:text"), &text);
                if let Some(child) = state.claude.children.get_mut(session) {
                    child.said = text;
                }
            }
            "tool_call" | "tool_call_update" => state.claude_tool(turn, u, Some(&owner)),
            "config_option_update" => {
                let model = u["configOptions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|option| option["id"] == "model")
                    .and_then(|option| option["currentValue"].as_str());
                if let Some(model) = model {
                    state.subagents.model(turn, &owner, model);
                }
            }
            // Its thinking is not kept.
            _ => {}
        }
        true
    }

    /// What an update of Claude's means beyond a generic agent's; `true`
    /// when that is all of it. Its tool calls are shown as Claude Code names
    /// them (the adapter says which tool, and gives its structured result), and
    /// each rate limit event (they come only with a turn) is the account's
    /// limits as now known.
    pub(super) fn claude_update(&self, state: &mut TurnState, turn: &mut Turn, u: &Value) -> bool {
        let meta = &u["_meta"]["claudeCode"];
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "usage_update" => {
                let info = &u["_meta"]["_claude/rateLimit"];
                let native = self.claude.as_ref().is_none_or(|c| c.service_id.is_none());
                if info.is_object() && native {
                    crate::usage_limits::merge(
                        &self.instance,
                        crate::usage_limits::claude_windows(info),
                    );
                    let kind = info["rateLimitType"]
                        .as_str()
                        .unwrap_or("unknown")
                        .to_owned();
                    if crate::usage_limits::claude_blocked(info) {
                        state
                            .claude
                            .rejected_limits
                            .insert(kind, crate::usage_limits::claude_reset_at(info));
                    } else {
                        state.claude.rejected_limits.remove(&kind);
                    }
                }
                // A result closes with what it cost.
                if !u["cost"].is_null() {
                    state.claude.result_seen = true;
                }
                false
            }
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
                }
                true
            }
            // Claude Code's own title for the session: the thread has Domovoi's.
            "session_info_update" => true,
            // The point before a message of the user's. The turn keeps the one
            // before its own (a steer's comes later): the conversation can be
            // cut there.
            "cursor_update" => {
                if let Some(cursor) = u["cursorId"]
                    .as_str()
                    .filter(|cursor| crate::claude_acp::is_cursor(cursor))
                    && !std::mem::replace(&mut state.claude.cursor_kept, true)
                {
                    turn.set_turn_cursor(cursor);
                }
                true
            }
            // The adapter took another mode than Auto: Domovoi chose one itself, and said so.
            "agent_message_chunk"
                if u["messageId"].is_null()
                    && text_of(&u["content"])
                        .trim()
                        .trim_start_matches(['>', ' ', '*'])
                        .starts_with(ADAPTER_AUTO_NOTICE) =>
            {
                true
            }
            // Something Claude Code tells the user itself: a warning, a hook's
            // notice, another model taking over a request the first declined.
            "notice" => {
                if let Some(said) = notice_text(u) {
                    state.claude_notice(turn, said);
                }
                true
            }
            "agent_message_chunk" if meta["kind"] == "informational" => {
                let said = text_of(&u["content"]);
                let message = said.trim().trim_start_matches('>').trim().to_owned();
                if !message.is_empty() {
                    state.claude_notice(turn, message);
                }
                true
            }
            "tool_call" | "tool_call_update" => {
                state.claude_tool(turn, u, None);
                true
            }
            _ => false,
        }
    }

    /// A permission request: decided by the runtime mode, or asked. An
    /// Antigravity question is a question form (always the user's).
    pub(super) async fn ask(
        &self,
        turn: &mut Turn,
        state: &mut TurnState,
        rpc_id: Value,
        params: &Value,
        input: &TurnInput,
    ) {
        let call = &params["toolCall"];
        let item = call["toolCallId"].as_str().unwrap_or_default().to_owned();
        if let Some(c) = &self.claude {
            // Claude's mode decides what it asks about: whatever it asks is the
            // user's to answer, but for what the thread already allowed.
            let tool = call["_meta"]["claudeCode"]["toolName"]
                .as_str()
                .or(call["name"].as_str())
                .unwrap_or("tool")
                .to_owned();
            let options = params["options"].clone();
            if tool == "ExitPlanMode" {
                // Leaving plan mode: the plan becomes a proposal the user can
                // have implemented. Claude is told to keep planning, which ends
                // its turn here with the session still in plan mode.
                let tool_input = &call["rawInput"];
                let mut markdown = tool_input["plan"]
                    .as_str()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned);
                if markdown.is_none() {
                    markdown =
                        Some(text_of(&call["content"]).trim().to_owned()).filter(|p| !p.is_empty());
                }
                if markdown.is_none()
                    && let Some(path) = tool_input["planFilePath"].as_str()
                {
                    markdown = super::super::claude::plan_snapshot(
                        &c.plans_directory,
                        std::path::Path::new(path),
                    )
                    .await
                    .map(|(_, markdown)| markdown);
                }
                state.finish(turn);
                match markdown {
                    Some(markdown) => {
                        turn.plan(&state.plan_key, Plan::Proposed { markdown }, true);
                        if input.interaction_mode != "plan" {
                            turn.enter_plan_mode();
                        }
                    }
                    None => {
                        let message =
                            "Claude tried to submit a plan, but its text could not be captured."
                                .to_owned();
                        turn.item(
                            &format!("plan-handoff:{item}"),
                            Work::Notice { message },
                            TurnItemStatus::Completed,
                        );
                    }
                }
                state.claude.plan_captured = true;
                let _ = self
                    .rpc
                    .respond(rpc_id, permission_outcome(&options, "decline"))
                    .await;
                return;
            }
            let granted = crate::thread_permissions::CLAUDE_RULES.allows(
                &crate::util::locked(&c.granted),
                &json!({ "tool_name": tool, "input": call["rawInput"] }),
            );
            if granted {
                tracing::info!(session = %self.session_id, %tool, "allowed by the thread's kept rules");
                let _ = self
                    .rpc
                    .respond(rpc_id, permission_outcome(&options, "accept"))
                    .await;
                return;
            }
            let prompt = call["title"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned)
                .or_else(|| call["rawInput"]["command"].as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("Use {tool}"));
            let native = format!("permission:{item}:{}", crate::util::new_uuid());
            let child = params["sessionId"]
                .as_str()
                .filter(|session| state.claude.children.contains_key(*session));
            let reason = child.map(|child| match state.claude.children[child].title.as_str() {
                "" => "A subagent asks this.".to_owned(),
                title => format!("The subagent \u{201c}{title}\u{201d} asks this."),
            });
            let rid = turn.open_request_because(
                &native,
                &item,
                super::super::claude::request_kind(&tool),
                &prompt,
                reason,
            );
            if let Some(child) = child {
                state.child_requests.insert(rid.clone(), child.to_owned());
            }
            state.asked_kinds.insert(
                rid.clone(),
                (
                    tool_kind(call["kind"].as_str().unwrap_or("other")).to_owned(),
                    true,
                    item,
                ),
            );
            state
                .claude
                .asked
                .insert(rid.clone(), (tool, call["rawInput"].clone()));
            state.asked.insert(rid, (rpc_id, options));
            return;
        }
        if self.antigravity.is_some() && crate::antigravity::acp::is_question(params) {
            match crate::antigravity::acp::question(params) {
                Some(q) => {
                    let native = format!("question:{item}:{}", crate::util::new_uuid());
                    let rid = turn.open_user_input(&native, &item, vec![q]);
                    state.questions.insert(rid, (rpc_id, params.clone()));
                }
                None => {
                    let _ = self
                        .rpc
                        .respond(rpc_id, json!({ "outcome": { "outcome": "cancelled" } }))
                        .await;
                }
            }
            return;
        }
        if self.antigravity.is_some() {
            state.activity.permission_requested(&item, call);
        }
        let options = params["options"].clone();
        let kind = tool_kind(
            state
                .kinds
                .get(call["toolCallId"].as_str().unwrap_or_default())
                .map_or(call["kind"].as_str().unwrap_or("other"), String::as_str),
        );
        let mcp = self
            .antigravity
            .as_ref()
            .and_then(|a| crate::antigravity::protocol::mcp_call(call, &a.servers));
        // `call_mcp_tool` says it executes, like a shell command: it is a tool.
        let kind = if mcp.is_some() && kind == "execute" {
            "other"
        } else {
            kind
        };
        // What an answer for the whole thread would allow.
        let subject = self
            .antigravity
            .is_some()
            .then(|| crate::antigravity::protocol::permission_subject(call, mcp.as_ref()))
            .flatten();
        let decided = if self.antigravity.is_some() {
            let own_mcp = mcp
                .as_ref()
                .is_some_and(crate::antigravity::protocol::McpCall::is_own);
            let own_read = own_mcp
                && mcp
                    .as_ref()
                    .is_some_and(|c| crate::mcp::read_only_tools().contains(&c.tool));
            let kept = subject.as_ref().is_some_and(|(tool, tool_input)| {
                self.antigravity.as_ref().is_some_and(|a| {
                    crate::thread_permissions::ANTIGRAVITY_RULES.allows(
                        &crate::util::locked(&a.granted),
                        &json!({ "tool_name": tool, "input": tool_input }),
                    )
                })
            });
            match (input.runtime_mode.as_str(), kind) {
                (_, "read" | "search" | "fetch") => Some("accept"),
                ("full-access", _) => Some("accept"),
                ("auto" | "auto-accept-edits", _) if own_mcp => Some("accept"),
                _ if own_read || kept => Some("accept"),
                ("auto-accept-edits", "edit" | "delete" | "move") => Some("accept"),
                _ => None,
            }
        } else {
            // t3code's ACP policy (`acpPermissionDisposition`), as each flavor adjusts it.
            (crate::acp_cli::flavor_disposition(self.cli, &input.runtime_mode, kind, &options)
                == crate::acp_cli::Disposition::Allow)
                .then_some("accept")
        };
        if let Some(decision) = decided {
            let outcome = permission_outcome(&options, decision);
            if self.antigravity.is_some() {
                state
                    .activity
                    .permission_answered(&item, outcome["outcome"]["outcome"] == "selected");
            }
            let _ = self.rpc.respond(rpc_id, outcome).await;
            return;
        }
        let request_kind = match kind {
            "execute" => ProviderRequestKind::Command,
            "edit" | "delete" | "move" => ProviderRequestKind::FileChange,
            "read" | "search" | "fetch" => ProviderRequestKind::FileRead,
            _ => ProviderRequestKind::Permission,
        };
        let prompt = call["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map_or_else(|| "Allow this?".to_owned(), str::to_owned);
        let native = format!("permission:{item}:{}", crate::util::new_uuid());
        let offered = match self.cli {
            _ if self.antigravity.is_some() => Some(crate::antigravity::acp::approval_options(
                params,
                subject.is_some(),
            )),
            Some(crate::acp_cli::Kind::Grok) => {
                Some(crate::acp_cli::grok::approval_options(params))
            }
            Some(crate::acp_cli::Kind::Kiro) => {
                Some(crate::acp_cli::kiro::approval_options(params))
            }
            _ => None,
        };
        let session_offered = offered.as_ref().is_none_or(|o| {
            o.iter()
                .any(|o| o.decision == domovoi_model::typed::ApprovalDecision::AcceptForSession)
        });
        let child = self
            .antigravity
            .is_some()
            .then(|| crate::antigravity::child_calls::child_of(&self.session_id, &item))
            .flatten()
            .map(str::to_owned);
        let reason = child.as_ref().map(|child| {
            match state
                .antigravity_children
                .get(child)
                .map_or("", |c| c.title.trim())
            {
                "" => "A subagent asks this.".to_owned(),
                title => format!("The subagent \u{201c}{title}\u{201d} asks this."),
            }
        });
        let rid = turn.open_approval(&native, &item, request_kind, &prompt, reason, offered);
        if let Some(child) = child {
            state.child_requests.insert(rid.clone(), child);
        }
        state
            .asked_kinds
            .insert(rid.clone(), (kind.to_owned(), session_offered, item));
        if let Some(subject) = subject {
            state.antigravity_asked.insert(rid.clone(), subject);
        }
        state.asked.insert(rid, (rpc_id, options));
    }
}
