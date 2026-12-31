//! What this device is notified of, and how loudly: kept on the device, the
//! same for every server. The core filters its own notifications with it and
//! tells a server that pushes to this device (UnifiedPush), which then sends
//! only what is wanted. The iPhone keeps its own, which its notification
//! extension and Focus filter read without the core (`SyncPushPreferences`).

use crate::environments::store;
use crate::model::Model;
use crate::store::StoreOperation;
use crate::update::Cmd;
use crate::view::{NotificationChoiceView, NotificationSettingsView, NotificationThreadView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{AlertMode, DevicePushPrefs};
use serde::{Deserialize, Serialize};

pub const KEY_NOTIFICATION_PREFS: &str = "notificationPrefs";

/// Turns shorter than this many seconds can finish without a notification.
const MIN_TURN_CHOICES: [(u32, &str); 4] = [
    (0, "Never"),
    (15, "15 seconds"),
    (30, "30 seconds"),
    (60, "1 minute"),
];

/// How loud a kind of news can be, loudest first.
const MODES: [(AlertMode, &str, &str); 4] = [
    (AlertMode::TimeSensitive, "timeSensitive", "Urgent"),
    (AlertMode::Active, "active", "Standard"),
    (AlertMode::Passive, "passive", "Quiet"),
    (AlertMode::Off, "off", "Off"),
];

/// This device's preferences. Until the user changes something everything
/// notifies, as it did before there was a choice.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NotificationPrefs(DevicePushPrefs);

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self(DevicePushPrefs {
            completions: AlertMode::Active,
            min_completion_secs: 0,
            pull_requests: AlertMode::Active,
            ..DevicePushPrefs::default()
        })
    }
}

impl std::ops::Deref for NotificationPrefs {
    type Target = DevicePushPrefs;
    fn deref(&self) -> &DevicePushPrefs {
        &self.0
    }
}

impl std::ops::DerefMut for NotificationPrefs {
    fn deref_mut(&mut self) -> &mut DevicePushPrefs {
        &mut self.0
    }
}

/// The kinds of news, by the key `SetNotificationPreference` names them with.
fn kinds(prefs: &mut DevicePushPrefs) -> [(&'static str, &'static str, &mut AlertMode); 7] {
    [
        ("approvals", "Approvals", &mut prefs.approvals),
        ("questions", "Questions", &mut prefs.questions),
        ("secrets", "Secret requests", &mut prefs.secrets),
        ("planReady", "Plan ready", &mut prefs.plan_ready),
        ("failures", "Failures", &mut prefs.failures),
        ("completions", "Finished turns", &mut prefs.completions),
        ("pullRequests", "Pull requests", &mut prefs.pull_requests),
    ]
}

/// Changes one preference. `None` when the key or the value is not known.
fn change(prefs: &mut DevicePushPrefs, key: &str, value: &str) -> Option<()> {
    match key {
        "minTurnSecs" => prefs.min_completion_secs = value.parse().ok()?,
        // Unix ms; 0 ends the pause.
        "pausedUntilMs" => {
            let until: i64 = value.parse().ok()?;
            prefs.paused_until_ms = (until > 0).then_some(until);
        }
        _ => {
            let (mode, ..) = MODES.into_iter().find(|(_, name, _)| *name == value)?;
            let (.., held) = kinds(prefs).into_iter().find(|(kind, ..)| *kind == key)?;
            *held = mode;
        }
    }
    Some(())
}

pub fn set(model: &mut Model, key: &str, value: &str) -> Cmd {
    match change(&mut model.notification_prefs, key, value) {
        Some(()) => save(model),
        None => Command::done(),
    }
}

pub fn mute_thread(model: &mut Model, thread_id: String, muted: bool) -> Cmd {
    let threads = &mut model.notification_prefs.muted_threads;
    threads.retain(|held| *held != thread_id);
    if muted {
        threads.push(thread_id);
    }
    save(model)
}

