//! Everything the core asks of a server: one function per RPC method, and
//! one per JSON body it posts over HTTP.
//!
//! This is the edge where what the core means becomes JSON. A function takes
//! what its request is about as ids, enums and records, and builds the
//! payload here; its callers never write JSON. The two orchestration methods
//! carry records of their own, a [`Command`] and a [`ThreadLaunchInput`],
//! which go out as the server decodes them. A [`Request`] is written once,
//! into the frame that carries it (`RpcClient::request`).

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "what the core asks of a server becomes JSON here: one function per RPC method and HTTP body"
)]

use crate::model::Attachment;
use crate::model_prefs::{Key, Section};
use crate::settings::Typed;
use domovoi_model::typed::{
    Command, CreationSource, GitStackedAction, ImageAttachment, InteractionMode, ModelSelection,
    ProjectId, PullRequestAction, PullRequestListEntry, PullRequestMergeMethod, RuntimeMode,
    ScheduledTaskId, ScheduledTaskSchedule, ServerSettings, ThreadFindMatch, ThreadId,
    ThreadLaunchInput, WorkspaceStrategy,
};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

/// A request of one RPC method, ready to be written.
#[derive(Clone)]
pub struct Request {
    method: &'static str,
    payload: Payload,
}

/// What a request carries, except an answer to a secret request: its
/// payload holds the value, which is never written anywhere but its frame.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Request");
        out.field("method", &self.method);
        if matches!(
            self.method,
            SECRETS_ANSWER_REQUEST | "issueTrackers.connect"
        ) {
            out.field("payload", &"(left out)");
        } else {
            out.field("payload", &self.payload);
        }
        out.finish()
    }
}

/// What a request carries.
#[derive(Debug, Clone)]
enum Payload {
    Command(Command),
    Launch(Box<ThreadLaunchInput>),
    /// A payload one of this module's functions built.
    Built(Value),
}

impl Serialize for Payload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Command(command) => command.serialize(serializer),
            Self::Launch(launch) => launch.serialize(serializer),
            Self::Built(payload) => payload.serialize(serializer),
        }
    }
}

impl Request {
    /// The RPC method, such as `orchestration.dispatchCommand`.
    pub fn method(&self) -> &'static str {
        self.method
    }

    /// What the method is called with, to write into the request's frame.
    pub fn payload(&self) -> &impl Serialize {
        &self.payload
    }
}

fn built(method: &'static str, payload: Value) -> Request {
    Request {
        method,
        payload: Payload::Built(payload),
    }
}

/// A method called with nothing.
fn bare(method: &'static str) -> Request {
    built(method, json!({}))
}

// ---- orchestration ----

pub fn orchestration_dispatch_command(command: Command) -> Request {
    Request {
        method: "orchestration.dispatchCommand",
        payload: Payload::Command(command),
    }
}

pub fn orchestration_launch_thread(launch: ThreadLaunchInput) -> Request {
    Request {
        method: "orchestration.launchThread",
        payload: Payload::Launch(Box::new(launch)),
    }
}

/// The answers to a question's parts, as `runtime-request.respond` carries
/// them: each question's id with what was chosen or typed for it. (The
/// schema leaves an answer's shape open; the core's are lists of text.)
pub fn answers(given: impl IntoIterator<Item = (String, Vec<String>)>) -> Map<String, Value> {
    given
        .into_iter()
        .map(|(question, values)| (question, json!(values)))
        .collect()
}

/// The thread list's stream, from after `after_sequence` when some of it is held.
pub fn orchestration_subscribe_shell(after_sequence: Option<u64>) -> Request {
    let mut payload = json!({ "requestCompletionMarker": true });
    if let Some(after) = after_sequence {
        payload["afterSequence"] = json!(after);
    }
    built("orchestration.subscribeShell", payload)
}

/// A thread's stream, from after `after_sequence` when the thread is held.
pub fn orchestration_subscribe_thread(thread: &ThreadId, after_sequence: Option<u64>) -> Request {
    let mut payload = json!({ "threadId": thread, "requestCompletionMarker": true });
    if let Some(after) = after_sequence {
        payload["afterSequence"] = json!(after);
    }
    built("orchestration.subscribeThread", payload)
}

/// Ephemeral predictions for the thread's latest successful run.
pub fn orchestration_subscribe_prompt_suggestion(thread: &ThreadId) -> Request {
    built(
        "orchestration.subscribePromptSuggestion",
        json!({ "threadId": thread }),
    )
}

pub fn orchestration_subscribe_thread_window(
    thread: &ThreadId,
    after_sequence: Option<u64>,
) -> Request {
    let mut payload = json!({ "threadId": thread, "requestCompletionMarker": true });
    if let Some(after) = after_sequence {
        payload["afterSequence"] = json!(after);
    }
    built("orchestration.subscribeThreadWindow", payload)
}

pub fn orchestration_get_turn_item(thread_id: &str, item_id: &str) -> Request {
    built(
        "orchestration.getTurnItem",
        json!({ "threadId": thread_id, "itemId": item_id }),
    )
}

pub fn orchestration_get_thread_history(thread: &ThreadId, before: &str) -> Request {
    built(
        "orchestration.getThreadHistory",
        json!({ "threadId": thread, "before": before }),
    )
}

pub fn orchestration_get_thread_history_around(thread: &ThreadId, entry_id: &str) -> Request {
    built(
        "orchestration.getThreadHistory",
        json!({ "threadId": thread, "aroundEntry": entry_id }),
    )
}

/// A page of the thread's artifact metadata (`artifacts.gallery`).
pub fn artifacts_gallery(thread: &ThreadId, cursor: Option<&str>) -> Request {
    built(
        "artifacts.gallery",
        json!({ "threadId": thread, "cursor": cursor, "limit": crate::gallery::PAGE }),
    )
}

/// Whether a thread has any artifacts, without fetching the gallery.
pub fn artifacts_presence(thread: &ThreadId) -> Request {
    built("artifacts.presence", json!({ "threadId": thread }))
}

/// One artifact version's source (`artifacts.galleryVersion`).
pub fn artifacts_gallery_version(thread: &ThreadId, artifact_id: &str, version: u32) -> Request {
    built(
        "artifacts.galleryVersion",
        json!({ "threadId": thread, "artifactId": artifact_id, "version": version }),
    )
}

/// Domovoi's own: forgets what a thread's "Allow for Thread" answers allowed.
pub fn orchestration_forget_thread_permissions(thread_id: &str) -> Request {
    built(
        "orchestration.forgetThreadPermissions",
        json!({ "threadId": thread_id }),
    )
}

pub fn orchestration_get_archived_shell_snapshot() -> Request {
    bare("orchestration.getArchivedShellSnapshot")
}

/// Everything a thread changed, up to its turn `to_turn_count` (metadata only when requested).
pub fn orchestration_get_full_thread_diff(thread: &ThreadId, to_turn_count: u32) -> Request {
    orchestration_get_full_thread_diff_opts(thread, to_turn_count, false, None)
}

pub fn orchestration_get_full_thread_diff_opts(
    thread: &ThreadId,
    to_turn_count: u32,
    metadata_only: bool,
    file: Option<&str>,
) -> Request {
    let mut payload = json!({ "threadId": thread, "toTurnCount": to_turn_count });
    if metadata_only {
        payload["metadataOnly"] = json!(true);
    }
    if let Some(path) = file {
        payload["file"] = json!(path);
    }
    built("orchestration.getFullThreadDiff", payload)
}

/// What a thread's turn `turn` changed (metadata only or single file when requested).
pub fn orchestration_get_turn_diff(thread: &ThreadId, turn: u32) -> Request {
    orchestration_get_turn_diff_opts(thread, turn, false, None)
}

pub fn orchestration_get_turn_diff_opts(
    thread: &ThreadId,
    turn: u32,
    metadata_only: bool,
    file: Option<&str>,
) -> Request {
    let mut payload = json!({
        "threadId": thread,
        "fromTurnCount": turn.saturating_sub(1),
        "toTurnCount": turn,
    });
    if metadata_only {
        payload["metadataOnly"] = json!(true);
    }
    if let Some(path) = file {
        payload["file"] = json!(path);
    }
    built("orchestration.getTurnDiff", payload)
}

/// Ends a thread's turn even when its agent doesn't stop (kills its process).
pub fn orchestration_force_stop_thread(thread: &ThreadId) -> Request {
    built(
        "orchestration.forceStopThread",
        json!({ "threadId": thread }),
    )
}

/// Content search over message text. `thread_ids` limits hits to these
/// threads (the locally matching ones); `include_archived` lets archived
/// threads be searched (the default query excluded them otherwise).
pub fn orchestration_search_threads(
    query: &str,
    limit: u32,
    thread_ids: Option<&[String]>,
    include_archived: bool,
) -> Request {
    let mut payload = json!({ "query": query, "limit": limit });
    if let Some(ids) = thread_ids {
        payload["threadIds"] = json!(ids);
    }
    if include_archived {
        payload["includeArchived"] = json!(true);
    }
    built("orchestration.searchThreads", payload)
}

/// A step from one match of a search inside a thread to the next or the one before.
pub struct FindStep<'a> {
    pub forward: bool,
    /// The match to step from; the first or last match when there is none.
    pub from: Option<&'a ThreadFindMatch>,
}

