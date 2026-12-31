//! Model services: endpoints, credentials and model ids an agent can use.
//!
//! A service belongs to the execution server, not to a provider instance or
//! a conversation. It is one connection: an Anthropic Messages address for
//! Claude Code and/or an OpenAI Responses address for Codex, with one key. A
//! conversation selects one; its provider session records the exact
//! revision.
//!
//! Identity rules:
//! - a new address, authorization style, protocol set or Claude Code role
//!   mapping is a new **revision**: work created on the old destination is
//!   never continued on the new one;
//! - a new key is a new **generation**: processes started with the old key
//!   are replaced and conversations continue;
//! - names and model lists change neither.
//!
//! Metadata lives in `model-services.json` ([`store`]); keys use the server
//! secret store and never enter that file or leave the server.

pub mod balance;
pub mod check;
pub mod claude;
pub mod codex;
pub mod endpoint;
pub mod failures;
pub mod migrate;
pub mod omlx;
pub mod presets;
pub mod reports;
mod rpc;
pub mod store;
pub mod usage;

use domovoi_model::typed::{
    DetectedModelServiceList, ModelService, ModelServiceAgentCheck, ModelServiceAgentStatus,
    ModelServiceClaudeRoles, ModelServiceCredentialPolicy, ModelServiceDiscoverInput,
    ModelServiceDiscovered, ModelServiceEndpoints, ModelServiceList, ModelServiceModel,
    ModelServiceRef, ModelServiceSaveInput, ModelServiceSetDefaultInput, ModelServiceTarget,
    ModelServiceTestResult,
};
use std::path::{Path, PathBuf};
use store::{CredentialChange, Snapshot, Stored};

pub use rpc::{publish, register};
pub use store::at;

pub const CODEX: &str = domovoi_model::typed::MODEL_SERVICE_CODEX;
pub const CLAUDE: &str = domovoi_model::typed::MODEL_SERVICE_CLAUDE;

/// What an adapter needs to launch work on a service. The credential is only
/// ever handed to the process that serves this service.
#[derive(Clone)]
pub struct Resolved {
    pub id: String,
    pub label: String,
    pub revision: u64,
    /// Changes with the key; a process started on another is replaced.
    pub generation: u64,
    pub endpoints: ModelServiceEndpoints,
    pub models: Vec<ModelServiceModel>,
    pub credential: Option<String>,
    pub claude_state_dir: Option<PathBuf>,
}

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolved")
            .field("id", &self.id)
            .field("revision", &self.revision)
            .field("generation", &self.generation)
            .field("endpoints", &self.endpoints)
            .field("credential_set", &self.credential.is_some())
            .finish()
    }
}

impl Resolved {
    pub fn reference(&self) -> ModelServiceRef {
        ModelServiceRef::new(&self.id, self.revision)
    }

    /// The models offered to `driver`.
    pub fn models_for(&self, driver: &str) -> impl Iterator<Item = &ModelServiceModel> {
        let driver = driver.to_owned();
        self.models.iter().filter(move |m| m.offered_to(&driver))
    }
}

fn agent_name(driver: &str) -> &'static str {
    match driver {
        CLAUDE => "Claude Code",
        CODEX => "Codex",
        _ => "this agent",
    }
}

/// Why `driver` cannot launch work on a stored service, if it cannot.
fn issue(service: &Stored, credential: Option<&str>, driver: &str) -> Option<String> {
    if !service.endpoints.serves(driver) {
        return Some(format!(
            "{} has no address for {}.",
            service.label,
            agent_name(driver)
        ));
    }
    if service.credential_policy == ModelServiceCredentialPolicy::Required && credential.is_none() {
        return Some("No API key is saved.".to_owned());
    }
    if !service.models.iter().any(|m| m.offered_to(driver)) {
        return Some(format!("No models are offered to {}.", agent_name(driver)));
    }
    None
}

fn view(userdata: &Path, service: &Stored, snapshot: &Snapshot) -> ModelService {
    let credential = snapshot.credential(&service.id);
    let fingerprint = store::fingerprint(credential);
    let agents = service
        .endpoints
        .drivers()
        .into_iter()
        .map(|driver| {
            let issue = issue(service, credential, driver);
            ModelServiceAgentStatus {
                driver: driver.to_owned(),
                available: issue.is_none(),
                issue,
                last_check: service
                    .checks
                    .get(driver)
                    .filter(|c| c.revision == service.revision && c.credential == fingerprint)
                    .map(|c| c.check.clone()),
            }
        })
        .collect();
    ModelService {
        id: service.id.clone(),
        label: service.label.clone(),
        preset_id: service.preset_id.clone(),
        preset_version: service.preset_version,
        revision: service.revision,
        endpoints: service.endpoints.clone(),
        models: service.models.clone(),
        credential_policy: service.credential_policy,
        credential_set: credential.is_some(),
        agents,
        balance: balance::view(userdata, service, credential),
        usage: usage::view(userdata, service, credential),
    }
}

