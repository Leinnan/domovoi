//! The "System accent" palette: the operating system's accent colour on
//! neutral surfaces faintly tinted with its hue, built from HCT tonal
//! palettes (`material-colors`) and held to the same contrast floors as Hearth.

use std::cell::RefCell;

use iced::Color;
use material_colors::color::Rgb;
use material_colors::hct::Hct;
use material_colors::palette::TonalPalette;

use super::theme::{Hearth, alpha, contrast, hearth};

/// Contrast floors every palette keeps (the Hearth tests check the same).
pub const TEXT_MIN: f32 = 7.0;
pub const MUTED_MIN: f32 = 4.5;
pub const TONE_MIN: f32 = 3.0;
pub const ON_ACCENT_MIN: f32 = 4.5;

/// Chroma of the surface tint: enough to read as the accent's hue, little
/// enough to stay neutral. Light tones show chroma more, so they get less.
const SURFACE_CHROMA_DARK: f64 = 5.0;
const SURFACE_CHROMA_LIGHT: f64 = 3.5;
/// Chroma of secondary text, a little warmer than the surfaces.
const TEXT_CHROMA: f64 = 8.0;

fn to_rgb(c: Color) -> Rgb {
    let [r, g, b, _] = c.into_rgba8();
    Rgb::new(r, g, b)
}

fn from_rgb(c: Rgb) -> Color {
    Color::from_rgb8(c.red, c.green, c.blue)
}

fn tone_of(c: Color) -> f64 {
    Hct::new(to_rgb(c)).get_tone()
}

/// `c` with its HCT tone set to `tone`, hue and chroma kept where sRGB allows.
fn with_tone(c: Color, tone: f64) -> Color {
    let hct = Hct::new(to_rgb(c));
    from_rgb(Hct::from(hct.get_hue(), hct.get_chroma(), tone.clamp(0.0, 100.0)).into())
}

/// Moves `c`'s tone away from the surfaces (up on dark, down on light) until
/// it reaches `min` contrast against every one of them.
fn ensure(c: Color, min: f32, surfaces: &[Color], dark: bool) -> Color {
    let meets = |c: Color| surfaces.iter().all(|s| contrast(c, *s) >= min);
    if meets(c) {
        return c;
    }
    let mut tone = tone_of(c);
    let step = if dark { 1.0 } else { -1.0 };
    for _ in 0..100 {
        tone += step;
        let next = with_tone(c, tone);
        if meets(next) || !(0.0..=100.0).contains(&tone) {
            return next;
        }
    }
    c
}

/// The accent and the text drawn on it: the OS colour itself when it already
/// clears the floors, otherwise the nearest tone of it that does.
fn accent_pair(accent: Color, surfaces: &[Color], dark: bool, light_on: Color, dark_on: Color) -> (Color, Color) {
    let fits = |acc: Color, on: Color| contrast(on, acc) >= ON_ACCENT_MIN && surfaces.iter().all(|s| contrast(acc, *s) >= TONE_MIN);
    for on in [light_on, dark_on] {
        if fits(accent, on) {
            return (accent, on);
        }
    }
    // Lighter accents carry dark text on dark surfaces; darker accents carry
    // light text on light surfaces. Both directions raise both contrasts.
    let (on, step) = if dark { (dark_on, 1.0) } else { (light_on, -1.0) };
    let mut tone = tone_of(accent);
    let mut acc = accent;
    while (0.0..=100.0).contains(&tone) && !fits(acc, on) {
        tone += step;
        acc = with_tone(accent, tone);
    }
    (acc, on)
}

/// A complete palette for `dark` from the OS `accent`.
pub fn generate(accent: Color, dark: bool, high_contrast: bool) -> Hearth {
    type Key = ([u8; 4], bool, bool);
    thread_local! {
        static CACHE: RefCell<Option<(Key, Hearth)>> = const { RefCell::new(None) };
    }
    let key = (accent.into_rgba8(), dark, high_contrast);
    if let Some(h) = CACHE.with_borrow(|c| c.as_ref().filter(|(k, _)| *k == key).map(|(_, h)| *h)) {
        return h;
    }
    let h = build(accent, dark, high_contrast);
    CACHE.with_borrow_mut(|c| *c = Some((key, h)));
    h
}