/// A search inside a thread, or a step among its matches.
pub fn orchestration_search_thread(
    thread: &ThreadId,
    query: &str,
    step: Option<FindStep>,
) -> Request {
    let mut payload = json!({ "threadId": thread, "query": query });
    if let Some(step) = step {
        payload["offset"] = json!(if step.forward { 1 } else { -1 });
        if let Some(from) = step.from {
            payload["start"] = json!({ "entryId": from.entry_id, "occurrence": from.occurrence });
        }
    }
    built("orchestration.searchThread", payload)
}

// ---- secret requests ----

const SECRETS_ANSWER_REQUEST: &str = "secrets.answerRequest";

/// The user's answer to a secret the agent asked for (`SecretRequestAnswer`).
pub enum SecretAnswer<'a> {
    /// The value, stored by the server; the agent gets a reference or a file.
    Save(&'a str),
    Decline,
}

/// Answers the secret request that is the turn item `item` of `thread`.
pub fn secrets_answer_request(thread: &ThreadId, item: &str, answer: SecretAnswer) -> Request {
    let answer = match answer {
        SecretAnswer::Save(secret) => json!({ "type": "save", "secret": secret }),
        SecretAnswer::Decline => json!({ "type": "decline" }),
    };
    built(
        SECRETS_ANSWER_REQUEST,
        json!({ "threadId": thread, "turnItemId": item, "answer": answer }),
    )
}

// ---- the server ----

pub fn subscribe_server_config() -> Request {
    built(
        "subscribeServerConfig",
        json!({ "environmentThemes": false, "usageLimitSources": false, "lastUsedModelSelections": true, "hostPressure": true }),
    )
}

pub fn subscribe_server_lifecycle() -> Request {
    bare("subscribeServerLifecycle")
}

pub fn subscribe_auth_access() -> Request {
    bare("subscribeAuthAccess")
}

pub fn enable_handoff_links() -> Request {
    built(
        "server.updateSettings",
        json!({ "patch": { "linkedEnvironmentsEnabled": true } }),
    )
}

pub fn handoff_link(ticket: &str, code: &str, expected: Option<&str>) -> Request {
    built(
        "peerLinks.link",
        json!({ "url": ticket, "pairingCode": code, "access": "full-access", "expectedEnvironmentId": expected }),
    )
}

pub fn handoff_options(input: &domovoi_model::typed::MachineHandoffQuery) -> Request {
    built("threads.handoff.options", json!(input))
}

pub fn handoff_start(input: &domovoi_model::typed::MachineHandoffStart) -> Request {
    built("threads.handoff.start", json!(input))
}

pub fn thread_move_workspace(input: &domovoi_model::typed::ThreadMoveWorkspaceInput) -> Request {
    built("threads.moveWorkspace", json!(input))
}

pub fn thread_dismiss_detected_workspace(thread_id: &str) -> Request {
    built(
        "threads.dismissDetectedWorkspace",
        json!({ "threadId": thread_id }),
    )
}

pub fn vcs_list_worktrees(cwd: &str) -> Request {
    built("vcs.listWorktrees", json!({ "cwd": cwd }))
}

pub fn subscribe_project_clones() -> Request {
    built("subscribeProjectClones", json!({}))
}

pub fn project_clone_start(input: &domovoi_model::typed::ProjectCloneStartInput) -> Request {
    built("projectClone.start", json!(input))
}

pub fn project_clone_cancel(project: &ProjectId) -> Request {
    built("projectClone.cancel", json!({ "projectId": project }))
}

pub fn project_clone_retry(project: &ProjectId) -> Request {
    built("projectClone.retry", json!({ "projectId": project }))
}

pub fn tools_settings() -> Request {
    built("tools.settings", json!({}))
}

pub fn tools_list(input: &domovoi_model::typed::AgentToolsListInput) -> Request {
    built("tools.list", json!(input))
}

pub fn tools_save_server(input: &domovoi_model::typed::McpServerSaveInput) -> Request {
    built("tools.saveServer", json!(input))
}

pub fn tools_remove_server(input: &domovoi_model::typed::McpServerRemoveInput) -> Request {
    built("tools.removeServer", json!(input))
}

pub fn tools_set_skill(input: &domovoi_model::typed::SkillSwitchInput) -> Request {
    built("tools.setSkill", json!(input))
}

pub fn tools_server_auth(input: &domovoi_model::typed::McpServerAuthInput) -> Request {
    built("tools.serverAuth", json!(input))
}

pub fn tools_sign_in(input: &domovoi_model::typed::McpServerRef) -> Request {
    built("tools.signIn", json!(input))
}

pub fn tools_await_sign_in(input: &domovoi_model::typed::McpServerRef) -> Request {
    built("tools.awaitSignIn", json!(input))
}

pub fn tools_complete_sign_in(input: &domovoi_model::typed::McpSignInAnswer) -> Request {
    built("tools.completeSignIn", json!(input))
}

pub fn tools_cancel_sign_in(input: &domovoi_model::typed::McpServerRef) -> Request {
    built("tools.cancelSignIn", json!(input))
}

pub fn tools_sign_out(input: &domovoi_model::typed::McpServerRef) -> Request {
    built("tools.signOut", json!(input))
}

pub fn tools_agent_mcp_servers() -> Request {
    built("tools.agentMcpServers", json!({}))
}

pub fn handoff_cancel(input: &domovoi_model::typed::MachineHandoffCancel) -> Request {
    built("threads.handoff.cancel", json!(input))
}

pub fn handoff_clone(input: &domovoi_model::typed::MachineHandoffQuery) -> Request {
    built("threads.handoff.cloneProject", json!(input))
}

