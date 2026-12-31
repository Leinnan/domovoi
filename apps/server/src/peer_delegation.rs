//! Delegating a task to a linked machine (t3code `peer/RemoteDelegation.ts`,
//! `delegated_task.remote.*`): `delegate_task` with `target.environmentId`
//! runs the task in a new thread on that machine, and the thread that
//! delegated it hears back here as it does from a task of its own.
//!
//! - **There** (the peer), under [`PEER_ROOT`], for a full-access link over
//!   iroh only: `POST` launches the task's thread (one per request id, so a
//!   retry starts nothing twice) in the project named or the one that is a
//!   checkout of the same repository, `GET /{threadId}` reads it as
//!   `task_status` does, `POST /{threadId}/cancel` stops it, and
//!   `GET /capabilities` lists its models as `orchestrator_capabilities`
//!   does. A machine reads and stops only the tasks it started. The peer
//!   holds the task to its own billing guard: the caller says whether a
//!   person is behind the work, and the peer never widens it.
//! - **Here** (the caller): each task is kept in
//!   `<userdata>/remote-delegations.json` (owner-only) as `remote:<id>`, and
//!   a follower started at boot reads each open one, from every 2 s while it
//!   works up to every 5 min while its machine does not answer (no news, not
//!   a failure). When it ends, the outcome is posted into the thread that
//!   delegated it ([`crate::mcp::report_to_parent`]); three defects in a row
//!   (the link gone, the task's thread gone, an answer this version does not
//!   read) fail it.
//!
//! Limits: no worktree isolation there (it runs in that machine's checkout,
//! as t3code's); the task's thread opens only on a client that knows that
//! machine.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the MCP wire and the peer route's JSON: task targets and task states"
)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use domovoi_model::mentions::REMOTE_TASK_PREFIX;
use domovoi_model::typed::{
    Actor, CreationSource, InitialMessage, InteractionMode, LinkedThread, ModelSelection,
    RuntimeMode, ThreadLaunchInput, WorkspaceStrategy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer_links::Access;
use crate::rpc::admin_failure::{Failure, PeerLinkReason};
use crate::state::{AppState, SharedState};
use crate::time_fmt::now_millis;

pub const PEER_ROOT: &str = "/api/domovoi/peer/delegations/v1";
/// How long a call to the machine may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The first wait between reads of a task, and the longest while it works.
const FIRST_DELAY_MS: u64 = 2_000;
const WORKING_DELAY_MS: u64 = 30_000;
/// The longest wait while its machine does not answer.
const SILENT_DELAY_MS: u64 = 5 * 60_000;
/// Defects in a row that fail a task.
const MAX_DEFECTS: u32 = 3;
pub const NOT_YOURS: &str = "Not a task this machine delegated.";
/// The thread ids of tasks a machine delegated: `…:remote-delegate:<endpoint>:<request>`.
const THREAD_MARK: &str = ":remote-delegate:";

// ---- There: the machine that runs the task ----

/// What a machine asks a linked one to run.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// The caller's id for the request: the same one starts nothing twice.
    pub request_id: String,
    pub task: String,
    pub title: String,
    /// The project there; else the one that is a checkout of `repository`.
    #[serde(default)]
    pub project_id: Option<String>,
    /// The caller's repository (its canonical key).
    #[serde(default)]
    pub repository: Option<String>,
    /// `delegate_task`'s target: providerInstanceId, model, modelService, options.
    #[serde(default)]
    pub target: Value,
    /// The caller's own model, for a target that names none.
    pub fallback: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    /// Whether a person is behind the caller's work.
    #[serde(default)]
    pub attended: bool,
    /// The thread that delegated it, on the caller.
    pub parent: LinkedThread,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launched {
    pub thread_id: String,
    pub title: String,
    pub project_id: String,
}

/// Why the machine refused a call, as the route answers it.
#[derive(Debug)]
pub enum Refusal {
    /// Not one of the caller's tasks (403).
    NotYours,
    /// No such thread (404).
    Missing,
    /// The request cannot be run as asked (422), with why.
    Invalid(String),
}

fn thread_for(project: &str, endpoint: &str, request: &str) -> String {
    format!(
        "thread:project:{project}{THREAD_MARK}{}",
        domovoi_model::enc(&format!("{endpoint}:{request}"))
    )
}

/// Whether `thread_id` is a task the machine with `endpoint` delegated.
fn started_by(thread_id: &str, endpoint: &str) -> bool {
    thread_id
        .rsplit_once(THREAD_MARK)
        .is_some_and(|(_, rest)| rest.starts_with(&domovoi_model::enc(&format!("{endpoint}:"))))
}

/// Starts the task's thread here for the machine with `endpoint`.
pub async fn launch(state: &AppState, endpoint: &str, input: Launch) -> Result<Launched, Refusal> {
    if input.task.trim().is_empty() {
        return Err(Refusal::Invalid("The task is empty.".into()));
    }
    if input.request_id.is_empty() || input.request_id.len() > 256 {
        return Err(Refusal::Invalid(
            "The request id is missing or too long.".into(),
        ));
    }
    let project = project_for(
        state,
        input.project_id.as_deref(),
        input.repository.as_deref(),
    )
    .await
    .map_err(Refusal::Invalid)?;
    let thread_id = thread_for(&project, endpoint, &input.request_id);
    if let Ok(Some(existing)) = state.store.app_thread(&thread_id) {
        return Ok(Launched {
            thread_id,
            title: existing.title,
            project_id: project,
        });
    }
    // The caller's own service is its own: here its model runs on this machine's default.
    let mut fallback = input.fallback;
    fallback.model_service = None;
    let model = crate::mcp::resolve_model(state, fallback, &json!({ "target": input.target }))
        .await
        .map_err(Refusal::Invalid)?;
    let launch = ThreadLaunchInput {
        command_id: format!("peer-delegate:{thread_id}").into(),
        creation_source: Some(CreationSource::Mcp),
        thread_id: Some(thread_id.as_str().into()),
        reuse_existing_thread: None,
        project_id: project.as_str().into(),
        title: input.title.clone(),
        generate_title: None,
        model_selection: model,
        runtime_mode: input.runtime_mode,
        interaction_mode: input.interaction_mode,
        workspace_strategy: WorkspaceStrategy::Root { branch: None },
        initial_message: Some(InitialMessage {
            message_id: None,
            text: input.task,
            context: None,
            attachments: vec![],
            output_schema: None,
        }),
        issue: None,
        created_by: Some(Actor::Agent),
        delegated_from: Some(input.parent),
    };
    state
        .orchestrator
        .launch_thread_attended(launch, input.attended)
        .await
        .map_err(|e| Refusal::Invalid(e.to_string()))?;
    Ok(Launched {
        thread_id,
        title: input.title,
        project_id: project,
    })
}

/// The project a task runs in: the one named, else the only one that is a
/// checkout of `repository`.
async fn project_for(
    state: &AppState,
    project_id: Option<&str>,
    repository: Option<&str>,
) -> Result<String, String> {
    if let Some(id) = project_id {
        return match state.store.get_project(id) {
            Ok(Some(p)) if p.archived_at.is_none() => Ok(p.id),
            _ => Err(format!("There is no project {id} on this machine.")),
        };
    }
    let Some(repository) = repository else {
        return Err("Name the project there (target.projectId): the task's project has no Git remote to find it by.".into());
    };
    let mut found = vec![];
    for project in state
        .store
        .people_projects()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|p| p.archived_at.is_none())
    {
        if crate::vcs::repository_identity(&project.workspace_root)
            .await
            .is_some_and(|i| i.canonical_key == repository)
        {
            found.push(project);
        }
    }
    match found.as_slice() {
        [only] => Ok(only.id.clone()),
        [] => Err("No project on that machine is a checkout of this repository. Open it there first, or pass target.projectId (thread_list with environmentId shows its projects).".into()),
        several => Err(format!(
            "Several projects on that machine are checkouts of this repository: {}. Pass target.projectId.",
            several
                .iter()
                .map(|p| format!("{} ({})", p.id, p.title))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// A task the machine with `endpoint` delegated, as `task_status` reads it.
pub fn status(state: &AppState, endpoint: &str, thread_id: &str) -> Result<Value, Refusal> {
    if !started_by(thread_id, endpoint) {
        return Err(Refusal::NotYours);
    }
    let thread = state
        .store
        .app_thread(thread_id)
        .ok()
        .flatten()
        .filter(|t| t.deleted_at.is_none())
        .ok_or(Refusal::Missing)?;
    crate::mcp::task_report(&state.store, thread_id, &thread.title).map_err(Refusal::Invalid)
}

/// Stops a task the machine with `endpoint` delegated.
pub async fn cancel(
    state: &AppState,
    endpoint: &str,
    thread_id: &str,
    reason: Option<String>,
) -> Result<Value, Refusal> {
    status(state, endpoint, thread_id)?;
    crate::mcp::stop_task(state, thread_id, reason)
        .await
        .map_err(Refusal::Invalid)
}

// ---- Here: the machine that delegated it ----

/// A task delegated to a linked machine, followed here until it ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    /// `remote:<id>`, what `delegate_task` answered.
    pub task_id: String,
    pub environment_id: String,
    /// The machine's name when it was delegated.
    pub machine: String,
    pub remote_thread_id: String,
    pub parent_thread_id: String,
    /// The request the machine knows it by (`clientRequestId`, or new).
    pub request_id: String,
    pub title: String,
    pub attended: bool,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub defects: u32,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub next_read_ms: i64,
}

static WRITE: Mutex<()> = Mutex::new(());

fn file(state: &AppState) -> PathBuf {
    state.paths.userdata.join("remote-delegations.json")
}

fn read(state: &AppState) -> Vec<Remote> {
    std::fs::read(file(state))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_all(state: &AppState, rows: &[Remote]) -> Result<(), String> {
    let path = file(state);
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
    crate::remote::write_private(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Keeps `row` (replacing the one with its task id); finished ones are
/// dropped after a day's worth of newer ones.
fn save(state: &AppState, row: &Remote) -> Result<(), String> {
    let _guard = crate::util::locked(&WRITE);
    let mut rows = read(state);
    match rows.iter_mut().find(|r| r.task_id == row.task_id) {
        Some(existing) => *existing = row.clone(),
        None => rows.push(row.clone()),
    }
    let done = rows.iter().filter(|r| r.done).count();
    if done > 500 {
        let mut drop = done - 500;
        rows.retain(|r| {
            let keep = !r.done || drop == 0;
            if !keep {
                drop -= 1;
            }
            keep
        });
    }
    write_all(state, &rows)
}

/// The task `task_id` that `parent` delegated.
fn delegated_by(state: &AppState, task_id: &str, parent: &str) -> Result<Remote, String> {
    read(state)
        .into_iter()
        .find(|r| r.task_id == task_id && r.parent_thread_id == parent)
        .ok_or_else(|| format!("{task_id} is not a task you delegated."))
}

/// An address and token for a full-access link to `environment_id`.
async fn reach(
    state: &AppState,
    environment_id: &str,
) -> Result<(crate::peer_links::PeerLink, String, String), Failure> {
    let links = crate::peer_links::links(state)?;
    let (link, origin, token) = links.resolve(state, environment_id).await?;
    if link.access != Access::FullAccess {
        return Err(Failure::PeerLink {
            reason: PeerLinkReason::Incompatible,
            message: format!(
                "The link to {} is read-only: delegating a task there needs a full-access link. Ask the user to link it again with full access.",
                link.label
            ),
            answered_as: None,
        });
    }
    Ok((link, origin, token))
}

/// What a machine's answer says, or why there is none.
enum Answer {
    Value(Value),
    /// It did not answer: no news.
    Silent,
    /// It answered, and not with the task (gone, refused, unreadable).
    Defect(String),
}

async fn ask(request: reqwest::RequestBuilder, machine: &str) -> Answer {
    let Ok(reply) = request.timeout(CALL_TIMEOUT).send().await else {
        return Answer::Silent;
    };
    let status = reply.status().as_u16();
    if reply.status().is_success() {
        return match reply.json::<Value>().await {
            Ok(value) => Answer::Value(value),
            Err(_) => Answer::Defect(format!(
                "{machine} answered in a shape this version does not read."
            )),
        };
    }
    let text = reply.text().await.unwrap_or_default();
    Answer::Defect(match status {
        401 | 403 if text.is_empty() || text.starts_with('{') => {
            format!("{machine} refused: the link does not allow it.")
        }
        404 => format!(
            "{machine} has no such task (its thread was deleted, or it does not delegate tasks)."
        ),
        _ if !text.is_empty() && text.len() < 2_000 => text,
        _ => format!("{machine} answered with HTTP {status}."),
    })
}

/// `delegate_task` with `target.environmentId`: starts the task there and
/// follows it here.
pub(crate) async fn delegate(
    c: &crate::mcp::Call<'_>,
    environment_id: &str,
) -> Result<Value, String> {
    if c.args["isolation"] == "worktree" {
        return Err("A task on a linked machine runs in that machine's checkout: isolation \"worktree\" is only for tasks here.".into());
    }
    if !c.args["outputSchema"].is_null() {
        return Err("A linked machine cannot return a result as data yet: ask for it in `task`, without outputSchema.".into());
    }
    let task = c.required("task")?;
    let (link, origin, token) = reach(c.state, environment_id)
        .await
        .map_err(|e| e.to_string())?;
    let mut target = c.args.get("target").cloned().unwrap_or(Value::Null);
    let project_id = target["projectId"].as_str().map(str::to_owned);
    if let Some(fields) = target.as_object_mut() {
        fields.remove("environmentId");
        fields.remove("projectId");
    }
    let repository = match project_id {
        Some(_) => None,
        None => {
            let folder = c
                .caller
                .thread
                .worktree_path
                .clone()
                .or_else(|| c.project_folder());
            match folder {
                Some(folder) => crate::vcs::repository_identity(&folder)
                    .await
                    .map(|identity| identity.canonical_key),
                None => None,
            }
        }
    };
    let request_id = match c.str("clientRequestId") {
        Some(key) => format!("{}:{key}", c.caller.thread_id),
        None => crate::util::new_uuid(),
    };
    let title = c.str("title").unwrap_or_else(|| {
        crate::adapters::subagents::child_title("Delegated task", None, &task, 1)
    });
    let attended = c.attended();
    let launch = Launch {
        request_id: request_id.clone(),
        task,
        title,
        project_id,
        repository,
        target,
        fallback: c.caller.thread.model_selection.clone(),
        runtime_mode: serde_json::from_value(c.args["runtimeMode"].clone())
            .unwrap_or_else(|_| c.caller.thread.runtime_mode.clone()),
        interaction_mode: serde_json::from_value(c.args["interactionMode"].clone())
            .unwrap_or(InteractionMode::Default),
        attended,
        parent: LinkedThread {
            environment_id: c.state.environment.environment_id.as_str().into(),
            thread_id: c.caller.thread_id.as_str().into(),
            title: c.caller.thread.title.clone(),
        },
    };
    let request = crate::peer_links::http()
        .post(format!("{origin}{PEER_ROOT}"))
        .bearer_auth(&token)
        .json(&launch);
    let launched: Launched = match ask(request, &link.label).await {
        Answer::Value(value) => serde_json::from_value(value)
            .map_err(|_| format!("{} did not say which thread it started.", link.label))?,
        Answer::Silent => return Err(format!("{} did not answer.", link.label)),
        Answer::Defect(why) => return Err(why),
    };
    // A retried request is the task already followed.
    let existing = read(c.state)
        .into_iter()
        .find(|r| r.environment_id == environment_id && r.remote_thread_id == launched.thread_id);
    let remote = match existing {
        Some(remote) => remote,
        None => {
            let remote = Remote {
                task_id: format!("{REMOTE_TASK_PREFIX}{}", crate::util::new_uuid()),
                environment_id: environment_id.to_owned(),
                machine: link.label.clone(),
                remote_thread_id: launched.thread_id.clone(),
                parent_thread_id: c.caller.thread_id.clone(),
                request_id,
                title: launched.title.clone(),
                attended,
                done: false,
                defects: 0,
                delay_ms: FIRST_DELAY_MS,
                next_read_ms: now_millis() + FIRST_DELAY_MS as i64,
            };
            save(c.state, &remote)?;
            remote
        }
    };
    let started = json!({ "taskId": remote.task_id, "environmentId": environment_id, "machine": remote.machine,
        "remoteThreadId": remote.remote_thread_id, "projectId": launched.project_id, "title": remote.title, "workState": "working" });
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
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        let status = read_task(c.state, &remote).await;
        let ended = !matches!(&status, Ok(s) if s["workState"] == "working"
            && s["hasPendingQuestion"] != true && s["pendingApproval"] != true);
        if ended || tokio::time::Instant::now() >= deadline {
            let mut out = status?;
            out["timedOut"] = json!(!ended);
            return Ok(out);
        }
    }
}

/// `task_status` or `task_cancel` of a `remote:` task.
pub(crate) async fn task(
    c: &crate::mcp::Call<'_>,
    task_id: &str,
    cancel: bool,
) -> Result<Value, String> {
    let remote = delegated_by(c.state, task_id, &c.caller.thread_id)?;
    if !cancel {
        return read_task(c.state, &remote).await;
    }
    let (link, origin, token) = reach(c.state, &remote.environment_id)
        .await
        .map_err(|e| e.to_string())?;
    let request = crate::peer_links::http()
        .post(format!(
            "{origin}{PEER_ROOT}/{}/cancel",
            crate::util::encode_uri_component(&remote.remote_thread_id)
        ))
        .bearer_auth(&token)
        .json(&json!({ "reason": c.str("reason") }));
    match ask(request, &link.label).await {
        Answer::Value(mut value) => Ok({
            value["taskId"] = json!(remote.task_id);
            value
        }),
        Answer::Silent => Err(format!("{} did not answer.", link.label)),
        Answer::Defect(why) => Err(why),
    }
}

/// The task's state as its machine reports it, named as it is here.
async fn read_task(state: &AppState, remote: &Remote) -> Result<Value, String> {
    let (link, origin, token) = reach(state, &remote.environment_id)
        .await
        .map_err(|e| e.to_string())?;
    match status_there(&origin, &token, remote, &link.label).await {
        Answer::Value(value) => Ok(value),
        Answer::Silent => Err(format!("{} did not answer.", link.label)),
        Answer::Defect(why) => Err(why),
    }
}

async fn status_there(origin: &str, token: &str, remote: &Remote, machine: &str) -> Answer {
    let request = crate::peer_links::http()
        .get(format!(
            "{origin}{PEER_ROOT}/{}",
            crate::util::encode_uri_component(&remote.remote_thread_id)
        ))
        .bearer_auth(token);
    match ask(request, machine).await {
        Answer::Value(mut value) => {
            value["taskId"] = json!(remote.task_id);
            value["childThreadId"] = Value::Null;
            value["remoteThreadId"] = json!(remote.remote_thread_id);
            value["environmentId"] = json!(remote.environment_id);
            value["machine"] = json!(machine);
            Answer::Value(value)
        }
        other => other,
    }
}

/// `orchestrator_capabilities` with `environmentId`: the models there.
pub(crate) async fn capabilities_there(
    c: &crate::mcp::Call<'_>,
    environment_id: &str,
) -> Result<Value, String> {
    let (link, origin, token) = reach(c.state, environment_id)
        .await
        .map_err(|e| e.to_string())?;
    let query = c
        .str("search")
        .map(|s| format!("?search={}", crate::util::encode_uri_component(&s)))
        .unwrap_or_default();
    let request = crate::peer_links::http()
        .get(format!("{origin}{PEER_ROOT}/capabilities{query}"))
        .bearer_auth(&token);
    match ask(request, &link.label).await {
        Answer::Value(mut value) => {
            value["environmentId"] = json!(environment_id);
            value["machine"] = json!(link.label);
            Ok(value)
        }
        Answer::Silent => Err(format!("{} did not answer.", link.label)),
        Answer::Defect(why) => Err(why),
    }
}

/// Follows the open tasks from boot until the server stops.
pub fn spawn(state: SharedState) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                _ = ticks.tick() => {}
            }
            if !crate::orchestration::recovery::recovered() {
                continue;
            }
            let now = now_millis();
            let due: Vec<Remote> = read(&state)
                .into_iter()
                .filter(|r| !r.done && r.next_read_ms <= now)
                .collect();
            for remote in due {
                follow(&state, remote).await;
            }
        }
    });
}

