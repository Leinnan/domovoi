use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::{cell::RefCell, rc::Rc};

use domovoi_core::Event;
use domovoi_core::companion::CompanionLook;
use domovoi_core::view::{
    DiagramView, DiffFileView, ImageView, ItemView, MarkdownBlock, MarkdownRun, ThreadPageView,
};
use domovoi_raven::{Changes, markdown, transcript_text};
use jiff::Timestamp;
use raven::*;

use super::chat_metrics as metrics;
use super::dialog::{Field, Prompt};
use super::gallery::Density;
use super::icons;
use super::inline_gallery::InlineGallery;
use super::media::{self, FetchImage};
use super::turn_end::{AskedLine, FoldHeader, MarkLine, TurnEnd};
use super::ui::Action;
use super::virtual_list::VirtualList;
use super::widgets::*;

fn linkify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("http://").or_else(|| rest.find("https://")) {
        let prefix = &rest[..start];
        out.push_str(prefix);
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"'))
            .unwrap_or(tail.len());
        let raw = &tail[..end];
        let url = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let trailing = &raw[url.len()..];
        out.push('[');
        out.push_str(url);
        out.push_str("](");
        out.push_str(url);
        out.push(')');
        out.push_str(trailing);
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// The room above and below a row's own widgets.
const ROW_PADDING: f32 = 2.0;
/// This close to the end, scrolling down to it follows it again.
const FOLLOW_SLACK: f32 = 8.0;
/// Closer to the end than this there is nothing to jump to.
const JUMP_SLACK: f32 = 48.0;
/// How much of a message the line naming it shows.
const ASKED_CHARS: usize = 72;
/// The space over a pinned message.
const PIN_GAP: f32 = 8.0;
/// The least the transcript is taken to be tall, before it is laid out.
const LEAST_VIEW: f32 = 600.0;

/// What the transcript shows one below the other.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Line {
    /// The line a finished turn's work folds under, by the fold's id.
    Fold(String),
    /// The heading of a group of steps, by the group's id.
    Group(String),
    Row(String),
    /// The line that closes a turn, by the id of the row above it.
    End(String),
    /// The day a row starts and the bot that speaks in it, by the row's id.
    Mark(String),
    /// Who asked what no person typed, by the row's id.
    Asked(String),
}

/// Where the transcript is to be scrolled.
#[derive(Clone)]
enum Position {
    End,
    /// A line keeps its distance from the top of the view.
    Kept(Line, f32),
    /// A line is brought into view.
    Shown(Line),
}

/// About how tall a row is before it is drawn. Lines that turn out otherwise
/// move what is out of sight, never what is being read.
fn estimated_height(item: &ItemView, open: bool, width: f32) -> f32 {
    let columns = (width.max(320.0) / 7.5).max(20.0);
    let wrapped = |text: &str| {
        text.split('\n')
            .map(|line| (line.len() as f32 / columns).ceil().max(1.0))
            .sum::<f32>()
    };
    match item.kind.as_str() {
        "user" => 50.0 + 20.0 * wrapped(&item.text),
        "assistant" | "plan" => {
            let blocks: f32 = item
                .blocks
                .iter()
                .map(|block| {
                    let runs: usize = block.runs.iter().map(|run| run.text.len()).sum();
                    let lines = if runs == 0 {
                        wrapped(&block.text)
                    } else {
                        (runs as f32 / columns).ceil()
                    };
                    21.0 * lines + 10.0
                })
                .sum();
            8.0 + blocks
        }
        _ if open => 160.0,
        _ => 26.0,
    }
}

/// What a row was last shown with. A row whose inputs are these again is left
/// alone: an update costs what changed, not what the conversation holds.
struct Applied {
    item: Arc<ItemView>,
    /// The row's details, or the group's steps, are open.
    open: bool,
    gallery_open: bool,
    width: f32,
    has_media: bool,
    /// `Transcript::media_epoch` then: it matters to a row with pictures or
    /// diagrams.
    media: u64,
}

impl Applied {
    fn is(
        &self,
        item: &Arc<ItemView>,
        open: bool,
        gallery_open: bool,
        width: f32,
        media: u64,
    ) -> bool {
        Arc::ptr_eq(&self.item, item)
            && self.open == open
            && self.gallery_open == gallery_open
            && self.width == width
            && (self.media == media || !self.has_media)
    }
}

struct Row {
    applied: Option<Applied>,
    root: Rid,
    heading: Rid,
    notice_header: Rid,
    notice_icon: Rid,
    notice_title: Rid,
    verb: Rid,
    title: Rid,
    tool_icon: Rid,
    badge: Rid,
    error_icon: Rid,
    text: Rid,
    body: Rid,
    media: Rid,
    gallery: InlineGallery,
    artifacts: Rid,
    actions: Rid,
    expand: Rid,
    retry: Rid,
    edit: Rid,
    copy: Rid,
    lead: f32,
    implement: Rid,
    disclosure: Rid,
    disclosure_icon: Rid,
    diff_loading: Rid,
    diff_code: Rid,
    diff_content: Rid,
    diff_signature: Option<Arc<DiffFileView>>,
    diff_pending: bool,
    timing: Rid,
    links: Rc<RefCell<Vec<markdown::Link>>>,
    presentation: Option<Arc<ItemView>>,
    kind: String,
    side: bool,
    /// The buttons under the row, by what they say and open.
    chips: Vec<String>,
    /// The Mermaid blocks shown as a picture, left out of the text.
    drawn: Vec<usize>,
    /// What became of the diagrams that are not.
    diagram_note: &'static str,
    timing_text: String,
}

fn tool_icon_name(icon: &str) -> &'static str {
    match icon {
        "command" => "terminal",
        "read" | "edit" | "file" | "file_change" => "file-text",
        "image" => "image",
        "search" => "search",
        "list" => "folder",
        "web" | "fetch" => "globe",
        "agent" | "mcp" | "skill" => "bot",
        "question" | "wait" => "clock",
        _ => "wrench",
    }
}

fn summary_icon(summary: &str) -> &'static str {
    let lower = summary.to_ascii_lowercase();
    if lower.contains("ran ") || lower.contains("command") {
        "terminal"
    } else if lower.contains("searched") || lower.contains("search") {
        "search"
    } else if lower.contains("read ") || lower.contains("edited") || lower.contains("file") {
        "file-text"
    } else if lower.contains("viewed ") || lower.contains("image") {
        "image"
    } else {
        "wrench"
    }
}

pub fn format_duration(ms: i64) -> String {
    let secs = (ms.max(0) + 500) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// The buttons under a row: (text, what it is for, action).
fn row_chips(item: &ItemView, side: bool) -> Vec<(String, String, Action)> {
    let mut chips: Vec<(String, String, Action)> = Vec::new();
    let mut seen = HashSet::new();
    let of_blocks = item.blocks.iter().map(|block| {
        (
            &block.artifact_id,
            &block.artifact_title,
            &block.artifact_kind,
            block.artifact_version,
        )
    });
    let own = std::iter::once((
        &item.artifact_id,
        &item.artifact_title,
        &item.artifact_kind,
        item.artifact_version,
    ));
    for (id, title, kind, version) in of_blocks.chain(own) {
        let Some(id) = id.as_ref().filter(|id| seen.insert(*id)) else {
            continue;
        };
        let mut text = match (title.is_empty(), kind.is_empty()) {
            (false, _) => title.clone(),
            (true, false) => format!("Open {kind}"),
            (true, true) => "Open artifact".into(),
        };
        if version > 1 {
            text.push_str(&format!(" · v{version}"));
        }
        chips.push((text, id.clone(), Action::OpenArtifact(id.clone())));
    }
    if let Some(url) = &item.artifact_hosted_url {
        chips.push((
            "Open published page".into(),
            url.clone(),
            Action::OpenUrl(url.clone()),
        ));
    }
    if !side {
        for path in item.artifact_paths.iter().filter(|path| {
            let path = path.to_lowercase();
            path.ends_with(".html") || path.ends_with(".htm")
        }) {
            let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
            chips.push((
                format!("Preview {file}"),
                path.clone(),
                Action::PreviewFile(path.clone()),
            ));
        }
    }
    if let Some(issue) = &item.issue_card {
        chips.push((
            issue.issue_label.clone(),
            issue.issue_url.clone(),
            Action::OpenUrl(issue.issue_url.clone()),
        ));
    }
    if item.can_stop {
        chips.push((
            "Stop".into(),
            item.id.clone(),
            Action::core(Event::StopSubagent {
                subagent_id: item.id.clone(),
            }),
        ));
    }
    if !item.child_thread_id.is_empty() {
        chips.push((
            "Open its conversation".into(),
            item.child_thread_id.clone(),
            Action::core(Event::SelectThread {
                thread_id: item.child_thread_id.clone(),
            }),
        ));
    }
    if item.kind == "subagent" && item.output.as_deref().is_some_and(|o| !o.trim().is_empty()) {
        chips.push((
            "Quote".into(),
            item.id.clone(),
            Action::core(Event::QuoteSubagentResult {
                title: item.title.to_string(),
                text: item.output.as_deref().unwrap_or_default().to_owned(),
            }),
        ));
    }
    if item.kind == "plan" && !item.streaming && !side {
        let item_id = item.id.clone();
        let prompt = Prompt::new(
            "Save plan to workspace",
            "Save",
            vec![Field::text("Path", "")],
            move |answers| {
                Some(Event::SavePlan {
                    item_id: item_id.clone(),
                    path: answers.first()?.trim().to_owned(),
                })
            },
        )
        .detail("A path in the conversation's folder. Left empty, it goes under plans/.");
        chips.push((
            "Save to workspace…".into(),
            item.id.clone(),
            Action::Prompt(Box::new(prompt)),
        ));
    }
    chips
}

/// A finished Mermaid block of a row and what the server made of it.
struct Diagram {
    block: usize,
    key: String,
    /// Changes when the drawing should be asked for again.
    request: String,
    url: Option<String>,
    note: &'static str,
}

fn diagrams(item: &ItemView, drawings: &[DiagramView], dark: bool) -> Vec<Diagram> {
    item.blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| {
            block.kind == "code"
                && block.fence_closed
                && block.language.eq_ignore_ascii_case("mermaid")
        })
        .map(|(index, block)| {
            let mut hasher = std::hash::DefaultHasher::new();
            block.text.hash(&mut hasher);
            let theme = if dark { "dark" } else { "light" };
            let key = format!("{theme}-{:016x}", hasher.finish());
            let drawing = drawings.iter().find(|drawing| drawing.key == key);
            Diagram {
                block: index,
                request: format!(
                    "{key}\0{}",
                    drawing
                        .and_then(|drawing| drawing.load_key.as_deref())
                        .unwrap_or_default()
                ),
                url: drawing.and_then(|drawing| drawing.url.clone()),
                note: match drawing {
                    Some(drawing) if drawing.failed => "The server couldn't draw this diagram",
                    Some(drawing) if drawing.offline => {
                        "The diagram is drawn once the server is connected"
                    }
                    Some(drawing) if drawing.pending => "Drawing the diagram…",
                    _ => "",
                },
                key,
            }
        })
        .collect()
}

