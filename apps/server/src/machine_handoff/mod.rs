//! Durable server-to-server thread moves over the linked environments transport.
mod git;

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use domovoi_model::typed::{
    AppThread, InteractionMode, MachineHandoff, MachineHandoffCancel, MachineHandoffDestination,
    MachineHandoffModel, MachineHandoffOptions, MachineHandoffPeer, MachineHandoffPhase as Phase,
    MachineHandoffProject, MachineHandoffQuery, MachineHandoffStart, MachineHandoffTarget,
    MessageRole, RunStatus, ThreadId,
};
use futures::StreamExt;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::agent_sessions::ThreadMessage;
use crate::peer_links::{Access, Status};
use crate::state::{AppState, SharedState};

const MAX_TRANSCRIPT: usize = 4 * 1024 * 1024;
const MAX_MESSAGES: usize = 2_000;
const MAX_MANIFEST: usize = MAX_TRANSCRIPT + 64 * 1024;
pub const MAX_PACKAGE: usize = git::MAX_BUNDLE + MAX_MANIFEST + 4;
pub const PEER_ROOT: &str = "/api/domovoi/peer/thread-handoffs/v1";
const DEFAULT_PROMPT: &str =
    "This thread moved from another machine with its Git work. Continue where it left off.";
const TIMEOUT: Duration = Duration::from_secs(120);
static IMPORTS: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);

#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "_tag", rename = "ThreadHandoffError")]
#[error("{message}")]
pub struct Failure {
    message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { message }
    }
}

impl From<crate::store::StoreError> for Failure {
    fn from(error: crate::store::StoreError) -> Self {
        error.to_string().into()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    repository: String,
    title: String,
    destination: MachineHandoffDestination,
    snapshot: git::Snapshot,
    messages: Vec<ThreadMessage>,
    truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Receipt {
    Missing,
    Committed { thread_id: ThreadId },
    Rejected { message: String },
}

fn checked_id(id: &str) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(id).map_err(|_| "Invalid handoff ID.")?;
    if parsed.hyphenated().to_string() != id {
        return Err("Invalid handoff ID.".into());
    }
    Ok(())
}

pub async fn allowed(state: &AppState) -> Result<(), String> {
    if !crate::peer_links::enabled(state).await {
        return Err(crate::peer_links::disabled_message());
    }
    Ok(())
}

fn source(state: &AppState, id: &ThreadId) -> Result<AppThread, Failure> {
    state
        .store
        .app_thread(id.as_str())?
        .filter(|t| t.deleted_at.is_none())
        .ok_or_else(|| Failure::from("The thread no longer exists.".to_owned()))
}

fn active(state: &AppState, thread: &AppThread) -> Result<bool, String> {
    let tid = thread.id.as_str();
    let outline = state.store.thread_outline(tid).map_err(|e| e.to_string())?;
    if let Some(why) = crate::orchestration::commands::cannot_move(thread, &outline) {
        return Err(why.into());
    }
    let scheduled = state
        .store
        .db()
        .read(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM scheduled_tasks WHERE thread_id = ?1 AND enabled = 1)",
                [tid],
                |row| row.get::<_, bool>(0),
            )
        })
        .map_err(|e| e.to_string())?;
    if scheduled {
        return Err("Disable schedules and webhooks bound to this thread before moving it.".into());
    }
    Ok(outline
        .runs
        .iter()
        .any(|r| crate::orchestration::commands::ACTIVE_RUN.contains(&r.status.as_str())))
}

async fn workspace(
    state: &AppState,
    thread: &AppThread,
) -> Result<(PathBuf, domovoi_model::typed::RepositoryIdentity), String> {
    let project = state
        .store
        .get_project(thread.project_id.as_str())
        .map_err(|e| e.to_string())?
        .ok_or("The source project no longer exists.")?;
    let cwd = thread
        .worktree_path
        .as_deref()
        .unwrap_or(&project.workspace_root);
    git::checkout_root(Path::new(cwd)).await?;
    let identity = crate::vcs::repository_identity(cwd)
        .await
        .ok_or("Handoff requires a Git repository with a recognized remote.")?;
    Ok((PathBuf::from(cwd), identity))
}

async fn resolve(state: &AppState, environment: &str) -> Result<(String, String), String> {
    if environment == state.environment.environment_id {
        return Err("Choose a different environment.".into());
    }
    let peer = crate::peer_links::links(state).map_err(|e| e.to_string())?;
    let (link, origin, token) = peer
        .resolve(state, environment)
        .await
        .map_err(|e| e.to_string())?;
    if link.access != Access::FullAccess {
        return Err("Moving a thread requires a full-access link to the destination.".into());
    }
    Ok((origin, token))
}