fn build(accent: Color, dark: bool, high_contrast: bool) -> Hearth {
    let base = hearth(dark);
    let hct = Hct::new(to_rgb(accent));
    let hue = hct.get_hue();
    // A grey accent (graphite) tints nothing.
    let tint = |max: f64| hct.get_chroma().min(max);
    let neutral = TonalPalette::of(hue, tint(if dark { SURFACE_CHROMA_DARK } else { SURFACE_CHROMA_LIGHT }));
    let neutral_text = TonalPalette::of(hue, tint(TEXT_CHROMA));
    let n = |t: i32| from_rgb(neutral.tone(t));
    let nt = |t: i32| from_rgb(neutral_text.tone(t));

    // (sunken, bg, surface, raised, border, border_strong, faint, muted, text)
    let (sunken, bg, surface, raised, border, border_strong, faint, muted, text) = match (dark, high_contrast) {
        (true, false) => (n(4), n(6), n(10), n(17), n(25), n(33), nt(55), nt(72), n(93)),
        (true, true) => (n(2), n(4), n(8), n(14), n(45), n(60), nt(70), nt(85), n(99)),
        (false, false) => (n(92), n(98), n(95), n(100), n(87), n(77), nt(52), nt(38), n(10)),
        (false, true) => (n(90), n(99), n(96), n(100), n(55), n(40), nt(38), nt(24), n(4)),
    };
    let surfaces = [sunken, bg, surface, raised];
    let text = ensure(text, TEXT_MIN, &surfaces, dark);
    let muted = ensure(muted, MUTED_MIN, &surfaces, dark);
    let faint = ensure(faint, TONE_MIN, &surfaces, dark);

    let (accent, on_accent) = accent_pair(accent, &surfaces, dark, n(99), n(10));
    let hover_tone = tone_of(accent) + if dark { 8.0 } else { -8.0 };
    let accent_hover = with_tone(accent, hover_tone);

    let status = |c: Color| ensure(c, TONE_MIN, &surfaces, dark);
    Hearth {
        dark,
        sunken,
        bg,
        surface,
        raised,
        border,
        border_strong,
        text,
        muted,
        faint,
        accent,
        accent_hover,
        on_accent,
        accent_soft: alpha(accent, if dark { 0.16 } else { 0.12 }),
        success: status(base.success),
        warning: status(base.warning),
        danger: status(base.danger),
        info: status(base.info),
        violet: status(base.violet),
        highlight: status(base.highlight),
        ..base
    }
}

/// Hearth with stronger borders and secondary text, for Increase Contrast.
pub fn high_contrast(h: Hearth) -> Hearth {
    let mix = |a: Color, b: Color, t: f32| Color::from_rgb(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t);
    Hearth { border: h.border_strong, border_strong: h.muted, muted: mix(h.muted, h.text, 0.45), faint: h.muted, ..h }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::rgb_u32;

    #[test]
    fn keeps_the_os_accent_when_it_already_reads_well() {
        // A mid blue on dark surfaces needs no change.
        let h = generate(rgb_u32(0x3B8EEA), true, false);
        assert_eq!(h.accent.into_rgba8(), rgb_u32(0x3B8EEA).into_rgba8());
    }

    #[test]
    fn surfaces_take_the_accent_hue_only_faintly() {
        for dark in [true, false] {
            let blue = generate(rgb_u32(0x007AFF), dark, false);
            let gray = generate(rgb_u32(0x8C8C8C), dark, false);
            // Tinted: blue surfaces lean blue (the near-white light bg may round to grey).
            assert!(blue.surface.b > blue.surface.r && blue.sunken.b > blue.sunken.r, "dark={dark}: {:?} {:?}", blue.surface.into_rgba8(), blue.sunken.into_rgba8());
            // Faint: each channel stays within a few steps of grey.
            for c in [blue.bg, blue.surface, blue.raised] {
                assert!((c.b - c.r).abs() < 0.05, "dark={dark}: {c:?}");
            }
            // Grey accents tint nothing.
            assert!((gray.bg.b - gray.bg.r).abs() < 0.01);
        }
    }

    #[test]
    fn cache_returns_the_same_palette() {
        let a = generate(rgb_u32(0x62BA46), false, true);
        let b = generate(rgb_u32(0x62BA46), false, true);
        assert_eq!(a, b);
        assert_eq!(a, build(rgb_u32(0x62BA46), false, true));
    }
}
