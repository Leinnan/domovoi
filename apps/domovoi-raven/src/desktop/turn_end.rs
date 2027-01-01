//! The lines the core puts around a finished turn: the one its work folds
//! under, and the one that closes it.

use domovoi_core::Event;
use domovoi_core::companion::CompanionLook;
use domovoi_core::view::{ItemView, RowMarkView, TurnEndView};
use jiff::{Timestamp, tz::TimeZone};
use raven::*;

use super::chat_metrics as metrics;
use super::icons;
use super::project_icons::IconTile;
use super::transcript::format_duration;
use super::ui::Action;
use super::widgets::*;

/// "Worked for 5m 04s", which opens what the turn did.
pub struct FoldHeader {
    pub root: Rid,
    chevron: Rid,
    label: Rid,
}

impl FoldHeader {
    pub fn new(id: &str, actions: &Actions, side: bool) -> Self {
        let root = panel(R_WIDGET_VBOX, 0.0);
        let button = add(
            root,
            empty_button(R_BUTTON_FLAT, actions, {
                let id = id.to_owned();
                move |_| Action::ToggleActivityGroup {
                    id: id.clone(),
                    side,
                }
            }),
        );
        class(button, "tool-summary");
        name(button, &format!("fold:{id}"));
        let row = add(button, panel(R_WIDGET_HBOX, 6.0));
        let chevron = icon(row, "chevron-right", 12.0);
        let label = fill(row, label("", metrics::STEP, false));
        class(label, "meta");
        unsafe {
            Rlabel_set_wrap(label, 0);
            Rslot_set_valign(chevron, R_VALIGN_CENTER);
            Rslot_set_valign(label, R_VALIGN_CENTER);
        }
        Self {
            root,
            chevron,
            label,
        }
    }

    pub fn update(&self, summary: &str, open: bool) {
        set_label(self.label, summary);
        set_icon(
            self.chevron,
            icons::texture(if open {
                "chevron-down"
            } else {
                "chevron-right"
            }),
        );
        let tip = if open {
            "Hide the work"
        } else {
            "Show the work"
        };
        unsafe {
            let button = Rwidget_get_child(self.root, 0);
            Rwidget_set_tooltip(button, string(tip).as_ptr());
            Rwidget_set_accessible_name(button, string(&format!("{summary}. {tip}")).as_ptr());
        }
    }
}

/// What stands above a row in a bot's chat: the day it starts, and who speaks.
pub struct MarkLine {
    pub root: Rid,
    day: Rid,
    speaker: Rid,
    picture: IconTile,
    name: Rid,
}

impl MarkLine {
    pub fn new() -> Self {
        let root = panel(R_WIDGET_VBOX, 6.0);
        padding(root, 0.0, 4.0);
        let day = add(root, label("", metrics::META, true));
        class(day, "meta");
        let speaker = add(root, panel(R_WIDGET_HBOX, 8.0));
        let picture = IconTile::sized(speaker, 22.0);
        let name = add(speaker, label("", metrics::STEP, true));
        class(name, "row-title");
        unsafe {
            Rslot_set_halign(day, R_HALIGN_CENTER);
            Rlabel_set_wrap(day, 0);
            Rlabel_set_wrap(name, 0);
            Rslot_set_valign(picture.root, R_VALIGN_CENTER);
            Rslot_set_valign(name, R_VALIGN_CENTER);
        }
        Self {
            root,
            day,
            speaker,
            picture,
            name,
        }
    }

    pub fn update(
        &mut self,
        mark: &RowMarkView,
        bot: Option<&(String, CompanionLook)>,
        dark: bool,
    ) {
        set_label(self.day, &mark.day_label);
        visible(self.day, !mark.day_label.is_empty());
        let speaks = bot.filter(|_| mark.bot_speaks);
        visible(self.speaker, speaks.is_some());
        if let Some((name, look)) = speaks {
            set_label(self.name, name);
            self.picture.show_bot(look, false, dark);
        }
    }
}

/// "Weekly digest · 12:00", in place of a message no person typed. Opens to
/// show it.
pub struct AskedLine {
    pub root: Rid,
    button: Rid,
    glyph: Rid,
    label: Rid,
}