async fn target(
    state: &AppState,
    environment: &str,
    repository: &str,
) -> Result<MachineHandoffTarget, String> {
    let (origin, token) = resolve(state, environment).await?;
    let query = crate::util::encode_uri_component(repository);
    let reply = crate::peer_links::http()
        .get(format!("{origin}{PEER_ROOT}/options?repository={query}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(|_| "The destination did not answer the handoff request.")?;
    if !reply.status().is_success() {
        return Err(
            "The destination must support thread handoff and allow Linked environments.".into(),
        );
    }
    reply
        .json()
        .await
        .map_err(|_| "The destination returned unreadable handoff options.".into())
}

fn clone_url(remote: &str) -> Result<String, String> {
    let (host, owner, name) =
        crate::vcs::parse_remote(remote).ok_or("The source remote is not recognized.")?;
    let valid_path = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if owner.split('/').any(|part| !valid_path(part))
        || !valid_path(&name)
        || host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
    {
        return Err("The repository remote cannot be used for automatic cloning.".into());
    }
    if let Ok(url) = url::Url::parse(remote) {
        let port = url
            .port()
            .map_or_else(String::new, |port| format!(":{port}"));
        if url.scheme() == "ssh" && valid_path(url.username()) {
            return Ok(format!(
                "ssh://{}@{host}{port}/{owner}/{name}.git",
                url.username()
            ));
        }
        if url.scheme() == "https" {
            return Ok(format!("https://{host}{port}/{owner}/{name}.git"));
        }
    }
    if !remote.contains("://")
        && let Some((user, _)) = remote.split_once('@')
        && valid_path(user)
    {
        return Ok(format!("{user}@{host}:{owner}/{name}.git"));
    }
    Ok(format!("https://{host}/{owner}/{name}.git"))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneProject {
    repository: String,
    clone_url: String,
}

pub async fn request_clone(
    state: &AppState,
    input: MachineHandoffQuery,
) -> Result<MachineHandoffProject, Failure> {
    let thread = source(state, &input.thread_id)?;
    let (_, identity) = workspace(state, &thread).await?;
    let destination = input
        .environment_id
        .ok_or("Choose a destination first.".to_owned())?;
    let (origin, token) = resolve(state, &destination).await?;
    let requested = CloneProject {
        repository: identity.canonical_key,
        clone_url: clone_url(&identity.locator.remote_url)?,
    };
    let reply = crate::peer_links::http()
        .post(format!("{origin}{PEER_ROOT}/clone"))
        .bearer_auth(token)
        .timeout(TIMEOUT)
        .json(&requested)
        .send()
        .await
        .map_err(|_| "The destination did not respond to the clone request.".to_owned())?;
    if !reply.status().is_success() {
        return Err(reply
            .text()
            .await
            .unwrap_or_else(|_| "The destination refused to clone the project.".into())
            .into());
    }
    reply.json().await.map_err(|_| {
        "The destination did not return the cloned project."
            .to_owned()
            .into()
    })
}

pub async fn clone_project(
    state: &AppState,
    input: CloneProject,
) -> Result<MachineHandoffProject, String> {
    if clone_url(&input.clone_url)? != input.clone_url
        || crate::vcs::parse_remote(&input.clone_url).is_none_or(|(host, owner, name)| {
            format!("{host}/{owner}/{name}").to_lowercase() != input.repository
        })
    {
        return Err("The requested clone URL does not match the repository.".into());
    }
    let _gate = IMPORTS.lock().await;
    if let Some(project) = project_options(state, &input.repository)
        .await
        .map_err(|e| e.to_string())?
        .projects
        .into_iter()
        .next()
    {
        return Ok(project);
    }
    let name = input
        .repository
        .rsplit('/')
        .next()
        .ok_or("The clone has no repository name.")?;
    let root = &state.paths.projects_root;
    tokio::fs::create_dir_all(root)
        .await
        .map_err(|e| e.to_string())?;
    let hash = crate::util::sha256_hex(input.repository.as_bytes());
    let path = root.join(format!(
        "{}-{}",
        name.chars().take(40).collect::<String>(),
        &hash[..12]
    ));
    let owns = crate::vcs::repository_identity(&path.to_string_lossy())
        .await
        .is_some_and(|identity| identity.canonical_key == input.repository);
    if !owns {
        if path.exists() {
            return Err("The destination project directory is already in use.".into());
        }
        let staging = root.join(format!(".handoff-clone-{}", crate::util::new_uuid()));
        if let Err(error) = git::clone_checkout(root, &staging, &input.clone_url).await {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            return Err(error);
        }
        if path.exists() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            return Err("The destination project directory is already in use.".into());
        }
        tokio::fs::rename(staging, &path)
            .await
            .map_err(|e| e.to_string())?;
    }
    let workspace = path.to_string_lossy();
    let identity = crate::vcs::repository_identity(&workspace)
        .await
        .filter(|identity| identity.canonical_key == input.repository)
        .ok_or("The cloned repository does not match the source repository.")?;
    let id = crate::util::new_uuid();
    state
        .store
        .create_project(
            crate::rpc::projects::new_project_shell(
                id.clone(),
                name.to_owned(),
                workspace.into_owned(),
                Some(identity),
            ),
            Some(&format!("handoff-clone:{hash}")),
        )
        .map_err(|e| e.to_string())?;
    Ok(MachineHandoffProject {
        id,
        title: name.to_owned(),
    })
}

pub async fn options(
    state: &AppState,
    input: MachineHandoffQuery,
) -> Result<MachineHandoffOptions, Failure> {
    allowed(state).await?;
    let thread = source(state, &input.thread_id)?;
    let (_, identity) = workspace(state, &thread).await?;
    let clone_url = clone_url(&identity.locator.remote_url).unwrap_or_default();
    let (peers, selected) = if let Some(environment) = input.environment_id {
        (
            vec![],
            Some(target(state, &environment, &identity.canonical_key).await?),
        )
    } else {
        let links = crate::peer_links::links(state).map_err(|e| e.to_string())?;
        let peers = links
            .list(state)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|summary| MachineHandoffPeer {
                environment_id: summary.link.environment_id,
                label: summary.link.label,
                writable: summary.link.access == Access::FullAccess
                    && summary.status == Status::Reachable,
                error: summary.link.last_error,
            })
            .collect();
        (peers, None)
    };
    Ok(MachineHandoffOptions {
        repository: identity.canonical_key,
        clone_url,
        peers,
        target: selected,
    })
}

pub async fn start(
    state: &AppState,
    input: MachineHandoffStart,
) -> Result<MachineHandoff, Failure> {
    allowed(state).await?;
    let mut destination = input.destination;
    let prompt = destination.continuation_prompt.trim();
    if prompt.len() > 16_000 {
        return Err("The handoff continuation prompt is too long."
            .to_owned()
            .into());
    }
    destination.continuation_prompt = if prompt.is_empty() {
        DEFAULT_PROMPT.to_owned()
    } else {
        prompt.to_owned()
    };
    let handoff = {
        let _lock = state
            .orchestrator
            .lock_thread(input.thread_id.as_str())
            .await;
        let mut thread = source(state, &input.thread_id)?;
        if let Some(existing) = thread
            .machine_handoff
            .as_ref()
            .filter(|h| h.locked() || h.phase == Phase::Pending)
        {
            if existing.destination.as_ref() == Some(&destination) {
                return Ok(existing.clone());
            }
            return Err("A move is already in progress for this thread."
                .to_owned()
                .into());
        }
        let proposal = thread
            .machine_handoff
            .as_ref()
            .filter(|h| h.phase == Phase::Proposed);
        if input
            .proposal_id
            .as_ref()
            .is_some_and(|id| proposal.is_none_or(|p| &p.id != id))
        {
            return Err("This handoff proposal is no longer pending."
                .to_owned()
                .into());
        }
        let waiting = active(state, &thread)?;
        if waiting && input.proposal_id.is_none() {
            return Err(
                "Wait for the current turn to finish before moving this thread."
                    .to_owned()
                    .into(),
            );
        }
        if destination.environment_id == state.environment.environment_id {
            return Err("Choose a different environment.".to_owned().into());
        }
        if destination.runtime_mode != thread.runtime_mode
            || destination.interaction_mode != thread.interaction_mode
        {
            return Err(
                "The destination must use the source thread’s runtime and interaction modes."
                    .to_owned()
                    .into(),
            );
        }
        let handoff = MachineHandoff {
            id: proposal.map_or_else(crate::util::new_uuid, |p| p.id.clone()),
            phase: if waiting {
                Phase::Pending
            } else {
                Phase::Preparing
            },
            environment_id: Some(destination.environment_id.clone()),
            continuation_prompt: None,
            destination: Some(destination),
            destination_thread_id: None,
            error: None,
        };
        write(state, &mut thread, Some(handoff.clone()))?;
        handoff
    };
    Ok(handoff)
}

pub async fn cancel(state: &AppState, input: MachineHandoffCancel) -> Result<(), Failure> {
    let _lock = state
        .orchestrator
        .lock_thread(input.thread_id.as_str())
        .await;
    let mut thread = source(state, &input.thread_id)?;
    let Some(handoff) = &thread.machine_handoff else {
        return Ok(());
    };
    if handoff.id != input.handoff_id {
        return Err("The handoff has changed.".to_owned().into());
    }
    if handoff.locked() {
        return Err("The handoff is already being sent or has completed."
            .to_owned()
            .into());
    }
    write(state, &mut thread, None)
}

pub async fn propose(
    state: &AppState,
    id: &str,
    environment_id: Option<String>,
    prompt: Option<String>,
) -> Result<MachineHandoff, Failure> {
    allowed(state).await?;
    let _lock = state.orchestrator.lock_thread(id).await;
    let mut thread = source(state, &id.into())?;
    if thread
        .machine_handoff
        .as_ref()
        .is_some_and(|h| h.locked() || h.phase == Phase::Pending)
    {
        return Err("A move is already in progress for this thread."
            .to_owned()
            .into());
    }
    if prompt.as_ref().is_some_and(|p| p.len() > 16_000) {
        return Err("The handoff continuation prompt is too long."
            .to_owned()
            .into());
    }
    let handoff = MachineHandoff {
        id: crate::util::new_uuid(),
        phase: Phase::Proposed,
        environment_id,
        continuation_prompt: prompt,
        destination: None,
        destination_thread_id: None,
        error: None,
    };
    write(state, &mut thread, Some(handoff.clone()))?;
    Ok(handoff)
}

fn write(
    state: &AppState,
    thread: &mut AppThread,
    handoff: Option<MachineHandoff>,
) -> Result<(), Failure> {
    thread.machine_handoff = handoff;
    thread.updated_at = crate::time_fmt::iso_now().into();
    let event = domovoi_model::typed::EventBody::Thread {
        change: domovoi_model::typed::ThreadChange::MetadataUpdated,
        thread: Box::new(thread.clone()),
    };
    state
        .store
        .append_event(thread.id.as_str(), event, &Default::default())?;
    Ok(())
}

/// The sealed package remains available across a timeout and a restart.
fn outgoing(state: &AppState, id: &str) -> PathBuf {
    state
        .paths
        .userdata
        .join("thread-handoffs")
        .join("outgoing")
        .join(id)
}

async fn outgoing_package(
    state: &AppState,
    thread: &AppThread,
    handoff: &MachineHandoff,
) -> Result<Vec<u8>, String> {
    let destination = handoff
        .destination
        .clone()
        .ok_or("The handoff has no destination.")?;
    let (cwd, identity) = workspace(state, thread).await?;
    if identity.canonical_key != destination.repository {
        return Err(
            "The source repository changed after confirmation. Review the destination again."
                .into(),
        );
    }
    let target = target(state, &destination.environment_id, &identity.canonical_key).await?;
    if !target
        .projects
        .iter()
        .any(|p| p.id == destination.project_id)
        || !selects(&target, &destination)
    {
        return Err("Select a matching project and an available model on the destination.".into());
    }

    let spool = outgoing(state, &handoff.id);
    crate::state::create_private_dir(&spool).map_err(|e| e.to_string())?;
    let snapshot = git::pack(&cwd, &spool, &handoff.id, &identity.locator.remote_name).await?;
    let bundle = tokio::fs::read(git::bundle_path(&spool))
        .await
        .map_err(|e| e.to_string())?;
    let (messages, truncated) = transcript(state, thread.id.as_str())?;
    let manifest = Manifest {
        repository: identity.canonical_key,
        title: thread.title.clone(),
        destination,
        snapshot,
        messages,
        truncated,
    };
    let encoded = encode(&manifest, &bundle)?;
    crate::remote::write_private(&spool.join("package"), &encoded).map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_file(git::bundle_path(&spool)).await;
    Ok(encoded)
}

fn encode(manifest: &Manifest, bundle: &[u8]) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
    if json.len() > MAX_MANIFEST || bundle.len() > git::MAX_BUNDLE {
        return Err("The handoff data exceeds the transfer limit.".into());
    }
    let mut out = Vec::with_capacity(json.len() + bundle.len() + 4);
    out.extend_from_slice(&(json.len() as u32).to_be_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(bundle);
    Ok(out)
}

fn decode(bytes: &[u8]) -> Result<(Manifest, &[u8]), String> {
    let length = bytes
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_be_bytes)
        .ok_or("The handoff has no manifest.")? as usize;
    if length > MAX_MANIFEST
        || bytes.len() <= length + 4
        || bytes.len() - length - 4 > git::MAX_BUNDLE
    {
        return Err("The handoff exceeds the transfer limit or is incomplete.".into());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes[4..4 + length])
        .map_err(|_| "The destination cannot read the handoff manifest.")?;
    if manifest.title.trim().is_empty()
        || manifest.title.len() > 4096
        || manifest.destination.continuation_prompt.trim().is_empty()
        || manifest.destination.continuation_prompt.len() > 16_000
        || manifest.messages.len() > MAX_MESSAGES
        || manifest.messages.iter().any(|m| {
            !matches!(m.role.as_str(), "user" | "assistant")
                || m.created_at.parse::<jiff::Timestamp>().is_err()
        })
        || serde_json::to_vec(&manifest.messages)
            .map_err(|e| e.to_string())?
            .len()
            > MAX_TRANSCRIPT
    {
        return Err("The handoff manifest contains invalid or oversized conversation data.".into());
    }
    Ok((manifest, &bytes[4 + length..]))
}

