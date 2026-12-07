//! Fonts: Inter (bundled) or the system's UI font for the interface and
//! prose, JetBrains Mono (bundled) for code and terminals.
//!
//! The UI family is chosen once at startup (`init`, from Settings →
//! Appearance → Font); a change applies on next launch.

use std::sync::OnceLock;

use iced::Font;
use iced::font::{Style, Weight};

use super::prefs::UiFont;

const INTER: &str = "Inter";

pub const MONO: Font = Font::with_name("JetBrains Mono");
pub const MONO_BOLD: Font = Font { weight: Weight::Bold, ..MONO };
pub const MONO_ITALIC: Font = Font { style: Style::Italic, ..MONO };

pub const FILES: [&[u8]; 8] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../../assets/fonts/Inter-BoldItalic.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf"),
];

/// Each platform's UI font families, preferred first.
const SYSTEM_FAMILIES: &[&str] = if cfg!(target_os = "macos") {
    // San Francisco, under the name macOS gives it for apps.
    &["System Font"]
} else if cfg!(windows) {
    &["Segoe UI Variable Text", "Segoe UI"]
} else {
    &["Adwaita Sans", "Cantarell", "Noto Sans", "Ubuntu", "DejaVu Sans"]
};

static UI_FAMILY: OnceLock<&'static str> = OnceLock::new();
/// The weight bold text gets: Bold, or Semibold for a family with no bold
/// face (San Francisco ships as one variable face, which the text engine
/// takes to Semibold but not to Bold).
static BOLD: OnceLock<Weight> = OnceLock::new();

/// Picks the interface family for this run: Inter, or the first installed
/// system family (Inter when none is found). Call before the window opens.
pub fn init(choice: UiFont) {
    let (family, bold) = match choice {
        UiFont::Bundled => (INTER, Weight::Bold),
        UiFont::System => system_family().unwrap_or((INTER, Weight::Bold)),
    };
    let _ = UI_FAMILY.set(family);
    let _ = BOLD.set(bold);
}

/// The first installed system family, and the weight its bold text gets.
fn system_family() -> Option<(&'static str, Weight)> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let faces = |name: &'static str| db.faces().filter(move |face| face.families.iter().any(|(family, _)| family == name));
    let Some(name) = SYSTEM_FAMILIES.iter().copied().find(|name| faces(name).next().is_some()) else {
        tracing::info!("no system UI font found ({SYSTEM_FAMILIES:?}); using Inter");
        return None;
    };
    let has_bold = faces(name).any(|face| face.weight.0 >= 700);
    Some((name, if has_bold { Weight::Bold } else { Weight::Semibold }))
}

fn bold_weight() -> Weight {
    BOLD.get().copied().unwrap_or(Weight::Bold)
}

fn family() -> &'static str {
    UI_FAMILY.get().copied().unwrap_or(INTER)
}

/// True when the interface uses the system font this run.
pub fn using_system() -> bool {
    family() != INTER
}

pub fn ui() -> Font {
    Font::with_name(family())
}

pub fn medium() -> Font {
    Font { weight: Weight::Medium, ..ui() }
}

pub fn semibold() -> Font {
    Font { weight: Weight::Semibold, ..ui() }
}

pub fn bold() -> Font {
    Font { weight: bold_weight(), ..ui() }
}

pub fn settings() -> iced::Settings {
    iced::Settings {
        fonts: FILES.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect(),
        default_font: ui(),
        default_text_size: iced::Pixels(super::tokens::TEXT_UI),
        antialiasing: true,
        ..Default::default()
    }
}

pub fn styled(bold: bool, italic: bool) -> Font {
    Font {
        weight: if bold { bold_weight() } else { Weight::Normal },
        style: if italic { Style::Italic } else { Style::Normal },
        ..ui()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_defaults_to_inter() {
        // Tests never call `init`.
        assert_eq!(ui(), Font::with_name("Inter"));
        assert_eq!(styled(true, true), Font { weight: Weight::Bold, style: Style::Italic, ..Font::with_name("Inter") });
        assert!(!using_system());
    }

    #[test]
    fn every_platform_lists_a_system_family() {
        assert!(!SYSTEM_FAMILIES.is_empty());
    }
}
