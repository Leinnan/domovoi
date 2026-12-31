//! The `tools.*` routes.

use super::{Switch, filled, has_authorization, oauth, pairs, secrets, settings, switches};
use crate::state::{AppState, ConnCtx};
use domovoi_model::typed::{
    AgentMcpServers, AgentToolRow, AgentToolSettings, AgentToolsList, AgentToolsListInput,
    McpAuthState, McpServerAuthInput, McpServerAuths, McpServerRef, McpServerRemoveInput,
    McpServerSaveInput, McpSignInAnswer, McpSignInStarted, McpTransport, ProjectId,
    SkillSwitchInput,
};
use domovoi_rpc::Router;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

async fn blocking<T: Send + 'static>(
    ctx: &ConnCtx,
    work: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let userdata: PathBuf = ctx.state.paths.userdata.clone();
    tokio::task::spawn_blocking(move || work(&userdata))
        .await
        .map_err(|e| e.to_string())?
}

/// The servers and skills a thread's sessions get, or a new thread's.
async fn list(state: &AppState, input: AgentToolsListInput) -> Result<AgentToolsList, String> {
    let thread = match &input.thread_id {
        Some(id) => Some(
            state
                .store
                .app_thread(id.as_str())
                .map_err(|e| e.to_string())?
                .ok_or("Thread not found.")?,
        ),
        None => None,
    };
    let project = thread
        .as_ref()
        .map(|thread| thread.project_id.clone())
        .or(input.project_id);
    let own = thread
        .as_ref()
        .and_then(|thread| thread.tool_overrides.as_ref());
    let settings = super::settings(&state.paths.userdata)?;
    let (servers, mut switched) = switches(&settings, project.as_ref(), own);
    let row = |name: String, detail: String, switch: Switch| AgentToolRow {
        name,
        detail,
        settings_enabled: switch.settings,
        switched: switch.thread,
        enabled: switch.enabled,
    };
    let mcp_servers = servers
        .into_iter()
        .map(|(name, (switch, transport, _))| row(name, transport.summary(), switch))
        .collect();
    // The agents' own lists, each skill once.
    let mut known: BTreeMap<String, (String, String)> = BTreeMap::new();
    for provider in state.providers.snapshot().await {
        for skill in provider.skills.into_iter().flatten() {
            if !skill.enabled {
                continue;
            }
            let detail = skill.short_description.or(skill.description);
            known
                .entry(skill.name.to_lowercase())
                .or_insert((skill.name, detail.unwrap_or_default()));
        }
    }
    let mut skills: Vec<AgentToolRow> = vec![];
    for (name, detail) in known.into_values() {
        let key = switched
            .keys()
            .find(|switched| switched.eq_ignore_ascii_case(&name))
            .cloned();
        let switch = key.and_then(|key| switched.remove(&key)).unwrap_or(Switch {
            settings: true,
            thread: None,
            enabled: true,
        });
        skills.push(row(name, detail, switch));
    }
    // One switched off that no agent lists any more can still be put back.
    for (name, switch) in switched {
        skills.push(row(name, String::new(), switch));
    }
    skills.sort_by_key(|skill| skill.name.to_lowercase());
    Ok(AgentToolsList {
        mcp_servers,
        skills,
    })
}

/// A server at a URL as the settings have it for `project`.
struct Remote {
    url: String,
    headers: Vec<(String, String)>,
    /// It sends an `Authorization` header of its own.
    keyed: bool,
    client_id: Option<String>,
    key: oauth::Key,
}

/// The servers at a URL that `project`'s threads get, by name. One whose
/// values are not all there is left out.
fn remotes(
    userdata: &Path,
    project: Option<&ProjectId>,
) -> Result<BTreeMap<String, Remote>, String> {
    let settings = settings(userdata)?;
    let environment = |name: &str| std::env::var(name).ok();
    let (servers, _) = switches(&settings, project, None);
    let mut remotes = BTreeMap::new();
    for (name, (_, transport, in_project)) in servers {
        let scope = project.filter(|_| in_project);
        let values = secrets(userdata, scope, &name);
        let Ok(McpTransport::Http { url, headers }) = filled(transport, &values, &environment)
        else {
            continue;
        };
        let own = match scope {
            Some(id) => settings.projects.get(id).map(|own| &own.mcp_servers),
            None => Some(&settings.mcp_servers),
        };
        let remote = Remote {
            keyed: has_authorization(&headers),
            headers: pairs(&headers),
            client_id: own
                .and_then(|own| own.get(&name))
                .and_then(|entry| entry.oauth_client_id.clone()),
            key: oauth::Key::new(userdata, scope, &name),
            url,
        };
        remotes.insert(name, remote);
    }
    Ok(remotes)
}