/// What `server.updateSettings` changes.
pub enum SettingsPatch<'a> {
    /// Settings as their record holds them: the ones set are the ones changed.
    Settings(&'a ServerSettings),
    /// A value its setting's record cannot hold (words where a number goes,
    /// a setting this build does not know), sent as it was typed for the
    /// server to judge.
    AsTyped { key: &'a str, value: &'a Typed },
    /// Models starred or not, hidden or shown.
    Models {
        favorites: &'a [(Key, bool)],
        hidden: &'a [(Key, bool)],
    },
    /// The order of a section's models; none for the provider's.
    ModelOrder {
        section: &'a Section,
        order: &'a [String],
    },
    /// Projects hidden from or shown in the sidebar and pickers.
    ProjectsHidden { changes: &'a [(String, bool)] },
    /// The user tag definitions, replacing the list.
    Tags {
        defs: &'a [domovoi_model::typed::TagDefinition],
    },
    /// The tag colour suggestions, replacing the list.
    TagColors { colors: &'a [String] },
    /// The default search query; `""` clears it.
    DefaultThreadQuery { query: &'a str },
    /// The definitions and the default query, changed as one (a tag renamed).
    TagsAndDefaultQuery {
        defs: &'a [domovoi_model::typed::TagDefinition],
        query: &'a str,
    },
}

/// `service` is left out for the provider's own models, as servers from
/// before sections know none.
fn section_json(section: &Section) -> Value {
    let mut named = json!({ "provider": section.instance });
    if !section.service.is_empty() {
        named["service"] = json!(section.service);
    }
    named
}

pub fn server_update_settings(patch: SettingsPatch) -> Request {
    let patch = match patch {
        SettingsPatch::Settings(settings) => json!(settings),
        SettingsPatch::AsTyped { key, value } => {
            let value = match value {
                Typed::Switch(on) => json!(on),
                Typed::Text(text) => json!(text),
                Typed::Number(number) => json!(number),
            };
            json!({ key: value })
        }
        SettingsPatch::Models { favorites, hidden } => {
            let mut patch = json!({});
            for (operation, state, changes) in [
                ("setModelFavorites", "favorite", favorites),
                ("setModelsHidden", "hidden", hidden),
            ] {
                if changes.is_empty() {
                    continue;
                }
                patch[operation] = changes
                    .iter()
                    .map(|((section, model), on)| {
                        let mut change = section_json(section);
                        change["model"] = json!(model);
                        change[state] = json!(on);
                        change
                    })
                    .collect();
            }
            patch
        }
        SettingsPatch::ModelOrder { section, order } => {
            let mut change = section_json(section);
            change["modelOrder"] = json!(order);
            json!({ "setProviderModelOrder": change })
        }
        SettingsPatch::ProjectsHidden { changes } => {
            json!({
                "setProjectsHidden": changes
                    .iter()
                    .map(|(project_id, hidden)| json!({ "projectId": project_id, "hidden": hidden }))
                    .collect::<Vec<_>>()
            })
        }
        SettingsPatch::Tags { defs } => json!({ "tags": defs }),
        SettingsPatch::TagColors { colors } => json!({ "tagColors": colors }),
        SettingsPatch::DefaultThreadQuery { query } => json!({ "defaultThreadQuery": query }),
        SettingsPatch::TagsAndDefaultQuery { defs, query } => {
            json!({ "tags": defs, "defaultThreadQuery": query })
        }
    };
    built("server.updateSettings", json!({ "patch": patch }))
}

// ---- provider setup (sign-in, managed install, instances) ----

pub fn provider_auth_subscribe(instance: &str) -> Request {
    built("provider.auth.subscribe", json!({ "instanceId": instance }))
}

/// Claude Code itself in a terminal of the thread, on the thread's session.
pub fn continue_in_claude_code(thread: &str) -> Request {
    built(
        "domovoi.claude.continueInTerminal",
        json!({ "threadId": thread }),
    )
}

/// `method` empty: the provider has only one.
pub fn provider_auth_start(instance: &str, method: &str) -> Request {
    let mut input = json!({ "instanceId": instance });
    if !method.is_empty() {
        input["method"] = json!(method);
    }
    built("provider.auth.start", input)
}

pub fn provider_auth_logout(instance: &str) -> Request {
    built("provider.auth.logout", json!({ "instanceId": instance }))
}

pub fn provider_auth_complete(instance: &str, flow_id: &str, callback_url: &str) -> Request {
    built(
        "provider.auth.complete",
        json!({ "instanceId": instance, "flowId": flow_id, "callbackUrl": callback_url }),
    )
}

pub fn provider_auth_cancel(instance: &str, flow_id: &str) -> Request {
    built(
        "provider.auth.cancel",
        json!({ "instanceId": instance, "flowId": flow_id }),
    )
}

pub fn provider_install_subscribe(instance: &str) -> Request {
    built(
        "provider.install.subscribe",
        json!({ "instanceId": instance }),
    )
}

pub fn provider_install_start(instance: &str) -> Request {
    built("provider.install.start", json!({ "instanceId": instance }))
}

pub fn provider_install_cancel(instance: &str, operation_id: &str) -> Request {
    built(
        "provider.install.cancel",
        json!({ "instanceId": instance, "operationId": operation_id }),
    )
}

pub fn provider_install_remove(instance: &str) -> Request {
    built("provider.install.remove", json!({ "instanceId": instance }))
}

/// `server.updateSettings` creating or replacing provider instance `id` with
/// `edit`. What the editor doesn't show stays as `existing` has it (the
/// instance's environment, accent color, other config keys); an empty key
/// keeps the saved one (which settings show as a mark, never the key).
pub fn server_upsert_provider_instance(
    id: &str,
    edit: &crate::app::ProviderInstanceEdit,
    existing: Option<&domovoi_model::typed::ProviderInstanceConfig>,
) -> Request {
    let mut instance = existing.map(|c| json!(c)).unwrap_or_else(|| json!({}));
    instance["driver"] = json!(edit.driver);
    instance["enabled"] = json!(edit.enabled);
    if edit.display_name.trim().is_empty() {
        if let Some(fields) = instance.as_object_mut() {
            fields.remove("displayName");
        }
    } else {
        instance["displayName"] = json!(edit.display_name.trim());
    }
    if edit.driver == "claudeAgent" {
        let mut environment = instance["environment"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        environment.retain(|variable| variable["name"] != "CLAUDE_CONFIG_DIR");
        let folder = match edit.config_dir.trim() {
            // `claudeAgent-2`'s is beside the first's `~/.claude`.
            "" => format!("~/.{}", id.replacen("claudeAgent", "claude", 1)),
            folder => folder.to_owned(),
        };
        environment.push(json!({ "name": "CLAUDE_CONFIG_DIR", "value": folder }));
        instance["environment"] = json!(environment);
        return upsert_instance(id, &instance);
    }
    if !instance["config"].is_object() {
        instance["config"] = json!({});
    }
    let config = &mut instance["config"];
    config["authMethod"] = json!(edit.auth_method);
    config["gcpProject"] = json!(edit.gcp_project.trim());
    config["gcpLocation"] = json!(edit.gcp_location.trim());
    config["binaryPath"] = json!(edit.binary_path.trim());
    if !edit.api_key.trim().is_empty() {
        config["apiKey"] = json!(edit.api_key.trim());
    }
    upsert_instance(id, &instance)
}

fn upsert_instance(id: &str, instance: &Value) -> Request {
    built(
        "server.updateSettings",
        json!({ "patch": {}, "providerInstanceMutation": { "operation": "upsert", "instanceId": id, "instance": instance } }),
    )
}

/// Save or replace Claude Code's DeepSeek credential and/or model profile.
/// The key is write-only: an empty value keeps the saved one.
/// Every configured model service, without credentials.
pub fn model_services_list() -> Request {
    built("modelServices.list", json!({}))
}

/// Adds or updates a model service. An absent `credential` keeps the saved key.
pub fn model_service_save(input: &domovoi_model::typed::ModelServiceSaveInput) -> Request {
    built(
        "modelServices.save",
        serde_json::to_value(input).unwrap_or_default(),
    )
}

pub fn model_service_remove(id: &str) -> Request {
    built("modelServices.remove", json!({ "id": id }))
}

/// The presets a new service starts from.
pub fn model_services_presets() -> Request {
    built("modelServices.presets", json!({}))
}

/// Manually probes the server for running local oMLX instances.
pub fn model_services_detect_local() -> Request {
    built("modelServices.detectLocal", json!({}))
}

/// Checks a saved service or a draft (with the key it carries, if any).
pub fn model_service_test(target: &domovoi_model::typed::ModelServiceTarget) -> Request {
    built(
        "modelServices.test",
        serde_json::to_value(target).unwrap_or_default(),
    )
}

/// The models a service's address for one agent lists.
pub fn model_service_discover(input: &domovoi_model::typed::ModelServiceDiscoverInput) -> Request {
    built(
        "modelServices.discoverModels",
        serde_json::to_value(input).unwrap_or_default(),
    )
}

/// The service an agent's new work uses unless another is chosen.
pub fn model_service_set_default(
    input: &domovoi_model::typed::ModelServiceSetDefaultInput,
) -> Request {
    built(
        "modelServices.setDefault",
        serde_json::to_value(input).unwrap_or_default(),
    )
}

/// Reads a service's balance now (`id`), or every stale one.
pub fn model_service_balance_refresh(id: Option<&str>) -> Request {
    built(
        "modelServices.balance.refresh",
        serde_json::to_value(domovoi_model::typed::ModelServiceBalanceRefreshInput {
            id: id.map(str::to_owned),
        })
        .unwrap_or_default(),
    )
}

/// Reads a service's coding-plan usage now (`id`), or every stale one.
pub fn model_service_usage_refresh(id: Option<&str>) -> Request {
    built(
        "modelServices.usage.refresh",
        serde_json::to_value(domovoi_model::typed::ModelServiceUsageRefreshInput {
            id: id.map(str::to_owned),
        })
        .unwrap_or_default(),
    )
}

/// `server.updateSettings` setting one switch (`enabled` or `importSessions`)
/// of provider instance `id`. The rest of the instance stays as `existing`
/// has it; an instance settings do not name yet is written with its driver.
pub fn server_set_provider_switch(
    id: &str,
    driver: &str,
    switch: &str,
    on: bool,
    existing: Option<&domovoi_model::typed::ProviderInstanceConfig>,
) -> Request {
    let mut instance = existing
        .map(|c| json!(c))
        .unwrap_or_else(|| json!({ "driver": driver }));
    instance[switch] = json!(on);
    // An older `config.enabled: false` would keep Grok, Kiro and fx off.
    if switch == "enabled" && on && instance["config"]["enabled"] == json!(false) {
        instance["config"]["enabled"] = json!(true);
    }
    built(
        "server.updateSettings",
        json!({ "patch": {}, "providerInstanceMutation": { "operation": "upsert", "instanceId": id, "instance": instance } }),
    )
}

/// `server.updateSettings` removing provider instance `id`.
pub fn server_remove_provider_instance(id: &str) -> Request {
    built(
        "server.updateSettings",
        json!({ "patch": {}, "providerInstanceMutation": { "operation": "remove", "instanceId": id } }),
    )
}

/// The status of one provider instance again.
pub fn server_refresh_provider(id: &str) -> Request {
    built("server.refreshProviders", json!({ "instanceId": id }))
}

/// The providers' statuses again; `fresh` has the server probe them anew.
pub fn server_refresh_providers(fresh: bool) -> Request {
    built(
        "server.refreshProviders",
        if fresh {
            json!({ "fresh": true })
        } else {
            json!({})
        },
    )
}

pub fn server_remove_keybinding(shortcut: &str, command: &str, when: Option<&str>) -> Request {
    let mut payload = json!({ "key": shortcut, "command": command });
    if let Some(when) = when {
        payload["when"] = json!(when);
    }
    built("server.removeKeybinding", payload)
}

pub fn server_get_database_storage() -> Request {
    bare("server.getDatabaseStorage")
}

pub fn server_get_storage_cleanup_report() -> Request {
    bare("server.getStorageCleanupReport")
}

pub fn server_run_storage_cleanup() -> Request {
    bare("server.runStorageCleanup")
}

pub fn server_reclaim_database_space() -> Request {
    bare("server.reclaimDatabaseSpace")
}

pub fn server_get_process_diagnostics() -> Request {
    bare("server.getProcessDiagnostics")
}

pub fn server_get_host_resources() -> Request {
    bare("server.getHostResources")
}

/// Usage by day (or by hour when `hourly`), from `since_day` to `until_day` (`YYYY-MM-DD`).
pub fn server_get_usage_summary(
    since_day: &str,
    until_day: &str,
    time_zone: &str,
    hourly: bool,
) -> Request {
    let tz = if time_zone.is_empty() {
        "UTC"
    } else {
        time_zone
    };
    let mut body = json!({ "sinceDay": since_day, "untilDay": until_day, "timeZone": tz });
    if hourly {
        body["resolution"] = json!("hour");
    }
    built("server.getUsageSummary", body)
}

// ---- projects and folders ----

/// A change to the server's projects (`projects.mutate`).
pub enum ProjectChange<'a> {
    /// A project for a folder that is there already.
    Create {
        project: &'a ProjectId,
        title: &'a str,
        workspace_root: &'a str,
    },
    SetIcon {
        project: &'a ProjectId,
        icon: Option<domovoi_model::typed::ProjectIcon>,
        path: Option<String>,
    },
    Rename {
        project: &'a ProjectId,
        title: &'a str,
    },
    SetPinned {
        project: &'a ProjectId,
        pinned: bool,
    },
    /// Replaces the project's user tag ids (empty clears them).
    SetTags {
        project: &'a ProjectId,
        tag_ids: &'a [String],
    },
    Delete {
        project: &'a ProjectId,
    },
}

/// `command_id` names the change, as a command id does a command.
pub fn projects_mutate(command_id: &str, change: ProjectChange) -> Request {
    let payload = match change {
        ProjectChange::Create {
            project,
            title,
            workspace_root,
        } => json!({
            "type": "project.create", "commandId": command_id, "projectId": project, "title": title,
            "workspaceRoot": workspace_root, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null,
        }),
        ProjectChange::SetIcon {
            project,
            icon,
            path,
        } => {
            json!({ "type": "project.update", "commandId": command_id, "projectId": project, "projectIcon": icon, "faviconPath": path })
        }
        ProjectChange::Rename { project, title } => {
            json!({ "type": "project.update", "commandId": command_id, "projectId": project, "title": title })
        }
        ProjectChange::SetPinned { project, pinned } => {
            json!({ "type": "project.update", "commandId": command_id, "projectId": project, "pinned": pinned })
        }
        ProjectChange::SetTags { project, tag_ids } => {
            json!({ "type": "project.update", "commandId": command_id, "projectId": project, "tagIds": tag_ids })
        }
        ProjectChange::Delete { project } => {
            json!({ "type": "project.delete", "commandId": command_id, "projectId": project })
        }
    };
    built("projects.mutate", payload)
}

/// A new project in a new folder named `name`.
pub fn projects_create_new(name: &str) -> Request {
    built("projects.createNew", json!({ "name": name }))
}

pub fn projects_ensure_scratch() -> Request {
    bare("projects.ensureScratch")
}

pub fn projects_create_from_thread(thread: &ThreadId) -> Request {
    built("projects.createFromThread", json!({ "threadId": thread }))
}

pub fn projects_list_entries(cwd: &str, directory: &str) -> Request {
    built(
        "projects.listEntries",
        json!({ "cwd": cwd, "directoryPath": directory }),
    )
}

/// Push-based directory invalidation stream for the open workspace.
pub fn projects_subscribe_changes(cwd: &str) -> Request {
    built("projects.subscribeChanges", json!({ "cwd": cwd }))
}

/// The machines the server is linked to, for `@` mentions.
pub fn peer_links_list() -> Request {
    bare("peerLinks.list")
}

pub fn projects_search_entries(cwd: &str, query: &str, limit: u32) -> Request {
    built(
        "projects.searchEntries",
        json!({ "cwd": cwd, "query": query, "limit": limit }),
    )
}

/// Lines of the workspace's files that contain `query` (as text, any case).
pub fn projects_search_contents(cwd: &str, query: &str, limit: u32) -> Request {
    built(
        "projects.searchContents",
        json!({ "cwd": cwd, "query": query, "limit": limit, "caseSensitive": false, "wholeWord": false, "useRegex": false }),
    )
}

pub fn project_icon_files(cwd: &str, query: &str) -> Request {
    built(
        "projects.searchEntries",
        json!({ "cwd": cwd, "query": query, "limit": 50, "kind": "file", "imageOnly": true }),
    )
}

pub fn project_favicon(cwd: &str) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "project-favicon", "cwd": cwd } }),
    )
}

