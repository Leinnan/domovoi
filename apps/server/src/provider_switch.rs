//! Whether a provider instance is on, and whether the sessions of its
//! terminal CLI are imported.
//!
//! - `providerInstances.<id>.enabled` (or the older `config.enabled`) turns
//!   an instance off everywhere: its CLI is not looked at, no turn runs on
//!   it, its sessions are not imported and its usage logs are not read.
//! - `providerInstances.<id>.importSessions: false` stops only the import of
//!   sessions made in the terminal; the instance still runs turns.
//! - `--disable-provider <id>` and `DOMOVOI_DISABLED_PROVIDERS` turn
//!   instances off for one run of the server, whatever the settings say.
//!
//! An entry is read whether or not it names a `driver`, so
//! `{ "pi": { "enabled": false } }` is enough for a built-in instance.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{OnceLock, RwLock};

use crate::agent_sessions::lenient;
use serde::Deserialize;

/// Why an instance is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// The settings turn it off, or its driver is off until settings turn it on.
    Settings,
    /// `--disable-provider` or `DOMOVOI_DISABLED_PROVIDERS`.
    StartUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    pub off: Option<Off>,
    /// Always false for an instance that is off.
    pub import_sessions: bool,
}

impl Switch {
    pub fn on(&self) -> bool {
        self.off.is_none()
    }

    /// What an off instance shows in place of its status.
    pub fn message(&self, label: &str) -> Option<String> {
        match self.off? {
            Off::Settings => Some(format!("{label} is disabled in Domovoi's settings.")),
            Off::StartUp => Some(format!(
                "{label} was turned off when the Domovoi server was started (--disable-provider or DOMOVOI_DISABLED_PROVIDERS)."
            )),
        }
    }
}

/// The rule shared by every driver. Grok, Kiro and fx are off until settings
/// turn them on, and either switch turns them off; for the others the
/// instance's own switch wins over its config's, and none means on.
pub fn enabled(driver: &str, instance: Option<bool>, config: Option<bool>) -> bool {
    if crate::acp_cli::Kind::from_driver(driver).is_some() {
        return cli_agent_enabled(instance, config);
    }
    instance.or(config).unwrap_or(true)
}

/// Grok, Kiro and fx (`crate::acp_cli`).
pub fn cli_agent_enabled(instance: Option<bool>, config: Option<bool>) -> bool {
    match (instance, config) {
        (Some(false), _) | (_, Some(false)) => false,
        (Some(on), _) | (None, Some(on)) => on,
        (None, None) => false,
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    driver: Option<String>,
    enabled: Option<bool>,
    config_enabled: Option<bool>,
    import_sessions: Option<bool>,
}

/// The switches the settings hold.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Switches(BTreeMap<String, Entry>);

/// What is read of the settings: each part by itself, so that a value of
/// another type than its setting's is one setting not set, not a file
/// without switches.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    #[serde(default, deserialize_with = "lenient")]
    provider_instances: Option<BTreeMap<String, Held>>,
}

/// An entry of `providerInstances`; `None` for one that is no object.
#[derive(Deserialize)]
#[serde(transparent)]
struct Held(#[serde(deserialize_with = "lenient")] Option<HeldInstance>);

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeldInstance {
    #[serde(default, deserialize_with = "lenient")]
    driver: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    import_sessions: Option<bool>,
    #[serde(default, deserialize_with = "lenient")]
    config: Option<HeldConfig>,
}

#[derive(Default, Deserialize)]
struct HeldConfig {
    #[serde(default, deserialize_with = "lenient")]
    enabled: Option<bool>,
}

impl Switches {
    pub fn from_settings(settings: &crate::settings::Settings) -> Switches {
        let view: View = settings.view().unwrap_or_default();
        let entries = view
            .provider_instances
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(id, held)| {
                let held = held.0?;
                Some((
                    id,
                    Entry {
                        driver: held.driver,
                        enabled: held.enabled,
                        config_enabled: held.config.and_then(|c| c.enabled),
                        import_sessions: held.import_sessions,
                    },
                ))
            });
        Switches(entries.collect())
    }

    /// The instance's switch, the start-up list included. An instance the
    /// settings do not name runs the driver its id names.
    pub fn of(&self, id: &str) -> Switch {
        let entry = self.0.get(id).cloned().unwrap_or_default();
        let off = if start_up().contains(id) {
            Some(Off::StartUp)
        } else if enabled(
            entry.driver.as_deref().unwrap_or(id),
            entry.enabled,
            entry.config_enabled,
        ) {
            None
        } else {
            Some(Off::Settings)
        };
        Switch {
            off,
            import_sessions: off.is_none() && entry.import_sessions.unwrap_or(true),
        }
    }
}

