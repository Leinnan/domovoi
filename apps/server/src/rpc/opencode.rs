//! Read-only OpenCode capability lookups for the composer and context meter.

use crate::adapters::{HOST, Host, opencode::OpenCodeServer};
use crate::state::ConnCtx;
use domovoi_model::typed::{OpenCodeContext, ProviderOptionChoice, ProviderThread};
use domovoi_rpc::Router;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Serialize)]
#[serde(tag = "_tag", rename = "OpenCodeError")]
struct Failure {
    message: String,
}

fn failed(cause: impl std::fmt::Display) -> Failure {
    Failure {
        message: cause.to_string(),
    }
}

async fn server(ctx: &ConnCtx) -> Result<(&'static Arc<Host>, Arc<OpenCodeServer>), Failure> {
    let switches =
        crate::provider_switch::Switches::from_settings(&*ctx.state.settings.read().await);
    if let Some(message) = switches.of("opencode").message("OpenCode") {
        return Err(failed(message));
    }
    let host = HOST
        .get()
        .ok_or_else(|| failed("OpenCode is unavailable."))?;
    let server = host.opencode().await.map_err(failed)?;
    Ok((host, server))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceInput {
    project_id: String,
    thread_id: Option<String>,
}

async fn agents(
    ctx: Arc<ConnCtx>,
    input: WorkspaceInput,
) -> Result<Vec<ProviderOptionChoice>, Failure> {
    let project = ctx
        .state
        .store
        .get_project(&input.project_id)
        .map_err(failed)?
        .ok_or_else(|| failed("Unknown project."))?;
    let (host, server) = server(&ctx).await?;
    let cwd = match input.thread_id {
        Some(id) => {
            let thread = ctx
                .state
                .store
                .app_thread(&id)
                .map_err(failed)?
                .filter(|thread| {
                    thread.project_id.as_str() == input.project_id && thread.deleted_at.is_none()
                })
                .ok_or_else(|| failed("Unknown thread in this project."))?;
            host.thread_cwd(thread.id.as_str()).map_err(failed)?
        }
        None => project.workspace_root,
    };
    server.primary_agents(&cwd).await.map_err(failed)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadInput {
    thread_id: String,
}

async fn context(ctx: Arc<ConnCtx>, input: ThreadInput) -> Result<OpenCodeContext, Failure> {
    let store = &ctx.state.store;
    let thread = store
        .app_thread(&input.thread_id)
        .map_err(failed)?
        .filter(|thread| {
            thread.deleted_at.is_none() && thread.provider_instance_id.as_str() == "opencode"
        })
        .ok_or_else(|| failed("This thread has no OpenCode session."))?;
    let provider = thread
        .active_provider_thread_id
        .ok_or_else(|| failed("This thread has no OpenCode session yet."))?;
    let provider = store
        .record::<ProviderThread>(&input.thread_id, provider.as_str())
        .map_err(failed)?
        .filter(|provider| provider.driver.as_str() == "opencode")
        .ok_or_else(|| failed("This thread has no active OpenCode session."))?;
    let native = provider
        .native_thread_ref
        .and_then(|reference| reference.native_id)
        .ok_or_else(|| failed("This thread has no OpenCode session yet."))?;
    let (_, server) = server(&ctx).await?;
    let mut context = server.context_inspection(&native).await.map_err(failed)?;
    if let Some(Some(usage)) = provider.context_usage {
        context.used_tokens = context
            .used_tokens
            .or(u64::try_from(usage.used_tokens).ok());
        context.max_tokens = context
            .max_tokens
            .or(usage.max_tokens.and_then(|value| u64::try_from(value).ok()));
    }
    Ok(context)
}

pub fn register(router: Router<ConnCtx>) -> Router<ConnCtx> {
    router
        .unary("provider.getOpenCodeAgents", agents)
        .unary("orchestration.getOpenCodeContext", context)
}
