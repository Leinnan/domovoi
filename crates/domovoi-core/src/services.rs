//! Model services: the vendor and self-hosted APIs Codex and Claude Code can
//! run on, their presets, each agent's default, and the editor that adds
//! and changes them, shared by every client.
//!
//! An API key never enters the model: it travels only in the event that
//! saves, tests or lists models with it, and from there in that request.

#![expect(
    clippy::disallowed_types,
    reason = "replies of the modelServices.* routes arrive as JSON"
)]

use crate::model::Model;
use crate::rpc::Route;
use crate::update::{Cmd, call};
use crate::view::{
    DetectedServiceView, LimitWindowView, ModelServicesView, ProviderBalanceAmountView,
    ProviderBalanceView, ProviderLimitsView, ProviderPlanUsageAllowanceView, ProviderPlanUsageView,
    ProviderPlanUsageWindowView, ServiceAgentView, ServiceCheckView, ServiceDefaultChoiceView,
    ServiceDefaultView, ServiceEditorView, ServiceModelRowView, ServicePresetView, ServiceRowView,
};
use crate::{Event, ServiceModelDraft};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    DetectedModelService, DetectedModelServiceList, ModelService, ModelServiceAgentCheck,
    ModelServiceAnthropicEndpoint, ModelServiceAuth, ModelServiceClaudeRoles,
    ModelServiceCredentialPolicy, ModelServiceDefaults, ModelServiceDiscoverInput,
    ModelServiceDiscovered, ModelServiceEndpoints, ModelServiceList, ModelServiceModel,
    ModelServicePreset, ModelServicePresetList, ModelServiceRef, ModelServiceResponsesEndpoint,
    ModelServiceSaveInput, ModelServiceSetDefaultInput, ModelServiceTarget, ModelServiceTestResult,
    ServerProviderBalanceIssue, ServerProviderPlanUsageIssue,
};
use serde_json::Value;
use std::collections::HashSet;

const CLAUDE: &str = "claudeAgent";
const CODEX: &str = "codex";

/// What clients are told about where the key goes.
const KEY_NOTE: &str = "The key is kept on the server, never on this device. Claude Code and Codex receive it in their environment, where the commands they run can read it.";

#[derive(Default)]
pub struct State {
    /// The list has been asked for (Settings showed it): later provider
    /// changes, which may be balance or availability changes, refresh it.
    loaded: bool,
    defaults: ModelServiceDefaults,
    presets: Vec<ModelServicePreset>,
    /// Local oMLX servers returned by the last manual "Detect oMLX" click.
    detected: Vec<DetectedModelService>,
    detecting: bool,
    detect_message: String,
    editor: Option<Editor>,
    /// Saved services whose check is under way.
    testing: HashSet<String>,
    attempt: u64,
}

/// The service being added or changed.
struct Editor {
    /// The saved service's id and revision; none for a new one.
    saved: Option<(String, u64)>,
    preset_id: Option<String>,
    preset_version: Option<u64>,
    label: String,
    use_claude: bool,
    claude: ModelServiceAnthropicEndpoint,
    use_codex: bool,
    codex_url: String,
    models: Vec<ModelServiceModel>,
    policy: ModelServiceCredentialPolicy,
    key_saved: bool,
    attempt: u64,
    saving: bool,
    error: String,
    testing: bool,
    checks: Vec<ModelServiceAgentCheck>,
    discovering: bool,
    discovered: Vec<ModelServiceModel>,
    discover_message: String,
}

impl Editor {
    fn from_parts(
        saved: Option<(String, u64)>,
        label: String,
        preset_id: Option<String>,
        preset_version: Option<u64>,
        endpoints: &ModelServiceEndpoints,
        models: Vec<ModelServiceModel>,
        policy: ModelServiceCredentialPolicy,
        key_saved: bool,
        attempt: u64,
    ) -> Self {
        Self {
            saved,
            preset_id,
            preset_version,
            label,
            use_claude: endpoints.anthropic.is_some(),
            claude: endpoints.anthropic.clone().unwrap_or_default(),
            use_codex: endpoints.responses.is_some(),
            codex_url: endpoints
                .responses
                .as_ref()
                .map(|r| r.url.clone())
                .unwrap_or_default(),
            models,
            policy,
            key_saved,
            attempt,
            saving: false,
            error: String::new(),
            testing: false,
            checks: Vec::new(),
            discovering: false,
            discovered: Vec::new(),
            discover_message: String::new(),
        }
    }

    fn endpoints(&self) -> ModelServiceEndpoints {
        let mut claude = self.claude.clone();
        claude.url = claude.url.trim().to_owned();
        if let Some(roles) = claude.roles.as_mut() {
            roles.main = roles.main.trim().to_owned();
        }
        ModelServiceEndpoints {
            anthropic: self.use_claude.then_some(claude),
            responses: self.use_codex.then(|| ModelServiceResponsesEndpoint {
                url: self.codex_url.trim().to_owned(),
            }),
        }
    }

    fn input(&self, key: Option<String>) -> ModelServiceSaveInput {
        ModelServiceSaveInput {
            id: self.saved.as_ref().map(|(id, _)| id.clone()),
            label: self.label.trim().to_owned(),
            preset_id: self.preset_id.clone(),
            preset_version: self.preset_version,
            endpoints: self.endpoints(),
            models: self.models.clone(),
            credential_policy: self.policy,
            credential: key,
        }
    }

    fn target(&self, key: Option<String>) -> ModelServiceTarget {
        ModelServiceTarget {
            id: self.saved.as_ref().map(|(id, _)| id.clone()),
            draft: Some(self.input(key)),
        }
    }