fn transcript(state: &AppState, tid: &str) -> Result<(Vec<ThreadMessage>, bool), String> {
    let thread = state
        .store
        .load_thread(tid)
        .map_err(|e| e.to_string())?
        .ok_or("The source conversation disappeared.")?;
    let mut messages: Vec<_> = thread
        .messages
        .iter()
        .filter(|m| {
            matches!(m.role, MessageRole::User | MessageRole::Assistant)
                && m.run_id.as_ref().is_none_or(|id| {
                    thread
                        .runs
                        .get(id)
                        .is_some_and(|run| run.status != RunStatus::RolledBack)
                })
        })
        .collect();
    messages.sort_by(|a, b| a.created_at.as_str().cmp(b.created_at.as_str()));
    let mut out = Vec::new();
    let mut bytes = 2;
    let total = messages.len();
    for message in messages.into_iter().rev().take(MAX_MESSAGES) {
        let mut text = message.text.clone();
        if !message.attachments.is_empty() {
            text.push_str("\n[Machine-local attachments are available on the source thread.]");
        }
        let portable = ThreadMessage {
            role: message.role.as_str().to_owned(),
            text,
            created_at: message.created_at.as_str().to_owned(),
        };
        bytes += serde_json::to_vec(&portable)
            .map_err(|e| e.to_string())?
            .len()
            + 1;
        if bytes > MAX_TRANSCRIPT {
            break;
        }
        out.push(portable);
    }
    let truncated = out.len() < total
        || thread.record.history_origin
            == Some(domovoi_model::typed::HistoryOrigin::MachineHandoff)
            && thread.turn_items.iter().any(|item| {
                item.id().as_str() == format!("{}:handoff-truncated", thread.record.id)
            });
    out.reverse();
    Ok((out, truncated))
}

