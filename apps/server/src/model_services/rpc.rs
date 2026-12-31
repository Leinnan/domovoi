//! The `modelServices.*` routes.

use crate::state::ConnCtx;
use domovoi_model::typed::{
    ModelServiceBalanceRefreshInput, ModelServiceDiscoverInput, ModelServiceRemoveInput,
    ModelServiceSaveInput, ModelServiceSetDefaultInput, ModelServiceTarget,
    ModelServiceUsageRefreshInput,
};
use domovoi_rpc::Router;
use std::sync::Arc;

/// Tells clients the provider list changed: services add models to pickers.
pub async fn publish(state: &crate::state::SharedState) {
    let snapshot = state.providers.snapshot().await;
    let _ = state.provider_updates.send(snapshot);
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary(
        "modelServices.list",
        |ctx: Arc<ConnCtx>, _: serde::de::IgnoredAny| async move {
            Ok::<_, String>(super::list(&ctx.state.paths.userdata))
        },
    )
    .unary(
        "modelServices.presets",
        |_ctx: Arc<ConnCtx>, _: serde::de::IgnoredAny| async move {
            Ok::<_, String>(super::presets::list())
        },
    )
    .unary(
        "modelServices.detectLocal",
        |ctx: Arc<ConnCtx>, _: serde::de::IgnoredAny| async move {
            Ok::<_, String>(super::detect_local(&ctx.state.paths.userdata).await)
        },
    )
    .unary(
        "modelServices.save",
        |ctx: Arc<ConnCtx>, input: ModelServiceSaveInput| async move {
            let userdata = ctx.state.paths.userdata.clone();
            let saved = tokio::task::spawn_blocking(move || super::save(&userdata, input))
                .await
                .map_err(|e| e.to_string())??;
            publish(&ctx.state).await;
            Ok::<_, String>(saved)
        },
    )
    .unary(
        "modelServices.remove",
        |ctx: Arc<ConnCtx>, input: ModelServiceRemoveInput| async move {
            let userdata = ctx.state.paths.userdata.clone();
            let remaining =
                tokio::task::spawn_blocking(move || super::remove(&userdata, &input.id))
                    .await
                    .map_err(|e| e.to_string())??;
            publish(&ctx.state).await;
            Ok::<_, String>(remaining)
        },
    )
    .unary(
        "modelServices.test",
        |ctx: Arc<ConnCtx>, input: ModelServiceTarget| async move {
            let result = super::test(&ctx.state.paths.userdata, input).await?;
            publish(&ctx.state).await;
            Ok::<_, String>(result)
        },
    )
    .unary(
        "modelServices.discoverModels",
        |ctx: Arc<ConnCtx>, input: ModelServiceDiscoverInput| async move {
            super::discover(&ctx.state.paths.userdata, input).await
        },
    )
    .unary(
        "modelServices.setDefault",
        |ctx: Arc<ConnCtx>, input: ModelServiceSetDefaultInput| async move {
            let userdata = ctx.state.paths.userdata.clone();
            let listed = tokio::task::spawn_blocking(move || super::set_default(&userdata, input))
                .await
                .map_err(|e| e.to_string())??;
            publish(&ctx.state).await;
            Ok::<_, String>(listed)
        },
    )
    .unary(
        "modelServices.balance.refresh",
        |ctx: Arc<ConnCtx>, input: ModelServiceBalanceRefreshInput| async move {
            let userdata = &ctx.state.paths.userdata;
            match input.id {
                Some(id) => super::balance::request(userdata, &id, super::balance::Trigger::Manual),
                None => super::balance::request_all(userdata, super::balance::Trigger::Usage),
            }
            Ok::<_, String>(super::list(userdata))
        },
    )
    .unary(
        "modelServices.usage.refresh",
        |ctx: Arc<ConnCtx>, input: ModelServiceUsageRefreshInput| async move {
            let userdata = &ctx.state.paths.userdata;
            match input.id {
                Some(id) => super::usage::request(userdata, &id, super::usage::Trigger::Manual),
                None => super::usage::request_all(userdata, super::usage::Trigger::Usage),
            }
            Ok::<_, String>(super::list(userdata))
        },
    )
}