    /// What stops the draft being saved, in words, before the server is asked.
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let label = self.label.trim();
        if label.is_empty() {
            problems.push("Give the service a name.".to_owned());
        } else if label.chars().count() > 80 {
            problems.push("Keep the name under 80 characters.".to_owned());
        }
        if !self.use_claude && !self.use_codex {
            problems.push("Give an address for Claude Code, Codex or both.".to_owned());
        }
        let address = |url: &str, agent: &str, problems: &mut Vec<String>| {
            let url = url.trim();
            if url.is_empty() {
                problems.push(format!("Give the address {agent} uses."));
            } else if !(url.starts_with("https://") || url.starts_with("http://")) {
                problems.push(format!(
                    "{agent}'s address starts with https:// (or http:// on your own network)."
                ));
            }
        };
        if self.use_claude {
            address(&self.claude.url, "Claude Code", &mut problems);
            if !self.models.iter().any(|m| m.offered_to(CLAUDE)) {
                problems.push("Add a model for Claude Code.".to_owned());
            }
        }
        if self.use_codex {
            address(&self.codex_url, "Codex", &mut problems);
            if !self.models.iter().any(|m| m.offered_to(CODEX)) {
                problems.push("Add a model for Codex.".to_owned());
            }
        }
        let mut seen = HashSet::new();
        for model in &self.models {
            if model.id.trim().is_empty() {
                problems.push("Every model needs its id.".to_owned());
                break;
            }
            if !seen.insert(model.id.trim()) {
                problems.push(format!("{} is listed twice.", model.id.trim()));
                break;
            }
        }
        problems
    }

    /// Whether saving changes where the service's conversations run, so
    /// those started before cannot continue.
    fn moves(&self, saved: Option<&ModelService>) -> bool {
        let Some(saved) = saved else {
            return false;
        };
        let now = self.endpoints();
        let was = &saved.endpoints;
        let claude = |e: &ModelServiceEndpoints| {
            e.anthropic.as_ref().map(|a| {
                (
                    a.url.trim_end_matches('/').to_owned(),
                    a.auth,
                    a.roles.clone(),
                )
            })
        };
        let codex = |e: &ModelServiceEndpoints| {
            e.responses
                .as_ref()
                .map(|r| r.url.trim_end_matches('/').to_owned())
        };
        claude(&now) != claude(was) || codex(&now) != codex(was)
    }
}

fn agent_name(driver: &str) -> &'static str {
    if driver == CLAUDE {
        "Claude Code"
    } else {
        "Codex"
    }
}

fn bool_value(value: &str) -> bool {
    matches!(value, "true" | "1" | "yes" | "on")
}

/// Loads the services, their presets and defaults (Settings opened).
pub fn load(model: &mut Model) -> Cmd {
    model.services.loaded = true;
    Command::all([
        call(
            model,
            crate::requests::model_services_list(),
            Route::ModelServices,
        ),
        call(
            model,
            crate::requests::model_services_presets(),
            Route::ServicePresets,
        ),
    ])
}

/// Whether the services have been asked for (Settings, Usage, or connect).
pub fn loaded(model: &Model) -> bool {
    model.services.loaded
}

/// Loads the services if they have not been asked for yet.
pub fn ensure_loaded(model: &mut Model) -> Cmd {
    if model.services.loaded {
        return Command::done();
    }
    load(model)
}

/// Refreshes every readable service's balance and coding-plan usage.
pub fn refresh_all_reports(model: &mut Model) -> Cmd {
    if !model.services.loaded {
        model.services.loaded = true;
    }
    Command::all([
        call(
            model,
            crate::requests::model_service_balance_refresh(None),
            Route::ModelServices,
        ),
        call(
            model,
            crate::requests::model_service_usage_refresh(None),
            Route::ModelServices,
        ),
    ])
}

/// Finds a configured model service by id.
pub fn find<'a>(model: &'a Model, service_id: &str) -> Option<&'a ModelService> {
    model.model_services.iter().find(|s| s.id == service_id)
}

/// Provider statuses changed: a service's availability or balance may have.
pub fn providers_changed(model: &mut Model) -> Cmd {
    if !model.services.loaded {
        return Command::done();
    }
    call(
        model,
        crate::requests::model_services_list(),
        Route::ModelServices,
    )
}

fn editor_mut(model: &mut Model) -> Option<&mut Editor> {
    model.services.editor.as_mut()
}

