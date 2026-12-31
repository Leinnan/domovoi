//! The catalogue of known vendors and self-hosted servers a service can
//! start from (`presets.json`, built in).
//!
//! Adding a vendor is one entry there: its addresses, Claude Code's model
//! roles, its models and whether its balance can be read. A preset only
//! fills a draft; saved services keep what they were saved with.

use domovoi_model::typed::{ModelServicePreset, ModelServicePresetList};
use std::sync::OnceLock;

const PRESETS: &str = include_str!("presets.json");

fn parsed() -> Result<Vec<ModelServicePreset>, String> {
    serde_json::from_str(PRESETS).map_err(|e| format!("presets.json: {e}"))
}

/// Every preset. A catalogue that does not parse is a build defect the tests
/// catch; at run time it lists none rather than failing the server.
pub fn all() -> &'static [ModelServicePreset] {
    static ALL: OnceLock<Vec<ModelServicePreset>> = OnceLock::new();
    ALL.get_or_init(|| {
        parsed().unwrap_or_else(|error| {
            tracing::error!(%error, "the built-in model service presets could not be read");
            Vec::new()
        })
    })
}

pub fn find(id: &str) -> Option<&'static ModelServicePreset> {
    all().iter().find(|p| p.id == id)
}

/// A preset's advice for a vendor error code: what the vendor's words leave
/// out (Z.ai's "no resource package" for a key outside its Coding Plan).
/// Kept beside the preset in `presets.json`, read by the server only.
pub fn hint(preset: &str, code: &str) -> Option<&'static str> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Hints {
        id: String,
        #[serde(default)]
        error_hints: std::collections::BTreeMap<String, String>,
    }
    static HINTS: OnceLock<Vec<Hints>> = OnceLock::new();
    HINTS
        .get_or_init(|| serde_json::from_str(PRESETS).unwrap_or_default())
        .iter()
        .find(|h| h.id == preset)?
        .error_hints
        .get(code)
        .map(String::as_str)
}

pub fn list() -> ModelServicePresetList {
    ModelServicePresetList {
        presets: all().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_services::endpoint::{self, Protocol};
    use domovoi_model::typed::ModelServiceCredentialPolicy;

    #[test]
    fn every_preset_parses_and_is_a_valid_service() {
        let presets = parsed().unwrap();
        let mut ids = std::collections::HashSet::new();
        for preset in &presets {
            assert!(ids.insert(preset.id.as_str()), "{} twice", preset.id);
            assert!(preset.version >= 1, "{}", preset.id);
            assert!(
                !preset.label.is_empty() && !preset.description.is_empty(),
                "{}",
                preset.id
            );
            if let Some(a) = &preset.endpoints.anthropic {
                endpoint::validate(&a.url, Protocol::Anthropic)
                    .unwrap_or_else(|e| panic!("{}: {e}", preset.id));
                if let Some(roles) = &a.roles {
                    for role in [
                        Some(&roles.main),
                        roles.opus.as_ref(),
                        roles.sonnet.as_ref(),
                        roles.haiku.as_ref(),
                        roles.subagent.as_ref(),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        assert!(
                            preset
                                .models
                                .iter()
                                .any(|m| &m.id == role
                                    && m.offered_to(crate::model_services::CLAUDE)),
                            "{}: role model {role} is not one of its Claude Code models",
                            preset.id
                        );
                    }
                }
            }
            if let Some(r) = &preset.endpoints.responses {
                endpoint::validate(&r.url, Protocol::Responses)
                    .unwrap_or_else(|e| panic!("{}: {e}", preset.id));
            }
            for model in &preset.models {
                assert!(
                    model
                        .agents
                        .iter()
                        .flatten()
                        .all(|a| preset.endpoints.serves(a)),
                    "{}: {} is offered to an agent the preset has no address for",
                    preset.id,
                    model.id
                );
            }
            if preset.self_hosted {
                assert_ne!(
                    preset.credential_policy,
                    ModelServiceCredentialPolicy::Required,
                    "{}",
                    preset.id
                );
            }
            if let Some(balance) = &preset.balance {
                assert_eq!(
                    balance, "deepseek",
                    "{}: no reader for this balance",
                    preset.id
                );
            }
            if let Some(usage) = &preset.usage {
                assert_eq!(usage, "zai", "{}: no reader for this usage", preset.id);
            }
        }
        for expected in [
            "deepseek",
            "zai",
            "omlx",
            "local-anthropic",
            "local-responses",
            "custom",
        ] {
            assert!(ids.contains(expected), "{expected}");
        }
        let omlx = find("omlx").unwrap();
        assert!(omlx.self_hosted);
        assert_eq!(
            omlx.credential_policy,
            ModelServiceCredentialPolicy::Optional
        );
        assert_eq!(
            omlx.endpoints.anthropic.as_ref().map(|a| a.url.as_str()),
            Some("http://localhost:8000")
        );
        assert_eq!(
            omlx.endpoints.responses.as_ref().map(|r| r.url.as_str()),
            Some("http://localhost:8000/v1")
        );
    }

    #[test]
    fn error_hints_are_read_per_preset() {
        assert!(hint("zai", "1113").is_some_and(|h| h.contains("Coding Plan")));
        assert!(hint("zai", "9999").is_none());
        assert!(hint("deepseek", "1113").is_none());
        assert!(hint("nope", "1113").is_none());
    }

    #[test]
    fn the_deepseek_preset_keeps_the_mapping_claude_code_work_was_made_with() {
        // Work migrated from the first DeepSeek profile resumes on these roles.
        let deepseek = find("deepseek").unwrap();
        let roles = deepseek
            .endpoints
            .anthropic
            .as_ref()
            .unwrap()
            .roles
            .as_ref()
            .unwrap();
        assert_eq!(roles.main, "deepseek-flash[1m]");
        assert_eq!(roles.haiku.as_deref(), Some("deepseek-flash"));
        assert_eq!(roles.subagent.as_deref(), Some("deepseek-flash"));
    }
}
