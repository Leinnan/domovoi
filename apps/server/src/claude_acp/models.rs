//! Claude models a session offers that this build does not know. Domovoi's
//! list comes with the build; an account can have a newer model before
//! Domovoi does. Whatever a session's model option names by its full id is
//! remembered for that account and offered beside the list. So is a model it
//! names by its family (`opus`) under a version newer than any on the list
//! ("Opus 5.7"). Nothing is ever taken off the list.

use domovoi_model::typed::{ModelCapabilities, ServerProviderModel};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// By instance: each model's id and name.
type Learned = BTreeMap<String, BTreeMap<String, String>>;

static LEARNED: RwLock<Learned> = RwLock::new(Learned::new());
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// As many as are kept for an account.
const LIMIT: usize = 40;

/// Loads what is remembered in `dir`, and remembers there from now on.
pub fn init(dir: &Path) {
    let file = dir.join("claude-models.json");
    if let Some(kept) = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Learned>(&bytes).ok())
    {
        *LEARNED.write().unwrap_or_else(|e| e.into_inner()) = kept;
    }
    let _ = FILE.set(file);
}

/// Remembers the models that a session of `instance` offers in its config
/// options, on Anthropic's own service.
pub fn learn(instance: &str, options: &Value) {
    let bundled = crate::defaults::providers()
        .remove(crate::providers::CLAUDE)
        .map(|defaults| defaults.models)
        .unwrap_or_default();
    let new = unknown(options, &bundled);
    if new.is_empty() {
        return;
    }
    let all = {
        let mut learned = LEARNED.write().unwrap_or_else(|e| e.into_inner());
        let of = learned.entry(instance.to_owned()).or_default();
        let before = of.clone();
        for (id, name) in new {
            if of.len() < LIMIT || of.contains_key(&id) {
                of.insert(id, name);
            }
        }
        if *of == before {
            return;
        }
        serde_json::to_vec(&*learned).unwrap_or_default()
    };
    if let Some(file) = FILE.get()
        && let Err(e) = std::fs::write(file, all)
    {
        tracing::warn!("Claude's new models were not saved: {e}");
    }
    crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
}

/// The models of the model option that `bundled` does not have: each one's
/// full id and name.
fn unknown(options: &Value, bundled: &[ServerProviderModel]) -> Vec<(String, String)> {
    let model = options
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["id"] == "model" && option["type"] == "select");
    model
        .and_then(|option| option["options"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|row| {
            // `[1m]` is a context window, which is an option of its own here.
            let id = row["value"].as_str()?.split('[').next()?;
            let name = row["name"].as_str().unwrap_or_default();
            let name = name.split('[').next().unwrap_or_default().trim();
            if !id.starts_with("claude-") {
                return newer(id, name, bundled);
            }
            let is_id = id.len() <= 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
            if !is_id
                || bundled
                    .iter()
                    .any(|m| m.answers_to(id) || is_dated(id, &m.slug))
            {
                return None;
            }
            let name = if name.is_empty() { id } else { name };
            Some((id.to_owned(), name.chars().take(80).collect()))
        })
        .collect()
}

/// The model a row names by its family alone (value `opus`, name "Opus 5.7"),
/// when it is newer than every one of that family in `bundled`. An older one is
/// what some clouds still run under the short name, and is not added.
fn newer(family: &str, name: &str, bundled: &[ServerProviderModel]) -> Option<(String, String)> {
    let (label, number) = name.split_once(' ')?;
    if !label.eq_ignore_ascii_case(family) {
        return None;
    }
    let found = version(number, '.')?;
    let prefix = format!("claude-{family}-");
    let latest = bundled
        .iter()
        .filter_map(|m| version(m.slug.strip_prefix(&prefix)?, '-'))
        .max()?;
    (found > latest).then(|| {
        let id = format!("{prefix}{}", number.replace('.', "-"));
        (id, format!("Claude {label} {number}"))
    })
}

/// A version written as `5` or `5.6`, with `separator` for the dot.
fn version(text: &str, separator: char) -> Option<(u8, u8)> {
    let number = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse::<u8>().ok())
            .flatten()
    };
    let (major, minor) = text.split_once(separator).unwrap_or((text, "0"));
    Some((number(major)?, number(minor)?))
}

/// Whether `id` is `slug` with the date of a release: `claude-haiku-4-5-20251001`.
fn is_dated(id: &str, slug: &str) -> bool {
    id.strip_prefix(slug)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|date| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()))
}

/// Adds what `instance`'s sessions offered to the models it is listed with.
pub fn add_learned(instance: &str, models: &mut Vec<ServerProviderModel>) {
    let learned = LEARNED.read().unwrap_or_else(|e| e.into_inner());
    for (id, name) in learned.get(instance).into_iter().flatten() {
        if !models.iter().any(|m| m.answers_to(id)) {
            let model = listed(id, name, models);
            models.push(model);
        }
    }
}

