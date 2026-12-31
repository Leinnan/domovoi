//! The model, mode and options a session runs with.

use super::*;

impl AcpSession {
    /// The thread's runtime or interaction mode changed (even mid-run): its
    /// Claude takes the mode both make now. If it refuses, the next turn
    /// starts a fresh process in it.
    pub async fn set_thread_mode(&self, interaction_mode: &str, runtime_mode: &str) {
        if self.claude.is_some()
            && self
                .set_claude_mode(super::super::claude::thread_mode(
                    interaction_mode,
                    runtime_mode,
                ))
                .await
                .is_err()
        {
            self.broken.store(true, Ordering::SeqCst);
        }
    }

    /// Puts Claude's session in `mode` (one of its permission modes).
    pub(super) async fn set_claude_mode(&self, mode: &str) -> Result<(), String> {
        if self.claude_mode() == mode {
            return Ok(());
        }
        if mode == CLAUDE_AUTO {
            return self.set_claude_auto().await;
        }
        self.rpc
            .request(
                "session/set_mode",
                json!({ "sessionId": self.session_id, "modeId": mode }),
            )
            .await
            .map_err(|e| {
                format!(
                    "Claude Code did not take the mode {mode}: {}",
                    crate::claude_acp::classify(&e).1
                )
            })?;
        self.claude_in_mode(mode);
        Ok(())
    }

