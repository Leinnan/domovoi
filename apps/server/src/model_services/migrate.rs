//! The DeepSeek setting of earlier releases becomes a model service.
//!
//! Before services, Claude Code could be pointed at DeepSeek by the
//! `claudeCodeModelProvider` setting, with its key under the server's
//! settings secrets and its Claude Code state in `claude-code/deepseek`. At
//! startup, before settings reach anyone, that becomes the service
//! [`LEGACY_SERVICE`] at revision 1, made from the DeepSeek preset, which
//! sets Claude Code up exactly as the setting did:
//! - the key moves to the service;
//! - a key that passed its check keeps that check;
//! - "DeepSeek by default" becomes the service as Claude Code's default;
//! - the state directory moves to the service's, so its conversations resume.
//!
//! Threads that recorded the old binding run on this service
//! ([`super::claude::service_of`]). The setting and the old secret are then
//! removed. Each step is skipped once done, so a start that fails part way
//! finishes on the next one.

use super::store::{self, CredentialChange, Stored, StoredCheck};
use domovoi_model::typed::{ModelServiceCheck, ModelServiceRef};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The service the DeepSeek setting becomes, and its preset.
pub const LEGACY_SERVICE: &str = "deepseek";
/// The settings key of earlier releases.
const SETTINGS_KEY: &str = "claudeCodeModelProvider";
/// Where those releases kept the key: `secrets/<sha256(owner)>/<field>`.
const SECRET_OWNER: &str = "claudeCodeModelProvider";
const SECRET_FIELD: &str = "deepseekApiKey";

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedSettings {
    #[serde(default)]
    claude_code_model_provider: Option<Legacy>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Legacy {
    #[serde(default)]
    default_provider: Option<String>,
    #[serde(default)]
    deepseek: Option<LegacyDeepSeek>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyDeepSeek {
    /// The redaction marker once stashed; a literal only if a save failed half way.
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    validated_key_sha256: Option<String>,
}

/// The directory that held the setting's secret.
pub fn legacy_secret_dir(userdata: &Path) -> PathBuf {
    userdata
        .join("secrets")
        .join(crate::util::sha256_hex(SECRET_OWNER.as_bytes()))
}

fn legacy_state_dir(userdata: &Path) -> PathBuf {
    userdata.join("claude-code").join("deepseek")
}

fn service_state_dir(userdata: &Path) -> PathBuf {
    userdata
        .join("claude-services")
        .join(LEGACY_SERVICE)
        .join("1")
}

/// Migrates the DeepSeek setting, if the saved settings hold it. Failures
/// are logged and leave the rest for the next start.
pub fn legacy_deepseek(userdata: &Path) {
    let Some(legacy) = std::fs::read_to_string(crate::settings::path(userdata))
        .ok()
        .and_then(|text| serde_json::from_str::<SavedSettings>(&text).ok())
        .and_then(|saved| saved.claude_code_model_provider)
    else {
        return;
    };
    if let Err(error) = migrate(userdata, &legacy) {
        tracing::warn!(%error, "could not move the DeepSeek setting to a model service; will retry at the next start");
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(legacy_secret_dir(userdata))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "could not remove the DeepSeek setting's old key");
    }
    match crate::settings::remove_saved(userdata, SETTINGS_KEY) {
        Ok(_) => {
            tracing::info!("moved the DeepSeek setting to the model service `{LEGACY_SERVICE}`")
        }
        Err(error) => {
            tracing::warn!(%error, "could not remove the DeepSeek setting; will retry at the next start")
        }
    }
}

fn legacy_key(userdata: &Path, deepseek: &LegacyDeepSeek) -> Option<String> {
    let marker = deepseek.api_key.as_deref()?;
    let key = if marker == crate::secrets::REDACTED {
        std::fs::read_to_string(legacy_secret_dir(userdata).join(SECRET_FIELD)).ok()?
    } else {
        marker.to_owned()
    };
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

fn migrate(userdata: &Path, legacy: &Legacy) -> Result<(), String> {
    let deepseek = legacy.deepseek.as_ref();
    let key = deepseek.and_then(|deepseek| legacy_key(userdata, deepseek));
    let by_default = legacy.default_provider.as_deref() == Some(LEGACY_SERVICE);
    if key.is_none() && !by_default {
        // Nothing was set up: only the setting is left to remove.
        return Ok(());
    }
    let preset = super::presets::find(LEGACY_SERVICE)
        .ok_or("the DeepSeek preset is missing from this build")?;
    let registry = store::at(userdata);
    let exists = registry
        .snapshot()?
        .file
        .services
        .iter()
        .any(|service| service.id == LEGACY_SERVICE);
    // Its conversations' state moves with it, unless a service already uses that place.
    let state_dir = if exists {
        None
    } else {
        move_state_dir(userdata)
    };
    registry.update(|file, before| {
        let mut credentials = Vec::new();
        if !file
            .services
            .iter()
            .any(|service| service.id == LEGACY_SERVICE)
        {
            let mut service = Stored {
                id: LEGACY_SERVICE.to_owned(),
                label: preset.label.clone(),
                preset_id: Some(preset.id.clone()),
                preset_version: Some(preset.version),
                revision: 1,
                endpoints: preset.endpoints.clone(),
                models: preset.models.clone(),
                credential_policy: preset.credential_policy,
                checks: Default::default(),
                claude_state_dir: state_dir.clone(),
            };
            if let Some(key) = &key {
                let fingerprint = store::fingerprint(Some(key));
                if deepseek.and_then(|d| d.validated_key_sha256.as_deref())
                    == Some(fingerprint.as_str())
                {
                    service.checks.insert(
                        super::CLAUDE.to_owned(),
                        StoredCheck {
                            check: ModelServiceCheck {
                                ok: true,
                                at: crate::time_fmt::iso_now(),
                                message: "Checked before DeepSeek became a model service."
                                    .to_owned(),
                            },
                            revision: 1,
                            credential: fingerprint,
                        },
                    );
                }
            }
            file.services.push(service);
        }
        // A key set on the service since is the one to keep.
        if let Some(key) = &key
            && before.credential(LEGACY_SERVICE).is_none()
        {
            credentials.push(CredentialChange::Set(
                LEGACY_SERVICE.to_owned(),
                key.clone(),
            ));
        }
        if by_default && file.defaults.claude_agent.is_none() {
            let revision = file
                .services
                .iter()
                .find(|service| service.id == LEGACY_SERVICE)
                .map_or(1, |service| service.revision);
            file.defaults.claude_agent = Some(ModelServiceRef::new(LEGACY_SERVICE, revision));
        }
        Ok(((), credentials))
    })
}

/// Moves `claude-code/deepseek` to the service's state directory. `Some`
/// names the old place when it could not be moved: the service keeps using it.
fn move_state_dir(userdata: &Path) -> Option<PathBuf> {
    let old = legacy_state_dir(userdata);
    let new = service_state_dir(userdata);
    if !old.exists() || new.exists() {
        return None;
    }
    let moved = new
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(&old, &new));
    match moved {
        Ok(()) => None,
        Err(error) => {
            tracing::warn!(%error, "could not move DeepSeek's Claude Code state; it stays where it is");
            Some(old)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-migrate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).expect("temp home");
        dir
    }

    fn legacy_home(validated: bool) -> PathBuf {
        let userdata = home();
        let fingerprint = store::fingerprint(Some("sk-legacy"));
        let settings = format!(
            r#"{{"claudeCodeModelProvider":{{"defaultProvider":"deepseek","revision":3,"deepseek":{{"apiKey":"{}","profile":"flash"{}}}}},"enableAssistantStreaming":true}}"#,
            crate::secrets::REDACTED,
            if validated {
                format!(r#","validatedKeySha256":"{fingerprint}""#)
            } else {
                String::new()
            }
        );
        std::fs::write(crate::settings::path(&userdata), settings).expect("settings");
        let secret = legacy_secret_dir(&userdata);
        std::fs::create_dir_all(&secret).expect("secret dir");
        std::fs::write(secret.join(SECRET_FIELD), " sk-legacy\n").expect("secret");
        let state = legacy_state_dir(&userdata).join("projects");
        std::fs::create_dir_all(&state).expect("state");
        std::fs::write(state.join("session.jsonl"), "{}").expect("session");
        userdata
    }

    #[test]
    fn the_deepseek_setting_becomes_a_service_with_its_key_check_default_and_state() {
        let userdata = legacy_home(true);
        legacy_deepseek(&userdata);

        let snapshot = store::at(&userdata).snapshot().expect("services");
        let service = snapshot
            .file
            .services
            .iter()
            .find(|s| s.id == LEGACY_SERVICE)
            .expect("the service");
        assert_eq!(service.revision, 1);
        assert_eq!(service.preset_id.as_deref(), Some("deepseek"));
        assert_eq!(snapshot.credential(LEGACY_SERVICE), Some("sk-legacy"));
        assert!(service.checks[super::super::CLAUDE].check.ok);
        assert_eq!(
            snapshot.file.defaults.claude_agent,
            Some(ModelServiceRef::new(LEGACY_SERVICE, 1))
        );
        assert!(service.claude_state_dir.is_none());
        assert!(
            service_state_dir(&userdata)
                .join("projects/session.jsonl")
                .exists()
        );
        assert!(!legacy_state_dir(&userdata).exists());

        // The setting and its secret are gone; everything else is kept.
        let saved = std::fs::read_to_string(crate::settings::path(&userdata)).expect("settings");
        assert!(!saved.contains(SETTINGS_KEY) && saved.contains("enableAssistantStreaming"));
        assert!(!legacy_secret_dir(&userdata).exists());

        // A legacy thread resolves to the same destination it ran on.
        let resolved = super::super::resolve_definition(
            &userdata,
            &ModelServiceRef::new(LEGACY_SERVICE, 1),
            super::super::CLAUDE,
        )
        .expect("resolves");
        let mut env = Vec::new();
        let mut remove = Vec::new();
        super::super::claude::apply(&userdata, &resolved, &mut env, &mut remove).expect("env");
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(
            get("ANTHROPIC_BASE_URL"),
            Some("https://api.deepseek.com/anthropic")
        );
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("sk-legacy"));
        assert_eq!(get("ANTHROPIC_MODEL"), Some("deepseek-flash[1m]"));
        assert_eq!(get("ANTHROPIC_DEFAULT_HAIKU_MODEL"), Some("deepseek-flash"));
        assert_eq!(
            get("CLAUDE_CONFIG_DIR").map(PathBuf::from),
            Some(service_state_dir(&userdata))
        );

        // A second start changes nothing.
        let before = std::fs::read_to_string(userdata.join(store::FILE)).expect("file");
        legacy_deepseek(&userdata);
        assert_eq!(
            std::fs::read_to_string(userdata.join(store::FILE)).expect("file"),
            before
        );
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn a_key_that_never_passed_is_moved_without_a_check() {
        let userdata = legacy_home(false);
        legacy_deepseek(&userdata);
        let snapshot = store::at(&userdata).snapshot().expect("services");
        let service = &snapshot.file.services[0];
        assert!(service.checks.is_empty());
        assert_eq!(snapshot.credential(LEGACY_SERVICE), Some("sk-legacy"));
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn a_setting_with_nothing_set_up_is_only_removed() {
        let userdata = home();
        std::fs::write(
            crate::settings::path(&userdata),
            r#"{"claudeCodeModelProvider":{"defaultProvider":"anthropic"}}"#,
        )
        .expect("settings");
        legacy_deepseek(&userdata);
        assert!(
            store::at(&userdata)
                .snapshot()
                .expect("services")
                .file
                .services
                .is_empty()
        );
        let saved = std::fs::read_to_string(crate::settings::path(&userdata)).expect("settings");
        assert!(!saved.contains(SETTINGS_KEY));
        let _ = std::fs::remove_dir_all(&userdata);
    }

    #[test]
    fn a_service_already_named_deepseek_keeps_its_key() {
        let userdata = legacy_home(true);
        store::at(&userdata)
            .update(|file, _| {
                let preset = super::super::presets::find(LEGACY_SERVICE).expect("preset");
                file.services.push(Stored {
                    id: LEGACY_SERVICE.to_owned(),
                    label: "Mine".to_owned(),
                    preset_id: None,
                    preset_version: None,
                    revision: 2,
                    endpoints: preset.endpoints.clone(),
                    models: preset.models.clone(),
                    credential_policy: preset.credential_policy,
                    checks: Default::default(),
                    claude_state_dir: None,
                });
                Ok((
                    (),
                    vec![CredentialChange::Set(
                        LEGACY_SERVICE.to_owned(),
                        "sk-new".to_owned(),
                    )],
                ))
            })
            .expect("saved");
        legacy_deepseek(&userdata);
        let snapshot = store::at(&userdata).snapshot().expect("services");
        assert_eq!(snapshot.file.services.len(), 1);
        assert_eq!(snapshot.file.services[0].label, "Mine");
        assert_eq!(snapshot.credential(LEGACY_SERVICE), Some("sk-new"));
        assert_eq!(
            snapshot.file.defaults.claude_agent,
            Some(ModelServiceRef::new(LEGACY_SERVICE, 2))
        );
        // Its state stays apart from the service's own revisions.
        assert!(legacy_state_dir(&userdata).exists());
        let _ = std::fs::remove_dir_all(&userdata);
    }
}
