//! Diff hunks and lines, drawn the same way in the Changes pane and in an
//! opened edit action in the transcript.

use domovoi_core::view::{DiffFileView, DiffLineKind};
use raven::*;

use super::widgets::*;

/// Draws a file's diff body under `parent`. `wrap` lets long lines wrap within
/// the available width (the transcript); otherwise they keep their full width
/// and scroll sideways in the Changes pane.
pub fn file_body(parent: Rid, file: &DiffFileView, wrap: bool) {
    if let Some(info) = lfs_info(file) {
        let row = add(parent, panel(R_WIDGET_HBOX, 8.0));
        padding(row, 10.0, 8.0);
        let glyph = icon(row, "file-text", 13.0);
        let text = add(row, label(&info, 12.5, false));
        class(text, "muted");
        unsafe {
            Rslot_set_valign(glyph, R_VALIGN_CENTER);
            Rslot_set_valign(text, R_VALIGN_CENTER);
        }
        return;
    }
    if file.hunks.is_empty() {
        let row = add(parent, label("No textual changes", 12.5, false));
        class(row, "muted");
        padding(row, 10.0, 8.0);
        return;
    }
    let wrap_flag = i32::from(wrap);
    // The gutter is as wide as the file's last line number.
    let digits = file
        .hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .filter_map(|line| line.new_line.max(line.old_line))
        .max()
        .map_or(0, |last| last.to_string().len());
    let number = |line: Option<u32>| {
        format!(
            "{:>digits$}",
            line.map_or_else(String::new, |line| line.to_string())
        )
    };
    for hunk in &file.hunks {
        let hunk_row = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(hunk_row, "diff-hunk");
        unsafe { Rborder_set_padding(hunk_row, 10.0, 4.0, 10.0, 4.0) };
        let header = add(hunk_row, label(&hunk.header, 11.5, false));
        class(header, "diff-hunk-text");
        unsafe {
            Rlabel_set_wrap(header, wrap_flag);
            Rlabel_set_font(header, Rfont_get_monospace());
            Rlabel_set_selectable(header, 1);
        }
        for line in &hunk.lines {
            let (border_class, marker_class, text_class, sign) = match line.kind {
                DiffLineKind::Add => (
                    "diff-line-add",
                    "diff-marker-add",
                    "diff-line-add-text",
                    "+",
                ),
                DiffLineKind::Del => (
                    "diff-line-del",
                    "diff-marker-del",
                    "diff-line-del-text",
                    "-",
                ),
                DiffLineKind::Ctx => ("diff-line-ctx", "muted", "diff-line-ctx-text", " "),
                DiffLineKind::Note => ("diff-line-note", "muted", "muted", " "),
            };
            let row = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(row, border_class);
            unsafe { Rborder_set_padding(row, 10.0, 1.0, 10.0, 1.0) };
            let line_row = add(row, panel(R_WIDGET_HBOX, 8.0));
            let gutter = if wrap {
                number(line.new_line.or(line.old_line))
            } else {
                format!("{} {}", number(line.old_line), number(line.new_line))
            };
            let gutter = add(line_row, label(&gutter, 12.0, false));
            class(gutter, "muted");
            visible(gutter, digits > 0);
            let marker = add(line_row, label(sign, 12.0, false));
            class(marker, marker_class);
            let text = fill(line_row, label(&line.text, 12.5, false));
            class(text, text_class);
            let align = if wrap { R_VALIGN_TOP } else { R_VALIGN_CENTER };
            unsafe {
                for widget in [gutter, marker] {
                    Rlabel_set_font(widget, Rfont_get_monospace());
                }
                Rlabel_set_font(text, Rfont_get_monospace());
                Rlabel_set_wrap(gutter, 0);
                Rlabel_set_wrap(marker, 0);
                Rlabel_set_wrap(text, wrap_flag);
                Rlabel_set_selectable(text, 1);
                Rwidget_set_min_size(marker, 8.0, -1.0);
                Rslot_set_valign(gutter, align);
                Rslot_set_valign(marker, align);
                Rslot_set_valign(text, align);
            }
        }
    }
}

fn lfs_info(file: &DiffFileView) -> Option<String> {
    let mut is_lfs = false;
    let mut size: Option<u64> = None;
    for hunk in &file.hunks {
        for line in &hunk.lines {
            let text = line.text.trim();
            if text.starts_with("version https://git-lfs.github.com/spec/v1")
                || text.starts_with("version https://git-lfs.github.io/spec/v1")
            {
                is_lfs = true;
            }
            if let Some(value) = text.strip_prefix("size ") {
                size = value.trim().parse::<u64>().ok();
            }
        }
    }
    if !is_lfs {
        return None;
    }
    Some(match size {
        Some(bytes) => format!("Git LFS object · {}", format_bytes(bytes)),
        None => "Git LFS object".to_owned(),
    })
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
