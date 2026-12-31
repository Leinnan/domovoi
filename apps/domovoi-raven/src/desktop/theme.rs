//! Central visual language for Domovoi Raven.
//!
//! Layers Domovoi's semantic widget classes (`sidebar`, `card`, `chip`,
//! `plan-on`, `user-message`, ...) on top of Raven's built-in looks (`RLook`).
//! Colors are derived from the active Raven look via `Rtheme_get_color` so
//! switching between Native, Raven, Raven Glass, macOS, macOS Glass, Windows,
//! GNOME and High Contrast preserves each look's authentic palette and controls.

use domovoi_desktop_host::prefs::ThemeLook;
use raven::*;

use super::chat_metrics as metrics;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeConfig {
    pub look: ThemeLook,
    pub dark: bool,
    pub glass_enabled: bool,
}

impl ThemeConfig {
    pub fn glass_active(self) -> bool {
        self.look.is_glass() && self.glass_enabled
    }

    pub fn rlook(self) -> RLook {
        match (self.look, self.dark) {
            (ThemeLook::Native, true) => R_LOOK_NATIVE_DARK,
            (ThemeLook::Native, false) => R_LOOK_NATIVE_LIGHT,
            (ThemeLook::Raven, true) => R_LOOK_RAVEN_DARK,
            (ThemeLook::Raven, false) => R_LOOK_RAVEN_LIGHT,
            (ThemeLook::RavenGlass, true) => R_LOOK_RAVEN_GLASS_DARK,
            (ThemeLook::RavenGlass, false) => R_LOOK_RAVEN_GLASS_LIGHT,
            (ThemeLook::Macos, true) => R_LOOK_MACOS_DARK,
            (ThemeLook::Macos, false) => R_LOOK_MACOS_LIGHT,
            (ThemeLook::MacosGlass, true) => R_LOOK_MACOS_GLASS_DARK,
            (ThemeLook::MacosGlass, false) => R_LOOK_MACOS_GLASS_LIGHT,
            (ThemeLook::Windows, true) => R_LOOK_WINDOWS_DARK,
            (ThemeLook::Windows, false) => R_LOOK_WINDOWS_LIGHT,
            (ThemeLook::Gnome, true) => R_LOOK_GNOME_DARK,
            (ThemeLook::Gnome, false) => R_LOOK_GNOME_LIGHT,
            (ThemeLook::HighContrast, true) => R_LOOK_RAVEN_HIGH_CONTRAST_DARK,
            (ThemeLook::HighContrast, false) => R_LOOK_RAVEN_HIGH_CONTRAST_LIGHT,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    fn from_hex(hex: u32, a: f32) -> Self {
        let (r, g, b) = rgb(hex);
        Self { r, g, b, a }
    }

    fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    fn over(self, dst: Self) -> Self {
        let a = self.a.clamp(0.0, 1.0);
        Self {
            r: self.r * a + dst.r * (1.0 - a),
            g: self.g * a + dst.g * (1.0 - a),
            b: self.b * a + dst.b * (1.0 - a),
            a: 1.0,
        }
    }

    fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    fn contrast_text(self) -> Self {
        if self.luminance() > 0.55 {
            Self::from_hex(0x14161A, 1.0)
        } else {
            Self::from_hex(0xFFFFFF, 1.0)
        }
    }
}

pub fn rgb(hex: u32) -> (f32, f32, f32) {
    (
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    )
}

fn read_color(role: RColorRole) -> Rgba {
    let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 1.0);
    unsafe { Rtheme_get_color(role, &mut r, &mut g, &mut b, &mut a) };
    Rgba { r, g, b, a }
}

fn metric(metric: RMetric, value: f32) {
    unsafe { Rtheme_set_metric(metric, value) };
}

fn style_rgba(
    widget: Option<&std::ffi::CStr>,
    class: Option<&std::ffi::CStr>,
    role: RColorRole,
    color: Rgba,
) {
    let widget = widget.map_or(std::ptr::null(), |value| value.as_ptr());
    let class = class.map_or(std::ptr::null(), |value| value.as_ptr());
    unsafe { Rtheme_set_style_color(widget, class, role, color.r, color.g, color.b, color.a) };
}

fn style_color(
    widget: Option<&std::ffi::CStr>,
    class: Option<&std::ffi::CStr>,
    role: RColorRole,
    hex: u32,
    alpha: f32,
) {
    style_rgba(widget, class, role, Rgba::from_hex(hex, alpha));
}

fn style_metric(
    widget: Option<&std::ffi::CStr>,
    class: Option<&std::ffi::CStr>,
    metric: RMetric,
    value: f32,
) {
    let widget = widget.map_or(std::ptr::null(), |value| value.as_ptr());
    let class = class.map_or(std::ptr::null(), |value| value.as_ptr());
    unsafe { Rtheme_set_style_metric(widget, class, metric, value) };
}

fn style_material(
    widget: Option<&std::ffi::CStr>,
    class: Option<&std::ffi::CStr>,
    material: RMaterial,
) {
    let widget = widget.map_or(std::ptr::null(), |value| value.as_ptr());
    let class = class.map_or(std::ptr::null(), |value| value.as_ptr());
    unsafe { Rtheme_set_style_material(widget, class, material) };
}

pub fn apply(config: ThemeConfig) {
    let dark = config.dark;
    let glass = config.glass_active();
    let high_contrast = config.look == ThemeLook::HighContrast;

    unsafe {
        Rlook_set(config.rlook());
        Rtheme_clear_styles();
        if config.look.is_glass() && !glass {
            Rtheme_set_material(R_MATERIAL_SOLID);
        }
    }

    let p = Tokens::from_active_theme(dark, glass);

    // Desktop-comfortable geometry (preserve High Contrast's accessible sizing).
    if !high_contrast {
        metric(R_METRIC_FONT_SIZE, 13.5);
        metric(R_METRIC_CONTROL_HEIGHT, 30.0);
        metric(R_METRIC_PADDING_X, 10.0);
        metric(R_METRIC_PADDING_Y, 5.0);
        metric(R_METRIC_SPACING, 6.0);
        metric(R_METRIC_SCROLLBAR_SIZE, super::widgets::SCROLLBAR_SIZE);
        metric(R_METRIC_ROW_HEIGHT, 32.0);
        metric(R_METRIC_INDENT, 14.0);
        metric(R_METRIC_SPLITTER_SIZE, 4.0);
        metric(R_METRIC_CHECK_SIZE, 16.0);
        metric(R_METRIC_SLIDER_HANDLE_SIZE, 14.0);
        metric(R_METRIC_POPUP_RADIUS, 12.0);
    }

    if glass {
        // Make glass visibly frosted with crisp rim highlights and subtle refraction.
        metric(R_METRIC_GLASS_FROST, 1.1);
        metric(R_METRIC_GLASS_REFRACTION, 1.15);
        metric(R_METRIC_GLASS_SATURATION, 1.15);
        metric(R_METRIC_GLASS_RIM, 1.2);
        metric(R_METRIC_GLASS_SHADOW, 1.0);
    }

    let surface_material = if glass {
        R_MATERIAL_FROSTED_GLASS
    } else {
        R_MATERIAL_SOLID
    };
    let accent_glass_material = if glass {
        R_MATERIAL_TINTED_GLASS
    } else {
        R_MATERIAL_SOLID
    };
    let clear_glass_material = if glass {
        R_MATERIAL_GLASS
    } else {
        R_MATERIAL_SOLID
    };

    // Surfaces.
    let chrome_alpha = if glass {
        if dark { 0.56 } else { 0.64 }
    } else {
        1.0
    };
    let card_alpha = if glass {
        if dark { 0.62 } else { 0.72 }
    } else {
        1.0
    };
    let subtle_alpha = if glass {
        if dark { 0.48 } else { 0.58 }
    } else {
        1.0
    };
    let border_alpha = if glass {
        if dark { 0.55 } else { 0.45 }
    } else {
        1.0
    };

    style_rgba(
        Some(c"Border"),
        Some(c"sidebar"),
        R_COLOR_PANEL,
        p.sidebar.with_alpha(chrome_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"sidebar"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_material(Some(c"Border"), Some(c"sidebar"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"toolbar"),
        R_COLOR_PANEL,
        p.toolbar.with_alpha(chrome_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"toolbar"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_material(Some(c"Border"), Some(c"toolbar"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"composer"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"composer"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"composer"),
        R_METRIC_CORNER_RADIUS,
        metrics::COMPOSER_RADIUS,
    );
    style_material(Some(c"Border"), Some(c"composer"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"activity-card"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"activity-card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"activity-card"),
        R_METRIC_CORNER_RADIUS,
        metrics::BLOCK_RADIUS,
    );
    style_material(Some(c"Border"), Some(c"activity-card"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"tool-output-card"),
        R_COLOR_PANEL,
        p.code.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"tool-output-card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"tool-output-card"),
        R_METRIC_CORNER_RADIUS,
        metrics::BLOCK_RADIUS,
    );
    style_material(Some(c"Border"), Some(c"tool-output-card"), surface_material);

    // Neutral like the other cards: its icon says it is a plan.
    style_rgba(
        Some(c"Border"),
        Some(c"plan-card"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"plan-card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"plan-card"),
        R_METRIC_CORNER_RADIUS,
        metrics::CARD_RADIUS,
    );
    style_material(Some(c"Border"), Some(c"plan-card"), surface_material);

    style_color(
        Some(c"Border"),
        Some(c"queued-card"),
        R_COLOR_PANEL,
        if dark { 0x172030 } else { 0xEFF6FF },
        card_alpha,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"queued-card"),
        R_COLOR_BORDER,
        p.accent.with_alpha(0.45),
    );
    style_metric(
        Some(c"Border"),
        Some(c"queued-card"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(Some(c"Border"), Some(c"queued-card"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"user-message"),
        R_COLOR_PANEL,
        p.bubble.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"user-message"),
        R_COLOR_BORDER,
        p.border.with_alpha(0.0),
    );
    style_metric(
        Some(c"Border"),
        Some(c"user-message"),
        R_METRIC_CORNER_RADIUS,
        metrics::BUBBLE_RADIUS,
    );
    style_material(Some(c"Border"), Some(c"user-message"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"count-badge"),
        R_COLOR_PANEL,
        p.hover.with_alpha(subtle_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"count-badge"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_material(Some(c"Border"), Some(c"count-badge"), clear_glass_material);

    style_rgba(
        Some(c"Border"),
        Some(c"search-field"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(subtle_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"search-field"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"search-field"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_material(Some(c"Border"), Some(c"search-field"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"image-thumb"),
        R_COLOR_PANEL,
        p.hover.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"image-thumb"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"image-thumb"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );

    style_rgba(
        Some(c"Border"),
        Some(c"card"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(Some(c"Border"), Some(c"card"), R_METRIC_CORNER_RADIUS, 12.0);
    style_material(Some(c"Border"), Some(c"card"), surface_material);

    style_color(
        Some(c"Border"),
        Some(c"plain"),
        R_COLOR_PANEL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"connection-panel"),
        R_COLOR_PANEL,
        p.window.with_alpha(if glass { 0.0 } else { 1.0 }),
    );
    style_color(
        Some(c"Border"),
        Some(c"sidebar-row"),
        R_COLOR_PANEL,
        0x000000,
        0.0,
    );
    style_metric(
        Some(c"Border"),
        Some(c"sidebar-row"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"sidebar-selected"),
        R_COLOR_PANEL,
        p.selected_surface,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"sidebar-selected"),
        R_COLOR_TEXT,
        p.selected_text,
    );

    // Text hierarchy.
    for (class, col) in [
        (c"meta", p.secondary),
        (c"muted", p.muted),
        (c"row-title", p.text),
        (c"row-title-on-accent", p.selected_text),
        (c"row-detail", p.secondary),
        (c"row-detail-on-accent", p.selected_detail),
        (c"row-status", p.secondary),
        (c"row-status-failed", p.danger),
        (
            c"row-status-plan",
            Rgba::from_hex(if dark { 0xC4B5FD } else { 0x7E22CE }, 1.0),
        ),
        (
            c"row-status-caution",
            Rgba::from_hex(if dark { 0xFB923C } else { 0xC2410C }, 1.0),
        ),
        (c"row-status-on-accent", p.selected_detail),
        (c"section-title", p.secondary),
        (c"section-title-on-accent", p.selected_text),
        (c"diff-add", p.success),
        (c"diff-del", p.danger),
        (c"link", p.link),
        (c"hero-title", p.text),
        (c"hero-helper", p.secondary),
        (c"error-text", p.danger),
        (c"brand", p.text),
        (
            c"diff-hunk-text",
            Rgba::from_hex(if dark { 0x79C0FF } else { 0x0969DA }, 1.0),
        ),
        (
            c"diff-line-add-text",
            Rgba::from_hex(if dark { 0xA6F4B8 } else { 0x116329 }, 1.0),
        ),
        (c"diff-marker-add", p.success),
        (
            c"diff-line-del-text",
            Rgba::from_hex(if dark { 0xFFB4B0 } else { 0x82071E }, 1.0),
        ),
        (c"diff-marker-del", p.danger),
        (c"diff-line-ctx-text", p.secondary),
        (c"diff-syn-comment", p.muted),
        (
            c"diff-syn-string",
            Rgba::from_hex(if dark { 0xFFA14F } else { 0xC4501E }, 1.0),
        ),
        (
            c"diff-syn-keyword",
            Rgba::from_hex(if dark { 0xFF7AB2 } else { 0xAD3DA4 }, 1.0),
        ),
        (
            c"diff-syn-number",
            Rgba::from_hex(if dark { 0x8FB8FF } else { 0x1C4FD6 }, 1.0),
        ),
        (
            c"diff-syn-type",
            Rgba::from_hex(if dark { 0x6ED6CA } else { 0x0B7A70 }, 1.0),
        ),
        (
            c"diff-syn-function",
            Rgba::from_hex(if dark { 0xB5A3FF } else { 0x5B3CC4 }, 1.0),
        ),
        (c"diff-meta-zero", p.muted),
        (c"issue-number", p.link),
        (
            c"status-ready-text",
            Rgba::from_hex(if dark { 0x7EE787 } else { 0x1A7F37 }, 1.0),
        ),
        (
            c"status-error-text",
            Rgba::from_hex(if dark { 0xFF8B86 } else { 0xCF222E }, 1.0),
        ),
        (c"status-neutral-text", p.secondary),
        (c"dot-ready", p.success),
        (c"dot-error", p.danger),
        (c"dot-neutral", p.muted),
        (c"usage-ok-text", p.success),
        (c"usage-warn-text", p.warning),
        (c"usage-high-text", p.danger),
        (
            c"notice-text",
            Rgba::from_hex(if dark { 0xDCE6F5 } else { 0x24324A }, 1.0),
        ),
        (c"notice-title", p.text),
        (c"queued-badge", p.link),
    ] {
        style_rgba(Some(c"Label"), Some(class), R_COLOR_TEXT, col);
    }
    style_rgba(
        Some(c"Label"),
        Some(c"btn-primary-hint"),
        R_COLOR_TEXT,
        p.accent_text.with_alpha(0.72),
    );

    // Buttons.
    style_color(
        Some(c"Button"),
        Some(c"chip"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"chip"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"chip"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"chip"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(Some(c"Button"), Some(c"chip"), R_COLOR_TEXT, p.text);
    style_rgba(
        Some(c"Button"),
        Some(c"chip"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"chip"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(Some(c"Button"), Some(c"chip"), R_METRIC_CORNER_RADIUS, 6.0);
    style_metric(Some(c"Button"), Some(c"chip"), R_METRIC_PADDING_X, 8.0);
    style_metric(Some(c"Button"), Some(c"chip"), R_METRIC_PADDING_Y, 3.0);

    // The composer's controls: quiet text, in colour only for plan mode.
    style_rgba(
        Some(c"Button"),
        Some(c"chip-quiet"),
        R_COLOR_TEXT,
        p.secondary,
    );
    style_color(
        Some(c"Button"),
        Some(c"chip-plan"),
        R_COLOR_TEXT,
        if dark { 0xC084FC } else { 0x7E22CE },
        1.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"plan-on"),
        R_COLOR_CONTROL,
        if dark { 0x9333EA } else { 0x7E22CE },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-on"),
        R_COLOR_CONTROL_HOVERED,
        if dark { 0xA855F7 } else { 0x9333EA },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-on"),
        R_COLOR_CONTROL_PRESSED,
        if dark { 0x7E22CE } else { 0x6B21A8 },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-on"),
        R_COLOR_CONTROL_BORDER,
        0xC084FC,
        0.65,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-on"),
        R_COLOR_TEXT,
        0xFFFFFF,
        1.0,
    );
    style_material(Some(c"Button"), Some(c"plan-on"), accent_glass_material);

    style_color(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_COLOR_TEXT,
        if dark { 0xC084FC } else { 0x7E22CE },
        1.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_METRIC_CONTROL_HEIGHT,
        24.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"plan-pill"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_metric(Some(c"Button"), Some(c"plan-pill"), R_METRIC_PADDING_X, 9.0);
    style_metric(Some(c"Button"), Some(c"plan-pill"), R_METRIC_PADDING_Y, 2.0);

    style_color(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_COLOR_TEXT,
        p.warning,
    );
    style_metric(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_METRIC_PADDING_X,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"chip-caution"),
        R_METRIC_PADDING_Y,
        3.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"warn"),
        R_COLOR_CONTROL,
        if dark { 0x2F2212 } else { 0xFEF3C7 },
        card_alpha,
    );
    style_color(
        Some(c"Button"),
        Some(c"warn"),
        R_COLOR_CONTROL_HOVERED,
        if dark { 0x3D2C16 } else { 0xFDE68A },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"warn"),
        R_COLOR_CONTROL_PRESSED,
        if dark { 0x4A351A } else { 0xFCD34D },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"warn"),
        R_COLOR_CONTROL_BORDER,
        if dark { 0xD97706 } else { 0xF59E0B },
        0.65,
    );
    style_color(
        Some(c"Button"),
        Some(c"warn"),
        R_COLOR_TEXT,
        if dark { 0xFBBF24 } else { 0x92400E },
        1.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_TEXT,
        p.secondary,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"icon-btn"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(Some(c"Button"), Some(c"icon-btn"), R_METRIC_PADDING_X, 5.0);
    style_metric(Some(c"Button"), Some(c"icon-btn"), R_METRIC_PADDING_Y, 4.0);

    style_color(
        Some(c"Button"),
        Some(c"danger"),
        R_COLOR_CONTROL_HOVERED,
        if dark { 0x3A2024 } else { 0xFFE4E6 },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"danger"),
        R_COLOR_CONTROL_PRESSED,
        if dark { 0x4A2328 } else { 0xFECDD3 },
        1.0,
    );
    style_rgba(Some(c"Button"), Some(c"danger"), R_COLOR_TEXT, p.danger);

    style_color(
        Some(c"Button"),
        Some(c"link-action"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"link-action"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"link-action"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"link-action"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(Some(c"Button"), Some(c"link-action"), R_COLOR_TEXT, p.link);
    style_rgba(
        Some(c"Button"),
        Some(c"link-action"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"link-action"),
        R_METRIC_CONTROL_HEIGHT,
        26.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"link-action"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"link-action"),
        R_METRIC_PADDING_X,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"link-action"),
        R_METRIC_PADDING_Y,
        2.0,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"send-btn"),
        R_COLOR_CONTROL,
        p.control_surface,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-btn"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-btn"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-btn"),
        R_COLOR_CONTROL_BORDER,
        p.control_border,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-btn"),
        R_COLOR_TEXT,
        p.secondary,
    );
    style_metric(
        Some(c"Button"),
        Some(c"send-btn"),
        R_METRIC_CONTROL_HEIGHT,
        30.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"send-btn"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_metric(Some(c"Button"), Some(c"send-btn"), R_METRIC_PADDING_X, 6.0);
    style_metric(Some(c"Button"), Some(c"send-btn"), R_METRIC_PADDING_Y, 6.0);

    style_rgba(
        Some(c"Button"),
        Some(c"send-ready"),
        R_COLOR_CONTROL,
        p.accent,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-ready"),
        R_COLOR_CONTROL_HOVERED,
        p.accent_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-ready"),
        R_COLOR_CONTROL_PRESSED,
        p.accent_pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"send-ready"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"send-ready"),
        R_COLOR_TEXT,
        p.accent_text,
    );
    style_material(Some(c"Button"), Some(c"send-ready"), accent_glass_material);

    style_color(
        Some(c"Button"),
        Some(c"row-hit"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"row-hit"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"row-hit"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"row-hit"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(Some(c"Button"), Some(c"row-hit"), R_COLOR_TEXT, p.secondary);
    style_metric(
        Some(c"Button"),
        Some(c"row-hit"),
        R_METRIC_CONTROL_HEIGHT,
        26.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"row-hit"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(Some(c"Button"), Some(c"row-hit"), R_METRIC_PADDING_X, 8.0);
    style_metric(Some(c"Button"), Some(c"row-hit"), R_METRIC_PADDING_Y, 6.0);

    style_rgba(
        Some(c"Button"),
        Some(c"selected-hit"),
        R_COLOR_CONTROL_HOVERED,
        p.selected_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"selected-hit"),
        R_COLOR_CONTROL_PRESSED,
        p.selected_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"selected-hit"),
        R_COLOR_TEXT,
        p.selected_text,
    );

    style_color(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_COLOR_TEXT,
        p.secondary,
    );
    style_metric(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_METRIC_PADDING_X,
        6.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"tool-summary"),
        R_METRIC_PADDING_Y,
        3.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"thumb"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"thumb"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"thumb"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"thumb"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_metric(Some(c"Button"), Some(c"thumb"), R_METRIC_CORNER_RADIUS, 8.0);
    style_metric(Some(c"Button"), Some(c"thumb"), R_METRIC_PADDING_X, 0.0);
    style_metric(Some(c"Button"), Some(c"thumb"), R_METRIC_PADDING_Y, 0.0);

    // Image galleries. Tiles size themselves from the available chat width.
    style_color(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_METRIC_PADDING_X,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-tile"),
        R_METRIC_PADDING_Y,
        0.0,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_COLOR_CONTROL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_COLOR_CONTROL_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_COLOR_TEXT,
        p.text,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_METRIC_PADDING_X,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-more-tile"),
        R_METRIC_PADDING_Y,
        0.0,
    );
    style_rgba(
        Some(c"Label"),
        Some(c"gallery-expand"),
        R_COLOR_TEXT,
        p.text.with_alpha(0.82),
    );
    style_rgba(
        Some(c"Label"),
        Some(c"gallery-hints"),
        R_COLOR_TEXT,
        p.secondary,
    );
    style_color(
        Some(c"Border"),
        Some(c"gallery-focus-ring"),
        R_COLOR_PANEL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"gallery-focus-ring"),
        R_COLOR_BORDER,
        p.accent.with_alpha(0.95),
    );
    style_metric(
        Some(c"Border"),
        Some(c"gallery-focus-ring"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_METRIC_PADDING_X,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-strip-thumb"),
        R_METRIC_PADDING_Y,
        0.0,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_COLOR_CONTROL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_COLOR_CONTROL_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_rgba(Some(c"Button"), Some(c"gallery-nav"), R_COLOR_TEXT, p.text);
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_METRIC_PADDING_X,
        0.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"gallery-nav"),
        R_METRIC_PADDING_Y,
        0.0,
    );
    style_material(Some(c"Button"), Some(c"gallery-nav"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"gallery-stage"),
        R_COLOR_PANEL,
        p.code.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"gallery-stage"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"gallery-stage"),
        R_METRIC_CORNER_RADIUS,
        12.0,
    );
    style_material(Some(c"Border"), Some(c"gallery-stage"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"gallery-status"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"gallery-status"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"gallery-status"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(Some(c"Border"), Some(c"gallery-status"), surface_material);

    // Additional surfaces.
    style_rgba(
        Some(c"Border"),
        Some(c"segmented"),
        R_COLOR_PANEL,
        p.segmented_bg.with_alpha(subtle_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"segmented"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"segmented"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_material(Some(c"Border"), Some(c"segmented"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"divider"),
        R_COLOR_PANEL,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"divider"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );

    style_color(
        Some(c"Border"),
        Some(c"notice"),
        R_COLOR_PANEL,
        if dark { 0x1D2332 } else { 0xEEF4FF },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"notice"),
        R_COLOR_BORDER,
        if dark { 0x2F3A52 } else { 0xC9D8EE },
        border_alpha,
    );
    style_metric(
        Some(c"Border"),
        Some(c"notice"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_material(Some(c"Border"), Some(c"notice"), surface_material);

    style_color(
        Some(c"Border"),
        Some(c"notice-card"),
        R_COLOR_PANEL,
        if dark { 0x1B2230 } else { 0xF2F7FF },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"notice-card"),
        R_COLOR_BORDER,
        if dark { 0x2F3E56 } else { 0xCCDCEF },
        border_alpha,
    );
    style_metric(
        Some(c"Border"),
        Some(c"notice-card"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(Some(c"Border"), Some(c"notice-card"), surface_material);

    style_color(
        Some(c"Border"),
        Some(c"notice-card-warning"),
        R_COLOR_PANEL,
        if dark { 0x241F17 } else { 0xFFF7E6 },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"notice-card-warning"),
        R_COLOR_BORDER,
        if dark { 0x4A3A20 } else { 0xE8CE9A },
        border_alpha,
    );
    style_metric(
        Some(c"Border"),
        Some(c"notice-card-warning"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(
        Some(c"Border"),
        Some(c"notice-card-warning"),
        surface_material,
    );

    style_rgba(
        Some(c"Border"),
        Some(c"context-pill"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(subtle_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"context-pill"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"context-pill"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_material(Some(c"Border"), Some(c"context-pill"), clear_glass_material);

    style_color(
        Some(c"Border"),
        Some(c"limit-callout"),
        R_COLOR_PANEL,
        if dark { 0x241F17 } else { 0xFFF7E6 },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"limit-callout"),
        R_COLOR_BORDER,
        if dark { 0x4A3A20 } else { 0xE8CE9A },
        border_alpha,
    );
    style_metric(
        Some(c"Border"),
        Some(c"limit-callout"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(Some(c"Border"), Some(c"limit-callout"), surface_material);

    style_color(
        Some(c"Border"),
        Some(c"error-card"),
        R_COLOR_PANEL,
        if dark { 0x261B1D } else { 0xFFF1F2 },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"error-card"),
        R_COLOR_BORDER,
        if dark { 0x52282E } else { 0xE9B8BC },
        border_alpha,
    );
    style_metric(
        Some(c"Border"),
        Some(c"error-card"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_material(Some(c"Border"), Some(c"error-card"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"diff-card"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"diff-card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-card"),
        R_METRIC_CORNER_RADIUS,
        10.0,
    );
    style_material(Some(c"Border"), Some(c"diff-card"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"diff-file-header"),
        R_COLOR_PANEL,
        p.diff_bar.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"diff-file-header"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-file-header"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );

    style_rgba(
        Some(c"Border"),
        Some(c"diff-code"),
        R_COLOR_PANEL,
        p.code.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"diff-code"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-code"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );

    style_color(
        Some(c"Border"),
        Some(c"diff-hunk"),
        R_COLOR_PANEL,
        0x388BFD,
        0.12,
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-hunk"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"diff-line-add"),
        R_COLOR_PANEL,
        0x2EA043,
        if dark { 0.15 } else { 0.12 },
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-line-add"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"diff-line-del"),
        R_COLOR_PANEL,
        0xF85149,
        if dark { 0.15 } else { 0.12 },
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-line-del"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"diff-word-add"),
        R_COLOR_PANEL,
        0x2EA043,
        if dark { 0.34 } else { 0.26 },
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-word-add"),
        R_METRIC_CORNER_RADIUS,
        2.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"diff-word-del"),
        R_COLOR_PANEL,
        0xF85149,
        if dark { 0.34 } else { 0.26 },
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-word-del"),
        R_METRIC_CORNER_RADIUS,
        2.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"diff-line-ctx"),
        R_COLOR_PANEL,
        0x000000,
        0.0,
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-line-ctx"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"diff-line-note"),
        R_COLOR_PANEL,
        p.diff_bar,
    );
    style_metric(
        Some(c"Border"),
        Some(c"diff-line-note"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );

    style_rgba(
        Some(c"Border"),
        Some(c"provider-card"),
        R_COLOR_PANEL,
        p.elevated.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"provider-card"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"provider-card"),
        R_METRIC_CORNER_RADIUS,
        12.0,
    );
    style_material(Some(c"Border"), Some(c"provider-card"), surface_material);

    style_rgba(
        Some(c"Border"),
        Some(c"pill-meta"),
        R_COLOR_PANEL,
        p.control_surface.with_alpha(subtle_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"pill-meta"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"pill-meta"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_material(Some(c"Border"), Some(c"pill-meta"), clear_glass_material);

    style_rgba(
        Some(c"Border"),
        Some(c"status-pill"),
        R_COLOR_PANEL,
        p.control_surface.with_alpha(subtle_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"status-pill"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_color(
        Some(c"Border"),
        Some(c"status-ready"),
        R_COLOR_PANEL,
        if dark { 0x1A2E21 } else { 0xDCFCE7 },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"status-ready"),
        R_COLOR_BORDER,
        if dark { 0x2E5A36 } else { 0x86EFAC },
        border_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"status-error"),
        R_COLOR_PANEL,
        if dark { 0x2D1C20 } else { 0xFEE2E2 },
        card_alpha,
    );
    style_color(
        Some(c"Border"),
        Some(c"status-error"),
        R_COLOR_BORDER,
        if dark { 0x5C2B33 } else { 0xFCA5A5 },
        border_alpha,
    );
    style_rgba(
        Some(c"Border"),
        Some(c"status-neutral"),
        R_COLOR_PANEL,
        p.control_surface.with_alpha(subtle_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"status-neutral"),
        R_COLOR_BORDER,
        p.control_border.with_alpha(border_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"code-surface"),
        R_COLOR_PANEL,
        p.code.with_alpha(card_alpha),
    );
    style_rgba(
        Some(c"Border"),
        Some(c"code-surface"),
        R_COLOR_BORDER,
        p.border.with_alpha(border_alpha),
    );
    style_metric(
        Some(c"Border"),
        Some(c"code-surface"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );

    // Shared button styles.
    style_color(
        Some(c"Button"),
        Some(c"segment"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"segment"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"segment"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"segment"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(Some(c"Button"), Some(c"segment"), R_COLOR_TEXT, p.secondary);
    style_rgba(
        Some(c"Button"),
        Some(c"segment"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"segment"),
        R_METRIC_CONTROL_HEIGHT,
        26.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"segment"),
        R_METRIC_CORNER_RADIUS,
        6.0,
    );
    style_metric(Some(c"Button"), Some(c"segment"), R_METRIC_PADDING_X, 6.0);
    style_metric(Some(c"Button"), Some(c"segment"), R_METRIC_PADDING_Y, 4.0);

    // Active segmented / nav button (must follow the base `segment` and `chip` rules).
    style_rgba(
        Some(c"Button"),
        Some(c"active"),
        R_COLOR_CONTROL,
        p.active_segment,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"active"),
        R_COLOR_CONTROL_HOVERED,
        p.active_segment_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"active"),
        R_COLOR_CONTROL_PRESSED,
        p.active_segment_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"active"),
        R_COLOR_CONTROL_BORDER,
        p.control_border,
    );
    style_rgba(Some(c"Button"), Some(c"active"), R_COLOR_TEXT, p.text);

    // The palette's highlighted row, like the sidebar's open thread.
    for color in [
        R_COLOR_CONTROL,
        R_COLOR_CONTROL_HOVERED,
        R_COLOR_CONTROL_PRESSED,
        R_COLOR_CONTROL_BORDER,
    ] {
        style_rgba(Some(c"Button"), Some(c"chosen"), color, p.selected_surface);
    }
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-active"),
        R_COLOR_CONTROL,
        p.accent.with_alpha(0.20),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-active"),
        R_COLOR_CONTROL_HOVERED,
        p.accent.with_alpha(0.26),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-active"),
        R_COLOR_CONTROL_PRESSED,
        p.accent.with_alpha(0.32),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-active"),
        R_COLOR_CONTROL_BORDER,
        p.accent.with_alpha(0.65),
    );
    style_rgba(
        Some(c"Button"),
        Some(c"gallery-active"),
        R_COLOR_TEXT,
        p.text,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_CONTROL,
        p.accent,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_CONTROL_HOVERED,
        p.accent_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_CONTROL_PRESSED,
        p.accent_pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_ACCENT,
        p.accent,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_ACCENT_HOVERED,
        p.accent_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_ACCENT_PRESSED,
        p.accent_pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_ACCENT_TEXT,
        p.accent_text,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_COLOR_TEXT,
        p.accent_text,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_METRIC_CONTROL_HEIGHT,
        32.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_METRIC_PADDING_X,
        12.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-primary"),
        R_METRIC_PADDING_Y,
        6.0,
    );
    style_material(Some(c"Button"), Some(c"btn-primary"), accent_glass_material);

    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_CONTROL,
        p.control_surface,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_CONTROL_BORDER,
        p.control_border,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_TEXT,
        p.text,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_COLOR_TEXT_DISABLED,
        p.disabled,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_METRIC_CONTROL_HEIGHT,
        32.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_METRIC_PADDING_X,
        12.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-secondary"),
        R_METRIC_PADDING_Y,
        6.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_COLOR_CONTROL,
        if dark { 0x2D1C20 } else { 0xFEE2E2 },
        card_alpha,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_COLOR_CONTROL_HOVERED,
        if dark { 0x3E2328 } else { 0xFECACA },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_COLOR_CONTROL_PRESSED,
        if dark { 0x4C2930 } else { 0xFCA5A5 },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_COLOR_CONTROL_BORDER,
        if dark { 0x5C2B33 } else { 0xFCA5A5 },
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_COLOR_TEXT,
        if dark { 0xFF8B86 } else { 0xB91C1C },
        1.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_METRIC_CONTROL_HEIGHT,
        32.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_METRIC_PADDING_X,
        12.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-danger"),
        R_METRIC_PADDING_Y,
        6.0,
    );

    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_CONTROL,
        0xB45309,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_CONTROL_HOVERED,
        0xD97706,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_CONTROL_PRESSED,
        0x92400E,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_CONTROL_BORDER,
        0xF59E0B,
        0.45,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_ACCENT,
        0xB45309,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_ACCENT_HOVERED,
        0xD97706,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_ACCENT_PRESSED,
        0x92400E,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_ACCENT_TEXT,
        0xFFFFFF,
        1.0,
    );
    style_color(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_COLOR_TEXT,
        0xFFFFFF,
        1.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-limit"),
        R_METRIC_PADDING_X,
        12.0,
    );
    style_metric(Some(c"Button"), Some(c"btn-limit"), R_METRIC_PADDING_Y, 4.0);

    style_metric(
        Some(c"Button"),
        Some(c"btn-pill"),
        R_METRIC_CONTROL_HEIGHT,
        28.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"btn-pill"),
        R_METRIC_CORNER_RADIUS,
        999.0,
    );
    style_metric(Some(c"Button"), Some(c"btn-pill"), R_METRIC_PADDING_X, 12.0);
    style_metric(Some(c"Button"), Some(c"btn-pill"), R_METRIC_PADDING_Y, 4.0);

    style_color(
        Some(c"Button"),
        Some(c"picker-row"),
        R_COLOR_CONTROL,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"picker-row"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"picker-row"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_color(
        Some(c"Button"),
        Some(c"picker-row"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(Some(c"Button"), Some(c"picker-row"), R_COLOR_TEXT, p.text);
    style_metric(
        Some(c"Button"),
        Some(c"picker-row"),
        R_METRIC_CONTROL_HEIGHT,
        34.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"picker-row"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"picker-row"),
        R_METRIC_PADDING_X,
        10.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"picker-row"),
        R_METRIC_PADDING_Y,
        8.0,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"picker-row-selected"),
        R_COLOR_CONTROL,
        p.selected_surface,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"picker-row-selected"),
        R_COLOR_CONTROL_HOVERED,
        p.selected_hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"picker-row-selected"),
        R_COLOR_CONTROL_PRESSED,
        p.selected_hover,
    );
    style_color(
        Some(c"Button"),
        Some(c"picker-row-selected"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"picker-row-selected"),
        R_COLOR_TEXT,
        p.selected_text,
    );

    // A model picker row marked hidden (dimmed), and its favorite star (amber).
    style_rgba(Some(c"Button"), Some(c"row-hidden"), R_COLOR_TEXT, p.muted);
    style_rgba(
        Some(c"Button"),
        Some(c"favorite-on"),
        R_COLOR_TEXT,
        p.warning,
    );

    style_rgba(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_COLOR_CONTROL,
        p.control_surface,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_COLOR_CONTROL_HOVERED,
        p.hover,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_COLOR_CONTROL_PRESSED,
        p.pressed,
    );
    style_rgba(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_COLOR_CONTROL_BORDER,
        p.control_border,
    );
    style_rgba(Some(c"Button"), Some(c"pill-menu"), R_COLOR_TEXT, p.text);
    style_metric(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_METRIC_CONTROL_HEIGHT,
        30.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_METRIC_CORNER_RADIUS,
        8.0,
    );
    style_metric(
        Some(c"Button"),
        Some(c"pill-menu"),
        R_METRIC_PADDING_X,
        10.0,
    );
    style_metric(Some(c"Button"), Some(c"pill-menu"), R_METRIC_PADDING_Y, 5.0);

    for (class, col) in [
        (c"usage-ok", p.success),
        (c"usage-warn", p.warning),
        (c"usage-high", p.danger),
    ] {
        style_rgba(Some(c"ProgressBar"), Some(class), R_COLOR_ACCENT, col);
        style_rgba(
            Some(c"ProgressBar"),
            Some(class),
            R_COLOR_TRACK,
            p.control_surface,
        );
    }

    // Search / borderless inputs.
    style_color(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_INPUT,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_BORDER,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_CONTROL_BORDER,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_FOCUS,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_TEXT,
        p.text,
    );
    style_rgba(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_COLOR_TEXT_PLACEHOLDER,
        p.muted,
    );
    style_metric(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_METRIC_CONTROL_HEIGHT,
        24.0,
    );
    style_metric(
        Some(c"TextInput"),
        Some(c"search-input"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );

    // Composer editor sits inside the composer card without its own frame.
    style_color(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_COLOR_INPUT,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_COLOR_BORDER,
        0x000000,
        0.0,
    );
    style_color(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_COLOR_FOCUS,
        0x000000,
        0.0,
    );
    style_rgba(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_COLOR_TEXT,
        p.text,
    );
    style_rgba(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_COLOR_TEXT_PLACEHOLDER,
        p.muted,
    );
    style_metric(
        Some(c"TextEditor"),
        Some(c"composer-editor"),
        R_METRIC_CORNER_RADIUS,
        0.0,
    );
}

struct Tokens {
    window: Rgba,
    sidebar: Rgba,
    toolbar: Rgba,
    elevated: Rgba,
    bubble: Rgba,
    diff_bar: Rgba,
    segmented_bg: Rgba,
    control_surface: Rgba,
    active_segment: Rgba,
    active_segment_hover: Rgba,
    hover: Rgba,
    pressed: Rgba,
    border: Rgba,
    control_border: Rgba,
    text: Rgba,
    secondary: Rgba,
    muted: Rgba,
    disabled: Rgba,
    code: Rgba,
    accent: Rgba,
    accent_hover: Rgba,
    accent_pressed: Rgba,
    accent_text: Rgba,
    link: Rgba,
    selected_surface: Rgba,
    selected_hover: Rgba,
    selected_text: Rgba,
    selected_detail: Rgba,
    success: Rgba,
    warning: Rgba,
    danger: Rgba,
}

impl Tokens {
    fn from_active_theme(dark: bool, glass: bool) -> Self {
        let fallback_window = Rgba::from_hex(if dark { 0x16171B } else { 0xF5F6F8 }, 1.0);
        let raw_window = read_color(R_COLOR_WINDOW);
        let window = if raw_window.a < 0.05 {
            fallback_window
        } else {
            raw_window.over(fallback_window)
        };

        let raw_panel = read_color(R_COLOR_PANEL);
        let panel = if raw_panel.a < 0.05 {
            window.mix(
                Rgba::from_hex(if dark { 0xFFFFFF } else { 0x000000 }, 1.0),
                if dark { 0.06 } else { 0.02 },
            )
        } else {
            raw_panel.over(window)
        };

        let control = read_color(R_COLOR_CONTROL).over(panel);
        let hover = read_color(R_COLOR_CONTROL_HOVERED).over(panel);
        let pressed = read_color(R_COLOR_CONTROL_PRESSED).over(panel);
        let border = read_color(R_COLOR_BORDER).over(window);
        let control_border = read_color(R_COLOR_CONTROL_BORDER).over(panel);
        let text = read_color(R_COLOR_TEXT).with_alpha(1.0);
        let muted = read_color(R_COLOR_TEXT_PLACEHOLDER).over(panel);
        let disabled = read_color(R_COLOR_TEXT_DISABLED).over(panel);
        let secondary = text.mix(muted, 0.45).with_alpha(1.0);
        let code = read_color(R_COLOR_CODE).over(panel);
        let accent = read_color(R_COLOR_ACCENT).over(panel);
        let accent_hover = read_color(R_COLOR_ACCENT_HOVERED).over(panel);
        let accent_pressed = read_color(R_COLOR_ACCENT_PRESSED).over(panel);
        let accent_text = accent.contrast_text();
        let link = read_color(R_COLOR_LINK).over(panel);
        let success = read_color(R_COLOR_SUCCESS).over(panel);
        let warning = read_color(R_COLOR_WARNING).over(panel);
        let danger = read_color(R_COLOR_DANGER).over(panel);

        // Derive sidebar and toolbar from window/panel so light themes never get a dark header.
        let sidebar = window
            .mix(
                Rgba::from_hex(if dark { 0x000000 } else { 0x000000 }, 1.0),
                if dark { 0.14 } else { 0.04 },
            )
            .with_alpha(1.0);
        let toolbar = window.mix(panel, 0.35).with_alpha(1.0);
        // The text's own colour at 7%: neutral, whatever the accent.
        let bubble = window
            .mix(
                Rgba::from_hex(if dark { 0xFFFFFF } else { 0x000000 }, 1.0),
                0.07,
            )
            .with_alpha(1.0);
        let diff_bar = window.mix(panel, 0.55).with_alpha(1.0);
        let segmented_bg = window
            .mix(
                Rgba::from_hex(if dark { 0x000000 } else { 0x000000 }, 1.0),
                if dark { 0.20 } else { 0.06 },
            )
            .with_alpha(1.0);
        let active_segment = if dark {
            panel.mix(Rgba::from_hex(0xFFFFFF, 1.0), 0.10)
        } else {
            Rgba::from_hex(0xFFFFFF, 1.0)
        };
        let active_segment_hover = active_segment.mix(hover, 0.45);

        let selected_surface = if glass {
            accent.with_alpha(if dark { 0.38 } else { 0.24 })
        } else {
            panel
                .mix(accent, if dark { 0.30 } else { 0.18 })
                .with_alpha(1.0)
        };
        let selected_hover = if glass {
            accent.with_alpha(if dark { 0.48 } else { 0.32 })
        } else {
            panel
                .mix(accent, if dark { 0.38 } else { 0.26 })
                .with_alpha(1.0)
        };
        let selected_bg_opaque = selected_surface.over(sidebar);
        let selected_text = selected_bg_opaque.contrast_text();
        let selected_detail = selected_text.mix(selected_bg_opaque, 0.28).with_alpha(1.0);

        Self {
            window,
            sidebar,
            toolbar,
            elevated: panel,
            bubble,
            diff_bar,
            segmented_bg,
            control_surface: control,
            active_segment,
            active_segment_hover,
            hover,
            pressed,
            border,
            control_border,
            text,
            secondary,
            muted,
            disabled,
            code,
            accent,
            accent_hover,
            accent_pressed,
            accent_text,
            link,
            selected_surface,
            selected_hover,
            selected_text,
            selected_detail,
            success,
            warning,
            danger,
        }
    }
}