fn list_from(userdata: &Path, snapshot: &Snapshot) -> ModelServiceList {
    ModelServiceList {
        services: snapshot
            .file
            .services
            .iter()
            .map(|s| view(userdata, s, snapshot))
            .collect(),
        defaults: snapshot.file.defaults.clone(),
    }
}

/// Every service, as clients see it. An unreadable file lists none (and
/// is logged); saving over it is refused.
pub fn list(userdata: &Path) -> ModelServiceList {
    match at(userdata).snapshot() {
        Ok(snapshot) => list_from(userdata, &snapshot),
        Err(error) => {
            tracing::warn!(%error, "model services are unavailable");
            ModelServiceList::default()
        }
    }
}

/// The service new work on `driver` uses when none is chosen, if one is set.
/// A default that cannot launch now (its key was removed) is still the
/// default: work started on it fails and says why, rather than silently
/// running, and being billed, somewhere else.
pub fn default_for(userdata: &Path, driver: &str) -> Option<ModelServiceRef> {
    at(userdata)
        .snapshot()
        .ok()?
        .file
        .defaults
        .get(driver)
        .cloned()
}

fn clean_id(value: &str, what: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{what} needs a model id."));
    }
    if value.len() > 200 || value.chars().any(char::is_control) {
        return Err(format!(
            "{what}: the model id is too long or contains control characters."
        ));
    }
    Ok(value.to_owned())
}

fn validate_models(models: Vec<ModelServiceModel>) -> Result<Vec<ModelServiceModel>, String> {
    let mut out: Vec<ModelServiceModel> = Vec::new();
    for model in models {
        let id = clean_id(&model.id, "Every model")?;
        if out.iter().any(|m| m.id == id) {
            continue;
        }
        let label = model.label.trim();
        if let Some(agents) = &model.agents
            && agents.iter().any(|a| a != CLAUDE && a != CODEX)
        {
            return Err(format!("{id} is offered to an unknown agent."));
        }
        if model.context_window == Some(0) {
            return Err(format!(
                "{id}: a context window must be more than zero tokens."
            ));
        }
        let efforts = model.reasoning_efforts.map(|levels| {
            levels
                .into_iter()
                .map(|l| l.trim().to_ascii_lowercase())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        });
        if efforts
            .iter()
            .flatten()
            .any(|l| l.len() > 32 || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        {
            return Err(format!("{id}: an effort level is not a plain word."));
        }
        out.push(ModelServiceModel {
            label: if label.is_empty() {
                id.clone()
            } else {
                label.to_owned()
            },
            description: model
                .description
                .map(|d| d.trim().to_owned())
                .filter(|d| !d.is_empty()),
            context_window: model.context_window,
            reasoning_efforts: efforts.filter(|l| !l.is_empty()),
            agents: model.agents,
            id,
        });
    }
    if out.is_empty() {
        return Err("Add at least one model this service can use.".into());
    }
    Ok(out)
}

fn validate_roles(roles: ModelServiceClaudeRoles) -> Result<ModelServiceClaudeRoles, String> {
    let optional = |value: Option<String>, what: &str| {
        value
            .filter(|v| !v.trim().is_empty())
            .map(|v| clean_id(&v, what))
            .transpose()
    };
    Ok(ModelServiceClaudeRoles {
        main: clean_id(&roles.main, "Claude Code's main role")?,
        opus: optional(roles.opus, "Claude Code's Opus role")?,
        sonnet: optional(roles.sonnet, "Claude Code's Sonnet role")?,
        haiku: optional(roles.haiku, "Claude Code's Haiku role")?,
        subagent: optional(roles.subagent, "Claude Code's subagent role")?,
    })
}

fn validate_endpoints(endpoints: ModelServiceEndpoints) -> Result<ModelServiceEndpoints, String> {
    use endpoint::Protocol;
    let anthropic = endpoints
        .anthropic
        .map(|mut a| {
            a.url = endpoint::validate(&a.url, Protocol::Anthropic)
                .map_err(|e| format!("Claude Code address: {e}"))?;
            a.roles = a.roles.map(validate_roles).transpose()?;
            a.effort = a
                .effort
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| !e.is_empty());
            if a.effort
                .as_ref()
                .is_some_and(|e| e.len() > 16 || !e.bytes().all(|b| b.is_ascii_lowercase()))
            {
                return Err("Claude Code's effort level is not a plain word.".to_owned());
            }
            if a.auto_compact_window
                .is_some_and(|w| !(1_000..=10_000_000).contains(&w))
            {
                return Err(
                    "Claude Code's compaction window must be between 1,000 and 10,000,000 tokens."
                        .to_owned(),
                );
            }
            Ok::<_, String>(a)
        })
        .transpose()?;
    let responses = endpoints
        .responses
        .map(|mut r| {
            r.url = endpoint::validate(&r.url, Protocol::Responses)
                .map_err(|e| format!("Codex address: {e}"))?;
            Ok::<_, String>(r)
        })
        .transpose()?;
    if anthropic.is_none() && responses.is_none() {
        return Err(
            "Give the service an address for Claude Code (Anthropic API), Codex (Responses API), or both."
                .into(),
        );
    }
    Ok(ModelServiceEndpoints {
        anthropic,
        responses,
    })
}

