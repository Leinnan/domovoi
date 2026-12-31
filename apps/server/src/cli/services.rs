//! `domovoi-server services …`: the model services Codex and Claude Code can
//! run on (DeepSeek, Z.ai, a self-hosted server…), from a terminal.
//!
//! It goes through the running server, which restarts what a new key or
//! address affects and tells the apps; with none running it changes the
//! home directory's files under the same lock the server uses. An API key
//! is never taken as an argument, where shell history and process lists
//! would keep it: it is read from standard input or a named variable.

use super::{Local, open};
use crate::http::ModelServicesRequest;
use crate::{Base, Fallible};
use domovoi_model::typed::{
    DetectedModelServiceList, ModelService, ModelServiceAnthropicEndpoint, ModelServiceClaudeRoles,
    ModelServiceDiscoverInput, ModelServiceDiscovered, ModelServiceList, ModelServiceModel,
    ModelServiceRef, ModelServiceResponsesEndpoint, ModelServiceSaveInput,
    ModelServiceSetDefaultInput, ModelServiceTarget, ModelServiceTestResult,
};
use serde::de::DeserializeOwned;
use std::path::Path;

const CLAUDE: &str = crate::model_services::CLAUDE;
const CODEX: &str = crate::model_services::CODEX;

#[derive(clap::Subcommand)]
pub enum ServicesCmd {
    /// Every model service: the agents it serves and whether each can run
    /// on it, its key and its balance, and each agent's default service.
    List {
        /// Print the services as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The presets `add` starts from.
    Presets {
        /// Print the presets as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Detect running local oMLX servers (probes port 8000, non-secret
    /// ~/.omlx/settings.json, and saved local oMLX services).
    Detect {
        /// Print detected servers as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Add a service from a preset (`presets` lists them).
    Add {
        /// The preset: deepseek, zai, omlx, local-anthropic, local-responses or custom.
        #[arg(long)]
        preset: String,
        #[command(flatten)]
        fields: Fields,
    },
    /// Change a service; what is not given is kept. A new key keeps its
    /// conversations; a new address or Claude Code model starts new ones.
    Edit {
        /// The service: its id, the start of its id, or its name.
        service: String,
        #[command(flatten)]
        fields: Fields,
        /// Forget the saved API key.
        #[arg(long, conflicts_with_all = ["key_stdin", "key_env"])]
        remove_key: bool,
    },
    /// Send each agent's smallest request to the service and say whether it
    /// answered (this may cost the account a token or two).
    Test {
        /// The service: its id, the start of its id, or its name.
        service: String,
    },
    /// The models the service lists for an agent, to pass to `--model`.
    Models {
        /// The service: its id, the start of its id, or its name.
        service: String,
        #[arg(value_parser = ["claude", "codex"])]
        agent: String,
    },
    /// The service new work on an agent uses unless another is chosen;
    /// `builtin` goes back to the agent's own. It must pass `test` first.
    Default {
        #[arg(value_parser = ["claude", "codex"])]
        agent: String,
        /// The service (its id, the start of its id, or its name) or `builtin`.
        service: String,
    },
    /// Remove a service and its saved key. Says what it would remove;
    /// `--yes` removes it.
    Remove {
        /// The service: its id, the start of its id, or its name.
        service: String,
        #[arg(long)]
        yes: bool,
    },
}

/// What `add` and `edit` set.
#[derive(clap::Args)]
pub struct Fields {
    /// The service's name.
    #[arg(long)]
    label: Option<String>,
    /// The Anthropic-compatible address Claude Code uses; `none` removes it.
    #[arg(long)]
    claude_url: Option<String>,
    /// The Responses address Codex uses; `none` removes it.
    #[arg(long)]
    codex_url: Option<String>,
    /// A model to offer (repeatable): `id` or `id=Name`. Replaces the list.
    #[arg(long = "model")]
    models: Vec<String>,
    /// Claude Code's main model, also used for its Opus and Sonnet choices.
    #[arg(long)]
    claude_model: Option<String>,
    /// Claude Code's model for background work and subagents (its Haiku).
    #[arg(long)]
    claude_small_model: Option<String>,
    /// Read the API key from standard input (`… | domovoi-server services
    /// add --preset deepseek --key-stdin`).
    #[arg(long, conflicts_with = "key_env")]
    key_stdin: bool,
    /// Read the API key from this environment variable.
    #[arg(long, value_name = "NAME")]
    key_env: Option<String>,
}

impl Fields {
    /// The key to save: `None` keeps the saved one.
    fn key(&self) -> Fallible<Option<String>> {
        if self.key_stdin {
            use std::io::{IsTerminal, Read};
            if std::io::stdin().is_terminal() {
                eprintln!("Paste the API key, then press Return and Ctrl-D:");
            }
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            let key = text.trim().to_owned();
            if key.is_empty() {
                return Err("no API key was given on standard input".into());
            }
            return Ok(Some(key));
        }
        if let Some(name) = &self.key_env {
            let key = std::env::var(name).unwrap_or_default().trim().to_owned();
            if key.is_empty() {
                return Err(format!("the environment variable {name} is not set").into());
            }
            return Ok(Some(key));
        }
        Ok(None)
    }

    /// Applies the addresses, models and Claude Code models given.
    fn apply(&self, input: &mut ModelServiceSaveInput) -> Fallible {
        if let Some(label) = &self.label {
            input.label = label.clone();
        }
        let none = |url: &str| url.eq_ignore_ascii_case("none");
        match self.claude_url.as_deref() {
            Some(url) if none(url) => input.endpoints.anthropic = None,
            Some(url) => {
                input
                    .endpoints
                    .anthropic
                    .get_or_insert_with(ModelServiceAnthropicEndpoint::default)
                    .url = url.to_owned()
            }
            None => {}
        }
        match self.codex_url.as_deref() {
            Some(url) if none(url) => input.endpoints.responses = None,
            Some(url) => {
                input
                    .endpoints
                    .responses
                    .get_or_insert_with(ModelServiceResponsesEndpoint::default)
                    .url = url.to_owned()
            }
            None => {}
        }
        if !self.models.is_empty() {
            input.models = self
                .models
                .iter()
                .map(|spec| {
                    let (id, label) = spec.split_once('=').unwrap_or((spec, spec));
                    ModelServiceModel {
                        id: id.trim().to_owned(),
                        label: label.trim().to_owned(),
                        ..Default::default()
                    }
                })
                .collect();
        }
        if self.claude_model.is_some() || self.claude_small_model.is_some() {
            let anthropic = input
                .endpoints
                .anthropic
                .as_mut()
                .ok_or("the service has no Claude Code address: pass --claude-url")?;
            let roles = anthropic
                .roles
                .get_or_insert_with(ModelServiceClaudeRoles::default);
            if let Some(main) = &self.claude_model {
                roles.main = main.clone();
                roles.opus = Some(main.clone());
                roles.sonnet = Some(main.clone());
            }
            if let Some(small) = &self.claude_small_model {
                roles.haiku = Some(small.clone());
                roles.subagent = Some(small.clone());
            }
            if roles.main.is_empty() {
                roles.main = roles.haiku.clone().unwrap_or_default();
            }
        }
        Ok(())
    }
}

/// Runs one operation through the server, or here with none running.
struct Runner<'a> {
    local: Option<Local<'a>>,
    userdata: &'a Path,
}

impl Runner<'_> {
    async fn ask<T: DeserializeOwned>(&self, request: ModelServicesRequest) -> Fallible<T> {
        if let Some(local) = &self.local {
            return local.post("/api/domovoi/model-services", &request).await;
        }
        let userdata = self.userdata;
        match request {
            ModelServicesRequest::List => passed(Ok(crate::model_services::list(userdata))),
            ModelServicesRequest::Detect => {
                passed(Ok(crate::model_services::detect_local(userdata).await))
            }
            ModelServicesRequest::Save { input } => {
                passed(crate::model_services::save(userdata, input))
            }
            ModelServicesRequest::Remove { id } => {
                passed(crate::model_services::remove(userdata, &id))
            }
            ModelServicesRequest::SetDefault { input } => {
                passed(crate::model_services::set_default(userdata, input))
            }
            ModelServicesRequest::Test { target } => {
                passed(crate::model_services::test(userdata, target).await)
            }
            ModelServicesRequest::Discover { input } => {
                passed(crate::model_services::discover(userdata, input).await)
            }
        }
    }

    async fn list(&self) -> Fallible<ModelServiceList> {
        self.ask(ModelServicesRequest::List).await
    }

    /// The service `query` names: its id, a unique start of its id, or its
    /// name (case ignored).
    async fn find(&self, query: &str) -> Fallible<ModelService> {
        let list = self.list().await?;
        find(&list.services, query)
            .cloned()
            .map_err(|message| message.into())
    }
}

/// An answer made here, as the server would have sent it.
fn passed<A: serde::Serialize, T: DeserializeOwned>(result: Result<A, String>) -> Fallible<T> {
    Ok(serde_json::from_str(&serde_json::to_string(&result?)?)?)
}

fn find<'a>(services: &'a [ModelService], query: &str) -> Result<&'a ModelService, String> {
    let query = query.trim();
    if let Some(exact) = services.iter().find(|s| s.id == query) {
        return Ok(exact);
    }
    let named: Vec<_> = services
        .iter()
        .filter(|s| s.label.eq_ignore_ascii_case(query))
        .collect();
    let started: Vec<_> = services
        .iter()
        .filter(|s| !query.is_empty() && s.id.starts_with(query))
        .collect();
    match (named.as_slice(), started.as_slice()) {
        ([one], _) | ([], [one]) => Ok(one),
        ([], []) => Err(format!(
            "no model service is called {query}; `domovoi-server services list` shows them"
        )),
        _ => Err(format!(
            "more than one model service matches {query}; give its id"
        )),
    }
}