pub fn event(model: &mut Model, event: Event) -> Cmd {
    match event {
        Event::DetectLocalModelServices => {
            if model.services.detecting {
                return Command::done();
            }
            model.services.detecting = true;
            model.services.detect_message.clear();
            call(
                model,
                crate::requests::model_services_detect_local(),
                Route::DetectedModelServices,
            )
            .and(render())
        }
        Event::StartDetectedServiceDraft { detected_id } => {
            let Some(detected) = model
                .services
                .detected
                .iter()
                .find(|d| d.id == detected_id)
                .cloned()
            else {
                return Command::done();
            };
            model.services.attempt += 1;
            let attempt = model.services.attempt;
            let saved = detected
                .configured_service_id
                .as_deref()
                .and_then(|id| model.model_services.iter().find(|s| s.id == id));
            let editor = if let Some(saved) = saved {
                let mut editor = Editor::from_parts(
                    Some((saved.id.clone(), saved.revision)),
                    saved.label.clone(),
                    saved.preset_id.clone(),
                    saved.preset_version,
                    &saved.endpoints,
                    saved.models.clone(),
                    saved.credential_policy,
                    saved.credential_set,
                    attempt,
                );
                let missing = detected
                    .models
                    .iter()
                    .filter(|m| !saved.models.iter().any(|existing| existing.id == m.id))
                    .count();
                editor.discover_message = match missing {
                    0 => format!("All detected models are already listed on {}.", saved.label),
                    1 => format!("Found 1 new model on {}.", detected.label),
                    n => format!("Found {n} new models on {}.", detected.label),
                };
                editor.discovered = detected.models;
                editor
            } else {
                let preset = model
                    .services
                    .presets
                    .iter()
                    .find(|p| p.id == detected.preset_id);
                let mut endpoints = detected.endpoints.clone();
                let main = detected
                    .default_model
                    .clone()
                    .filter(|d| detected.models.iter().any(|m| &m.id == d))
                    .or_else(|| detected.models.first().map(|m| m.id.clone()));
                if let Some(main) = main
                    && let Some(anthropic) = endpoints.anthropic.as_mut()
                {
                    anthropic.roles = Some(ModelServiceClaudeRoles {
                        main,
                        ..Default::default()
                    });
                }
                let policy = if detected.auth_required {
                    ModelServiceCredentialPolicy::Required
                } else {
                    ModelServiceCredentialPolicy::Optional
                };
                Editor::from_parts(
                    None,
                    preset
                        .map(|p| p.label.clone())
                        .unwrap_or_else(|| detected.label.clone()),
                    Some(detected.preset_id.clone()),
                    preset.map(|p| p.version),
                    &endpoints,
                    detected.models,
                    policy,
                    false,
                    attempt,
                )
            };
            model.services.editor = Some(editor);
            render()
        }
        Event::StartServiceDraft {
            preset_id,
            service_id,
        } => {
            model.services.attempt += 1;
            let attempt = model.services.attempt;
            let editor = if let Some(saved) = model
                .model_services
                .iter()
                .find(|s| !service_id.is_empty() && s.id == service_id)
            {
                Editor::from_parts(
                    Some((saved.id.clone(), saved.revision)),
                    saved.label.clone(),
                    saved.preset_id.clone(),
                    saved.preset_version,
                    &saved.endpoints,
                    saved.models.clone(),
                    saved.credential_policy,
                    saved.credential_set,
                    attempt,
                )
            } else if let Some(preset) = model.services.presets.iter().find(|p| p.id == preset_id) {
                Editor::from_parts(
                    None,
                    preset.label.clone(),
                    Some(preset.id.clone()),
                    Some(preset.version),
                    &preset.endpoints,
                    preset.models.clone(),
                    preset.credential_policy,
                    false,
                    attempt,
                )
            } else {
                Editor::from_parts(
                    None,
                    String::new(),
                    None,
                    None,
                    &ModelServiceEndpoints::default(),
                    Vec::new(),
                    ModelServiceCredentialPolicy::Required,
                    false,
                    attempt,
                )
            };
            model.services.editor = Some(editor);
            render()
        }
        Event::EditServiceDraft { field, value } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            match field.as_str() {
                "label" => editor.label = value,
                "useClaude" => editor.use_claude = bool_value(&value),
                "useCodex" => editor.use_codex = bool_value(&value),
                "claudeUrl" => editor.claude.url = value,
                "codexUrl" => editor.codex_url = value,
                "claudeAuth" => {
                    editor.claude.auth = if value == "apiKey" {
                        ModelServiceAuth::ApiKey
                    } else {
                        ModelServiceAuth::Bearer
                    }
                }
                "claudeModel" => {
                    let value = value.trim().to_owned();
                    let roles = editor
                        .claude
                        .roles
                        .get_or_insert_with(ModelServiceClaudeRoles::default);
                    roles.main = value.clone();
                    roles.opus = Some(value.clone()).filter(|v| !v.is_empty());
                    roles.sonnet = Some(value).filter(|v| !v.is_empty());
                }
                "claudeSmallModel" => {
                    let value = Some(value.trim().to_owned()).filter(|v| !v.is_empty());
                    let roles = editor
                        .claude
                        .roles
                        .get_or_insert_with(ModelServiceClaudeRoles::default);
                    roles.haiku = value.clone();
                    roles.subagent = value;
                }
                "credentialPolicy" => {
                    editor.policy = match value.as_str() {
                        "optional" => ModelServiceCredentialPolicy::Optional,
                        "none" => ModelServiceCredentialPolicy::None,
                        _ => ModelServiceCredentialPolicy::Required,
                    }
                }
                _ => return Command::done(),
            }
            // A changed draft has not been checked.
            editor.checks.clear();
            editor.error.clear();
            render()
        }
        Event::SetServiceDraftModels { models } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            editor.models = models.into_iter().map(model_from_draft).collect();
            editor.checks.clear();
            render()
        }
        Event::AddDiscoveredServiceModels { ids } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            for id in ids {
                if editor.models.iter().any(|m| m.id == id) {
                    continue;
                }
                if let Some(found) = editor.discovered.iter().find(|m| m.id == id) {
                    editor.models.push(found.clone());
                }
            }
            render()
        }
        Event::CancelServiceDraft => {
            model.services.editor = None;
            render()
        }
        Event::SaveServiceDraft { key } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            let problems = editor.problems();
            if let Some(first) = problems.first() {
                editor.error = first.clone();
                return render();
            }
            editor.saving = true;
            editor.error.clear();
            let request = crate::requests::model_service_save(&editor.input(key));
            let attempt = editor.attempt;
            call(model, request, Route::ServiceDraftSaved(attempt)).and(render())
        }
        Event::TestServiceDraft { key } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            if let Some(first) = editor.problems().first() {
                editor.error = first.clone();
                return render();
            }
            editor.testing = true;
            editor.checks.clear();
            editor.error.clear();
            let request = crate::requests::model_service_test(&editor.target(key));
            let attempt = editor.attempt;
            call(model, request, Route::ServiceDraftTest(attempt)).and(render())
        }
        Event::DiscoverServiceModels { driver, key } => {
            let Some(editor) = editor_mut(model) else {
                return Command::done();
            };
            editor.discovering = true;
            editor.discover_message.clear();
            let input = ModelServiceDiscoverInput {
                target: editor.target(key),
                driver,
            };
            let request = crate::requests::model_service_discover(&input);
            let attempt = editor.attempt;
            call(model, request, Route::ServiceDraftDiscover(attempt)).and(render())
        }
        Event::TestModelService { id } => {
            if !model.services.testing.insert(id.clone()) {
                return Command::done();
            }
            let target = ModelServiceTarget {
                id: Some(id.clone()),
                draft: None,
            };
            call(
                model,
                crate::requests::model_service_test(&target),
                Route::ServiceTest(id),
            )
            .and(render())
        }
        Event::SetDefaultModelService { driver, service_id } => {
            let service = model
                .model_services
                .iter()
                .find(|s| !service_id.is_empty() && s.id == service_id)
                .map(|s| ModelServiceRef::new(&s.id, s.revision));
            let input = ModelServiceSetDefaultInput { driver, service };
            call(
                model,
                crate::requests::model_service_set_default(&input),
                Route::ModelServices,
            )
        }
        Event::RefreshServiceBalance { id } => call(
            model,
            crate::requests::model_service_balance_refresh(Some(&id)),
            Route::ModelServices,
        ),
        Event::RefreshServiceUsage { id } => call(
            model,
            crate::requests::model_service_usage_refresh(Some(&id)),
            Route::ModelServices,
        ),
        _ => Command::done(),
    }
}

