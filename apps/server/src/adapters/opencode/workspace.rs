//! OpenCode v2 workspace and session operations outside ordinary prompts.
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "OpenCode's HTTP message and event formats"
)]

use super::{Control, End, OpenCodeServer, Turn, TurnEnd, Work, located};
use domovoi_model::typed::{
    ModelSelection, OpenCodeContext, OpenCodeContextBucket, OpenCodeContextEntry, OptionValue,
    ProviderOptionChoice, ProviderSessionStatus, ProviderThreadStatus, TurnItemStatus,
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NativeSession {
    pub id: String,
    #[serde(rename = "parentID")]
    pub parent_id: Option<String>,
    pub title: String,
    pub location: Location,
    pub time: SessionTime,
    pub agent: Option<String>,
    pub model: Option<NativeModel>,
    pub revert: Option<serde::de::IgnoredAny>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Location {
    pub directory: String,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct SessionTime {
    pub created: i64,
    pub updated: i64,
    pub busy: Option<i64>,
    pub idle: Option<i64>,
    pub archived: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct NativeModel {
    #[serde(rename = "providerID")]
    pub provider_id: String,
    pub id: String,
    pub variant: Option<String>,
}

impl NativeModel {
    pub fn slug(&self) -> String {
        format!("{}/{}", self.provider_id, self.id)
    }
}

pub(crate) fn selected_agent(selection: &ModelSelection) -> Option<&str> {
    selection
        .options
        .iter()
        .flatten()
        .find_map(|option| match &option.value {
            OptionValue::Choice(id) if option.id == "agent" && !id.is_empty() => Some(id.as_str()),
            _ => None,
        })
}

fn session_path(id: &str) -> String {
    format!("/api/session/{}", crate::util::encode_uri_component(id))
}

pub(crate) fn active_session(active: &Value, id: &str) -> bool {
    let data = active.get("data").unwrap_or(active);
    data.get(id).is_some()
        || data.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|entry| entry == id || entry["id"] == id || entry["sessionID"] == id)
        })
}

pub(crate) fn message_text(message: &Value) -> Option<(&'static str, String)> {
    let (role, text) = match message["type"].as_str()? {
        "user" => ("user", message["text"].as_str()?.to_owned()),
        "assistant" => {
            let text = message["content"]
                .as_array()?
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            ("assistant", text)
        }
        "compaction" if message["status"] == "completed" => {
            ("summary", message["summary"].as_str()?.to_owned())
        }
        _ => return None,
    };
    (!text.trim().is_empty()).then_some((role, text))
}

pub(crate) fn page_data(body: &mut Value) -> Result<Vec<Value>, String> {
    body.get_mut("data")
        .map(Value::take)
        .and_then(|data| match data {
            Value::Array(items) => Some(items),
            _ => None,
        })
        .ok_or_else(|| "OpenCode returned an invalid list.".to_owned())
}

impl OpenCodeServer {
    pub(super) async fn registered_agents(&self, cwd: &str) -> Result<Vec<Value>, String> {
        // Opening a location initializes its registry in the background. The
        // first response can be empty or contain only built-in agents.
        self.call_at(Method::GET, "/api/agent", &located(cwd), None)
            .await?;
        for delay in [500, 350, 750] {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let mut body = self
                .call_at(Method::GET, "/api/agent", &located(cwd), None)
                .await?;
            let agents = page_data(&mut body)?;
            if !agents.is_empty() {
                return Ok(agents);
            }
        }
        let mut body = self
            .call_at(Method::GET, "/api/agent", &located(cwd), None)
            .await?;
        page_data(&mut body)
    }

    pub(crate) async fn primary_agents(
        &self,
        cwd: &str,
    ) -> Result<Vec<ProviderOptionChoice>, String> {
        let mut agents = self
            .registered_agents(cwd)
            .await?
            .into_iter()
            .filter_map(|agent| {
                let id = agent["id"].as_str()?;
                if id.is_empty()
                    || id == "plan"
                    || agent["hidden"] == true
                    || agent["disabled"] == true
                    || !matches!(agent["mode"].as_str(), Some("primary" | "all"))
                {
                    return None;
                }
                Some(ProviderOptionChoice {
                    id: id.into(),
                    label: agent["name"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .unwrap_or(id)
                        .into(),
                    description: agent["description"].as_str().map(str::to_owned),
                    is_default: (id == "build").then_some(true),
                })
            })
            .collect::<Vec<_>>();
        agents.sort_by(|a, b| {
            (a.id != "build")
                .cmp(&(b.id != "build"))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(agents)
    }

    pub(super) async fn desired_agent<'a>(
        &self,
        cwd: &str,
        interaction: &str,
        selection: &'a ModelSelection,
    ) -> Result<&'a str, String> {
        if interaction == "plan" {
            return Ok("plan");
        }
        let Some(id) = selected_agent(selection).filter(|id| *id != "build") else {
            return Ok("build");
        };
        if self
            .primary_agents(cwd)
            .await?
            .iter()
            .any(|agent| agent.id == id)
        {
            return Ok(id);
        }
        Err(format!(
            "OpenCode agent '{id}' is unavailable here. Choose another OpenCode agent."
        ))
    }

    pub(crate) async fn terminal_sessions(
        &self,
        cutoff: i64,
        maximum: usize,
    ) -> Result<(Vec<NativeSession>, bool), String> {
        let mut cursor = None::<String>;
        let mut sessions = Vec::new();
        let mut read = 0;
        loop {
            let mut query = vec![("limit", "100"), ("parentID", "null")];
            if let Some(cursor) = &cursor {
                query.push(("cursor", cursor));
            } else {
                query.push(("order", "desc"));
            }
            let mut body = self
                .call_at(Method::GET, "/api/session", &query, None)
                .await?;
            let next = body["cursor"]["next"].as_str().map(str::to_owned);
            for entry in page_data(&mut body)? {
                if read == maximum {
                    return Ok((sessions, true));
                }
                read += 1;
                let Ok(session) = serde_json::from_value::<NativeSession>(entry) else {
                    continue;
                };
                if session.time.updated < cutoff {
                    return Ok((sessions, false));
                }
                if session.parent_id.is_none() && session.time.archived.is_none() {
                    sessions.push(session);
                }
            }
            if next.is_none() || next == cursor {
                return Ok((sessions, false));
            }
            cursor = next;
        }
    }

    pub(crate) async fn messages(
        &self,
        id: &str,
        cursor: Option<&str>,
        kind: Option<&str>,
    ) -> Result<(Vec<Value>, Option<String>), String> {
        let mut query = vec![("limit", "50")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        } else {
            query.push(("order", "desc"));
        }
        if let Some(kind) = kind {
            query.push(("type", kind));
        }
        let mut body = self
            .call_at(
                Method::GET,
                &format!("{}/message", session_path(id)),
                &query,
                None,
            )
            .await?;
        let next = body["cursor"]["next"].as_str().map(str::to_owned);
        Ok((page_data(&mut body)?, next))
    }

    pub(crate) async fn first_user_message(&self, id: &str) -> Result<Option<Value>, String> {
        let mut body = self
            .call_at(
                Method::GET,
                &format!("{}/message", session_path(id)),
                &[("type", "user"), ("order", "asc"), ("limit", "1")],
                None,
            )
            .await?;
        Ok(page_data(&mut body)?.into_iter().next())
    }

    async fn context_usage(&self, id: &str) -> Option<Value> {
        let usage_path = format!(
            "/api/experimental/session/{}/context/usage",
            crate::util::encode_uri_component(id)
        );
        self.call_at(
            Method::GET,
            &usage_path,
            &[("includeText", "false"), ("topItems", "1")],
            None,
        )
        .await
        .ok()?
        .get_mut("data")
        .map(Value::take)
    }

    pub(crate) async fn context_inspection(&self, id: &str) -> Result<OpenCodeContext, String> {
        let context_path = format!("{}/context", session_path(id));
        let (history, usage) = tokio::join!(
            self.call(Method::GET, &context_path, None),
            self.context_usage(id),
        );
        let entries = page_data(&mut history?)?;
        let usage_data = usage.as_ref();
        let buckets = usage_data
            .and_then(|data| data["buckets"].as_array())
            .map(|buckets| {
                buckets
                    .iter()
                    .filter_map(|bucket| {
                        Some(OpenCodeContextBucket {
                            id: bucket["id"].as_str()?.to_owned(),
                            tokens: bucket["tokens"].as_u64()?,
                        })
                    })
                    .collect()
            });
        let mut truncated = false;
        let mut entries = entries
            .iter()
            .rev()
            .filter_map(|entry| {
                let (role, text) = message_text(entry)?;
                let id = entry["id"].as_str()?.to_owned();
                let mut end = text.len().min(4096);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                truncated |= end != text.len();
                Some(OpenCodeContextEntry {
                    id,
                    role: role.to_owned(),
                    text: text[..end].to_owned(),
                })
            })
            .take(101)
            .collect::<Vec<_>>();
        if entries.len() > 100 {
            entries.pop();
            truncated = true;
        }
        entries.reverse();
        Ok(OpenCodeContext {
            used_tokens: usage_data.and_then(used_tokens),
            max_tokens: usage_data.and_then(|data| data["window"]["limit"].as_u64()),
            buckets,
            entries,
            truncated,
        })
    }

    pub(crate) async fn running_locally(&self, id: &str) -> bool {
        self.routes.lock().await.contains_key(id)
    }

    pub(super) async fn check_session(
        &self,
        id: &str,
        cwd: &str,
        compact: bool,
    ) -> Result<NativeSession, String> {
        let body = self
            .call(Method::GET, &session_path(id), None)
            .await
            .map_err(|error| {
                if error.starts_with("OpenCode answered 404 ") {
                    "The original OpenCode session was removed.".to_owned()
                } else {
                    error
                }
            })?;
        let session: NativeSession = serde_json::from_value(body["data"].clone())
            .map_err(|error| format!("Could not read the OpenCode session: {error}"))?;
        if session.time.archived.is_some() {
            return Err(
                "The OpenCode session is archived. Reopen it in OpenCode before continuing.".into(),
            );
        }
        let normalized = |path: &str| std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
        if normalized(&session.location.directory) != normalized(cwd) {
            return Err("The OpenCode session has moved to another working directory.".into());
        }
        if compact && session.revert.is_some() {
            return Err(
                "Finish or cancel the staged OpenCode revert before compacting context.".into(),
            );
        }
        let active = self.call(Method::GET, "/api/session/active", None).await?;
        if active_session(&active, id)
            || session
                .time
                .busy
                .is_some_and(|busy| busy > session.time.idle.unwrap_or(0))
        {
            return Err("The OpenCode session is busy. Wait for it to finish in OpenCode.".into());
        }
        Ok(session)
    }

    async fn compact_message(&self, session: &str, id: &str) -> Result<Value, String> {
        let message = self
            .call(
                Method::GET,
                &format!(
                    "{}/message/{}",
                    session_path(session),
                    crate::util::encode_uri_component(id)
                ),
                None,
            )
            .await?;
        Ok(message["data"].clone())
    }

    pub(super) async fn compact_turn(
        &self,
        mut turn: Turn,
        input: &super::super::TurnInput,
        mut controls: mpsc::UnboundedReceiver<Control>,
    ) -> Turn {
        let Some(session) = turn.native_thread_id() else {
            turn.complete(
                TurnEnd::Failed,
                Some("Send a message before compacting OpenCode context."),
            );
            return turn;
        };
        if let Err(error) = self.check_session(&session, &input.cwd, true).await {
            turn.complete(TurnEnd::Failed, Some(&error));
            return turn;
        }
        let (messages, _) = match self.messages(&session, None, Some("user")).await {
            Ok(page) => page,
            Err(error) => {
                turn.complete(TurnEnd::Failed, Some(&error));
                return turn;
            }
        };
        if messages.is_empty() {
            turn.complete(
                TurnEnd::Failed,
                Some("There is no OpenCode conversation to compact yet."),
            );
            return turn;
        }

        let attempt = turn
            .run
            .active_attempt_id
            .as_ref()
            .map_or(turn.run.id.as_str(), |attempt| attempt.as_str());
        // Early OpenCode v2 versions use the encoded path component as the
        // lookup key. Keep the durable ID URL-safe without path escaping.
        let id = format!(
            "msg_domovoi_compact_{}",
            crate::util::sha256_hex(format!("{session}:{attempt}").as_bytes())
        );
        let path = session_path(&session);
        #[expect(
            clippy::disallowed_methods,
            reason = "use the OpenCode SSE router shared with prompt turns"
        )]
        let (tx, mut events) = mpsc::unbounded_channel();
        let mine = tx.clone();
        self.routes.lock().await.insert(session.clone(), tx);
        turn.session(
            ProviderSessionStatus::Ready,
            &input.cwd,
            &input.model_selection.model,
            None,
        );
        turn.thread_status(ProviderThreadStatus::Active, Some(&session));
        let admitted = self
            .call(
                Method::POST,
                &format!("{path}/compact"),
                Some(json!({ "id": id, "delivery": "queue" })),
            )
            .await;
        let (end, error) = if let Err(error) = admitted
            && error.starts_with("OpenCode answered ")
            && !error.starts_with("OpenCode answered 409 ")
        {
            (
                TurnEnd::Failed,
                Some(format!("OpenCode refused compaction: {error}")),
            )
        } else {
            turn.turn_started(&id);
            turn.item(
                &id,
                Work::Compaction {
                    before_token_count: None,
                    after_token_count: None,
                    summary: None,
                },
                TurnItemStatus::Running,
            );
            self.await_compaction(&session, &id, &mut events, &mut controls)
                .await
        };
        self.routes
            .lock()
            .await
            .retain(|_, tx| !tx.same_channel(&mine));
        if end == TurnEnd::Completed
            && let Ok(Some(usage)) =
                tokio::time::timeout(Duration::from_secs(2), self.context_usage(&session)).await
            && let Some(used) = used_tokens(&usage)
        {
            turn.context_occupancy(used, usage["window"]["limit"].as_u64());
        }
        let status = match end {
            TurnEnd::Completed => TurnItemStatus::Completed,
            TurnEnd::Interrupted => TurnItemStatus::Interrupted,
            _ => TurnItemStatus::Failed,
        };
        turn.item(
            &id,
            Work::Compaction {
                before_token_count: None,
                after_token_count: None,
                summary: None,
            },
            status,
        );
        turn.complete(end, error.as_deref());
        turn
    }

    async fn await_compaction(
        &self,
        session: &str,
        id: &str,
        events: &mut mpsc::UnboundedReceiver<Value>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
    ) -> End {
        let path = session_path(session);
        let mut poll = tokio::time::interval(Duration::from_secs(2));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        let mut interrupted = false;
        loop {
            tokio::select! {
                Some(control) = controls.recv() => match control {
                    Control::Interrupt => {
                        interrupted = true;
                        let _ = self.call(Method::POST, &format!("{path}/interrupt"), None).await;
                    }
                    Control::Steer { reply, .. } => {
                        let _ = reply.send(Err("Wait for OpenCode to finish compacting context.".into()));
                    }
                    Control::StopSubagent { reply, .. } => {
                        let _ = reply.send(Err("OpenCode is compacting context.".into()));
                    }
                    _ => {}
                },
                Some(event) = events.recv() => match event["type"].as_str() {
                    Some("domovoi.server.exited") => return (TurnEnd::Failed, Some("OpenCode exited while compacting. Check the session before retrying.".into())),
                    Some("session.execution.interrupted") if interrupted => return (TurnEnd::Interrupted, None),
                    Some("session.compaction.ended" | "session.compaction.failed" | "session.execution.succeeded" | "domovoi.stream.reconnected") => poll.reset_immediately(),
                    _ => {}
                },
                _ = poll.tick() => {
                    if let Ok(message) = self.compact_message(session, id).await
                        && message["type"] == "compaction"
                    {
                        match message["status"].as_str() {
                            Some("completed") => return (TurnEnd::Completed, None),
                            Some("failed") if interrupted => return (TurnEnd::Interrupted, None),
                            Some("failed") => return (TurnEnd::Failed, Some(super::readable_error(&message["error"]))),
                            _ => {}
                        }
                    }
                    if interrupted {
                        let active = self.call(Method::GET, "/api/session/active", None).await;
                        if active.is_ok_and(|active| !active_session(&active, session)) {
                            return (TurnEnd::Interrupted, None);
                        }
                    }
                }
                () = tokio::time::sleep_until(deadline) => return (TurnEnd::Failed, Some("OpenCode did not confirm the compaction result. Check the session before retrying.".into())),
            }
        }
    }
}

fn used_tokens(data: &Value) -> Option<u64> {
    data["window"]["measured"]
        .as_u64()
        .or_else(|| data["estimatedTotal"].as_u64())
}