/// What an instance is called where it is refused: its name in settings,
/// else its driver's.
pub fn label(id: &str) -> String {
    let configured = crate::providers::instance(id);
    if let Some(name) = configured
        .as_ref()
        .and_then(|c| c.display_name.clone())
        .filter(|n| !n.trim().is_empty())
    {
        return name;
    }
    let driver = configured.map_or_else(|| id.to_owned(), |c| c.driver.as_str().to_owned());
    match driver.as_str() {
        "codex" => "Codex".into(),
        "claudeAgent" => "Claude".into(),
        "opencode" => "OpenCode".into(),
        "pi" => "Pi".into(),
        "antigravity" => "Antigravity".into(),
        other => crate::acp_cli::Kind::from_driver(other)
            .map_or_else(|| id.to_owned(), |kind| kind.label().to_owned()),
    }
}

/// The instances every server has, whatever its settings hold: each runs the
/// driver of the same name.
pub fn built_in() -> impl Iterator<Item = &'static str> {
    ["codex", "claudeAgent", "opencode", "pi", "antigravity"]
        .into_iter()
        .chain(
            crate::acp_cli::Kind::ALL
                .into_iter()
                .map(crate::acp_cli::Kind::driver),
        )
}

/// The built-in instances and those the settings hold.
pub fn known_ids(settings: &crate::settings::Settings) -> BTreeSet<String> {
    built_in()
        .map(str::to_owned)
        .chain(Switches::from_settings(settings).0.into_keys())
        .collect()
}