pub fn project_resolve_icons(project_ids: &[String]) -> Request {
    built(
        "projects.resolveIcons",
        json!({ "projectIds": project_ids }),
    )
}

pub fn project_icon_thumbnail(cwd: &str, path: &str) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "draft-workspace-file", "cwd": cwd, "path": path } }),
    )
}

/// A Mermaid diagram drawn by the server (Domovoi's own resource).
pub fn mermaid_diagram(source: &str, dark: bool) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "mermaid-diagram", "source": source, "theme": if dark { "dark" } else { "light" } } }),
    )
}

/// A Mermaid diagram drawn as vector SVG by the server for the Artifact viewer.
pub fn mermaid_diagram_svg(source: &str, dark: bool) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "mermaid-diagram-svg", "source": source, "theme": if dark { "dark" } else { "light" } } }),
    )
}

/// A signed multi-file workspace bundle URL for an HTML artifact.
pub fn artifact_bundle(cwd: &str, path: &str) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "artifact-bundle", "cwd": cwd, "path": path } }),
    )
}

/// A signed offline React/JSX runtime preview URL hosted by the server.
pub fn artifact_react_preview(source: &str, dark: bool) -> Request {
    built(
        "assets.createUrl",
        json!({ "resource": { "_tag": "artifact-react", "source": source, "theme": if dark { "dark" } else { "light" } } }),
    )
}

pub fn projects_read_file(cwd: &str, relative_path: &str) -> Request {
    built(
        "projects.readFile",
        json!({ "cwd": cwd, "relativePath": relative_path }),
    )
}

