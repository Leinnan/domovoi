//! Artifact discovery shared by the server and the clients.
//!
//! A thread's artifacts are not only the ones an agent published through a
//! tool: inline HTML/SVG/React/Mermaid blocks, a plan's Mermaid diagrams and
//! workspace files a reply links or edits are artifacts too. The client core
//! has always found them by walking the rows it shows. The server needs the
//! same walk over the whole thread to answer a gallery page without sending
//! the transcript. This module is that walk, and the version grouping around
//! it, so the two agree on ids, titles, paths and version numbers.
//!
//! The ids are the ones the transcript already carried: an explicit tool id,
//! `file:<path>` for a workspace file, `inline:<row id>:<block index>` for an
//! inline block, and `plan-diagram:<plan id>:<n>` for a plan's diagram.

use crate::typed::{PlanArtifact, RunStatus, Thread, TurnItem};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

// ---- The gallery's records ----

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryArtifact {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub language: String,
    pub latest_version: u32,
    pub version_count: u32,
    /// The turn item its latest version came from, for jump-to-message.
    pub item_id: String,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
    pub streaming: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryVersion {
    pub version: u32,
    pub summary: String,
    pub item_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPage {
    pub artifacts: Vec<GalleryArtifact>,
    /// The cursor of the next page; absent when this is the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    /// Every artifact this thread has, across pages.
    pub total: u32,
}

/// Whether a thread has at least one artifact, without its gallery pages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPresence {
    pub present: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryDetail {
    pub artifact: GalleryArtifact,
    pub version: u32,
    pub versions: Vec<GalleryVersion>,
    /// The source of an inline or explicit artifact; empty for a workspace
    /// file (whose current bytes the file preview flow reads).
    #[serde(default)]
    pub source: String,
    /// Distinguishes empty saved source from a workspace reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_present: Option<bool>,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
}

// ---- Kinds, paths and titles ----

pub fn is_html_path(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

pub fn artifact_kind_for_path(path: &str) -> Option<&'static str> {
    let (_, ext) = path.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "html" | "htm" => Some("html"),
        "svg" => Some("svg"),
        "jsx" | "tsx" => Some("react"),
        "mmd" | "mermaid" => Some("mermaid"),
        _ => None,
    }
}

pub fn artifact_kind_for_language(lang: &str) -> Option<&'static str> {
    match lang.trim().to_ascii_lowercase().as_str() {
        "html" | "htm" => Some("html"),
        "svg" => Some("svg"),
        "jsx" | "tsx" | "react" => Some("react"),
        "mermaid" | "mmd" => Some("mermaid"),
        _ => None,
    }
}

pub fn normalize_kind(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "html" | "htm" | "text/html" => "html",
        "svg" | "image/svg+xml" => "svg",
        "react" | "jsx" | "tsx" | "application/vnd.ant.react" => "react",
        "mermaid" | "mmd" | "application/vnd.ant.mermaid" => "mermaid",
        "markdown" | "md" | "text/markdown" => "markdown",
        "hosted" => "hosted",
        _ => "code",
    }
}

fn is_windows_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' || path.starts_with(r"\\")
}

const SEPARATORS: [char; 2] = ['/', '\\'];

fn strip_root<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(SEPARATORS);
    if root.is_empty() {
        return None;
    }
    let windows = is_windows_path(root) || is_windows_path(path);
    let head = path.get(..root.len())?;
    let same = if windows {
        head.chars().zip(root.chars()).all(|(a, b)| {
            a.eq_ignore_ascii_case(&b) || SEPARATORS.contains(&a) && SEPARATORS.contains(&b)
        })
    } else {
        head == root
    };
    if !same {
        return None;
    }
    let rest = &path[root.len()..];
    if rest.is_empty() {
        return Some("");
    }
    rest.strip_prefix(SEPARATORS)
}

fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(SEPARATORS);
    trimmed
        .rsplit(SEPARATORS)
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(trimmed)
}

pub fn artifact_link_path(destination: &str) -> Option<String> {
    if destination.contains("://") && !destination.starts_with("file://") {
        return None;
    }
    let path = destination.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    artifact_kind_for_path(&decoded).map(|_| decoded.into_owned())
}

