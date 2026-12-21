use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::{cell::RefCell, rc::Rc};

use domovoi_core::Event;
use domovoi_core::view::{
    DiagramView, DiffFileView, ImageView, ItemView, MarkdownBlock, MarkdownRun, ThreadPageView,
};
use domovoi_raven::{Changes, markdown, transcript_text};
use jiff::{Timestamp, tz::TimeZone};
use raven::*;

use super::dialog::{Field, Prompt};
use super::gallery::Density;
use super::icons;
use super::inline_gallery::InlineGallery;
use super::media::{self, FetchImage};
use super::ui::Action;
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

struct Row {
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
    ask: Rid,
    fork: Rid,
    implement: Rid,
    disclosure: Rid,
    disclosure_icon: Rid,
    diff_bar: Rid,
    diff_title: Rid,
    diff_add: Rid,
    diff_del: Rid,
    diff_view: Rid,
    diff_revert: Rid,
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

fn format_duration(ms: i64) -> String {
    let secs = (ms.max(0) + 500) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn timing_text(item: &ItemView) -> String {
    let mut parts = Vec::new();
    if item.run_started_ms > 0 {
        if let Ok(timestamp) = Timestamp::from_millisecond(item.run_started_ms) {
            parts.push(
                timestamp
                    .to_zoned(TimeZone::system())
                    .strftime("%H:%M")
                    .to_string(),
            );
        }
    }
    if item.run_duration_ms > 0 {
        parts.push(format_duration(item.run_duration_ms));
    }
    parts.join(" · ")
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
        padding(root, 0.0, 2.0);

        // Diff summary bar (checkpoints).
        let diff_bar = card(root, "diff-summary", 11.0, 8.0);
        unsafe { Rwidget_set_name(diff_bar, c"diff-summary-bar".as_ptr()) };
        let diff_row = add(diff_bar, panel(R_WIDGET_HBOX, 8.0));
        let diff_icon = icon(diff_row, "diff", 14.0);
        let diff_title = add(diff_row, label("", 13.0, true));
        let diff_add = add(diff_row, label("", 12.0, false));
        class(diff_add, "diff-add");
        let diff_del = add(diff_row, label("", 12.0, false));
        class(diff_del, "diff-del");
        fill(diff_row, unsafe { Rwidget_create(R_WIDGET_SPACER) });
        let view_intent = item
            .checkpoint
            .as_deref()
            .map(|checkpoint| {
                Action::OpenDiffSource(if checkpoint.diff_source.is_empty() {
                    format!("turn:{}", checkpoint.turn_count)
                } else {
                    checkpoint.diff_source.clone()
                })
            })
            .unwrap_or(Action::ToggleActivity {
                id: item.id.clone(),
                side,
            });
        let revert_intent = item
            .checkpoint
            .as_deref()
            .map(|checkpoint| Action::Confirm {
                title: "Revert to here?".into(),
                detail: checkpoint.label.clone(),
                event: Box::new(Event::Revert {
                    checkpoint_id: checkpoint.id.clone(),
                }),
            })
            .unwrap_or(Action::ToggleActivity {
                id: item.id.clone(),
                side,
            });
        let diff_view = add(
            diff_row,
            button("View Diff", R_BUTTON_FLAT, actions, view_intent),
        );
        class(diff_view, "link-action");
        let diff_revert = add(
            diff_row,
            button("Revert to Here", R_BUTTON_FLAT, actions, revert_intent),
        );
        class(diff_revert, "link-action");
        unsafe {
            Rlabel_set_wrap(diff_title, 0);
            Rlabel_set_wrap(diff_add, 0);
            Rlabel_set_wrap(diff_del, 0);
            for widget in [diff_icon, diff_title, diff_add, diff_del] {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
            }
        }
        visible(diff_bar, false);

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
        let tool_icon = icon(heading, "wrench", 13.0);
        let verb = add(heading, label("", 12.5, false));
        class(verb, "meta");
        let title = add(heading, label("", 12.5, false));
        class(title, "meta");
        unsafe { Rslot_set_fill(title, 1.0) };
        let badge = add(heading, label("", 11.0, false));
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
                "user" | "assistant" | "plan" | "error" | "reasoning" | "checkpoint"
            );
        let is_file_change = item.kind == "file_change";
        let body = if is_user {
            let border = card(root, "user-message", 12.0, 10.0);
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
        if !matches!(
            item.kind.as_str(),
            "user" | "assistant" | "plan" | "checkpoint"
        ) {
            // Tool media sits directly under the summary line, before any output.
            unsafe {
                Rwidget_remove_child(root, media);
                Rwidget_insert_child(root, media, 2);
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
            12.5
        } else if is_reasoning {
            13.5
        } else if is_notice {
            14.0
        } else if is_user {
            14.5
        } else {
            15.0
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
        let edit = if item.kind == "user" && !side {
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
        let copy = if item.kind == "assistant" {
            icon_button(
                actions_row,
                "",
                "copy",
                24.0,
                24.0,
                actions,
                Action::CopyMessage {
                    id: item.id.clone(),
                    side,
                },
                "Copy",
                "icon-btn",
            )
        } else if changed_lines(item) {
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
        let ask = if item.kind == "assistant" && !side {
            icon_button(
                actions_row,
                "",
                "message-square",
                24.0,
                24.0,
                actions,
                Action::AskSideChat {
                    id: item.id.clone(),
                    quote: None,
                },
                "Ask in side chat",
                "icon-btn",
            )
        } else {
            let widget = icon_button(
                actions_row,
                "",
                "message-square",
                24.0,
                24.0,
                actions,
                Action::ToggleActivity {
                    id: item.id.clone(),
                    side,
                },
                "Ask in side chat",
                "icon-btn",
            );
            visible(widget, false);
            widget
        };
        let fork = if item.kind == "assistant" && !side {
            icon_button(
                actions_row,
                "",
                "git-branch",
                24.0,
                24.0,
                actions,
                Action::core(Event::ForkFromItem {
                    item_id: item.id.clone(),
                }),
                "Fork here",
                "icon-btn",
            )
        } else {
            let widget = icon_button(
                actions_row,
                "",
                "git-branch",
                24.0,
                24.0,
                actions,
                Action::ToggleActivity {
                    id: item.id.clone(),
                    side,
                },
                "Fork here",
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

        let timing = add(root, label("", 11.0, false));
        class(timing, "muted");
        visible(timing, false);

        Self {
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
            ask,
            fork,
            implement,
            disclosure,
            disclosure_icon,
            diff_bar,
            diff_title,
            diff_add,
            diff_del,
            diff_view,
            diff_revert,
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

        if let Some(checkpoint) = item.checkpoint.as_deref() {
            let title = if item.title.is_empty() {
                format!("{} files changed", checkpoint.files_changed)
            } else {
                item.title.to_string()
            };
            set_label(self.diff_title, &title);
            set_label(self.diff_add, &format!("+{}", checkpoint.additions));
            set_label(self.diff_del, &format!("-{}", checkpoint.deletions));
            visible(
                self.diff_add,
                checkpoint.additions > 0 || checkpoint.deletions > 0,
            );
            visible(self.diff_del, checkpoint.deletions > 0);
            visible(self.diff_view, true);
            visible(self.diff_revert, checkpoint.can_revert);
            visible(self.diff_bar, true);
            visible(self.heading, false);
            visible(self.body, false);
            visible(self.media, false);
            visible(self.actions, false);
        } else {
            visible(self.diff_bar, false);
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
                    Rimage_set_texture(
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
                    Rimage_set_texture(self.tool_icon, icons::texture(glyph_name));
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
            visible(self.edit, item.kind == "user" && !self.side);
            visible(self.copy, item.kind == "assistant" || changed_lines(item));
            visible(
                self.ask,
                item.kind == "assistant" && !item.streaming && !self.side,
            );
            visible(
                self.fork,
                item.kind == "assistant" && !self.side && item.can_fork_here,
            );
            visible(self.implement, false);
            let visible_actions = item.truncated
                || item.can_retry
                || matches!(item.kind.as_str(), "user" | "assistant");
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
        let mut meta = timing_text(item);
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
        if item.checkpoint.is_some() {
            visible(self.media, false);
            return;
        }
        let available = if item.kind == "user" {
            (width * 0.72).clamp(220.0, 520.0)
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
        visible(self.body, open);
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
            Rimage_set_texture(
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
    root: Rid,
    summary: Rid,
    chevron: Rid,
    icon: Rid,
    label: Rid,
    gallery: InlineGallery,
}

impl GroupHeader {
    fn new(parent: Rid, id: &str, summary: &str, actions: &Actions, side: bool) -> Self {
        let root = add(parent, panel(R_WIDGET_VBOX, 4.0));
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
        let icon_widget = icon(row, "wrench", 13.0);
        let label = fill(row, label(summary, 12.5, false));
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
            Rimage_set_texture(
                self.chevron,
                icons::texture(if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                }),
            );
            Rimage_set_texture(self.icon, icons::texture(summary_icon(summary)));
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
    visible_rows: Vec<Rid>,
    thread: Option<String>,
    jump: Rid,
    expanded: HashMap<String, bool>,
    detail_requested: HashSet<String>,
    active_match: Option<(String, u32)>,
    refresh: bool,
    side: bool,
    groups: HashMap<String, GroupHeader>,
    open_groups: HashSet<String>,
    expanded_galleries: HashSet<String>,
    viewport: (f32, f32),
    following: bool,
    anchor: Option<(Rid, f32)>,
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
                Action::core(Event::LoadEarlier),
            ),
        );
        class(older, "btn-secondary btn-pill");
        let parent_banner = add(content, panel(R_WIDGET_HBOX, 6.0));
        unsafe { Rwidget_set_name(parent_banner, c"parent-banner".as_ptr()) };
        visible(parent_banner, false);
        let message = add(content, label("", 13.0, false));
        class(message, "muted");
        let list = add(content, panel(R_WIDGET_VBOX, SIDEBAR_INSET));
        let working_row = card(content, "working-callout", 12.0, 8.0);
        if !side {
            unsafe { Rwidget_set_name(working_row, c"working-indicator".as_ptr()) };
        }
        let working_body = add(working_row, panel(R_WIDGET_HBOX, 8.0));
        let working_icon = icon(working_body, "loader", 14.0);
        let working_label = add(working_body, label("Working…", 13.0, false));
        class(working_label, "row-title");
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
            visible_rows: Vec::new(),
            thread: None,
            jump,
            expanded: HashMap::new(),
            detail_requested: HashSet::new(),
            active_match: None,
            refresh: false,
            side,
            groups: HashMap::new(),
            open_groups: HashSet::new(),
            expanded_galleries: HashSet::new(),
            viewport: (0.0, 0.0),
            following: true,
            anchor: None,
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
                unsafe { Rimage_set_texture(self.working_icon, icons::loader_frame(0)) };
            }
            return;
        }
        self.working_frame = (self.working_frame + 1) % icons::LOADER_FRAMES;
        unsafe { Rimage_set_texture(self.working_icon, icons::loader_frame(self.working_frame)) };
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
        true
    }

    pub fn image_failed(&mut self, url: &str) -> bool {
        if !self.pending.remove(url) {
            return false;
        }
        self.failed.insert(url.to_owned());
        self.refresh = true;
        true
    }

    pub fn set_glass(&self, glass: bool) {
        material(self.jump, glass, R_MATERIAL_TINTED_GLASS);
    }

    pub fn jump_to_latest(&mut self) {
        unsafe { Rscroll_box_scroll_to_end(self.scroll) };
        self.following = true;
        self.anchor = None;
        visible(self.jump, false);
    }

    pub fn selection(&self, id: &str) -> String {
        self.rows.get(id).map_or_else(String::new, |row| {
            let text = unsafe { Rlabel_get_selected_text(row.text) };
            if text.is_null() {
                return String::new();
            }
            unsafe { std::ffi::CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned()
        })
    }

    pub fn toggle_group(&mut self, id: String) {
        if !self.open_groups.remove(&id) {
            self.open_groups.insert(id);
        }
        self.refresh = true;
    }

    pub fn toggle_gallery(&mut self, id: String) {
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
            self.refresh = true;
        }
        request.then_some(id)
    }

    fn at_end(&self) -> bool {
        rect(self.content).1 - rect(self.scroll).1 - offset(self.scroll) < 48.0
    }

    fn top_anchor(&self) -> Option<(Rid, f32)> {
        let scroll_top = rect(self.scroll).0;
        let first = self.visible_rows.partition_point(|widget| {
            let (top, height) = rect(*widget);
            top + height <= scroll_top
        });
        let widget = *self.visible_rows.get(first)?;
        Some((widget, rect(widget).0 - scroll_top))
    }

    fn restore_anchor(&self, anchor: Option<(Rid, f32)>) {
        if let Some((widget, old_y)) = anchor
            && unsafe {
                Rwidget_is_valid(widget) != 0 && Rwidget_get_visibility(widget) == R_VISIBLE
            }
        {
            let shift = rect(widget).0 - rect(self.scroll).0 - old_y;
            unsafe { Rscroll_box_set_offset(self.scroll, 0.0, offset(self.scroll) + shift) };
        }
    }

    fn remember_position(&mut self) {
        self.following = self.at_end();
        self.last_offset = offset(self.scroll);
        self.anchor = if self.following {
            None
        } else {
            self.top_anchor()
        };
        visible(self.jump, !self.following);
    }

    pub fn update(
        &mut self,
        thread: Option<&ThreadPageView>,
        view_changed: bool,
        changes: &Changes,
        actions: &Actions,
    ) {
        let viewport = (width(self.scroll), rect(self.scroll).1);
        let viewport = if is_visible(self.scroll) {
            viewport
        } else {
            (0.0, 0.0)
        };
        let resized = self.viewport != viewport;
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
                .is_some_and(|id| self.rows.contains_key(id))
            || working_changed;
        if !resized && !changed {
            if visible_viewport && self.last_offset != offset(self.scroll) {
                self.remember_position();
            }
            return;
        }
        let at_end = if resized || !visible_viewport {
            self.following
        } else {
            self.at_end()
        };

        let anchor = if switched || at_end {
            None
        } else if resized || !visible_viewport {
            self.anchor
        } else {
            self.top_anchor()
        };
        if !changed {
            if visible_viewport {
                if at_end {
                    unsafe { Rscroll_box_scroll_to_end(self.scroll) };
                } else {
                    self.restore_anchor(anchor);
                }
                self.remember_position();
            }
            return;
        }
        self.refresh = false;
        if switched {
            unsafe { Rwidget_clear_children(self.list) };
            self.rows.clear();
            self.visible_rows.clear();
            self.expanded.clear();
            self.detail_requested.clear();
            self.groups.clear();
            self.open_groups.clear();
            self.expanded_galleries.clear();
            self.active_match = None;
            self.revealing = None;
            self.thread = thread.map(|page| page.id.clone());
        }
        let items = thread.map_or(&[] as &[Arc<ItemView>], |page| &page.items);
        let revealed = self
            .revealing
            .as_ref()
            .and_then(|id| items.iter().find(|item| item.id == *id));
        if let Some(item) = revealed {
            if !item.group.is_empty() {
                self.open_groups.insert(item.group.clone());
            }
            self.expanded.insert(item.id.clone(), true);
        }
        if changes.thread_order || switched {
            let keep: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
            self.rows.retain(|id, row| {
                if keep.contains(id.as_str()) {
                    return true;
                }
                unsafe { Rwidget_destroy(row.root) };
                false
            });
            let mut index = 0;
            let groups: HashSet<_> = items
                .iter()
                .filter(|item| !item.group_summary.is_empty())
                .map(|item| item.group.as_str())
                .collect();
            self.groups.retain(|id, header| {
                if groups.contains(id.as_str()) {
                    return true;
                }
                unsafe { Rwidget_destroy(header.root) };
                false
            });
            let list = self.list;
            let side = self.side;
            for item in items {
                if !item.group_summary.is_empty() {
                    let header = self.groups.entry(item.group.clone()).or_insert_with(|| {
                        GroupHeader::new(list, &item.group, &item.group_summary, actions, side)
                    });
                    unsafe {
                        if Rwidget_get_child(list, index) != header.root {
                            Rwidget_insert_child(list, header.root, index);
                        }
                    }
                    index += 1;
                }
                let row = self.rows.entry(item.id.clone()).or_insert_with(|| {
                    let mut row = Row::new(item, actions, side);
                    row.update(item, actions);
                    row
                });
                unsafe {
                    if Rwidget_get_child(list, index) != row.root {
                        Rwidget_insert_child(list, row.root, index);
                    }
                }
                index += 1;
            }
        }
        for item in items.iter().filter(|item| changes.rows.contains(&item.id)) {
            if let Some(row) = self.rows.get_mut(&item.id) {
                row.update(item, actions);
            }
        }

        // Request and bind image thumbnails.
        let mut requests = Vec::new();
        {
            let textures = &self.textures;
            let pending = &self.pending;
            let failed = &self.failed;
            let gallery_width = self.viewport.0;
            for item in items {
                let expanded = self.expanded_galleries.contains(&item.id);
                if let Some(row) = self.rows.get_mut(&item.id) {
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
                            if textures.contains_key(url) {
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
                        textures,
                        pending,
                        failed,
                        &mut requests,
                        gallery_width,
                        expanded,
                    );
                }
                if !item.group_summary.is_empty()
                    && let Some(header) = self.groups.get_mut(&item.group)
                {
                    let group_key = format!("group:{}", item.group);
                    header.update(
                        &item.group_summary,
                        self.open_groups.contains(&item.group),
                        self.expanded_galleries.contains(&group_key),
                        &item.group_images,
                        gallery_width,
                        textures,
                        actions,
                    );
                    header
                        .gallery
                        .sync(textures, pending, failed, &mut requests);
                }
            }
        }
        for (url, cache_key) in requests {
            if self.pending.insert(url.clone()) {
                actions
                    .borrow_mut()
                    .push(Action::FetchImage(FetchImage { url, cache_key }));
            }
        }

        let active = thread
            .and_then(|page| page.find.as_ref())
            .and_then(|find| Some((find.active_item_id.clone()?, find.active)));
        let reveal_match = active != self.active_match;
        self.active_match = active;
        let found_group = items
            .iter()
            .find(|item| item.find_active)
            .map(|item| item.group.as_str());
        self.visible_rows.clear();
        for item in items {
            if !item.group_summary.is_empty()
                && let Some(header) = self.groups.get_mut(&item.group)
            {
                let expanded = self.open_groups.contains(&item.group)
                    || found_group == Some(item.group.as_str());
                let gallery_expanded = self
                    .expanded_galleries
                    .contains(&format!("group:{}", item.group));
                header.update(
                    &item.group_summary,
                    expanded,
                    gallery_expanded,
                    &item.group_images,
                    self.viewport.0,
                    &self.textures,
                    actions,
                );
            }
            if let Some(row) = self.rows.get(&item.id) {
                let open = item.find_active
                    || self
                        .expanded
                        .get(&item.id)
                        .copied()
                        .unwrap_or(!item.collapsed);
                let grouped = self.groups.contains_key(&item.group);
                let show = !grouped
                    || self.open_groups.contains(&item.group)
                    || found_group == Some(item.group.as_str());
                visible(row.root, show);
                if show {
                    self.visible_rows.push(row.root);
                }
                if item.checkpoint.is_some() {
                    visible(row.diff_bar, true);
                } else {
                    visible(row.body, open);
                    row.set_expanded(item, open);
                }
            }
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
                        if title.is_empty() { "Parent thread" } else { title },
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
                unsafe { Rimage_set_texture(self.working_icon, icons::loader_frame(0)) };
                visible(self.working_row, false);
            }
        }
        if visible_viewport {
            if let Some(row) = revealed.and_then(|item| self.rows.get(&item.id)) {
                unsafe { Rwidget_scroll_into_view(row.root) };
                self.revealing = None;
            } else if reveal_match
                && let Some((id, _)) = &self.active_match
                && let Some(row) = self.rows.get(id)
            {
                unsafe { Rwidget_scroll_into_view(row.root) };
            } else if at_end || switched {
                unsafe { Rscroll_box_scroll_to_end(self.scroll) };
            } else {
                self.restore_anchor(anchor);
            }
            self.remember_position();
        } else if switched {
            self.following = true;
            self.anchor = None;
        }
    }
}
