//! Claude Code on a model service: the environment that points it at the
//! service's Anthropic-compatible address.
//!
//! Claude Code reads its destination, credential and model names from its
//! environment. A launch on a service sets exactly these, from the service,
//! and removes every inherited or instance variable that could send the
//! work elsewhere (another key, Bedrock/Vertex/Foundry, a subscription
//! token, extra headers). Each service revision keeps its own Claude Code
//! state directory, so its sessions are never resumed by, or imported as,
//! another destination's.

use super::Resolved;
use domovoi_model::typed::{ModelBackendRef, ModelServiceAuth, ModelServiceRef};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Every variable a service launch owns or must not inherit.
pub const RESERVED_ENV: [&str; 22] = [
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_BETAS",
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_CODE_EFFORT_LEVEL",
    "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
    "AWS_BEARER_TOKEN_BEDROCK",
];

/// What a keyless (self-hosted) service is given: Claude Code will not start
/// without some credential, and the server ignores it.
const NO_KEY: &str = "domovoi-no-key";

/// Where Claude Code keeps a service revision's sessions and settings.
pub fn state_dir(userdata: &Path, service: &Resolved) -> PathBuf {
    service.claude_state_dir.clone().unwrap_or_else(|| {
        userdata
            .join("claude-services")
            .join(&service.id)
            .join(service.revision.to_string())
    })
}

/// Creates the state directory, readable by this user only.
pub fn prepare_state_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Could not prepare Claude Code's state directory: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("Could not protect Claude Code's state directory: {e}"))?;
    }
    Ok(())
}

