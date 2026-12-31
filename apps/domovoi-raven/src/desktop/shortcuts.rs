//! Keyboard commands for image controls and the full-pane viewer.
//!
//! The viewer table is also the source for its visible hints, so a shortcut
//! cannot change without the instruction changing with it.

use raven::*;

/// The key of the app's commands: Command on a Mac, Control elsewhere.
pub const COMMAND: u32 = if cfg!(target_os = "macos") {
    R_MOD_SUPER as u32
} else {
    R_MOD_CTRL as u32
};

/// A shortcut as this platform writes it: `⌘⇧A`, or `Ctrl+Shift+A`.
pub fn keys(shortcut: &str) -> String {
    if cfg!(target_os = "macos") {
        shortcut.to_owned()
    } else {
        spelled(shortcut)
    }
}

fn spelled(shortcut: &str) -> String {
    shortcut
        .replace('⌘', "Ctrl+")
        .replace('⇧', "Shift+")
        .replace('⌥', "Alt+")
        .replace('↩', "Enter")
        .replace('⇥', "Tab")
}

/// A command that works wherever the keyboard is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    /// Opens the palette in this mode.
    Palette(&'static str),
    TogglePanel,
    Panel(&'static str),
    Scratch,
    FindNext(bool),
    ReloadThread,
    Refresh,
    /// To your previous (-1) or next (1) message.
    StepMessage(i32),
}

pub fn app_command(key: i32, modifiers: u32) -> Option<AppCommand> {
    let shift = COMMAND | R_MOD_SHIFT as u32;
    let option = COMMAND | R_MOD_ALT as u32;
    // Control-Alt-arrow moves between workspaces on Linux and Windows' tools.
    let step = if cfg!(target_os = "macos") {
        option
    } else {
        R_MOD_ALT as u32
    };
    Some(match key {
        R_KEY_K if modifiers == COMMAND => AppCommand::Palette("commands"),
        R_KEY_P if modifiers == COMMAND => AppCommand::Palette("files"),
        R_KEY_F if modifiers == option => AppCommand::Palette("content"),
        R_KEY_J if modifiers == COMMAND => AppCommand::TogglePanel,
        R_KEY_D if modifiers == shift => AppCommand::Panel("diff"),
        R_KEY_A if modifiers == shift => AppCommand::Panel("artifacts"),
        R_KEY_T if modifiers == shift => AppCommand::Panel("terminal"),
        R_KEY_E if modifiers == shift => AppCommand::Panel("files"),
        R_KEY_G if modifiers == option => AppCommand::Panel("git"),
        R_KEY_N if modifiers == shift => AppCommand::Scratch,
        R_KEY_G if modifiers == COMMAND => AppCommand::FindNext(true),
        R_KEY_G if modifiers == shift => AppCommand::FindNext(false),
        R_KEY_R if modifiers == COMMAND => AppCommand::ReloadThread,
        R_KEY_R if modifiers == shift => AppCommand::Refresh,
        R_KEY_UP if modifiers == step => AppCommand::StepMessage(-1),
        R_KEY_DOWN if modifiers == step => AppCommand::StepMessage(1),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerCommand {
    Step(i32),
    First,
    Last,
    ZoomStep(i32),
    Fit,
    Actual,
    Pan(i32, i32),
    Close,
}

pub const VIEWER_HINTS: &str = "← → Navigate · + − Zoom · 0 Fit · 1 Actual size · Esc Close";

fn no_command_modifiers(modifiers: u32) -> bool {
    modifiers & (R_MOD_SUPER | R_MOD_CTRL | R_MOD_ALT) as u32 == 0
}

/// Unmodified keys control the viewer; modified app shortcuts pass through.
/// Plus is Equal with Shift on most layouts, so the shift is accepted for it.
pub fn viewer_command(key: i32, modifiers: u32) -> Option<ViewerCommand> {
    if !no_command_modifiers(modifiers) {
        return None;
    }
    let shift = modifiers == R_MOD_SHIFT as u32;
    match key {
        R_KEY_LEFT if modifiers == 0 => Some(ViewerCommand::Step(-1)),
        R_KEY_RIGHT if modifiers == 0 => Some(ViewerCommand::Step(1)),
        R_KEY_LEFT if shift => Some(ViewerCommand::Pan(-10, 0)),
        R_KEY_RIGHT if shift => Some(ViewerCommand::Pan(10, 0)),
        R_KEY_UP if shift => Some(ViewerCommand::Pan(0, -10)),
        R_KEY_DOWN if shift => Some(ViewerCommand::Pan(0, 10)),
        R_KEY_HOME if modifiers == 0 => Some(ViewerCommand::First),
        R_KEY_END if modifiers == 0 => Some(ViewerCommand::Last),
        R_KEY_EQUAL | R_KEY_KP_ADD if modifiers == 0 || shift => Some(ViewerCommand::ZoomStep(1)),
        R_KEY_MINUS | R_KEY_KP_SUBTRACT if modifiers == 0 => Some(ViewerCommand::ZoomStep(-1)),
        R_KEY_0 if modifiers == 0 => Some(ViewerCommand::Fit),
        R_KEY_1 if modifiers == 0 => Some(ViewerCommand::Actual),
        R_KEY_ESCAPE if modifiers == 0 => Some(ViewerCommand::Close),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusMove {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

pub fn focus_move(key: i32, modifiers: u32) -> Option<FocusMove> {
    if modifiers != 0 {
        return None;
    }
    match key {
        R_KEY_LEFT => Some(FocusMove::Left),
        R_KEY_RIGHT => Some(FocusMove::Right),
        R_KEY_UP => Some(FocusMove::Up),
        R_KEY_DOWN => Some(FocusMove::Down),
        R_KEY_HOME => Some(FocusMove::First),
        R_KEY_END => Some(FocusMove::Last),
        _ => None,
    }
}

pub type FocusRect = (f32, f32, f32, f32);

fn center(rect: FocusRect) -> (f32, f32) {
    (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0)
}

/// Chooses the nearest control in the requested direction from their laid-out
/// rectangles. DOM order is left-to-right, top-to-bottom, so Home and End are
/// unambiguous even when a gallery wraps onto several rows.
pub fn next_focus(rects: &[FocusRect], current: usize, movement: FocusMove) -> Option<usize> {
    if rects.is_empty() || current >= rects.len() {
        return None;
    }
    match movement {
        FocusMove::First => return Some(0),
        FocusMove::Last => return Some(rects.len() - 1),
        _ => {}
    }
    let (cx, cy) = center(rects[current]);
    let current_rect = rects[current];
    let current_bounds = (
        current_rect.0,
        current_rect.1,
        current_rect.0 + current_rect.2,
        current_rect.1 + current_rect.3,
    );
    let mut best: Option<(usize, f32)> = None;
    let mut in_band: Option<(usize, f32)> = None;
    for (index, &rect) in rects.iter().enumerate() {
        if index == current {
            continue;
        }
        let (x, y) = center(rect);
        let (dx, dy) = (x - cx, y - cy);
        let (axis, across, overlap) = match movement {
            FocusMove::Left if dx < -0.5 => {
                let overlap = current_bounds.3.min(rect.1 + rect.3) - current_bounds.1.max(rect.1);
                (-dx, dy.abs(), overlap > 0.5)
            }
            FocusMove::Right if dx > 0.5 => {
                let overlap = current_bounds.3.min(rect.1 + rect.3) - current_bounds.1.max(rect.1);
                (dx, dy.abs(), overlap > 0.5)
            }
            FocusMove::Up if dy < -0.5 => {
                let overlap = current_bounds.2.min(rect.0 + rect.2) - current_bounds.0.max(rect.0);
                (-dy, dx.abs(), overlap > 0.5)
            }
            FocusMove::Down if dy > 0.5 => {
                let overlap = current_bounds.2.min(rect.0 + rect.2) - current_bounds.0.max(rect.0);
                (dy, dx.abs(), overlap > 0.5)
            }
            _ => continue,
        };
        // Prefer a neighbour in the same row or column. Only when there is
        // none in that band do we fall back to the nearest diagonal control.
        let score = axis + across * 0.35;
        if overlap && in_band.is_none_or(|(_, previous)| score < previous) {
            in_band = Some((index, score));
        }
        if best.is_none_or(|(_, previous)| score < previous) {
            best = Some((index, score));
        }
    }
    let best = in_band.or(best);
    best.map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_commands_tell_shift_and_option_apart() {
        let shift = COMMAND | R_MOD_SHIFT as u32;
        let option = COMMAND | R_MOD_ALT as u32;
        assert_eq!(
            app_command(R_KEY_G, COMMAND),
            Some(AppCommand::FindNext(true))
        );
        assert_eq!(
            app_command(R_KEY_G, shift),
            Some(AppCommand::FindNext(false))
        );
        assert_eq!(app_command(R_KEY_G, option), Some(AppCommand::Panel("git")));
        assert_eq!(
            app_command(R_KEY_K, COMMAND),
            Some(AppCommand::Palette("commands"))
        );
        assert_eq!(app_command(R_KEY_UP, 0), None);
        assert_eq!(app_command(R_KEY_K, 0), None);
        assert_eq!(spelled("⌘⇧A"), "Ctrl+Shift+A");
    }

    #[test]
    fn viewer_navigation_is_unmodified_and_allows_shifted_plus() {
        assert_eq!(viewer_command(R_KEY_LEFT, 0), Some(ViewerCommand::Step(-1)));
        assert_eq!(viewer_command(R_KEY_LEFT, R_MOD_SUPER as u32), None);
        assert_eq!(
            viewer_command(R_KEY_EQUAL, R_MOD_SHIFT as u32),
            Some(ViewerCommand::ZoomStep(1))
        );
        assert_eq!(viewer_command(R_KEY_0, 0), Some(ViewerCommand::Fit));
        assert_eq!(viewer_command(R_KEY_1, 0), Some(ViewerCommand::Actual));
        assert_eq!(
            viewer_command(R_KEY_RIGHT, R_MOD_SHIFT as u32),
            Some(ViewerCommand::Pan(10, 0))
        );
        assert_eq!(viewer_command(R_KEY_ESCAPE, 0), Some(ViewerCommand::Close));
        assert_eq!(viewer_command(R_KEY_ESCAPE, R_MOD_SUPER as u32), None);
    }

    #[test]
    fn shifted_arrows_pan_instead_of_navigating() {
        assert_eq!(
            viewer_command(R_KEY_DOWN, R_MOD_SHIFT as u32),
            Some(ViewerCommand::Pan(0, 10))
        );
        assert_eq!(focus_move(R_KEY_DOWN, 0), Some(FocusMove::Down));
        assert_eq!(focus_move(R_KEY_DOWN, R_MOD_SHIFT as u32), None);
    }

    #[test]
    fn a_neighbour_below_does_not_steal_a_horizontal_move() {
        let rects = [
            (387.5, 110.498474, 257.33334, 160.83333),
            (648.8334, 110.498474, 257.33334, 160.83333),
            (910.1667, 110.498474, 257.33334, 160.83333),
            (387.5, 275.3318, 313.06912, 195.6682),
        ];
        assert_eq!(next_focus(&rects, 0, FocusMove::Right), Some(1));
    }

    #[test]
    fn wrapped_rows_move_by_direction() {
        // Three tiles on the first row, one beneath the first.
        let rects = [
            (0.0, 0.0, 100.0, 80.0),
            (104.0, 0.0, 100.0, 80.0),
            (208.0, 0.0, 100.0, 80.0),
            (0.0, 84.0, 100.0, 80.0),
        ];
        assert_eq!(next_focus(&rects, 0, FocusMove::Right), Some(1));
        assert_eq!(next_focus(&rects, 2, FocusMove::Left), Some(1));
        assert_eq!(next_focus(&rects, 2, FocusMove::Down), Some(3));
        assert_eq!(next_focus(&rects, 3, FocusMove::Up), Some(0));
        assert_eq!(next_focus(&rects, 2, FocusMove::First), Some(0));
        assert_eq!(next_focus(&rects, 0, FocusMove::Last), Some(3));
    }
}
