//! Runs `domovoi_core::DomovoiApp` on Tokio for the Raven desktop client.
//!
//! - [`start`] runs the core's six effects (`Render`, `Http`, `Socket`,
//!   `Tunnel`, `Store`, `Notify`). It merges bursts of renders into one
//!   `ViewDelta` and sends it, with everything else the UI needs to hear
//!   about, as a [`HostEvent`] on a channel.
//! - [`SecureStore`] backs the `Store` effect and this device's iroh key.
//! - [`links`] is single-instance `domovoi://` hand-off between launches.
//!
//! Nothing here knows the UI toolkit. Each client forwards the channel to its
//! own UI thread.

#[cfg(not(target_os = "macos"))]
pub mod appearance;
pub mod attach;
mod engine;
pub mod links;
pub mod logging;
pub mod palette;
pub mod prefs;
mod store;
pub mod system;
#[cfg(windows)]
pub mod windows;

pub use engine::{HostConfig, HostEvent, HostHandle, TerminalProbe, start};
#[cfg(target_os = "macos")]
pub use store::StoreOpenError;
pub use store::{SecureStore, default_data_dir, parse_secret_key};

/// What tells one desktop client's data, keychain entries, single-instance
/// channel and Windows app id apart from another's.
#[derive(Clone, Copy, Debug)]
pub struct Identity {
    /// The folder under the platform config and cache directories, and the
    /// name of the single-instance socket or pipe.
    pub dir_name: &'static str,
    /// The OS keyring service the secrets are filed under.
    pub keyring_service: &'static str,
    /// The Windows AppUserModelID: taskbar grouping and toasts. The installer's
    /// Start-menu shortcut carries the same one.
    pub app_user_model_id: &'static str,
    /// What Windows shows as the toasts' sender.
    pub display_name: &'static str,
}

impl Identity {
    pub const RAVEN: Identity = Identity {
        dir_name: "domovoi-raven",
        keyring_service: "com.crayen.domovoi.raven",
        app_user_model_id: "Domovoi.Raven",
        display_name: "Domovoi Raven",
    };
}

/// The name the server shows for this device when it pairs.
pub fn device_label() -> String {
    hostname::get()
        .ok()
        .and_then(|s| s.into_string().ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Desktop".into())
}

pub fn device_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "Linux"
    }
}

/// The IANA time zone, and its UTC offset in seconds (0 when unknown).
pub fn local_timezone() -> (String, i32) {
    let iana = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    (iana, 0)
}
