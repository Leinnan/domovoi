//! Spacing, sizes, typography, and layout constants for Domovoi Desktop.

pub const XXS: f32 = 2.0;
pub const XS: f32 = 4.0;
pub const TIGHT: f32 = 6.0;
pub const S: f32 = 8.0;
pub const M: f32 = 12.0;
pub const L: f32 = 16.0;
pub const XL: f32 = 24.0;
pub const XXL: f32 = 32.0;

pub const ROW_PAD: [f32; 2] = [6.0, S];
/// Tight row padding for dense 2-line sidebar rows (~44 px total height).
pub const SIDEBAR_ROW_PAD: [f32; 2] = [5.0, S];
/// Pills and badges: "1 running", "Plan".
pub const CAPSULE_PAD: [f32; 2] = [XXS, TIGHT];
/// Micro-pills (`CC`, `CX`, `#42`, compact `Plan`) that never inflate a caption line.
pub const MICRO_CAPSULE_PAD: [f32; 2] = [1.0, 5.0];
/// Coloured banners inside a page (errors, notices).
pub const BANNER_PAD: [f32; 2] = [TIGHT, M];
pub const KBD_PAD: [f32; 2] = [1.0, 5.0];
pub const TOOLTIP_PAD: [f32; 2] = [XS, S];
pub const ROW_PAD_TALL: [f32; 2] = [8.0, S];
pub const BUTTON_PAD: [f32; 2] = [6.0, M];
pub const SMALL_BUTTON_PAD: [f32; 2] = [4.0, S];
pub const CHIP_PAD: [f32; 2] = [4.0, 10.0];
pub const INPUT_PAD: [f32; 2] = [8.0, M];
/// Compact single-line input padding aligned to `CONTROL_H` (28 px).
pub const COMPACT_INPUT_PAD: [f32; 2] = [5.0, S];
pub const INDENT: f32 = 14.0;
pub const ICON_GAP: f32 = 6.0;

pub const CARD_PAD: f32 = L;
pub const CARD_PAD_COMPACT: f32 = M;
pub const CHROME_PAD_X: f32 = M;
pub const CONTENT_GUTTER: f32 = XL;
pub const SECTION_GAP: f32 = M;
/// Project avatar tile size in sidebar status rows (fits 44 px rows crisply).
pub const SIDEBAR_AVATAR: f32 = 22.0;
/// Compact status dot gutter width in Project grouping.
pub const SIDEBAR_DOT_COL: f32 = 10.0;
/// Left indent for nested project thread lists.
pub const SIDEBAR_PROJECT_INDENT: f32 = S;
/// Width of the label column in two-column forms.
pub const FORM_LABEL_W: f32 = 110.0;

/// Dialog widths: confirmations, forms, editors. A dialog never grows past
/// the window less `XL` each side (`widgets::dialog_frame`).
pub const DIALOG_S: f32 = 380.0;
pub const DIALOG_M: f32 = 480.0;
pub const DIALOG_L: f32 = 580.0;
/// Context menus and short pickers.
pub const MENU_W: f32 = 340.0;
/// The command palette.
pub const PALETTE_W: f32 = 620.0;
pub const PALETTE_MAX_HEIGHT: f32 = 500.0;
/// Tall dialogs with a scrolling body (issue picker, pull request sheet).
pub const SHEET_MAX_HEIGHT: f32 = 560.0;
pub const SETTINGS_W: f32 = 920.0;
pub const SETTINGS_H: f32 = 660.0;

pub const RADIUS_SMALL: f32 = 4.0;
pub const RADIUS_MEDIUM: f32 = 6.0;
pub const RADIUS_CHIP: f32 = 8.0;
pub const RADIUS_CARD: f32 = 12.0;
pub const RADIUS_BUBBLE: f32 = 16.0;
pub const RADIUS_PILL: f32 = 999.0;
/// App and server icons shown as a rounded square.
pub const RADIUS_ICON: f32 = 10.0;

pub const TEXT_CAPTION: f32 = 11.0;
pub const TEXT_SMALL: f32 = 12.0;
pub const TEXT_UI: f32 = 13.0;
pub const TEXT_BODY: f32 = 14.0;
pub const TEXT_CODE: f32 = 12.0;
pub const TEXT_TITLE: f32 = 18.0;
/// Headline numbers (usage totals).
pub const TEXT_DISPLAY: f32 = 22.0;

pub const ICON_XS: f32 = 12.0;
pub const ICON_SMALL: f32 = 14.0;
pub const ICON: f32 = 16.0;
pub const ICON_LARGE: f32 = 20.0;
/// The icon of an empty or loading state.
pub const EMPTY_ICON: f32 = 32.0;
/// Status dots (connection, unread).
pub const DOT: f32 = 7.0;
/// Height of every control in the top bar.
pub const CONTROL_H: f32 = 28.0;

/// Scrollbar thickness: overlay style, and "always shown" style.
pub const SCROLLBAR: f32 = 6.0;
pub const SCROLLBAR_ALWAYS: f32 = 9.0;

/// Interaction overlays, as alpha of the text colour over the control.
pub const HOVER_A: f32 = 0.06;
pub const PRESSED_A: f32 = 0.11;
/// Disabled controls fade to this alpha.
pub const DISABLED_A: f32 = 0.38;
/// Modal backdrop darkness: a light page needs less to recede.
pub const BACKDROP_A_DARK: f32 = 0.55;
pub const BACKDROP_A_LIGHT: f32 = 0.32;
/// Popover shadow darkness.
pub const SHADOW_A_DARK: f32 = 0.40;
pub const SHADOW_A_LIGHT: f32 = 0.14;

/// Desktop layout geometry.
pub const TOP_BAR: f32 = 42.0;
pub const SUB_BAR_HEIGHT: f32 = 44.0;
pub const STATUS_BAR: f32 = 28.0;
pub const SIDEBAR_DEFAULT: f32 = 280.0;
pub const SIDEBAR_MIN: f32 = 210.0;
pub const SIDEBAR_MAX: f32 = 420.0;
pub const PANEL_DEFAULT: f32 = 440.0;
pub const PANEL_MIN: f32 = 280.0;
pub const PANEL_MAX: f32 = 820.0;
pub const TRANSCRIPT_MAX_WIDTH: f32 = 900.0;
/// Your own messages wrap before this width.
pub const BUBBLE_MAX_WIDTH: f32 = 680.0;
/// Centred single-purpose columns (new thread, connect).
pub const FOCUS_COLUMN_WIDTH: f32 = 640.0;
/// Wide pages (usage) stop growing here.
pub const PAGE_MAX_WIDTH: f32 = 1100.0;
/// The main column never gets narrower than this; panes give way first.
pub const MAIN_MIN: f32 = 440.0;
/// Below this window width, list/detail pages show one pane at a time.
pub const NARROW_BREAKPOINT: f32 = 1050.0;
/// The list beside a detail pane (pull requests, issues).
pub const LIST_PANE_WIDTH: f32 = 340.0;
/// Pointer target of the pane resize handles.
pub const RESIZE_HIT: f32 = 7.0;

/// User-adjustable UI/transcript text scale bounds.
pub const TEXT_DEFAULT: f32 = 14.0;
pub const TEXT_MIN: f32 = 12.0;
pub const TEXT_MAX: f32 = 18.0;