/// Writes `contents` to a file of the workspace (made or replaced).
pub fn projects_write_file(
    cwd: &str,
    relative_path: &str,
    contents: &str,
    base: Option<&str>,
) -> Request {
    let mut payload = json!({ "cwd": cwd, "relativePath": relative_path, "contents": contents });
    if let Some(base) = base {
        let digest: String = <sha2::Sha256 as sha2::Digest>::digest(base.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        payload["expectedSha256"] = json!(digest);
    }
    built("projects.writeFile", payload)
}

pub fn projects_preview_file(cwd: &str, relative_path: &str) -> Request {
    built(
        "projects.readFile",
        json!({ "cwd": cwd, "relativePath": relative_path, "previewImages": true }),
    )
}

/// Domovoi's own: downloads a Git LFS file's object into the server's
/// repository cache.
pub fn projects_fetch_lfs_object(cwd: &str, relative_path: &str) -> Request {
    built(
        "projects.fetchLfsObject",
        json!({ "cwd": cwd, "relativePath": relative_path }),
    )
}

pub fn filesystem_browse(partial_path: &str) -> Request {
    built("filesystem.browse", json!({ "partialPath": partial_path }))
}

pub fn agent_sessions_scan() -> Request {
    bare("agentSessions.scan")
}

pub fn open_code_agents(project_id: &str, thread_id: Option<&str>) -> Request {
    built(
        "provider.getOpenCodeAgents",
        json!({ "projectId": project_id, "threadId": thread_id }),
    )
}

pub fn open_code_context(thread_id: &str) -> Request {
    built(
        "orchestration.getOpenCodeContext",
        json!({ "threadId": thread_id }),
    )
}

pub fn thread_family(thread_id: &str) -> Request {
    built(
        "orchestration.getThreadFamily",
        json!({ "threadId": thread_id }),
    )
}

pub fn native_child_work(thread_id: &str) -> Request {
    built(
        "orchestration.getNativeChildWork",
        json!({ "threadId": thread_id }),
    )
}

/// The agents' own sessions of the folder `workspace_root`, into `project`.
pub fn agent_sessions_import(project: &ProjectId, workspace_root: &str) -> Request {
    built(
        "agentSessions.import",
        json!({ "projectId": project, "expectedWorkspaceRoot": workspace_root }),
    )
}

/// The threads the import of provider instance `instance` made: removed, or
/// with `dry_run` only counted. Threads work went on in here are kept unless
/// `include_continued`.
pub fn agent_sessions_remove_imported(
    instance: &str,
    include_continued: bool,
    dry_run: bool,
) -> Request {
    built(
        "agentSessions.removeImported",
        json!({ "instanceId": instance, "includeContinued": include_continued, "dryRun": dry_run }),
    )
}

// ---- attachments ----

/// A URL to show an attached image from.
pub fn assets_create_url(image: &ImageAttachment) -> Request {
    let resource = json!({ "_tag": "attachment", "attachmentId": image.id, "fileName": image.name, "mimeType": image.mime_type, "disposition": "inline" });
    built("assets.createUrl", json!({ "resource": resource }))
}

/// A URL to show an image a tool call looked at (`media-file`, `tool-output-image`).
pub(crate) fn assets_create_url_for(
    source: &crate::tools::ImageSource,
    thread_id: &str,
    item_id: &str,
) -> Request {
    let resource = match source {
        crate::tools::ImageSource::File(path) => {
            json!({ "_tag": "media-file", "threadId": thread_id, "path": path })
        }
        crate::tools::ImageSource::Output(index) => {
            json!({ "_tag": "tool-output-image", "threadId": thread_id, "itemId": item_id, "index": index })
        }
    };
    built("assets.createUrl", json!({ "resource": resource }))
}

/// Where to send a picked image's bytes (`POST` to the URL answered, as
/// they are: no base64, nothing else on the socket meanwhile).
pub fn attachments_create_upload_url(image: &Attachment) -> Request {
    built(
        "attachments.createUploadUrl",
        json!({ "type": "image", "name": image.name, "mimeType": image.mime_type, "sizeBytes": image.size_bytes }),
    )
}

// ---- diffs, git and pull requests ----

/// What a diff preview of a folder shows.
pub enum DiffSource {
    /// The branch against the one it was cut from.
    BranchRange,
    /// What is not committed.
    WorkingTree,
}

pub fn review_get_diff_preview(cwd: &str, source: DiffSource) -> Request {
    review_get_diff_preview_meta(cwd, source, false)
}

/// Metadata-only diff preview (file list + line counts without patch bodies).
pub fn review_get_diff_preview_meta(
    cwd: &str,
    source: DiffSource,
    ignore_whitespace: bool,
) -> Request {
    let kind = match source {
        DiffSource::BranchRange => "branch-range",
        DiffSource::WorkingTree => "working-tree",
    };
    built(
        "review.getDiffPreview",
        json!({
            "cwd": cwd,
            "sourceKind": kind,
            "metadataOnly": true,
            "ignoreWhitespace": ignore_whitespace,
        }),
    )
}

/// Single file's diff preview (used lazily when expanding a file card).
pub fn review_get_diff_preview_file(
    cwd: &str,
    source: DiffSource,
    path: &str,
    previous_path: Option<&str>,
    ignore_whitespace: bool,
    full_context: bool,
) -> Request {
    let kind = match source {
        DiffSource::BranchRange => "branch-range",
        DiffSource::WorkingTree => "working-tree",
    };
    let mut file = json!({ "path": path, "sourceKind": kind });
    if let Some(prev) = previous_path {
        file["previousPath"] = json!(prev);
    }
    let mut input = json!({
        "cwd": cwd,
        "sourceKind": kind,
        "ignoreWhitespace": ignore_whitespace,
        "file": file,
    });
    if full_context {
        input["fullContext"] = json!(true);
    }
    built("review.getDiffPreview", input)
}

/// One changed file's uncommitted change, for opening it in the Git view.
pub fn review_get_git_file_diff(cwd: &str, path: &str) -> Request {
    built(
        "review.getDiffPreview",
        json!({
            "cwd": cwd,
            "sourceKind": "working-tree",
            "file": { "path": path },
        }),
    )
}

/// Before/after image preview URLs for one changed image or SVG file.
pub fn review_get_diff_images(
    cwd: &str,
    source_kind: &str,
    path: &str,
    previous_path: Option<&str>,
) -> Request {
    let mut input = json!({
        "cwd": cwd,
        "sourceKind": source_kind,
        "path": path,
    });
    if let Some(prev) = previous_path {
        input["previousPath"] = json!(prev);
    }
    built("review.getDiffImages", input)
}

pub fn subscribe_vcs_status(cwd: &str) -> Request {
    built(
        "subscribeVcsStatus",
        json!({ "cwd": cwd, "includeRemote": true }),
    )
}

pub fn vcs_refresh_status(cwd: &str) -> Request {
    built("vcs.refreshStatus", json!({ "cwd": cwd }))
}

/// The local branches of the folder `cwd`.
pub fn vcs_list_refs(cwd: &str) -> Request {
    built(
        "vcs.listRefs",
        json!({ "cwd": cwd, "limit": 100, "refKind": "local" }),
    )
}

/// A new worktree from `base`, on a new branch `branch` (when given).
pub fn vcs_create_worktree(cwd: &str, base: &str, branch: Option<&str>) -> Request {
    let mut payload = json!({ "cwd": cwd, "refName": base });
    if let Some(branch) = branch {
        payload["newRefName"] = json!(branch);
    }
    built("vcs.createWorktree", payload)
}

pub fn vcs_remove_worktree(cwd: &str, path: &str, force: bool) -> Request {
    built(
        "vcs.removeWorktree",
        json!({ "cwd": cwd, "path": path, "force": force }),
    )
}

pub fn vcs_pull(cwd: &str) -> Request {
    built("vcs.pull", json!({ "cwd": cwd }))
}

pub fn vcs_switch_ref(cwd: &str, name: &str) -> Request {
    built("vcs.switchRef", json!({ "cwd": cwd, "refName": name }))
}

/// A new branch, switched to.
pub fn vcs_create_ref(cwd: &str, name: &str) -> Request {
    built(
        "vcs.createRef",
        json!({ "cwd": cwd, "refName": name, "switchRef": true }),
    )
}

/// A commit, push or pull request from the folder `cwd`; `action_id` names
/// the action in its progress stream, `message` is a commit's subject and
/// description.
pub fn git_run_stacked_action(
    action_id: &str,
    cwd: &str,
    action: &GitStackedAction,
    message: Option<(&str, &str)>,
    thread: Option<&ThreadId>,
) -> Request {
    let mut payload = json!({ "actionId": action_id, "cwd": cwd, "action": action });
    if let Some((subject, description)) = message {
        write_message(&mut payload, subject, description);
    }
    if let Some(thread) = thread {
        payload["threadId"] = json!(thread);
    }
    built("git.runStackedAction", payload)
}

/// A commit's message as its two parts, and as the one text that servers from
/// before the parts read.
fn write_message(payload: &mut Value, subject: &str, description: &str) {
    payload["commitSubject"] = json!(subject);
    payload["commitDescription"] = json!(description);
    payload["commitMessage"] = if description.trim().is_empty() {
        json!(subject)
    } else {
        json!(format!("{subject}\n\n{description}"))
    };
}

/// A message for what the folder `cwd` has changed, written by the server's
/// commit message model.
pub fn git_generate_commit_message(cwd: &str) -> Request {
    built("git.generateCommitMessage", json!({ "cwd": cwd }))
}

/// The pull request `reference` checked out in a worktree of its own.
pub fn git_prepare_pull_request_thread(cwd: &str, reference: &str) -> Request {
    built(
        "git.preparePullRequestThread",
        json!({ "cwd": cwd, "reference": reference, "mode": "worktree" }),
    )
}

/// A person trusts the fork's code that the checkout `cwd` holds.
pub fn git_trust_folder(cwd: &str) -> Request {
    built("git.trustFolder", json!({ "cwd": cwd }))
}

/// The open pull requests of the server's projects.
pub fn git_prepare_pull_request(input: &domovoi_model::typed::PullRequestPrepareInput) -> Request {
    built("git.preparePullRequest", json!(input))
}

/// A reviewed pull request: `file_paths` committed first (with
/// the subject and description of `message`) when there are any, then pushed and opened as
/// `pull_request`; `feature_branch` moves the work off the default branch.
pub fn git_create_reviewed_pull_request(
    action_id: &str,
    cwd: &str,
    thread: &str,
    feature_branch: bool,
    file_paths: &[&str],
    pull_request: &domovoi_model::typed::StackedPullRequest,
    (subject, description): (&str, &str),
) -> Request {
    let action = if file_paths.is_empty() {
        GitStackedAction::CreatePr
    } else {
        GitStackedAction::CommitPushPr
    };
    let mut payload = json!({
        "actionId": action_id, "cwd": cwd, "threadId": thread, "action": action,
        "featureBranch": feature_branch, "filePaths": file_paths, "pullRequest": pull_request,
    });
    write_message(&mut payload, subject, description);
    built("git.runStackedAction", payload)
}

pub fn issue_list(input: &domovoi_model::typed::IssueListInput) -> Request {
    built("issues.list", json!(input))
}

pub fn issue_resolve(input: &domovoi_model::typed::IssueResolveInput) -> Request {
    built("issues.resolve", json!(input))
}

pub fn issue_detail(issue: &domovoi_model::typed::IssueRef) -> Request {
    built("issues.detail", json!(issue))
}

pub fn issue_templates(input: &domovoi_model::typed::IssueScopeRef) -> Request {
    built("issues.templates", json!(input))
}

pub fn issue_create(input: &domovoi_model::typed::IssueCreateInput) -> Request {
    built("issues.create", json!(input))
}

pub fn issue_comment(input: &domovoi_model::typed::IssueCommentInput) -> Request {
    built("issues.comment", json!(input))
}

pub fn issue_set_state(input: &domovoi_model::typed::IssueSetStateInput) -> Request {
    built("issues.setState", json!(input))
}

pub fn issue_comments(input: &domovoi_model::typed::IssueCommentsPageInput) -> Request {
    built("issues.comments", json!(input))
}

pub fn issue_tracker_connect(input: &domovoi_model::typed::IssueTrackerConnectInput) -> Request {
    built("issueTrackers.connect", json!(input))
}

pub fn issue_tracker_bind(input: &domovoi_model::typed::IssueTrackerBindProjectInput) -> Request {
    built("issueTrackers.bindProject", json!(input))
}

pub fn issue_trackers_list() -> Request {
    built("issueTrackers.list", json!({}))
}

pub fn project_integration(project_id: &str) -> Request {
    built(
        "sourceControl.projectStatus",
        json!({ "projectId": project_id }),
    )
}

pub fn git_resolve_pull_request(cwd: &str, reference: &str) -> Request {
    built(
        "git.resolvePullRequest",
        json!({ "cwd": cwd, "reference": reference }),
    )
}

pub fn pull_requests_list(
    project_id: Option<&str>,
    state: &str,
    query: &str,
    involvement: &str,
    checks: &str,
    review: &str,
    draft: &str,
) -> Request {
    let mut payload = json!({
        "state": state, "limit": 50, "projectId": project_id,
        "query": (!query.is_empty()).then_some(query),
        "involvement": (!involvement.is_empty()).then_some(involvement),
    });
    if !checks.is_empty() || !review.is_empty() || !draft.is_empty() {
        let mut filters = serde_json::Map::new();
        if !checks.is_empty() {
            filters.insert("checks".into(), json!(checks));
        }
        if !review.is_empty() {
            filters.insert("review".into(), json!(review));
        }
        if !draft.is_empty() {
            filters.insert("draft".into(), json!(draft));
        }
        payload["filters"] = Value::Object(filters);
    }
    built("pullRequests.list", payload)
}

pub fn pull_requests_list_stats(entries: &[PullRequestListEntry]) -> Request {
    let items: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "projectId": e.project_id,
                "host": e.host,
                "repository": e.repository,
                "number": e.number,
            })
        })
        .collect();
    built("pullRequests.listStats", json!({ "pullRequests": items }))
}