fn changed_lines(item: &ItemView) -> bool {
    item.diff
        .as_ref()
        .is_some_and(|diff| !diff.hunks.is_empty() || diff.additions + diff.deletions > 0)
}

impl Row {
    fn new(item: &ItemView, actions: &Actions, side: bool) -> Self {
        let root = panel(R_WIDGET_VBOX, 6.0);
        #[cfg(debug_assertions)]
        if !side {
            unsafe {
                Rwidget_set_name(
                    root,
                    string(&format!("transcript-row-{}", item.id)).as_ptr(),
                )
            };
        }
        padding(root, 0.0, ROW_PADDING);

        // Tool / activity heading: borderless, compact, full-width clickable row.
        let disclosure = add(
            root,
            empty_button(R_BUTTON_FLAT, actions, {
                let id = item.id.clone();
                move |_| Action::ToggleActivity {
                    id: id.clone(),
                    side,
                }
            }),
        );
        class(disclosure, "row-hit");
        let heading = add(disclosure, panel(R_WIDGET_HBOX, 6.0));
        let disclosure_icon = icon(heading, "chevron-right", 12.0);
        let tool_icon = icon(heading, "wrench", metrics::STEP_ICON);
        let verb = add(heading, label("", metrics::STEP, false));
        class(verb, "meta");
        let title = add(heading, label("", metrics::STEP, false));
        class(title, "meta");
        unsafe { Rslot_set_fill(title, 1.0) };
        let badge = add(heading, label("", metrics::META, false));
        class(badge, "muted");
        unsafe {
            Rlabel_set_wrap(verb, 0);
            Rlabel_set_wrap(title, 0);
            Rlabel_set_wrap(badge, 0);
            for widget in [disclosure_icon, tool_icon, verb, title, badge] {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
            }
        }
        visible(disclosure, false);

        let is_user = item.kind == "user";
        let is_error = item.kind == "error";
        let is_plan = item.kind == "plan";
        let is_reasoning = item.kind == "reasoning";
        let is_notice = item.notice.is_some();
        let is_tool_output = !is_notice
            && !matches!(
                item.kind.as_str(),
                "user" | "assistant" | "plan" | "error" | "reasoning"
            );
        let is_file_change = item.kind == "file_change";
        let asked = item
            .mark
            .as_ref()
            .is_some_and(|mark| !mark.origin_kind.is_empty());
        let body = if asked {
            // Not the person's words: no bubble on their side.
            card(root, "notice-card", 14.0, 12.0)
        } else if is_user {
            let border = card(
                root,
                "user-message",
                metrics::BUBBLE_PAD_X,
                metrics::BUBBLE_PAD_Y,
            );
            unsafe { Rslot_set_halign(border, R_HALIGN_RIGHT) };
            border
        } else if is_notice {
            let warning = item
                .notice
                .as_deref()
                .is_some_and(|notice| notice.tone == "warning");
            card(
                root,
                if warning {
                    "notice-card-warning"
                } else {
                    "notice-card"
                },
                14.0,
                12.0,
            )
        } else if is_error {
            let border = add(root, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(border, "error-card");
            unsafe { Rborder_set_padding(border, 12.0, 10.0, 12.0, 10.0) };
            outline_from_theme(border, 1.0);
            border
        } else if is_plan {
            card(root, "plan-card", 16.0, 14.0)
        } else if is_tool_output {
            card(root, "tool-output-card", 12.0, 10.0)
        } else if is_reasoning {
            let border = add(root, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(border, "plain");
            unsafe { Rborder_set_padding(border, 16.0, 4.0, 8.0, 6.0) };
            border
        } else {
            let border = add(root, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(border, "plain");
            unsafe { Rborder_set_padding(border, 0.0, 0.0, 0.0, 0.0) };
            border
        };
        // A file's diff is shown whole inline, so its row has no inner scroll.
        let content_parent = if is_tool_output && !is_file_change {
            let scroll = add(body, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
            unsafe { Rwidget_set_max_size(scroll, -1.0, 260.0) };
            scroll
        } else {
            body
        };
        let content = add(content_parent, panel(R_WIDGET_VBOX, 6.0));

        // Media for tool rows sits right below the summary line, always visible.
        let media = add(root, panel(R_WIDGET_VBOX, 4.0));
        let gallery = InlineGallery::new(
            media,
            format!("row:{}", item.id),
            item.id.clone(),
            side,
            Density::Message,
        );
        let images = gallery.root();
        let artifacts = wrap_row(media);
        visible(media, false);
        if !matches!(item.kind.as_str(), "user" | "assistant" | "plan") {
            // Tool media sits directly under the summary line, before any output.
            unsafe {
                Rwidget_remove_child(root, media);
                Rwidget_insert_child(root, media, 1);
            }
        }
        if is_user {
            // User image thumbnails live inside the bubble, aligned to the top right.
            unsafe {
                Rwidget_remove_child(media, images);
                Rwidget_insert_child(content, images, 0);
                Rslot_set_halign(images, R_HALIGN_RIGHT);
            }
        }

        let notice_header = add(content, panel(R_WIDGET_HBOX, 6.0));
        let notice_icon = icon(notice_header, "info", 14.0);
        let notice_title = add(notice_header, label("", 12.5, true));
        class(notice_title, "notice-title");
        unsafe {
            Rslot_set_fill(notice_title, 1.0);
            Rslot_set_valign(notice_icon, R_VALIGN_CENTER);
            Rslot_set_valign(notice_title, R_VALIGN_CENTER);
        }
        visible(notice_header, false);

        let text_row = add(content, panel(R_WIDGET_HBOX, 8.0));
        let error_icon = icon(text_row, "triangle-alert", 15.0);
        unsafe {
            Rimage_set_tint_color(error_icon, 0.97, 0.32, 0.29, 1.0);
            Rslot_set_valign(error_icon, R_VALIGN_TOP);
        }
        visible(error_icon, is_error);
        let text_size = if is_tool_output {
            metrics::META
        } else if is_reasoning {
            metrics::STEP
        } else {
            metrics::BODY
        };
        let text = fill(text_row, label("", text_size, false));
        if is_tool_output {
            unsafe { Rlabel_set_font(text, Rfont_get_monospace()) };
            class(text, "meta");
        } else if is_reasoning {
            class(text, "meta");
        }
        if item.kind == "assistant" && !side {
            unsafe {
                Rwidget_set_name(text, string(&format!("quote-origin:{}", item.id)).as_ptr())
            };
        }
        let is_toolish =
            !is_notice && !matches!(item.kind.as_str(), "user" | "assistant" | "plan" | "error");
        if is_toolish {
            class(text, "meta");
        }
        unsafe { Rslot_set_valign(text, R_VALIGN_TOP) };
        let links = Rc::new(RefCell::new(Vec::new()));
        let current_links = Rc::clone(&links);
        let queue = actions.clone();
        on_link(text, move |url| {
            if let Some(index) = url
                .strip_prefix("domovoi-render:")
                .and_then(|index| index.parse::<usize>().ok())
            {
                let intent = match current_links.borrow().get(index) {
                    Some(markdown::Link::Web(url)) => Action::OpenUrl(url.clone()),
                    Some(markdown::Link::Workspace(path)) => {
                        Action::OpenWorkspaceFile(path.clone())
                    }
                    Some(markdown::Link::Thread(id)) => Action::core(Event::SelectThread {
                        thread_id: id.clone(),
                    }),
                    None => return,
                };
                queue.borrow_mut().push(intent);
            } else if url.starts_with("http://") || url.starts_with("https://") {
                queue.borrow_mut().push(Action::OpenUrl(url.to_owned()));
            }
        });
        unsafe { Rlabel_set_selectable(text, 1) };

        let (diff_loading, diff_code, diff_content) = if is_file_change {
            let diff_loading = add(content, label("Loading changes…", 12.0, false));
            class(diff_loading, "muted");
            padding(diff_loading, 2.0, 4.0);
            visible(diff_loading, false);
            let diff_code = add(content, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(diff_code, "diff-code");
            unsafe { Rborder_set_padding(diff_code, 0.0, 0.0, 0.0, 0.0) };
            outline_from_theme(diff_code, 1.0);
            let diff_content = add(diff_code, panel(R_WIDGET_VBOX, 0.0));
            #[cfg(debug_assertions)]
            unsafe {
                Rwidget_set_name(
                    diff_code,
                    string(&format!("transcript-diff-{}", item.id)).as_ptr(),
                )
            };
            visible(diff_code, false);
            (diff_loading, diff_code, diff_content)
        } else {
            (R_INVALID_ID, R_INVALID_ID, R_INVALID_ID)
        };

        visible(artifacts, false);

        let actions_row = add(root, panel(R_WIDGET_HBOX, 2.0));
        unsafe { Rslot_set_halign(actions_row, R_HALIGN_RIGHT) };
        let expand = icon_button(
            actions_row,
            "",
            "chevron-down",
            24.0,
            24.0,
            actions,
            Action::core(Event::ExpandItem {
                id: item.id.clone(),
            }),
            if item.notice.is_some() {
                "Show details"
            } else {
                "Show full output"
            },
            "icon-btn",
        );
        let retry = icon_button(
            actions_row,
            "",
            "rotate-ccw",
            24.0,
            24.0,
            actions,
            Action::core(Event::Retry),
            "Retry",
            "icon-btn",
        );
        // A line about a bot's tidied memory takes it back in place.
        let undo = item
            .mark
            .as_ref()
            .filter(|mark| !mark.undo_revision.is_empty());
        let edit = if let Some(mark) = undo {
            icon_button(
                actions_row,
                "undo-tidy",
                "rotate-ccw",
                24.0,
                24.0,
                actions,
                Action::core(Event::Bots {
                    action: domovoi_core::bots::BotAction::UndoMemory {
                        id: mark.undo_bot.clone(),
                        revision: mark.undo_revision.clone(),
                    },
                }),
                "Undo the tidied memory",
                "icon-btn",
            )
        } else if item.kind == "user" && !side {
            icon_button(
                actions_row,
                "",
                "pencil",
                24.0,
                24.0,
                actions,
                Action::EditMessage(item.id.clone()),
                "Edit",
                "icon-btn",
            )
        } else {
            let widget = icon_button(
                actions_row,
                "",
                "pencil",
                24.0,
                24.0,
                actions,
                Action::ToggleActivity {
                    id: item.id.clone(),
                    side,
                },
                "Edit",
                "icon-btn",
            );
            visible(widget, false);
            widget
        };
        let copy = if changed_lines(item) {
            // The core builds the text from the row's record on demand: a
            // folded row keeps no hunks.
            name(
                icon_button(
                    actions_row,
                    "",
                    "copy",
                    24.0,
                    24.0,
                    actions,
                    Action::core(Event::CopyChangedLines {
                        item_id: item.id.clone(),
                    }),
                    "Copy changed lines",
                    "icon-btn",
                ),
                &format!("copy-lines:{}", item.id),
            )
        } else {
            let widget = icon_button(
                actions_row,
                "",
                "copy",
                24.0,
                24.0,
                actions,
                Action::ToggleActivity {
                    id: item.id.clone(),
                    side,
                },
                "Copy",
                "icon-btn",
            );
            visible(widget, false);
            widget
        };
        let implement = if item.kind == "plan" && !item.plan_id.is_empty() {
            icon_button(
                actions_row,
                "",
                "check",
                24.0,
                24.0,
                actions,
                Action::core(Event::ImplementPlan {
                    plan_id: item.plan_id.clone(),
                }),
                "Implement plan",
                "chip plan-on",
            )
        } else {
            let widget = icon_button(
                actions_row,
                "",
                "check",
                24.0,
                24.0,
                actions,
                Action::ToggleActivity {
                    id: item.id.clone(),
                    side,
                },
                "Implement plan",
                "icon-btn",
            );
            visible(widget, false);
            widget
        };
        visible(actions_row, false);
        if is_user {
            // The buttons stand beside the bubble, so that hiding them leaves
            // no hole under it.
            let line = unsafe { Rwidget_create(R_WIDGET_HBOX) };
            unsafe {
                Rpanel_set_spacing(line, TIGHT);
                Rwidget_remove_child(root, body);
                Rwidget_remove_child(root, actions_row);
                Rwidget_insert_child(root, line, 1);
                Rslot_set_halign(line, R_HALIGN_RIGHT);
            }
            add(line, actions_row);
            add(line, body);
            unsafe { Rslot_set_valign(actions_row, R_VALIGN_CENTER) };
        }

        let timing = add(root, label("", 11.0, false));
        class(timing, "muted");
        visible(timing, false);

        Self {
            applied: None,
            root,
            heading: disclosure,
            notice_header,
            notice_icon,
            notice_title,
            verb,
            title,
            tool_icon,
            badge,
            error_icon,
            text,
            body,
            media,
            gallery,
            artifacts,
            actions: actions_row,
            expand,
            retry,
            edit,
            copy,
            lead: 0.0,
            implement,
            disclosure,
            disclosure_icon,
            diff_loading,
            diff_code,
            diff_content,
            diff_signature: None,
            diff_pending: false,
            timing,
            links,
            presentation: None,
            kind: item.kind.as_str().to_owned(),
            side,
            chips: Vec::new(),
            drawn: Vec::new(),
            diagram_note: "",
            timing_text: String::new(),
        }
    }

    fn update(&mut self, item: &Arc<ItemView>, actions: &Actions) {
        if self
            .presentation
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, item) || last == item)
        {
            return;
        }
        self.presentation = Some(item.clone());
        self.kind = item.kind.as_str().to_owned();

        {
            let is_user = item.kind == "user";
            let is_assistant = item.kind == "assistant";
            let is_error = item.kind == "error";
            let is_notice = item.notice.is_some();
            let show_heading = !is_user && !is_assistant && !is_error && !is_notice;
            visible(self.notice_header, is_notice);
            if let Some(notice) = item.notice.as_deref() {
                set_label(self.notice_title, &item.title);
                let warning = notice.tone == "warning";
                unsafe {
                    set_icon(
                        self.notice_icon,
                        icons::texture(if warning { "triangle-alert" } else { "info" }),
                    );
                    let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
                    Rtheme_get_color(
                        if warning {
                            R_COLOR_WARNING
                        } else {
                            R_COLOR_ACCENT
                        },
                        &mut r,
                        &mut g,
                        &mut b,
                        &mut a,
                    );
                    Rimage_set_tint_color(self.notice_icon, r, g, b, a);
                }
            }
            if show_heading {
                // Code keeps its own face: the verb stands before it.
                let code = item.mono && !item.title.is_empty();
                set_label(self.verb, &item.verb);
                visible(self.verb, code && !item.verb.is_empty());
                unsafe {
                    Rlabel_set_font(
                        self.title,
                        if code {
                            Rfont_get_monospace()
                        } else {
                            Rfont_get_default()
                        },
                    )
                };
                let mut heading = if code {
                    item.title.to_string()
                } else if !item.verb.is_empty() && !item.title.is_empty() {
                    format!("{} {}", item.verb, item.title)
                } else if !item.title.is_empty() {
                    item.title.to_string()
                } else if !item.verb.is_empty() {
                    item.verb.clone()
                } else if !item.subtitle.is_empty() {
                    item.subtitle.to_string()
                } else if !item.text.is_empty() {
                    item.text
                        .lines()
                        .next()
                        .unwrap_or("Activity")
                        .chars()
                        .take(90)
                        .collect()
                } else {
                    match item.kind.as_str() {
                        "plan" => "Plan".into(),
                        "todo" => "To-dos".into(),
                        "reasoning" => "Reasoning".into(),
                        "error" => "Error".into(),
                        _ => "Activity".into(),
                    }
                };
                if !item.subtitle.is_empty()
                    && !heading.contains(item.subtitle.as_ref())
                    && heading.len() < 72
                {
                    heading.push_str("  ");
                    heading.push_str(&item.subtitle);
                }
                if item.superseded {
                    heading.push_str("  Superseded by a later plan");
                }
                unsafe { Rwidget_set_opacity(self.root, if item.superseded { 0.55 } else { 1.0 }) };
                set_label(self.title, &heading);
                let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
                unsafe {
                    Rtheme_get_color(
                        if item.badge_tone == "failed" || item.kind == "error" {
                            R_COLOR_DANGER
                        } else {
                            R_COLOR_TEXT_PLACEHOLDER
                        },
                        &mut r,
                        &mut g,
                        &mut b,
                        &mut a,
                    );
                    let glyph_name = match item.kind.as_str() {
                        "reasoning" => "sparkles",
                        "plan" => "clipboard-list",
                        "todo" => "list-todo",
                        _ => tool_icon_name(&item.icon),
                    };
                    set_icon(self.tool_icon, icons::texture(glyph_name));
                    Rlabel_set_color(
                        self.badge,
                        if item.badge_tone == "failed" {
                            0.97
                        } else {
                            0.58
                        },
                        if item.badge_tone == "failed" {
                            0.32
                        } else {
                            0.58
                        },
                        if item.badge_tone == "failed" {
                            0.29
                        } else {
                            0.58
                        },
                        1.0,
                    );
                }
                let exit = item
                    .exit_code
                    .filter(|code| *code != 0 && item.status != "running")
                    .map_or_else(String::new, |code| format!("exit {code}"));
                let origin_label = match item.subagent_origin.as_str() {
                    "native" => "Native",
                    "remote" => "Remote",
                    "delegated" => "Delegated",
                    _ => "",
                };
                let badge_text = if item.kind == "subagent" && !item.subagent_meta.is_empty() {
                    if origin_label.is_empty() {
                        item.subagent_meta.as_str()
                    } else {
                        origin_label
                    }
                } else if item.kind == "subagent" && !item.progress.is_empty() {
                    item.progress.as_ref()
                } else if !item.badge.is_empty() {
                    item.badge.as_str()
                } else if !exit.is_empty() {
                    &exit
                } else if item.kind == "todo" && !item.progress.is_empty() {
                    item.progress.as_ref()
                } else if item.status == "completed" && !item.icon.is_empty() {
                    "✓"
                } else {
                    ""
                };
                set_label(self.badge, badge_text);
                visible(self.badge, !badge_text.is_empty());
                if item.kind == "subagent" {
                    let mut extra = Vec::new();
                    if !item.progress.is_empty() {
                        extra.push(item.progress.as_ref().to_owned());
                    }
                    if !item.subagent_meta.is_empty() {
                        extra.push(item.subagent_meta.clone());
                    } else if item.duration_ms > 0 {
                        extra.push(format_duration(item.duration_ms));
                    } else if item.started_ms > 0 {
                        extra.push(format_duration(0));
                    }
                    if !extra.is_empty() {
                        let tip = extra.join(" · ");
                        unsafe { Rwidget_set_tooltip(self.heading, string(&tip).as_ptr()) };
                    }
                }
                visible(self.disclosure_icon, item.collapsed || item.expandable);
            }
            visible(self.heading, show_heading);

            let chips = is_user && !item.segments.is_empty();
            let rich = chips
                || !item.blocks.is_empty()
                    && (matches!(item.kind.as_str(), "assistant" | "plan") || is_notice);
            let (mut text, links) = if chips {
                markdown::render_segments(&item.segments)
            } else if rich && !self.drawn.is_empty() {
                let blocks: Vec<MarkdownBlock> = item
                    .blocks
                    .iter()
                    .enumerate()
                    .map(|(index, block)| {
                        if self.drawn.contains(&index) {
                            MarkdownBlock {
                                kind: "paragraph".into(),
                                text: "Diagram below".into(),
                                runs: vec![MarkdownRun {
                                    text: "Diagram below".into(),
                                    italic: true,
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }
                        } else {
                            block.clone()
                        }
                    })
                    .collect();
                markdown::render(&blocks)
            } else if rich {
                markdown::render(&item.blocks)
            } else if is_error {
                let mut message = item.title.to_string();
                if !item.text.is_empty() {
                    if !message.is_empty() {
                        message.push_str("\n\n");
                    }
                    message.push_str(&item.text);
                }
                let linked = linkify(&message);
                let markdown = linked != message;
                unsafe { Rlabel_set_markdown(self.text, markdown.into()) };
                self.links.replace(Vec::new());
                (linked, Vec::new())
            } else {
                (transcript_text(item), Vec::new())
            };
            if !is_error {
                self.links.replace(links);
                unsafe { Rlabel_set_markdown(self.text, rich.into()) };
            }
            if !item.attachments.is_empty() && item.images.is_empty() {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&item.attachments.join(", "));
            }
            visible(self.error_icon, is_error);
            set_label(self.text, &text);
            visible(self.text, !text.is_empty());
            unsafe {
                let description = if item.find_active {
                    c"Active search match"
                } else {
                    c""
                };
                Rwidget_set_accessible_description(self.root, description.as_ptr());
                if item.find_active {
                    let (mut red, mut green, mut blue, mut alpha) = (0.0, 0.0, 0.0, 0.0);
                    Rtheme_get_color(R_COLOR_ACCENT, &mut red, &mut green, &mut blue, &mut alpha);
                    Rborder_set_outline(self.body, 1.0, red, green, blue, alpha);
                } else {
                    Rborder_set_outline(self.body, 0.0, 0.0, 0.0, 0.0, 0.0);
                }
            }
            visible(self.expand, item.truncated);
            visible(self.retry, item.can_retry);
            let undo = item
                .mark
                .as_ref()
                .is_some_and(|mark| !mark.undo_revision.is_empty());
            visible(self.edit, undo || item.kind == "user" && !self.side);
            visible(self.copy, changed_lines(item));
            visible(self.implement, false);
            let visible_actions =
                undo || item.truncated || item.can_retry || (item.kind == "user" && !self.side);
            visible(self.actions, visible_actions);

            let chips = row_chips(item, self.side);
            let shown: Vec<String> = chips
                .iter()
                .map(|(text, key, _)| format!("{text}\0{key}"))
                .collect();
            if self.chips != shown {
                self.chips = shown;
                unsafe { Rwidget_clear_children(self.artifacts) };
                for (text, _, action) in chips {
                    name(
                        chip(self.artifacts, &text, actions, action),
                        &format!("row-chip:{text}"),
                    );
                }
            }
            visible(self.artifacts, !self.chips.is_empty());
            visible(self.media, false);
        }
        self.update_diff(item);
        let mut meta = String::new();
        let matches = if item.find_matches > 0 {
            match item.find_matches {
                1 => "1 match".to_owned(),
                matches => format!("{matches} matches"),
            }
        } else {
            String::new()
        };
        for part in [matches.as_str(), self.diagram_note] {
            if !part.is_empty() {
                if !meta.is_empty() {
                    meta.push_str(" · ");
                }
                meta.push_str(part);
            }
        }
        set_label(self.timing, &meta);
        visible(self.timing, !meta.is_empty());
        self.timing_text = meta;
    }

    fn update_diff(&mut self, item: &Arc<ItemView>) {
        if item.kind != "file_change" {
            if self.diff_pending || self.diff_signature.is_some() {
                self.diff_pending = false;
                self.diff_signature = None;
                visible(self.diff_loading, false);
                visible(self.diff_code, false);
            }
            return;
        }
        let pending = item.diff.as_ref().is_some_and(|diff| {
            diff.hunks.is_empty() && diff.additions.saturating_add(diff.deletions) > 0
        });
        self.diff_pending = pending;
        visible(self.diff_loading, pending);
        match &item.diff {
            Some(diff) if !pending => {
                if self.diff_signature.as_ref() != Some(diff) {
                    self.diff_signature = Some(diff.clone());
                    unsafe { Rwidget_clear_children(self.diff_content) };
                    super::diff_body::file_body(self.diff_content, diff, true);
                }
                visible(self.diff_code, true);
            }
            _ => {
                self.diff_signature = None;
                visible(self.diff_code, false);
            }
        }
    }

    /// Shows these Mermaid blocks as pictures instead of their source.
    fn draw(
        &mut self,
        item: &Arc<ItemView>,
        drawn: Vec<usize>,
        note: &'static str,
        actions: &Actions,
    ) {
        if self.drawn != drawn || self.diagram_note != note {
            self.drawn = drawn;
            self.diagram_note = note;
            self.presentation = None;
            self.update(item, actions);
        }
    }

    fn sync_media(
        &mut self,
        item: &Arc<ItemView>,
        images: &[ImageView],
        actions: &Actions,
        textures: &HashMap<String, Rid>,
        pending: &HashSet<String>,
        failed: &HashSet<String>,
        requests: &mut Vec<(String, String)>,
        width: f32,
        expanded: bool,
    ) {
        let available = if item.kind == "user" {
            (width * metrics::BUBBLE_SHARE - 2.0 * metrics::BUBBLE_PAD_X).clamp(220.0, 520.0)
        } else {
            width.max(240.0)
        };
        self.gallery
            .update(images, available, expanded, textures, actions);
        self.gallery.sync(textures, pending, failed, requests);

        let moved = self.kind == "user";
        visible(
            self.media,
            (!moved && !images.is_empty()) || !self.chips.is_empty(),
        );
    }

    fn set_expanded(&self, item: &ItemView, open: bool) {
        // An approval is its heading alone: the request's card asks for it.
        visible(self.body, open && self.kind != "approval");
        if changed_lines(item) {
            visible(self.actions, open);
        }
        let name = if item.collapsed || item.expandable {
            if open { "Hide details" } else { "Show details" }
        } else {
            ""
        };
        unsafe {
            Rwidget_set_tooltip(self.disclosure, string(name).as_ptr());
            Rwidget_set_accessible_name(self.disclosure, string(name).as_ptr());
            set_icon(
                self.disclosure_icon,
                icons::texture(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                }),
            );
        }
        visible(self.disclosure_icon, !name.is_empty());
    }
}

struct GroupHeader {
    applied: Option<Applied>,
    root: Rid,
    summary: Rid,
    chevron: Rid,
    icon: Rid,
    label: Rid,
    gallery: InlineGallery,
}

impl GroupHeader {
    fn new(id: &str, summary: &str, actions: &Actions, side: bool) -> Self {
        let root = panel(R_WIDGET_VBOX, 4.0);
        #[cfg(debug_assertions)]
        if !side {
            unsafe { Rwidget_set_name(root, string(&format!("group-{id}")).as_ptr()) };
        }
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
        let row = add(button, panel(R_WIDGET_HBOX, 6.0));
        let chevron = icon(row, "chevron-right", 12.0);
        let icon_widget = icon(row, "wrench", metrics::STEP_ICON);
        let label = fill(row, label(summary, metrics::STEP, false));
        class(label, "meta");
        unsafe {
            Rlabel_set_wrap(label, 0);
            for widget in [chevron, icon_widget, label] {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
            }
        }
        let gallery = InlineGallery::new(
            root,
            format!("group:{id}"),
            format!("group:{id}"),
            side,
            Density::Compact,
        );
        Self {
            applied: None,
            root,
            summary: button,
            chevron,
            icon: icon_widget,
            label,
            gallery,
        }
    }

    fn update(
        &mut self,
        summary: &str,
        expanded: bool,
        gallery_expanded: bool,
        images: &[ImageView],
        width: f32,
        textures: &HashMap<String, Rid>,
        actions: &Actions,
    ) {
        set_label(self.label, summary);
        unsafe {
            set_icon(
                self.chevron,
                icons::texture(if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                }),
            );
            set_icon(self.icon, icons::texture(summary_icon(summary)));
            Rwidget_set_accessible_name(self.summary, string(summary).as_ptr());
            Rwidget_set_tooltip(self.summary, string(summary).as_ptr());
        }
        self.gallery
            .update(images, width, gallery_expanded, textures, actions);
    }
}

pub struct Transcript {
    root: Rid,
    scroll: Rid,
    content: Rid,
    list: Rid,
    older: Rid,
    parent_banner: Rid,
    parent_state: Option<(String, String, String)>,
    message: Rid,
    rows: HashMap<String, Row>,
    actions: Actions,
    /// The page's rows, shown or not.
    items: Vec<Arc<ItemView>>,
    /// Where each is in `items`.
    places: HashMap<String, usize>,
    /// The groups with a heading, and the row that gives it.
    headed: HashMap<String, usize>,
    /// Every line shown, with widgets or without. Only the lines near the
    /// view have some (`live`, in order); spacers stand in for the others.
    lines: VirtualList<Line>,
    live: Vec<Line>,
    spacers: Vec<(Rid, f32)>,
    thread: Option<String>,
    jump: Rid,
    expanded: HashMap<String, bool>,
    detail_requested: HashSet<String>,
    active_match: Option<(String, u32)>,
    refresh: bool,
    /// Counts the changes to pictures and diagrams (loaded, failed, redrawn).
    media_epoch: u64,
    /// The fold and the group kept open for the active search match.
    found: Option<(String, String)>,
    side: bool,
    groups: HashMap<String, GroupHeader>,
    /// The folds with a line, and the row that gives it.
    folded: HashMap<String, usize>,
    folds: HashMap<String, FoldHeader>,
    ends: HashMap<String, TurnEnd>,
    marks: HashMap<String, MarkLine>,
    asked: HashMap<String, AskedLine>,
    /// Whose chat this is: the name and picture at the head of a reply.
    bot: Option<(String, CompanionLook)>,
    /// The turns whose files are listed, by their last row.
    open_files: HashSet<String>,
    /// The groups and folds opened (or, where they start open, closed).
    open_groups: HashSet<String>,
    /// Finished work starts open: the person asked for it.
    keep_work_open: bool,
    expanded_galleries: HashSet<String>,
    viewport: (f32, f32),
    /// The column's width left free where the scrollbar would stand.
    scrollbar_room: f32,
    /// The view stays at the end. Only the reader's own movement changes it.
    following: bool,
    /// Stay at the end while a reply grows, instead of holding the sent message.
    follow_output: bool,
    anchor: Option<(Line, f32)>,
    /// The sent message held at the top while its reply fills in under it.
    pinned: Option<String>,
    /// The reader scrolled, or opened something, since it was pinned.
    moved: bool,
    /// The empty space under the end that lets the pinned message reach the top.
    room: f32,
    room_space: Rid,
    /// The message the reader is under, once it has scrolled off the top.
    asked_above: Rid,
    asked_shown: Option<String>,
    asked_click: Rc<RefCell<String>>,
    /// The last message you sent, how many are on their way, and whether one
    /// of those has yet to show as a row.
    last_sent: Option<String>,
    sends: usize,
    awaiting: bool,
    last_offset: f32,
    textures: HashMap<String, Rid>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    shown: bool,
    working_row: Rid,
    working_icon: Rid,
    working_label: Rid,
    working: bool,
    working_text: &'static str,
    working_since: i64,
    working_step: Option<String>,
    working_show: Rid,
    working_frame: usize,
    diagrams: Vec<DiagramView>,
    dark: bool,
    /// The diagrams asked for, once per theme and connection.
    asked_diagrams: HashSet<String>,
    /// A row to scroll to on the next update.
    revealing: Option<String>,
}

impl Transcript {
    pub fn new(parent: Rid, actions: &Actions, side: bool) -> Self {
        let overlay = fill(parent, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
        let scroll = add(overlay, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        if !side {
            unsafe { Rslot_set_padding(scroll, 0.0, 0.0, -SCROLLBAR_GUTTER, 0.0) };
        }
        let content = add(scroll, panel(R_WIDGET_VBOX, GAP));
        if !side {
            unsafe {
                Rwidget_set_name(scroll, c"transcript-scroll".as_ptr());
                Rwidget_set_name(content, c"transcript-content".as_ptr());
            }
        }
        let older = add(
            content,
            button(
                "Load earlier messages",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(if side {
                    Event::LoadEarlierSideChat
                } else {
                    Event::LoadEarlier
                }),
            ),
        );
        class(older, "btn-secondary btn-pill");
        let parent_banner = add(content, panel(R_WIDGET_HBOX, 6.0));
        unsafe { Rwidget_set_name(parent_banner, c"parent-banner".as_ptr()) };
        visible(parent_banner, false);
        let message = add(content, label("", 13.0, false));
        class(message, "muted");
        let list = add(content, panel(R_WIDGET_VBOX, metrics::ROW_GAP));
        let working_row = add(content, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(working_row, "plain");
        unsafe { Rborder_set_padding(working_row, 0.0, 0.0, 0.0, 0.0) };
        if !side {
            unsafe { Rwidget_set_name(working_row, c"working-indicator".as_ptr()) };
        }
        let working_body = add(working_row, panel(R_WIDGET_HBOX, 8.0));
        let working_icon = icon(working_body, "loader", metrics::STEP_ICON);
        let working_label = add(working_body, label("Working…", metrics::STEP, false));
        class(working_label, "meta");
        let working_show = chip(
            working_body,
            "Activity",
            actions,
            Action::RevealWorkingStep(side),
        );
        unsafe { Rwidget_set_tooltip(working_show, c"Show the current step".as_ptr()) };
        name(working_show, "working-activity");
        unsafe {
            Rslot_set_halign(working_row, R_HALIGN_LEFT);
            Rlabel_set_wrap(working_label, 0);
            Rslot_set_valign(working_icon, R_VALIGN_CENTER);
            Rslot_set_valign(working_label, R_VALIGN_CENTER);
        }
        visible(working_row, false);
        let room_space = add(content, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        visible(room_space, false);
        let jump = add(
            overlay,
            button(
                "↓ Jump to latest",
                R_BUTTON_DEFAULT,
                actions,
                Action::JumpToLatest(side),
            ),
        );
        class(jump, "btn-secondary btn-pill");
        unsafe {
            Rslot_set_halign(older, R_HALIGN_CENTER);
            Rslot_set_halign(jump, R_HALIGN_CENTER);
            Rslot_set_valign(jump, R_VALIGN_BOTTOM);
            Rslot_set_padding(jump, 0.0, 0.0, 0.0, 10.0);
            Rwidget_set_name(
                jump,
                if side {
                    c"side-jump-to-latest"
                } else {
                    c"jump-to-latest"
                }
                .as_ptr(),
            );
        }
        visible(jump, false);
        let asked_click = Rc::new(RefCell::new(String::new()));
        let clicked = Rc::clone(&asked_click);
        let asked_above = add(
            overlay,
            action_button("", R_BUTTON_DEFAULT, actions, move |_| Action::RevealMessage {
                id: clicked.borrow().clone(),
                side,
            }),
        );
        class(asked_above, "btn-secondary btn-pill");
        unsafe {
            Rslot_set_halign(asked_above, R_HALIGN_CENTER);
            Rslot_set_valign(asked_above, R_VALIGN_TOP);
            Rslot_set_padding(asked_above, 0.0, 6.0, 0.0, 0.0);
            Rwidget_set_name(
                asked_above,
                if side {
                    c"side-pinned-question"
                } else {
                    c"pinned-question"
                }
                .as_ptr(),
            );
        }
        visible(asked_above, false);

        Self {
            root: overlay,
            scroll,
            content,
            list,
            older,
            parent_banner,
            parent_state: None,
            message,
            rows: HashMap::new(),
            actions: actions.clone(),
            items: Vec::new(),
            places: HashMap::new(),
            headed: HashMap::new(),
            lines: VirtualList::new(metrics::ROW_GAP),
            live: Vec::new(),
            spacers: Vec::new(),
            thread: None,
            jump,
            expanded: HashMap::new(),
            detail_requested: HashSet::new(),
            active_match: None,
            refresh: false,
            media_epoch: 0,
            found: None,
            side,
            groups: HashMap::new(),
            folded: HashMap::new(),
            folds: HashMap::new(),
            ends: HashMap::new(),
            marks: HashMap::new(),
            asked: HashMap::new(),
            bot: None,
            open_files: HashSet::new(),
            open_groups: HashSet::new(),
            keep_work_open: false,
            expanded_galleries: HashSet::new(),
            viewport: (0.0, 0.0),
            scrollbar_room: 0.0,
            following: true,
            follow_output: false,
            anchor: None,
            pinned: None,
            moved: false,
            room: 0.0,
            room_space,
            asked_above,
            asked_shown: None,
            asked_click,
            last_sent: None,
            sends: 0,
            awaiting: false,
            last_offset: 0.0,
            textures: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            shown: true,
            working_row,
            working_icon,
            working_label,
            working: false,
            working_text: "Working…",
            working_since: 0,
            working_step: None,
            working_show,
            working_frame: 0,
            diagrams: Vec::new(),
            dark: false,
            asked_diagrams: HashSet::new(),
            revealing: None,
        }
    }

    pub fn is_working(&self) -> bool {
        self.working
    }

    /// "Running command… · 2m 5s".
    fn working_caption(&self) -> String {
        if self.working_since > 0 {
            let elapsed = Timestamp::now().as_millisecond() - self.working_since;
            format!("{} · {}", self.working_text, format_duration(elapsed))
        } else {
            self.working_text.to_owned()
        }
    }

    /// The server's drawings of the Mermaid blocks, for this theme.
    pub fn set_diagrams(&mut self, diagrams: &[DiagramView], dark: bool) {
        if self.diagrams != diagrams || self.dark != dark {
            self.diagrams = diagrams.to_vec();
            self.dark = dark;
            self.refresh = true;
            self.media_epoch += 1;
        }
    }

    /// Opens the step under way and scrolls to it.
    pub fn reveal_working_step(&mut self) {
        if let Some(id) = self.working_step.clone() {
            self.reveal(id);
        }
    }

    /// Opens a row and scrolls to it, once it has loaded.
    pub fn reveal(&mut self, id: String) {
        self.revealing = Some(id);
        self.refresh = true;
    }

    pub fn advance_working_animation(&mut self) {
        if !self.working {
            return;
        }
        set_label(self.working_label, &self.working_caption());
        if unsafe { Rget_animations_enabled() } == 0 {
            if self.working_frame != 0 {
                self.working_frame = 0;
                set_icon(self.working_icon, icons::loader_frame(0));
            }
            return;
        }
        self.working_frame = (self.working_frame + 1) % icons::LOADER_FRAMES;
        set_icon(self.working_icon, icons::loader_frame(self.working_frame));
    }

    pub fn set_visible(&mut self, show: bool) {
        if self.shown != show {
            self.shown = show;
            visible(self.root, show);
        }
    }

    pub fn image_loaded(&mut self, url: &str, bytes: &[u8]) -> bool {
        // The viewer also loads full-size and neighbour images through the
        // same host path. Only keep textures this transcript asked to show.
        let wanted = self.pending.remove(url);
        self.failed.remove(url);
        if !wanted {
            return false;
        }
        let texture = media::create_texture(bytes);
        if let Some(previous) = self.textures.insert(url.to_owned(), texture)
            && previous != R_INVALID_ID
            && previous != texture
        {
            unsafe { Rtexture_destroy(previous) };
        }
        self.refresh = true;
        self.media_epoch += 1;
        true
    }

    pub fn image_failed(&mut self, url: &str) -> bool {
        if !self.pending.remove(url) {
            return false;
        }
        self.failed.insert(url.to_owned());
        self.refresh = true;
        self.media_epoch += 1;
        true
    }

    pub fn set_glass(&self, glass: bool) {
        material(self.jump, glass, R_MATERIAL_TINTED_GLASS);
    }

    /// Scrolls to your message before or after the one at the top of the view.
    /// Past the last one is the end, before the first the start.
    pub fn step_message(&mut self, delta: i32) {
        // By the lines as drawn: where the others start is an estimate.
        let view = rect(self.scroll).0;
        let above = |limit: f32| {
            self.live.iter().rev().find_map(|line| {
                let root = self.root_of(line)?;
                (rect(root).0 < limit).then(|| self.lines.find(line))?
            })
        };
        // The last line that starts above the view, and the last at its top.
        let (before, at_top) = (above(view - 4.0), above(view + 4.0));
        let yours = |at: &usize| match self.lines.key(*at) {
            Some(Line::Row(id)) => self
                .places
                .get(id)
                .is_some_and(|&place| self.items[place].kind == "user"),
            _ => false,
        };
        let found = if delta < 0 {
            (0..before.map_or(0, |at| at + 1)).rfind(yours)
        } else {
            (at_top.map_or(0, |at| at + 1)..self.lines.len()).find(yours)
        };
        let Some(line) = found.and_then(|at| self.lines.key(at)).cloned() else {
            if delta < 0 {
                unsafe { Rscroll_box_set_offset(self.scroll, 0.0, 0.0) };
            } else {
                self.jump_to_latest();
            }
            return;
        };
        self.hold();
        self.realize(Position::Kept(line, 0.0));
        self.remember_position();
    }

    pub fn jump_to_latest(&mut self) {
        self.unpin();
        self.realize(Position::End);
        self.following = true;
        self.anchor = None;
        self.last_offset = offset(self.scroll);
        visible(self.jump, false);
    }

    pub fn selection(&self, id: &str) -> String {
        self.rows.get(id).map_or_else(String::new, |row| {
            let text = unsafe { Rlabel_get_selected_text(row.text) };
            if text.is_null() {
                return String::new();
            }
            markdown::plain_selection(&unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy())
        })
    }

    /// The reader is looking at something here.
    fn hold(&mut self) {
        self.following = false;
        self.moved = true;
    }

    pub fn toggle_group(&mut self, id: String) {
        self.hold();
        if !self.open_groups.remove(&id) {
            self.open_groups.insert(id);
        }
        self.refresh = true;
    }

    pub fn toggle_files(&mut self, id: String) {
        self.hold();
        if !self.open_files.remove(&id) {
            self.open_files.insert(id);
        }
        self.refresh = true;
    }

    pub fn set_follow_output(&mut self, follow: bool) {
        self.follow_output = follow;
    }

    pub fn set_keep_work_open(&mut self, keep: bool) {
        if self.keep_work_open != keep {
            self.keep_work_open = keep;
            self.refresh = true;
        }
    }

    pub fn toggle_gallery(&mut self, id: String) {
        self.hold();
        if !self.expanded_galleries.remove(&id) {
            self.expanded_galleries.insert(id);
        }
        self.refresh = true;
    }

    /// Returns keyboard focus to the thumbnail that opened the viewer.
    pub fn focus_gallery(&self, id: &str, index: usize) -> bool {
        if let Some(row_id) = id.strip_prefix("row:")
            && let Some(row) = self.rows.get(row_id)
            && row.gallery.focus(index)
        {
            return true;
        }
        if let Some(group_id) = id.strip_prefix("group:")
            && let Some(header) = self.groups.get(group_id)
            && header.gallery.focus(index)
        {
            return true;
        }
        false
    }

    /// Clears a failed inline preview and asks for it again. The retry is
    /// pending immediately so a refresh before the reply cannot queue it twice.
    pub fn retry_inline_image(&mut self, url: &str, cache_key: &str) -> FetchImage {
        self.failed.remove(url);
        self.pending.insert(url.to_owned());
        self.refresh = true;
        self.media_epoch += 1;
        FetchImage {
            url: url.to_owned(),
            cache_key: cache_key.to_owned(),
        }
    }

    /// Opens or closes a row. Returns the id when opening an edit action
    /// should ask the core for its full diff (once per thread).
    pub fn toggle(&mut self, id: String) -> Option<String> {
        let mut changed = false;
        let mut request = false;
        if let Some(row) = self.rows.get(&id)
            && let Some(item) = &row.presentation
        {
            let open = self.expanded.entry(id.clone()).or_insert(!item.collapsed);
            *open = !*open;
            changed = true;
            if *open && item.kind == "file_change" && self.detail_requested.insert(id.clone()) {
                request = true;
            }
        }
        if changed {
            self.hold();
            self.refresh = true;
        }
        request.then_some(id)
    }

    /// How far the end is below the view.
    fn to_end(&self) -> f32 {
        (rect(self.content).1 - rect(self.scroll).1 - offset(self.scroll)).max(0.0)
    }

    /// Any movement up leaves the end; coming down to it takes it again. A
    /// view clamped to a shorter page does neither.
    fn reader_moved(&mut self) {
        // `last_offset` is where the view was last drawn; drawing it moves it on.
        let delta = offset(self.scroll) - self.last_offset;
        if delta < -0.5 && self.to_end() > FOLLOW_SLACK {
            self.hold();
        } else if delta > 0.5 {
            self.moved = true;
            // With room left under a pinned message the end is where the view
            // already stands: following would move it as the reply grows.
            if self.to_end() <= FOLLOW_SLACK && self.room <= 0.5 {
                self.following = true;
                self.unpin();
            }
        }
    }

    fn set_room(&mut self, room: f32) {
        if (self.room - room).abs() > 0.5 {
            self.room = room;
            unsafe { Rwidget_set_size(self.room_space, 0.0, room) };
        }
    }

    fn unpin(&mut self) {
        self.pinned = None;
        self.set_room(0.0);
        visible(self.room_space, false);
    }

    /// Holds the message `id` at the top of the view.
    fn pin(&mut self, id: String) -> Position {
        self.following = false;
        self.moved = false;
        self.pinned = Some(id.clone());
        visible(self.room_space, true);
        // Enough to get there; measured once it is drawn.
        self.set_room(self.viewport.1);
        Position::Kept(Line::Row(id), PIN_GAP)
    }

    /// The room the pinned message needs under the end, as drawn now. Out of
    /// sight, it keeps what it had.
    fn fit_room(&mut self) {
        let Some(root) = self
            .pinned
            .as_ref()
            .and_then(|id| self.rows.get(id))
            .map(|row| row.root)
        else {
            return;
        };
        let below = rect(self.content).0 + rect(self.content).1 - (rect(root).0 - PIN_GAP);
        self.set_room((self.room + rect(self.scroll).1 - below).max(0.0));
    }

    /// Draws and scrolls to a position, then sizes the room under a pinned
    /// message to what was drawn.
    fn settle(&mut self, position: Position) {
        self.realize(position.clone());
        if self.pinned.is_some() {
            self.fit_room();
            self.scroll_to(&position);
        }
    }

    /// The message to hold at the top, if one was just sent: the reader's own,
    /// or one from elsewhere while they are at the end.
    fn sent(&mut self, thread: Option<&ThreadPageView>, switched: bool) -> Option<String> {
        let last = thread.and_then(|page| {
            page.items
                .iter()
                .rev()
                .find(|item| item.kind == "user")
                .map(|item| item.id.clone())
        });
        let sends = thread.map_or(0, |page| page.pending_sends.len());
        if switched {
            self.last_sent = last;
            self.sends = sends;
            self.awaiting = false;
            return None;
        }
        self.awaiting |= sends > self.sends;
        self.sends = sends;
        let new = last.is_some()
            && last != self.last_sent
            && (self.awaiting || (self.following && self.last_sent.is_some()));
        if last.is_some() {
            self.last_sent.clone_from(&last);
        }
        if !new {
            return None;
        }
        self.awaiting = false;
        last
    }

    fn root_of(&self, line: &Line) -> Option<Rid> {
        match line {
            Line::Row(id) => self.rows.get(id).map(|row| row.root),
            Line::Group(id) => self.groups.get(id).map(|header| header.root),
            Line::Fold(id) => self.folds.get(id).map(|header| header.root),
            Line::End(id) => self.ends.get(id).map(|end| end.root),
            Line::Mark(id) => self.marks.get(id).map(|mark| mark.root),
            Line::Asked(id) => self.asked.get(id).map(|line| line.root),
        }
    }

    /// Where the lines start below the top of the scrolled content.
    fn lines_top(&self) -> f32 {
        rect(self.list).0 - rect(self.content).0
    }

    /// The first line in view, and how far below the view's top it starts.
    fn top_anchor(&self) -> Option<(Line, f32)> {
        let y = offset(self.scroll) - self.lines_top();
        let at = self.lines.at(y)?;
        let line = self.lines.key(at)?.clone();
        let distance = match self.root_of(&line) {
            Some(root) => rect(root).0 - rect(self.scroll).0,
            None => self.lines.top(at) - y,
        };
        Some((line, distance))
    }

    /// Scrolls to a position whose lines have widgets.
    fn scroll_to(&self, position: &Position) {
        match position {
            Position::End => unsafe { Rscroll_box_scroll_to_end(self.scroll) },
            Position::Kept(line, distance) => {
                if let Some(root) = self.root_of(line) {
                    let shift = rect(root).0 - rect(self.scroll).0 - distance;
                    if shift.abs() > 0.5 {
                        unsafe {
                            Rscroll_box_set_offset(self.scroll, 0.0, offset(self.scroll) + shift)
                        };
                    }
                }
            }
            Position::Shown(line) => {
                if let Some(root) = self.root_of(line) {
                    unsafe { Rwidget_scroll_into_view(root) };
                }
            }
        }
    }

    /// How far the main transcript's scroll box reaches past the column.
    fn overhang(&self) -> f32 {
        if self.side { 0.0 } else { SCROLLBAR_GUTTER }
    }

    /// The rows keep the column's width, as the composer's under them, whether
    /// or not the scrollbar shows: it stands in the gutter beside the column.
    fn reserve_scrollbar(&mut self) {
        // The scroll box takes the bar's own width off its rows while it shows.
        let scrolls = rect(self.content).1 > rect(self.scroll).1 + 0.5;
        let taken = if scrolls { SCROLLBAR_SIZE } else { 0.0 };
        let room = (self.overhang() - taken).max(0.0);
        if self.scrollbar_room != room {
            self.scrollbar_room = room;
            unsafe { Rslot_set_padding(self.content, 0.0, 0.0, room, 0.0) };
        }
    }

    /// The part of the list in view at a position, from its top.
    fn view_at(&self, position: &Position) -> (f32, f32) {
        let height = self.viewport.1.max(LEAST_VIEW);
        let current = || offset(self.scroll) - self.lines_top();
        let top = |line| self.lines.find(line).map(|at| self.lines.top(at));
        let from = match position {
            Position::End => self.lines.span(0..self.lines.len()) - height,
            Position::Kept(line, distance) => top(line).map_or_else(current, |top| top - distance),
            Position::Shown(line) => top(line).map_or_else(current, |top| top - height / 2.0),
        };
        (from, from + height)
    }

    /// Whether the lines in view, and half a view around them, have widgets.
    fn covered(&self) -> bool {
        let y = offset(self.scroll) - self.lines_top();
        let height = self.viewport.1;
        self.lines
            .range(y - height / 2.0, y + height * 1.5)
            .all(|at| {
                self.lines
                    .key(at)
                    .is_none_or(|line| self.root_of(line).is_some())
            })
    }

    /// Whether a line must keep its widgets out of view: the keyboard is in
    /// it, or text of it is selected.
    fn held(&self, line: &Line) -> bool {
        let Some(root) = self.root_of(line) else {
            return false;
        };
        if let Line::Row(id) = line
            && let Some(row) = self.rows.get(id)
        {
            let selected = unsafe { Rlabel_get_selected_text(row.text) };
            if !selected.is_null() && unsafe { *selected } != 0 {
                return true;
            }
        }
        unsafe {
            let mut widget = Rwindow_get_focused_widget(Rwidget_get_window(root));
            while widget != R_INVALID_ID {
                if widget == root {
                    return true;
                }
                widget = Rwidget_get_parent(widget);
            }
        }
        false
    }

    /// Gives the lines around a position their widgets, takes them from the
    /// others, and scrolls there.
    fn realize(&mut self, position: Position) {
        let mut requests = Vec::new();
        // A line drawn for the first time may be taller or shorter than it
        // was taken to be, and so bring others in or out of view.
        for _ in 0..4 {
            let (from, to) = self.view_at(&position);
            let around = to - from;
            let range = self.lines.range(from - around, to + around);
            let mut wanted: Vec<usize> = range.clone().collect();
            for line in &self.live {
                if let Some(at) = self.lines.find(line)
                    && !range.contains(&at)
                    && self.held(line)
                {
                    wanted.push(at);
                }
            }
            wanted.sort_unstable();
            let changed = self.place(&wanted, &mut requests);
            let moved = self.measure();
            if moved {
                self.space(&wanted);
            }
            if !changed && !moved {
                break;
            }
        }
        for (url, cache_key) in requests {
            if self.pending.insert(url.clone()) {
                self.actions
                    .borrow_mut()
                    .push(Action::FetchImage(FetchImage { url, cache_key }));
            }
        }
        self.scroll_to(&position);
    }

    /// Takes the height every line with widgets has now.
    fn measure(&mut self) -> bool {
        let heights: Vec<_> = self
            .live
            .iter()
            .filter_map(|line| {
                let height = rect(self.root_of(line)?).1;
                let padding = match line {
                    Line::Row(id) => {
                        2.0 * ROW_PADDING + self.rows.get(id).map_or(0.0, |row| row.lead)
                    }
                    _ => 0.0,
                };
                (height > 0.0).then(|| (line.clone(), height + padding))
            })
            .collect();
        self.lines.measure(heights)
    }

    /// The runs of lines without widgets around `wanted`, each with how many
    /// lines with widgets come before it.
    fn gaps(&self, wanted: &[usize]) -> Vec<(usize, f32)> {
        let mut gaps = Vec::new();
        let mut next = 0;
        for (before, &at) in wanted.iter().enumerate() {
            if at > next {
                gaps.push((before, self.lines.span(next..at)));
            }
            next = at + 1;
        }
        if next < self.lines.len() {
            gaps.push((wanted.len(), self.lines.span(next..self.lines.len())));
        }
        gaps
    }

    /// Sizes the spacers. Returns those in use, in order.
    fn space(&mut self, wanted: &[usize]) -> Vec<(usize, Rid)> {
        let gaps = self.gaps(wanted);
        while self.spacers.len() > gaps.len() {
            if let Some((spacer, _)) = self.spacers.pop() {
                unsafe { Rwidget_destroy(spacer) };
            }
        }
        while self.spacers.len() < gaps.len() {
            let spacer = add(self.list, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            self.spacers.push((spacer, -1.0));
        }
        gaps.into_iter()
            .zip(&mut self.spacers)
            .map(|((before, height), (spacer, last))| {
                if *last != height {
                    *last = height;
                    unsafe { Rwidget_set_size(*spacer, 0.0, height) };
                }
                (before, *spacer)
            })
            .collect()
    }

    /// Makes `wanted` the lines with widgets, each up to date.
    fn place(&mut self, wanted: &[usize], requests: &mut Vec<(String, String)>) -> bool {
        let next: Vec<Line> = wanted
            .iter()
            .filter_map(|&at| self.lines.key(at).cloned())
            .collect();
        let changed = next != self.live;
        if changed {
            let keep: HashSet<&Line> = next.iter().collect();
            for line in std::mem::take(&mut self.live) {
                if !keep.contains(&line) {
                    let root = match &line {
                        Line::Row(id) => self.rows.remove(id).map(|row| row.root),
                        Line::Group(id) => self.groups.remove(id).map(|header| header.root),
                        Line::Fold(id) => self.folds.remove(id).map(|header| header.root),
                        Line::End(id) => self.ends.remove(id).map(|end| end.root),
                        Line::Mark(id) => self.marks.remove(id).map(|mark| mark.root),
                        Line::Asked(id) => self.asked.remove(id).map(|line| line.root),
                    };
                    if let Some(root) = root {
                        unsafe { Rwidget_destroy(root) };
                    }
                }
            }
        }
        for line in &next {
            match line {
                Line::Row(id) => self.show_row(id, requests),
                Line::Group(id) => self.show_group(id, requests),
                Line::Fold(id) => self.show_fold(id),
                Line::End(id) => self.show_end(id),
                Line::Mark(id) => self.show_mark(id),
                Line::Asked(id) => self.show_asked(id),
            }
        }
        let spacers = self.space(wanted);
        if changed {
            let mut spacers = spacers.into_iter().peekable();
            let mut roots = Vec::with_capacity(next.len() + 2);
            for (before, line) in next.iter().enumerate() {
                while let Some((_, spacer)) = spacers.next_if(|(at, _)| *at == before) {
                    roots.push(spacer);
                }
                roots.extend(self.root_of(line));
            }
            roots.extend(spacers.map(|(_, spacer)| spacer));
            for (index, root) in roots.into_iter().enumerate() {
                let index = index as i32;
                unsafe {
                    if Rwidget_get_child(self.list, index) != root {
                        Rwidget_insert_child(self.list, root, index);
                    }
                }
            }
            self.live = next;
        }
        changed
    }

    /// Whether a row's details are open.
    fn is_open(&self, item: &ItemView) -> bool {
        item.find_active
            || self
                .expanded
                .get(&item.id)
                .copied()
                .unwrap_or(!item.collapsed)
    }

    fn group_open(&self, group: &str) -> bool {
        self.open_groups.contains(group)
            || self.found.as_ref().is_some_and(|(_, found)| found == group)
    }

    fn fold_open(&self, fold: &str) -> bool {
        self.open_groups.contains(fold) != self.keep_work_open
            || self.found.as_ref().is_some_and(|(found, _)| found == fold)
    }

    fn show_fold(&mut self, id: &str) {
        let open = self.fold_open(id);
        let Some(item) = self.folded.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        self.folds
            .entry(id.to_owned())
            .or_insert_with(|| FoldHeader::new(id, &self.actions, self.side))
            .update(&item.fold_summary, open);
    }

    /// Whether the text of a message no person typed is shown.
    fn asked_open(&self, item: &ItemView) -> bool {
        item.find_active || self.open_groups.contains(&format!("asked:{}", item.id))
    }

    fn show_mark(&mut self, id: &str) {
        let Some(item) = self.places.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        let Some(mark) = item.mark.as_deref() else {
            return;
        };
        self.marks
            .entry(id.to_owned())
            .or_insert_with(MarkLine::new)
            .update(mark, self.bot.as_ref(), self.dark);
    }

    fn show_asked(&mut self, id: &str) {
        let Some(item) = self.places.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        let Some(mark) = item.mark.as_deref() else {
            return;
        };
        let open = self.asked_open(item);
        self.asked
            .entry(id.to_owned())
            .or_insert_with(|| AskedLine::new(id, &self.actions, self.side))
            .update(mark, open, self.bot.is_some());
    }

    fn show_end(&mut self, id: &str) {
        let Some(item) = self.places.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        self.ends
            .entry(id.to_owned())
            .or_insert_with(|| TurnEnd::new(item))
            .update(item, self.open_files.contains(id), &self.actions, self.side);
    }

    /// A turn's buttons show on its latest turn, and where the pointer or the
    /// keyboard is on the turn's last line or its reply.
    fn show_buttons(&mut self) {
        let mut around = Vec::new();
        unsafe {
            let window = Rwidget_get_window(self.root);
            for mut widget in [
                Rwindow_get_hovered_widget(window),
                Rwindow_get_focused_widget(window),
            ] {
                while widget != R_INVALID_ID && widget != self.list {
                    around.push(widget);
                    widget = Rwidget_get_parent(widget);
                }
            }
        }
        for (id, end) in &mut self.ends {
            let at = self.places.get(id).copied();
            let reply = at
                .and_then(|at| self.items.get(at)?.turn_end.as_deref())
                .and_then(|end| self.rows.get(&end.reply_id));
            let latest = at.is_some_and(|at| at + 1 == self.items.len());
            end.show_buttons(
                latest
                    || around.contains(&end.root)
                    || reply.is_some_and(|row| around.contains(&row.root)),
            );
        }
        for row in self.rows.values() {
            if row.kind == "user" && !self.side {
                let shown = around.contains(&row.root)
                    || row.presentation.as_ref().is_some_and(|item| item.truncated);
                unsafe { Rwidget_set_opacity(row.actions, if shown { 1.0 } else { 0.0 }) };
            }
        }
    }

    /// Lists the lines there are: every row but those in a closed group.
    fn list_lines(&mut self) {
        let mut lines = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let asked = item
                .mark
                .as_ref()
                .is_some_and(|mark| !mark.origin_kind.is_empty());
            let folded = self.folded.contains_key(&item.fold) && !self.fold_open(&item.fold);
            // What a closed fold hides has no line but above the fold's own.
            if (!folded || !item.fold_summary.is_empty())
                && item
                    .mark
                    .as_ref()
                    .is_some_and(|mark| !mark.day_label.is_empty() || mark.bot_speaks)
            {
                lines.push((Line::Mark(item.id.clone()), metrics::STEP_HEIGHT));
            }
            if !item.fold_summary.is_empty() {
                lines.push((Line::Fold(item.fold.clone()), metrics::STEP_HEIGHT));
            }
            if !folded && asked {
                lines.push((Line::Asked(item.id.clone()), metrics::STEP_HEIGHT));
            }
            if !folded && (!asked || self.asked_open(item)) {
                if !item.group_summary.is_empty() {
                    lines.push((Line::Group(item.group.clone()), metrics::STEP_HEIGHT));
                }
                if !self.headed.contains_key(&item.group) || self.group_open(&item.group) {
                    let height = estimated_height(item, self.is_open(item), self.viewport.0);
                    lines.push((Line::Row(item.id.clone()), height));
                }
            }
            if item.turn_end.is_some() {
                lines.push((Line::End(item.id.clone()), metrics::STEP_HEIGHT));
            }
        }
        self.lines.set_width(self.viewport.0);
        self.lines.set_lines(lines);
    }

    fn remember_position(&mut self) {
        self.last_offset = offset(self.scroll);
        self.anchor = if self.following {
            None
        } else {
            self.top_anchor()
        };
        visible(self.jump, !self.following && self.to_end() > JUMP_SLACK);
        self.show_asked_above();
    }

    /// Names the message the lines at the top of the view answer.
    fn show_asked_above(&mut self) {
        // Past the gap a held message leaves over itself.
        let y = offset(self.scroll) - self.lines_top() + PIN_GAP + 1.0;
        let asked = self.lines.at(y).and_then(|top| {
            (0..=top)
                .rev()
                .find_map(|at| match self.lines.key(at) {
                    Some(Line::Row(id)) => self
                        .places
                        .get(id)
                        .and_then(|&place| self.items.get(place))
                        .filter(|item| item.kind == "user" && !item.text.trim().is_empty())
                        .map(|item| (at, item)),
                    _ => None,
                })
                // The message itself in view names nothing.
                .filter(|(at, _)| *at != top)
                .map(|(_, item)| item)
        });
        let id = asked.map(|item| item.id.clone());
        if id == self.asked_shown {
            return;
        }
        if let Some(item) = asked {
            let first = item.text.trim().lines().next().unwrap_or_default();
            let mut short: String = first.chars().take(ASKED_CHARS).collect();
            if short.len() < first.len() {
                short.push('…');
            }
            unsafe { Rbutton_set_text(self.asked_above, string(&short).as_ptr()) };
            self.asked_click.borrow_mut().clone_from(&item.id);
        }
        visible(self.asked_above, id.is_some());
        self.asked_shown = id;
    }

    /// Brings a group's heading in step with the row that gives it.
    fn show_group(&mut self, id: &str, requests: &mut Vec<(String, String)>) {
        let Some(item) = self.headed.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        let open = self.group_open(id);
        let gallery_open = self.expanded_galleries.contains(&format!("group:{id}"));
        let (width, media) = (self.viewport.0, self.media_epoch);
        let header = self
            .groups
            .entry(id.to_owned())
            .or_insert_with(|| GroupHeader::new(id, &item.group_summary, &self.actions, self.side));
        if let Some(last) = &header.applied
            && last.is(item, open, gallery_open, width, media)
        {
            return;
        }
        header.update(
            &item.group_summary,
            open,
            gallery_open,
            &item.group_images,
            width,
            &self.textures,
            &self.actions,
        );
        header
            .gallery
            .sync(&self.textures, &self.pending, &self.failed, requests);
        header.applied = Some(Applied {
            item: item.clone(),
            open,
            gallery_open,
            width,
            has_media: !item.group_images.is_empty(),
            media,
        });
    }

    /// Brings a row in step with its item.
    fn show_row(&mut self, id: &str, requests: &mut Vec<(String, String)>) {
        let Some(item) = self.places.get(id).and_then(|&at| self.items.get(at)) else {
            return;
        };
        let open = self.is_open(item);
        let gallery_open = self.expanded_galleries.contains(id);
        let (width, media) = (self.viewport.0, self.media_epoch);
        let actions = &self.actions;
        let row = self
            .rows
            .entry(id.to_owned())
            .or_insert_with(|| Row::new(item, actions, self.side));
        if let Some(last) = &row.applied
            && last.is(item, open, gallery_open, width, media)
        {
            return;
        }
        row.update(item, actions);

        let diagrams = diagrams(item, &self.diagrams, self.dark);
        let mut images = item.images.clone();
        let mut drawn = Vec::new();
        let mut note = "";
        for diagram in &diagrams {
            if self.asked_diagrams.insert(diagram.request.clone()) {
                actions.borrow_mut().push(Action::core(Event::LoadDiagram {
                    key: diagram.key.clone(),
                    source: item.blocks[diagram.block].text.clone(),
                    dark: self.dark,
                }));
            }
            note = diagram.note;
            if let Some(url) = &diagram.url {
                if self.textures.contains_key(url) {
                    drawn.push(diagram.block);
                }
                images.push(ImageView {
                    name: "Diagram".into(),
                    url: url.clone(),
                    cache_key: diagram.key.clone(),
                    ..Default::default()
                });
            }
        }
        row.draw(item, drawn, note, actions);
        row.sync_media(
            item,
            &images,
            actions,
            &self.textures,
            &self.pending,
            &self.failed,
            requests,
            width,
            gallery_open,
        );
        row.set_expanded(item, open);
        if item.kind == "user" {
            unsafe {
                Rwidget_set_max_size(row.body, (width * metrics::BUBBLE_SHARE).max(240.0), -1.0)
            };
        }
        // More room above a turn than between its rows.
        let lead = if item.starts_turn && self.places.get(id) != Some(&0) {
            metrics::TURN_GAP - metrics::ROW_GAP
        } else {
            0.0
        };
        if row.lead != lead {
            row.lead = lead;
            unsafe { Rslot_set_padding(row.root, 0.0, lead + ROW_PADDING, 0.0, ROW_PADDING) };
        }
        row.applied = Some(Applied {
            item: item.clone(),
            open,
            gallery_open,
            width,
            has_media: !item.images.is_empty() || !diagrams.is_empty(),
            media,
        });
    }

    pub fn update(
        &mut self,
        thread: Option<&ThreadPageView>,
        view_changed: bool,
        changes: &Changes,
        actions: &Actions,
    ) {
        self.refresh_lines(thread, view_changed, changes, actions);
        self.show_buttons();
    }

    fn refresh_lines(
        &mut self,
        thread: Option<&ThreadPageView>,
        view_changed: bool,
        changes: &Changes,
        actions: &Actions,
    ) {
        self.reserve_scrollbar();
        let viewport = (width(self.scroll) - self.overhang(), rect(self.scroll).1);
        let viewport = if is_visible(self.scroll) {
            viewport
        } else {
            (0.0, 0.0)
        };
        let resized = self.viewport != viewport;
        // A scroll that has not been seen yet is still the reader's.
        if !resized && viewport.1 > 0.0 {
            self.reader_moved();
        }
        self.viewport = viewport;
        let switched =
            view_changed || self.thread.as_deref() != thread.map(|thread| thread.id.as_str());
        let visible_viewport = viewport.0 > 0.0 && viewport.1 > 0.0;
        let next_working = thread.is_some_and(|page| page.working);
        let next_working_text = match thread
            .and_then(|page| page.working_activity.as_ref())
            .and_then(|activity| activity.kind.as_deref())
        {
            Some("starting") => "Starting…",
            Some("reasoning") => "Thinking…",
            Some("command") => "Running command…",
            Some("edit") | Some("file_change") => "Editing files…",
            Some("search") => "Searching…",
            Some("web") | Some("fetch") => "Browsing web…",
            Some("plan") => "Planning…",
            _ => "Working…",
        };
        let next_working_text = if thread.is_some_and(|page| page.status == "approval") {
            "Waiting for you"
        } else {
            next_working_text
        };
        let next_since = thread.map_or(0, |page| page.working_since_ms);
        let next_step = thread
            .and_then(|page| page.working_activity.as_ref())
            .and_then(|activity| activity.step_item_id.clone());
        let working_changed = self.working != next_working
            || self.working_since != next_since
            || self.working_step != next_step
            || (next_working && self.working_text != next_working_text);
        let changed = switched
            || changes.thread_order
            || changes.thread_header
            || !changes.rows.is_empty()
            || self.refresh
            || self
                .revealing
                .as_ref()
                .is_some_and(|id| self.places.contains_key(id))
            || working_changed;
        if !resized && !changed {
            if visible_viewport && self.last_offset != offset(self.scroll) {
                if !self.covered() {
                    let position = match self.top_anchor() {
                        Some((line, distance)) if !self.following => Position::Kept(line, distance),
                        _ => Position::End,
                    };
                    self.settle(position);
                }
                self.remember_position();
            }
            return;
        }
        let anchor = if switched || self.following {
            None
        } else if resized || !visible_viewport {
            self.anchor.clone()
        } else {
            self.top_anchor()
        };
        let mut position = match anchor {
            Some((line, distance)) => Position::Kept(line, distance),
            None => Position::End,
        };
        if !changed {
            self.lines.set_width(viewport.0);
            self.settle(position);
            if visible_viewport {
                self.remember_position();
            }
            return;
        }
        let refresh = std::mem::take(&mut self.refresh);
        if switched {
            unsafe { Rwidget_clear_children(self.list) };
            self.rows.clear();
            self.lines.clear();
            self.live.clear();
            self.spacers.clear();
            self.found = None;
            self.expanded.clear();
            self.detail_requested.clear();
            self.groups.clear();
            self.folds.clear();
            self.ends.clear();
            self.marks.clear();
            self.asked.clear();
            self.open_files.clear();
            self.open_groups.clear();
            self.expanded_galleries.clear();
            self.active_match = None;
            self.revealing = None;
            self.thread = thread.map(|page| page.id.clone());
            self.following = true;
            self.unpin();
        }
        self.bot = thread
            .and_then(|page| page.bot.as_ref())
            .map(|bot| (bot.bot_name.clone(), bot.bot_look.clone()));
        let items = thread.map_or(&[] as &[Arc<ItemView>], |page| &page.items);
        let revealed = self
            .revealing
            .as_ref()
            .and_then(|id| items.iter().find(|item| item.id == *id));
        if let Some(item) = revealed {
            if !item.group.is_empty() {
                self.open_groups.insert(item.group.clone());
            }
            if !item.fold.is_empty() && !self.fold_open(&item.fold) {
                if self.keep_work_open {
                    self.open_groups.remove(&item.fold);
                } else {
                    self.open_groups.insert(item.fold.clone());
                }
            }
            self.expanded.insert(item.id.clone(), true);
        }
        // A step may join or leave a group without the order changing.
        let regrouped = changes.rows.iter().any(|id| {
            let at = self.places.get(id);
            let item = at.and_then(|&at| items.get(at));
            let last = at.and_then(|&at| self.items.get(at));
            item.zip(last).is_some_and(|(item, last)| {
                item.group != last.group
                    || item.group_summary.is_empty() != last.group_summary.is_empty()
                    || item.fold != last.fold
                    || item.fold_summary.is_empty() != last.fold_summary.is_empty()
                    || item.turn_end.is_some() != last.turn_end.is_some()
                    || item.mark != last.mark
            })
        });
        let reordered = changes.thread_order || switched || regrouped;
        if reordered {
            self.items = items.to_vec();
            self.places = items
                .iter()
                .enumerate()
                .map(|(at, item)| (item.id.clone(), at))
                .collect();
            self.headed = items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.group_summary.is_empty())
                .map(|(at, item)| (item.group.clone(), at))
                .collect();
            self.folded = items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.fold_summary.is_empty())
                .map(|(at, item)| (item.fold.clone(), at))
                .collect();
        } else {
            for id in &changes.rows {
                if let Some(&at) = self.places.get(id)
                    && let (Some(kept), Some(item)) = (self.items.get_mut(at), items.get(at))
                {
                    kept.clone_from(item);
                }
            }
        }

        let active = thread
            .and_then(|page| page.find.as_ref())
            .and_then(|find| Some((find.active_item_id.clone()?, find.active)));
        let reveal_match = active != self.active_match;
        self.active_match = active;
        let found = items
            .iter()
            .find(|item| item.find_active)
            .map(|item| (item.fold.clone(), item.group.clone()));
        if reordered || refresh || resized || revealed.is_some() || self.found != found {
            self.found = found;
            self.list_lines();
        }
        let next_parent = thread.and_then(|page| {
            page.parent
                .as_ref()
                .map(|p| (p.thread_id.clone(), p.title.clone(), p.relation.clone()))
        });
        if switched || self.parent_state != next_parent {
            unsafe { Rwidget_clear_children(self.parent_banner) };
            if let Some((parent_id, title, rel)) = &next_parent {
                let icon_name = if rel == "fork" { "git-branch" } else { "bot" };
                let prefix = match rel.as_str() {
                    "subagent" => "Subagent of",
                    "side_chat" => "Side chat of",
                    _ => "Forked from",
                };
                let glyph = icon(self.parent_banner, icon_name, 14.0);
                let label_w = add(self.parent_banner, label(prefix, 12.0, false));
                class(label_w, "meta");
                let btn = add(
                    self.parent_banner,
                    button(
                        if title.is_empty() {
                            "Parent thread"
                        } else {
                            title
                        },
                        R_BUTTON_FLAT,
                        actions,
                        Action::core(Event::SelectThread {
                            thread_id: parent_id.clone(),
                        }),
                    ),
                );
                class(btn, "chip");
                unsafe {
                    Rslot_set_valign(glyph, R_VALIGN_CENTER);
                    Rslot_set_valign(label_w, R_VALIGN_CENTER);
                    Rslot_set_valign(btn, R_VALIGN_CENTER);
                }
            }
            self.parent_state = next_parent;
        }
        visible(self.parent_banner, self.parent_state.is_some());
        visible(self.older, thread.is_some_and(|page| page.has_earlier));
        enabled(self.older, thread.is_some_and(|page| !page.loading_earlier));
        let message = if items.is_empty() && thread.is_some_and(|page| page.loading) {
            "Loading conversation…"
        } else if items.is_empty() && thread.is_some() {
            "No messages yet"
        } else {
            ""
        };
        set_label(self.message, message);
        visible(self.message, !message.is_empty());
        if working_changed || switched {
            self.working = next_working;
            self.working_text = next_working_text;
            self.working_since = next_since;
            self.working_step = next_step;
            if next_working {
                set_label(self.working_label, &self.working_caption());
                visible(self.working_show, self.working_step.is_some());
                visible(self.working_row, true);
            } else {
                self.working_frame = 0;
                set_icon(self.working_icon, icons::loader_frame(0));
                visible(self.working_row, false);
            }
        }
        if let Some(id) = self.sent(thread, switched) {
            if self.follow_output {
                self.following = true;
                self.unpin();
                position = Position::End;
            } else {
                position = self.pin(id);
            }
        } else if let Some(id) = self.pinned.clone() {
            if !self.places.contains_key(&id) {
                self.unpin();
            } else if !self.moved {
                position = Position::Kept(Line::Row(id), PIN_GAP);
            }
        }
        if visible_viewport {
            if let Some(item) = revealed {
                position = Position::Shown(Line::Row(item.id.clone()));
                self.revealing = None;
                self.hold();
            } else if reveal_match && let Some((id, _)) = &self.active_match {
                position = Position::Shown(Line::Row(id.clone()));
                self.hold();
            }
            self.settle(position);
            self.remember_position();
        } else {
            self.settle(position);
            if switched {
                self.anchor = None;
            }
        }
    }
}