fn model_from_draft(draft: ServiceModelDraft) -> ModelServiceModel {
    let efforts: Vec<String> = draft
        .reasoning_efforts
        .into_iter()
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let agents: Vec<String> = draft.agents.into_iter().filter(|a| !a.is_empty()).collect();
    let id = draft.id.trim().to_owned();
    ModelServiceModel {
        label: Some(draft.label.trim().to_owned())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| id.clone()),
        id,
        description: None,
        context_window: (draft.context_window > 0).then_some(draft.context_window),
        reasoning_efforts: (!efforts.is_empty()).then_some(efforts),
        agents: (!agents.is_empty()).then_some(agents),
    }
}

fn read<T: serde::de::DeserializeOwned>(
    model: &mut Model,
    what: &'static str,
    value: Value,
) -> Option<T> {
    match serde_json::from_value(value) {
        Ok(read) => Some(read),
        Err(why) => {
            model.left_out(what, &why);
            None
        }
    }
}

fn store(model: &mut Model, list: ModelServiceList) {
    model.model_services = list.services;
    model.services.defaults = list.defaults;
}

fn check_summary(label: &str, checks: &[ModelServiceAgentCheck]) -> (bool, String) {
    let ok = !checks.is_empty() && checks.iter().all(|c| c.check.ok);
    let parts: Vec<String> = checks
        .iter()
        .map(|c| format!("{}: {}", agent_name(&c.driver), c.check.message))
        .collect();
    (ok, format!("{label} — {}", parts.join(" ")))
}

/// Whether a reply on `route` is this module's.
pub fn owns(route: &Route) -> bool {
    matches!(
        route,
        Route::ModelServices
            | Route::ModelServiceRemoved
            | Route::ModelServiceSaved
            | Route::ServicePresets
            | Route::DetectedModelServices
            | Route::ServiceDraftSaved(_)
            | Route::ServiceDraftTest(_)
            | Route::ServiceDraftDiscover(_)
            | Route::ServiceTest(_)
    )
}

/// A reply to one of this module's routes ([`owns`]).
pub fn answered(model: &mut Model, route: &Route, value: Value) -> Vec<Cmd> {
    match route {
        Route::ModelServices | Route::ModelServiceRemoved => {
            if let Some(list) = read::<ModelServiceList>(model, "the model services", value) {
                store(model, list);
                reconcile_detected(model);
            }
        }
        Route::ModelServiceSaved => {
            if let Some(saved) = read::<ModelService>(model, "the saved model service", value) {
                upsert(model, saved);
                reconcile_detected(model);
            }
        }
        Route::ServicePresets => {
            if let Some(list) = read::<ModelServicePresetList>(model, "the service presets", value)
            {
                model.services.presets = list.presets;
            }
        }
        Route::DetectedModelServices => {
            model.services.detecting = false;
            if let Some(found) =
                read::<DetectedModelServiceList>(model, "the detected local servers", value)
            {
                model.services.detected = found.detected;
                model.services.detect_message = found.message.unwrap_or_default();
                reconcile_detected(model);
            }
        }
        Route::ServiceDraftSaved(attempt) => {
            let saved = read::<ModelService>(model, "the saved model service", value);
            if let Some(saved) = saved {
                let label = saved.label.clone();
                let new = model
                    .services
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.saved.is_none());
                upsert(model, saved);
                reconcile_detected(model);
                if model
                    .services
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.attempt == *attempt)
                {
                    model.services.editor = None;
                }
                model.toast(
                    "success",
                    if new {
                        format!("{label} added. Test it to make it a default.")
                    } else {
                        format!("{label} saved.")
                    },
                );
            }
            // Its availability and default may have changed.
            return vec![call(
                model,
                crate::requests::model_services_list(),
                Route::ModelServices,
            )];
        }
        Route::ServiceDraftTest(attempt) => {
            let result = read::<ModelServiceTestResult>(model, "the service check", value);
            if let Some(editor) = model
                .services
                .editor
                .as_mut()
                .filter(|e| e.attempt == *attempt)
            {
                editor.testing = false;
                editor.checks = result.map(|r| r.checks).unwrap_or_default();
            }
            if model
                .services
                .editor
                .as_ref()
                .is_some_and(|e| e.saved.is_some())
            {
                return vec![call(
                    model,
                    crate::requests::model_services_list(),
                    Route::ModelServices,
                )];
            }
        }
        Route::ServiceDraftDiscover(attempt) => {
            let found = read::<ModelServiceDiscovered>(model, "the service's models", value);
            if let Some(editor) = model
                .services
                .editor
                .as_mut()
                .filter(|e| e.attempt == *attempt)
            {
                editor.discovering = false;
                match found {
                    Some(found) => {
                        editor.discover_message = found.message.unwrap_or_default();
                        editor.discovered = found.models;
                    }
                    None => {
                        editor.discover_message = "The service's answer could not be read.".into()
                    }
                }
            }
        }
        Route::ServiceTest(id) => {
            model.services.testing.remove(id);
            let label = model
                .model_services
                .iter()
                .find(|s| &s.id == id)
                .map(|s| s.label.clone())
                .unwrap_or_else(|| "The service".into());
            if let Some(result) = read::<ModelServiceTestResult>(model, "the service check", value)
            {
                let (ok, message) = check_summary(&label, &result.checks);
                model.toast(if ok { "success" } else { "error" }, message);
            }
            return vec![call(
                model,
                crate::requests::model_services_list(),
                Route::ModelServices,
            )];
        }
        _ => {}
    }
    vec![]
}

