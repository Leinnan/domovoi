//! Window chrome: the app's top bar doubles as the title bar.
//!
//! - macOS: the system's traffic lights sit over the left of our top bar
//!   (a transparent, full-size title bar with a compact toolbar, so the
//!   lights centre in a band the height of `TOP_BAR`).
//! - Windows and Linux: no system title bar; we draw minimize, maximize and
//!   close, and the window edges resize.
//! - The "System" title bar preference keeps the platform's own title bar.
//!
//! Chosen once at startup: changing the preference applies on next launch.

use iced::window;

use super::prefs::TitleBar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chrome {
    /// The platform's title bar above our top bar.
    Native,
    /// macOS: our top bar under the platform's traffic lights.
    Overlay,
    /// Windows and Linux: no platform title bar; we draw the window buttons.
    Drawn,
}

/// Width kept clear at the leading edge of the top bar for the traffic lights.
pub const TRAFFIC_LIGHTS_W: f32 = 76.0;

impl Chrome {
    pub fn for_pref(titlebar: TitleBar) -> Self {
        match titlebar {
            TitleBar::Native => Chrome::Native,
            TitleBar::Custom if cfg!(target_os = "macos") => Chrome::Overlay,
            TitleBar::Custom => Chrome::Drawn,
        }
    }

    /// `settings` with this chrome's decorations.
    pub fn window_settings(self, mut settings: window::Settings) -> window::Settings {
        settings.decorations = self != Chrome::Drawn;
        #[cfg(target_os = "macos")]
        if self == Chrome::Overlay {
            settings.platform_specific.title_hidden = true;
            settings.platform_specific.titlebar_transparent = true;
            settings.platform_specific.fullsize_content_view = true;
        }
        #[cfg(windows)]
        if self == Chrome::Drawn {
            // DWM still draws the shadow and rounds the corners (Windows 11).
            settings.platform_specific.undecorated_shadow = true;
            settings.platform_specific.corner_preference = window::settings::platform::CornerPreference::Round;
        }
        settings
    }

    /// Space under the top bar's controls that lifts them level with the
    /// traffic lights, which centre 19.75pt down (compact toolbar, measured
    /// on macOS 26) where the 42pt bar centres at 21.
    pub fn content_nudge(self) -> f32 {
        if self == Chrome::Overlay { 2.0 } else { 0.0 }
    }

    /// Leading space the top bar keeps clear.
    pub fn leading_inset(self, fullscreen: bool) -> f32 {
        // Fullscreen hides the traffic lights with the title bar.
        if self == Chrome::Overlay && !fullscreen { TRAFFIC_LIGHTS_W } else { 0.0 }
    }
}

/// Gives the window a compact unified toolbar, which makes the title bar
/// band `TOP_BAR` tall with the traffic lights centred in it. Runs on the
/// main thread (`window::run`).
#[cfg(target_os = "macos")]
pub fn install_compact_toolbar(window: &dyn window::Window) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSTitlebarSeparatorStyle, NSToolbar, NSView, NSWindowToolbarStyle};
    use window::raw_window_handle::RawWindowHandle;

    let Some(mtm) = MainThreadMarker::new() else { return };
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return };
    // SAFETY: an AppKit window handle's `ns_view` is a live `NSView`, and we
    // are on the main thread.
    let view: &NSView = unsafe { appkit.ns_view.cast().as_ref() };
    let Some(ns_window) = view.window() else { return };
    let toolbar = NSToolbar::new(mtm);
    ns_window.setToolbar(Some(&toolbar));
    ns_window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    ns_window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
}

#[cfg(not(target_os = "macos"))]
pub fn install_compact_toolbar(_window: &dyn window::Window) {}

/// What a double-click on the title bar does. macOS follows the "Double-click
/// a window's title bar to" setting (zoom, minimize or nothing, read once);
/// elsewhere it maximizes.
pub fn double_click_message() -> Option<crate::app::Message> {
    use crate::app::Message;
    #[derive(Clone, Copy)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    enum Action {
        Zoom,
        Minimize,
        Nothing,
    }
    static ACTION: std::sync::OnceLock<Action> = std::sync::OnceLock::new();
    let action = *ACTION.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{NSString, NSUserDefaults};
            let setting = NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str("AppleActionOnDoubleClick")).map(|s| s.to_string());
            match setting.as_deref() {
                Some("Minimize") => Action::Minimize,
                Some("None") => Action::Nothing,
                _ => Action::Zoom,
            }
        }
        #[cfg(not(target_os = "macos"))]
        Action::Zoom
    });
    match action {
        Action::Zoom => Some(Message::WindowToggleMaximize),
        Action::Minimize => Some(Message::WindowMinimize),
        Action::Nothing => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preference_picks_the_platform_chrome() {
        assert_eq!(Chrome::for_pref(TitleBar::Native), Chrome::Native);
        let custom = Chrome::for_pref(TitleBar::Custom);
        assert_eq!(custom, if cfg!(target_os = "macos") { Chrome::Overlay } else { Chrome::Drawn });
        // Only drawn chrome drops the platform's decorations.
        for chrome in [Chrome::Native, Chrome::Overlay, Chrome::Drawn] {
            assert_eq!(chrome.window_settings(window::Settings::default()).decorations, chrome != Chrome::Drawn);
        }
    }

    #[test]
    fn only_the_overlay_keeps_room_for_traffic_lights() {
        assert_eq!(Chrome::Overlay.leading_inset(false), TRAFFIC_LIGHTS_W);
        assert_eq!(Chrome::Overlay.leading_inset(true), 0.0);
        assert_eq!(Chrome::Drawn.leading_inset(false), 0.0);
        assert_eq!(Chrome::Native.leading_inset(false), 0.0);
    }
}