async fn send(
    state: &AppState,
    handoff: &MachineHandoff,
    bytes: Option<Vec<u8>>,
) -> Result<Receipt, String> {
    let environment = handoff
        .environment_id
        .as_deref()
        .ok_or("The handoff has no destination.")?;
    let (origin, token) = resolve(state, environment).await?;
    let route = format!("{origin}{PEER_ROOT}/{}", handoff.id);
    let client = crate::peer_links::http();
    let previous = client
        .get(&route)
        .bearer_auth(&token)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| "Waiting for the destination to confirm the move.")?;
    if !previous.status().is_success() {
        return Err("Waiting for an authorized reply from the destination.".into());
    }
    let receipt: Receipt = previous
        .json()
        .await
        .map_err(|_| "The destination sent an unreadable handoff receipt.")?;
    if !matches!(receipt, Receipt::Missing) {
        return Ok(receipt);
    }
    let bytes =
        bytes.ok_or("The destination has no receipt and the saved package could not be read.")?;
    allowed(state).await?;
    let response = client
        .put(route)
        .bearer_auth(&token)
        .timeout(TIMEOUT)
        .body(bytes)
        .send()
        .await
        .map_err(|_| "The move was sent. Waiting for the destination to confirm it.")?;
    if !response.status().is_success() {
        return Err("Waiting for an authorized handoff receipt from the destination.".into());
    }
    response
        .json()
        .await
        .map_err(|_| "The destination sent an unreadable handoff receipt.".into())
}

