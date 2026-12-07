//! Operating-system preferences the interface follows: accent colour,
//! contrast, reduced motion and scrollbar style, streamed live by `mundy`
//! (light/dark comes from iced's own `system::theme`).

use std::sync::atomic::{AtomicBool, Ordering};

use iced::{Color, Task};
use mundy::{Interest, Preferences};

/// What the operating system asks of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemPrefs {
    /// The accent colour, when the platform reports one.
    pub accent: Option<Color>,
    /// Increase contrast / high contrast is on.
    pub high_contrast: bool,
    /// Reduce motion is on.
    pub reduced_motion: bool,
    /// Scrollbars stay visible instead of showing only while scrolling.
    pub always_show_scrollbars: bool,
}

impl From<Preferences> for SystemPrefs {
    fn from(p: Preferences) -> Self {
        SystemPrefs {
            accent: p.accent_color.0.map(|c| Color::from_rgba(c.red as f32, c.green as f32, c.blue as f32, 1.0)),
            high_contrast: p.contrast.is_more(),
            reduced_motion: p.reduced_motion.is_reduce(),
            always_show_scrollbars: p.scrollbar_visibility.is_always(),
        }
    }
}

/// Scroll styles only see the theme, so the scrollbar preference is kept
/// here, set whenever the preferences change.
static ALWAYS_SHOW_SCROLLBARS: AtomicBool = AtomicBool::new(false);

pub fn always_show_scrollbars() -> bool {
    ALWAYS_SHOW_SCROLLBARS.load(Ordering::Relaxed)
}

/// Records preferences that style functions read without the app at hand.
pub fn apply(prefs: &SystemPrefs) {
    ALWAYS_SHOW_SCROLLBARS.store(prefs.always_show_scrollbars, Ordering::Relaxed);
}

/// The preferences now and every change after. Must be called on the main
/// thread (`App::new` is): on macOS `mundy` panics anywhere else.
pub fn watch() -> Task<SystemPrefs> {
    // Test threads are not the main thread, and tests want fixed preferences.
    if cfg!(test) {
        return Task::none();
    }
    let interest = Interest::AccentColor | Interest::Contrast | Interest::ReducedMotion | Interest::ScrollbarVisibility;
    Task::run(Preferences::stream(interest), SystemPrefs::from)
}