fn agent(name: &str) -> &'static str {
    if name == "claude" { CLAUDE } else { CODEX }
}

fn agent_name(driver: &str) -> &'static str {
    if driver == CLAUDE {
        "Claude Code"
    } else {
        "Codex"
    }
}

fn print_list(list: &ModelServiceList) {
    if list.services.is_empty() {
        println!("No model services. `domovoi-server services presets` lists what can be added.");
    }
    for service in &list.services {
        let key = if service.credential_set {
            "key saved"
        } else {
            "no key"
        };
        println!("{}  {}  ({key})", service.id, service.label);
        for status in &service.agents {
            let default = list
                .defaults
                .get(&status.driver)
                .is_some_and(|d| d.id == service.id);
            let state = match (&status.issue, &status.last_check) {
                (Some(issue), _) => issue.clone(),
                (None, Some(check)) if check.ok => "ready, tested".to_owned(),
                (None, Some(check)) => format!("last test failed: {}", check.message),
                (None, None) => "ready, not tested".to_owned(),
            };
            println!(
                "    {}: {state}{}",
                agent_name(&status.driver),
                if default { " (default)" } else { "" }
            );
        }
        if let Some(balance) = service.balance.as_ref().and_then(|b| b.balance.as_ref()) {
            let amounts: Vec<String> = balance
                .amounts
                .iter()
                .map(|a| format!("{} {}", a.total, a.currency))
                .collect();
            println!(
                "    Balance: {} (at {})",
                amounts.join(", "),
                balance.checked_at
            );
        }
    }
    for driver in [CLAUDE, CODEX] {
        let shown = match list.defaults.get(driver) {
            Some(chosen) if !chosen.is_native() => list
                .services
                .iter()
                .find(|s| s.id == chosen.id)
                .map(|s| format!("{} ({})", s.label, s.id))
                .unwrap_or_else(|| chosen.id.clone()),
            _ => "built-in".to_owned(),
        };
        println!("Default for {}: {shown}", agent_name(driver));
    }
}