async fn save_if_current(
    state: &AppState,
    tid: &ThreadId,
    before: &MachineHandoff,
    after: MachineHandoff,
) -> Result<bool, Failure> {
    let _lock = state.orchestrator.lock_thread(tid.as_str()).await;
    let mut thread = source(state, tid)?;
    if thread.machine_handoff.as_ref() != Some(before) {
        return Ok(false);
    }
    if before != &after {
        write(state, &mut thread, Some(after))?;
    }
    Ok(true)
}

async fn advance(state: &AppState, mut thread: AppThread) -> Result<(), Failure> {
    let Some(mut handoff) = thread.machine_handoff.take() else {
        return Ok(());
    };
    if handoff.phase == Phase::Pending {
        let _lock = state.orchestrator.lock_thread(thread.id.as_str()).await;
        thread = source(state, &thread.id)?;
        if thread.machine_handoff.as_ref() != Some(&handoff) {
            return Ok(());
        }
        match active(state, &thread) {
            Ok(true) => return Ok(()),
            Ok(false) => handoff.phase = Phase::Preparing,
            Err(error) => {
                handoff.phase = Phase::Failed;
                handoff.error = Some(error);
            }
        }
        write(state, &mut thread, Some(handoff.clone()))?;
    }
    let bytes = match handoff.phase {
        Phase::Preparing => match outgoing_package(state, &thread, &handoff).await {
            Ok(bytes) => {
                let mut next = handoff.clone();
                next.phase = Phase::Transferring;
                if !save_if_current(state, &thread.id, &handoff, next.clone()).await? {
                    return Ok(());
                }
                handoff = next;
                Some(bytes)
            }
            Err(error) => {
                let mut next = handoff.clone();
                next.phase = Phase::Failed;
                next.error = Some(error);
                if save_if_current(state, &thread.id, &handoff, next).await? {
                    let _ = tokio::fs::remove_dir_all(outgoing(state, &handoff.id)).await;
                }
                return Ok(());
            }
        },
        Phase::Transferring => tokio::fs::read(outgoing(state, &handoff.id).join("package"))
            .await
            .ok(),
        _ => return Ok(()),
    };
    let mut next = handoff.clone();
    match send(state, &handoff, bytes).await {
        Ok(Receipt::Committed { thread_id }) => {
            next.phase = Phase::Departed;
            next.destination_thread_id = Some(thread_id);
            next.error = None;
        }
        Ok(Receipt::Rejected { message }) => {
            next.phase = Phase::Failed;
            next.error = Some(message);
        }
        Ok(Receipt::Missing) => return Ok(()),
        Err(error) => next.error = Some(error),
    }
    let finished = next.phase != Phase::Transferring;
    if save_if_current(state, &thread.id, &handoff, next).await? && finished {
        let _ = tokio::fs::remove_dir_all(outgoing(state, &handoff.id)).await;
    }
    Ok(())
}

