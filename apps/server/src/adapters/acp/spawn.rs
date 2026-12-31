//! Starting an agent process and its session.

use super::*;

impl AcpSession {
    /// `head`: where the thread's conversation was cut back to since its
    /// last turn (a rollback), for an agent that can open its session there.
    pub async fn start(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        head: Option<String>,
        log_dir: std::path::PathBuf,
        attachments: &std::path::Path,
    ) -> Result<Arc<Self>, String> {
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if crate::antigravity::is_instance(&instance) {
            return Self::start_antigravity(
                input,
                driver,
                native_session,
                head,
                log_dir,
                attachments,
            )
            .await;
        }
        if crate::claude_acp::runs(&instance) {
            return Self::start_claude(input, driver, native_session, head, log_dir).await;
        }
        let cli = crate::acp_cli::kind_of(&instance);
        let devin = cli.is_none() && is_devin(&instance);
        let (mut spawn, init_params, configured, instance_env) = match cli {
            Some(kind) => {
                let config = crate::acp_cli::config(&instance);
                let exe = crate::acp_cli::resolve(kind, &config)?;
                (
                    kind.spawn(&exe, &config, Some(&input.runtime_mode)),
                    kind.initialize_params("domovoi"),
                    kind.auth_method(&config),
                    config.env,
                )
            }
            None => {
                let spawn = spawn_for(&instance)?;
                let env = spawn.env.clone();
                (
                    spawn,
                    registry_initialize_params(devin),
                    auth_method(&instance),
                    env,
                )
            }
        };
        spawn
            .env
            .extend(crate::terminal::thread_env(&input.thread_id));
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "acp-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let args: Vec<&str> = spawn.args.iter().map(String::as_str).collect();
        let (rpc, mut events) = RpcClient::spawn_with(
            &spawn.program,
            &args,
            Some(&input.cwd),
            &spawn.env,
            true,
            log,
        )
        .map_err(|e| format!("could not start the ACP agent: {e}"))?;
        let init = rpc
            .request("initialize", init_params)
            .await
            .map_err(|e| format!("The ACP agent did not initialize: {e}"))?;
        let caps = init["agentCapabilities"].clone();
        let (servers, mut problems) = mcp_servers(input, &caps);
        problems.extend(skills_stay(input));
        let meta = cli.and_then(crate::acp_cli::Kind::session_meta);
        let with_meta = |mut params: Value| {
            if let Some(m) = &meta {
                params["_meta"] = m.clone();
            }
            params
        };
        let open = |method: &'static str, params: Value| {
            let rpc = rpc.clone();
            async move { rpc.request(method, params).await }
        };
        let (session_id, session) = 'open: {
            if let Some(id) = native_session.filter(|id| !id.starts_with("pending:")) {
                let params =
                    with_meta(json!({ "sessionId": id, "cwd": input.cwd, "mcpServers": servers }));
                let method = if caps["loadSession"] == true {
                    Some("session/load")
                } else if !caps["sessionCapabilities"]["resume"].is_null() {
                    Some("session/resume")
                } else {
                    None
                };
                if let Some(method) = method {
                    let answer =
                        if cli == Some(crate::acp_cli::Kind::Grok) && method == "session/load" {
                            replay_settled(open(method, params), &mut events).await
                        } else {
                            open(method, params).await
                        };
                    if let Ok(answer) = answer {
                        break 'open (id, answer);
                    }
                }
            }
            let params = with_meta(json!({ "cwd": input.cwd, "mcpServers": servers }));
            let answer = match open("session/new", params.clone()).await {
                Ok(a) => a,
                Err(e) if auth_required(&e) => {
                    // A CLI's own method goes even when the agent doesn't list it.
                    let method = pick_auth(&init["authMethods"], configured.as_deref())
                        .or_else(|| configured.clone().filter(|_| cli.is_some()))
                        .ok_or("The ACP agent needs signing in, and offers no way Domovoi can do it here.")?;
                    rpc.request("authenticate", json!({ "methodId": method }))
                        .await
                        .map_err(|e| format!("The ACP agent did not sign in: {e}"))?;
                    open("session/new", params)
                        .await
                        .map_err(|e| format!("The ACP agent started no session: {e}"))?
                }
                Err(e) => return Err(format!("The ACP agent started no session: {e}")),
            };
            let id = answer["sessionId"]
                .as_str()
                .ok_or("The ACP agent's session has no id.")?
                .to_owned();
            (id, answer)
        };
        // A loaded session replays its history first: not the next turn's.
        while events.try_recv().is_ok() {}
        let terminals = devin.then(|| {
            super::super::acp_terminals::Terminals::new(
                std::path::Path::new(&input.cwd),
                instance_env,
                true,
            )
        });
        let cli_config = cli.map(|_| crate::acp_cli::config(&instance));
        Ok(Arc::new(AcpSession {
            idle: Default::default(),
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: std::sync::RwLock::new(input.cwd.clone()),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps: caps["promptCapabilities"].clone(),
            appends_system_prompt: false,
            broken: AtomicBool::new(false),
            instructed: AtomicBool::new(false),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: None,
            cli,
            init,
            terminals,
            grants: Default::default(),
            url_auth: cli.is_none(),
            mode_unwritten: AtomicBool::new(true),
            kiro: Default::default(),
            cli_config,
            claude: None,
        }))
    }

    /// Claude Code through its adapter: started with the launch the turn's
    /// work is allowed ([`crate::claude_acp::launch`]), then the thread's
    /// session resumed (never loaded: that replays it), a copy of it up to
    /// where the conversation was cut back to (`head`), a copy of another
    /// conversation (a fork), or a new one. Claude Code's own system prompt
    /// stays, with Domovoi's instructions added to it.
    pub(super) async fn start_claude(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        head: Option<String>,
        log_dir: std::path::PathBuf,
    ) -> Result<Arc<Self>, String> {
        use crate::claude_acp as ca;
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if ca::install::executable().is_err() {
            return Err(ca::install::start_for_turn());
        }
        let launch = ca::launch_for(
            &input.model_backend,
            &instance,
            ca::guarded(input.on_plan()),
            input.claude_artifacts,
        )?;
        let lease = ca::install::acquire(std::path::Path::new(&launch.program));
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "acp-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let mut options = launch.options();
        options
            .env
            .extend(crate::terminal::thread_env(&input.thread_id));
        // The account's limits, which the adapter reads as they move. A model
        // service's are not the account's.
        let native = crate::model_services::claude::service_of(&input.model_backend).is_none();
        if native {
            let instance = instance.clone();
            options.notified = Some(Box::new(move |method, params| {
                let quota = method == "quota/status_update";
                if quota {
                    crate::usage_limits::merge(
                        &instance,
                        crate::usage_limits::claude_quota_windows(params),
                    );
                }
                quota
            }));
        }
        let args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
        // The session is told its folder. What the adapter runs outside of
        // one (who is signed in) has no business in a stranger's.
        let started_in = if input.untrusted_folder {
            log_dir.to_string_lossy().into_owned()
        } else {
            input.cwd.clone()
        };
        let (rpc, mut events) =
            RpcClient::spawn_opts(&launch.program, &args, Some(&started_in), options, log)
                .map_err(|e| format!("Claude's runtime did not start: {e}"))?;
        // A session that did not open leaves no process: closed, as one that ran is.
        let failed = |rpc: Arc<RpcClient>, message: String| async move {
            rpc.close(ca::CLOSE_GRACE).await;
            Err::<Arc<Self>, String>(message)
        };
        let service = crate::model_services::claude::direct_api_label(&input.model_backend);
        let refused = |e: &crate::jsonrpc::RpcError| {
            let (refusal, said) = ca::classify_for(service.as_deref(), e);
            if matches!(
                refusal,
                Some(ca::Refusal::Subscription | ca::Refusal::SignedOut)
            ) {
                // The provider list asks again who is signed in.
                ca::account::forget(&instance);
            }
            said
        };
        let init = match rpc.request("initialize", ca::initialize_params()).await {
            Ok(init) => init,
            Err(e) => {
                return failed(rpc, format!("Claude's runtime did not initialize: {e}")).await;
            }
        };
        let caps = init["agentCapabilities"].clone();
        // What "Allow for Thread" allowed in this thread's earlier sessions:
        // tools, which Claude is told of, and commands, which Domovoi matches
        // itself, word for word.
        let kept = |kind: &str| {
            crate::thread_permissions::store()
                .map(|store| crate::thread_permissions::rules(store, &input.thread_id, kind))
                .unwrap_or_default()
        };
        let mut granted = kept(crate::thread_permissions::CLAUDE);
        let tools = crate::mcp::session_for(&input.thread_id).is_some();
        let mut allowed: Vec<String> = if tools {
            crate::mcp::read_only_tools()
                .iter()
                .map(|t| format!("mcp__{}__{t}", crate::mcp::SERVER_NAME))
                .collect()
        } else {
            vec![]
        };
        allowed.extend(granted.iter().cloned());
        granted.extend(kept(crate::thread_permissions::CLAUDE_COMMANDS));
        let bypass = input.runtime_mode == "full-access";
        let (servers, problems) = mcp_servers(input, &caps);
        let mut params = json!({
            "cwd": input.cwd,
            "mcpServers": servers,
            "_meta": { "claudeCode": { "options": { "allowedTools": allowed, "allowDangerouslySkipPermissions": bypass, "perTaskStopAffordance": false } } },
        });
        let thinking = super::super::claude::thinking(&input.model_selection);
        let mut settings =
            crate::agent_tools::agents::claude_settings(&input.tools).unwrap_or_else(|| json!({}));
        if let Some(on) = thinking {
            settings["alwaysThinkingEnabled"] = json!(on);
        }
        // The adapter would compact a large conversation left alone for an
        // hour, at the user's expense and with nobody there.
        settings["idleCompaction"] = json!(false);
        params["_meta"]["claudeCode"]["options"]["settings"] = settings;
        if input.untrusted_folder {
            params["_meta"]["claudeCode"]["options"]["settingSources"] = json!(["user"]);
        }
        if launch.unscheduled {
            params["_meta"]["claudeCode"]["options"]["disallowedTools"] =
                json!(ca::SCHEDULING_TOOLS);
        }
        if let Some(text) = crate::agent_instructions::for_thread(&input.thread_id, tools) {
            params["systemPrompt"] =
                json!({ "mode": "append", "content": [{ "type": "text", "text": text }] });
        }
        let with_session = |id: &str| {
            let mut params = params.clone();
            params["sessionId"] = json!(id);
            params
        };
        let existing = native_session.filter(|id| !id.starts_with("pending:"));
        // A copy of a session: all of it, or what came before the message `cursor` names.
        let copy_of = |source: &str, cursor: Option<&str>| {
            let mut params = with_session(source);
            if let Some(cursor) = cursor {
                params["cursorId"] = json!(cursor);
            }
            rpc.request("session/fork", params)
        };
        let mut lost = false;
        // A new session or a copy, which has no title of its own yet.
        let mut untitled = false;
        let mut opened: Option<(String, Value)> = None;
        // The conversation was cut back: the thread goes on in a copy of its
        // session that ends there (the session itself keeps what was undone).
        let cut = head.as_deref().filter(|head| ca::is_cursor(head));
        let copied = match (&existing, cut, &input.fork) {
            (Some(id), Some(cursor), _) => {
                let mut copied = copy_of(id, Some(cursor)).await;
                if matches!(&copied, Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32602)
                {
                    // The adapter cuts only at a point it has named since it
                    // started. Loading the session names them all (its history
                    // is replayed, and dropped here); the loaded one is closed
                    // again once it is copied.
                    if rpc.request("session/load", with_session(id)).await.is_ok() {
                        while events.try_recv().is_ok() {}
                        copied = copy_of(id, Some(cursor)).await;
                        let _ = rpc
                            .request("session/close", json!({ "sessionId": id }))
                            .await;
                    }
                }
                Some(copied)
            }
            (Some(_), None, _) => None,
            // The run's first turn in a fork of another conversation: up to
            // the message after the point it was forked at, or all of it.
            (None, _, Some((source, _))) => Some(
                copy_of(
                    source,
                    input
                        .fork_before
                        .as_deref()
                        .filter(|cursor| ca::is_cursor(cursor)),
                )
                .await,
            ),
            (None, _, None) => None,
        };
        match (copied, &existing) {
            (Some(Ok(answer)), _) => match answer["sessionId"].as_str() {
                Some(id) => {
                    untitled = true;
                    opened = Some((id.to_owned(), answer));
                }
                None => {
                    return failed(
                        rpc,
                        "Claude Code's copy of the conversation has no id.".into(),
                    )
                    .await;
                }
            },
            // No such session, or no such point in it: a new one, and the thread says so.
            (Some(Err(crate::jsonrpc::RpcError::Remote(e))), _)
                if e["code"] == -32002 || e["code"] == -32602 =>
            {
                lost = true
            }
            (Some(Err(e)), _) => return failed(rpc, refused(&e)).await,
            (None, Some(id)) => match rpc.request("session/resume", with_session(id)).await {
                Ok(answer) => opened = Some((id.clone(), answer)),
                // Claude Code has no such session (its transcript is gone): a new one, and the thread says so.
                Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32002 => lost = true,
                Err(e) => return failed(rpc, refused(&e)).await,
            },
            (None, None) => {}
        }
        let (session_id, session) = match opened {
            Some(opened) => opened,
            None => match rpc.request("session/new", params.clone()).await {
                Ok(answer) => match answer["sessionId"].as_str() {
                    Some(id) => {
                        untitled = true;
                        (id.to_owned(), answer)
                    }
                    None => return failed(rpc, "Claude Code's session has no id.".into()).await,
                },
                Err(e) => return failed(rpc, refused(&e)).await,
            },
        };
        // A session with no title of its own (a copy's is its source's) has the
        // adapter ask a model for one, on the user's account, at its first
        // prompt. The thread has a title, and its own way to a better one:
        // given that, the adapter asks for none.
        if untitled
            && let Some(title) = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
        {
            let named = rpc
                .request(
                    "session/set_title",
                    json!({ "sessionId": session_id, "title": title }),
                )
                .await;
            if let Err(e) = named {
                tracing::info!(thread = %input.thread_id, "Claude's session took no title: {e}");
            }
        }
        // A session's history is replayed as it is loaded, which is not the
        // next turn's. The commands it lists as it opens are kept, and what it
        // tells the reader: notices are of now, never of the history.
        let mut between = BetweenTurns::default();
        while let Ok(ev) = events.try_recv() {
            if let Incoming::Notification { params, .. } = ev
                && params["sessionId"] == session_id.as_str()
            {
                let u = &params["update"];
                match u["sessionUpdate"].as_str().unwrap_or_default() {
                    "available_commands_update" => {
                        crate::providers::remember_claude_commands_listed(
                            &instance,
                            &input.cwd,
                            listed_commands(u),
                        );
                    }
                    "notice" => between.keep_notice(u),
                    _ => {}
                }
            }
        }
        if native {
            ca::models::learn(&instance, &session["configOptions"]);
        }
        if native && caps["quota"].is_object() {
            // Asked beside the turn, which does not wait for it. The answer may
            // bring what no event of a turn does (each model's week).
            let (rpc, instance) = (rpc.clone(), instance.clone());
            tokio::spawn(async move {
                match tokio::time::timeout(QUOTA_LIMIT, rpc.request("quota/status", json!({})))
                    .await
                {
                    Ok(Ok(status)) => crate::usage_limits::merge(
                        &instance,
                        crate::usage_limits::claude_quota_windows(&status),
                    ),
                    Ok(Err(e)) => tracing::debug!(%instance, "Claude's limits were not read: {e}"),
                    Err(_) => tracing::debug!(%instance, "Claude's limits were not read in time"),
                }
            });
        }
        Ok(Arc::new(AcpSession {
            idle: Default::default(),
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: std::sync::RwLock::new(input.cwd.clone()),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps: caps["promptCapabilities"].clone(),
            appends_system_prompt: true,
            broken: AtomicBool::new(false),
            // Domovoi's instructions are in the system prompt: no prompt carries them.
            instructed: AtomicBool::new(true),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: None,
            cli: None,
            init,
            terminals: None,
            grants: Default::default(),
            url_auth: false,
            mode_unwritten: AtomicBool::new(false),
            kiro: Default::default(),
            cli_config: None,
            claude: Some(Claude {
                launch,
                service: service.clone(),
                service_id: crate::model_services::claude::service_of(&input.model_backend)
                    .map(|(id, _)| id.to_owned()),
                credential_generation: input.credential_generation,
                bypass,
                untrusted_folder: input.untrusted_folder,
                untrusted_told: AtomicBool::new(false),
                _lease: lease,
                granted: std::sync::Mutex::new(granted),
                plans_directory: super::super::claude::plans_directory(
                    &ca::config_dir(input.model_selection.instance_id.as_str()),
                    std::path::Path::new(&input.cwd),
                )
                .await,
                lost: AtomicBool::new(lost),
                model: std::sync::Mutex::new(None),
                thinking,
                notes: Default::default(),
                thread_id: input.thread_id.clone(),
                attended: AtomicBool::new(input.attended),
                plan_allowed: AtomicBool::new(input.plan_allowed),
                between: std::sync::Mutex::new(between),
            }),
        }))
    }

    /// An Antigravity instance's agent: launched in its profile and signed
    /// in, then the thread's session resumed (never loaded: that replays
    /// it), else a new one.
    pub(super) async fn start_antigravity(
        input: &TurnInput,
        driver: &str,
        native_session: Option<String>,
        head: Option<String>,
        log_dir: std::path::PathBuf,
        attachments: &std::path::Path,
    ) -> Result<Arc<Self>, String> {
        use crate::antigravity as ag;
        let instance = input.model_selection.instance_id.as_str().to_owned();
        if ag::auth::is_active(&instance) {
            return Err(
                "Antigravity sign-in is in progress. Finish or cancel sign-in first.".into(),
            );
        }
        let log = crate::logging::protocol_log(log_dir.join(format!(
            "antigravity-{}-{}.ndjson",
            crate::orchestration::events::enc(&instance),
            crate::util::new_uuid()
        )));
        let launch = ag::launch::start(
            &instance,
            &input.cwd,
            crate::terminal::thread_env(&input.thread_id).to_vec(),
            log,
        )
        .await?;
        let failed = |launch: ag::launch::Launch, message: String| async move {
            launch.kill().await;
            Err::<Arc<Self>, String>(message)
        };
        match launch.authenticate().await {
            Ok(answer) => ag::authenticated(&instance, &answer),
            Err(SignIn::Required) => {
                ag::signed_out(&instance, launch.method());
                return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
            }
            Err(e) => return failed(launch, e.message()).await,
        }
        let caps = launch.init["agentCapabilities"].clone();
        // Antigravity 1.5.22+ accepts HTTP MCP even when mcpCapabilities.http is not advertised.
        let (mut servers, mut problems) = mcp_servers_for(input, &caps, true);
        crate::mcp::schema_filter::wrap(&input.thread_id, &mut servers, &mut problems).await;
        let server_names = servers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["name"].as_str().map(str::to_owned))
            .collect();
        problems.extend(skills_stay(input));
        // Domovoi's tool instructions go in the system prompt where the agent takes an addition.
        let mut instructions = crate::agent_instructions::question_guidance("ask_question", None);
        let tools = crate::mcp::session_for(&input.thread_id).is_some();
        if let Some(text) = crate::agent_instructions::for_thread(&input.thread_id, tools) {
            instructions.push_str("\n\n");
            instructions.push_str(&text);
        }
        let own = tools.then_some(crate::mcp::SERVER_NAME);
        let meta = ag::acp::session_meta(&launch.init, Some(&instructions), own);
        let instructed = ag::acp::appends_system_prompt(&launch.init);
        let params = launch.session_params(&input.cwd, servers, attachments, meta);
        let mut opened = None;
        let mut lost = false;
        let existing = native_session.filter(|id| !id.starts_with("pending:"));
        // Undone turns, or a fork of another thread: the thread goes on in a
        // copy that ends with the last turn it keeps. The session itself
        // still holds what was undone, so it is never the way out.
        let cut = match &existing {
            Some(_) => head,
            None => input.fork_before.clone(),
        };
        let copying = cut.is_some() || (existing.is_none() && input.fork.is_some());
        let point = cut.as_deref().and_then(ag::protocol::read_cursor);
        if copying
            && let Some((source, message)) = point
            && !caps["sessionCapabilities"]["fork"].is_null()
            && ag::forks_at_turns(launch.exe.version.as_deref())
        {
            let copy = ag::acp::fork_params(&params, source, message);
            match launch.rpc.request("session/fork", copy).await {
                Ok(answer) => match answer["sessionId"].as_str() {
                    Some(id) => opened = Some((id.to_owned(), answer)),
                    None => {
                        return failed(
                            launch,
                            "Antigravity's copy of the conversation has no id.".into(),
                        )
                        .await;
                    }
                },
                Err(e) if ag::launch::sign_in_required(&e) => {
                    ag::signed_out(&instance, launch.method());
                    return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
                }
                Err(crate::jsonrpc::RpcError::Remote(e)) if session_gone(&e) => {
                    tracing::warn!(thread = %input.thread_id, "Antigravity did not copy its session, starting a new one: {e}");
                    lost = true;
                }
                Err(e) => {
                    let message = format!(
                        "Antigravity did not copy this conversation: {}",
                        ag::launch::explain(&e)
                    );
                    return failed(launch, message).await;
                }
            }
        } else if copying {
            lost = true;
        } else if let Some(id) = existing
            && !caps["sessionCapabilities"]["resume"].is_null()
        {
            let mut resume = params.clone();
            resume["sessionId"] = json!(id);
            let mut answer = launch.rpc.request("session/resume", resume.clone()).await;
            // How agy speaks of a session it cannot find: loading it tells whether it is gone.
            if matches!(&answer, Err(crate::jsonrpc::RpcError::Remote(e)) if e.to_string().contains("Failed to read session"))
            {
                answer = launch.rpc.request("session/load", resume).await;
            }
            match answer {
                Ok(answer) => opened = Some((id, answer)),
                Err(e) if ag::launch::sign_in_required(&e) => {
                    ag::signed_out(&instance, launch.method());
                    return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
                }
                // agy does not know this session any more, or cannot use it again.
                Err(crate::jsonrpc::RpcError::Remote(e)) if session_gone(&e) => {
                    tracing::warn!(thread = %input.thread_id, "Antigravity did not resume its session, starting a new one: {e}");
                    lost = true;
                }
                // The session may be fine: it is kept for the next try.
                Err(e) => {
                    let message = format!(
                        "Antigravity did not open this conversation's session: {}",
                        ag::launch::explain(&e)
                    );
                    return failed(launch, message).await;
                }
            }
        }
        let untold = opened.is_none();
        let (session_id, session) = match opened {
            Some(o) => o,
            None => match launch.rpc.request("session/new", params).await {
                Ok(answer) => match answer["sessionId"].as_str() {
                    Some(id) => (id.to_owned(), answer),
                    None => return failed(launch, "Antigravity's session has no id.".into()).await,
                },
                Err(e) if ag::launch::sign_in_required(&e) || launch.auth_url.get().is_some() => {
                    ag::signed_out(&instance, launch.method());
                    return failed(launch, ag::SIGN_IN_REQUIRED.to_owned()).await;
                }
                Err(crate::jsonrpc::RpcError::Remote(e)) if e["code"] == -32603 => {
                    let message = "Antigravity authenticated, but could not initialize a session. Check the account's access, then refresh provider status.".to_owned();
                    ag::update_account(&instance, |a| a.message = Some(message.clone()));
                    return failed(launch, message).await;
                }
                Err(e) => {
                    return failed(
                        launch,
                        format!(
                            "Antigravity started no session: {}",
                            ag::launch::explain(&e)
                        ),
                    )
                    .await;
                }
            },
        };
        ag::session_started(
            &instance,
            launch.method(),
            launch.exe.version.as_deref(),
            &session,
            Some(&input.cwd),
        );
        let ag::launch::Launch {
            rpc,
            mut events,
            init,
            config,
            temp,
            auth_url,
            profile,
            spawned_at,
            lease,
            ..
        } = launch;
        while events.try_recv().is_ok() {}
        let (prompt_caps, appends_system_prompt) = (
            init["agentCapabilities"]["promptCapabilities"].clone(),
            ag::acp::appends_system_prompt(&init),
        );
        Ok(Arc::new(AcpSession {
            idle: Default::default(),
            problems: std::sync::Mutex::new(problems),
            rpc,
            events: Arc::new(Mutex::new(events)),
            session_id,
            cwd: std::sync::RwLock::new(input.cwd.clone()),
            runtime_mode: input.runtime_mode.clone(),
            instance,
            driver: driver.to_owned(),
            session: std::sync::Mutex::new(session),
            prompt_caps,
            appends_system_prompt,
            broken: AtomicBool::new(false),
            instructed: AtomicBool::new(instructed),
            mode_before_plan: std::sync::Mutex::new(None),
            antigravity: Some(Antigravity {
                thread_id: input.thread_id.clone(),
                attended: AtomicBool::new(input.attended),
                between: Default::default(),
                untold: AtomicBool::new(untold),
                lost: AtomicBool::new(lost),
                servers: server_names,
                granted: std::sync::Mutex::new(
                    crate::thread_permissions::ANTIGRAVITY_RULES.kept(&input.thread_id),
                ),
                method: config.auth_method,
                launch_key: config.launch_key(),
                roots: vec![
                    std::path::PathBuf::from(&input.cwd),
                    attachments.to_path_buf(),
                ],
                _temp: temp,
                profile_home: profile.home,
                _lease: lease,
                auth_url,
                plan_files: Default::default(),
                spawned_at,
                mcp_waited: AtomicBool::new(false),
            }),
            cli: None,
            init,
            terminals: None,
            grants: Default::default(),
            url_auth: false,
            mode_unwritten: AtomicBool::new(false),
            kiro: Default::default(),
            cli_config: None,
            claude: None,
        }))
    }
}