fn normalize_workspace_path(root: &str, path: &str, allowed: fn(&str) -> bool) -> Option<String> {
    let root = root.replace('\\', "/");
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("file://").unwrap_or(&path);
    let path = path
        .strip_prefix('/')
        .filter(|p| is_windows_path(p))
        .unwrap_or(path);
    let relative = if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') {
        strip_root(path, &root).filter(|rest| !rest.is_empty())?
    } else {
        path
    };
    if root.is_empty() || !allowed(relative) || relative.contains([':', '?', '#', '\0']) {
        return None;
    }
    let mut components = Vec::new();
    for segment in relative.split('/') {
        match segment {
            ".." => return None,
            "" | "." => {}
            component => components.push(component),
        }
    }
    Some(components.join("/"))
}

pub fn workspace_html_path(root: &str, path: &str) -> Option<String> {
    normalize_workspace_path(root, path, is_html_path)
}

/// A workspace path inside `root` that an artifact can show, or `None`.
pub fn workspace_artifact_path(root: &str, path: &str) -> Option<String> {
    normalize_workspace_path(root, path, |p| artifact_kind_for_path(p).is_some())
}

pub fn is_html_document(source: &str) -> bool {
    let source = source.trim();
    let start = source
        .split_once('>')
        .map_or("", |(prefix, _)| prefix)
        .to_ascii_lowercase();
    let end = source.len().saturating_sub("</html>".len());
    (start == "<html"
        || start.starts_with("<html ")
        || start.split_whitespace().eq(["<!doctype", "html"]))
        && source
            .get(end..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("</html>"))
}

pub fn is_svg_document(source: &str) -> bool {
    let trimmed = source.trim();
    let body = if trimmed.starts_with("<?xml") {
        trimmed
            .split_once("?>")
            .map_or("", |(_, rest)| rest.trim_start())
    } else {
        trimmed
    };
    let lower_start = body.get(..4).map(str::to_ascii_lowercase);
    let end = body.len().saturating_sub("</svg>".len());
    lower_start.as_deref() == Some("<svg")
        && body
            .get(end..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("</svg>"))
}

pub fn extract_title(kind: &str, source: &str, fallback_path: Option<&str>) -> String {
    if let Some(title) = extract_title_from_source(kind, source) {
        return title;
    }
    if let Some(path) = fallback_path.map(str::trim).filter(|p| !p.is_empty()) {
        return file_name(path).to_owned();
    }
    match kind {
        "html" => "HTML artifact",
        "svg" => "SVG graphic",
        "react" => "React component",
        "mermaid" => "Mermaid diagram",
        "markdown" => "Markdown document",
        "hosted" => "Claude artifact",
        _ => "Code artifact",
    }
    .to_owned()
}

fn extract_title_from_source(kind: &str, source: &str) -> Option<String> {
    match kind {
        "html" | "svg" => {
            let lower = source.to_ascii_lowercase();
            let start = lower.find("<title>")? + "<title>".len();
            let end = lower[start..].find("</title>")? + start;
            clean_title(source.get(start..end)?.trim())
        }
        "react" => {
            for line in source.lines().take(60) {
                let t = line.trim();
                for prefix in [
                    "export default function ",
                    "export function ",
                    "function ",
                    "export default const ",
                    "const ",
                ] {
                    if let Some(rest) = t.strip_prefix(prefix) {
                        let name: String = rest
                            .chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                            .collect();
                        if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                            return Some(name);
                        }
                    }
                }
            }
            None
        }
        "markdown" => {
            for line in source.lines().take(20) {
                if let Some(rest) = line.trim().strip_prefix("# ") {
                    return clean_title(rest);
                }
            }
            None
        }
        _ => None,
    }
}

fn clean_title(raw: &str) -> Option<String> {
    let single: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = single.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(80).collect())
}

/// Extracts a `https://claude.ai/...` artifact URL from tool output text.
pub fn extract_claude_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | '.'
            )
        });
        if cleaned.starts_with("https://claude.ai/")
            || cleaned.starts_with("https://www.claude.ai/")
        {
            return Some(cleaned.to_owned());
        }
    }
    None
}

// ---- A markdown scan that numbers blocks the way the transcript does ----

#[derive(Clone, Debug, Default)]
pub struct ScanBlock {
    pub kind: &'static str,
    pub text: String,
    pub language: String,
    pub fence_closed: bool,
    /// Every link destination the block held.
    pub links: Vec<String>,
}

fn block(kind: &'static str) -> ScanBlock {
    ScanBlock {
        kind,
        ..Default::default()
    }
}

#[derive(Default)]
struct Capture {
    range: Option<Range<usize>>,
    links: Vec<String>,
    task: bool,
}

impl Capture {
    fn add(&mut self, r: Range<usize>) {
        self.range = Some(match self.range.take() {
            Some(cur) => cur.start.min(r.start)..cur.end.max(r.end),
            None => r,
        });
    }