/// What someone who named an instance that does not exist is told.
pub fn unknown(id: &str, known: &BTreeSet<String>) -> String {
    format!(
        "No provider is called {id}. The providers here: {}.",
        known
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Whether the sessions of the instance's terminal CLI are imported at all
/// (`crate::agent_sessions`).
pub fn has_session_import(id: &str) -> bool {
    matches!(id, "claudeAgent" | "codex" | "opencode" | "pi")
        // Another account of Claude Code's, with sessions of its own.
        || crate::providers::instance(id).is_some_and(|c| c.driver.as_str() == "claudeAgent")
}

/// A provider instance as `domovoi-server providers list` shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub driver: String,
    pub name: String,
    pub enabled: bool,
    /// Absent for a provider whose terminal sessions are never imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_sessions: Option<bool>,
    /// What the running server last made of it (`ready`, `warning`,
    /// `error`, `disabled`, or `checking` right after it is turned on);
    /// absent when no server runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// What turned it off: `settings`, `start-up` or `policy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Every instance of the settings, with what a running server reports of
/// each (`statuses`; an instance it does not list is left out, as an
/// uninstalled OpenCode is). Without statuses, the built-in instances and
/// those the settings hold.
pub fn rows(
    settings: &crate::settings::Settings,
    statuses: Option<&[domovoi_model::typed::ServerProvider]>,
) -> Vec<Row> {
    use domovoi_model::typed::{ServerProviderAvailability, ServerProviderState};
    let switches = Switches::from_settings(settings);
    let policy = crate::policy::current();
    let row = |id: &str,
               driver: String,
               name: String,
               status: Option<&domovoi_model::typed::ServerProvider>| {
        let switch = switches.of(id);
        let refused = policy.disallowed_driver_reason(&driver);
        let off_by = match switch.off {
            Some(Off::StartUp) => Some("start-up"),
            Some(Off::Settings) => Some("settings"),
            None if refused.is_some() => Some("policy"),
            None => None,
        };
        let message = switch
            .message(&name)
            .or(refused)
            .or_else(|| status.and_then(|p| p.message.clone()));
        let status = status.map(|p| match (off_by, &p.status) {
            (Some(_), _) => "disabled".to_owned(),
            // Turned on a moment ago: its CLI is being looked at.
            (None, ServerProviderState::Disabled)
                if p.availability != Some(ServerProviderAvailability::Unavailable) =>
            {
                "checking".to_owned()
            }
            (None, state) => state.as_str().to_owned(),
        });
        Row {
            id: id.to_owned(),
            driver,
            name,
            enabled: off_by.is_none(),
            import_sessions: has_session_import(id)
                .then_some(off_by.is_none() && switch.import_sessions),
            status,
            off_by: off_by.map(str::to_owned),
            message,
        }
    };
    match statuses {
        Some(statuses) => statuses
            .iter()
            .map(|p| {
                row(
                    p.instance_id.as_str(),
                    p.driver.as_str().to_owned(),
                    p.display_name
                        .clone()
                        .unwrap_or_else(|| label(p.instance_id.as_str())),
                    Some(p),
                )
            })
            .collect(),
        None => known_ids(settings)
            .iter()
            .map(|id| {
                row(
                    id,
                    switches
                        .0
                        .get(id)
                        .and_then(|e| e.driver.clone())
                        .unwrap_or_else(|| id.clone()),
                    label(id),
                    None,
                )
            })
            .collect(),
    }
}

static CURRENT: RwLock<Option<Switches>> = RwLock::new(None);
static START_UP: OnceLock<BTreeSet<String>> = OnceLock::new();

fn start_up() -> &'static BTreeSet<String> {
    static NONE: BTreeSet<String> = BTreeSet::new();
    START_UP.get().unwrap_or(&NONE)
}

/// The instances turned off for this run. Set once, before anything asks.
pub fn set_start_up(ids: BTreeSet<String>) {
    let _ = START_UP.set(ids);
}

/// Says in the log which ids of the start-up list name no provider: a
/// misspelt one turns nothing off.
pub fn warn_of_unknown_start_up(settings: &crate::settings::Settings) {
    let known = known_ids(settings);
    for id in start_up().difference(&known) {
        tracing::warn!(
            "{} --disable-provider and DOMOVOI_DISABLED_PROVIDERS turn off the providers they name.",
            unknown(id, &known)
        );
    }
}

/// The ids of a `--disable-provider` list and of `DOMOVOI_DISABLED_PROVIDERS`
/// (commas or spaces between ids).
pub fn start_up_ids(flags: &[String], variable: Option<&str>) -> BTreeSet<String> {
    flags
        .iter()
        .map(String::as_str)
        .chain(variable)
        .flat_map(|list| list.split([',', ' ']))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Remembers the switches of settings as loaded or saved.
pub fn remember_settings(settings: &crate::settings::Settings) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(Switches::from_settings(settings));
}

/// The switches as last remembered.
pub fn current() -> Switches {
    CURRENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// The switch of an instance as the settings last stood.
pub fn of(id: &str) -> Switch {
    current().of(id)
}

/// The instances whose switch differs between two settings.
pub fn changed(before: &Switches, after: &Switches) -> Vec<String> {
    let ids: BTreeSet<&String> = before.0.keys().chain(after.0.keys()).collect();
    ids.into_iter()
        .filter(|id| before.of(id) != after.of(id))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn switches(settings: serde_json::Value) -> Switches {
        Switches::from_settings(&crate::settings::Settings::from_document(
            settings.as_object().cloned().unwrap_or_default(),
        ))
    }

    #[test]
    fn an_instance_is_on_unless_settings_turn_it_off() {
        let none = switches(json!({}));
        for id in [
            "codex",
            "claudeAgent",
            "opencode",
            "pi",
            "antigravity",
            "anAcpAgent",
        ] {
            assert_eq!(
                none.of(id),
                Switch {
                    off: None,
                    import_sessions: true
                },
                "{id}"
            );
        }
        // No driver named: the entry is read all the same.
        let set = switches(json!({ "providerInstances": {
            "pi": { "enabled": false },
            "codex": { "config": { "enabled": false } },
            "claudeAgent": { "enabled": true, "config": { "enabled": false } },
            "opencode": { "driver": "opencode", "enabled": false, "importSessions": true },
        } }));
        assert_eq!(
            set.of("pi"),
            Switch {
                off: Some(Off::Settings),
                import_sessions: false
            }
        );
        assert_eq!(set.of("codex").off, Some(Off::Settings));
        assert_eq!(
            set.of("claudeAgent").off,
            None,
            "the instance's own switch wins over its config's"
        );
        assert_eq!(
            set.of("opencode"),
            Switch {
                off: Some(Off::Settings),
                import_sessions: false
            },
            "an instance that is off imports nothing"
        );
    }

    #[test]
    fn the_cli_agents_are_off_until_settings_turn_them_on() {
        let none = switches(json!({}));
        for id in ["grok", "kiro", "fx"] {
            assert_eq!(none.of(id).off, Some(Off::Settings), "{id}");
        }
        let set = switches(json!({ "providerInstances": {
            "grok": { "driver": "grok", "enabled": true },
            "kiro": { "driver": "kiro", "enabled": true, "config": { "enabled": false } },
            "work": { "driver": "fx", "config": { "enabled": true } },
            "other": { "driver": "fx" },
        } }));
        assert!(set.of("grok").on() && set.of("work").on());
        assert!(!set.of("kiro").on(), "either off is off");
        assert!(
            !set.of("other").on(),
            "an added instance follows its driver's default"
        );
    }

    #[test]
    fn import_has_its_own_switch() {
        let set = switches(json!({ "providerInstances": {
            "claudeAgent": { "importSessions": false },
            "codex": { "importSessions": "no" },
        } }));
        assert_eq!(
            set.of("claudeAgent"),
            Switch {
                off: None,
                import_sessions: false
            }
        );
        assert_eq!(
            set.of("codex"),
            Switch {
                off: None,
                import_sessions: true
            },
            "a value of another type is no value"
        );
        // Settings that are no object hold no switches.
        for odd in [
            json!(null),
            json!({ "providerInstances": 7 }),
            json!({ "providerInstances": { "codex": "off" } }),
        ] {
            assert_eq!(switches(odd.clone()), Switches::default(), "{odd}");
        }
    }

    #[test]
    fn switches_that_differ_are_named() {
        let before = switches(
            json!({ "providerInstances": { "pi": { "enabled": false }, "codex": { "importSessions": false } } }),
        );
        let after = switches(
            json!({ "providerInstances": { "pi": { "enabled": true }, "codex": { "importSessions": false }, "opencode": { "enabled": false } } }),
        );
        assert_eq!(changed(&before, &after), ["opencode", "pi"]);
        assert!(changed(&after, &after).is_empty());
    }

    #[test]
    fn the_rows_of_stored_settings_say_what_turned_a_provider_off() {
        let settings = crate::settings::Settings::from_document(
            json!({ "providerInstances": {
                "pi": { "enabled": false },
                "codex": { "importSessions": false },
                "work": { "driver": "antigravity", "displayName": "Work" },
            } })
            .as_object()
            .cloned()
            .unwrap(),
        );
        let rows = rows(&settings, None);
        let row = |id: &str| {
            rows.iter()
                .find(|row| row.id == id)
                .unwrap_or_else(|| panic!("{id} is listed"))
        };
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            [
                "antigravity",
                "claudeAgent",
                "codex",
                "fx",
                "grok",
                "kiro",
                "opencode",
                "pi",
                "work"
            ]
        );
        assert_eq!(
            (
                row("pi").enabled,
                row("pi").import_sessions,
                row("pi").off_by.as_deref()
            ),
            (false, Some(false), Some("settings"))
        );
        assert_eq!(
            row("pi").message.as_deref(),
            Some("Pi is disabled in Domovoi's settings.")
        );
        assert_eq!(
            (
                row("codex").enabled,
                row("codex").import_sessions,
                row("codex").off_by.as_deref()
            ),
            (true, Some(false), None)
        );
        assert_eq!(
            (
                row("claudeAgent").enabled,
                row("claudeAgent").import_sessions
            ),
            (true, Some(true))
        );
        assert_eq!(
            (row("opencode").enabled, row("opencode").import_sessions),
            (true, Some(true))
        );
        assert_eq!(
            (row("grok").enabled, row("grok").off_by.as_deref()),
            (false, Some("settings")),
            "off until settings turn it on"
        );
        assert_eq!(
            (row("work").driver.as_str(), row("work").status.as_deref()),
            ("antigravity", None),
            "no server, no status"
        );
        assert_eq!(
            unknown("pie", &known_ids(&settings)),
            "No provider is called pie. The providers here: antigravity, claudeAgent, codex, fx, grok, kiro, opencode, pi, work."
        );
    }

    #[test]
    fn a_switch_is_written_into_the_instance_it_belongs_to() {
        let settings = crate::settings::Settings::from_document(
            json!({ "providerInstances": {
                "codex": { "driver": "codex", "config": { "homePath": "~/work-codex" }, "another": 1 },
                "kiro": { "driver": "kiro", "enabled": false, "config": { "enabled": false } },
            } })
            .as_object()
            .cloned()
            .unwrap(),
        );
        let next = settings
            .with_provider_switch("codex", Some(false), None)
            .with_provider_switch("pi", None, Some(false))
            .with_provider_switch("kiro", Some(true), None);
        let document = next.document();
        assert_eq!(
            document["providerInstances"]["codex"],
            json!({ "driver": "codex", "enabled": false, "config": { "homePath": "~/work-codex" }, "another": 1 }),
            "the rest of the instance stays"
        );
        assert_eq!(
            document["providerInstances"]["pi"],
            json!({ "driver": "pi", "importSessions": false }),
            "a built-in instance is written with its driver"
        );
        let switches = Switches::from_settings(&next);
        assert_eq!(switches.of("codex").off, Some(Off::Settings));
        assert_eq!(
            switches.of("pi"),
            Switch {
                off: None,
                import_sessions: false
            }
        );
        assert!(
            switches.of("kiro").on(),
            "turning it on also lifts the older switch in its config"
        );
    }

    #[test]
    fn the_start_up_list_takes_commas_and_spaces() {
        let ids = start_up_ids(
            &["pi, opencode".to_owned(), "codex".to_owned()],
            Some(" grok  pi,"),
        );
        assert_eq!(
            ids.into_iter().collect::<Vec<_>>(),
            ["codex", "grok", "opencode", "pi"]
        );
        assert!(start_up_ids(&[], None).is_empty());
        assert_eq!(
            Switch {
                off: Some(Off::StartUp),
                import_sessions: false
            }
            .message("Pi")
            .as_deref(),
            Some(
                "Pi was turned off when the Domovoi server was started (--disable-provider or DOMOVOI_DISABLED_PROVIDERS)."
            )
        );
        assert_eq!(
            Switch {
                off: None,
                import_sessions: true
            }
            .message("Pi"),
            None
        );
    }
}
