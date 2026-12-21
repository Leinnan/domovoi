//! What every Codex process Domovoi starts has in common (who Domovoi says it
//! is, what it must not inherit, how it is ended), and Codex's current model
//! catalog, queried without creating a thread.
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "Codex model/list JSON-RPC responses"
)]

use super::{choice, select};
use crate::jsonrpc::{Incoming, RpcClient, RpcError, SpawnOptions};
use domovoi_model::typed::{ModelCapabilities, ServerProviderModel};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Who Domovoi says it is to Codex (`initialize`'s `clientInfo.name`). Codex
/// passes it on to OpenAI as the origin of what it requests, and writes it
/// into each session it keeps (`originator`), so it is one name, and
/// Domovoi's own.
pub const CLIENT_NAME: &str = "domovoi";

/// What a Codex session gives the commands it runs, and what says whose
/// requests a Codex makes. A server started from inside one (an agent's
/// shell, a terminal of another app that runs Codex) inherits them, and a
/// Codex given them would count as that session's, or as that app's. No Codex
/// process Domovoi starts sees them. (The names `codex` 0.170 reads.)
pub const REMOVED_ENV: [&str; 3] = [
    "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    "CODEX_THREAD_ID",
    "CODEX_TOOL_CALL_ID",
];

/// How long a Codex process gets to end by itself once its input closes: it
/// may be renewing its sign-in, which a kill would lose.
pub const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// Takes [`REMOVED_ENV`] out of what `cmd`'s process inherits.
pub fn scrub(cmd: &mut tokio::process::Command) {
    for name in REMOVED_ENV {
        cmd.env_remove(name);
    }
}

/// Starts `codex app-server`, which answers on its output until its input closes.
pub(crate) fn spawn(
    exe: &Path,
    log: impl Fn(&str, &Value) + Send + Sync + 'static,
    launch: &Launch,
) -> Result<
    (
        Arc<RpcClient>,
        tokio::sync::mpsc::UnboundedReceiver<Incoming>,
    ),
    RpcError,
> {
    let options = SpawnOptions {
        env: launch.env.clone(),
        remove_env: REMOVED_ENV.iter().map(|n| (*n).to_owned()).collect(),
        ..SpawnOptions::default()
    };
    let mut args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
    args.push("app-server");
    RpcClient::spawn_opts(&exe.to_string_lossy(), &args, None, options, log)
}

/// Process configuration for a Codex worker. Empty means the user's own
/// Codex service and configuration. A custom service sets its provider and
/// model id mapping for this process only; nothing is written to the user's
/// Codex configuration.
#[derive(Clone, Default)]
pub struct Launch {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// A configured model service rather than the user's own Codex.
    pub custom: bool,
}

/// The handshake of every app-server Domovoi starts. `experimental` asks for
/// the parts of the protocol Codex does not promise to keep, which only
/// turns use (a turn's collaboration mode, and the context Domovoi adds to it).
pub(crate) async fn initialize(rpc: &RpcClient, experimental: bool) -> Result<(), String> {
    let mut params = json!({ "clientInfo": { "name": CLIENT_NAME, "title": "Domovoi", "version": crate::wire::environment::SERVER_VERSION } });
    if experimental {
        params["capabilities"] = json!({ "experimentalApi": true });
    }
    rpc.request("initialize", params)
        .await
        .map_err(|e| e.to_string())?;
    rpc.notify("initialized", None)
        .await
        .map_err(|e| e.to_string())
}

/// A short-lived app-server uses the same executable and account as turns.
/// Bound the entire exchange, and end the child on success, error or timeout.
pub(super) async fn discover(exe: &Path) -> Result<Vec<ServerProviderModel>, String> {
    let (rpc, mut events) = spawn(exe, |_, _| {}, &Launch::default()).map_err(|e| e.to_string())?;
    let drain = tokio::spawn(async move { while events.recv().await.is_some() {} });
    let result = match tokio::time::timeout(Duration::from_secs(10), initialize(&rpc, false)).await
    {
        Ok(Ok(())) => {
            let models = tokio::time::timeout(Duration::from_secs(10), list_models(&rpc))
                .await
                .unwrap_or_else(|_| Err("Codex model discovery timed out".to_owned()));
            // The same app-server says who is signed in and reads the account's limits.
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                crate::codex_account::read(&rpc).await;
                read_limits(&rpc).await;
            })
            .await;
            models
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err("Codex model discovery timed out".to_owned()),
    };
    rpc.close(CLOSE_GRACE).await;
    drain.abort();
    result
}