    fn take(&mut self, src: &str) -> (String, Vec<String>) {
        let text = self
            .range
            .take()
            .map(|r| src[r].trim().to_owned())
            .unwrap_or_default();
        let links = std::mem::take(&mut self.links);
        (text, links)
    }
}

/// The blocks of `src`, in the order `domovoi_core::markdown::parse` emits
/// them. Only what an artifact needs is kept, but the numbering (a block's
/// place in the row, which an inline artifact's id names) is the same.
pub fn scan_blocks(src: &str) -> Vec<ScanBlock> {
    if is_html_document(src) {
        let mut document = block("html_document");
        document.text = src.to_owned();
        document.language = "html".into();
        return vec![document];
    }
    if is_svg_document(src) {
        let mut document = block("svg_document");
        document.text = src.to_owned();
        document.language = "svg".into();
        return vec![document];
    }
    let mut out = vec![];
    let mut cap = Capture::default();
    let mut cell = Capture::default();
    let mut item_started: Vec<bool> = vec![];
    let mut row = false;
    let mut code: Option<ScanBlock> = None;
    let mut fence_end = 0;
    let mut quote_depth = 0usize;

    let flush_item = |cap: &mut Capture,
                      started: &mut Vec<bool>,
                      quote_depth: usize,
                      out: &mut Vec<ScanBlock>| {
        let (text, links) = cap.take(src);
        let task = std::mem::take(&mut cap.task);
        if text.is_empty() && !task {
            return;
        }
        let Some(_) = started.last_mut() else { return };
        let mut b = block("list_item");
        b.text = text;
        b.links = links;
        if quote_depth > 0 {
            b.language = "quote".into();
        }
        out.push(b);
    };

    for (event, range) in Parser::new_ext(
        src,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    )
    .into_offset_iter()
    {
        if let Some(c) = code.as_mut() {
            match event {
                Event::Text(t) => c.text.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let mut c = code.take().expect("inside a code block");
                    if c.text.ends_with('\n') {
                        c.text.pop();
                    }
                    c.fence_closed =
                        fence_end > 0 && has_closing_fence(&src[range.start..fence_end]);
                    out.push(c);
                }
                _ => {}
            }
            continue;
        }
        let capture = if row { &mut cell } else { &mut cap };
        match &event {
            Event::Text(t) | Event::InlineHtml(t) => {
                capture.add(range.clone());
                if t.is_empty() {
                    // nothing
                }
            }
            Event::Code(_) | Event::SoftBreak | Event::HardBreak | Event::FootnoteReference(_) => {
                capture.add(range.clone())
            }
            Event::TaskListMarker(_) => capture.task = true,
            Event::Start(Tag::Link { dest_url, .. }) => capture.links.push(dest_url.to_string()),
            _ => {}
        }
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                if !item_started.is_empty() {
                    flush_item(&mut cap, &mut item_started, quote_depth, &mut out);
                }
                let mut c = block("code");
                fence_end = 0;
                if let CodeBlockKind::Fenced(info) = kind {
                    fence_end = range.end;
                    c.language = info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                }
                code = Some(c);
            }
            Event::End(TagEnd::Heading(_)) => {
                let mut b = block("heading");
                (b.text, b.links) = cap.take(src);
                b.language = if quote_depth > 0 {
                    "quote".into()
                } else {
                    String::new()
                };
                out.push(b);
            }
            Event::Start(Tag::List(_)) if !item_started.is_empty() => {
                flush_item(&mut cap, &mut item_started, quote_depth, &mut out);
            }
            Event::Start(Tag::Item) => item_started.push(false),
            Event::End(TagEnd::Item) => {
                flush_item(&mut cap, &mut item_started, quote_depth, &mut out);
                item_started.pop();
            }
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::End(TagEnd::Paragraph) if item_started.is_empty() => {
                let (text, links) = cap.take(src);
                if !text.is_empty() {
                    let mut b = block(if quote_depth > 0 {
                        "quote"
                    } else {
                        "paragraph"
                    });
                    b.text = text;
                    b.links = links;
                    out.push(b);
                }
            }
            Event::End(TagEnd::Paragraph) => {
                flush_item(&mut cap, &mut item_started, quote_depth, &mut out)
            }
            Event::Html(html) => {
                let mut b = block("html_source");
                b.text = html.into_string();
                out.push(b);
            }
            Event::Rule => out.push(block("rule")),
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                row = true;
                cell = Capture::default();
            }
            Event::End(TagEnd::TableHead) | Event::End(TagEnd::TableRow) => {
                row = false;
                let (text, links) = cell.take(src);
                let mut b = block("table_row");
                b.text = text;
                b.links = links;
                out.push(b);
            }
            Event::Start(Tag::TableCell) => cell = Capture::default(),
            Event::End(TagEnd::TableCell) => {
                let (_, _) = cell.take(src);
            }
            _ => {}
        }
    }
    if let Some(c) = code.take() {
        out.push(c);
    }
    out
}

