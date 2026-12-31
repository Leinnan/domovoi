//! Model services: the APIs an agent can send its model requests to.
//!
//! A service is one connection, configured once on a server: an address per
//! protocol it speaks and one credential. Claude Code uses its Anthropic
//! Messages endpoint, Codex its OpenAI Responses endpoint, so one service can
//! serve both agents. It is chosen per conversation; each conversation
//! records the service's [`super::ModelServiceRef`].
//!
//! Credentials are write-only: clients send a new one when they change it and
//! otherwise see only whether the server holds one.

use serde::{Deserialize, Serialize};

/// The agent drivers a service can serve, as provider driver ids.
pub const MODEL_SERVICE_CLAUDE: &str = "claudeAgent";
pub const MODEL_SERVICE_CODEX: &str = "codex";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceModel {
    /// The exact model id sent to the service.
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The model's context window in tokens, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Reasoning effort levels the model accepts (Codex), where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_efforts: Option<Vec<String>>,
    /// The agents offered this model (`claudeAgent`, `codex`). Absent means
    /// every agent the service has an endpoint for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
}

impl ModelServiceModel {
    pub fn offered_to(&self, driver: &str) -> bool {
        self.agents
            .as_ref()
            .is_none_or(|agents| agents.iter().any(|a| a == driver))
    }
}

/// How an Anthropic-compatible endpoint takes the credential.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelServiceAuth {
    /// `Authorization: Bearer` (Claude Code's `ANTHROPIC_AUTH_TOKEN`).
    #[default]
    Bearer,
    /// `x-api-key` (Claude Code's `ANTHROPIC_API_KEY`).
    ApiKey,
}

/// Which of the service's models Claude Code uses for each of its roles.
/// Claude Code asks for its own model names for background work and
/// subagents; without a mapping those requests reach the service by
/// Anthropic's names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceClaudeRoles {
    /// The model for a new session and for the Opus and Sonnet aliases
    /// unless they are set.
    pub main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sonnet: Option<String>,
    /// Background and quick requests. Defaults to `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haiku: Option<String>,
    /// Subagents. Defaults to `haiku`, then `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceAnthropicEndpoint {
    /// The base address. Claude Code appends `/v1/messages` itself.
    pub url: String,
    #[serde(default)]
    pub auth: ModelServiceAuth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<ModelServiceClaudeRoles>,
    /// Claude Code's effort level for this service (`CLAUDE_CODE_EFFORT_LEVEL`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Tokens after which Claude Code compacts (`CLAUDE_CODE_AUTO_COMPACT_WINDOW`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_window: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceResponsesEndpoint {
    /// The base address Codex sends `/responses` requests under.
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceEndpoints {
    /// Anthropic Messages, for Claude Code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anthropic: Option<ModelServiceAnthropicEndpoint>,
    /// OpenAI Responses, for Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responses: Option<ModelServiceResponsesEndpoint>,
}

impl ModelServiceEndpoints {
    /// The drivers these endpoints serve.
    pub fn drivers(&self) -> Vec<&'static str> {
        let mut drivers = Vec::new();
        if self.anthropic.is_some() {
            drivers.push(MODEL_SERVICE_CLAUDE);
        }
        if self.responses.is_some() {
            drivers.push(MODEL_SERVICE_CODEX);
        }
        drivers
    }

    pub fn serves(&self, driver: &str) -> bool {
        match driver {
            MODEL_SERVICE_CLAUDE => self.anthropic.is_some(),
            MODEL_SERVICE_CODEX => self.responses.is_some(),
            _ => false,
        }
    }
}

/// Whether a service needs a credential. Self-hosted servers often take none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelServiceCredentialPolicy {
    #[default]
    Required,
    Optional,
    None,
}

/// The outcome of the last connection check of one endpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceCheck {
    pub ok: bool,
    /// ISO 8601.
    pub at: String,
    pub message: String,
}

/// What one agent can do with a service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceAgentStatus {
    /// `claudeAgent` or `codex`.
    pub driver: String,
    /// False when the stored configuration cannot be launched for this
    /// agent, with `issue` saying what is missing.
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<ModelServiceCheck>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelService {
    pub id: String,
    pub label: String,
    /// The preset this service was made from, and its version then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_version: Option<u64>,
    /// Changes when the destination does (an address, the authorization or
    /// Claude Code's model roles). Conversations record it and are not
    /// continued on another revision.
    #[serde(default)]
    pub revision: u64,
    pub endpoints: ModelServiceEndpoints,
    pub models: Vec<ModelServiceModel>,
    #[serde(default)]
    pub credential_policy: ModelServiceCredentialPolicy,
    pub credential_set: bool,
    /// One entry per agent the service has an endpoint for.
    pub agents: Vec<ModelServiceAgentStatus>,
    /// The account balance, for services whose vendor reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<super::ServerProviderBalanceView>,
    /// The coding-plan usage, for services whose vendor reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<super::ServerProviderPlanUsageView>,
}

impl ModelService {
    pub fn agent(&self, driver: &str) -> Option<&ModelServiceAgentStatus> {
        self.agents.iter().find(|a| a.driver == driver)
    }

