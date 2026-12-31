use std::fmt::Write as _;

use domovoi_core::view::{MarkdownBlock, MarkdownRun, TextSegmentView};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Web(String),
    Workspace(String),
    /// A thread a message mentions (`SelectThread`).
    Thread(String),
}

fn escaped(text: &str) -> String {
    let mut result = String::new();
    for ch in text.chars() {
        if "\\`*_{}[]()#+-.!|<>~".contains(ch) {
            result.push('\\');
        }
        result.push(ch);
    }
    result
}

/// Raven draws the tile behind inline code 3 px past the text on both sides
/// without making room for it, nearly as much as a space is wide. A thin space
/// on each side of the code keeps the tile off the words beside it.
const CODE_ROOM: char = '\u{2009}';

/// Text selected in a label, without the thin spaces around inline code.
pub fn plain_selection(text: &str) -> String {
    text.replace(CODE_ROOM, "")
}

fn inline(source: &str, runs: &[MarkdownRun], links: &mut Vec<Link>) -> String {
    if runs.is_empty() {
        return escaped(source);
    }
    let mut text = String::new();
    for run in runs {
        let tile = run.code && !run.text.contains('`');
        if tile {
            text.push(CODE_ROOM);
        }
        let start = text.len();
        if tile {
            let _ = write!(text, "`{}`", run.text);
        } else {
            if run.strike {
                text.push_str("~~");
            }
            if run.bold {
                text.push_str("**");
            }
            if run.italic {
                text.push('*');
            }
            text.push_str(&escaped(&run.text));
            if run.italic {
                text.push('*');
            }
            if run.bold {
                text.push_str("**");
            }
            if run.strike {
                text.push_str("~~");
            }
        }
        let target = run
            .workspace_link
            .as_ref()
            .map(|path| Link::Workspace(path.clone()))
            .or_else(|| {
                run.link
                    .as_ref()
                    .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                    .map(|url| Link::Web(url.clone()))
            });
        if let Some(target) = target {
            text.insert(start, '[');
            let _ = write!(text, "](domovoi-render:{})", links.len());
            links.push(target);
        }
        if tile {
            text.push(CODE_ROOM);
        }
    }
    text
}

/// A user message with its mentions as bold `@label` chips; a thread's
/// chip links to it. Line breaks are kept as hard breaks.
pub fn render_segments(segments: &[TextSegmentView]) -> (String, Vec<Link>) {
    let mut text = String::new();
    let mut links = Vec::new();
    for segment in segments {
        let chip = format!("**@{}**", escaped(&segment.text));
        match segment.kind.as_str() {
            "text" => text.push_str(&escaped(&segment.text).replace('\n', "  \n")),
            "thread" if !segment.target.is_empty() => {
                let _ = write!(text, "[{chip}](domovoi-render:{})", links.len());
                links.push(Link::Thread(segment.target.clone()));
            }
            _ => text.push_str(&chip),
        }
    }
    (text, links)
}