pub fn spawn(state: SharedState) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_secs(2));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                () = state.shutdown.cancelled() => break,
                _ = ticks.tick() => {}
            }
            if !crate::orchestration::recovery::recovered() {
                continue;
            }
            if let Err(error) = observe(&state).await {
                tracing::warn!(%error, "Could not read thread handoffs");
            }
        }
    });
}

async fn observe(state: &SharedState) -> Result<(), Failure> {
    let pending = state
        .store
        .db()
        .read(|c| {
            let mut query = c.prepare_cached(
                "SELECT id FROM threads WHERE deleted = 0 AND
            json_extract(record, '$.machineHandoff.phase') IN ('pending', 'preparing', 'transferring')",
            )?;
            query.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()
        })
        .map_err(crate::store::StoreError::from)?;
    futures::stream::iter(pending)
        .for_each_concurrent(4, |id| {
            let state = Arc::clone(state);
            async move {
                let result =
                    async { advance(&state, source(&state, &id.as_str().into())?).await }.await;
                if let Err(error) = result {
                    tracing::warn!(thread = %id, %error, "Could not advance handoff");
                }
            }
        })
        .await;
    let continuations = state
        .store
        .db()
        .read(|c| {
            let mut query = c.prepare_cached(
                "SELECT e.thread_id FROM thread_entities e JOIN threads t ON t.id = e.thread_id
            WHERE t.deleted = 0 AND e.kind = 'runs' AND json_extract(t.record, '$.historyOrigin') = 'machine_handoff'
            AND json_extract(e.record, '$.ordinal') = 1 AND json_extract(e.record, '$.status') = 'queued'",
            )?;
            query.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()
        })
        .map_err(crate::store::StoreError::from)?;
    for id in continuations {
        let _ = state.orchestrator.start_next_queued(&id).await;
    }
    Ok(())
}