/// The save input that keeps `service` as it is.
fn as_input(service: &ModelService) -> ModelServiceSaveInput {
    ModelServiceSaveInput {
        id: Some(service.id.clone()),
        label: service.label.clone(),
        preset_id: service.preset_id.clone(),
        preset_version: service.preset_version,
        endpoints: service.endpoints.clone(),
        models: service.models.clone(),
        credential_policy: service.credential_policy,
        credential: None,
    }
}

pub async fn services(
    base: &Base,
    userdata: &Path,
    host: &str,
    port: u16,
    cmd: &ServicesCmd,
) -> Fallible {
    let local = open(base, host, port).await?;
    let offline = local.is_none();
    let runner = Runner { local, userdata };
    let saved_here = || {
        if offline {
            println!("No server is running on port {port}: saved for the next start.");
        }
    };
    match cmd {
        ServicesCmd::List { json } => {
            let list = runner.list().await?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                print_list(&list);
            }
        }
        ServicesCmd::Presets { json } => {
            let presets = crate::model_services::presets::list();
            if *json {
                println!("{}", serde_json::to_string_pretty(&presets)?);
                return Ok(());
            }
            for preset in &presets.presets {
                let agents: Vec<&str> = preset
                    .endpoints
                    .drivers()
                    .into_iter()
                    .map(agent_name)
                    .collect();
                let agents = if agents.is_empty() {
                    "any agent".to_owned()
                } else {
                    agents.join(" and ")
                };
                println!("{}  {} — for {agents}", preset.id, preset.label);
                println!("    {}", preset.description);
            }
        }
        ServicesCmd::Detect { json } => {
            let found: DetectedModelServiceList =
                runner.ask(ModelServicesRequest::Detect).await?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&found)?);
                return Ok(());
            }
            if found.detected.is_empty() {
                println!(
                    "{}",
                    found
                        .message
                        .as_deref()
                        .unwrap_or("No running oMLX server found.")
                );
                return Ok(());
            }
            for service in &found.detected {
                let source = service
                    .source
                    .as_deref()
                    .map(|s| format!(" (from {s})"))
                    .unwrap_or_default();
                let auth = if service.auth_required {
                    "API key required"
                } else {
                    "no key required"
                };
                println!("{}  {}{source}  ({auth})", service.label, service.base_url);
                if let Some(id) = &service.configured_service_id {
                    if service.new_models_count > 0 {
                        println!(
                            "    Already added as {id} ({} new model(s) available).",
                            service.new_models_count
                        );
                    } else {
                        println!("    Already added as {id}.");
                    }
                }
                for (index, model) in service.models.iter().enumerate() {
                    let mut tags = Vec::new();
                    if let Some(window) = model.context_window {
                        tags.push(format!("{window} tokens"));
                    }
                    if (index as u32) < service.loaded_model_count {
                        tags.push("loaded".to_owned());
                    }
                    if service.default_model.as_deref() == Some(model.id.as_str()) {
                        tags.push("default".to_owned());
                    }
                    if tags.is_empty() {
                        println!("    {}", model.id);
                    } else {
                        println!("    {}  ({})", model.id, tags.join(", "));
                    }
                }
                if service.configured_service_id.is_none() {
                    let first = service
                        .default_model
                        .as_deref()
                        .or_else(|| service.models.first().map(|m| m.id.as_str()));
                    if let Some(model) = first {
                        println!(
                            "    Add with: domovoi-server services add --preset {} --claude-url {} --codex-url {}/v1 --model {}",
                            service.preset_id, service.base_url, service.base_url, model
                        );
                    } else if service.auth_required {
                        println!(
                            "    Add with: domovoi-server services add --preset {} --claude-url {} --codex-url {}/v1 --key-stdin --model <id>",
                            service.preset_id, service.base_url, service.base_url
                        );
                    } else {
                        println!(
                            "    Add with: domovoi-server services add --preset {} --claude-url {} --codex-url {}/v1 --model <id>",
                            service.preset_id, service.base_url, service.base_url
                        );
                    }
                }
            }
        }
        ServicesCmd::Add { preset, fields } => {
            let found = crate::model_services::presets::find(preset).ok_or_else(|| {
                let ids: Vec<&str> = crate::model_services::presets::all()
                    .iter()
                    .map(|p| p.id.as_str())
                    .collect();
                format!("no preset is called {preset}; choose {}", ids.join(", "))
            })?;
            let mut input = ModelServiceSaveInput {
                id: None,
                label: found.label.clone(),
                preset_id: Some(found.id.clone()),
                preset_version: Some(found.version),
                endpoints: found.endpoints.clone(),
                models: found.models.clone(),
                credential_policy: found.credential_policy,
                credential: fields.key()?,
            };
            fields.apply(&mut input)?;
            if input.credential.is_none()
                && input.credential_policy
                    == domovoi_model::typed::ModelServiceCredentialPolicy::Required
            {
                return Err(format!(
                    "{} needs an API key: pass --key-stdin or --key-env NAME",
                    input.label
                )
                .into());
            }
            let saved: ModelService = runner.ask(ModelServicesRequest::Save { input }).await?;
            saved_here();
            println!(
                "Added {} as {}. Test it with `domovoi-server services test {}`.",
                saved.label, saved.id, saved.id
            );
        }
        ServicesCmd::Edit {
            service,
            fields,
            remove_key,
        } => {
            let current = runner.find(service).await?;
            let mut input = as_input(&current);
            input.credential = if *remove_key {
                Some(String::new())
            } else {
                fields.key()?
            };
            fields.apply(&mut input)?;
            let saved: ModelService = runner.ask(ModelServicesRequest::Save { input }).await?;
            saved_here();
            if saved.revision != current.revision {
                println!(
                    "Saved {}. Its address or Claude Code models changed: conversations started before cannot continue on it; new ones use the change.",
                    saved.label
                );
            } else {
                println!("Saved {}.", saved.label);
            }
        }
        ServicesCmd::Test { service } => {
            let current = runner.find(service).await?;
            let result: ModelServiceTestResult = runner
                .ask(ModelServicesRequest::Test {
                    target: ModelServiceTarget {
                        id: Some(current.id.clone()),
                        draft: None,
                    },
                })
                .await?;
            let mut failed = false;
            for check in &result.checks {
                failed |= !check.check.ok;
                println!(
                    "{}: {} {}",
                    agent_name(&check.driver),
                    if check.check.ok {
                        "ok —"
                    } else {
                        "failed —"
                    },
                    check.check.message
                );
            }
            if failed {
                return Err(format!("{} did not pass its test", current.label).into());
            }
        }
        ServicesCmd::Models {
            service,
            agent: name,
        } => {
            let current = runner.find(service).await?;
            let found: ModelServiceDiscovered = runner
                .ask(ModelServicesRequest::Discover {
                    input: ModelServiceDiscoverInput {
                        target: ModelServiceTarget {
                            id: Some(current.id.clone()),
                            draft: None,
                        },
                        driver: agent(name).to_owned(),
                    },
                })
                .await?;
            if let Some(message) = &found.message {
                return Err(message.clone().into());
            }
            for model in &found.models {
                match model.context_window {
                    Some(window) => println!("{}  ({window} tokens)", model.id),
                    None => println!("{}", model.id),
                }
            }
        }
        ServicesCmd::Default {
            agent: name,
            service,
        } => {
            let driver = agent(name);
            let chosen = if service.eq_ignore_ascii_case("builtin") || service == "native" {
                None
            } else {
                let found = runner.find(service).await?;
                Some(ModelServiceRef::new(&found.id, found.revision))
            };
            let list: ModelServiceList = runner
                .ask(ModelServicesRequest::SetDefault {
                    input: ModelServiceSetDefaultInput {
                        driver: driver.to_owned(),
                        service: chosen,
                    },
                })
                .await?;
            saved_here();
            print_list(&list);
        }
        ServicesCmd::Remove { service, yes } => {
            let current = runner.find(service).await?;
            if !*yes {
                println!(
                    "Would remove {} ({}){}. Conversations on it stay readable but cannot continue on it. Run again with --yes to remove it.",
                    current.label,
                    current.id,
                    if current.credential_set {
                        " and its saved API key"
                    } else {
                        ""
                    }
                );
                return Ok(());
            }
            let _: ModelServiceList = runner
                .ask(ModelServicesRequest::Remove {
                    id: current.id.clone(),
                })
                .await?;
            saved_here();
            println!("Removed {}.", current.label);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(id: &str, label: &str) -> ModelService {
        ModelService {
            id: id.into(),
            label: label.into(),
            preset_id: None,
            preset_version: None,
            revision: 1,
            endpoints: Default::default(),
            models: vec![],
            credential_policy: Default::default(),
            credential_set: false,
            agents: vec![],
            balance: None,
            usage: None,
        }
    }

    #[test]
    fn a_service_is_named_by_id_prefix_or_name() {
        let all = [
            service("service-ab12", "DeepSeek"),
            service("service-cd34", "Z.ai"),
        ];
        assert_eq!(find(&all, "service-cd34").unwrap().label, "Z.ai");
        assert_eq!(find(&all, "deepseek").unwrap().id, "service-ab12");
        assert_eq!(find(&all, "service-a").unwrap().label, "DeepSeek");
        assert!(
            find(&all, "service-")
                .unwrap_err()
                .contains("more than one")
        );
        assert!(
            find(&all, "ollama")
                .unwrap_err()
                .contains("no model service")
        );
    }

    #[test]
    fn fields_replace_addresses_models_and_claude_models() {
        let fields = Fields {
            label: Some("Home".into()),
            claude_url: Some("http://gpu.local:4000".into()),
            codex_url: Some("none".into()),
            models: vec!["qwen3-coder=Qwen Coder".into(), "small".into()],
            claude_model: Some("qwen3-coder".into()),
            claude_small_model: Some("small".into()),
            key_stdin: false,
            key_env: None,
        };
        let mut input = ModelServiceSaveInput {
            endpoints: domovoi_model::typed::ModelServiceEndpoints {
                anthropic: None,
                responses: Some(ModelServiceResponsesEndpoint {
                    url: "http://x".into(),
                }),
            },
            ..Default::default()
        };
        fields.apply(&mut input).unwrap();
        assert_eq!(input.label, "Home");
        assert!(input.endpoints.responses.is_none());
        let anthropic = input.endpoints.anthropic.unwrap();
        assert_eq!(anthropic.url, "http://gpu.local:4000");
        let roles = anthropic.roles.unwrap();
        assert_eq!(
            (roles.main.as_str(), roles.subagent.as_deref()),
            ("qwen3-coder", Some("small"))
        );
        assert_eq!(input.models[0].label, "Qwen Coder");
        assert_eq!(input.models[1].label, "small");
    }

    #[test]
    fn a_missing_key_variable_is_an_error_not_an_empty_key() {
        let fields = Fields {
            label: None,
            claude_url: None,
            codex_url: None,
            models: vec![],
            claude_model: None,
            claude_small_model: None,
            key_stdin: false,
            key_env: Some("DOMOVOI_TEST_SURELY_UNSET_KEY".into()),
        };
        assert!(fields.key().is_err());
    }
}