    /// Whether `driver` can launch work on this service now.
    pub fn available_for(&self, driver: &str) -> bool {
        self.agent(driver).is_some_and(|a| a.available)
    }
}

/// The service each agent's new work uses when none is chosen. Absent is the
/// agent's own service.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_agent: Option<super::ModelServiceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<super::ModelServiceRef>,
}

impl ModelServiceDefaults {
    pub fn get(&self, driver: &str) -> Option<&super::ModelServiceRef> {
        match driver {
            MODEL_SERVICE_CLAUDE => self.claude_agent.as_ref(),
            MODEL_SERVICE_CODEX => self.codex.as_ref(),
            _ => None,
        }
    }

    pub fn slot(&mut self, driver: &str) -> Option<&mut Option<super::ModelServiceRef>> {
        match driver {
            MODEL_SERVICE_CLAUDE => Some(&mut self.claude_agent),
            MODEL_SERVICE_CODEX => Some(&mut self.codex),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceList {
    pub services: Vec<ModelService>,
    #[serde(default)]
    pub defaults: ModelServiceDefaults,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceSaveInput {
    /// Absent when adding a service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_version: Option<u64>,
    pub endpoints: ModelServiceEndpoints,
    pub models: Vec<ModelServiceModel>,
    #[serde(default)]
    pub credential_policy: ModelServiceCredentialPolicy,
    /// A new credential. Absent keeps the saved one; an empty string removes
    /// it. This value is never returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceRemoveInput {
    pub id: String,
}

/// A known vendor or self-hosted server, as a starting point for a service.
/// Applying one fills a draft; a saved service never changes when a preset
/// does (it records `id` and `version`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServicePreset {
    pub id: String,
    pub label: String,
    /// Bumped when the preset's endpoints, roles or models change.
    pub version: u64,
    #[serde(default)]
    pub description: String,
    /// A self-hosted kind of server rather than a vendor's API: its address
    /// is a placeholder to edit.
    #[serde(default)]
    pub self_hosted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
    /// Where an API key for it is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_url: Option<String>,
    pub endpoints: ModelServiceEndpoints,
    #[serde(default)]
    pub models: Vec<ModelServiceModel>,
    #[serde(default)]
    pub credential_policy: ModelServiceCredentialPolicy,
    /// How the vendor reports an account balance, if it does (`deepseek`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<String>,
    /// How the vendor reports coding-plan usage, if it does (`zai`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServicePresetList {
    pub presets: Vec<ModelServicePreset>,
}

/// What a connection check or a model lookup is made on: a saved service
/// (`id`), an unsaved draft, or a draft of a saved service whose key it
/// keeps unless the draft sends one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<ModelServiceSaveInput>,
}

/// One agent endpoint's check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceAgentCheck {
    pub driver: String,
    pub check: ModelServiceCheck,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceTestResult {
    pub checks: Vec<ModelServiceAgentCheck>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceDiscoverInput {
    #[serde(flatten)]
    pub target: ModelServiceTarget,
    /// The agent whose endpoint is asked: `claudeAgent` or `codex`.
    pub driver: String,
}

/// The models a service's endpoint lists, as suggestions for its model list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceDiscovered {
    pub models: Vec<ModelServiceModel>,
    /// Why none could be listed, when none could.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceSetDefaultInput {
    pub driver: String,
    /// Absent (or the built-in reference) goes back to the agent's own service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<super::ModelServiceRef>,
}

/// Reads a service's account balance now (`id`), or every stale one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceBalanceRefreshInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Reads a service's coding-plan usage now (`id`), or every stale one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelServiceUsageRefreshInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// A local model server found by an explicit `modelServices.detectLocal` run.
/// Never persisted until the user saves a service from it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedModelService {
    /// Stable identifier for this detection target (e.g. `omlx:http://127.0.0.1:8000`).
    pub id: String,
    /// Preset to pre-fill when adding (`omlx`).
    pub preset_id: String,
    pub label: String,
    /// Probed server root URL (without `/v1`).
    pub base_url: String,
    /// Where this candidate address came from (`default port 8000`,
    /// `~/.omlx/settings.json`, `saved service`, `DOMOVOI_OMLX_URL`, `OMLX_PORT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub endpoints: ModelServiceEndpoints,
    /// True when the server fingerprinted as oMLX but refused model listing with 401/403.
    #[serde(default)]
    pub auth_required: bool,
    /// Chat/VLM models reported by the server (`loaded` first, then `default_model`, then id).
    #[serde(default)]
    pub models: Vec<ModelServiceModel>,
    #[serde(default)]
    pub loaded_model_count: u32,
    /// Optional default model from non-secret `~/.omlx/settings.json`, when offered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Matching saved service id when one already targets the same local origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured_service_id: Option<String>,
    /// Detected models absent from the matching saved service.
    #[serde(default)]
    pub new_models_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedModelServiceList {
    #[serde(default)]
    pub detected: Vec<DetectedModelService>,
    /// Human-readable summary of what was checked when nothing was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