/// pulldown closes an unterminated fence at EOF too. Check the actual source.
fn has_closing_fence(source: &str) -> bool {
    let mut lines = source.lines();
    let Some(open) = lines.next() else {
        return false;
    };
    let open = open.trim_start();
    let Some(marker @ ('`' | '~')) = open.chars().next() else {
        return false;
    };
    let length = open.chars().take_while(|c| *c == marker).count();
    let Some(close) = lines.rfind(|line| !line.trim().is_empty()) else {
        return false;
    };
    let close = close.trim_matches(|c: char| c.is_whitespace() || c == '>');
    close.len() >= length && close.chars().all(|c| c == marker)
}

// ---- Version grouping ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredVersion {
    pub version: u32,
    pub item_id: String,
    pub summary: String,
    pub source: Option<String>,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredArtifact {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub language: String,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
    pub streaming: bool,
    pub versions: Vec<DiscoveredVersion>,
}

impl DiscoveredArtifact {
    pub fn latest(&self) -> Option<&DiscoveredVersion> {
        self.versions.last()
    }

    pub fn summary(&self) -> GalleryArtifact {
        let latest = self.latest();
        GalleryArtifact {
            id: self.id.clone(),
            title: self.title.clone(),
            kind: self.kind.clone(),
            language: self.language.clone(),
            latest_version: latest.map_or(1, |v| v.version),
            version_count: self.versions.len() as u32,
            item_id: latest.map(|v| v.item_id.clone()).unwrap_or_default(),
            path: self.path.clone(),
            hosted_url: self.hosted_url.clone(),
            streaming: self.streaming,
        }
    }