impl AskedLine {
    pub fn new(id: &str, actions: &Actions, side: bool) -> Self {
        let root = panel(R_WIDGET_VBOX, 0.0);
        let id = format!("asked:{id}");
        let button = add(
            root,
            empty_button(R_BUTTON_FLAT, actions, {
                let id = id.clone();
                move |_| Action::ToggleActivityGroup {
                    id: id.clone(),
                    side,
                }
            }),
        );
        class(button, "tool-summary");
        name(button, &id);
        let row = add(button, panel(R_WIDGET_HBOX, 6.0));
        let glyph = icon(row, "refresh-cw", 12.0);
        let label = add(row, label("", metrics::META, false));
        class(label, "meta");
        unsafe {
            Rslot_set_halign(button, R_HALIGN_CENTER);
            Rlabel_set_wrap(label, 0);
            Rslot_set_valign(glyph, R_VALIGN_CENTER);
            Rslot_set_valign(label, R_VALIGN_CENTER);
        }
        Self {
            root,
            button,
            glyph,
            label,
        }
    }

    /// `dated`: the days have their own lines, so the time is enough.
    pub fn update(&self, mark: &RowMarkView, open: bool, dated: bool) {
        let who = match mark.origin_kind.as_str() {
            "thread" => format!("From {}", mark.origin_label),
            _ => mark.origin_label.clone(),
        };
        let when = if dated {
            clock(mark.origin_ms)
        } else {
            when_text(mark.origin_ms)
        };
        let text = match when {
            Some(when) => format!("{who} · {when}"),
            None => who,
        };
        set_label(self.label, &text);
        let glyph = match mark.origin_kind.as_str() {
            "automation" => "refresh-cw",
            "first" => "sparkles",
            "wait" => "bell",
            _ => "message-square",
        };
        set_icon(self.glyph, icons::texture(glyph));
        let tip = if open {
            "Hide what was asked"
        } else {
            "Show what was asked"
        };
        unsafe {
            Rwidget_set_tooltip(self.button, string(tip).as_ptr());
            Rwidget_set_accessible_name(self.button, string(&format!("{text}. {tip}")).as_ptr());
        }
    }
}

/// "12:00".
fn clock(ms: i64) -> Option<String> {
    let at = Timestamp::from_millisecond(ms).ok().filter(|_| ms > 0)?;
    Some(
        at.to_zoned(TimeZone::system())
            .strftime("%H:%M")
            .to_string(),
    )
}

/// "12:00", or "5 Dec 2026, 12:00" on another day.
fn when_text(ms: i64) -> Option<String> {
    let at = Timestamp::from_millisecond(ms).ok().filter(|_| ms > 0)?;
    let at = at.to_zoned(TimeZone::system());
    let today = Timestamp::now().to_zoned(TimeZone::system()).date();
    Some(if at.date() == today {
        at.strftime("%H:%M").to_string()
    } else {
        at.strftime("%-d %b %Y, %H:%M").to_string()
    })
}

/// The last line of a turn: its reply's buttons, the files it changed, when
/// it ran and for how long.
pub struct TurnEnd {
    pub root: Rid,
    /// The buttons, out of sight until the pointer or the keyboard is here.
    buttons: Rid,
    shown_buttons: bool,
    made_from: Option<(TurnEndView, bool)>,
}

impl TurnEnd {
    pub fn new(item: &ItemView) -> Self {
        let root = panel(R_WIDGET_VBOX, TIGHT);
        name(root, &format!("turn-end-{}", item.id));
        Self {
            root,
            buttons: R_INVALID_ID,
            shown_buttons: true,
            made_from: None,
        }
    }