pub fn pull_requests_subscribe_refreshes() -> Request {
    built("pullRequests.subscribeRefreshes", json!({}))
}

/// What names a pull request to the server, with `more` about the call.
fn about(pull_request: &PullRequestListEntry, mut more: Value) -> Value {
    more["projectId"] = json!(pull_request.project_id);
    more["host"] = json!(pull_request.host);
    more["repository"] = json!(pull_request.repository);
    more["number"] = json!(pull_request.number);
    more
}

pub fn pull_request_detail(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.detail", about(entry, json!({})))
}

pub fn pull_request_conversation(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.activity", about(entry, json!({})))
}

pub fn pull_request_linked_threads(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.linkedThreads", about(entry, json!({})))
}

pub fn pull_request_changed_files(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.changedFiles", about(entry, json!({})))
}

pub fn pull_request_files_viewed(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.filesViewed", about(entry, json!({})))
}

pub fn pull_request_set_file_viewed(
    entry: &PullRequestListEntry,
    path: &str,
    viewed: bool,
) -> Request {
    built(
        "pullRequests.setFilesViewed",
        about(
            entry,
            json!({ "files": [{ "path": path, "viewed": viewed }] }),
        ),
    )
}

pub fn pull_request_change_breakdown(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.changeBreakdown", about(entry, json!({})))
}

pub fn pull_request_review_guide(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.reviewGuide", about(entry, json!({})))
}

pub fn pull_request_generate_review_guide(entry: &PullRequestListEntry) -> Request {
    built("pullRequests.generateReviewGuide", about(entry, json!({})))
}

/// `merge_method` is sent for `merge` / `enable-auto-merge`; `update_method` for `update-branch`.
pub fn pull_requests_run_action(
    pull_request: &PullRequestListEntry,
    action: &PullRequestAction,
    merge_method: Option<&PullRequestMergeMethod>,
    update_method: Option<&str>,
) -> Request {
    let mut more = json!({ "action": action });
    if let Some(method) = merge_method {
        more["mergeMethod"] = json!(method);
    }
    if let Some(method) = update_method {
        more["updateMethod"] = json!(method);
    }
    built("pullRequests.runAction", about(pull_request, more))
}

/// A review with no comments on lines; `verdict` is the reviewer's, such as `approve`.
pub fn pull_requests_submit_review(
    pull_request: &PullRequestListEntry,
    verdict: &str,
    body: &str,
) -> Request {
    built(
        "pullRequests.submitReview",
        about(
            pull_request,
            json!({ "verdict": verdict, "body": body, "comments": [] }),
        ),
    )
}

pub fn pull_requests_comment(pull_request: &PullRequestListEntry, body: &str) -> Request {
    built(
        "pullRequests.comment",
        about(pull_request, json!({ "body": body })),
    )
}

pub fn pull_requests_reply_to_thread(
    pull_request: &PullRequestListEntry,
    thread_id: &str,
    body: &str,
) -> Request {
    built(
        "pullRequests.replyToThread",
        about(pull_request, json!({ "threadId": thread_id, "body": body })),
    )
}

pub fn pull_requests_set_thread_resolution(
    pull_request: &PullRequestListEntry,
    thread_id: &str,
    resolved: bool,
) -> Request {
    built(
        "pullRequests.setThreadResolution",
        about(
            pull_request,
            json!({ "threadId": thread_id, "resolved": resolved }),
        ),
    )
}

pub fn pull_requests_reviews_get(pull_request: &PullRequestListEntry) -> Request {
    built("pullRequests.reviews.get", about(pull_request, json!({})))
}

pub fn pull_requests_reviews_start(
    pull_request: &PullRequestListEntry,
    force_full: bool,
) -> Request {
    built(
        "pullRequests.reviews.start",
        about(pull_request, json!({ "forceFull": force_full })),
    )
}

pub fn pull_requests_reviews_cancel(run_id: &str) -> Request {
    built("pullRequests.reviews.cancel", json!({ "runId": run_id }))
}

pub fn pull_requests_reviews_set_finding_selected(
    run_id: &str,
    finding_id: &str,
    selected: bool,
) -> Request {
    built(
        "pullRequests.reviews.setFindingSelected",
        json!({ "runId": run_id, "findingId": finding_id, "selected": selected }),
    )
}

pub fn pull_requests_reviews_publish(pull_request: &PullRequestListEntry, run_id: &str) -> Request {
    built(
        "pullRequests.reviews.publish",
        about(pull_request, json!({ "runId": run_id })),
    )
}

pub fn pull_requests_reviews_subscribe(entry: &PullRequestListEntry) -> Request {
    let key =
        domovoi_model::typed::pull_request_review_key(&entry.host, &entry.repository, entry.number);
    built("pullRequests.reviews.subscribe", json!({ "prKey": key }))
}

pub fn projects_index_status(project_id: &str) -> Request {
    built("projects.indexStatus", json!({ "projectId": project_id }))
}

pub fn projects_reindex(project_id: &str, force: bool) -> Request {
    built(
        "projects.reindex",
        json!({ "projectId": project_id, "force": force }),
    )
}

pub fn providers_failover_status() -> Request {
    bare("providers.failoverStatus")
}

pub fn server_update_failover_pools(pools: &[domovoi_model::typed::FailoverPoolConfig]) -> Request {
    built(
        "server.updateSettings",
        json!({ "patch": { "failoverPools": pools } }),
    )
}

// ---- terminals ----

impl Request {
    /// The stream from after what `session` has of it: a server that still
    /// keeps the rest sends only that, and one that does not (or predates
    /// `resume`) the whole terminal.
    pub fn resuming(mut self, session: Option<&crate::terminal::Session>) -> Self {
        let last = session.and_then(crate::terminal::Session::resume);
        if let (Some((instance, sequence)), Payload::Built(payload)) = (last, &mut self.payload) {
            payload["resume"] = json!({ "instanceId": instance, "sequence": sequence });
        }
        self
    }
}

pub fn subscribe_terminal_details() -> Request {
    bare("domovoi.terminals.subscribe")
}

pub fn subscribe_terminal_metadata() -> Request {
    bare("subscribeTerminalMetadata")
}

/// The terminal `terminal` of a thread, started in `cwd` if it is not running.
pub fn terminal_attach(
    thread: &ThreadId,
    terminal: &str,
    cwd: &str,
    cols: u16,
    rows: u16,
) -> Request {
    built(
        "terminal.attach",
        json!({ "threadId": thread, "terminalId": terminal, "cwd": cwd, "cols": cols, "rows": rows }),
    )
}

pub fn terminal_reopen(thread: &ThreadId, terminal: &str, new_terminal: &str) -> Request {
    built(
        "domovoi.terminals.reopen",
        json!({ "threadId": thread, "terminalId": terminal, "newTerminalId": new_terminal }),
    )
}

pub fn terminal_rename(thread: &ThreadId, terminal: &str, label: &str) -> Request {
    built(
        "domovoi.terminals.rename",
        json!({ "threadId": thread, "terminalId": terminal, "label": label }),
    )
}

pub fn terminal_observe(thread: &ThreadId, terminal: &str) -> Request {
    built(
        "terminal.observe",
        json!({ "threadId": thread, "terminalId": terminal }),
    )
}

pub fn terminal_write(thread: &ThreadId, terminal: &str, data: &str) -> Request {
    built(
        "terminal.write",
        json!({ "threadId": thread, "terminalId": terminal, "data": data }),
    )
}

pub fn terminal_clear(thread: &ThreadId, terminal: &str) -> Request {
    built(
        "terminal.clear",
        json!({ "threadId": thread, "terminalId": terminal }),
    )
}

pub fn terminal_resize(thread: &ThreadId, terminal: &str, cols: u16, rows: u16) -> Request {
    built(
        "terminal.resize",
        json!({ "threadId": thread, "terminalId": terminal, "cols": cols, "rows": rows }),
    )
}

pub fn terminal_close(thread: &ThreadId, terminal: &str) -> Request {
    built(
        "terminal.close",
        json!({ "threadId": thread, "terminalId": terminal }),
    )
}

// ---- host terminals ----

pub fn subscribe_host_terminal_catalog() -> Request {
    bare("domovoi.terminals.host.catalog")
}

/// A standalone shell on the server: its default shell in the home
/// directory, unless the call names one or points somewhere else.
pub fn host_terminal_create(name: Option<&str>, cwd: Option<&str>) -> Request {
    built(
        "domovoi.terminals.host.create",
        json!({ "name": name, "cwd": cwd }),
    )
}

pub fn host_terminal_attach(terminal: &str, cols: u16, rows: u16) -> Request {
    built(
        "domovoi.terminals.host.attach",
        json!({ "terminalId": terminal, "cols": cols, "rows": rows }),
    )
}