/// What one read of a task decides.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Read it again after this long.
    Later(u64),
    /// It ended: tell the thread that delegated it.
    Ended,
    /// It failed after defects in a row, with why.
    Failed(String),
}

fn next_step(remote: &mut Remote, answer: &Answer) -> Next {
    match answer {
        Answer::Value(status) if status["workState"] == "working" => {
            remote.defects = 0;
            Next::Later((remote.delay_ms.max(FIRST_DELAY_MS) * 2).min(WORKING_DELAY_MS))
        }
        Answer::Value(_) => Next::Ended,
        Answer::Silent => {
            Next::Later((remote.delay_ms.max(FIRST_DELAY_MS) * 2).min(SILENT_DELAY_MS))
        }
        Answer::Defect(why) => {
            remote.defects += 1;
            if remote.defects >= MAX_DEFECTS {
                Next::Failed(why.clone())
            } else {
                Next::Later((remote.delay_ms.max(FIRST_DELAY_MS) * 2).min(WORKING_DELAY_MS))
            }
        }
    }
}

async fn follow(state: &AppState, mut remote: Remote) {
    let answer = match reach(state, &remote.environment_id).await {
        Ok((link, origin, token)) => status_there(&origin, &token, &remote, &link.label).await,
        Err(Failure::PeerLink {
            reason: PeerLinkReason::Unreachable,
            ..
        }) => Answer::Silent,
        Err(e) => Answer::Defect(e.to_string()),
    };
    let text = match (next_step(&mut remote, &answer), &answer) {
        (Next::Later(delay), _) => {
            remote.delay_ms = delay;
            remote.next_read_ms = now_millis() + delay as i64;
            if let Err(error) = save(state, &remote) {
                tracing::warn!(%error, "Could not keep a delegated task's state");
            }
            return;
        }
        (Next::Ended, Answer::Value(status)) => {
            let mut text = crate::mcp::completion_message(
                &remote.title,
                &remote.task_id,
                status["workState"].as_str().unwrap_or("stopped"),
                status["summary"].as_str(),
                None,
            );
            text.push_str(&format!("\n\nIt ran on {}.", remote.machine));
            text
        }
        (Next::Ended, _) => return,
        (Next::Failed(why), _) => format!(
            "Delegated task \"{}\" ({}) on {} could not be followed: {why}",
            remote.title, remote.task_id, remote.machine
        ),
    };
    if let Err(error) = crate::mcp::report_to_parent(
        &state.orchestrator,
        &remote.parent_thread_id,
        &remote.task_id,
        None,
        text,
        remote.attended.then_some(true),
    )
    .await
    {
        tracing::info!(task = %remote.task_id, "remote task outcome not delivered: {error}");
    }
    remote.done = true;
    if let Err(error) = save(state, &remote) {
        tracing::warn!(%error, "Could not keep a delegated task's state");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote() -> Remote {
        Remote {
            task_id: "remote:1".into(),
            environment_id: "env-b".into(),
            machine: "Box".into(),
            remote_thread_id: "thread:project:p:remote-delegate:x".into(),
            parent_thread_id: "t1".into(),
            request_id: "r".into(),
            title: "Build".into(),
            attended: true,
            done: false,
            defects: 0,
            delay_ms: FIRST_DELAY_MS,
            next_read_ms: 0,
        }
    }

    #[test]
    fn a_machine_reads_only_the_tasks_it_started() {
        let id = thread_for("p1", "abc123", "t1:retry");
        assert_eq!(id, "thread:project:p1:remote-delegate:abc123%3At1%3Aretry");
        assert!(started_by(&id, "abc123"));
        assert!(!started_by(&id, "abc12"));
        assert!(!started_by(&id, "other"));
        assert!(!started_by(
            "thread:project:p1:delegate:abc123%3Ax",
            "abc123"
        ));
        // A request id cannot forge the mark: its colons are encoded.
        let forged = thread_for("p1", "evil", ":remote-delegate:abc123:x");
        assert!(!started_by(&forged, "abc123"));
    }

    #[test]
    fn a_silent_machine_is_no_news_and_three_defects_fail_a_task() {
        let mut r = remote();
        let working = Answer::Value(json!({ "workState": "working" }));
        assert_eq!(next_step(&mut r, &working), Next::Later(4_000));
        r.delay_ms = 20_000;
        assert_eq!(next_step(&mut r, &working), Next::Later(WORKING_DELAY_MS));
        r.delay_ms = 200_000;
        assert_eq!(
            next_step(&mut r, &Answer::Silent),
            Next::Later(SILENT_DELAY_MS)
        );
        assert_eq!(r.defects, 0);
        for _ in 0..2 {
            assert!(matches!(
                next_step(&mut r, &Answer::Defect("gone".into())),
                Next::Later(_)
            ));
        }
        // An answer in between clears them.
        next_step(&mut r, &working);
        assert_eq!(r.defects, 0);
        for _ in 0..2 {
            next_step(&mut r, &Answer::Defect("gone".into()));
        }
        assert_eq!(
            next_step(&mut r, &Answer::Defect("gone".into())),
            Next::Failed("gone".into())
        );
        let done = Answer::Value(json!({ "workState": "result_available" }));
        assert_eq!(next_step(&mut remote(), &done), Next::Ended);
    }

    #[test]
    fn tasks_are_kept_as_the_follower_reads_them() {
        let row = remote();
        let text = serde_json::to_value(&row).unwrap();
        assert_eq!(text["taskId"], "remote:1");
        assert_eq!(text["remoteThreadId"], "thread:project:p:remote-delegate:x");
        let back: Remote = serde_json::from_value(json!({
            "taskId": "remote:1", "environmentId": "env-b", "machine": "Box",
            "remoteThreadId": "x", "parentThreadId": "t1", "requestId": "r",
            "title": "Build", "attended": false
        }))
        .unwrap();
        assert!(!back.done && back.defects == 0 && back.next_read_ms == 0);
    }
}