pub async fn project_options(
    state: &AppState,
    repository: &str,
) -> Result<MachineHandoffTarget, Failure> {
    let mut projects = vec![];
    for project in state
        .store
        .people_projects()?
        .into_iter()
        .filter(|p| p.archived_at.is_none())
    {
        // Stored identity can be missing or stale, e.g. after changing a remote.
        if crate::vcs::repository_identity(&project.workspace_root)
            .await
            .is_some_and(|i| i.canonical_key == repository)
        {
            projects.push(MachineHandoffProject {
                id: project.id,
                title: project.title,
            });
        }
    }
    let models = state
        .providers
        .snapshot()
        .await
        .into_iter()
        .filter(|p| {
            p.enabled
                && p.installed
                && crate::policy::current().is_driver_allowed(p.driver.as_str())
        })
        .flat_map(|p| {
            let label = p
                .display_name
                .unwrap_or_else(|| p.instance_id.as_str().to_owned());
            let plan_mode =
                p.show_interaction_mode_toggle != Some(false) && p.driver.as_str() != "pi";
            let runtime_modes = p.supported_runtime_modes.map(|modes| modes.into_parts().0);
            p.models.into_iter().map(move |model| MachineHandoffModel {
                label: format!("{} · {}", label, model.name),
                selection: domovoi_model::typed::ModelSelection {
                    instance_id: p.instance_id.clone(),
                    model: model.slug,
                    options: None,
                    model_service: None,
                },
                driver: p.driver.as_str().to_owned(),
                plan_mode,
                runtime_modes: runtime_modes.clone(),
            })
        })
        .collect();
    Ok(MachineHandoffTarget { projects, models })
}

fn selects(target: &MachineHandoffTarget, dest: &MachineHandoffDestination) -> bool {
    target.models.iter().any(|model| {
        model.selection.instance_id == dest.model_selection.instance_id
            && model.selection.model == dest.model_selection.model
            && (dest.interaction_mode != InteractionMode::Plan || model.plan_mode)
            && model
                .runtime_modes
                .as_ref()
                .is_none_or(|modes| modes.contains(&dest.runtime_mode))
    })
}

fn command_for(peer: &str, id: &str) -> String {
    format!("machine-handoff:{peer}:{id}")
}