fn upsert(model: &mut Model, saved: ModelService) {
    match model.model_services.iter_mut().find(|s| s.id == saved.id) {
        Some(existing) => *existing = saved,
        None => model.model_services.push(saved),
    }
}

/// A failed call of one of this module's routes ([`owns`]).
pub fn failed(model: &mut Model, route: &Route, message: String) {
    match route {
        Route::ModelServices
        | Route::ModelServiceRemoved
        | Route::ModelServiceSaved
        | Route::ServicePresets => model.toast("error", message),
        Route::DetectedModelServices => {
            model.services.detecting = false;
            model.services.detect_message = message.clone();
            model.toast("error", message);
        }
        Route::ServiceDraftSaved(attempt) => {
            match model
                .services
                .editor
                .as_mut()
                .filter(|e| e.attempt == *attempt)
            {
                Some(editor) => {
                    editor.saving = false;
                    editor.error = message;
                }
                None => model.toast("error", message),
            }
        }
        Route::ServiceDraftTest(attempt) => {
            if let Some(editor) = model
                .services
                .editor
                .as_mut()
                .filter(|e| e.attempt == *attempt)
            {
                editor.testing = false;
                editor.error = message;
            }
        }
        Route::ServiceDraftDiscover(attempt) => {
            if let Some(editor) = model
                .services
                .editor
                .as_mut()
                .filter(|e| e.attempt == *attempt)
            {
                editor.discovering = false;
                editor.discover_message = message;
            }
        }
        Route::ServiceTest(id) => {
            model.services.testing.remove(id);
            model.toast("error", message);
        }
        _ => {}
    }
}

fn local_origin_key(raw: &str) -> Option<(String, String, u16)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split('/').next()?;
    let default_port = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let (addr, tail) = after_open.split_once(']')?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse::<u16>().ok()?,
            None if tail.is_empty() => default_port,
            None => return None,
        };
        (addr, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            (authority, default_port)
        } else {
            (h, p.parse::<u16>().ok()?)
        }
    } else {
        (authority, default_port)
    };
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    let normalized = if lower == "localhost"
        || lower == "::1"
        || lower == "127.0.0.1"
        || lower.starts_with("127.")
    {
        "loopback".to_owned()
    } else {
        lower
    };
    Some((scheme, normalized, port))
}

/// Re-matches cached detection entries against `model.model_services` in
/// memory (no network probe, no `~/.omlx/settings.json` read).
fn reconcile_detected(model: &mut Model) {
    for detected in &mut model.services.detected {
        let key = local_origin_key(&detected.base_url);
        let matched = key.as_ref().and_then(|target| {
            model.model_services.iter().find(|s| {
                s.endpoints
                    .anthropic
                    .as_ref()
                    .and_then(|a| local_origin_key(&a.url))
                    .as_ref()
                    == Some(target)
                    || s.endpoints
                        .responses
                        .as_ref()
                        .and_then(|r| local_origin_key(&r.url))
                        .as_ref()
                        == Some(target)
            })
        });
        detected.configured_service_id = matched.map(|s| s.id.clone());
        detected.new_models_count = matched
            .map(|s| {
                detected
                    .models
                    .iter()
                    .filter(|m| !s.models.iter().any(|existing| existing.id == m.id))
                    .count() as u32
            })
            .unwrap_or(0);
        if !detected.auth_required {
            detected.note = match (matched, detected.new_models_count) {
                (Some(_), 1) => Some("1 new model available.".to_owned()),
                (Some(_), n) if n > 1 => Some(format!("{n} new models available.")),
                _ => None,
            };
        }
    }
}

fn model_row(model: &ModelServiceModel, in_draft: bool) -> ServiceModelRowView {
    ServiceModelRowView {
        id: model.id.clone(),
        label: model.label.clone(),
        agents: model.agents.clone().unwrap_or_default(),
        context_window: model.context_window.unwrap_or_default(),
        reasoning_efforts: model.reasoning_efforts.clone().unwrap_or_default(),
        in_draft,
    }
}

fn balance_issue(label: &str, issue: &ServerProviderBalanceIssue, observed: bool) -> String {
    match issue {
        ServerProviderBalanceIssue::CredentialRejected => {
            format!("{label} rejected the saved API key. Check it in the service's settings.")
        }
        _ if observed => {
            "Could not refresh the balance. The amount shown may be out of date.".into()
        }
        ServerProviderBalanceIssue::TemporarilyUnavailable => {
            format!("Could not read the balance from {label}.")
        }
        _ => format!("{label} returned a balance this app could not read."),
    }
}

/// A service's balance, as Usage and the service list show it.
pub fn balance(model: &Model, service: &ModelService) -> Option<ProviderBalanceView> {
    let reported = service.balance.as_ref()?;
    let observed = reported.balance.as_ref();
    Some(ProviderBalanceView {
        instance_id: String::new(),
        service_id: service.id.clone(),
        provider: service.label.clone(),
        observed: observed.is_some(),
        usable: observed.is_none_or(|b| b.usable),
        amounts: observed
            .into_iter()
            .flat_map(|b| &b.amounts)
            .map(|a| ProviderBalanceAmountView {
                currency: a.currency.clone(),
                total: a.total.clone(),
                granted: a.granted.clone().unwrap_or_default(),
                topped_up: a.topped_up.clone().unwrap_or_default(),
            })
            .collect(),
        checked: observed
            .map(|b| crate::age_label(model.shown_ms, b.checked_at.as_str()))
            .unwrap_or_default(),
        issue: reported
            .issue
            .as_ref()
            .map(|issue| balance_issue(&service.label, issue, observed.is_some()))
            .unwrap_or_default(),
        refreshing: reported.refreshing,
    })
}