/// What, when it changes, makes a service a different destination.
fn identity(endpoints: &ModelServiceEndpoints) -> impl PartialEq + use<> {
    (
        endpoints
            .anthropic
            .as_ref()
            .map(|a| (a.url.clone(), a.auth, a.roles.clone())),
        endpoints.responses.as_ref().map(|r| r.url.clone()),
    )
}

pub fn save(userdata: &Path, input: ModelServiceSaveInput) -> Result<ModelService, String> {
    let label = input.label.trim().to_owned();
    if label.is_empty() || label.chars().count() > 80 {
        return Err("Give the service a name of up to 80 characters.".into());
    }
    let endpoints = validate_endpoints(input.endpoints)?;
    let models = validate_models(input.models)?;
    let policy = input.credential_policy;
    let typed = input
        .credential
        .as_deref()
        .map(str::trim)
        .map(str::to_owned);
    if policy == ModelServiceCredentialPolicy::None
        && typed.as_deref().is_some_and(|k| !k.is_empty())
    {
        return Err("This service is set to take no API key.".into());
    }
    if typed
        .as_deref()
        .is_some_and(|k| k.chars().any(char::is_whitespace) || k.len() > 4096)
    {
        return Err("The API key cannot contain spaces or line breaks.".into());
    }
    let registry = at(userdata);
    let id = registry.update(|file, before| {
        let existing = input
            .id
            .as_deref()
            .map(|id| {
                file.services
                    .iter()
                    .position(|s| s.id == id)
                    .ok_or_else(|| "That model service no longer exists.".to_owned())
            })
            .transpose()?;
        let id = existing
            .map(|i| file.services[i].id.clone())
            .unwrap_or_else(|| format!("service-{}", crate::util::new_uuid()));
        if id == domovoi_model::typed::NATIVE_MODEL_SERVICE {
            return Err("The built-in service cannot be changed.".into());
        }
        let old_key = before.credential(&id);
        let new_key = match (&typed, policy) {
            (_, ModelServiceCredentialPolicy::None) => None,
            (None, _) => old_key.map(str::to_owned),
            (Some(k), _) if k.is_empty() => None,
            (Some(k), _) => Some(k.clone()),
        };
        let mut changes = Vec::new();
        if new_key.as_deref() != old_key {
            changes.push(match &new_key {
                Some(key) => CredentialChange::Set(id.clone(), key.clone()),
                None => CredentialChange::Remove(id.clone()),
            });
        }
        let revision = match existing {
            Some(i) if identity(&file.services[i].endpoints) == identity(&endpoints) => {
                file.services[i].revision
            }
            Some(i) => file.services[i].revision + 1,
            None => 1,
        };
        let mut service = Stored {
            id: id.clone(),
            label: label.clone(),
            preset_id: input.preset_id.clone(),
            preset_version: input.preset_version,
            revision,
            endpoints: endpoints.clone(),
            models: models.clone(),
            credential_policy: policy,
            checks: Default::default(),
            claude_state_dir: None,
        };
        match existing {
            Some(i) => {
                let old = &file.services[i];
                service.preset_id = service.preset_id.or_else(|| old.preset_id.clone());
                service.preset_version = service.preset_version.or(old.preset_version);
                // A check belongs to one revision; a stale one is never shown.
                service.checks = old
                    .checks
                    .iter()
                    .filter(|(_, c)| c.revision == revision)
                    .map(|(k, c)| (k.clone(), c.clone()))
                    .collect();
                service.claude_state_dir = old.claude_state_dir.clone();
                file.services[i] = service;
            }
            None => file.services.push(service),
        }
        // A default follows its service to a new revision.
        for driver in [CLAUDE, CODEX] {
            if let Some(slot) = file.defaults.slot(driver)
                && let Some(chosen) = slot.as_mut()
                && chosen.id == id
            {
                if endpoints.serves(driver) {
                    chosen.revision = revision;
                } else {
                    *slot = None;
                }
            }
        }
        Ok((id, changes))
    })?;
    let snapshot = registry.snapshot()?;
    let stored = snapshot
        .file
        .find(&id)
        .ok_or("The saved model service could not be read back.")?;
    Ok(view(userdata, stored, &snapshot))
}

/// A saved service's identity when a check was made on it, so the result
/// is recorded only if the service is still what was checked.
struct Checked {
    id: String,
    revision: u64,
    fingerprint: String,
}