async fn remote(ctx: &ConnCtx, project: Option<ProjectId>, name: String) -> Result<Remote, String> {
    blocking(ctx, move |dir| {
        remotes(dir, project.as_ref())?
            .remove(&name)
            .ok_or_else(|| {
                format!("There is no server at a URL called {name} with all its values.")
            })
    })
    .await
}

async fn sign_in(ctx: &ConnCtx, input: McpServerRef) -> Result<McpSignInStarted, String> {
    let name = input.name.clone();
    let server = remote(ctx, input.project_id, input.name).await?;
    if server.keyed {
        return Err(format!(
            "{name} is sent its own Authorization header. Remove it to sign in instead."
        ));
    }
    oauth::start(
        server.key,
        &name,
        &server.url,
        &server.headers,
        server.client_id,
    )
    .await
}

/// Which servers ask for a sign-in, and which have one.
async fn server_auth(ctx: &ConnCtx, input: McpServerAuthInput) -> Result<McpServerAuths, String> {
    let servers = blocking(ctx, move |dir| remotes(dir, input.project_id.as_ref())).await?;
    let states = servers.into_iter().map(|(name, server)| async move {
        let state = if server.keyed {
            McpAuthState::None
        } else {
            match oauth::state(&server.key, &server.url) {
                Some(state) => state,
                None => oauth::asks(&server.url, &server.headers).await,
            }
        };
        (name, state)
    });
    Ok(McpServerAuths {
        servers: futures::future::join_all(states)
            .await
            .into_iter()
            .collect(),
    })
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary(
        "tools.settings",
        |ctx: Arc<ConnCtx>, _: serde::de::IgnoredAny| async move {
            blocking(&ctx, super::settings).await
        },
    )
    .unary(
        "tools.list",
        |ctx: Arc<ConnCtx>, input: AgentToolsListInput| async move { list(&ctx.state, input).await },
    )
    .unary(
        "tools.saveServer",
        |ctx: Arc<ConnCtx>, input: McpServerSaveInput| async move {
            blocking(&ctx, move |dir| super::save(dir, input)).await
        },
    )
    .unary(
        "tools.removeServer",
        |ctx: Arc<ConnCtx>, input: McpServerRemoveInput| async move {
            blocking(&ctx, move |dir| super::remove(dir, &input)).await
        },
    )
    .unary(
        "tools.setSkill",
        |ctx: Arc<ConnCtx>, input: SkillSwitchInput| async move {
            blocking(&ctx, move |dir| super::set_skill(dir, input)).await
        },
    )
    .unary(
        "tools.signIn",
        |ctx: Arc<ConnCtx>, input: McpServerRef| async move { sign_in(&ctx, input).await },
    )
    .unary(
        "tools.awaitSignIn",
        |ctx: Arc<ConnCtx>, input: McpServerRef| async move {
            let server = remote(&ctx, input.project_id, input.name).await?;
            oauth::finished(&server.key).await
        },
    )
    .unary(
        "tools.completeSignIn",
        |ctx: Arc<ConnCtx>, input: McpSignInAnswer| async move {
            let server = remote(&ctx, input.project_id, input.name).await?;
            oauth::pasted(&server.key, &input.address).await
        },
    )
    .unary(
        "tools.cancelSignIn",
        |ctx: Arc<ConnCtx>, input: McpServerRef| async move {
            let server = remote(&ctx, input.project_id, input.name).await?;
            oauth::cancel(&server.key);
            Ok::<(), String>(())
        },
    )
    .unary(
        "tools.signOut",
        |ctx: Arc<ConnCtx>, input: McpServerRef| async move {
            let server = remote(&ctx, input.project_id, input.name).await?;
            oauth::forget(&server.key);
            Ok::<(), String>(())
        },
    )
    .unary(
        "tools.serverAuth",
        |ctx: Arc<ConnCtx>, input: McpServerAuthInput| async move {
            server_auth(&ctx, input).await
        },
    )
    .unary(
        "tools.agentMcpServers",
        |ctx: Arc<ConnCtx>, _: serde::de::IgnoredAny| async move {
            blocking(&ctx, |dir| {
                let settings: AgentToolSettings = super::settings(dir)?;
                let taken: Vec<String> = settings.mcp_servers.into_keys().collect();
                let env = |name: &str| std::env::var(name).ok();
                let found: AgentMcpServers =
                    super::import::list(&crate::skills::agent_home(), &env, &taken);
                Ok(found)
            })
            .await
        },
    )
}
