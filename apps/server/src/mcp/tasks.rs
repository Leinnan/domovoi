//! Delegation and scheduling tools: what
//! providers and models a child can use, delegated tasks and their status,
//! several new threads at once, stopping a subagent, scheduled tasks, and
//! the caller's project.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the MCP wire: tool schemas, tool arguments and tool results"
)]

use super::{
    ANSWER_IT, Asked, Call, OUTPUT_SCHEMA, active_run, b, latest_reply, n, object, one_of, s, tool,
    work_status,
};
use crate::scheduled_tasks::{UpsertInput, UpsertSchedule};
use domovoi_model::typed::{
    Actor, ConversationMessage, CreationSource, InitialMessage, InteractionMode, LinkedThread,
    ModelSelection, ModelServiceRef, NATIVE_MODEL_SERVICE, Run, RunStatus, RuntimeMode,
    ScheduledTask, ScheduledTaskResultsTo, ScheduledTaskSchedule, ScheduledTaskThreadMode,
    ServerProviderModel, ThreadLaunchInput, WorkspaceStrategy,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const MAX_BATCH_THREADS: usize = 20;
/// Only for agents whose turns wait for commands ([`crate::adapters::waits_for_commands`]).
pub(crate) const BACKGROUND_WAIT: &str = "background_wait";

pub fn tools() -> Vec<Value> {
    let target = object(
        "{\"providerInstanceId\":\"codex\",\"model\":\"...\",\"modelService\":\"service-...\",\"options\":[{\"id\":\"effort\",\"value\":\"high\"}]}: from `orchestrator_capabilities` (or a `model:` mention); modelService only for a model a service offers; default: yours. On a linked machine (a `machine:` mention): add \"environmentId\" (environment_links), and \"projectId\" there unless it has one checkout of this repository.",
    );
    let schedule = object(
        "{\"type\":\"interval\",\"everyMs\":3600000} (at least 60000), {\"type\":\"fixed_time\",\"timeOfDay\":\"09:00\",\"weekdays\":[1,2,3,4,5]} (0 is Sunday; no weekdays: every day), {\"type\":\"once\",\"runAt\":\"2026-01-01T09:00:00+01:00\"}, {\"type\":\"cron\",\"expression\":\"0 7 * * mon-fri\"} (minute hour day month weekday), {\"type\":\"webhook\"} (runs on each request to its URL), or {\"type\":\"event\",\"source\":\"pr\",\"events\":[\"ci_failed\"]} (also pr_opened, pr_merged, ci_passed, changes_requested, approved, review_requested; optional \"filters\" on paths such as body.title). fixed_time and cron take \"timeZone\" (IANA, such as \"Europe/Warsaw\"; default: the server's).",
    );
    vec![
        tool(
            "orchestrator_capabilities",
            "The providers and models a child thread or delegated task can use here, and your own. Call once before your first `delegate_task` to another provider or model.",
            json!({ "search": s("Only providers or models whose name contains this."), "environmentId": s("A linked machine's (environment_links): the models there.") }),
            &[],
            true,
        ),
        tool(
            "delegate_task",
            "Start one child agent on `task` in a new thread of this project, for another provider or model, other settings, or a separate checkout (`isolation: \"worktree\"`). It gets no history from you: put everything it needs in `task`. `mode: \"wait\"` waits for it (up to `timeoutMs`); otherwise keep the `taskId`, and you get a message here when it finishes. No secrets in `task`.",
            json!({
                "task": s("The child's whole brief."), "title": s("A short title for its thread."), "target": target,
                "isolation": one_of(&["shared", "worktree"], "shared (default, but not for a bot in a repository): this thread's folder; worktree: a new worktree."),
                "projectId": s("Only for a bot: the project to work in, from project_list. Default: the one it is linked to."),
                "mode": one_of(&["async", "wait"], "async (default) or wait for its result."),
                "timeoutMs": n("With mode wait: give up waiting after this long (default 600000, at most 1800000)."),
                "runtimeMode": one_of(&["approval-required", "auto-accept-edits", "full-access"], "Default: yours."),
                "interactionMode": one_of(&["default", "plan"], "Default: default."),
                "outputSchema": object(OUTPUT_SCHEMA),
                "instanceId": s("Provider for the child (codex, claudeAgent); `target` is preferred."), "model": s("Model for the child; `target` is preferred."),
                "clientRequestId": s("Repeat the same id to retry without starting it twice."),
            }),
            &["task"],
            false,
        ),
        tool(
            "task_status",
            "Read a delegated task you started: working, result_available, failed or stopped, whether it waits on a question or approval, and its latest reply.",
            json!({ "taskId": s("From delegate_task.") }),
            &["taskId"],
            true,
        ),
        tool(
            "task_cancel",
            "Stop a delegated task: its running turn and anything queued.",
            json!({ "taskId": s("From delegate_task."), "reason": s("Why, for its transcript.") }),
            &["taskId"],
            false,
        ),
        tool(
            "submit_output",
            "Return this turn's result as data, when the message asked for one. `json`: JSON text matching the schema it gave. A rejection says what did not fit; fix it and call again.",
            json!({ "json": s("The result, as JSON text.") }),
            &["json"],
            true,
        ),
        tool(
            BACKGROUND_WAIT,
            "After your reply this thread stays working until the commands you left in the background report back. Call this with `waiting: false` before you end your turn for one meant to keep running (a dev server, a watcher), and with `waiting: true` to wait for it again. Not for subagents or delegated tasks.",
            json!({
                "taskIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 20, "description": "The background commands' ids, as your shell tool gave them." },
                "waiting": b("false: no longer wait for them; default true."),
            }),
            &["taskIds"],
            true,
        ),
        tool(
            "create_threads",
            "Start up to 20 new top-level threads in this project at once, only when the user asks for new threads.",
            json!({ "threads": { "type": "array", "description": "Each {\"prompt\",\"title\",\"target\",\"runtimeMode\",\"interactionMode\"}.", "items": { "type": "object" } },
                "clientRequestId": s("Repeat the same id to retry without creating them twice.") }),
            &["threads"],
            false,
        ),
        tool(
            "workflow_stop",
            "Stop one of your subagents (by `subagentId`, from its item) without stopping your turn.",
            json!({ "subagentId": s("The subagent."), "runId": s("Its run; default: your running one.") }),
            &["subagentId"],
            false,
        ),
        tool(
            "schedule_task",
            "Schedule a prompt to run later, repeatedly or on webhook requests in this project: in a new thread each time, in this one (`bindToCurrentThread`), or in another thread of this project (`threadId`); `freshSession` gives each run in that thread a new agent session. Give `scheduledTaskId` to change a task: what you leave out (prompt, schedule, its thread) stays as it is. Only schedules: it does not run the prompt now.",
            json!({
                "prompt": s("What the agent is asked each time (needed for a new task)."), "schedule": schedule, "title": s("A name for the task."),
                "enabled": b("Default true, or as it was for a changed task."),
                "bindToCurrentThread": b("true: run in this thread rather than a new one each time; false (on a change): back to a new thread each time."),
                "threadId": s("Run in this thread of the project (from thread_list) rather than a new one each time."),
                "freshSession": b("With a thread: each run starts a new agent session."),
                "runtimeMode": one_of(&["approval-required", "auto-accept-edits", "full-access"], "What each run may do, no more than you may. Default: yours, or as it was for a changed task."),
                "interactionMode": one_of(&["default", "plan"], "Default: yours, or as it was for a changed task."),
                "botId": s("Make it an automation of this bot (from bot_list). Default for a new task made in a bot's chat: that bot."),
                "resultsTo": one_of(&["thread", "bot_chat", "none", "owner_inbox"], "A bot's task goes to its chat unless this says otherwise; `none` tells nobody when a run finishes."),
                "precheck": s("Shell command run before each unattended run, which starts only when it exits 0, so nothing is spent when there is nothing to do. Needs full access."),
                "precheckTimeoutSecs": json!({ "type": "integer", "description": "Default 60, at most 600." }),
                "scheduledTaskId": s("Change this task instead of making one."),
                "name": s("Same as title."), "thisThread": b("Same as bindToCurrentThread."),
                "clientRequestId": s("Repeat the same id to retry without making it twice."),
            }),
            &[],
            false,
        ),
        tool(
            "list_scheduled_tasks",
            "This project's scheduled tasks: schedule, whether enabled, the thread runs go to (threadMode, boundThreadId), the next and last run.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "delete_scheduled_task",
            "Delete one of this project's scheduled tasks.",
            json!({ "scheduledTaskId": s("The task.") }),
            &["scheduledTaskId"],
            false,
        ),
        tool(
            "run_scheduled_task_now",
            "Run one of this project's scheduled tasks now (not a webhook task); answers the thread the run went to.",
            json!({ "taskId": s("The task.") }),
            &["taskId"],
            false,
        ),
        tool(
            "project_info",
            "This thread's project: title, root folder, this thread's worktree and branch, and the project's scripts.",
            json!({}),
            &[],
            true,
        ),
    ]
}

pub async fn call(c: &Call<'_>, name: &str) -> Option<Result<Value, String>> {
    Some(match name {
        "orchestrator_capabilities" => capabilities(c).await,
        "delegate_task" => delegate(c).await,
        "task_status" | "task_cancel" => task(c, name == "task_cancel").await,
        "submit_output" => submit_output(c).await,
        BACKGROUND_WAIT => background_wait(c).await,
        "create_threads" => create_threads(c).await,
        "workflow_stop" => workflow_stop(c).await,
        "schedule_task" => schedule(c).await,
        "list_scheduled_tasks" => list_tasks(c),
        "delete_scheduled_task" => delete_task(c),
        "run_scheduled_task_now" => run_now(c).await,
        "project_info" => project_info(c).await,
        _ => return None,
    })
}

async fn capabilities(c: &Call<'_>) -> Result<Value, String> {
    if let Some(environment) = c
        .str("environmentId")
        .filter(|id| *id != c.state.environment.environment_id)
    {
        return crate::peer_delegation::capabilities_there(c, &environment).await;
    }
    let providers = provider_rows(c.state, c.str("search")).await;
    let t = &c.caller.thread;
    let pressure = crate::host_pressure::read().await;
    Ok(
        json!({ "machinePressure": { "memory": pressure.memory, "disk": pressure.disk }, "parentThreadId": c.caller.thread_id, "inheritedProviderInstanceId": t.model_selection.instance_id, "inheritedModel": t.model_selection.model,
        "inheritedOptions": t.model_selection.options, "runtimeMode": t.runtime_mode, "interactionMode": t.interaction_mode, "providers": providers,
        "features": { "delegateWait": true, "worktreeIsolation": true, "maxBatchThreads": MAX_BATCH_THREADS, "linkedMachines": true } }),
    )
}

/// The ready providers and their models a task can run on here, each model
/// with the mention that picks it (`orchestrator_capabilities`, and a
/// linked machine's `capabilities`).
pub(crate) async fn provider_rows(
    state: &crate::state::AppState,
    search: Option<String>,
) -> Vec<Value> {
    let search = search.map(|s| s.to_lowercase());
    let mut providers = vec![];
    for p in state.providers.snapshot().await {
        let p = serde_json::to_value(&p).unwrap_or(Value::Null);
        if p["enabled"] == false || p["status"] != "ready" {
            continue;
        }
        let named = |v: &Value| {
            search
                .as_ref()
                .is_none_or(|q| v.as_str().is_some_and(|s| s.to_lowercase().contains(q)))
        };
        let provider_matches =
            named(&p["instanceId"]) || named(&p["displayName"]) || named(&p["driver"]);
        let models: Vec<Value> = p["models"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| provider_matches || named(&m["slug"]) || named(&m["name"]) || named(&m["subProvider"]))
            .map(|m| {
                let options: Vec<Value> = m["capabilities"]["optionDescriptors"].as_array().cloned().unwrap_or_default().into_iter()
                    .map(|o| json!({ "id": o["id"], "values": o["options"].as_array().map(|vs| vs.iter().map(|v| v["id"].clone()).collect::<Vec<_>>()) }))
                    .collect();
                let service = m["modelService"]["id"].as_str();
                let mention = domovoi_model::mentions::format_model_mention(
                    p["instanceId"].as_str().unwrap_or_default(),
                    m["slug"].as_str().unwrap_or_default(),
                    service,
                );
                let mut row = json!({ "id": m["slug"], "label": m["name"], "options": options, "mention": mention });
                if let Some(service) = service.filter(|s| *s != NATIVE_MODEL_SERVICE) {
                    row["modelService"] = json!(service);
                    row["serviceLabel"] = m["subProvider"].clone();
                }
                row
            })
            .collect();
        if models.is_empty() && !provider_matches {
            continue;
        }
        providers.push(json!({ "providerInstanceId": p["instanceId"], "driverKind": p["driver"], "displayName": p["displayName"], "models": models,
            "canRunChildTask": true, "canRunCrossProviderChildTask": true }));
    }
    providers
}

/// The model a child runs on: `target`, else `instanceId`/`model`, else the
/// caller's. A named model always gets an explicit service (see
/// [`model_service_for`]), so the agent's default service never swaps it.
async fn child_model(c: &Call<'_>, spec: &Value) -> Result<ModelSelection, String> {
    resolve_model(c.state, c.caller.thread.model_selection.clone(), spec).await
}

/// [`child_model`] from `fallback` (the caller's model): also how a linked
/// machine resolves the target a task delegated to it names.
pub(crate) async fn resolve_model(
    state: &crate::state::AppState,
    fallback: ModelSelection,
    spec: &Value,
) -> Result<ModelSelection, String> {
    let mut model = fallback;
    let mut service = None;
    let mut named = false;
    if let Some(t) = spec.get("target").filter(|t| t.is_object()) {
        if let Some(i) = t["providerInstanceId"].as_str() {
            model = ModelSelection {
                instance_id: i.into(),
                model: t["model"].as_str().unwrap_or_default().to_owned(),
                options: None,
                model_service: None,
            };
            named = true;
        } else if let Some(m) = t["model"].as_str() {
            model.model = m.to_owned();
            named = true;
        }
        if let Some(options) = t.get("options").filter(|o| o.is_array()) {
            model.options = serde_json::from_value(options.clone()).ok();
        }
        service = t["modelService"].as_str().filter(|s| !s.is_empty());
    } else if let Some(i) = spec["instanceId"].as_str().filter(|s| !s.is_empty()) {
        model = ModelSelection {
            instance_id: i.into(),
            model: spec["model"].as_str().unwrap_or_default().to_owned(),
            options: None,
            model_service: None,
        };
        named = true;
    } else if let Some(m) = spec["model"].as_str().filter(|s| !s.is_empty()) {
        model.model = m.to_owned();
        named = true;
    }
    if model.model.is_empty() {
        return Err("Name a model for that provider (see orchestrator_capabilities).".into());
    }
    if named || service.is_some() {
        let providers = state.providers.snapshot().await;
        let catalog = providers
            .iter()
            .find(|p| p.instance_id.as_str() == model.instance_id.as_str())
            .map_or(&[][..], |p| p.models.as_slice());
        model.model_service = Some(model_service_for(catalog, &model.model, service)?);
    }
    Ok(model)
}

/// The service a named model runs on: the one asked for, else the only one
/// that offers it, else the agent's own (which also takes a model its
/// catalog does not list, as any catalog model works).
fn model_service_for(
    catalog: &[ServerProviderModel],
    model: &str,
    asked: Option<&str>,
) -> Result<ModelServiceRef, String> {
    let offering: Vec<&ServerProviderModel> =
        catalog.iter().filter(|m| m.answers_to(model)).collect();
    let service_of = |m: &ServerProviderModel| {
        m.model_service
            .clone()
            .unwrap_or_else(ModelServiceRef::native)
    };
    let label = |m: &ServerProviderModel| {
        let reference = service_of(m);
        match &m.sub_provider {
            Some(label) if !reference.is_native() => format!("{} ({label})", reference.id),
            _ => reference.id,
        }
    };
    let listed = || {
        offering
            .iter()
            .map(|m| label(m))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match asked {
        Some(asked) => {
            if let Some(m) = offering.iter().find(|m| service_of(m).id == asked) {
                return Ok(service_of(m));
            }
            if asked == NATIVE_MODEL_SERVICE && offering.is_empty() {
                return Ok(ModelServiceRef::native());
            }
            Err(if offering.is_empty() {
                format!(
                    "Model service {asked} does not offer {model} here. orchestrator_capabilities lists each model with its modelService."
                )
            } else {
                format!("{model} is offered by {} here, not by {asked}.", listed())
            })
        }
        None => {
            if offering.iter().any(|m| service_of(m).is_native()) || offering.is_empty() {
                return Ok(ModelServiceRef::native());
            }
            match offering.as_slice() {
                [only] => Ok(service_of(only)),
                _ => Err(format!(
                    "{model} is offered by several model services here: {}. Pass target.modelService.",
                    listed()
                )),
            }
        }
    }
}

/// How much a runtime mode lets a run do, for comparing two; a mode this
/// build does not know counts as the most, so it is never let past a ceiling.
pub(crate) fn runtime_rank(mode: &RuntimeMode) -> u8 {
    match mode {
        RuntimeMode::ApprovalRequired => 0,
        RuntimeMode::AutoAcceptEdits => 1,
        RuntimeMode::Auto => 2,
        RuntimeMode::FullAccess => 3,
        _ => 4,
    }
}

fn mode<T: serde::de::DeserializeOwned>(v: &Value, fallback: T) -> T {
    serde_json::from_value(v.clone()).unwrap_or(fallback)
}

async fn delegate(c: &Call<'_>) -> Result<Value, String> {
    if let Some(environment) = c.args["target"]["environmentId"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty() && *id != c.state.environment.environment_id)
    {
        if c.caller
            .bot
            .as_ref()
            .is_some_and(|b| b.own_project_only == Some(true))
        {
            return Err("Your owner lets you start work only in the project you are linked to, on this machine.".into());
        }
        return crate::peer_delegation::delegate(c, environment).await;
    }
    let task = c.required("task")?;
    let model = child_model(c, c.args).await?;
    let bot = c.caller.bot.as_ref();
    let project = super::bots::target_project(
        c.store(),
        bot,
        &c.caller.project_id,
        c.str("projectId").as_deref(),
    )?;
    let runtime_mode =
        mode::<RuntimeMode>(&c.args["runtimeMode"], c.caller.thread.runtime_mode.clone());
    super::bots::within_reach(bot, &c.caller.thread.runtime_mode, &runtime_mode)?;
    let elsewhere = c
        .store()
        .get_project(&project)
        .ok()
        .flatten()
        .filter(|_| project != c.caller.project_id)
        .map(|p| p.workspace_root);
    let strategy = match (
        c.args["isolation"].as_str(),
        c.caller.thread.worktree_path.as_deref(),
    ) {
        (Some("shared"), _) if elsewhere.is_some() => WorkspaceStrategy::Root { branch: None },
        (None, _) if elsewhere.is_some() => {
            super::bots::worker_folder(elsewhere.as_deref().unwrap_or_default()).await
        }
        (Some("worktree"), _) => WorkspaceStrategy::Worktree {
            base_ref: "HEAD".into(),
            branch: None,
            start_from_origin: None,
        },
        (_, Some(path)) => WorkspaceStrategy::ExistingWorktree {
            worktree_path: path.to_owned(),
            branch: None,
        },
        _ => WorkspaceStrategy::Root { branch: None },
    };
    let child = match c.str("clientRequestId") {
        Some(key) => format!(
            "thread:project:{}:delegate:{}",
            project,
            crate::orchestration::events::enc(&format!("{}:{key}", c.caller.thread_id))
        ),
        None => format!("thread:project:{}:{}", project, crate::util::new_uuid()),
    };
    let title = c.title().unwrap_or_else(|| {
        crate::adapters::subagents::child_title("Delegated task", None, &task, 1)
    });
    let launch = ThreadLaunchInput {
        command_id: format!("mcp-delegate:{child}").into(),
        creation_source: Some(CreationSource::Mcp),
        thread_id: Some(child.as_str().into()),
        reuse_existing_thread: None,
        project_id: project.into(),
        title: title.clone(),
        generate_title: None,
        model_selection: model,
        runtime_mode,
        interaction_mode: mode::<InteractionMode>(
            &c.args["interactionMode"],
            InteractionMode::Default,
        ),
        workspace_strategy: strategy,
        initial_message: Some(InitialMessage {
            message_id: None,
            text: task,
            context: None,
            attachments: vec![],
            output_schema: c.output_schema()?,
        }),
        issue: None,
        created_by: Some(Actor::Agent),
        delegated_from: Some(LinkedThread {
            environment_id: c.state.environment.environment_id.as_str().into(),
            thread_id: c.caller.thread_id.as_str().into(),
            title: c.caller.thread.title.clone(),
        }),
    };
    let launched = c
        .orch()
        .launch_thread_attended(launch, c.attended())
        .await
        .map_err(|e| e.to_string())?;
    let started = json!({ "taskId": child, "threadId": child, "childThreadId": child, "title": title, "workState": "working", "worktreePath": launched.projection.thread.worktree_path });
    if c.args["mode"] != "wait" {
        return Ok(started);
    }
    let timeout = Duration::from_millis(
        c.args["timeoutMs"]
            .as_u64()
            .unwrap_or(600_000)
            .clamp(1_000, 1_800_000),
    );
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let status = task_state(c, &child)?;
        if status["workState"] != "working"
            || status["hasPendingQuestion"] == true
            || status["pendingApproval"] == true
            || tokio::time::Instant::now() >= deadline
        {
            let mut out = status;
            out["timedOut"] =
                json!(out["workState"] == "working" && tokio::time::Instant::now() >= deadline);
            return Ok(out);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// A delegated task as `task_status` reports it.
fn task_state(c: &Call<'_>, id: &str) -> Result<Value, String> {
    let t = c.caller.peer(c.store(), id)?;
    task_report(c.store(), id, &t.title)
}

/// A delegated task's state (`task_status`), here or for the machine that
/// delegated it.
pub(crate) fn task_report(
    store: &crate::store::Store,
    id: &str,
    title: &str,
) -> Result<Value, String> {
    let runs = store.records::<Run>(id).map_err(|e| e.to_string())?;
    let messages = store
        .records::<ConversationMessage>(id)
        .map_err(|e| e.to_string())?;
    let asked = super::waits_on(store, id)?;
    let status = work_status(&runs);
    Ok(
        json!({ "taskId": id, "childThreadId": id, "title": title, "workState": status, "childRunId": active_run(&runs).map(|r| r.id.clone()),
        "hasPendingQuestion": asked.question, "pendingApproval": asked.approval,
        "summary": if status == "working" { Value::Null } else { json!(latest_reply(&messages)) },
        "result": crate::run_output::report(runs.iter().max_by_key(|run| run.ordinal).map(|run| &**run)),
        "next": if asked == Asked::default() { Value::Null } else { json!(ANSWER_IT) } }),
    )
}

async fn task(c: &Call<'_>, cancel: bool) -> Result<Value, String> {
    let id = c.required("taskId")?;
    if id.starts_with(domovoi_model::mentions::REMOTE_TASK_PREFIX) {
        return crate::peer_delegation::task(c, &id, cancel).await;
    }
    let t = c.caller.peer(c.store(), &id)?;
    if t.delegated_from
        .as_ref()
        .and_then(Option::as_ref)
        .is_none_or(|from| from.thread_id.as_str() != c.caller.thread_id)
    {
        return Err(format!("{id} is not a task you delegated."));
    }
    if !cancel {
        return task_state(c, &id);
    }
    stop_task(c.state, &id, c.str("reason")).await
}

/// Stops a delegated task: what it has queued, then its running turn.
pub(crate) async fn stop_task(
    state: &crate::state::AppState,
    id: &str,
    reason: Option<String>,
) -> Result<Value, String> {
    let runs = state.store.records::<Run>(id).map_err(|e| e.to_string())?;
    let dispatch =
        |command: Value| crate::rpc::shell::dispatch_command(&state.orchestrator, command);
    for run in runs.iter().filter(|run| run.status == RunStatus::Queued) {
        let _ = dispatch(json!({ "type": "queued-run.cancel", "commandId": format!("mcp-cancel:{}", run.id), "threadId": id, "runId": run.id })).await;
    }
    let stopped = dispatch(json!({ "type": "thread.stop", "commandId": format!("mcp-stop:{}", crate::util::new_uuid()), "threadId": id, "reason": reason })).await.is_ok();
    Ok(
        json!({ "taskId": id, "cancelled": stopped || work_status(&runs) != "working", "status": if work_status(&runs) == "working" { "cancel_requested" } else { "cancelled" } }),
    )
}

async fn create_threads(c: &Call<'_>) -> Result<Value, String> {
    let specs = c.args["threads"].as_array().ok_or("threads is required.")?;
    if specs.is_empty() || specs.len() > MAX_BATCH_THREADS {
        return Err(format!("Give between 1 and {MAX_BATCH_THREADS} threads."));
    }
    let mut out = vec![];
    for (i, spec) in specs.iter().enumerate() {
        let mut spec = spec.clone();
        if let Some(target) = spec.get("target").cloned().filter(Value::is_object) {
            let model = child_model(c, &json!({ "target": target })).await?;
            spec["modelSelection"] = json!(model);
        }
        let command_id = match c.str("clientRequestId") {
            Some(key) => format!("mcp-threads:{}:{key}:{i}", c.caller.thread_id),
            None => format!("mcp-threads:{}", crate::util::new_uuid()),
        };
        out.push(super::threads::launch_thread(c, &spec, command_id).await?);
    }
    Ok(json!({ "threads": out }))
}

async fn submit_output(c: &Call<'_>) -> Result<Value, String> {
    let json = c.required("json")?;
    let run = c.orch().submit_output(&c.caller.thread_id, &json).await?;
    Ok(json!({ "runId": run, "accepted": true }))
}

async fn background_wait(c: &Call<'_>) -> Result<Value, String> {
    let ids: Vec<String> = c.args["taskIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::trim).filter(|id| !id.is_empty()))
        .map(str::to_owned)
        .collect();
    if ids.is_empty() || ids.len() > 20 {
        return Err("Give between 1 and 20 taskIds.".into());
    }
    let waiting = tri(c, &["waiting"]).unwrap_or(true);
    let host = crate::adapters::HOST
        .get()
        .ok_or("The server is still starting.")?;
    let matched = host
        .await_background(&c.caller.thread_id, ids.clone(), waiting)
        .await
        .map_err(|e| e.to_string())?;
    if matched.is_empty() {
        return Err("None of these is a command you have running in the background.".into());
    }
    let unmatched: Vec<&String> = ids.iter().filter(|id| !matched.contains(id)).collect();
    Ok(json!({ "waiting": waiting, "matched": matched, "unmatched": unmatched }))
}

async fn workflow_stop(c: &Call<'_>) -> Result<Value, String> {
    let subagent = c.required("subagentId")?;
    let runs = c
        .store()
        .records::<Run>(&c.caller.thread_id)
        .map_err(|e| e.to_string())?;
    let run = c
        .str("runId")
        .or_else(|| active_run(&runs).map(|r| r.id.as_str().to_owned()));
    c.dispatch(json!({ "type": "subagent.stop", "commandId": c.command_id("subagent-stop"), "threadId": c.caller.thread_id, "runId": run, "subagentId": subagent })).await?;
    Ok(json!({}))
}

/// A task as the tools answer it.
fn task_view(t: &ScheduledTask) -> Value {
    let v = serde_json::to_value(t).unwrap_or(Value::Null);
    json!({ "scheduledTaskId": v["id"], "title": v["title"], "prompt": v["prompt"], "enabled": v["enabled"], "projectId": v["projectId"],
        "boundThreadId": v["threadId"], "threadMode": v["threadMode"], "freshSession": v["threadMode"] == "fresh_session", "schedule": v["schedule"], "nextRunAt": v["nextRunAt"],
        "lastRunStatus": v["lastRunStatus"], "lastRunError": v["lastRunError"], "webhookUrl": v["webhook"]["url"], "webhookPath": v["webhook"]["path"] })
}

/// One of the caller's project's tasks.
fn project_task(c: &Call<'_>, id: &str) -> Result<ScheduledTask, String> {
    let task = crate::scheduled_tasks::find(c.store(), id)
        .map_err(|e| e.message)?
        .ok_or_else(|| format!("No scheduled task {id}."))?;
    if task.project_id.as_str() != c.caller.project_id {
        return Err(format!("Scheduled task {id} is not in this project."));
    }
    Ok(task)
}

/// `true`, `false`, or not given: a flag whose absence means something of its own.
fn tri(c: &Call<'_>, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|k| c.args[*k].as_bool())
}

/// Where an agent's task works: a
/// task in a thread uses that thread's folder; one starting new threads gets
/// a worktree of the default branch each run, so runs do not share the
/// project's checkout (the project folder when it is no repository).
async fn agent_task_workspace(c: &Call<'_>, bound: bool) -> Option<WorkspaceStrategy> {
    if bound {
        return Some(WorkspaceStrategy::Root { branch: None });
    }
    let root = c
        .store()
        .get_project(&c.caller.project_id)
        .ok()
        .flatten()?
        .workspace_root;
    let base = crate::vcs::default_branch_for(&root).await;
    Some(match base {
        Some(base_ref) => WorkspaceStrategy::Worktree {
            start_from_origin: Some(base_ref.contains('/')),
            base_ref,
            branch: None,
        },
        None => WorkspaceStrategy::Root { branch: None },
    })
}

async fn schedule(c: &Call<'_>) -> Result<Value, String> {
    let existing = c
        .str("scheduledTaskId")
        .map(|id| project_task(c, &id))
        .transpose()?;
    // A change leaves out what stays: the prompt and schedule are needed only by a new task.
    let prompt = match (&existing, c.str("prompt")) {
        (_, Some(prompt)) => prompt,
        (Some(e), None) => e.prompt.clone(),
        (None, None) => return Err("prompt is required.".into()),
    };
    // OpenCode sends objects as JSON text.
    let schedule = match (&c.args["schedule"], &existing) {
        (Value::Null, Some(e)) => serde_json::to_value(&e.schedule).unwrap_or(Value::Null),
        (Value::String(text), _) => {
            serde_json::from_str::<Value>(text).map_err(|_| "schedule is not JSON.")?
        }
        (other, _) => other.clone(),
    };
    let schedule = UpsertSchedule::deserialize(&schedule).map_err(|_| "Could not save schedule task: that schedule is not one of interval, fixed_time, once, cron, webhook or event.")?;
    if let UpsertSchedule::Other(ScheduledTaskSchedule::Interval(every)) = &schedule {
        if every.every_ms < 60_000 {
            return Err(
                "A task runs at most once a minute: everyMs must be at least 60000.".into(),
            );
        }
    }
    let bind = tri(c, &["bindToCurrentThread", "thisThread"]);
    let fresh = tri(c, &["freshSession"]);
    // Another thread of this project, by id.
    let named = c.str("threadId");
    if named.is_some() && bind == Some(false) {
        return Err(
            "threadId binds the task to that thread; leave out bindToCurrentThread: false.".into(),
        );
    }
    let bound_before = existing
        .as_ref()
        .and_then(|e| e.thread_id.as_ref())
        .map(|t| t.as_str().to_owned());
    let thread_id = match (&named, bind) {
        (Some(thread), _) => Some(thread.clone()),
        (None, Some(true)) => Some(c.caller.thread_id.clone()),
        (None, Some(false)) => None,
        // Not said: a new task gets a new thread each time, a changed one keeps its thread.
        (None, None) => bound_before.clone(),
    };
    let was_mode = existing.as_ref().map(|e| {
        e.thread_mode.clone().unwrap_or(if e.thread_id.is_some() {
            ScheduledTaskThreadMode::Continue
        } else {
            ScheduledTaskThreadMode::NewThread
        })
    });
    if existing.is_none() && fresh == Some(true) && thread_id.is_none() {
        return Err("freshSession needs bindToCurrentThread.".into());
    }
    // The server keeps a bound thread unless the task goes back to new
    // threads, so this pair would leave runs in the old thread.
    if bind == Some(false) && fresh == Some(true) && bound_before.is_some() {
        return Err("To move this task to a new thread with fresh sessions, first unbind it with bindToCurrentThread: false, then set freshSession: true in a second call.".into());
    }
    let mode = match was_mode {
        // A change that says nothing about where it runs keeps it.
        Some(was) if fresh.is_none() && bind.is_none() && named.is_none() => was,
        was if fresh.unwrap_or(
            bind != Some(false) && was == Some(ScheduledTaskThreadMode::FreshSession),
        ) =>
        {
            ScheduledTaskThreadMode::FreshSession
        }
        was if thread_id.is_none()
            && (bind == Some(false)
                || was
                    .as_ref()
                    .is_none_or(|w| *w == ScheduledTaskThreadMode::NewThread)) =>
        {
            ScheduledTaskThreadMode::NewThread
        }
        _ => ScheduledTaskThreadMode::Continue,
    };
    let title = c
        .title()
        .or_else(|| c.str("name"))
        .or_else(|| existing.as_ref().map(|t| t.title.clone()))
        .unwrap_or_else(|| {
            let line = crate::util::first_line(&prompt);
            crate::util::clip(line, 60).to_owned()
        });
    // A new task, or one whose binding flips, gets the folder that goes with
    // where it runs; any other change keeps its own.
    let workspace_strategy = match &existing {
        Some(e) if e.thread_id.is_none() == thread_id.is_none() => {
            Some(e.workspace_strategy.clone())
        }
        _ => agent_task_workspace(c, thread_id.is_some()).await,
    };
    // The task's runtime and interaction mode are those of the thread that
    // schedules it, or ones it names; a changed task keeps its own.
    let t = &c.caller.thread;
    let runtime_mode = match c.args.get("runtimeMode").filter(|v| !v.is_null()) {
        Some(sent) => {
            let sent: RuntimeMode = serde_json::from_value(sent.clone())
                .map_err(|_| "runtimeMode is not one of approval-required, auto-accept-edits or full-access.")?;
            if runtime_rank(&sent) > runtime_rank(&t.runtime_mode) {
                return Err(format!(
                    "A task's runs may do no more than this thread may: runtimeMode can be at most {}.",
                    t.runtime_mode.as_str()
                ));
            }
            sent
        }
        None => existing
            .as_ref()
            .map_or_else(|| t.runtime_mode.clone(), |e| e.runtime_mode.clone()),
    };
    let interaction_mode = match c.args.get("interactionMode").filter(|v| !v.is_null()) {
        Some(sent) => serde_json::from_value::<InteractionMode>(sent.clone())
            .map_err(|_| "interactionMode is not one of default or plan.")?,
        None => existing.as_ref().map_or_else(
            || t.interaction_mode.clone(),
            |e| e.interaction_mode.clone(),
        ),
    };
    // A precheck runs with nobody asked, so only a thread that may already run
    // any command sets one.
    let precheck = c.args["precheck"].as_str().map(str::to_owned);
    if precheck.as_deref().is_some_and(|p| !p.trim().is_empty())
        && t.runtime_mode != RuntimeMode::FullAccess
    {
        return Err("Only a thread with full access can give a task a precheck command.".into());
    }
    let own_bot = || c.caller.bot.as_ref().map(|bot| bot.id.clone());
    let bot_id = c
        .str("botId")
        .or_else(|| existing.is_none().then(own_bot).flatten());
    let results_to = c
        .str("resultsTo")
        .map(|to| ScheduledTaskResultsTo::from(to.as_str()));
    let input = UpsertInput {
        bot_id: bot_id.map(Some),
        precheck_command: precheck.map(Some),
        precheck_timeout_secs: c.args["precheckTimeoutSecs"].as_u64().map(Some),
        missed_run_grace_minutes: None,
        results_to: results_to.map(Some),
        may_use_plan: None,
        by_agent: true,
        id: existing.as_ref().map(|e| e.id.as_str().to_owned()),
        command_id: Some(c.command_id("schedule")),
        require_existing: existing.as_ref().map(|_| true),
        title: Some(title),
        prompt: Some(prompt),
        enabled: Some(
            c.args["enabled"]
                .as_bool()
                .unwrap_or_else(|| existing.as_ref().is_none_or(|e| e.enabled)),
        ),
        schedule,
        project_id: Some(c.caller.project_id.clone()),
        thread_id,
        thread_mode: Some(mode),
        workspace_strategy,
        model_selection: existing
            .as_ref()
            .map_or_else(|| t.model_selection.clone(), |e| e.model_selection.clone()),
        runtime_mode: Some(runtime_mode),
        interaction_mode: Some(interaction_mode),
        created_by: Some(
            existing
                .as_ref()
                .map_or(Actor::Agent, |e| e.created_by.clone()),
        ),
        creation_source: Some(
            existing
                .as_ref()
                .map_or(CreationSource::Mcp, |e| e.creation_source.clone()),
        ),
    };
    let task = crate::scheduled_tasks::upsert(c.store(), input, &jiff::Zoned::now())
        .map_err(|e| e.message)?;
    crate::scheduled_tasks::service(c.state).notify_changed();
    let mut out = task_view(&task);
    out["task"] = serde_json::to_value(&task).unwrap_or(Value::Null);
    Ok(out)
}

fn list_tasks(c: &Call<'_>) -> Result<Value, String> {
    let tasks = crate::scheduled_tasks::list(c.store()).map_err(|e| e.message)?;
    Ok(
        json!({ "tasks": tasks.iter().filter(|t| t.project_id.as_str() == c.caller.project_id).map(task_view).collect::<Vec<_>>() }),
    )
}

fn delete_task(c: &Call<'_>) -> Result<Value, String> {
    let id = c.required("scheduledTaskId")?;
    project_task(c, &id)?;
    crate::scheduled_tasks::delete(c.store(), &id).map_err(|e| e.message)?;
    crate::scheduled_tasks::service(c.state).notify_changed();
    Ok(json!({ "scheduledTaskId": id, "deleted": true }))
}

async fn run_now(c: &Call<'_>) -> Result<Value, String> {
    let id = c
        .str("taskId")
        .or_else(|| c.str("scheduledTaskId"))
        .ok_or("taskId is required.")?;
    project_task(c, &id)?;
    let (ran, thread) = crate::scheduled_tasks::service(c.state)
        .run_now_into(&id, c.attended())
        .await
        .map_err(|e| e.message)?;
    let v = task_view(&ran);
    // The thread the run went to: for a new-thread task, the one it started.
    let thread = thread.map_or_else(|| v["boundThreadId"].clone(), Value::from);
    Ok(
        json!({ "taskId": id, "threadId": thread, "lastRunStatus": v["lastRunStatus"], "lastRunError": v["lastRunError"], "runCount": ran.run_count, "nextRunAt": v["nextRunAt"] }),
    )
}

async fn project_info(c: &Call<'_>) -> Result<Value, String> {
    let p = c
        .store()
        .get_project(&c.caller.project_id)
        .ok()
        .flatten()
        .ok_or("The project is gone.")?;
    let settings = c.state.settings.read().await.clone();
    let scripts = crate::project_scripts::resolve(&settings, &p.id, &p.scripts, &p.workspace_root);
    // A bot's folder is no project: the one it is linked to is the news.
    let linked = c.caller.bot.as_ref().and_then(|bot| {
        let linked = c.store().get_project(bot.project_id.as_ref()?.as_str()).ok()??;
        Some(json!({ "projectId": linked.id, "title": linked.title, "workspaceRoot": linked.workspace_root }))
    });
    Ok(
        json!({ "linkedProject": linked, "projectId": p.id, "title": p.title, "workspaceRoot": p.workspace_root, "threadId": c.caller.thread_id,
        "worktreePath": c.caller.thread.worktree_path, "branch": c.caller.thread.branch, "scripts": scripts }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(slug: &str, service: Option<(&str, u64)>) -> ServerProviderModel {
        ServerProviderModel {
            slug: slug.into(),
            name: slug.into(),
            short_name: None,
            sub_provider: service.map(|(id, _)| format!("{id} label")),
            aliases: None,
            badge: None,
            is_custom: service.is_some(),
            is_default: None,
            is_legacy: None,
            supports_text_generation: None,
            capabilities: None,
            model_service: service.map(|(id, revision)| ModelServiceRef::new(id, revision)),
        }
    }

    #[test]
    fn a_named_model_gets_an_explicit_service() {
        let catalog = [
            model("opus", None),
            model("deepseek-v4", Some(("service-a", 3))),
            model("glm", Some(("service-a", 3))),
            model("glm", Some(("service-b", 7))),
            model("both", None),
            model("both", Some(("service-b", 7))),
        ];
        let pick = |slug, asked| model_service_for(&catalog, slug, asked);
        // Only on the agent's own service, and a model the catalog doesn't list.
        assert_eq!(pick("opus", None), Ok(ModelServiceRef::native()));
        assert_eq!(pick("custom-x", None), Ok(ModelServiceRef::native()));
        // Only on one service: that one, at its current revision.
        assert_eq!(
            pick("deepseek-v4", None),
            Ok(ModelServiceRef::new("service-a", 3))
        );
        // On both: the agent's own unless one is named.
        assert_eq!(pick("both", None), Ok(ModelServiceRef::native()));
        assert_eq!(
            pick("both", Some("service-b")),
            Ok(ModelServiceRef::new("service-b", 7))
        );
        assert_eq!(pick("both", Some("native")), Ok(ModelServiceRef::native()));
        // On two services and none named, or the wrong one named: refused.
        assert!(
            pick("glm", None)
                .unwrap_err()
                .contains("service-a (service-a label)")
        );
        assert!(
            pick("glm", Some("service-c"))
                .unwrap_err()
                .contains("not by service-c")
        );
        assert!(
            pick("opus", Some("service-a"))
                .unwrap_err()
                .contains("not by service-a")
        );
        assert!(
            pick("nothing", Some("service-a"))
                .unwrap_err()
                .contains("does not offer")
        );
    }
}