/// What a check or lookup is made on, with the saved key where the target
/// sends none.
fn target(
    userdata: &Path,
    target: ModelServiceTarget,
    lenient_models: bool,
) -> Result<(check::Target, Option<Checked>), String> {
    let snapshot = at(userdata).snapshot()?;
    let saved = target
        .id
        .as_deref()
        .map(|id| {
            snapshot
                .file
                .find(id)
                .ok_or_else(|| "That model service no longer exists.".to_owned())
        })
        .transpose()?;
    let saved_key = saved
        .and_then(|s| snapshot.credential(&s.id))
        .map(str::to_owned);
    match (target.draft, saved) {
        (None, None) => Err("Name a saved service or send a draft to check.".into()),
        (None, Some(saved)) => Ok((
            check::Target {
                label: saved.label.clone(),
                endpoints: saved.endpoints.clone(),
                models: saved.models.clone(),
                credential: saved_key.clone(),
                preset: saved.preset_id.clone(),
            },
            Some(Checked {
                id: saved.id.clone(),
                revision: saved.revision,
                fingerprint: store::fingerprint(saved_key.as_deref()),
            }),
        )),
        (Some(draft), saved) => {
            let endpoints = validate_endpoints(draft.endpoints)?;
            let models = if lenient_models && draft.models.is_empty() {
                Vec::new()
            } else {
                validate_models(draft.models)?
            };
            let credential = match (draft.credential_policy, draft.credential) {
                (ModelServiceCredentialPolicy::None, _) => None,
                (_, Some(key)) if !key.trim().is_empty() => Some(key.trim().to_owned()),
                (_, Some(_)) => None,
                (_, None) => saved_key,
            };
            let label = Some(draft.label.trim().to_owned())
                .filter(|l| !l.is_empty())
                .or_else(|| saved.map(|s| s.label.clone()))
                .unwrap_or_else(|| "The service".to_owned());
            Ok((
                check::Target {
                    label,
                    endpoints,
                    models,
                    credential,
                    preset: draft
                        .preset_id
                        .clone()
                        .or_else(|| saved.and_then(|s| s.preset_id.clone())),
                },
                None,
            ))
        }
    }
}

/// Checks each agent endpoint of a saved service or a draft. A saved
/// service's results are remembered for its current revision and key.
pub async fn test(
    userdata: &Path,
    request: ModelServiceTarget,
) -> Result<ModelServiceTestResult, String> {
    let (target, checked) = self::target(userdata, request, false)?;
    let mut checks = Vec::new();
    for driver in target.endpoints.drivers() {
        checks.push(ModelServiceAgentCheck {
            driver: driver.to_owned(),
            check: check::check(&target, driver).await,
        });
    }
    if let Some(checked) = checked {
        let id = checked.id.clone();
        let results = checks.clone();
        let dir = userdata.to_path_buf();
        tokio::task::spawn_blocking(move || {
            at(&dir).update(|file, before| {
                let Some(service) = file.services.iter_mut().find(|s| s.id == checked.id) else {
                    return Ok(((), vec![]));
                };
                // Changed while it was being checked: the result is not its.
                if service.revision != checked.revision
                    || store::fingerprint(before.credential(&service.id)) != checked.fingerprint
                {
                    return Ok(((), vec![]));
                }
                for result in results {
                    service.checks.insert(
                        result.driver,
                        store::StoredCheck {
                            check: result.check,
                            revision: checked.revision,
                            credential: checked.fingerprint.clone(),
                        },
                    );
                }
                Ok(((), vec![]))
            })
        })
        .await
        .map_err(|e| e.to_string())??;
        if checks.iter().any(|c| c.check.ok) {
            reports::request(userdata, &id, reports::Trigger::Check);
        }
    }
    Ok(ModelServiceTestResult { checks })
}

/// Explicitly probes this machine for running local oMLX servers.
pub async fn detect_local(userdata: &Path) -> DetectedModelServiceList {
    omlx::detect_local(userdata).await
}

/// The models a service's endpoint for one agent lists.
pub async fn discover(
    userdata: &Path,
    request: ModelServiceDiscoverInput,
) -> Result<ModelServiceDiscovered, String> {
    let (target, _) = self::target(userdata, request.target, true)?;
    Ok(match check::discover(&target, &request.driver).await {
        Ok(models) if models.is_empty() => ModelServiceDiscovered {
            models,
            message: Some(format!("{} lists no models.", target.label)),
        },
        Ok(models) => ModelServiceDiscovered {
            models,
            message: None,
        },
        Err(message) => ModelServiceDiscovered {
            models: Vec::new(),
            message: Some(message),
        },
    })
}

/// Sets the service an agent's new work uses when none is chosen. A
/// service becomes a default only once its endpoint for that agent has
/// passed a check with its current address and key.
pub fn set_default(
    userdata: &Path,
    input: ModelServiceSetDefaultInput,
) -> Result<ModelServiceList, String> {
    let driver = input.driver.as_str();
    if driver != CLAUDE && driver != CODEX {
        return Err("Model services serve Claude Code and Codex.".into());
    }
    at(userdata).update(|file, before| {
        let chosen = match input.service.filter(|s| !s.is_native()) {
            None => None,
            Some(reference) => {
                let service = file
                    .find(&reference.id)
                    .ok_or("That model service no longer exists.")?;
                if service.revision != reference.revision {
                    return Err(format!(
                        "{} has changed since it was shown. Refresh and choose it again.",
                        service.label
                    ));
                }
                let credential = before.credential(&service.id);
                if let Some(problem) = issue(service, credential, driver) {
                    return Err(format!("{}: {problem}", service.label));
                }
                let passed = service.checks.get(driver).is_some_and(|c| {
                    c.check.ok
                        && c.revision == service.revision
                        && c.credential == store::fingerprint(credential)
                });
                if !passed {
                    return Err(format!(
                        "Test {} for {} before making it the default.",
                        service.label,
                        agent_name(driver)
                    ));
                }
                Some(reference)
            }
        };
        if let Some(slot) = file.defaults.slot(driver) {
            *slot = chosen;
        }
        Ok(((), vec![]))
    })?;
    Ok(list(userdata))
}

