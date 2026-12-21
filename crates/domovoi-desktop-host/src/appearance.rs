//! The system's light or dark setting on Windows and Linux. macOS tells the
//! client itself (`NSApplication.effectiveAppearance`).
//!
//! Linux desktops publish it through the settings portal
//! (`org.freedesktop.appearance`). [`watch`] follows it, and [`system_dark`]
//! is the last answer. Without a portal the client stays dark.

#[cfg(target_os = "linux")]
mod platform {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use ashpd::desktop::settings::{ColorScheme, Settings};
    use futures::StreamExt;

    /// The first window waits this long at most for the portal's answer.
    const FIRST_ANSWER: Duration = Duration::from_millis(300);

    static DARK: AtomicBool = AtomicBool::new(true);

    pub fn system_dark() -> bool {
        DARK.load(Ordering::Relaxed)
    }

    pub fn watch(runtime: &tokio::runtime::Handle) {
        let (answered, first) = mpsc::sync_channel(1);
        runtime.spawn(async move {
            if let Err(error) = follow(answered).await {
                tracing::info!("the system's light or dark setting is unknown: {error}");
            }
        });
        // Also ends when `follow` gave up and dropped its end.
        let _ = first.recv_timeout(FIRST_ANSWER);
    }

    async fn follow(answered: mpsc::SyncSender<()>) -> ashpd::Result<()> {
        let settings = Settings::new().await?;
        // Subscribed before the first read, so no change falls between.
        let mut changes = std::pin::pin!(settings.receive_color_scheme_changed().await?);
        set(settings.color_scheme().await?);
        let _ = answered.try_send(());
        drop(answered);
        while let Some(scheme) = changes.next().await {
            set(scheme);
        }
        Ok(())
    }

    /// "No preference" is the light default of GNOME and the browsers.
    fn set(scheme: ColorScheme) {
        DARK.store(matches!(scheme, ColorScheme::PreferDark), Ordering::Relaxed);
    }
}

#[cfg(windows)]
mod platform {
    pub use crate::windows::system_dark;

    /// Windows answers from the registry at once.
    pub fn watch(_runtime: &tokio::runtime::Handle) {}
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    pub fn system_dark() -> bool {
        true
    }

    pub fn watch(_runtime: &tokio::runtime::Handle) {}
}

pub use platform::{system_dark, watch};