/// Every service's balance, for Usage.
pub fn balances(model: &Model) -> Vec<ProviderBalanceView> {
    model
        .model_services
        .iter()
        .filter_map(|s| balance(model, s))
        .collect()
}

fn plan_usage_percent(value: &serde_json::Number) -> String {
    let number = value
        .as_f64()
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);
    let rounded = (number * 100.0).round() / 100.0;
    let mut text = format!("{rounded:.2}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    format!("{text}%")
}

fn plan_usage_bar(value: &serde_json::Number) -> u32 {
    let number = value
        .as_f64()
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);
    number.round() as u32
}

fn plan_usage_issue(label: &str, issue: &ServerProviderPlanUsageIssue, observed: bool) -> String {
    match issue {
        ServerProviderPlanUsageIssue::CredentialRejected => {
            format!("{label} rejected the saved API key. Check it in the service's settings.")
        }
        ServerProviderPlanUsageIssue::TemporarilyUnavailable if observed => {
            "Could not refresh the plan usage. The report shown is out of date.".into()
        }
        ServerProviderPlanUsageIssue::TemporarilyUnavailable => {
            format!("Could not read plan usage from {label}.")
        }
        _ if observed => format!(
            "{label} returned plan usage this app could not read. The report shown is out of date."
        ),
        _ => {
            format!("{label} returned plan usage this app could not read.")
        }
    }
}

/// A service's coding-plan usage, as Usage and the service list show it.
pub fn plan_usage(model: &Model, service: &ModelService) -> Option<ProviderPlanUsageView> {
    let reported = service.usage.as_ref()?;
    let observed = reported.usage.as_ref();
    Some(ProviderPlanUsageView {
        instance_id: String::new(),
        service_id: service.id.clone(),
        provider: service.label.clone(),
        plan: observed.and_then(|u| u.plan.clone()).unwrap_or_default(),
        observed: observed.is_some(),
        windows: observed
            .into_iter()
            .flat_map(|u| &u.windows)
            .map(|w| ProviderPlanUsageWindowView {
                label: w.label.clone(),
                percent: plan_usage_percent(&w.used_percent),
                resets: w
                    .resets_at
                    .as_ref()
                    .map(|r| crate::app::until_label(model.shown_ms, r.as_str()))
                    .unwrap_or_default(),
            })
            .collect(),
        mcp_tools: observed.and_then(|u| u.mcp_tools.as_ref()).map(|a| {
            ProviderPlanUsageAllowanceView {
                label: a.label.clone(),
                percent: plan_usage_percent(&a.used_percent),
            }
        }),
        checked: observed
            .map(|u| crate::age_label(model.shown_ms, u.checked_at.as_str()))
            .unwrap_or_default(),
        issue: reported
            .issue
            .as_ref()
            .map(|issue| plan_usage_issue(&service.label, issue, observed.is_some()))
            .unwrap_or_default(),
        refreshing: reported.refreshing,
    })
}

/// A service's coding-plan usage mapped to [`ProviderLimitsView`] so thread
/// headers, composer chips, and usage sheets render it with the same meters
/// as native provider limits. Returns `(limits, notice, checked)`.
pub fn plan_usage_as_limits(
    model: &Model,
    service: &ModelService,
) -> Option<(ProviderLimitsView, String, String)> {
    let reported = service.usage.as_ref()?;
    let observed = reported.usage.as_ref();
    let now_ms = model.shown_ms;
    let mut windows: Vec<LimitWindowView> = observed
        .into_iter()
        .flat_map(|u| &u.windows)
        .enumerate()
        .map(|(index, w)| {
            let reset_passed = w
                .resets_at
                .as_ref()
                .map(|r| crate::app::millis_from_iso(r.as_str()))
                .is_some_and(|at| at > 0 && now_ms > 0 && at <= now_ms);
            let used = if reset_passed {
                0.0
            } else {
                w.used_percent.as_f64().unwrap_or(0.0).clamp(0.0, 100.0)
            };
            let percent = used.round() as u32;
            let remaining_percent = 100u32.saturating_sub(percent);
            let resets = w
                .resets_at
                .as_ref()
                .filter(|_| !reset_passed)
                .map(|r| crate::app::until_label(now_ms, r.as_str()))
                .unwrap_or_default();
            let resets_at = w
                .resets_at
                .as_ref()
                .filter(|_| !reset_passed)
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default();
            LimitWindowView {
                id: format!("plan:{}:{index}", service.id),
                label: w.label.clone(),
                percent,
                remaining_percent,
                resets,
                high: percent >= 75,
                elapsed_percent: 0,
                pace: String::new(),
                resets_at,
            }
        })
        .collect();
    if let Some(tools) = observed.and_then(|u| u.mcp_tools.as_ref()) {
        let percent = plan_usage_bar(&tools.used_percent);
        windows.push(LimitWindowView {
            id: format!("plan:{}:mcp", service.id),
            label: tools.label.clone(),
            percent,
            remaining_percent: 100u32.saturating_sub(percent),
            resets: String::new(),
            high: percent >= 75,
            elapsed_percent: 0,
            pace: String::new(),
            resets_at: String::new(),
        });
    }
    let notice = if windows.is_empty() {
        match (&reported.issue, observed.is_some()) {
            (Some(issue), has_obs) => plan_usage_issue(&service.label, issue, has_obs),
            (None, true) => "No plan usage was reported for this key.".to_owned(),
            (None, false) => "Not checked yet.".to_owned(),
        }
    } else if let Some(issue) = &reported.issue {
        plan_usage_issue(&service.label, issue, true)
    } else {
        String::new()
    };
    let checked = observed
        .map(|u| crate::age_label(now_ms, u.checked_at.as_str()))
        .unwrap_or_default();
    let plan = observed
        .and_then(|u| u.plan.as_deref())
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or_default()
        .to_owned();
    let unavailable = reported.issue.is_some() || (observed.is_some() && windows.is_empty());
    let status = crate::present::provider_limit_status(&windows, &notice, unavailable).to_owned();
    Some((
        ProviderLimitsView {
            instance_id: String::new(),
            service_id: service.id.clone(),
            provider_key: service.id.clone(),
            kind: "plan".into(),
            provider: service.label.clone(),
            plan,
            status,
            refreshing: reported.refreshing,
            windows,
            external_label: String::new(),
            external_url: String::new(),
            checked: checked.clone(),
            notice: notice.clone(),
        },
        notice,
        checked,
    ))
}

