//! Diff hunks, syntax/word highlights, and image previews drawn the same way
//! in the Changes pane, Git pane, pull request inspector, and transcript.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use domovoi_core::Event;
use domovoi_core::client::DiffChangeKind;
use domovoi_core::view::{
    DiffFileView, DiffImagePairView, DiffImageSideView, DiffImageStatus, DiffLineKind,
    DiffSyntaxSpan, DiffWordSpan, SyntaxKind,
};
use raven::*;

use super::media::{FetchImage, create_svg_texture, create_texture};
use super::ui::Action;
use super::widgets::*;

struct DiffImageStore {
    textures: HashMap<String, Rid>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    /// The addresses of SVG sides, which are drawn rather than decoded.
    svg: HashSet<String>,
}

impl DiffImageStore {
    fn new() -> Self {
        Self {
            textures: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            svg: HashSet::new(),
        }
    }
}

thread_local! {
    static DIFF_IMAGES: RefCell<DiffImageStore> = RefCell::new(DiffImageStore::new());
}

/// Records a completed image fetch if it belongs to a diff preview.
/// Returns `true` when callers should redraw visible diff panes.
pub fn record_image(url: &str, bytes: Option<&[u8]>) -> bool {
    DIFF_IMAGES.with(|store| {
        let mut store = store.borrow_mut();
        if !store.pending.remove(url) && !store.textures.contains_key(url) {
            return false;
        }
        match bytes {
            Some(bytes) => {
                if store.textures.contains_key(url) {
                    return false;
                }
                let texture = if store.svg.contains(url) {
                    create_svg_texture(bytes)
                } else {
                    create_texture(bytes)
                };
                if texture != R_INVALID_ID {
                    store.failed.remove(url);
                    store.textures.insert(url.to_owned(), texture);
                } else {
                    store.failed.insert(url.to_owned());
                }
            }
            None => {
                store.failed.insert(url.to_owned());
            }
        }
        true
    })
}

/// Draws a file's diff body under `parent`. `wrap` lets long lines wrap within
/// the available width (the transcript); otherwise they keep their full width
/// and scroll sideways in the Changes pane.
pub fn file_body(parent: Rid, file: &DiffFileView, wrap: bool) {
    file_body_with_actions(parent, file, wrap, None);
}