/// Removes a service. Its transcript stays, but sessions on it can no longer
/// resume; nothing is redirected to another destination. A default that
/// named it goes back to the agent's own service.
pub fn remove(userdata: &Path, id: &str) -> Result<ModelServiceList, String> {
    if id == domovoi_model::typed::NATIVE_MODEL_SERVICE {
        return Err("The built-in service cannot be removed.".into());
    }
    let registry = at(userdata);
    registry.update(|file, before| {
        let count = file.services.len();
        file.services.retain(|s| s.id != id);
        if file.services.len() == count {
            return Err("That model service no longer exists.".into());
        }
        for driver in [CLAUDE, CODEX] {
            if let Some(slot) = file.defaults.slot(driver)
                && slot.as_ref().is_some_and(|r| r.id == id)
            {
                *slot = None;
            }
        }
        let changes = before
            .credential(id)
            .map(|_| vec![CredentialChange::Remove(id.to_owned())])
            .unwrap_or_default();
        Ok(((), changes))
    })?;
    reports::forget(userdata, id);
    Ok(list(userdata))
}

/// Resolves a configured service for the agent about to launch on it.
/// Rejects a stale revision and a model the service does not offer.
pub fn resolve(
    userdata: &Path,
    reference: &ModelServiceRef,
    driver: &str,
    model: &str,
) -> Result<Resolved, String> {
    let resolved = resolve_definition(userdata, reference, driver)?;
    if !resolved.models_for(driver).any(|m| m.id == model) {
        return Err(format!(
            "{} does not offer {model} to {}. Choose one of its models.",
            resolved.label,
            agent_name(driver)
        ));
    }
    Ok(resolved)
}

/// The service's destination and credential, without choosing a model. Used
/// when a native process that already has its model resumes or reverts.
pub fn resolve_definition(
    userdata: &Path,
    reference: &ModelServiceRef,
    driver: &str,
) -> Result<Resolved, String> {
    if reference.is_native() {
        return Err("The built-in service is resolved by the agent itself.".into());
    }
    let registry = at(userdata);
    let snapshot = registry.snapshot()?;
    let service = snapshot.file.find(&reference.id).ok_or_else(|| {
        "The selected model service has been removed. Choose another service.".to_owned()
    })?;
    if service.revision != reference.revision {
        return Err(format!(
            "{} has changed its address or models since this session was created. Choose it again to start a new session.",
            service.label
        ));
    }
    let credential = snapshot.credential(&service.id).map(str::to_owned);
    if let Some(problem) = issue(service, credential.as_deref(), driver) {
        return Err(format!("{}: {problem}", service.label));
    }
    Ok(Resolved {
        id: service.id.clone(),
        label: service.label.clone(),
        revision: service.revision,
        generation: registry.generation(&service.id),
        endpoints: service.endpoints.clone(),
        models: service.models.clone(),
        credential,
        claude_state_dir: service.claude_state_dir.clone(),
    })
}

/// Which service a request aims at before it is checked against the server.
/// The sentinel `None` means "no opinion", not the built-in service: that is
/// explicit and has a reference of its own.
fn aimed_service(
    current: Option<&domovoi_model::typed::ModelSelection>,
    requested: &mut domovoi_model::typed::ModelSelection,
) -> Option<ModelServiceRef> {
    let same_agent = current.is_some_and(|c| c.instance_id == requested.instance_id);
    match requested.model_service.take() {
        Some(service) => Some(service),
        None if same_agent => current.and_then(|c| c.model_service.clone()),
        None => None,
    }
}

/// Resolves the service a requested model selection means.
///
/// A client from before model services omits the service. On the same agent
/// that keeps the conversation's current service. On a new chat or another
/// agent it expresses no opinion, and the agent's default service applies:
/// the server's chosen one where set (with its main model, unless the
/// requested model is one it offers), otherwise the agent's own. A model the
/// retained service does not offer is refused rather than moved to another
/// destination.
pub fn normalize_selection(
    current: Option<&domovoi_model::typed::ModelSelection>,
    mut requested: domovoi_model::typed::ModelSelection,
) -> Result<domovoi_model::typed::ModelSelection, String> {
    let selected = aimed_service(current, &mut requested);
    let userdata = || {
        crate::state::STATE
            .get()
            .map(|s| s.paths.userdata.clone())
            .ok_or_else(|| "Model services are not available yet.".to_owned())
    };
    let driver =
        crate::orchestration::commands::driver_for_instance(requested.instance_id.as_str());
    let Some(selected) = selected else {
        let Ok(userdata) = userdata() else {
            requested.model_service = None;
            return Ok(requested);
        };
        return apply_default(&userdata, &driver, requested);
    };
    if selected.is_native() {
        requested.model_service = Some(ModelServiceRef::native());
        return Ok(requested);
    }
    let resolved = resolve(&userdata()?, &selected, &driver, &requested.model)?;
    requested.model_service = Some(resolved.reference());
    Ok(requested)
}