pub fn host_terminal_observe(terminal: &str) -> Request {
    built(
        "domovoi.terminals.host.observe",
        json!({ "terminalId": terminal }),
    )
}

pub fn host_terminal_write(terminal: &str, data: &str) -> Request {
    built(
        "domovoi.terminals.host.write",
        json!({ "terminalId": terminal, "data": data }),
    )
}

pub fn host_terminal_resize(terminal: &str, cols: u16, rows: u16) -> Request {
    built(
        "domovoi.terminals.host.resize",
        json!({ "terminalId": terminal, "cols": cols, "rows": rows }),
    )
}

pub fn host_terminal_rename(terminal: &str, label: &str) -> Request {
    built(
        "domovoi.terminals.host.rename",
        json!({ "terminalId": terminal, "label": label }),
    )
}

pub fn host_terminal_stop(terminal: &str) -> Request {
    built(
        "domovoi.terminals.host.stop",
        json!({ "terminalId": terminal }),
    )
}

pub fn host_terminal_remove(terminal: &str) -> Request {
    built(
        "domovoi.terminals.host.remove",
        json!({ "terminalId": terminal }),
    )
}

/// A fresh shell for an ended one: the same name and last reported directory.
pub fn host_terminal_reopen(terminal: &str) -> Request {
    built(
        "domovoi.terminals.host.reopen",
        json!({ "terminalId": terminal }),
    )
}

/// A thread terminal's interactive attach to a session that exists: a
/// reconnect uses this so a closed or replaced shell is never started again.
pub fn terminals_attach_existing(
    thread: &ThreadId,
    terminal: &str,
    cols: u16,
    rows: u16,
) -> Request {
    built(
        "domovoi.terminals.attach",
        json!({ "threadId": thread, "terminalId": terminal, "cols": cols, "rows": rows }),
    )
}

// ---- bots ----

pub fn bots_subscribe() -> Request {
    bare("bots.subscribe")
}

pub fn bots_templates() -> Request {
    bare("bots.templates")
}

pub fn bots_inbox() -> Request {
    bare("bots.items.inbox")
}

pub fn bots_suggestions() -> Request {
    bare("bots.suggestions.list")
}

pub fn bots_get_soul(id: &str) -> Request {
    built("bots.getSoul", json!({ "id": id }))
}

/// `expected` is what the editor started from: refused when it changed since.
pub fn bots_set_soul(id: &str, content: &str, expected: &str) -> Request {
    built(
        "bots.setSoul",
        json!({ "id": id, "content": content, "expected": expected }),
    )
}

pub fn bots_greet(id: &str) -> Request {
    built("bots.greet", json!({ "id": id }))
}

pub fn bots_history(id: &str) -> Request {
    built("bots.history", json!({ "id": id }))
}

pub fn bots_rename(id: &str, name: &str) -> Request {
    built("bots.update", json!({ "id": id, "name": name }))
}

pub fn bots_set_order(id: &str, place: i64) -> Request {
    built("bots.update", json!({ "id": id, "sidebarOrder": place }))
}

pub fn bots_memory_read(id: &str) -> Request {
    built("bots.memory.read", json!({ "id": id }))
}

pub fn bots_memory_history(id: &str) -> Request {
    built("bots.memory.history", json!({ "id": id }))
}

pub fn bots_memory_edit(id: &str, content: &str, expected: &str) -> Request {
    built(
        "bots.memory.edit",
        json!({ "id": id, "content": content, "expected": expected }),
    )
}

pub fn bots_memory_forget(id: &str, fact: &str) -> Request {
    built("bots.memory.forget", json!({ "id": id, "fact": fact }))
}

pub fn bots_memory_undo(id: &str, revision: &str) -> Request {
    built(
        "bots.memory.undo",
        json!({ "id": id, "revision": revision }),
    )
}

pub fn bots_items(id: &str) -> Request {
    built("bots.items.list", json!({ "id": id, "closed": true }))
}

pub fn bots_item_answer(item: &str, text: &str) -> Request {
    built("bots.items.answer", json!({ "id": item, "text": text }))
}

pub fn bots_item_close(item: &str, status: &str) -> Request {
    built("bots.items.set", json!({ "id": item, "status": status }))
}

pub fn bots_item_snooze(item: &str, until_ms: i64) -> Request {
    built(
        "bots.items.snooze",
        json!({ "id": item, "until": crate::app::iso_from_millis(until_ms) }),
    )
}

pub fn bots_item_seen(item: &str) -> Request {
    built("bots.items.markSeen", json!({ "id": item }))
}

/// What the form sends: a new bot without `id`; what is `None` is left alone.
pub struct SavedBot<'a> {
    pub id: Option<&'a str>,
    pub name: &'a str,
    pub about: Option<&'a str>,
    pub template: Option<&'a str>,
    pub project: Option<&'a str>,
    pub model_selection: Option<&'a ModelSelection>,
    pub look: Option<&'a domovoi_model::typed::BotLook>,
    pub runtime_mode: &'a str,
    pub may_use_plan: bool,
    pub own_project_only: bool,
    pub paused: bool,
}

pub fn bots_save(bot: SavedBot<'_>) -> Request {
    let mut payload = json!({
        "name": bot.name, "projectId": bot.project, "runtimeMode": bot.runtime_mode,
        "mayUsePlan": bot.may_use_plan, "ownProjectOnly": bot.own_project_only,
    });
    if let Some(selection) = bot.model_selection {
        payload["modelSelection"] = json!(selection);
    }
    if let Some(look) = bot.look {
        payload["look"] = json!(look);
    }
    match bot.id {
        Some(id) => {
            payload["id"] = json!(id);
            payload["paused"] = json!(bot.paused);
            built("bots.update", payload)
        }
        None => {
            payload["about"] = json!(bot.about);
            payload["templateId"] = json!(bot.template);
            built("bots.create", payload)
        }
    }
}

pub fn bots_set_model(id: &str, selection: &ModelSelection) -> Request {
    built(
        "bots.update",
        json!({ "id": id, "modelSelection": selection }),
    )
}

pub fn bots_delete(id: &str) -> Request {
    built("bots.delete", json!({ "id": id }))
}

pub fn bots_set_paused(id: &str, paused: bool) -> Request {
    built("bots.update", json!({ "id": id, "paused": paused }))
}

/// `fresh` puts the chat it has away and starts another.
pub fn bots_open_chat(id: &str, fresh: bool) -> Request {
    built("bots.openChat", json!({ "id": id, "fresh": fresh }))
}

pub fn bots_suggestion_start(id: &str) -> Request {
    built("bots.suggestions.start", json!({ "id": id }))
}

pub fn bots_suggestion_dismiss(id: &str) -> Request {
    built("bots.suggestions.dismiss", json!({ "id": id }))
}

pub fn bots_loops(id: &str) -> Request {
    built("bots.loops.get", json!({ "id": id }))
}

pub fn bots_set_tidy_up(id: &str, on: bool, at: &str, own_model: bool) -> Request {
    built(
        "bots.loops.setTidyUp",
        json!({ "id": id, "tidyUp": { "on": on, "at": at, "ownModel": own_model } }),
    )
}

pub fn bots_set_look_around(
    id: &str,
    on: bool,
    every: &str,
    weekdays_only: bool,
    focus: &str,
    own_model: bool,
) -> Request {
    built(
        "bots.loops.setLookAround",
        json!({ "id": id, "lookAround": { "on": on, "every": every, "weekdaysOnly": weekdays_only, "focus": focus, "ownModel": own_model } }),
    )
}

pub fn bots_tidy_now(id: &str) -> Request {
    built("bots.loops.tidyNow", json!({ "id": id }))
}

pub fn bots_look_now(id: &str) -> Request {
    built("bots.loops.lookNow", json!({ "id": id }))
}

pub fn bots_undo_tidy_up(id: &str) -> Request {
    built("bots.loops.undoTidyUp", json!({ "id": id }))
}

// ---- scheduled tasks ----

pub fn scheduled_tasks_subscribe() -> Request {
    bare("scheduledTasks.subscribe")
}

pub fn scheduled_tasks_set_enabled(task: &ScheduledTaskId, enabled: bool) -> Request {
    built(
        "scheduledTasks.setEnabled",
        json!({ "id": task, "enabled": enabled }),
    )
}

pub fn scheduled_tasks_run_now(task: &ScheduledTaskId) -> Request {
    built("scheduledTasks.runNow", json!({ "id": task }))
}

pub fn scheduled_tasks_delete(task: &ScheduledTaskId) -> Request {
    built("scheduledTasks.delete", json!({ "id": task }))
}

/// A task the user sets up: `prompt` sent on `schedule`, each time to a new
/// thread in the project's folder.
pub struct NewScheduledTask<'a> {
    pub title: &'a str,
    pub prompt: &'a str,
    pub schedule: &'a ScheduledTaskSchedule,
    pub project: &'a ProjectId,
    pub model_selection: &'a ModelSelection,
    pub runtime_mode: &'a RuntimeMode,
}

/// A task with every setting its editor has (`id` for one that exists).
pub struct EditedScheduledTask<'a> {
    pub id: Option<&'a str>,
    pub title: &'a str,
    pub prompt: &'a str,
    pub enabled: bool,
    pub schedule: &'a ScheduledTaskSchedule,
    pub project: &'a ProjectId,
    pub thread_mode: &'a str,
    pub thread_id: Option<&'a str>,
    pub workspace: &'a WorkspaceStrategy,
    pub model_selection: &'a ModelSelection,
    pub runtime_mode: &'a RuntimeMode,
    pub interaction_mode: &'a InteractionMode,
    pub may_use_plan: bool,
    /// Empty clears each of these.
    pub bot_id: &'a str,
    pub precheck_command: &'a str,
    pub results_to: &'a str,
}