    pub fn version_views(&self) -> Vec<GalleryVersion> {
        self.versions
            .iter()
            .map(|v| GalleryVersion {
                version: v.version,
                summary: v.summary.clone(),
                item_id: v.item_id.clone(),
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct EntryInput {
    pub explicit_id: Option<String>,
    pub item_id: String,
    pub title: String,
    pub kind: String,
    pub language: String,
    pub source: Option<String>,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
    pub summary: String,
    pub streaming: bool,
}

#[derive(Default)]
pub struct Collector {
    order: Vec<String>,
    by_id: HashMap<String, DiscoveredArtifact>,
    title_keys: HashMap<String, String>,
}

impl Collector {
    pub fn push(&mut self, input: EntryInput) -> (String, u32) {
        let key = if let Some(id) = input.explicit_id.filter(|s| !s.trim().is_empty()) {
            id
        } else if let Some(path) = input.path.as_deref().filter(|s| !s.trim().is_empty()) {
            format!("file:{path}")
        } else {
            let norm_title = input.title.trim().to_ascii_lowercase();
            let generic = matches!(
                norm_title.as_str(),
                "" | "html artifact"
                    | "svg graphic"
                    | "react component"
                    | "mermaid diagram"
                    | "markdown document"
                    | "code artifact"
                    | "claude artifact"
            );
            if !generic {
                let tkey = format!("{}:{norm_title}", input.kind);
                if let Some(existing) = self.title_keys.get(&tkey) {
                    existing.clone()
                } else {
                    let id = format!("inline:{}", input.item_id);
                    self.title_keys.insert(tkey, id.clone());
                    id
                }
            } else {
                format!("inline:{}", input.item_id)
            }
        };

        if let Some(art) = self.by_id.get_mut(&key) {
            if !input.title.trim().is_empty() {
                art.title = input.title;
            }
            if !input.kind.is_empty() {
                art.kind = input.kind;
            }
            if !input.language.is_empty() {
                art.language = input.language;
            }
            if input.path.is_some() {
                art.path = input.path.clone();
            }
            if input.hosted_url.is_some() {
                art.hosted_url = input.hosted_url.clone();
            }
            art.streaming = input.streaming;
            let duplicate_ref = input.source.is_none()
                && art
                    .versions
                    .last()
                    .is_some_and(|last| last.path == input.path && last.source.is_none());
            let version = if duplicate_ref {
                art.versions.last().map_or(1, |v| v.version)
            } else if art
                .versions
                .last()
                .is_some_and(|last| last.item_id == input.item_id)
            {
                if let Some(last) = art.versions.last_mut() {
                    if input.source.is_some() {
                        last.source = input.source;
                    }
                    if input.hosted_url.is_some() {
                        last.hosted_url = input.hosted_url;
                    }
                    if !input.summary.is_empty() {
                        last.summary = input.summary;
                    }
                }
                art.versions.last().map_or(1, |v| v.version)
            } else {
                let next = art.versions.last().map_or(1, |v| v.version + 1);
                art.versions.push(DiscoveredVersion {
                    version: next,
                    item_id: input.item_id,
                    summary: input.summary,
                    source: input.source,
                    path: input.path,
                    hosted_url: input.hosted_url,
                });
                next
            };
            self.order.retain(|id| id != &key);
            self.order.push(key.clone());
            (key, version)
        } else {
            let art = DiscoveredArtifact {
                id: key.clone(),
                title: input.title,
                kind: input.kind,
                language: input.language,
                path: input.path.clone(),
                hosted_url: input.hosted_url.clone(),
                streaming: input.streaming,
                versions: vec![DiscoveredVersion {
                    version: 1,
                    item_id: input.item_id,
                    summary: input.summary,
                    source: input.source,
                    path: input.path,
                    hosted_url: input.hosted_url,
                }],
            };
            self.order.push(key.clone());
            self.by_id.insert(key.clone(), art);
            (key, 1)
        }
    }

    pub fn finish(mut self) -> Vec<DiscoveredArtifact> {
        self.order
            .into_iter()
            .rev()
            .filter_map(|id| self.by_id.remove(&id))
            .collect()
    }
}

// ---- Discovery over a thread ----

pub struct ToolArtifactMeta {
    pub explicit_id: Option<String>,
    pub title: String,
    pub kind: String,
    pub language: String,
    pub content: Option<String>,
    pub path: Option<String>,
    pub hosted_url: Option<String>,
    pub summary: String,
}

pub fn dynamic_tool_artifact_meta(i: &crate::typed::DynamicToolItem) -> ToolArtifactMeta {
    use serde_json::Value;
    let input = i.input.as_ref();
    let output_val = i.output.as_ref();
    let parsed_output = output_val
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let out_obj = output_val
        .filter(|v| v.is_object())
        .or(parsed_output.as_ref());
    let str_in = |k: &str| {
        input
            .and_then(|v| v.get(k))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let str_out = |k: &str| {
        out_obj
            .and_then(|v| v.get(k))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let output_text = output_val.and_then(Value::as_str).unwrap_or_default();
    let hosted_url = str_out("url")
        .or_else(|| str_out("hostedUrl"))
        .or_else(|| extract_claude_url(output_text))
        .or_else(|| str_in("url"));
    let content = input
        .and_then(|v| v.get("content"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let path = str_out("sourcePath").or_else(|| str_in("path"));
    let explicit_id = str_out("artifactId")
        .or_else(|| str_out("id"))
        .or_else(|| str_in("id"))
        .or_else(|| {
            hosted_url
                .as_deref()
                .and_then(|u| u.rsplit('/').next())
                .filter(|s| !s.is_empty())
                .map(|s| format!("claude:{s}"))
        });
    let raw_kind = str_out("kind")
        .or_else(|| str_in("kind"))
        .or_else(|| str_in("type"))
        .or_else(|| {
            path.as_deref()
                .and_then(artifact_kind_for_path)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| {
            if content.as_deref().is_some_and(|c| !c.is_empty()) {
                "html".into()
            } else if hosted_url.is_some() {
                "hosted".into()
            } else {
                "html".into()
            }
        });
    let kind = normalize_kind(&raw_kind).to_owned();
    let language = str_out("language")
        .or_else(|| str_in("language"))
        .unwrap_or_else(|| kind.clone());
    let title = str_out("title")
        .or_else(|| str_in("title"))
        .unwrap_or_else(|| {
            extract_title(
                &kind,
                content.as_deref().unwrap_or_default(),
                path.as_deref(),
            )
        });
    let summary = str_in("summary")
        .or_else(|| str_in("description"))
        .unwrap_or_default();
    ToolArtifactMeta {
        explicit_id,
        title,
        kind,
        language,
        content,
        path,
        hosted_url,
        summary,
    }
}

fn run_id(item: &TurnItem) -> Option<&crate::typed::RunId> {
    item.run_id()
}

pub fn is_artifact_tool(i: &crate::typed::DynamicToolItem) -> bool {
    matches!(
        i.tool_name.as_deref(),
        Some(
            "Artifact"
                | "mcp__domovoi__artifact_create"
                | "mcp__domovoi__artifact_update"
                | "artifact_create"
                | "artifact_update"
                | "mcp__t3__t3_artifact_create"
                | "mcp__t3__t3_artifact_update"
                | "t3_artifact_create"
                | "t3_artifact_update"
        )
    ) && !matches!(
        i.input
            .as_ref()
            .and_then(|v| v.get("action"))
            .and_then(serde_json::Value::as_str),
        Some("list" | "delete" | "read")
    )
}

fn stamp_plan_diagrams(
    collector: &mut Collector,
    plan_id: &str,
    item_id: &str,
    blocks: &[ScanBlock],
) {
    let mut heading = "";
    let mut number = 0u32;
    for block in blocks {
        if block.kind == "heading" {
            heading = block.text.trim();
        }
        if block.kind != "code"
            || !block.fence_closed
            || !block.language.eq_ignore_ascii_case("mermaid")
            || block.text.trim().is_empty()
        {
            continue;
        }
        number += 1;
        let title = if heading.is_empty() {
            format!("Plan diagram {number}")
        } else {
            format!("{heading} · Diagram {number}")
        };
        collector.push(EntryInput {
            explicit_id: Some(format!("plan-diagram:{plan_id}:{number}")),
            item_id: item_id.to_owned(),
            title: title.clone(),
            kind: "mermaid".into(),
            language: "mermaid".into(),
            source: Some(block.text.clone()),
            path: None,
            hosted_url: None,
            summary: String::new(),
            streaming: false,
        });
    }
}

fn language_for_path(path: &str) -> String {
    path.rsplit_once('.')
        .map_or_else(String::new, |(_, ext)| ext.to_ascii_lowercase())
}

fn normalized_artifact_path(cwd: &str, path: &str) -> Option<(String, &'static str)> {
    let normalized = workspace_artifact_path(cwd, path)?;
    let kind = artifact_kind_for_path(&normalized)?;
    Some((normalized, kind))
}

/// Every artifact the thread holds, newest-updated first, with versions.
///
/// `cwd` is the thread's workspace root (its worktree, or its project's
/// folder), used to turn a path a reply names into one inside the workspace.
pub fn discover(thread: &Thread, cwd: &str) -> Vec<DiscoveredArtifact> {
    let mut collector = Collector::default();
    let mut plans_with_rows: HashSet<String> = HashSet::new();
    for item in thread.turn_items.iter() {
        match item {
            TurnItem::DynamicTool(tool) if is_artifact_tool(tool) => {
                let meta = dynamic_tool_artifact_meta(tool);
                let path = meta
                    .path
                    .as_deref()
                    .and_then(|p| workspace_artifact_path(cwd, p));
                let streaming = *item.status() == crate::typed::TurnItemStatus::Running
                    || tool
                        .input
                        .as_ref()
                        .and_then(|v| v.get("_streaming"))
                        .and_then(serde_json::Value::as_bool)
                        == Some(true);
                collector.push(EntryInput {
                    explicit_id: meta.explicit_id,
                    item_id: item.id().as_str().to_owned(),
                    title: meta.title,
                    kind: meta.kind,
                    language: meta.language,
                    source: meta.content,
                    path,
                    hosted_url: meta.hosted_url,
                    summary: meta.summary,
                    streaming,
                });
            }
            TurnItem::AssistantMessage(message) if !message.streaming => {
                let blocks = scan_blocks(&message.text);
                for (index, block) in blocks.iter().enumerate() {
                    let kind = if block.kind == "html_document" {
                        Some("html")
                    } else if block.kind == "svg_document" {
                        Some("svg")
                    } else if block.kind == "code" && block.fence_closed {
                        artifact_kind_for_language(&block.language)
                    } else {
                        None
                    };
                    if let Some(kind) = kind {
                        let title = extract_title(kind, &block.text, None);
                        let language = if block.language.is_empty() {
                            kind.to_owned()
                        } else {
                            block.language.clone()
                        };
                        collector.push(EntryInput {
                            explicit_id: None,
                            item_id: format!("{}:{index}", item.id()),
                            title,
                            kind: kind.to_owned(),
                            language,
                            source: Some(block.text.clone()),
                            path: None,
                            hosted_url: None,
                            summary: String::new(),
                            streaming: false,
                        });
                    }
                    for link in &block.links {
                        if let Some(candidate) = artifact_link_path(link)
                            && let Some((path, kind)) = normalized_artifact_path(cwd, &candidate)
                        {
                            collector.push(EntryInput {
                                explicit_id: None,
                                item_id: item.id().as_str().to_owned(),
                                title: extract_title(kind, "", Some(&path)),
                                kind: kind.to_owned(),
                                language: language_for_path(&path),
                                source: None,
                                path: Some(path),
                                hosted_url: None,
                                summary: String::new(),
                                streaming: false,
                            });
                        }
                    }
                }
            }
            TurnItem::ProposedPlan(plan) if !plan.streaming => {
                let rolled_back = run_id(item)
                    .and_then(|id| thread.runs.get(id))
                    .is_some_and(|run| run.status == RunStatus::RolledBack);
                if !rolled_back && plans_with_rows.insert(plan.plan_id.as_str().to_owned()) {
                    let blocks = scan_blocks(&plan.markdown);
                    stamp_plan_diagrams(
                        &mut collector,
                        plan.plan_id.as_str(),
                        item.id().as_str(),
                        &blocks,
                    );
                }
            }
            TurnItem::FileChange(change) => {
                if let Some(changes) = change
                    .changes
                    .as_ref()
                    .filter(|changes| !changes.is_empty())
                {
                    for change in changes
                        .iter()
                        .filter(|c| !matches!(c.operation.as_str(), "delete" | "remove"))
                    {
                        let Some((path, kind)) = normalized_artifact_path(cwd, &change.path) else {
                            continue;
                        };
                        collector.push(EntryInput {
                            explicit_id: None,
                            item_id: item.id().as_str().to_owned(),
                            title: extract_title(kind, "", Some(&path)),
                            kind: kind.to_owned(),
                            language: language_for_path(&path),
                            source: None,
                            path: Some(path),
                            hosted_url: None,
                            summary: String::new(),
                            streaming: false,
                        });
                    }
                } else if let Some((path, kind)) = normalized_artifact_path(cwd, &change.file_name)
                {
                    collector.push(EntryInput {
                        explicit_id: None,
                        item_id: item.id().as_str().to_owned(),
                        title: extract_title(kind, "", Some(&path)),
                        kind: kind.to_owned(),
                        language: language_for_path(&path),
                        source: None,
                        path: Some(path),
                        hosted_url: None,
                        summary: String::new(),
                        streaming: false,
                    });
                }
            }
            _ => {}
        }
    }
    // Plans whose row is not in the thread (an older plan, or one outside a
    // window) can still have only their saved Markdown.
    for saved in thread.plans.iter() {
        let PlanArtifact::ProposedPlan(plan) = saved else {
            continue;
        };
        let id = plan.id.as_str();
        let rolled_back = plan
            .run_id
            .as_ref()
            .and_then(|id| thread.runs.get(id))
            .is_some_and(|run| run.status == RunStatus::RolledBack);
        if rolled_back
            || plans_with_rows.contains(id)
            || plan.status == crate::typed::PlanStatus::Draft
            || !plan
                .markdown
                .as_bytes()
                .windows(7)
                .any(|w| w.eq_ignore_ascii_case(b"mermaid"))
        {
            continue;
        }
        let blocks = scan_blocks(&plan.markdown);
        stamp_plan_diagrams(&mut collector, id, "", &blocks);
    }
    collector.finish()
}

/// One page of a discovered list, newest-updated first. `cursor` is the
/// index the page starts at (an opaque decimal string on the wire).
pub fn page(artifacts: &[DiscoveredArtifact], cursor: Option<&str>, limit: usize) -> GalleryPage {
    let start = cursor
        .and_then(|c| c.parse::<usize>().ok())
        .unwrap_or(0)
        .min(artifacts.len());
    let end = start.saturating_add(limit).min(artifacts.len());
    GalleryPage {
        artifacts: artifacts[start..end]
            .iter()
            .map(DiscoveredArtifact::summary)
            .collect(),
        next_cursor: (end < artifacts.len()).then(|| end.to_string()),
        total: artifacts.len() as u32,
    }
}

/// A version's source, for an artifact in `artifacts`.
pub fn detail(
    artifacts: &[DiscoveredArtifact],
    artifact_id: &str,
    version: Option<u32>,
) -> Option<GalleryDetail> {
    let artifact = artifacts.iter().find(|a| a.id == artifact_id)?;
    let target = version.unwrap_or_else(|| artifact.latest().map_or(1, |v| v.version));
    let found = artifact.versions.iter().find(|v| v.version == target)?;
    Some(GalleryDetail {
        artifact: artifact.summary(),
        version: found.version,
        versions: artifact.version_views(),
        source: found.source.clone().unwrap_or_default(),
        source_present: Some(found.source.is_some()),
        path: found.path.clone().or_else(|| artifact.path.clone()),
        hosted_url: found
            .hosted_url
            .clone()
            .or_else(|| artifact.hosted_url.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_numbered_like_the_transcripts() {
        let blocks = scan_blocks(
            "Intro\n\n```html\n<p>Hi</p>\n```\n\nAfter.\n\n```mermaid\ngraph LR\nA-->B\n```\n",
        );
        let kinds: Vec<&str> = blocks.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, ["paragraph", "code", "paragraph", "code"]);
        assert_eq!(
            (blocks[1].language.as_str(), blocks[1].fence_closed),
            ("html", true)
        );
        assert_eq!(blocks[1].text, "<p>Hi</p>");
    }

    fn thread_with(turn_items: serde_json::Value) -> Thread {
        use serde_json::json;
        let projection = json!({
            "thread": {
                "createdBy": "user", "creationSource": "web", "id": "t1", "projectId": "p1", "title": "Test",
                "providerInstanceId": "codex", "modelSelection": { "instanceId": "codex", "model": "m" },
                "runtimeMode": "full-access", "interactionMode": "default", "branch": null, "worktreePath": null,
                "activeProviderThreadId": null,
                "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": "t1" },
                "forkedFrom": null, "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z",
                "archivedAt": null, "deletedAt": null
            },
            "runs": [], "attempts": [], "nodes": [], "subagents": [], "providerSessions": [], "providerThreads": [],
            "providerTurns": [], "runtimeRequests": [], "messages": [], "plans": [], "turnItems": turn_items,
            "checkpointScopes": [], "checkpoints": [], "contextHandoffs": [], "contextTransfers": [],
            "updatedAt": "2026-01-01T00:00:00.000Z"
        });
        Thread::from_projection(serde_json::from_value(projection).expect("a thread projection"))
    }

    #[test]
    fn discovery_finds_inline_blocks_workspace_files_and_explicit_artifacts() {
        use serde_json::json;
        let thread = thread_with(json!([
            {
                "id": "i-inline", "threadId": "t1", "type": "assistant_message", "messageId": "m1", "ordinal": 1,
                "status": "completed", "streaming": false, "updatedAt": "2026-01-01T00:00:01.000Z",
                "text": "Intro\n\n```html\n<html><title>Dashboard</title></html>\n```\n\n[open](docs/index.html)"
            },
            {
                "id": "i-file", "threadId": "t1", "type": "file_change", "fileName": "charts/flow.svg",
                "ordinal": 2, "status": "completed", "updatedAt": "2026-01-01T00:00:02.000Z"
            },
            {
                "id": "i-tool", "threadId": "t1", "type": "dynamic_tool", "toolName": "mcp__domovoi__artifact_create",
                "ordinal": 3, "status": "completed", "updatedAt": "2026-01-01T00:00:03.000Z",
                "input": { "id": "dash", "title": "Dashboard", "kind": "html", "content": "<html>one</html>" }
            }
        ]));
        let found = discover(&thread, "/w");
        let ids: Vec<&str> = found.iter().map(|a| a.id.as_str()).collect();
        assert!(ids.contains(&"dash"), "the explicit artifact: {ids:?}");
        assert!(
            ids.iter().any(|id| id.starts_with("inline:i-inline:")),
            "the inline block: {ids:?}"
        );
        assert!(
            ids.contains(&"file:docs/index.html"),
            "the linked workspace file: {ids:?}"
        );
        assert!(
            ids.contains(&"file:charts/flow.svg"),
            "the edited workspace file: {ids:?}"
        );
        let first = page(&found, None, 2);
        assert_eq!(first.artifacts.len(), 2);
        assert_eq!(first.next_cursor.as_deref(), Some("2"));
        assert_eq!(first.total, found.len() as u32);
        let next = page(&found, first.next_cursor.as_deref(), 20);
        assert!(next.next_cursor.is_none());
    }

    #[test]
    fn a_title_and_path_are_what_the_transcript_calls_them() {
        assert_eq!(
            extract_title("html", "<html><title>Report</title></html>", None),
            "Report"
        );
        assert_eq!(
            extract_title("html", "", Some("docs/index.html")),
            "index.html"
        );
        assert_eq!(
            workspace_artifact_path("/work", "docs/index.html").as_deref(),
            Some("docs/index.html")
        );
        assert!(workspace_artifact_path("/work", "../escape.html").is_none());
        assert_eq!(
            artifact_link_path("docs/Quarter%20one.HTML#x").as_deref(),
            Some("docs/Quarter one.HTML")
        );
    }
}