fn agent_view(model: &Model, service: &ModelService, driver: &str) -> ServiceAgentView {
    let status = service.agent(driver);
    let url = match driver {
        CLAUDE => service.endpoints.anthropic.as_ref().map(|a| a.url.clone()),
        _ => service.endpoints.responses.as_ref().map(|r| r.url.clone()),
    }
    .unwrap_or_default();
    let issue = status.and_then(|s| s.issue.clone());
    let check = status.and_then(|s| s.last_check.as_ref());
    let (state, message) = match (&issue, check) {
        (Some(issue), _) => ("unavailable", issue.clone()),
        (None, Some(check)) if check.ok => ("ready", check.message.clone()),
        (None, Some(check)) => ("failed", check.message.clone()),
        (None, None) => ("untested", "Not tested yet.".to_owned()),
    };
    ServiceAgentView {
        driver: driver.to_owned(),
        agent: agent_name(driver).to_owned(),
        url,
        available: issue.is_none(),
        status: state.to_owned(),
        message,
        checked: check
            .map(|c| crate::age_label(model.shown_ms, &c.at))
            .unwrap_or_default(),
        is_default: model
            .services
            .defaults
            .get(driver)
            .is_some_and(|d| d.id == service.id),
    }
}

fn defaults_view(model: &Model) -> Vec<ServiceDefaultView> {
    [CLAUDE, CODEX]
        .into_iter()
        .map(|driver| {
            let mut choices = vec![ServiceDefaultChoiceView {
                service_id: String::new(),
                label: format!("{}'s own", agent_name(driver)),
                enabled: true,
                reason: String::new(),
            }];
            for service in model
                .model_services
                .iter()
                .filter(|s| s.endpoints.serves(driver))
            {
                let status = service.agent(driver);
                let passed = status
                    .and_then(|s| s.last_check.as_ref())
                    .is_some_and(|c| c.ok);
                let issue = status.and_then(|s| s.issue.clone());
                choices.push(ServiceDefaultChoiceView {
                    service_id: service.id.clone(),
                    label: service.label.clone(),
                    enabled: issue.is_none() && passed,
                    reason: issue.unwrap_or_else(|| {
                        if passed {
                            String::new()
                        } else {
                            "Test it first.".to_owned()
                        }
                    }),
                });
            }
            ServiceDefaultView {
                driver: driver.to_owned(),
                agent: agent_name(driver).to_owned(),
                service_id: model
                    .services
                    .defaults
                    .get(driver)
                    .filter(|d| !d.is_native())
                    .map(|d| d.id.clone())
                    .unwrap_or_default(),
                choices,
            }
        })
        .collect()
}

fn editor_view(model: &Model, editor: &Editor) -> ServiceEditorView {
    let saved = editor
        .saved
        .as_ref()
        .and_then(|(id, _)| model.model_services.iter().find(|s| &s.id == id));
    let preset = editor
        .preset_id
        .as_deref()
        .and_then(|id| model.services.presets.iter().find(|p| p.id == id));
    let roles = editor.claude.roles.clone().unwrap_or_default();
    let problems = editor.problems();
    ServiceEditorView {
        service_id: editor
            .saved
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_default(),
        title: match saved {
            Some(saved) => format!("Edit {}", saved.label),
            None => match preset {
                Some(p) => format!("Add {}", p.label),
                None => "Add a model service".to_owned(),
            },
        },
        preset_label: preset.map(|p| p.label.clone()).unwrap_or_default(),
        description: preset.map(|p| p.description.clone()).unwrap_or_default(),
        docs_url: preset.and_then(|p| p.docs_url.clone()).unwrap_or_default(),
        key_url: preset.and_then(|p| p.key_url.clone()).unwrap_or_default(),
        label: editor.label.clone(),
        use_claude: editor.use_claude,
        claude_url: editor.claude.url.clone(),
        claude_auth: match editor.claude.auth {
            ModelServiceAuth::ApiKey => "apiKey".into(),
            ModelServiceAuth::Bearer => "bearer".into(),
        },
        claude_model: roles.main.clone(),
        claude_small_model: roles.haiku.clone().unwrap_or_default(),
        use_codex: editor.use_codex,
        codex_url: editor.codex_url.clone(),
        models: editor.models.iter().map(|m| model_row(m, true)).collect(),
        credential_policy: match editor.policy {
            ModelServiceCredentialPolicy::Required => "required".into(),
            ModelServiceCredentialPolicy::Optional => "optional".into(),
            ModelServiceCredentialPolicy::None => "none".into(),
        },
        key_saved: editor.key_saved,
        note: KEY_NOTE.to_owned(),
        problems,
        saving: editor.saving,
        error: editor.error.clone(),
        moves_conversations: editor.moves(saved),
        testing: editor.testing,
        checks: editor
            .checks
            .iter()
            .map(|c| ServiceCheckView {
                driver: c.driver.clone(),
                agent: agent_name(&c.driver).to_owned(),
                ok: c.check.ok,
                message: c.check.message.clone(),
            })
            .collect(),
        discovering: editor.discovering,
        discovered: editor
            .discovered
            .iter()
            .map(|m| model_row(m, editor.models.iter().any(|d| d.id == m.id)))
            .collect(),
        discover_message: editor.discover_message.clone(),
    }
}