pub fn scheduled_tasks_save(task: EditedScheduledTask) -> Request {
    let mut payload = json!({
        "title": task.title, "prompt": task.prompt, "enabled": task.enabled, "schedule": task.schedule,
        "projectId": task.project, "threadMode": task.thread_mode, "workspaceStrategy": task.workspace,
        "modelSelection": task.model_selection, "runtimeMode": task.runtime_mode, "interactionMode": task.interaction_mode,
        "creationSource": CreationSource::Web, "mayUsePlan": task.may_use_plan,
    });
    let sent = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
    payload["botId"] = json!(sent(task.bot_id));
    payload["precheckCommand"] = json!(sent(task.precheck_command));
    payload["resultsTo"] = json!(sent(task.results_to));
    if let Some(id) = task.id {
        payload["id"] = json!(id);
        payload["requireExisting"] = json!(true);
    }
    if let Some(thread) = task.thread_id {
        payload["threadId"] = json!(thread);
    }
    built("scheduledTasks.upsert", payload)
}

pub fn scheduled_tasks_rotate_webhook_token(task: &ScheduledTaskId) -> Request {
    built("scheduledTasks.rotateWebhookToken", json!({ "id": task }))
}

/// Domovoi's own: a task's last runs (`limit`, newest first), or every task's latest.
pub fn scheduled_tasks_list_runs(task: Option<&str>, limit: Option<u32>) -> Request {
    let mut payload = json!({});
    if let Some(task) = task {
        payload["id"] = json!(task);
    }
    if let Some(limit) = limit {
        payload["limit"] = json!(limit);
    }
    built("scheduledTasks.listRuns", payload)
}

pub fn scheduled_tasks_list_webhook_deliveries(task: &ScheduledTaskId) -> Request {
    built(
        "scheduledTasks.listWebhookDeliveries",
        json!({ "id": task, "acceptAnyOutcome": true }),
    )
}

pub fn scheduled_tasks_get_webhook_delivery(task: &str, delivery: &str) -> Request {
    built(
        "scheduledTasks.getWebhookDelivery",
        json!({ "id": task, "deliveryId": delivery, "acceptAnyOutcome": true }),
    )
}

pub fn scheduled_tasks_upsert(task: NewScheduledTask) -> Request {
    built(
        "scheduledTasks.upsert",
        json!({
            "title": task.title, "prompt": task.prompt, "enabled": true, "schedule": task.schedule,
            "projectId": task.project, "threadMode": "new_thread", "workspaceStrategy": WorkspaceStrategy::Root { branch: None },
            "modelSelection": task.model_selection, "runtimeMode": task.runtime_mode, "interactionMode": InteractionMode::Default,
            "creationSource": CreationSource::Web,
        }),
    )
}

// ---- over HTTP ----

/// The JSON body of a request the core posts over HTTP.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct Body(Value);

/// `POST /api/domovoi/push/devices`: where this device's notifications go.
pub fn push_device(token: &str, environment: &str) -> Body {
    Body(json!({ "token": token, "environment": environment }))
}

/// `POST /api/domovoi/push/webpush`: a UnifiedPush endpoint and its Web Push keys.
pub fn push_webpush(endpoint: &str, p256dh: &str, auth: &str) -> Body {
    Body(json!({ "endpoint": endpoint, "p256dh": p256dh, "auth": auth }))
}

/// `POST /api/domovoi/push/activities`: where a thread's Live Activity is updated.
pub fn push_activity(token: &str, thread: &ThreadId, environment: &str) -> Body {
    Body(json!({ "token": token, "threadId": thread, "environment": environment }))
}

/// `POST /api/domovoi/push/activities`: the token a Live Activity is started with.
pub fn push_activity_start(token: &str, environment: &str) -> Body {
    Body(json!({ "token": token, "environment": environment, "start": true }))
}

/// `POST /api/domovoi/push/activities` for the unified Fleet Live Activity.
pub fn push_fleet_activity(token: &str, environment: &str, start: bool) -> Body {
    Body(json!({ "token": token, "environment": environment, "kind": "fleet", "start": start }))
}

/// `PUT /api/domovoi/push/preferences`: device notification prefs and optional E2EE public key.
pub fn push_preferences(prefs_json: &str, e2ee_public_key: Option<&str>) -> Body {
    let prefs: Value = serde_json::from_str(prefs_json).unwrap_or_else(|_| json!({}));
    let mut body = json!({ "prefs": prefs });
    if let Some(key) = e2ee_public_key.filter(|k| !k.is_empty()) {
        body["e2eePublicKey"] = json!(key);
    }
    Body(body)
}

/// `POST /api/domovoi/push/action`: idempotent headless action for iOS intents.
pub fn push_action(
    thread_id: &str,
    request_id: Option<&str>,
    question_id: Option<&str>,
    action: &str,
    text: Option<&str>,
) -> Body {
    let mut body = json!({ "threadId": thread_id, "action": action });
    if let Some(rid) = request_id.filter(|s| !s.is_empty()) {
        body["requestId"] = json!(rid);
    }
    if let Some(qid) = question_id.filter(|s| !s.is_empty()) {
        body["questionId"] = json!(qid);
    }
    if let Some(t) = text.filter(|s| !s.is_empty()) {
        body["text"] = json!(t);
    }
    Body(body)
}

/// `POST /api/domovoi/remote/configure`: remote access on or off.
pub fn remote_configure(enabled: bool) -> Body {
    Body(json!({ "enabled": enabled }))
}

/// `POST /api/domovoi/remote/pairing`: a pairing link good for `ttl_minutes`.
pub fn remote_pairing(ttl_minutes: u32) -> Body {
    Body(json!({ "ttlMinutes": ttl_minutes }))
}

/// `POST /api/auth/clients/revoke`: signs a device out.
pub fn auth_clients_revoke(session_id: &str) -> Body {
    Body(json!({ "sessionId": session_id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(request: &Request) -> Value {
        json!({ "method": request.method(), "payload": request.payload() })
    }

    #[test]
    fn project_icons_encode_overrides_and_explicit_reset() {
        use domovoi_model::typed::{MonogramProjectIcon, ProjectIcon};
        let project = ProjectId::from("p1");
        let icon = ProjectIcon::Monogram(MonogramProjectIcon {
            text: "A2".into(),
            color: "blue".into(),
        });
        assert_eq!(
            sent(&projects_mutate(
                "c1",
                ProjectChange::SetIcon {
                    project: &project,
                    icon: Some(icon),
                    path: None
                }
            )),
            json!({ "method": "projects.mutate", "payload": { "type": "project.update", "commandId": "c1", "projectId": "p1", "projectIcon": { "kind": "monogram", "text": "A2", "color": "blue" }, "faviconPath": null } })
        );
        assert_eq!(
            sent(&projects_mutate(
                "c2",
                ProjectChange::SetIcon {
                    project: &project,
                    icon: None,
                    path: None
                }
            ))["payload"],
            json!({ "type": "project.update", "commandId": "c2", "projectId": "p1", "projectIcon": null, "faviconPath": null })
        );
    }

    /// A settings record with nothing set changes nothing, and one with a
    /// setting set is a patch of that setting alone.
    #[test]
    fn a_settings_record_is_a_patch_of_what_it_sets() {
        let nothing = ServerSettings::default();
        assert_eq!(
            sent(&server_update_settings(SettingsPatch::Settings(&nothing))),
            json!({ "method": "server.updateSettings", "payload": { "patch": {} } })
        );
        let one = ServerSettings {
            default_auto_pull: Some(true),
            ..ServerSettings::default()
        };
        assert_eq!(
            sent(&server_update_settings(SettingsPatch::Settings(&one)))["payload"],
            json!({ "patch": { "defaultAutoPull": true } })
        );
    }

    /// `secrets.answerRequest` as the server reads it; its value shows in
    /// no debug output.
    #[test]
    fn a_secret_answer_carries_the_value_only_in_its_payload() {
        let thread = ThreadId::from("t1");
        let request = secrets_answer_request(&thread, "item-1", SecretAnswer::Save("hunter2"));
        assert_eq!(
            sent(&request),
            json!({ "method": "secrets.answerRequest", "payload": { "threadId": "t1", "turnItemId": "item-1", "answer": { "type": "save", "secret": "hunter2" } } })
        );
        assert!(!format!("{request:?}").contains("hunter2"), "{request:?}");
        let declined = secrets_answer_request(&thread, "item-1", SecretAnswer::Decline);
        assert_eq!(
            sent(&declined)["payload"]["answer"],
            json!({ "type": "decline" })
        );
    }

    #[test]
    fn a_command_goes_out_as_the_record_it_is() {
        let command = Command::from_value(json!({ "type": "thread.unsettle", "commandId": "c1", "threadId": "t1", "reason": "user" })).expect("a command");
        let request = orchestration_dispatch_command(command);
        assert_eq!(
            sent(&request),
            json!({ "method": "orchestration.dispatchCommand", "payload": { "type": "thread.unsettle", "commandId": "c1", "threadId": "t1", "reason": "user" } })
        );
    }
}