/// Convert structured blocks to Raven's Markdown dialect. Image destinations
/// are never emitted here because Raven resolves Markdown textures itself.
pub fn render(blocks: &[MarkdownBlock]) -> (String, Vec<Link>) {
    let mut text = String::new();
    let mut links = Vec::new();
    let mut previous = "";
    for block in blocks {
        if !text.is_empty()
            && !(previous == block.kind && matches!(previous, "list_item" | "table_row" | "quote"))
        {
            text.push('\n');
        }
        let content = inline(&block.text, &block.runs, &mut links);
        match block.kind.as_str() {
            "heading" => {
                // Two levels down: Raven draws the first two at 28 and 22 px
                // with a rule under them, for a document and not a reply.
                let _ = writeln!(
                    text,
                    "{} {content}",
                    "#".repeat((block.level + 2).clamp(3, 6) as usize)
                );
            }
            "quote" => {
                let prefix = "> ".repeat(block.quote_depth.clamp(1, 32) as usize);
                for line in content.split('\n') {
                    let _ = writeln!(text, "{prefix}{line}");
                }
            }
            "rule" => text.push_str("---\n"),
            "list_item" => {
                let indent = "  ".repeat(block.level.min(32) as usize);
                if block.continuation {
                    let _ = writeln!(text, "{indent}  {content}");
                } else {
                    let marker = if block.ordered {
                        format!("{}.", block.number)
                    } else {
                        "-".into()
                    };
                    let task = block
                        .task_checked
                        .map_or("", |checked| if checked { "[x] " } else { "[ ] " });
                    let _ = writeln!(text, "{indent}{marker} {task}{content}");
                }
            }
            "code" => {
                let longest = block
                    .text
                    .split(|ch| ch != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or(0);
                let fence = "`".repeat(3.max(longest + 1));
                let language: String = block
                    .language
                    .chars()
                    .take_while(|ch| {
                        ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '_' | '#')
                    })
                    .collect();
                let _ = writeln!(text, "{fence}{language}\n{}\n{fence}", block.text);
            }
            "table_row" => {
                for (index, cell) in block.cells.iter().enumerate() {
                    let value = inline(
                        cell,
                        block.cell_runs.get(index).map_or(&[], Vec::as_slice),
                        &mut links,
                    );
                    let _ = write!(text, "| {} ", value.replace('\n', " "));
                }
                text.push_str("|\n");
                if block.header {
                    for index in 0..block.cells.len() {
                        text.push_str(match block.alignments.get(index).map(String::as_str) {
                            Some("left") => "| :--- ",
                            Some("right") => "| ---: ",
                            Some("center") => "| :---: ",
                            _ => "| --- ",
                        });
                    }
                    text.push_str("|\n");
                }
            }
            _ => {
                let _ = writeln!(text, "{content}");
            }
        }
        previous = &block.kind;
    }
    (text, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_markup_and_routes_only_structured_links() {
        let (text, links) = render(&[MarkdownBlock {
            kind: "heading".into(),
            level: 2,
            runs: vec![
                MarkdownRun {
                    text: "File".into(),
                    bold: true,
                    workspace_link: Some("src/main.rs".into()),
                    ..Default::default()
                },
                MarkdownRun {
                    text: " ![loader](/tmp/picture.png)".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }]);
        assert!(text.starts_with("#### [**File**](domovoi-render:0)"));
        assert!(text.contains(r"\!\[loader\]"));
        assert_eq!(links, [Link::Workspace("src/main.rs".into())]);
    }

    #[test]
    fn inline_code_has_room_for_its_tile() {
        let run = |text: &str, code: bool, path: Option<&str>| MarkdownRun {
            text: text.into(),
            code,
            workspace_link: path.map(Into::into),
            ..Default::default()
        };
        let (text, _) = render(&[MarkdownBlock {
            kind: "paragraph".into(),
            runs: vec![
                run("in ", false, None),
                run("a.rs", true, Some("a.rs")),
                run(" on disk", false, None),
            ],
            ..Default::default()
        }]);
        assert_eq!(
            text,
            "in \u{2009}[`a.rs`](domovoi-render:0)\u{2009} on disk\n"
        );
        assert_eq!(plain_selection("in \u{2009}a.rs\u{2009} on"), "in a.rs on");
    }

    #[test]
    fn mentions_render_as_chips_and_threads_link() {
        let segment = |kind: &str, text: &str, target: &str| TextSegmentView {
            kind: kind.into(),
            text: text.into(),
            detail: String::new(),
            target: target.into(),
        };
        let (text, links) = render_segments(&[
            segment("text", "ask ", ""),
            segment("model", "GPT-5", "codex"),
            segment("text", " about ", ""),
            segment("thread", "Fix login", "t1"),
        ]);
        assert_eq!(
            text,
            "ask **@GPT\\-5** about [**@Fix login**](domovoi-render:0)"
        );
        assert_eq!(links, [Link::Thread("t1".into())]);
    }

    #[test]
    fn code_contains_fences_without_ending_the_block() {
        let (text, _) = render(&[MarkdownBlock {
            kind: "code".into(),
            language: "rust".into(),
            text: "```\nfn main() {}".into(),
            ..Default::default()
        }]);
        assert_eq!(text, "````rust\n```\nfn main() {}\n````\n");
    }
}