    /// The mode Claude's session is in, as last reported or set.
    pub(super) fn claude_mode(&self) -> String {
        crate::util::locked(&self.session)["modes"]["currentModeId"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub(super) fn claude_in_mode(&self, mode: &str) {
        crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(mode);
    }

    /// Claude's own Auto mode, where the session has it. Settings can turn it
    /// off and some models lack it; the adapter then takes another mode by
    /// itself, so what it is in is read back (as a config option, the mode's
    /// answer says so). A session without it asks, and the turn says why.
    pub(super) async fn set_claude_auto(&self) -> Result<(), String> {
        let offered = crate::util::locked(&self.session)["modes"]["availableModes"]
            .as_array()
            .is_some_and(|modes| modes.iter().any(|m| m["id"] == CLAUDE_AUTO));
        if offered {
            match self.set_option(MODE_OPTION, CLAUDE_AUTO).await {
                Ok(()) => {
                    let now = self
                        .config_option(MODE_OPTION)
                        .and_then(|o| o["currentValue"].as_str().map(str::to_owned));
                    if let Some(now) = now {
                        self.claude_in_mode(&now);
                    }
                }
                Err(e) => tracing::info!("Claude Code did not take Auto mode: {e}"),
            }
        }
        if self.claude_mode() == CLAUDE_AUTO {
            return Ok(());
        }
        if let Some(c) = &self.claude {
            crate::util::locked(&c.notes).say(AUTO_UNAVAILABLE.to_owned());
        }
        Box::pin(self.set_claude_mode(CLAUDE_ASKS)).await
    }

    /// A Claude turn's mode, model and options, set on the session before
    /// its prompt: a session opens in Claude Code's own default mode, not the thread's.
    pub(super) async fn apply_claude_selection(
        &self,
        c: &Claude,
        input: &TurnInput,
    ) -> Result<(), String> {
        let selection = &input.model_selection;
        let mode = super::super::claude::mode_for(input);
        let model = selection.model.trim();
        let wanted = super::super::claude::model_id(selection);
        let switches = !model.is_empty()
            && model != "default"
            && crate::util::locked(&c.model).as_deref() != Some(wanted.as_str());
        // Whether there is an Auto mode is the model's to say, so that one is
        // set after it (and not left on under a model that may lack it).
        if mode != CLAUDE_AUTO {
            self.set_claude_mode(mode).await?;
        } else if switches && self.claude_mode() == CLAUDE_AUTO {
            self.set_claude_mode(CLAUDE_ASKS).await?;
        }
        if switches {
            // Claude Code takes a model's full id, and names it by its alias when it has one.
            let mut set = self.set_option(MODEL_OPTION, &wanted).await;
            if set.is_err() && wanted != model {
                // Not every account may use the larger context window.
                set = self.set_option(MODEL_OPTION, model).await;
                if set.is_ok() {
                    crate::util::locked(&c.notes).say(format!(
                        "Claude Code did not take {model} with a 1M context window, so it runs with its usual one."
                    ));
                }
            }
            set.map_err(|e| format!("Claude Code did not take the model \"{model}\": {e}"))?;
            *crate::util::locked(&c.model) = Some(wanted);
        }
        if mode == CLAUDE_AUTO {
            self.set_claude_mode(CLAUDE_AUTO).await?;
        }
        // The model's options, where the session offers them for this model.
        for option in selection.options.iter().flatten() {
            let (id, value) = match (option.id.as_str(), &option.value) {
                // Ultrathink is asked for in the message (`prompt`), at the model's own effort.
                ("effort" | "reasoningEffort", OptionValue::Choice(level))
                    if level == super::super::claude::ULTRATHINK =>
                {
                    ("effort", "default".to_owned())
                }
                ("effort" | "reasoningEffort", OptionValue::Choice(level)) => {
                    ("effort", level.clone())
                }
                ("fastMode", OptionValue::Switch(on)) => {
                    ("fast", if *on { "on" } else { "off" }.to_owned())
                }
                ("ultracode", OptionValue::Switch(on)) => {
                    ("ultracode", if *on { "on" } else { "off" }.to_owned())
                }
                _ => continue,
            };
            let refused = match self.write_option(id, &value, true).await {
                Ok(_) => self
                    .config_option(id)
                    .is_none_or(|o| o["currentValue"] != value.as_str()),
                Err(e) => {
                    tracing::warn!(option = %option.id, "Claude Code did not take a model option: {e}");
                    true
                }
            };
            // Said for what the picker offers for this model: a choice kept
            // from another model is only passed over.
            if refused
                && !matches!(value.as_str(), "off" | "default")
                && let Some(label) = super::super::claude::offered_option(model, &option.id)
            {
                crate::util::locked(&c.notes).say(format!(
                    "Claude Code does not offer \"{label}: {value}\" for {model} here, so this session runs without it."
                ));
            }
        }
        Ok(())
    }

    /// The model, its options and the mode an Antigravity turn wants (t3code
    /// `applyAntigravityAcpModelSelection`, the ACP adapter's option
    /// selections and `antigravityCliSessionMode`).
    pub(super) async fn apply_antigravity_selection(
        &self,
        input: &TurnInput,
    ) -> Result<(), String> {
        use crate::antigravity::acp::{self as aga, ModelChoice};
        let options = || crate::util::locked(&self.session)["configOptions"].clone();
        let current = options();
        let model_id = aga::model_option(&current)
            .and_then(|o| o["id"].as_str())
            .map(str::to_owned);
        match aga::choose_model(
            &current,
            input.model_selection.model.as_str(),
            Some(crate::antigravity::DEFAULT_CHAT_MODEL),
        ) {
            ModelChoice::Keep => {}
            ModelChoice::Set(model) | ModelChoice::SetUnlisted(model) => match &model_id {
                Some(id) => self
                    .set_option(id, &model)
                    .await
                    .map_err(|e| format!("The agent did not accept the model \"{model}\": {e}"))?,
                None => {
                    self.rpc
                        .request(
                            "session/set_model",
                            json!({ "sessionId": self.session_id, "modelId": model }),
                        )
                        .await
                        .map_err(|e| {
                            format!(
                                "The agent did not accept the model \"{model}\": {}",
                                crate::antigravity::launch::explain(&e)
                            )
                        })?;
                }
            },
            ModelChoice::Unavailable(message) => return Err(message),
        }
        for selection in input.model_selection.options.iter().flatten() {
            let OptionValue::Choice(value) = &selection.value else {
                continue;
            };
            let now = options();
            let is_mode = now.as_array().is_some_and(|o| {
                o.iter()
                    .any(|o| o["id"] == selection.id.as_str() && o["category"] == "mode")
            });
            if is_mode {
                continue;
            }
            if let Some(value) = aga::option_value(&now, &selection.id, value).map(str::to_owned)
                && let Err(e) = self.set_option(&selection.id, &value).await
            {
                tracing::warn!(option = %selection.id, "Antigravity did not take a model option: {e}");
            }
        }
        let now = options();
        let mode_option = now
            .as_array()
            .and_then(|o| {
                o.iter()
                    .find(|o| o["category"] == "mode" && o["type"] == "select")
            })
            .cloned();
        if let Some(mode) = mode_option {
            let want = aga::resolved_mode_for_option_with(
                &mode,
                &input.runtime_mode,
                &input.interaction_mode,
            );
            if mode["currentValue"] != want
                && let Some(id) = mode["id"].as_str()
            {
                self.set_option(id, want)
                    .await
                    .map_err(|e| format!("Antigravity did not take its session mode: {e}"))?;
            }
        } else {
            let session = crate::util::locked(&self.session).clone();
            let want = aga::resolved_mode_for_session_with(
                &session,
                &input.runtime_mode,
                &input.interaction_mode,
            );
            let offered = session["modes"]["availableModes"]
                .as_array()
                .is_some_and(|m| m.iter().any(|m| m["id"] == want));
            if offered
                && session["modes"]["currentModeId"] != want
                && self
                    .rpc
                    .request(
                        "session/set_mode",
                        json!({ "sessionId": self.session_id, "modeId": want }),
                    )
                    .await
                    .is_ok()
            {
                crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(want);
            }
        }
        Ok(())
    }

    /// `session/set_config_option`; the session's options as the agent answers them.
    pub(super) async fn set_option(&self, id: &str, value: &str) -> Result<(), String> {
        let answer = self
            .rpc
            .request(
                "session/set_config_option",
                json!({ "sessionId": self.session_id, "configId": id, "value": value }),
            )
            .await
            .map_err(|e| crate::antigravity::launch::explain(&e))?;
        let options = {
            let mut session = crate::util::locked(&self.session);
            if let Some(o) = answer["configOptions"].as_array() {
                session["configOptions"] = Value::Array(o.clone());
            } else if let Some(list) = session["configOptions"].as_array_mut()
                && let Some(option) = list.iter_mut().find(|o| o["id"] == id)
            {
                option["currentValue"] = json!(value);
            }
            session["configOptions"].clone()
        };
        if self.antigravity.is_some() {
            crate::antigravity::config_options_changed(&self.instance, &options);
        }
        Ok(())
    }

    /// The model and mode the turn wants, set on the session.
    pub(super) async fn apply_selection(&self, input: &TurnInput) -> Result<(), String> {
        if self.antigravity.is_some() {
            return self.apply_antigravity_selection(input).await;
        }
        if let Some(claude) = &self.claude {
            return self.apply_claude_selection(claude, input).await;
        }
        if let Some(kind) = self.cli {
            return self.apply_cli_selection(kind, input).await;
        }
        let session = crate::util::locked(&self.session).clone();
        let model = input.model_selection.model.as_str();
        if !model.is_empty() && model != "default" {
            let option = session["configOptions"].as_array().and_then(|o| {
                o.iter()
                    .find(|o| o["category"] == "model" && o["type"] == "select")
                    .cloned()
            });
            if let Some(option) = option {
                if option["currentValue"] != model {
                    let _ = self.rpc.request("session/set_config_option", json!({ "sessionId": self.session_id, "configId": option["id"], "value": model })).await;
                }
            } else if session["models"]["currentModelId"] != model {
                let _ = self
                    .rpc
                    .request(
                        "session/set_model",
                        json!({ "sessionId": self.session_id, "modelId": model }),
                    )
                    .await;
            }
        }
        let modes = session["modes"]["availableModes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let current = session["modes"]["currentModeId"]
            .as_str()
            .map(str::to_owned);
        if input.interaction_mode == "plan" {
            let plan = modes
                .iter()
                .filter_map(|m| m["id"].as_str())
                .find(|id| id.ends_with("plan") || id.ends_with("architect"))
                .map(str::to_owned);
            if let Some(plan) = plan.filter(|p| Some(p) != current.as_ref()) {
                if self
                    .rpc
                    .request(
                        "session/set_mode",
                        json!({ "sessionId": self.session_id, "modeId": plan }),
                    )
                    .await
                    .is_ok()
                {
                    *crate::util::locked(&self.mode_before_plan) = current;
                    crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(plan);
                }
            }
        } else {
            let before = crate::util::locked(&self.mode_before_plan).take();
            let Some(before) = before else { return Ok(()) };
            if self
                .rpc
                .request(
                    "session/set_mode",
                    json!({ "sessionId": self.session_id, "modeId": before }),
                )
                .await
                .is_ok()
            {
                crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(before);
            }
        }
        Ok(())
    }

    /// A select config option of the session, by id.
    pub(super) fn config_option(&self, id: &str) -> Option<Value> {
        crate::util::locked(&self.session)["configOptions"]
            .as_array()?
            .iter()
            .find(|o| o["id"] == id && o["type"] == "select")
            .cloned()
    }

    /// Writes a select config option unless it holds `value` already; one
    /// the session doesn't list is skipped (with `listed_only`).
    pub(super) async fn write_option(
        &self,
        id: &str,
        value: &str,
        listed_only: bool,
    ) -> Result<bool, String> {
        let option = self.config_option(id);
        if option.as_ref().is_some_and(|o| o["currentValue"] == value) {
            return Ok(false);
        }
        if listed_only
            && !option
                .as_ref()
                .is_some_and(|o| select_values(o).iter().any(|v| v == value))
        {
            return Ok(false);
        }
        self.set_option(id, value).await.map(|()| true)
    }

    /// A Grok, Kiro or fx turn's model, its options and the session's mode
    /// (each flavor's `applyModelSelection`, then the options it leaves to
    /// the shared loop).
    pub(super) async fn apply_cli_selection(
        &self,
        kind: crate::acp_cli::Kind,
        input: &TurnInput,
    ) -> Result<(), String> {
        use crate::acp_cli::{Kind, fx, grok, kiro};
        let model = input.model_selection.model.as_str();
        let owned: &[&str] = match kind {
            Kind::Grok => &["reasoningEffort"],
            Kind::Kiro => &["reasoningEffort", kiro::AGENT],
            Kind::Fx => &[fx::MODE],
        };
        match kind {
            Kind::Grok => {
                let effort = choice(input, "reasoningEffort");
                let session = crate::util::locked(&self.session).clone();
                if self.init["protocolVersion"]
                    .as_u64()
                    .unwrap_or(PROTOCOL_VERSION)
                    <= 1
                {
                    // Protocol 1: the level goes as `session/set_model` metadata.
                    let mut sent = grok::set_model_params(
                        &self.session_id,
                        &session,
                        model,
                        effort.as_deref(),
                    );
                    if let Some(params) = sent.clone()
                        && let Err(e) = self.rpc.request("session/set_model", params.clone()).await
                    {
                        if params.get("_meta").is_none() {
                            return Err(format!("Grok did not accept the model: {e}"));
                        }
                        tracing::warn!("Grok skipped the requested reasoning effort: {e}");
                        sent = grok::set_model_params(&self.session_id, &session, model, None);
                        if let Some(params) = &sent {
                            self.rpc
                                .request("session/set_model", params.clone())
                                .await
                                .map_err(|e| format!("Grok did not accept the model: {e}"))?;
                        }
                    }
                    if let Some(params) = sent {
                        let mut session = crate::util::locked(&self.session);
                        session["models"]["currentModelId"] = params["modelId"].clone();
                        if let Some(e) = params["_meta"]["reasoningEffort"].as_str()
                            && let Some(m) = session["models"]["availableModels"]
                                .as_array_mut()
                                .and_then(|a| {
                                    a.iter_mut().find(|m| m["modelId"] == params["modelId"])
                                })
                        {
                            m["_meta"]["reasoningEffort"] = json!(e);
                        }
                    }
                } else {
                    let wanted = Some(grok::model_id(model)).filter(|m| *m != grok::DEFAULT_MODEL);
                    let current = crate::util::locked(&self.session)["configOptions"]
                        .as_array()
                        .and_then(|o| o.iter().find(|o| o["category"] == "model").cloned());
                    if let Some(m) =
                        wanted.filter(|m| current.as_ref().is_none_or(|c| c["currentValue"] != *m))
                    {
                        self.rpc
                            .request(
                                "session/set_model",
                                json!({ "sessionId": self.session_id, "modelId": m }),
                            )
                            .await
                            .map_err(|e| format!("Grok did not accept the model: {e}"))?;
                    }
                    let level = crate::util::locked(&self.session)["configOptions"]
                        .as_array()
                        .and_then(|o| {
                            o.iter()
                                .find(|o| o["category"] == "thought_level" && o["type"] == "select")
                                .cloned()
                        });
                    if let (Some(e), Some(level)) = (effort, level)
                        && let Some(id) = level["id"].as_str()
                        && let Err(e) = self.write_option(id, &e, true).await
                    {
                        tracing::warn!("Grok skipped the requested reasoning effort: {e}");
                    }
                }
            }
            Kind::Kiro => {
                // The agent first: switching applies the agent's own model.
                let mut switched = false;
                if let Some(agent) = choice(input, kiro::AGENT)
                    && let Some(option) = self.config_option(kiro::AGENT)
                    && option["currentValue"] != agent.as_str()
                {
                    if select_values(&option).contains(&agent) {
                        self.set_option(kiro::AGENT, &agent).await.map_err(|e| {
                            format!("Kiro did not switch to the agent \"{agent}\": {e}")
                        })?;
                        switched = true;
                    } else {
                        tracing::warn!("Kiro does not list the thread's agent");
                    }
                }
                let option = crate::util::locked(&self.session)["configOptions"]
                    .as_array()
                    .and_then(|o| {
                        o.iter()
                            .find(|o| o["id"] == kiro::MODEL || o["category"] == "model")
                            .cloned()
                    });
                let is_select = option.as_ref().is_some_and(|o| o["type"] == "select");
                let current = option
                    .as_ref()
                    .filter(|_| is_select)
                    .and_then(|o| o["currentValue"].as_str())
                    .map(str::to_owned);
                let selected = model.trim();
                let is_default = selected.is_empty() || selected == kiro::DEFAULT_MODEL;
                // A new session runs Kiro's default already, unless an agent switch moved it.
                if !(is_default && !is_select && !switched) {
                    let requested = if is_default {
                        kiro::default_model_id(&self.instance)
                    } else {
                        selected.to_owned()
                    };
                    if Some(&requested) != current.as_ref() {
                        let id = option
                            .as_ref()
                            .and_then(|o| o["id"].as_str())
                            .unwrap_or(kiro::MODEL)
                            .to_owned();
                        self.set_option(&id, &requested).await.map_err(|e| {
                            format!("Kiro did not accept the model \"{requested}\": {e}")
                        })?;
                    }
                }
                if let Some(effort) = choice(input, "reasoningEffort")
                    && let Err(e) = self.write_option(kiro::EFFORT, &effort, true).await
                {
                    tracing::warn!("Kiro rejected the reasoning effort {effort}: {e}");
                }
                self.write_option(
                    kiro::AUTOPILOT,
                    kiro::autopilot_value(&input.runtime_mode),
                    true,
                )
                .await
                .map_err(|e| format!("Kiro did not take its autopilot setting: {e}"))?;
            }
            Kind::Fx => {
                self.apply_fx_mode(&input.runtime_mode).await?;
                self.apply_fx_model(input).await?;
                if choice(input, fx::EFFORT).is_none() {
                    // A thread without an effort starts at medium.
                    self.write_option(fx::EFFORT, fx::DEFAULT_EFFORT, true)
                        .await
                        .map_err(|e| format!("fx did not take its effort: {e}"))?;
                }
            }
        }
        // The thread's other options, where the session has an option of that id.
        for selection in input.model_selection.options.iter().flatten() {
            let OptionValue::Choice(value) = &selection.value else {
                continue;
            };
            if owned.contains(&selection.id.as_str()) {
                continue;
            }
            if let Err(e) = self.write_option(&selection.id, value, true).await {
                tracing::warn!(option = %selection.id, "the agent did not take a model option: {e}");
            }
        }
        Ok(())
    }

    /// fx's session mode for the runtime mode:
    /// the first write after a session opens always goes out.
    pub(super) async fn apply_fx_mode(&self, runtime_mode: &str) -> Result<(), String> {
        use crate::acp_cli::fx;
        let (advertised, current) = {
            let session = crate::util::locked(&self.session);
            let ids: Vec<String> = session["modes"]["availableModes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect();
            (
                ids,
                session["modes"]["currentModeId"]
                    .as_str()
                    .map(str::to_owned),
            )
        };
        let requested = fx::session_mode(runtime_mode);
        let listed: Vec<&str> = advertised.iter().map(String::as_str).collect();
        let Some(target) = fx::mode_id(requested, &listed) else {
            let shown = if listed.is_empty() {
                "no modes".to_owned()
            } else {
                listed.join(", ")
            };
            return Err(format!(
                "fx cannot run in mode \"{requested}\"; it advertises {shown}."
            ));
        };
        let unwritten = self.mode_unwritten.load(Ordering::SeqCst);
        if current.as_deref() != Some(target) {
            self.rpc
                .request(
                    "session/set_mode",
                    json!({ "sessionId": self.session_id, "modeId": target }),
                )
                .await
                .map_err(|e| format!("fx did not take its mode: {e}"))?;
            crate::util::locked(&self.session)["modes"]["currentModeId"] = json!(target);
        } else if unwritten {
            self.rpc
                .request(
                    "session/set_config_option",
                    json!({ "sessionId": self.session_id, "configId": fx::MODE, "value": target }),
                )
                .await
                .map_err(|e| format!("fx did not take its mode: {e}"))?;
        }
        self.mode_unwritten.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// fx's backend and model: the backend
    /// first, as its models change with it; put back if the model fails.
    pub(super) async fn apply_fx_model(&self, input: &TurnInput) -> Result<(), String> {
        use crate::acp_cli::fx;
        let backend = self.config_option(fx::PROVIDER);
        let backends = backend.as_ref().map(select_values).unwrap_or_default();
        let original_backend = backend
            .as_ref()
            .and_then(|b| b["currentValue"].as_str())
            .map(str::to_owned);
        let original_model = self
            .config_option(fx::MODEL)
            .and_then(|m| m["currentValue"].as_str().map(str::to_owned));
        let requested = input.model_selection.model.trim();
        let is_default = requested.is_empty() || requested == fx::DEFAULT_MODEL;
        let target: Option<(Option<String>, String)> = if is_default {
            let config = crate::acp_cli::config(&self.instance);
            match crate::acp_cli::resolve(crate::acp_cli::Kind::Fx, &config) {
                Ok(exe) => fx::default_choice(&exe, &config, std::path::Path::new(&self.cwd()))
                    .await
                    .map(|(b, m)| (Some(b), m)),
                Err(_) => None,
            }
        } else {
            let listed: Vec<&str> = backends.iter().map(String::as_str).collect();
            let (b, m) = fx::parse_slug(requested, &listed);
            Some((b.map(str::to_owned), m.to_owned()))
        };
        let Some((target_backend, target_model)) = target else {
            return Ok(());
        };
        let can_select = target_backend.as_ref().is_none_or(|b| {
            backend.is_some() && (original_backend.as_ref() == Some(b) || backends.contains(b))
        });
        let changing = can_select
            && backend.is_some()
            && target_backend
                .as_ref()
                .is_some_and(|b| original_backend.as_ref() != Some(b));
        let result = async {
            if changing && let Some(b) = &target_backend {
                self.set_option(fx::PROVIDER, b).await?;
            }
            let model_option = self.config_option(fx::MODEL);
            let current = model_option
                .as_ref()
                .and_then(|m| m["currentValue"].as_str())
                .map(str::to_owned);
            if current.as_ref() == Some(&target_model) || (is_default && !can_select) {
                return Ok(());
            }
            if is_default
                && !model_option
                    .as_ref()
                    .is_some_and(|m| select_values(m).contains(&target_model))
            {
                return Err(
                    "The default fx model is unavailable on its configured backend.".to_owned(),
                );
            }
            self.set_option(fx::MODEL, &target_model).await
        }
        .await;
        if result.is_err()
            && changing
            && let Some(b) = &original_backend
        {
            let _ = self.set_option(fx::PROVIDER, b).await;
            if let Some(m) = &original_model
                && self
                    .config_option(fx::MODEL)
                    .is_some_and(|o| o["currentValue"] != m.as_str())
            {
                let _ = self.set_option(fx::MODEL, m).await;
            }
        }
        result.map_err(|e| format!("fx did not take the model \"{requested}\": {e}"))
    }
}