/// A model known by its name alone. Its reasoning levels are taken to be
/// those of the newest of its family; a session says so when it takes one
/// it was given for something else.
fn listed(id: &str, name: &str, known: &[ServerProviderModel]) -> ServerProviderModel {
    let family = id.split('-').nth(1).unwrap_or_default();
    let capabilities = known
        .iter()
        .find(|m| m.slug.split('-').nth(1) == Some(family))
        .and_then(|m| m.capabilities.clone())
        .map(|capabilities| ModelCapabilities {
            option_descriptors: capabilities.option_descriptors.map(|all| {
                all.into_iter()
                    .filter(|d| d.id() == Some("effort"))
                    .collect()
            }),
        });
    ServerProviderModel {
        slug: id.to_owned(),
        name: name.to_owned(),
        short_name: None,
        sub_provider: None,
        aliases: None,
        badge: None,
        is_custom: false,
        is_default: None,
        is_legacy: None,
        supports_text_generation: None,
        capabilities,
        model_service: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_model_the_build_does_not_know_is_learned() {
        let bundled = crate::defaults::providers()
            .remove("claudeAgent")
            .unwrap()
            .models;
        let row = |value: &str, name: &str| json!({ "value": value, "name": name });
        let options = json!([
            { "id": "effort", "type": "select", "options": [row("claude-effort", "no model")] },
            { "id": "model", "type": "select", "currentValue": "default", "options": [
                row("default", "Default (recommended)"), row("opus", "Opus"), row("opus[1m]", "Opus (1M)"),
                row("claude-opus-5-5", "Opus 5.5"), row("claude-haiku-4-5-20251001", "Haiku 4.5"),
                row("claude-opus-9[1m]", "Opus 9"), row("claude-opus-9", "Opus 9"), row("claude-novel-1", ""),
                row("claude-../../x", "odd"), row("gpt-9", "another's") ] },
        ]);
        assert_eq!(
            unknown(&options, &bundled),
            [
                ("claude-opus-9".into(), "Opus 9".into()),
                ("claude-opus-9".into(), "Opus 9".into()),
                ("claude-novel-1".to_owned(), "claude-novel-1".to_owned())
            ]
        );
        let opus = listed("claude-opus-9", "Opus 9", &bundled);
        let ids: Vec<&str> = opus.descriptors().iter().filter_map(|d| d.id()).collect();
        assert_eq!(ids, ["effort"]);
        assert!(
            listed("claude-novel-1", "Novel", &bundled)
                .descriptors()
                .is_empty()
        );

        // For the account whose session offered it, once, and the list stays whole.
        learn("models-test", &options);
        learn("models-test", &options);
        let mut models = bundled.clone();
        add_learned("models-test", &mut models);
        add_learned("models-test", &mut models);
        assert_eq!(models.len(), bundled.len() + 2);
        let mut others = bundled.clone();
        add_learned("models-test-2", &mut others);
        assert_eq!(others, bundled);
    }

    #[test]
    fn a_newer_model_is_learned_from_the_row_of_its_family() {
        let bundled = crate::defaults::providers()
            .remove("claudeAgent")
            .unwrap()
            .models;
        let of = |rows: &[(&str, &str)]| {
            let rows: Vec<Value> = rows
                .iter()
                .map(|(value, name)| json!({ "value": value, "name": name }))
                .collect();
            unknown(
                &json!([{ "id": "model", "type": "select", "options": rows }]),
                &bundled,
            )
        };
        // What the pinned adapter lists is all on the list already.
        assert_eq!(
            of(&[
                ("default", "Default (recommended)"),
                ("opus", "Opus 5.6"),
                ("fable", "Fable 5.2"),
                ("sonnet", "Sonnet 5.6"),
                ("haiku", "Haiku 5.5"),
            ]),
            []
        );
        assert_eq!(
            of(&[("opus", "Opus 5.7"), ("fable", "Fable 6")]),
            [
                ("claude-opus-5-7".to_owned(), "Claude Opus 5.7".to_owned()),
                ("claude-fable-6".to_owned(), "Claude Fable 6".to_owned()),
            ]
        );
        // No version, an older one, another family's name, no family at all.
        assert_eq!(
            of(&[
                ("opus", "Opus"),
                ("opus[1m]", "Opus 9 (1M context)"),
                ("sonnet", "Sonnet 4.5"),
                ("haiku", "Sonnet 9"),
                ("default", "Default 9"),
                ("gpt", "Gpt 9"),
            ]),
            []
        );
    }
}