/// The variables a launch on `service` sets. Claude Code's own model names
/// (the Opus, Sonnet and Haiku aliases, background requests, subagents) are
/// mapped to the service's: without that they would reach it by Anthropic's
/// names. A service with no roles uses its first Claude Code model for all.
pub fn env(service: &Resolved, state_dir: &Path) -> Result<Vec<(String, String)>, String> {
    let endpoint = service
        .endpoints
        .anthropic
        .as_ref()
        .ok_or_else(|| format!("{} has no address for Claude Code.", service.label))?;
    let first = service
        .models_for(super::CLAUDE)
        .next()
        .map(|m| m.id.clone())
        .ok_or_else(|| format!("{} offers no models to Claude Code.", service.label))?;
    let roles = endpoint.roles.clone().unwrap_or_default();
    let main = Some(roles.main.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or(first);
    let haiku = roles.haiku.clone().unwrap_or_else(|| main.clone());
    let subagent = roles.subagent.clone().unwrap_or_else(|| haiku.clone());
    let key = service
        .credential
        .as_deref()
        .filter(|k| !k.trim().is_empty())
        .unwrap_or(NO_KEY);
    let auth = match endpoint.auth {
        ModelServiceAuth::Bearer => "ANTHROPIC_AUTH_TOKEN",
        ModelServiceAuth::ApiKey => "ANTHROPIC_API_KEY",
    };
    let mut env = vec![
        ("ANTHROPIC_BASE_URL".to_owned(), endpoint.url.clone()),
        (auth.to_owned(), key.to_owned()),
        ("ANTHROPIC_MODEL".to_owned(), main.clone()),
        (
            "ANTHROPIC_DEFAULT_OPUS_MODEL".to_owned(),
            roles.opus.clone().unwrap_or_else(|| main.clone()),
        ),
        (
            "ANTHROPIC_DEFAULT_SONNET_MODEL".to_owned(),
            roles.sonnet.clone().unwrap_or_else(|| main.clone()),
        ),
        ("ANTHROPIC_DEFAULT_HAIKU_MODEL".to_owned(), haiku),
        ("CLAUDE_CODE_SUBAGENT_MODEL".to_owned(), subagent),
    ];
    if let Some(effort) = &endpoint.effort {
        env.push(("CLAUDE_CODE_EFFORT_LEVEL".to_owned(), effort.clone()));
    }
    if let Some(window) = endpoint.auto_compact_window {
        env.push((
            "CLAUDE_CODE_AUTO_COMPACT_WINDOW".to_owned(),
            window.to_string(),
        ));
    }
    env.push((
        "CLAUDE_CONFIG_DIR".to_owned(),
        state_dir.to_string_lossy().into_owned(),
    ));
    Ok(env)
}

/// Points a launch at `service`: reserved variables are removed from what
/// it sets and inherits, then the service's are set.
pub fn apply(
    userdata: &Path,
    service: &Resolved,
    env: &mut Vec<(String, String)>,
    remove_env: &mut Vec<String>,
) -> Result<(), String> {
    let dir = state_dir(userdata, service);
    let set = self::env(service, &dir)?;
    prepare_state_dir(&dir)?;
    for name in RESERVED_ENV {
        env.retain(|(key, _)| key != name);
        if !remove_env.iter().any(|existing| existing == name) {
            remove_env.push(name.to_owned());
        }
    }
    env.extend(set);
    Ok(())
}

// Which destination a Claude Code run uses. A thread records it as a
// `ModelBackendRef`: Anthropic, or `service:<id>` with the service revision
// it was created on. Records of the DeepSeek setting of earlier releases
// (`deepseek`) name the service that setting became
// ([`super::migrate::LEGACY_SERVICE`]).

/// Claude Code's own destination: Anthropic, through its sign-in.
pub const ANTHROPIC: &str = "anthropic";
/// Prefix of a binding that names a model service; its version is the revision.
pub const SERVICE_PREFIX: &str = "service:";
/// The binding of the DeepSeek setting of earlier releases.
const LEGACY_DEEPSEEK: &str = "deepseek";

pub fn anthropic_binding() -> ModelBackendRef {
    ModelBackendRef::new(ANTHROPIC, 1)
}

pub fn service_binding(id: &str, revision: u64) -> ModelBackendRef {
    ModelBackendRef::new(format!("{SERVICE_PREFIX}{id}"), revision)
}

/// The binding for `reference`: Anthropic for the built-in service.
pub fn binding_of(reference: &ModelServiceRef) -> ModelBackendRef {
    if reference.is_native() {
        anthropic_binding()
    } else {
        service_binding(&reference.id, reference.revision)
    }
}

/// The service `backend` runs on and its revision, if it is one.
pub fn service_of(backend: &ModelBackendRef) -> Option<(&str, u64)> {
    let id = if backend.id == LEGACY_DEEPSEEK {
        super::migrate::LEGACY_SERVICE
    } else {
        backend.id.strip_prefix(SERVICE_PREFIX)?
    };
    Some((id, backend.definition_version.max(1)))
}

/// A binding for work created now: the server's default service for Claude
/// Code, or Anthropic. It seeds new work and is never consulted again for
/// work that has a binding.
pub fn default_binding() -> ModelBackendRef {
    crate::state::STATE
        .get()
        .and_then(|state| super::default_for(&state.paths.userdata, super::CLAUDE))
        .map_or_else(anthropic_binding, |reference| binding_of(&reference))
}

/// Bindings written by the first DeepSeek release, before a thread carried
/// its own: thread id to `anthropic` or `deepseek`. Only read.
fn legacy_thread_provider(thread_id: &str) -> Option<String> {
    static LEGACY: OnceLock<HashMap<String, String>> = OnceLock::new();
    LEGACY
        .get_or_init(|| {
            crate::state::STATE
                .get()
                .and_then(|state| {
                    let file = state
                        .paths
                        .userdata
                        .join("claude-code")
                        .join("thread-providers.json");
                    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
                })
                .unwrap_or_default()
        })
        .get(thread_id)
        .cloned()
}

/// The binding an existing thread uses. Its record is authoritative and
/// keeps the revision it was created on: launching it on today's would
/// silently change its destination or models. Records from before threads
/// carried one come from the first release's per-thread map, then from
/// whether the thread already has a Claude Code session (all such sessions
/// were Anthropic's). Only work with no history takes the default.
pub fn binding_for_thread(
    thread_id: &str,
    recorded: Option<&ModelBackendRef>,
    has_claude_session: bool,
) -> ModelBackendRef {
    if let Some(recorded) = recorded {
        return ModelBackendRef::new(recorded.id.clone(), recorded.definition_version.max(1));
    }
    match legacy_thread_provider(thread_id).as_deref() {
        Some(LEGACY_DEEPSEEK) => return service_binding(super::migrate::LEGACY_SERVICE, 1),
        Some(_) => return anthropic_binding(),
        None => {}
    }
    if has_claude_session {
        return anthropic_binding();
    }
    default_binding()
}

/// Whether this server can launch Claude Code on `backend`.
pub fn is_supported(backend: &ModelBackendRef) -> bool {
    service_of(backend).is_some() || (backend.id == ANTHROPIC && backend.definition_version == 1)
}

/// Whether `backend` is an API billed to its own key rather than to an
/// Anthropic account: no subscription guard applies, and its failures are
/// not Anthropic sign-in or usage-limit failures.
pub fn is_direct_api(backend: &ModelBackendRef) -> bool {
    service_of(backend).is_some()
}

fn resolve_backend(backend: &ModelBackendRef) -> Result<Resolved, String> {
    let (id, revision) = service_of(backend).ok_or("Claude Code runs on Anthropic here.")?;
    let state = crate::state::STATE
        .get()
        .ok_or("Claude Code's model services are not available yet.")?;
    super::resolve_definition(
        &state.paths.userdata,
        &ModelServiceRef::new(id, revision),
        super::CLAUDE,
    )
}

/// The name failures on a service are reported under.
pub fn direct_api_label(backend: &ModelBackendRef) -> Option<String> {
    service_of(backend)?;
    Some(
        resolve_backend(backend)
            .map(|service| service.label)
            .unwrap_or_else(|_| "The model service".to_owned()),
    )
}

/// The credential generation of `backend`: a process started on an older
/// one is replaced before it takes another turn.
pub fn credential_generation_for(backend: &ModelBackendRef) -> u64 {
    resolve_backend(backend).map_or(0, |service| service.generation)
}

/// Points a launch at `backend`. Returns whether it runs on a service;
/// Anthropic's launch is left as it is.
pub fn apply_to_launch(
    backend: &ModelBackendRef,
    env: &mut Vec<(String, String)>,
    remove_env: &mut Vec<String>,
) -> Result<bool, String> {
    if service_of(backend).is_none() {
        return Ok(false);
    }
    let service = resolve_backend(backend)?;
    let state = crate::state::STATE
        .get()
        .ok_or("Claude Code's model services are not available yet.")?;
    apply(&state.paths.userdata, &service, env, remove_env)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::{
        ModelServiceAnthropicEndpoint, ModelServiceClaudeRoles, ModelServiceEndpoints,
        ModelServiceModel,
    };
    use std::collections::HashMap;

    fn service(endpoint: ModelServiceAnthropicEndpoint, key: Option<&str>) -> Resolved {
        Resolved {
            id: "svc".into(),
            label: "Example".into(),
            revision: 3,
            generation: 1,
            endpoints: ModelServiceEndpoints {
                anthropic: Some(endpoint),
                responses: None,
            },
            models: vec![ModelServiceModel {
                id: "big-model".into(),
                label: "Big".into(),
                ..Default::default()
            }],
            credential: key.map(str::to_owned),
            claude_state_dir: None,
        }
    }

    fn map(env: Vec<(String, String)>) -> HashMap<String, String> {
        env.into_iter().collect()
    }

    #[test]
    fn every_preset_with_a_claude_address_maps_all_of_claudes_roles() {
        for preset in super::super::presets::all() {
            let Some(endpoint) = preset.endpoints.anthropic.clone() else {
                continue;
            };
            let mut resolved = service(endpoint, Some("sk-test"));
            resolved.models = preset.models.clone();
            if resolved.models_for(super::super::CLAUDE).next().is_none() {
                // A self-hosted preset: the user names its models.
                continue;
            }
            let env = map(env(&resolved, Path::new("/state")).unwrap());
            for name in [
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_MODEL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                "CLAUDE_CODE_SUBAGENT_MODEL",
                "CLAUDE_CONFIG_DIR",
            ] {
                assert!(env.contains_key(name), "{}: {name}", preset.id);
            }
        }
    }

    #[test]
    fn the_deepseek_preset_matches_its_documented_environment() {
        let preset = super::super::presets::find("deepseek").unwrap();
        let mut resolved = service(preset.endpoints.anthropic.clone().unwrap(), Some("sk-test"));
        resolved.models = preset.models.clone();
        let env = map(env(&resolved, Path::new("/tmp/domovoi/deepseek")).unwrap());
        assert_eq!(
            env["ANTHROPIC_BASE_URL"],
            "https://api.deepseek.com/anthropic"
        );
        assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "sk-test");
        assert_eq!(env["ANTHROPIC_MODEL"], "deepseek-flash[1m]");
        assert_eq!(env["ANTHROPIC_DEFAULT_OPUS_MODEL"], "deepseek-flash[1m]");
        assert_eq!(env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "deepseek-flash");
        assert_eq!(env["CLAUDE_CODE_SUBAGENT_MODEL"], "deepseek-flash");
        assert_eq!(env["CLAUDE_CODE_EFFORT_LEVEL"], "max");
        assert_eq!(env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"], "786432");
        assert_eq!(env["CLAUDE_CONFIG_DIR"], "/tmp/domovoi/deepseek");
    }

    #[test]
    fn roles_default_from_main_and_the_first_model() {
        let bare = service(
            ModelServiceAnthropicEndpoint {
                url: "https://api.example.test".into(),
                ..Default::default()
            },
            Some("k"),
        );
        let env = map(env(&bare, Path::new("/s")).unwrap());
        for name in [
            "ANTHROPIC_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "CLAUDE_CODE_SUBAGENT_MODEL",
        ] {
            assert_eq!(env[name], "big-model", "{name}");
        }
        let haiku_only = service(
            ModelServiceAnthropicEndpoint {
                url: "https://api.example.test".into(),
                roles: Some(ModelServiceClaudeRoles {
                    main: "main".into(),
                    haiku: Some("small".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            Some("k"),
        );
        let env = map(super::env(&haiku_only, Path::new("/s")).unwrap());
        assert_eq!(env["ANTHROPIC_MODEL"], "main");
        assert_eq!(env["CLAUDE_CODE_SUBAGENT_MODEL"], "small");
    }

    #[test]
    fn the_auth_style_and_a_keyless_server_pick_the_credential_variable() {
        let api_key = service(
            ModelServiceAnthropicEndpoint {
                url: "http://localhost:4000".into(),
                auth: ModelServiceAuth::ApiKey,
                ..Default::default()
            },
            None,
        );
        let env = map(env(&api_key, Path::new("/s")).unwrap());
        assert_eq!(env["ANTHROPIC_API_KEY"], NO_KEY);
        assert!(!env.contains_key("ANTHROPIC_AUTH_TOKEN"));
    }

    #[test]
    fn apply_removes_whatever_could_send_the_work_elsewhere() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-claude-svc-{}", crate::util::new_uuid()));
        let svc = service(
            ModelServiceAnthropicEndpoint {
                url: "https://api.example.test".into(),
                ..Default::default()
            },
            Some("sk-svc"),
        );
        let mut env = vec![
            ("ANTHROPIC_API_KEY".to_owned(), "sk-anthropic".to_owned()),
            ("CLAUDE_CODE_USE_BEDROCK".to_owned(), "1".to_owned()),
            ("ANTHROPIC_CUSTOM_HEADERS".to_owned(), "x: y".to_owned()),
            ("KEEP_ME".to_owned(), "1".to_owned()),
        ];
        let mut remove = vec![];
        apply(&dir, &svc, &mut env, &mut remove).unwrap();
        let set = map(env);
        assert_eq!(set["ANTHROPIC_AUTH_TOKEN"], "sk-svc");
        assert!(!set.contains_key("ANTHROPIC_API_KEY"));
        assert!(!set.contains_key("CLAUDE_CODE_USE_BEDROCK"));
        assert!(!set.contains_key("ANTHROPIC_CUSTOM_HEADERS"));
        assert_eq!(set["KEEP_ME"], "1");
        for name in RESERVED_ENV {
            assert!(remove.iter().any(|r| r == name), "{name}");
        }
        let state = state_dir(&dir, &svc);
        assert!(state.ends_with("claude-services/svc/3"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&state).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn services_and_migrated_deepseek_are_direct_apis_and_anthropic_is_not() {
        assert!(!is_direct_api(&anthropic_binding()));
        assert!(is_supported(&anthropic_binding()));
        assert!(!is_supported(&ModelBackendRef::new(ANTHROPIC, 2)));
        let service = service_binding("lab", 3);
        assert!(is_direct_api(&service) && is_supported(&service));
        assert_eq!(service_of(&service), Some(("lab", 3)));
        // Threads of the DeepSeek setting run on the service it became.
        let legacy = ModelBackendRef::new("deepseek", 1);
        assert!(is_direct_api(&legacy));
        assert_eq!(
            service_of(&legacy),
            Some((super::super::migrate::LEGACY_SERVICE, 1))
        );
        assert!(!is_supported(&ModelBackendRef::new("bedrock", 1)));
    }

    #[test]
    fn recorded_bindings_keep_their_destination_and_revision() {
        let recorded = service_binding("lab", 4);
        assert_eq!(binding_for_thread("t", Some(&recorded), false), recorded);
        assert_eq!(
            binding_for_thread("t", Some(&ModelBackendRef::new("deepseek", 0)), false),
            ModelBackendRef::new("deepseek", 1)
        );
        assert_eq!(binding_for_thread("t", None, true), anthropic_binding());
    }
}