/// The account's limits (`account/rateLimits/read`), kept as the provider's.
pub(crate) async fn read_limits(rpc: &RpcClient) {
    if let Ok(answer) = rpc.request("account/rateLimits/read", Value::Null).await {
        crate::usage_limits::merge(
            crate::providers::CODEX,
            crate::usage_limits::codex_windows(&answer["rateLimits"]),
        );
    }
}

/// The models an app-server past its handshake lists.
async fn list_models(rpc: &RpcClient) -> Result<Vec<ServerProviderModel>, String> {
    let mut models = vec![];
    let mut cursor = None;
    let mut cursors = HashSet::new();
    let mut seen = HashSet::new();
    loop {
        let page = rpc
            .request(
                "model/list",
                json!({ "limit": 100, "includeHidden": false, "cursor": cursor }),
            )
            .await
            .map_err(|e| e.to_string())?;
        let data = page["data"]
            .as_array()
            .ok_or("Codex model/list has no data array")?;
        for model in data {
            if model["hidden"] == true {
                continue;
            }
            let model = parse_model(model)
                .ok_or("Codex model/list returned a model without an identity")?;
            if seen.insert(model.slug.clone()) {
                models.push(model);
            }
        }
        match page.get("nextCursor") {
            None | Some(Value::Null) => break,
            Some(Value::String(next)) if !next.is_empty() && cursors.insert(next.clone()) => {
                cursor = Some(next.clone())
            }
            _ => return Err("Codex model/list returned an invalid or repeated cursor".into()),
        }
    }
    if models.is_empty() {
        return Err("Codex model/list returned no visible models".into());
    }
    Ok(models)
}