fn save(model: &Model) -> Cmd {
    let value = serde_json::to_string(&model.notification_prefs).expect("plain data serializes");
    store(StoreOperation::Save {
        key: KEY_NOTIFICATION_PREFS.into(),
        value,
    })
    .and(crate::environments::sync_push_prefs(model))
    .and(render())
}

pub fn loaded(model: &mut Model, value: Option<String>) -> Cmd {
    // Preferences saved by another version that do not read keep the initial ones.
    if let Some(prefs) = value.and_then(|v| serde_json::from_str(&v).ok()) {
        model.notification_prefs = prefs;
    }
    crate::environments::sync_push_prefs(model).and(render())
}

pub fn is_muted(model: &Model, thread_id: &str) -> bool {
    model
        .notification_prefs
        .muted_threads
        .iter()
        .any(|held| held == thread_id)
}

pub fn view(model: &Model) -> NotificationSettingsView {
    let choice = |key: &str, label: &str, value: &str| NotificationChoiceView {
        key: key.into(),
        label: label.into(),
        value: value.into(),
    };
    let mut prefs = model.notification_prefs.clone();
    let name = |mode: AlertMode| {
        MODES
            .into_iter()
            .find(|(held, ..)| *held == mode)
            .map_or("", |(_, name, _)| name)
    };
    NotificationSettingsView {
        paused_until_ms: prefs
            .paused_until_ms
            .filter(|until| *until > model.shown_ms)
            .unwrap_or(0),
        min_turn_secs: prefs.min_completion_secs,
        min_turn_choices: MIN_TURN_CHOICES
            .into_iter()
            .map(|(secs, label)| choice("minTurnSecs", label, &secs.to_string()))
            .collect(),
        modes: MODES
            .into_iter()
            .map(|(_, name, label)| choice("", label, name))
            .collect(),
        // A thread of another server is not in this one's list: its id has to do.
        muted_threads: prefs
            .muted_threads
            .iter()
            .map(|id| NotificationThreadView {
                id: id.clone(),
                title: model
                    .thread_shell(id)
                    .map(|shell| shell.title.clone())
                    .unwrap_or_else(|| "A thread on another server".into()),
            })
            .collect(),
        kinds: kinds(&mut prefs)
            .into_iter()
            .map(|(key, label, mode)| choice(key, label, name(*mode)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preference_is_changed_by_its_key_and_shown() {
        let mut model = Model::default();
        let start = view(&model);
        assert!(
            start
                .kinds
                .iter()
                .all(|kind| !matches!(kind.value.as_str(), "off" | "passive"))
        );
        assert_eq!(start.min_turn_secs, 0);
        let _ = set(&mut model, "failures", "off");
        let _ = set(&mut model, "minTurnSecs", "30");
        let _ = set(&mut model, "failures", "loudest");
        let _ = set(&mut model, "nothing", "off");
        let _ = mute_thread(&mut model, "t1".into(), true);
        let _ = mute_thread(&mut model, "t1".into(), true);
        let shown = view(&model);
        let failures = shown.kinds.iter().find(|kind| kind.key == "failures");
        assert_eq!(failures.map(|kind| kind.value.as_str()), Some("off"));
        assert_eq!(shown.min_turn_secs, 30);
        assert_eq!(shown.muted_threads.len(), 1);
        assert!(is_muted(&model, "t1"));
        let saved = serde_json::to_string(&model.notification_prefs).expect("saved");
        let _ = mute_thread(&mut model, "t1".into(), false);
        assert!(!is_muted(&model, "t1"));
        let _ = loaded(&mut model, Some(saved));
        assert!(is_muted(&model, "t1"));
    }

    #[test]
    fn a_pause_shows_until_it_ends() {
        let mut model = Model::default();
        model.shown_ms = 1_000;
        let _ = set(&mut model, "pausedUntilMs", "2000");
        assert_eq!(view(&model).paused_until_ms, 2_000);
        model.shown_ms = 2_000;
        assert_eq!(view(&model).paused_until_ms, 0);
        let _ = set(&mut model, "pausedUntilMs", "0");
        assert_eq!(model.notification_prefs.paused_until_ms, None);
    }
}