/// A selection that names no service, on the agent's default service.
fn apply_default(
    userdata: &Path,
    driver: &str,
    mut requested: domovoi_model::typed::ModelSelection,
) -> Result<domovoi_model::typed::ModelSelection, String> {
    let chosen = default_for(userdata, driver).filter(|d| !d.is_native());
    let Some(chosen) = chosen else {
        requested.model_service = None;
        return Ok(requested);
    };
    let service = resolve_definition(userdata, &chosen, driver)?;
    if !service.models_for(driver).any(|m| m.id == requested.model) {
        let main = service
            .endpoints
            .anthropic
            .as_ref()
            .and_then(|a| a.roles.as_ref())
            .map(|r| r.main.clone())
            .filter(|main| driver == CLAUDE && service.models_for(driver).any(|m| &m.id == main));
        requested.model = main
            .or_else(|| service.models_for(driver).next().map(|m| m.id.clone()))
            .ok_or_else(|| {
                format!(
                    "{} offers no models to {}.",
                    service.label,
                    agent_name(driver)
                )
            })?;
        // The requested model's options belong to another model.
        requested.options = None;
    }
    requested.model_service = Some(service.reference());
    Ok(requested)
}

/// The models configured services add to an agent's picker.
pub fn picker_models(
    userdata: &Path,
    driver: &str,
) -> Vec<domovoi_model::typed::ServerProviderModel> {
    let Ok(snapshot) = at(userdata).snapshot() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for service in &snapshot.file.services {
        if issue(service, snapshot.credential(&service.id), driver).is_some() {
            continue;
        }
        let reference = ModelServiceRef::new(&service.id, service.revision);
        for model in service.models.iter().filter(|m| m.offered_to(driver)) {
            out.push(domovoi_model::typed::ServerProviderModel {
                slug: model.id.clone(),
                name: model.label.clone(),
                short_name: None,
                sub_provider: Some(service.label.clone()),
                aliases: None,
                badge: None,
                is_custom: true,
                is_default: Some(false),
                is_legacy: None,
                supports_text_generation: Some(false),
                capabilities: Some(domovoi_model::typed::ModelCapabilities {
                    option_descriptors: Some(if driver == CODEX {
                        codex::option_descriptors(model)
                    } else {
                        Vec::new()
                    }),
                }),
                model_service: Some(reference.clone()),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_model::typed::{ModelServiceAnthropicEndpoint, ModelServiceResponsesEndpoint};

    fn temp() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("domovoi-services-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn model(id: &str) -> ModelServiceModel {
        ModelServiceModel {
            id: id.into(),
            label: id.into(),
            ..Default::default()
        }
    }

    fn responses(url: &str) -> ModelServiceEndpoints {
        ModelServiceEndpoints {
            responses: Some(ModelServiceResponsesEndpoint { url: url.into() }),
            anthropic: None,
        }
    }

    fn input(
        id: Option<&str>,
        endpoints: ModelServiceEndpoints,
        key: Option<&str>,
    ) -> ModelServiceSaveInput {
        ModelServiceSaveInput {
            id: id.map(str::to_owned),
            label: "DeepSeek".into(),
            endpoints,
            models: vec![model("deepseek-chat")],
            credential: key.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn addresses_make_a_new_revision_and_keys_a_new_generation() {
        let dir = temp();
        let first = save(
            &dir,
            input(None, responses("https://api.example.test/v1"), Some("one")),
        )
        .unwrap();
        assert_eq!(first.revision, 1);
        let registry = at(&dir);
        let generation = registry.generation(&first.id);

        let mut more_models = input(
            Some(&first.id),
            responses("https://api.example.test/v1"),
            None,
        );
        more_models.models.push(model("deepseek-reasoner"));
        assert_eq!(save(&dir, more_models).unwrap().revision, 1);
        assert_eq!(registry.generation(&first.id), generation);

        let rotated = save(
            &dir,
            input(
                Some(&first.id),
                responses("https://api.example.test/v1"),
                Some("two"),
            ),
        )
        .unwrap();
        assert_eq!(rotated.revision, 1, "a new key keeps the conversations");
        assert_eq!(registry.generation(&first.id), generation + 1);
        let resolved = resolve(
            &dir,
            &ModelServiceRef::new(&first.id, 1),
            CODEX,
            "deepseek-chat",
        )
        .unwrap();
        assert_eq!(resolved.credential.as_deref(), Some("two"));
        assert_eq!(resolved.generation, generation + 1);

        let moved = save(
            &dir,
            input(
                Some(&first.id),
                responses("https://other.example.test/v1"),
                None,
            ),
        )
        .unwrap();
        assert_eq!(moved.revision, 2);
        assert!(
            resolve(
                &dir,
                &ModelServiceRef::new(&first.id, 1),
                CODEX,
                "deepseek-chat"
            )
            .is_err()
        );
        assert!(
            resolve(
                &dir,
                &ModelServiceRef::new(&first.id, 2),
                CODEX,
                "deepseek-chat"
            )
            .is_ok()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn claude_roles_are_part_of_the_destination() {
        let dir = temp();
        let anthropic = |main: &str| ModelServiceEndpoints {
            anthropic: Some(ModelServiceAnthropicEndpoint {
                url: "https://api.example.test/anthropic".into(),
                roles: Some(ModelServiceClaudeRoles {
                    main: main.into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            responses: None,
        };
        let first = save(&dir, input(None, anthropic("a"), Some("k"))).unwrap();
        let second = save(&dir, input(Some(&first.id), anthropic("b"), None)).unwrap();
        assert_eq!(second.revision, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_service_serves_both_agents_with_one_key() {
        let dir = temp();
        let both = ModelServiceEndpoints {
            anthropic: Some(ModelServiceAnthropicEndpoint {
                url: "https://api.example.test/anthropic".into(),
                ..Default::default()
            }),
            responses: Some(ModelServiceResponsesEndpoint {
                url: "https://api.example.test".into(),
            }),
        };
        let mut both_input = input(None, both, Some("key"));
        both_input.models = vec![
            model("shared"),
            ModelServiceModel {
                agents: Some(vec![CLAUDE.into()]),
                ..model("claude-only")
            },
        ];
        let saved = save(&dir, both_input).unwrap();
        assert!(saved.available_for(CLAUDE) && saved.available_for(CODEX));
        let reference = ModelServiceRef::new(&saved.id, 1);
        assert!(resolve(&dir, &reference, CLAUDE, "claude-only").is_ok());
        assert!(resolve(&dir, &reference, CODEX, "claude-only").is_err());
        assert_eq!(picker_models(&dir, CODEX).len(), 1);
        assert_eq!(picker_models(&dir, CLAUDE).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_keyless_local_service_is_available() {
        let dir = temp();
        let mut local = input(None, responses("http://192.168.1.20:8000/v1"), None);
        local.credential_policy = ModelServiceCredentialPolicy::None;
        let saved = save(&dir, local).unwrap();
        assert!(saved.available_for(CODEX), "{:?}", saved.agents);
        let mut keyed = input(None, responses("http://192.168.1.20:8000/v1"), Some("sk"));
        keyed.credential_policy = ModelServiceCredentialPolicy::None;
        assert!(save(&dir, keyed).is_err());
        let required = save(
            &dir,
            input(None, responses("https://api.example.test"), None),
        )
        .unwrap();
        assert!(!required.available_for(CODEX));
        assert_eq!(
            required.agents[0].issue.as_deref(),
            Some("No API key is saved.")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keys_stay_out_of_the_metadata_file() {
        let dir = temp();
        save(
            &dir,
            input(
                None,
                responses("https://api.example.test/v1"),
                Some("secret-value"),
            ),
        )
        .unwrap();
        let stored = std::fs::read_to_string(dir.join(store::FILE)).unwrap();
        assert!(!stored.contains("secret-value"));
        assert!(stored.contains("DeepSeek"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_a_default_service_resets_the_default() {
        let dir = temp();
        let saved = save(
            &dir,
            input(None, responses("https://api.example.test/v1"), Some("k")),
        )
        .unwrap();
        at(&dir)
            .update(|file, _| {
                file.defaults.codex = Some(ModelServiceRef::new(&saved.id, 1));
                Ok(((), vec![]))
            })
            .unwrap();
        let after = remove(&dir, &saved.id).unwrap();
        assert!(after.defaults.codex.is_none());
        assert!(after.services.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_work_without_a_service_takes_the_default_and_its_main_model() {
        let dir = temp();
        let mut both = input(
            None,
            ModelServiceEndpoints {
                anthropic: Some(ModelServiceAnthropicEndpoint {
                    url: "https://api.example.test/anthropic".into(),
                    roles: Some(ModelServiceClaudeRoles {
                        main: "big".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                responses: None,
            },
            Some("k"),
        );
        both.models = vec![model("small"), model("big")];
        let saved = save(&dir, both).unwrap();
        let selection = |model: &str| domovoi_model::typed::ModelSelection {
            instance_id: "claudeAgent".into(),
            model: model.into(),
            options: None,
            model_service: None,
        };
        // No default: the agent's own service.
        assert_eq!(
            apply_default(&dir, CLAUDE, selection("claude-sonnet"))
                .unwrap()
                .model_service,
            None
        );
        at(&dir)
            .update(|file, _| {
                file.defaults.claude_agent = Some(ModelServiceRef::new(&saved.id, 1));
                Ok(((), vec![]))
            })
            .unwrap();
        let chosen = apply_default(&dir, CLAUDE, selection("claude-sonnet")).unwrap();
        assert_eq!(chosen.model, "big");
        assert_eq!(
            chosen.model_service,
            Some(ModelServiceRef::new(&saved.id, 1))
        );
        let kept = apply_default(&dir, CLAUDE, selection("small")).unwrap();
        assert_eq!(kept.model, "small");
        // Codex has no default here.
        assert_eq!(
            apply_default(&dir, CODEX, selection("gpt"))
                .unwrap()
                .model_service,
            None
        );
        // An address change moves the default to the new revision.
        let mut moved = input(
            Some(&saved.id),
            ModelServiceEndpoints {
                anthropic: Some(ModelServiceAnthropicEndpoint {
                    url: "https://api.other.test/anthropic".into(),
                    roles: Some(ModelServiceClaudeRoles {
                        main: "big".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                responses: None,
            },
            None,
        );
        moved.models = vec![model("big")];
        save(&dir, moved).unwrap();
        assert_eq!(
            default_for(&dir, CLAUDE),
            Some(ModelServiceRef::new(&saved.id, 2))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_checked_service_becomes_a_default() {
        let dir = temp();
        let saved = save(
            &dir,
            input(None, responses("https://api.example.test/v1"), Some("k")),
        )
        .unwrap();
        let request = |service: Option<ModelServiceRef>| ModelServiceSetDefaultInput {
            driver: CODEX.into(),
            service,
        };
        let reference = ModelServiceRef::new(&saved.id, 1);
        let refused = set_default(&dir, request(Some(reference.clone()))).unwrap_err();
        assert!(refused.starts_with("Test DeepSeek"), "{refused}");
        assert!(
            set_default(
                &dir,
                ModelServiceSetDefaultInput {
                    driver: CLAUDE.into(),
                    service: Some(reference.clone())
                }
            )
            .is_err()
        );
        let record = |ok: bool, key: &str| {
            at(&dir)
                .update(|file, _| {
                    file.services[0].checks.insert(
                        CODEX.into(),
                        store::StoredCheck {
                            check: domovoi_model::typed::ModelServiceCheck {
                                ok,
                                at: "now".into(),
                                message: String::new(),
                            },
                            revision: 1,
                            credential: store::fingerprint(Some(key)),
                        },
                    );
                    Ok(((), vec![]))
                })
                .unwrap();
        };
        record(false, "k");
        assert!(set_default(&dir, request(Some(reference.clone()))).is_err());
        record(true, "other");
        assert!(
            set_default(&dir, request(Some(reference.clone()))).is_err(),
            "a check of another key"
        );
        record(true, "k");
        let listed = set_default(&dir, request(Some(reference.clone()))).unwrap();
        assert_eq!(listed.defaults.codex, Some(reference.clone()));
        assert_eq!(
            listed.services[0]
                .agent(CODEX)
                .unwrap()
                .last_check
                .as_ref()
                .map(|c| c.ok),
            Some(true)
        );
        // A new key hides the old check.
        let rotated = save(
            &dir,
            input(
                Some(&saved.id),
                responses("https://api.example.test/v1"),
                Some("k2"),
            ),
        )
        .unwrap();
        assert!(rotated.agent(CODEX).unwrap().last_check.is_none());
        assert!(
            set_default(&dir, request(None))
                .unwrap()
                .defaults
                .codex
                .is_none()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_unreachable_draft_fails_its_check_without_saving_anything() {
        let dir = temp();
        let mut draft = input(None, responses("http://127.0.0.1:9/v1"), Some("k"));
        draft.credential_policy = ModelServiceCredentialPolicy::Optional;
        let result = test(
            &dir,
            ModelServiceTarget {
                id: None,
                draft: Some(draft),
            },
        )
        .await
        .unwrap();
        assert_eq!(result.checks.len(), 1);
        assert!(!result.checks[0].check.ok);
        assert!(
            result.checks[0].check.message.contains("Could not reach"),
            "{}",
            result.checks[0].check.message
        );
        assert!(!dir.join(store::FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_older_client_keeps_the_service_but_can_choose_the_built_in_one() {
        let current = domovoi_model::typed::ModelSelection {
            instance_id: "codex".into(),
            model: "deepseek-chat".into(),
            options: None,
            model_service: Some(ModelServiceRef::new("deep", 3)),
        };
        let mut same_model = current.clone();
        same_model.model = "deepseek-reasoner".into();
        same_model.model_service = None;
        assert_eq!(
            aimed_service(Some(&current), &mut same_model),
            Some(ModelServiceRef::new("deep", 3))
        );

        let mut native = current.clone();
        native.model_service = Some(ModelServiceRef::native());
        assert_eq!(
            aimed_service(Some(&current), &mut native),
            Some(ModelServiceRef::native())
        );

        let mut new_chat = current.clone();
        new_chat.model_service = None;
        assert_eq!(aimed_service(None, &mut new_chat), None);

        let mut other_agent = current.clone();
        other_agent.instance_id = "claudeAgent".into();
        other_agent.model_service = None;
        assert_eq!(aimed_service(Some(&current), &mut other_agent), None);
    }
}