    pub fn update(&mut self, item: &ItemView, files_open: bool, actions: &Actions, side: bool) {
        let Some(end) = item.turn_end.as_deref() else {
            return;
        };
        if self
            .made_from
            .as_ref()
            .is_some_and(|(made, open)| made == end && *open == files_open)
        {
            return;
        }
        self.made_from = Some((end.clone(), files_open));
        self.shown_buttons = true;
        unsafe { Rwidget_clear_children(self.root) };
        let line = add(self.root, panel(R_WIDGET_HBOX, SPACE_SM));
        if let Some(checkpoint) = end.checkpoint.as_ref().filter(|c| c.files_changed > 0) {
            let files = add(
                line,
                empty_button(R_BUTTON_FLAT, actions, {
                    let id = item.id.clone();
                    move |_| Action::ToggleTurnFiles {
                        id: id.clone(),
                        side,
                    }
                }),
            );
            class(files, "tool-summary");
            let count = count(checkpoint.files_changed as usize, "file");
            name(files, &format!("turn-files:{}", item.id));
            let row = add(files, panel(R_WIDGET_HBOX, 6.0));
            let chevron = icon(
                row,
                if files_open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                12.0,
            );
            unsafe {
                Rslot_set_valign(files, R_VALIGN_CENTER);
                Rslot_set_valign(chevron, R_VALIGN_CENTER);
                let tip = if files_open {
                    "Hide the files"
                } else {
                    "List the files"
                };
                Rwidget_set_tooltip(files, string(tip).as_ptr());
                Rwidget_set_accessible_name(
                    files,
                    string(&format!("{count} changed. {tip}")).as_ptr(),
                );
            }
            word(row, &count, metrics::META, "meta");
            changes(row, checkpoint.additions, checkpoint.deletions);
        }
        let time = time_text(end);
        if !time.is_empty() {
            word(line, &time, metrics::META, "meta");
        }

        // Last, so that hiding them leaves the files and the time at the edge.
        self.buttons = add(line, panel(R_WIDGET_HBOX, 2.0));
        unsafe { Rslot_set_valign(self.buttons, R_VALIGN_CENTER) };
        let mut any = false;
        let mut place = |glyph, action, tip: &str| {
            any = true;
            name(
                icon_button(
                    self.buttons,
                    "",
                    glyph,
                    24.0,
                    24.0,
                    actions,
                    action,
                    tip,
                    "icon-btn",
                ),
                &format!("turn-{glyph}:{}", item.id),
            );
        };
        if !end.reply_id.is_empty() {
            place(
                "copy",
                Action::CopyMessage {
                    id: end.reply_id.clone(),
                    side,
                },
                "Copy",
            );
            place(
                "clipboard-list",
                Action::CopyTurn {
                    id: item.id.clone(),
                    side,
                },
                "Copy turn",
            );
            if end.can_fork && !side {
                place(
                    "git-branch",
                    Action::core(Event::ForkFromItem {
                        item_id: end.reply_id.clone(),
                    }),
                    "Fork here",
                );
            }
            if !side {
                place(
                    "message-square",
                    Action::AskSideChat {
                        id: end.reply_id.clone(),
                        quote: None,
                    },
                    "Ask in side chat",
                );
            }
        }
        if let Some(checkpoint) = end.checkpoint.as_ref().filter(|c| c.can_revert) {
            any = true;
            let revert = Action::Confirm {
                title: "Revert to here?".into(),
                detail: format!(
                    "{}. Later changes and messages are discarded.",
                    checkpoint.label
                ),
                event: Box::new(Event::Revert {
                    checkpoint_id: checkpoint.id.clone(),
                }),
            };
            name(
                more_button(
                    self.buttons,
                    "More for this turn",
                    actions,
                    vec![("Revert to Here…".into(), revert)],
                ),
                &format!("turn-more:{}", item.id),
            );
        }
        visible(self.buttons, any);

        let Some(checkpoint) = end.checkpoint.as_ref().filter(|_| files_open) else {
            return;
        };
        let source = if checkpoint.diff_source.is_empty() {
            format!("turn:{}", checkpoint.turn_count)
        } else {
            checkpoint.diff_source.clone()
        };
        let list = add(self.root, panel(R_WIDGET_VBOX, 0.0));
        padding(list, SPACE_SM, 0.0);
        for file in &checkpoint.files {
            let source = source.clone();
            let open = add(
                list,
                empty_button(R_BUTTON_FLAT, actions, move |_| {
                    Action::OpenDiffSource(source.clone())
                }),
            );
            class(open, "tool-summary");
            unsafe {
                Rwidget_set_tooltip(open, c"Show the turn's diff".as_ptr());
                Rwidget_set_accessible_name(open, string(&file.path).as_ptr());
            }
            let row = add(open, panel(R_WIDGET_HBOX, 6.0));
            let glyph = icon(row, "file-text", 13.0);
            unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
            word(row, &file.path, metrics::META, "meta");
            changes(row, file.insertions, file.deletions);
        }
    }

    /// Shows the buttons, or keeps only their place.
    pub fn show_buttons(&mut self, show: bool) {
        if self.shown_buttons != show && self.buttons != R_INVALID_ID {
            self.shown_buttons = show;
            unsafe { Rwidget_set_opacity(self.buttons, if show { 1.0 } else { 0.0 }) };
        }
    }
}

fn changes(row: Rid, added: u32, removed: u32) {
    if added > 0 {
        word(row, &format!("+{added}"), metrics::META, "diff-add");
    }
    if removed > 0 {
        word(row, &format!("−{removed}"), metrics::META, "diff-del");
    }
}

/// "14:37 · 5m 4s", with the day when it is not today.
fn time_text(end: &TurnEndView) -> String {
    let mut parts = Vec::new();
    parts.extend(when_text(end.started_ms));
    if end.duration_ms > 0 {
        parts.push(format_duration(end.duration_ms.max(1000)));
    }
    parts.join(" · ")
}