pub fn receipt(state: &AppState, peer: &str, id: &str) -> Result<Receipt, String> {
    checked_id(id)?;
    let command = command_for(peer, id);
    if let Some(result) = state
        .orchestrator
        .launch_answered(&command)
        .map_err(|e| e.to_string())?
    {
        return Ok(Receipt::Committed {
            thread_id: result.thread_id,
        });
    }
    let error = state
        .store
        .db()
        .read(|c| {
            c.query_row(
                "SELECT error FROM machine_handoff_imports WHERE command_id = ?1",
                [&command],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?
        .flatten();
    Ok(error.map_or(Receipt::Missing, |message| Receipt::Rejected { message }))
}

pub async fn receive(
    state: &AppState,
    peer: &str,
    id: &str,
    bytes: &[u8],
) -> Result<Receipt, String> {
    checked_id(id)?;
    let command = command_for(peer, id);
    let digest = crate::util::sha256_hex(bytes);
    let _gate = IMPORTS.lock().await;
    let prior = state
        .store
        .db()
        .read(|c| {
            c.query_row(
                "SELECT digest, workspace FROM machine_handoff_imports WHERE command_id = ?1",
                [&command],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    if prior.as_ref().is_some_and(|(known, _)| *known != digest) {
        return Err("A different handoff already uses this ID.".into());
    }
    let result = receipt(state, peer, id)?;
    if !matches!(result, Receipt::Missing) {
        return Ok(result);
    }
    let (manifest, bundle) = match decode(bytes) {
        Ok(value) => value,
        Err(message) => return reject(state, &command, &digest, &message),
    };
    if manifest.destination.environment_id != state.environment.environment_id
        || manifest.destination.repository != manifest.repository
    {
        return reject(
            state,
            &command,
            &digest,
            "The package names a different destination.",
        );
    }
    let worktree_id = &crate::util::sha256_hex(command.as_bytes())[..32];
    let worktrees = state.paths.userdata.join("handoff-worktrees");
    crate::state::create_private_dir(&worktrees).map_err(|e| e.to_string())?;
    let worktree = worktrees.join(worktree_id);
    if let Some((_, workspace)) = &prior {
        git::clean(Path::new(workspace), &worktree, worktree_id).await;
    }
    let dest = &manifest.destination;
    let target = project_options(state, &manifest.repository)
        .await
        .map_err(|e| e.to_string())?;
    if !target.projects.iter().any(|p| p.id == dest.project_id) || !selects(&target, dest) {
        return reject(
            state,
            &command,
            &digest,
            "The destination project or model is unavailable.",
        );
    }
    let Some(project) = state
        .store
        .get_project(&dest.project_id)
        .map_err(|e| e.to_string())?
    else {
        return reject(
            state,
            &command,
            &digest,
            "The destination project was removed.",
        );
    };
    let Some(identity) = crate::vcs::repository_identity(&project.workspace_root)
        .await
        .filter(|i| i.canonical_key == manifest.repository)
    else {
        return reject(
            state,
            &command,
            &digest,
            "The destination repository no longer matches.",
        );
    };
    let workspace = Path::new(&project.workspace_root);
    state
        .store
        .db()
        .with(|c| {
            c.execute(
                "INSERT INTO machine_handoff_imports (command_id, digest, workspace) VALUES (?1, ?2, ?3)
        ON CONFLICT (command_id) DO UPDATE SET workspace = excluded.workspace",
                params![command, digest, project.workspace_root],
            )
        })
        .map_err(|e| e.to_string())?;
    let spool = state
        .paths
        .userdata
        .join("thread-handoffs")
        .join("incoming")
        .join(worktree_id);
    crate::state::create_private_dir(&spool).map_err(|e| e.to_string())?;
    let bundle_path = git::bundle_path(&spool);
    crate::remote::write_private(&bundle_path, bundle).map_err(|e| e.to_string())?;
    let restored = git::restore(
        workspace,
        &worktree,
        &bundle_path,
        worktree_id,
        id,
        &manifest.snapshot,
        &identity.locator.remote_name,
    )
    .await;
    let _ = tokio::fs::remove_dir_all(spool).await;
    if let Err(error) = restored {
        git::clean(workspace, &worktree, worktree_id).await;
        return reject(state, &command, &digest, &error);
    }
    let thread_id = ThreadId::from(format!("thread:handoff:{worktree_id}"));
    let input = domovoi_model::typed::ThreadLaunchInput {
        command_id: command.as_str().into(),
        creation_source: Some(domovoi_model::typed::CreationSource::Server),
        thread_id: Some(thread_id.clone()),
        reuse_existing_thread: None,
        project_id: dest.project_id.as_str().into(),
        title: manifest.title,
        generate_title: Some(false),
        model_selection: dest.model_selection.clone(),
        runtime_mode: dest.runtime_mode.clone(),
        interaction_mode: dest.interaction_mode.clone(),
        workspace_strategy: domovoi_model::typed::WorkspaceStrategy::ExistingWorktree {
            worktree_path: worktree.to_string_lossy().into_owned(),
            branch: Some(git::branch(worktree_id)),
        },
        initial_message: Some(domovoi_model::typed::InitialMessage {
            message_id: Some(format!("{thread_id}:continue").into()),
            text: dest.continuation_prompt.clone(),
            context: None,
            attachments: vec![],
            output_schema: None,
        }),
        issue: None,
        created_by: None,
        delegated_from: None,
    };
    if let Err(error) = state
        .orchestrator
        .launch_machine_handoff(input, &manifest.messages, manifest.truncated)
        .await
    {
        use crate::orchestration::commands::LaunchRefusal;
        if matches!(
            &error,
            LaunchRefusal::Store(_)
                | LaunchRefusal::InitialMessage(crate::orchestration::commands::Refusal::Store(_))
        ) {
            return Err(error.to_string());
        }
        git::clean(workspace, &worktree, worktree_id).await;
        return reject(state, &command, &digest, &error.to_string());
    }
    let _ = state
        .orchestrator
        .start_next_queued(thread_id.as_str())
        .await;
    Ok(Receipt::Committed { thread_id })
}

fn reject(state: &AppState, command: &str, digest: &str, message: &str) -> Result<Receipt, String> {
    state
        .store
        .db()
        .with(|c| {
            c.execute(
                "INSERT INTO machine_handoff_imports (command_id, digest, workspace, error) VALUES (?1, ?2, '', ?3)
        ON CONFLICT (command_id) DO UPDATE SET error = excluded.error",
                params![command, digest, message],
            )
        })
        .map_err(|e| e.to_string())?;
    Ok(Receipt::Rejected {
        message: message.to_owned(),
    })
}

pub fn register(
    r: domovoi_rpc::Router<crate::state::ConnCtx>,
) -> domovoi_rpc::Router<crate::state::ConnCtx> {
    r.unary(
        "threads.handoff.cloneProject",
        |ctx: Arc<crate::state::ConnCtx>, input: MachineHandoffQuery| async move {
            request_clone(&ctx.state, input).await
        },
    )
    .unary(
        "threads.handoff.options",
        |ctx: Arc<crate::state::ConnCtx>, input: MachineHandoffQuery| async move {
            options(&ctx.state, input).await
        },
    )
    .unary(
        "threads.handoff.start",
        |ctx: Arc<crate::state::ConnCtx>, input: MachineHandoffStart| async move {
            start(&ctx.state, input).await
        },
    )
    .unary(
        "threads.handoff.cancel",
        |ctx: Arc<crate::state::ConnCtx>, input: MachineHandoffCancel| async move {
            cancel(&ctx.state, input).await
        },
    )
}