pub fn view(model: &Model) -> ModelServicesView {
    ModelServicesView {
        loaded: model.services.loaded,
        services: model
            .model_services
            .iter()
            .map(|service| {
                let preset = service
                    .preset_id
                    .as_deref()
                    .and_then(|id| model.services.presets.iter().find(|p| p.id == id));
                ServiceRowView {
                    id: service.id.clone(),
                    label: service.label.clone(),
                    preset_label: preset.map(|p| p.label.clone()).unwrap_or_default(),
                    preset_updated: preset
                        .is_some_and(|p| service.preset_version.is_some_and(|v| v < p.version)),
                    agents: service
                        .endpoints
                        .drivers()
                        .into_iter()
                        .map(|d| agent_view(model, service, d))
                        .collect(),
                    key_saved: service.credential_set,
                    key_required: service.credential_policy
                        == ModelServiceCredentialPolicy::Required,
                    models: service.models.iter().map(|m| model_row(m, true)).collect(),
                    balance: balance(model, service),
                    usage: plan_usage(model, service),
                    testing: model.services.testing.contains(&service.id),
                }
            })
            .collect(),
        presets: model
            .services
            .presets
            .iter()
            .map(|p| ServicePresetView {
                id: p.id.clone(),
                label: p.label.clone(),
                description: p.description.clone(),
                self_hosted: p.self_hosted,
                agents: p
                    .endpoints
                    .drivers()
                    .into_iter()
                    .map(|d| agent_name(d).to_owned())
                    .collect(),
                docs_url: p.docs_url.clone().unwrap_or_default(),
                key_url: p.key_url.clone().unwrap_or_default(),
            })
            .collect(),
        detected: model
            .services
            .detected
            .iter()
            .map(|d| DetectedServiceView {
                id: d.id.clone(),
                preset_id: d.preset_id.clone(),
                label: d.label.clone(),
                base_url: d.base_url.clone(),
                source: d.source.clone().unwrap_or_default(),
                auth_required: d.auth_required,
                model_count: d.models.len() as u32,
                loaded_model_count: d.loaded_model_count,
                configured_service_id: d.configured_service_id.clone().unwrap_or_default(),
                new_models_count: d.new_models_count,
                note: d.note.clone().unwrap_or_default(),
                models: d.models.iter().map(|m| model_row(m, false)).collect(),
            })
            .collect(),
        detecting: model.services.detecting,
        detect_message: model.services.detect_message.clone(),
        defaults: defaults_view(model),
        editor: model
            .services
            .editor
            .as_ref()
            .map(|e| editor_view(model, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        Editor::from_parts(
            None,
            "Home".into(),
            None,
            None,
            &ModelServiceEndpoints::default(),
            Vec::new(),
            ModelServiceCredentialPolicy::Optional,
            false,
            1,
        )
    }

    #[test]
    fn a_draft_says_what_stops_it_being_saved() {
        let mut draft = editor();
        assert!(
            draft
                .problems()
                .iter()
                .any(|p| p.contains("Claude Code, Codex or both"))
        );
        draft.use_codex = true;
        draft.codex_url = "gpu.local:11434/v1".into();
        let problems = draft.problems();
        assert!(
            problems.iter().any(|p| p.contains("https://")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("model for Codex")),
            "{problems:?}"
        );
        draft.codex_url = "http://gpu.local:11434/v1".into();
        draft.models = vec![model_from_draft(ServiceModelDraft {
            id: "qwen3-coder".into(),
            ..Default::default()
        })];
        assert!(draft.problems().is_empty(), "{:?}", draft.problems());
        assert_eq!(
            draft.models[0].label, "qwen3-coder",
            "an empty name is the id"
        );
    }

    #[test]
    fn a_key_rotation_keeps_conversations_and_an_address_change_does_not() {
        let mut draft = editor();
        draft.use_codex = true;
        draft.codex_url = "https://api.example.test/v1".into();
        let saved = ModelService {
            id: "s".into(),
            label: "Home".into(),
            preset_id: None,
            preset_version: None,
            revision: 1,
            endpoints: draft.endpoints(),
            models: vec![],
            credential_policy: ModelServiceCredentialPolicy::Optional,
            credential_set: true,
            agents: vec![],
            balance: None,
            usage: None,
        };
        assert!(!draft.moves(Some(&saved)));
        draft.label = "Renamed".into();
        assert!(!draft.moves(Some(&saved)));
        draft.codex_url = "https://api.other.test/v1".into();
        assert!(draft.moves(Some(&saved)));
        assert!(!draft.moves(None), "a new service moves nothing");
    }

    #[test]
    fn the_draft_sent_to_the_server_carries_the_key_only_when_given() {
        let mut draft = editor();
        draft.use_claude = true;
        draft.claude.url = " https://api.example.test/anthropic ".into();
        let input = draft.input(None);
        assert_eq!(input.credential, None);
        assert_eq!(
            input.endpoints.anthropic.unwrap().url,
            "https://api.example.test/anthropic"
        );
        assert_eq!(
            draft.input(Some(String::new())).credential.as_deref(),
            Some("")
        );
    }

    #[test]
    fn local_origin_key_normalizes_loopback_and_strips_v1() {
        assert_eq!(
            local_origin_key("http://127.0.0.1:8000"),
            local_origin_key("http://localhost:8000/v1")
        );
        assert_eq!(
            local_origin_key("http://[::1]:8000"),
            local_origin_key("http://127.0.0.1:8000/")
        );
        assert_ne!(
            local_origin_key("http://127.0.0.1:8000"),
            local_origin_key("http://127.0.0.1:8123")
        );
    }
}
