//! Codex on a model service: the provider definition its worker starts
//! with, what each thread on it is configured with, and the options its
//! models offer in the picker.

use super::{CODEX, Resolved};
use domovoi_model::typed::{ModelSelection, ModelServiceModel, ProviderOptionDescriptor};

/// A Codex worker's configuration for a configured model service.
///
/// Codex takes its provider definition from process configuration. Keeping
/// one worker per service means the provider and environment key apply to
/// every thread that worker runs and to no other service's threads. The key
/// is only in the child environment, never in arguments or a config file.
pub fn launch(service: &Resolved) -> Result<crate::providers::codex::Launch, String> {
    let endpoint = service
        .endpoints
        .responses
        .as_ref()
        .ok_or_else(|| format!("{} has no address for Codex.", service.label))?;
    let credential = service
        .credential
        .as_deref()
        .filter(|v| !v.trim().is_empty());
    let id: String = service
        .id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // The revision is part of the provider id too: Codex itself then refuses
    // to continue a session under a changed address.
    let provider = format!("domovoi_{id}_r{}", service.revision);
    let env_key = format!(
        "DOMOVOI_CODEX_{}",
        crate::util::sha256_hex(format!("{}:{}", service.id, service.revision).as_bytes())
            .to_ascii_uppercase()
    );
    let quoted = |v: &str| serde_json::to_string(v).unwrap_or_else(|_| "\"\"".to_owned());
    let key = |name: &str| format!("model_providers.{provider}.{name}");
    let mut args = Vec::new();
    let mut set = |name: String, value: String| {
        args.push("-c".to_owned());
        args.push(format!("{name}={value}"));
    };
    set("model_provider".into(), quoted(&provider));
    set(key("name"), quoted(&service.label));
    set(key("base_url"), quoted(&endpoint.url));
    // A keyless server (self-hosted) gets no key variable at all.
    if credential.is_some() {
        set(key("env_key"), quoted(&env_key));
    }
    set(key("wire_api"), quoted("responses"));
    set(key("requires_openai_auth"), "false".into());
    Ok(crate::providers::codex::Launch {
        args,
        env: credential
            .map(|key| vec![(env_key, key.to_owned())])
            .unwrap_or_default(),
        custom: true,
    })
}

/// The share of a declared context window at which Codex compacts.
const COMPACT_AT_PERCENT: u64 = 90;

/// Per-thread configuration for a model on a service: the context window
/// the service declares for it, and the compaction point that follows.
/// Empty for the built-in service and for a model with no declared window.
pub fn thread_config(selection: &ModelSelection) -> Vec<(&'static str, u64)> {
    let Some(reference) = selection.model_service.as_ref().filter(|s| !s.is_native()) else {
        return Vec::new();
    };
    let Some(state) = crate::state::STATE.get() else {
        return Vec::new();
    };
    let Ok(service) = super::resolve(&state.paths.userdata, reference, CODEX, &selection.model)
    else {
        return Vec::new();
    };
    window_config(service.models.iter().find(|m| m.id == selection.model))
}

fn window_config(model: Option<&ModelServiceModel>) -> Vec<(&'static str, u64)> {
    match model.and_then(|m| m.context_window).filter(|w| *w >= 1_000) {
        Some(window) => vec![
            ("model_context_window", window),
            (
                "model_auto_compact_token_limit",
                window / 100 * COMPACT_AT_PERCENT,
            ),
        ],
        None => Vec::new(),
    }
}

fn effort_label(id: &str) -> String {
    match id {
        "minimal" => "Minimal".into(),
        "low" => "Low".into(),
        "medium" => "Medium".into(),
        "high" => "High".into(),
        "xhigh" => "Extra High".into(),
        "max" => "Max".into(),
        other => other.to_owned(),
    }
}

/// The options a service model offers Codex: its reasoning levels, with
/// `high` (or the last level) chosen until the user picks another.
pub fn option_descriptors(model: &ModelServiceModel) -> Vec<ProviderOptionDescriptor> {
    let Some(efforts) = model.reasoning_efforts.as_ref().filter(|e| !e.is_empty()) else {
        return Vec::new();
    };
    let default = efforts
        .iter()
        .find(|e| *e == "high")
        .or(efforts.last())
        .cloned();
    let choices = efforts
        .iter()
        .map(|e| crate::providers::choice(e, &effort_label(e), None, Some(e) == default.as_ref()))
        .collect();
    vec![crate::providers::select(
        "reasoningEffort",
        "Reasoning",
        choices,
        default,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_becomes_a_scoped_codex_provider_without_a_key_in_arguments() {
        let mut service = Resolved {
            id: "deep-seek".into(),
            label: "DeepSeek".into(),
            revision: 2,
            generation: 1,
            endpoints: domovoi_model::typed::ModelServiceEndpoints {
                responses: Some(domovoi_model::typed::ModelServiceResponsesEndpoint {
                    url: "https://api.example.test/v1".into(),
                }),
                anthropic: None,
            },
            models: vec![],
            credential: Some("sk-private".into()),
            claude_state_dir: None,
        };
        let launch = launch(&service).unwrap();
        let args = launch.args.join(" ");
        assert!(
            args.contains("model_provider=\"domovoi_deep_seek_r2\""),
            "{args}"
        );
        assert!(
            args.contains("base_url=\"https://api.example.test/v1\""),
            "{args}"
        );
        assert!(args.contains("wire_api=\"responses\""), "{args}");
        assert!(args.contains("requires_openai_auth=false"), "{args}");
        assert!(!args.contains("sk-private"));
        assert!(launch.custom);
        assert_eq!(launch.env.len(), 1);
        assert_eq!(launch.env[0].1, "sk-private");
        assert!(launch.env[0].0.starts_with("DOMOVOI_CODEX_"));

        service.credential = None;
        let keyless = super::launch(&service).unwrap();
        assert!(keyless.env.is_empty());
        assert!(!keyless.args.join(" ").contains("env_key"));
        assert!(
            keyless
                .args
                .join(" ")
                .contains("requires_openai_auth=false")
        );
    }

    #[test]
    fn a_declared_window_sets_codexs_window_and_compaction() {
        let model = ModelServiceModel {
            id: "deepseek-flash".into(),
            context_window: Some(1_048_576),
            ..Default::default()
        };
        assert_eq!(
            window_config(Some(&model)),
            vec![
                ("model_context_window", 1_048_576),
                ("model_auto_compact_token_limit", 943_650),
            ]
        );
        assert!(window_config(Some(&ModelServiceModel::default())).is_empty());
        assert!(window_config(None).is_empty());
    }

    #[test]
    fn reasoning_levels_become_the_pickers_options() {
        let model = ModelServiceModel {
            reasoning_efforts: Some(vec!["low".into(), "high".into(), "max".into()]),
            ..Default::default()
        };
        let descriptors = option_descriptors(&model);
        let ProviderOptionDescriptor::Select(select) = &descriptors[0] else {
            panic!("a select");
        };
        assert_eq!(select.id, "reasoningEffort");
        assert_eq!(select.current_value.as_deref(), Some("high"));
        assert_eq!(select.options.len(), 3);
        assert!(option_descriptors(&ModelServiceModel::default()).is_empty());
    }
}