/// Draws a file's diff body with interactive actions for LFS fetches and image loading.
pub fn file_body_with_actions(
    parent: Rid,
    file: &DiffFileView,
    wrap: bool,
    actions: Option<&Actions>,
) {
    if let Some(images) = &file.images {
        image_preview(parent, file, images, actions);
    } else if let Some(info) = lfs_info(file) {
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
        if file.images.is_none() {
            let row = add(parent, label("No textual changes", 12.5, false));
            class(row, "muted");
            padding(row, 10.0, 8.0);
        }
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
    let mut rendered_lines = 0usize;
    const MAX_RENDERED_LINES: usize = 2_000;
    for hunk in &file.hunks {
        if rendered_lines >= MAX_RENDERED_LINES {
            let note = add(
                parent,
                label(
                    "Showing the first 2,000 lines of this diff. Expand in your editor to view more.",
                    12.0,
                    false,
                ),
            );
            class(note, "muted");
            padding(note, 10.0, 6.0);
            break;
        }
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
            if rendered_lines >= MAX_RENDERED_LINES {
                break;
            }
            rendered_lines += 1;
            let (border_class, marker_class, text_class, word_class, sign) = match line.kind {
                DiffLineKind::Add => (
                    "diff-line-add",
                    "diff-marker-add",
                    "diff-line-add-text",
                    Some("diff-word-add"),
                    "+",
                ),
                DiffLineKind::Del => (
                    "diff-line-del",
                    "diff-marker-del",
                    "diff-line-del-text",
                    Some("diff-word-del"),
                    "-",
                ),
                DiffLineKind::Ctx => ("diff-line-ctx", "muted", "diff-line-ctx-text", None, " "),
                DiffLineKind::Note => ("diff-line-note", "muted", "muted", None, " "),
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
            let align = if wrap { R_VALIGN_TOP } else { R_VALIGN_CENTER };
            unsafe {
                for widget in [gutter, marker] {
                    Rlabel_set_font(widget, Rfont_get_monospace());
                }
                Rlabel_set_wrap(gutter, 0);
                Rlabel_set_wrap(marker, 0);
                Rwidget_set_min_size(marker, 8.0, -1.0);
                Rslot_set_valign(gutter, align);
                Rslot_set_valign(marker, align);
            }

            let has_spans = (!line.syntax.is_empty() || !line.words.is_empty())
                && line.kind != DiffLineKind::Note
                && !wrap;
            let runs = if has_spans {
                partition_runs(&line.text, &line.syntax, &line.words)
            } else {
                Vec::new()
            };
            if has_spans && !runs.is_empty() && runs.len() <= 32 {
                let code_row = fill(line_row, panel(R_WIDGET_HBOX, 0.0));
                unsafe { Rslot_set_valign(code_row, R_VALIGN_CENTER) };
                for run in runs {
                    let holder = if run.word
                        && let Some(wc) = word_class
                    {
                        let box_w = add(code_row, unsafe { Rwidget_create(R_WIDGET_BORDER) });
                        class(box_w, wc);
                        unsafe { Rborder_set_padding(box_w, 0.0, 0.0, 0.0, 0.0) };
                        box_w
                    } else {
                        code_row
                    };
                    let seg = add(holder, label(run.text, 12.5, false));
                    let syn_class = syntax_class(run.syntax).unwrap_or(text_class);
                    class(seg, syn_class);
                    unsafe {
                        let font = if run.syntax == Some(SyntaxKind::Comment) {
                            Rfont_get_variant(Rfont_get_monospace(), R_FONT_ITALIC)
                        } else {
                            Rfont_get_monospace()
                        };
                        Rlabel_set_font(seg, font);
                        Rlabel_set_wrap(seg, 0);
                        Rslot_set_valign(seg, R_VALIGN_CENTER);
                    }
                }
            } else {
                let text = fill(line_row, label(&line.text, 12.5, false));
                class(text, text_class);
                unsafe {
                    Rlabel_set_font(text, Rfont_get_monospace());
                    Rlabel_set_wrap(text, wrap_flag);
                    Rlabel_set_selectable(text, 1);
                    Rslot_set_valign(text, align);
                }
            }
        }
    }
}

fn image_preview(
    parent: Rid,
    file: &DiffFileView,
    images: &DiffImagePairView,
    actions: Option<&Actions>,
) {
    let wrap = add(parent, panel(R_WIDGET_VBOX, 6.0));
    padding(wrap, 10.0, 8.0);
    if images.loading
        && images.before.as_ref().and_then(|s| s.url.as_ref()).is_none()
        && images.after.as_ref().and_then(|s| s.url.as_ref()).is_none()
    {
        let loading = add(wrap, label("Loading image preview…", 12.0, false));
        class(loading, "muted");
        return;
    }
    if let Some(error) = &images.error
        && images.before.as_ref().and_then(|s| s.url.as_ref()).is_none()
        && images.after.as_ref().and_then(|s| s.url.as_ref()).is_none()
    {
        let err = add(wrap, label(error, 12.0, false));
        class(err, "error-text");
        return;
    }
    let needs_lfs_fetch = images
        .before
        .as_ref()
        .and_then(|s| s.lfs.as_ref())
        .is_some_and(|l| l.can_fetch)
        || images
            .after
            .as_ref()
            .and_then(|s| s.lfs.as_ref())
            .is_some_and(|l| l.can_fetch);
    let size_changed = matches!(
        (
            images.before.as_ref().and_then(|s| s.width.zip(s.height)),
            images.after.as_ref().and_then(|s| s.width.zip(s.height)),
        ),
        (Some(b), Some(a)) if b != a
    );
    if needs_lfs_fetch || size_changed {
        let header = row(wrap, 8.0);
        if needs_lfs_fetch {
            word(header, "Git LFS", 11.5, "row-title");
            if let Some(actions) = actions {
                chip(
                    header,
                    "Fetch LFS object",
                    actions,
                    Action::core(Event::FetchLfsObject {
                        path: file.path.clone(),
                    }),
                );
            }
        }
        if size_changed {
            word(header, "Dimensions changed", 11.5, "usage-warn-text");
        }
    }
    let pair = row(wrap, 10.0);
    image_side_card(
        pair,
        "Before",
        images.before.as_ref(),
        file.change,
        true,
        actions,
    );
    image_side_card(
        pair,
        "After",
        images.after.as_ref(),
        file.change,
        false,
        actions,
    );
}

fn image_side_card(
    parent: Rid,
    title: &str,
    side: Option<&DiffImageSideView>,
    change: DiffChangeKind,
    is_before: bool,
    actions: Option<&Actions>,
) {
    let col = fill(parent, panel(R_WIDGET_VBOX, 4.0));
    let header = row(col, 6.0);
    wide(header, title, 11.5, "muted");
    if let Some(side) = side
        && side.status == DiffImageStatus::Ready
    {
        let mut meta = Vec::new();
        if let (Some(w), Some(h)) = (side.width, side.height)
            && w > 0
            && h > 0
        {
            meta.push(format!("{w}×{h}"));
        }
        if let Some(bytes) = side.byte_length {
            meta.push(format_bytes(bytes));
        }
        if !meta.is_empty() {
            word(header, &meta.join(" · "), 11.0, "muted");
        }
    }
    if let Some(side) = side
        && side.status == DiffImageStatus::Ready
        && let Some(url) = &side.url
    {
        let (texture, failed, need_fetch) = DIFF_IMAGES.with(|store| {
            let mut store = store.borrow_mut();
            if side.is_svg {
                store.svg.insert(url.clone());
            }
            if let Some(&tex) = store.textures.get(url) {
                (Some(tex), false, false)
            } else if store.failed.contains(url) {
                (None, true, false)
            } else {
                let inserted = store.pending.insert(url.clone());
                (None, false, inserted)
            }
        });
        if need_fetch && let Some(actions) = actions {
            actions.borrow_mut().push(Action::FetchImage(FetchImage {
                url: url.clone(),
                cache_key: side.cache_key.clone(),
            }));
        }
        if let Some(tex) = texture {
            let frame = add(col, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(frame, "card");
            unsafe { Rborder_set_padding(frame, 4.0, 4.0, 4.0, 4.0) };
            let img = add(frame, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
            unsafe {
                Rimage_set_stretch(img, R_STRETCH_FIT);
                Rimage_set_texture(img, tex);
                Rwidget_set_size(img, -1.0, 180.0);
            }
        } else {
            let status = if failed {
                "Could not load image preview."
            } else {
                "Loading…"
            };
            let box_w = card(col, "card", 10.0, 8.0);
            note(box_w, status, "muted");
        }
    } else {
        let box_w = card(col, "card", 10.0, 8.0);
        note(box_w, &unavailable_text(side, change, is_before), "muted");
    }
}

fn unavailable_text(
    side: Option<&DiffImageSideView>,
    change: DiffChangeKind,
    is_before: bool,
) -> String {
    if is_before && change == DiffChangeKind::Added {
        return "No previous version".to_owned();
    }
    if !is_before && change == DiffChangeKind::Deleted {
        return "Image deleted".to_owned();
    }
    let Some(side) = side else {
        return if is_before {
            "No previous version"
        } else {
            "Image removed"
        }
        .to_owned();
    };
    match side.status {
        DiffImageStatus::Missing => if is_before {
            "No previous version"
        } else {
            "Image deleted"
        }
        .to_owned(),
        DiffImageStatus::LfsMissing => side
            .message
            .clone()
            .unwrap_or_else(|| "Git LFS image is missing locally.".to_owned()),
        DiffImageStatus::LfsTooLarge => side
            .message
            .clone()
            .unwrap_or_else(|| "Git LFS image exceeds the 20 MiB preview limit.".to_owned()),
        DiffImageStatus::LfsUnreadable => side
            .message
            .clone()
            .unwrap_or_else(|| "Could not read the cached Git LFS image.".to_owned()),
        DiffImageStatus::TooLarge => side
            .message
            .clone()
            .unwrap_or_else(|| "Image exceeds the 20 MiB preview limit.".to_owned()),
        DiffImageStatus::Unreadable => side
            .message
            .clone()
            .unwrap_or_else(|| "Could not decode image preview.".to_owned()),
        DiffImageStatus::NotImage => "Binary file has no image preview.".to_owned(),
        DiffImageStatus::Ready => "Loading…".to_owned(),
    }
}

struct DiffRun<'a> {
    text: &'a str,
    syntax: Option<SyntaxKind>,
    word: bool,
}

fn syntax_class(kind: Option<SyntaxKind>) -> Option<&'static str> {
    match kind? {
        SyntaxKind::Plain => None,
        SyntaxKind::Comment => Some("diff-syn-comment"),
        SyntaxKind::String => Some("diff-syn-string"),
        SyntaxKind::Keyword => Some("diff-syn-keyword"),
        SyntaxKind::Number => Some("diff-syn-number"),
        SyntaxKind::Type => Some("diff-syn-type"),
        SyntaxKind::Function => Some("diff-syn-function"),
    }
}

fn partition_runs<'a>(
    text: &'a str,
    syntax: &[DiffSyntaxSpan],
    words: &[DiffWordSpan],
) -> Vec<DiffRun<'a>> {
    let len = text.len();
    if len == 0 {
        return Vec::new();
    }
    let mut bounds = Vec::with_capacity(2 + syntax.len() * 2 + words.len() * 2);
    bounds.push(0);
    bounds.push(len);
    for s in syntax {
        let a = (s.start as usize).min(len);
        let b = (s.end as usize).min(len);
        if a < b && text.is_char_boundary(a) && text.is_char_boundary(b) {
            bounds.push(a);
            bounds.push(b);
        }
    }
    for w in words {
        let a = (w.start as usize).min(len);
        let b = (w.end as usize).min(len);
        if a < b && text.is_char_boundary(a) && text.is_char_boundary(b) {
            bounds.push(a);
            bounds.push(b);
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    let mut out = Vec::with_capacity(bounds.len().saturating_sub(1));
    for pair in bounds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a >= b {
            continue;
        }
        let syn = syntax
            .iter()
            .find(|s| (s.start as usize) <= a && b <= (s.end as usize) && s.kind != SyntaxKind::Plain)
            .map(|s| s.kind);
        let word = words
            .iter()
            .any(|w| (w.start as usize) <= a && b <= (w.end as usize));
        out.push(DiffRun {
            text: &text[a..b],
            syntax: syn,
            word,
        });
    }
    out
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