fn parse_model(model: &Value) -> Option<ServerProviderModel> {
    // `model` is the identifier accepted by thread/start, which can differ from `id`.
    let slug = model["model"].as_str().filter(|s| !s.trim().is_empty())?;
    let default_effort = model["defaultReasoningEffort"].as_str();
    let efforts: Vec<_> = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let id = e["reasoningEffort"].as_str()?;
            let label = match id {
                "low" => "Low",
                "medium" => "Medium",
                "high" => "High",
                "xhigh" => "Extra High",
                "max" => "Max",
                "ultra" => "Ultra",
                _ => id,
            };
            Some(choice(
                id,
                label,
                e["description"].as_str(),
                Some(id) == default_effort,
            ))
        })
        .collect();
    let mut descriptors = vec![];
    if !efforts.is_empty() {
        descriptors.push(select(
            "reasoningEffort",
            "Reasoning",
            efforts,
            default_effort.map(str::to_owned),
        ));
    }
    let default_tier = model["defaultServiceTier"].as_str().unwrap_or("default");
    let mut tiers = vec![choice(
        "default",
        "Standard",
        None,
        default_tier == "default",
    )];
    for tier in model["serviceTiers"].as_array().into_iter().flatten() {
        if let Some(id) = tier["id"].as_str().filter(|id| *id != "default") {
            tiers.push(choice(
                id,
                tier["name"].as_str().unwrap_or(id),
                tier["description"].as_str(),
                id == default_tier,
            ));
        }
    }
    if tiers.len() > 1 {
        descriptors.push(select(
            "serviceTier",
            "Service Tier",
            tiers,
            Some(default_tier.to_owned()),
        ));
    }
    let cyber: Vec<_> = model["availableAccessPrograms"]["cyber"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p.as_str()?;
            Some(choice(
                id,
                if id == "standard" { "Standard" } else { id },
                None,
                id == "standard",
            ))
        })
        .collect();
    if !cyber.is_empty() {
        descriptors.push(select("cyberAccessProgram", "Cyber Access", cyber, None));
    }
    Some(ServerProviderModel {
        slug: slug.into(),
        name: model["displayName"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(slug)
            .into(),
        short_name: None,
        sub_provider: None,
        aliases: None,
        badge: None,
        is_custom: false,
        is_default: model["isDefault"].as_bool(),
        is_legacy: None,
        supports_text_generation: None,
        capabilities: Some(ModelCapabilities {
            option_descriptors: Some(descriptors),
        }),
        model_service: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = r#"
import json, sys
scenario = sys.argv[1]
for line in sys.stdin:
    m = json.loads(line)
    method = m.get('method')
    if method == 'initialize':
        assert m['params']['clientInfo'] == {'name': 'domovoi', 'title': 'Domovoi', 'version': sys.argv[2]}, m['params']
        assert 'capabilities' not in m['params'], 'the catalog is read with the stable protocol'
        result = {}
    elif method == 'initialized':
        continue
    elif method == 'model/list':
        assert m['params']['includeHidden'] is False
        if scenario == 'error':
            print(json.dumps({'id': m['id'], 'error': {'code': -32601, 'message': 'unsupported'}}), flush=True)
            continue
        if scenario == 'empty':
            result = {'data': [], 'nextCursor': None}
        elif scenario == 'malformed':
            result = {'data': [{'id': 'missing-model'}]}
        elif m['params']['cursor'] is None:
            result = {'data': [
                {'id': 'display-id', 'model': 'gpt-6.2-sol', 'displayName': 'GPT-6.2-Sol', 'isDefault': True,
                 'supportedReasoningEfforts': [{'reasoningEffort': 'low'}, {'reasoningEffort': 'ultra'}],
                 'defaultReasoningEffort': 'low', 'serviceTiers': [{'id': 'priority', 'name': 'Fast'}]},
                {'model': 'hidden-model', 'hidden': True}], 'nextCursor': 'page2'}
        else:
            assert m['params']['cursor'] == 'page2'
            result = {'data': [{'model': 'gpt-6.2-sol'}, {'model': 'gpt-6.2-astra', 'displayName': 'GPT-6.2-Astra'}],
                      'nextCursor': 'page2' if scenario == 'cycle' else None}
    else:
        raise AssertionError('Discovery must not create a thread: ' + method)
    print(json.dumps({'id': m['id'], 'result': result}), flush=True)
"#;

    async fn fake_catalog(scenario: &str) -> Result<Vec<ServerProviderModel>, String> {
        let (rpc, _events) = RpcClient::spawn(
            if cfg!(windows) { "python" } else { "python3" },
            &[
                "-c",
                FAKE,
                scenario,
                crate::wire::environment::SERVER_VERSION,
            ],
            None,
            |_, _| {},
        )
        .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            initialize(&rpc, false).await?;
            list_models(&rpc).await
        })
        .await
        .unwrap();
        rpc.kill().await;
        result
    }

    #[tokio::test]
    async fn discovers_new_models_across_pages_with_live_capabilities() {
        let models = fake_catalog("pages").await.unwrap();
        assert_eq!(
            models.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
            ["gpt-6.2-sol", "gpt-6.2-astra"]
        );
        assert_eq!(models[0].name, "GPT-6.2-Sol");
        assert_eq!(models[0].is_default, Some(true));
        let options = json!(models[0].capabilities)["optionDescriptors"].clone();
        assert_eq!(options[0]["currentValue"], "low");
        assert_eq!(options[0]["options"][1]["id"], "ultra");
        assert_eq!(options[1]["options"][1]["id"], "priority");
        assert_eq!(options[1]["currentValue"], "default");
    }

    #[tokio::test]
    async fn rejects_unusable_catalogs_so_the_probe_can_keep_its_fallback() {
        for scenario in ["error", "empty", "malformed", "cycle"] {
            assert!(fake_catalog(scenario).await.is_err(), "{scenario}");
        }
    }

    #[tokio::test]
    #[ignore = "queries the Codex installation and account on this machine; creates no threads"]
    async fn installed_codex_catalog() {
        let exe = crate::providers::executable(crate::providers::CODEX_TOOL).unwrap();
        let models = discover(&exe).await.unwrap();
        println!(
            "Codex models: {:?}",
            models.iter().map(|m| &m.slug).collect::<Vec<_>>()
        );
        assert!(models.iter().any(|m| m.is_default == Some(true)));
    }
}
