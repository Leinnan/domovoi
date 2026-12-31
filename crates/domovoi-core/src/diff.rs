//! Unified diffs (as `git diff` and the server print them) into files, hunks
//! and numbered lines; plus a small line diff for edits that arrive as
//! old/new strings.
//!
//! A folded row and an opened one are built by the same parser: the summary
//! walks the patch without collecting its lines, so a path, a rename's old
//! path, a change kind and the line counts cannot disagree with what the row
//! shows when it is opened.

use crate::client::DiffChangeKind;
use crate::view::{DiffFileView, DiffHunkView, DiffLineKind, DiffLineView, DiffWordSpan};

/// Budgets keeping diff syntax + word-level enrichment fast even on large files.
const MAX_ENRICH_LINES: usize = 4_000;
const MAX_ENRICH_LINE_BYTES: usize = 2_048;
const MAX_WORD_TOKENS_SQ: usize = 16_384;
#[cfg(not(target_arch = "wasm32"))]
const ENRICH_BUDGET: std::time::Duration = std::time::Duration::from_millis(120);

/// Whether `path` has an image extension supported by server image previews.
pub fn is_image_path(path: &str) -> bool {
    let ext = crate::tools::file_name(path)
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp" | "tif" | "tiff")
    )
}

/// Whether opening `file` should lazily fetch before/after image previews.
pub fn is_image_diff_candidate(file: &DiffFileView) -> bool {
    file.change == DiffChangeKind::Binary || is_image_path(&file.path)
}

/// Splits a line into alternating non-whitespace word tokens and single
/// whitespace characters, carrying UTF-8 byte ranges `[start, end)`.
fn word_tokens(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        let len = ch.len_utf8();
        if ch.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, idx, &text[s..idx]));
            }
            out.push((idx, idx + len, &text[idx..idx + len]));
        } else if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(s) = start {
        out.push((s, text.len(), &text[s..]));
    }
    out
}

/// Computes changed UTF-8 byte spans for `new` relative to `old` via a bounded
/// token LCS (zero external crates).
fn diff_word_spans(old: &str, new: &str) -> Vec<DiffWordSpan> {
    let a = word_tokens(old);
    let b = word_tokens(new);
    if b.is_empty() || a.len().saturating_mul(b.len()) > MAX_WORD_TOKENS_SQ {
        return vec![];
    }
    // Trim common prefix and suffix tokens to keep the DP table tiny.
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix].2 == b[prefix].2 {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix].2 == b[b.len() - 1 - suffix].2
    {
        suffix += 1;
    }
    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];
    if b_mid.is_empty() {
        return vec![];
    }
    let mut matched = vec![false; b_mid.len()];
    if !a_mid.is_empty() {
        let rows = a_mid.len() + 1;
        let cols = b_mid.len() + 1;
        let mut dp = vec![0u16; rows * cols];
        for i in (0..a_mid.len()).rev() {
            for j in (0..b_mid.len()).rev() {
                let idx = i * cols + j;
                dp[idx] = if a_mid[i].2 == b_mid[j].2 {
                    dp[(i + 1) * cols + (j + 1)] + 1
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a_mid.len() && j < b_mid.len() {
            if a_mid[i].2 == b_mid[j].2 {
                matched[j] = true;
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let mut spans: Vec<DiffWordSpan> = vec![];
    for (idx, &(start, end, tok)) in b_mid.iter().enumerate() {
        if matched[idx] || tok.trim().is_empty() {
            continue;
        }
        let (s, e) = (start as u32, end as u32);
        if let Some(last) = spans.last_mut()
            && last.end == s
        {
            last.end = e;
        } else {
            spans.push(DiffWordSpan { start: s, end: e });
        }
    }
    spans
}

fn highlight_words(lines: &mut [DiffLineView]) {
    for block in lines.split_mut(|line| matches!(line.kind, DiffLineKind::Ctx | DiffLineKind::Note))
    {
        let split = block
            .iter()
            .take_while(|line| line.kind == DiffLineKind::Del)
            .count();
        let (removed, added) = block.split_at_mut(split);
        for (old, new) in removed.iter_mut().zip(added.iter_mut()) {
            if old.kind != DiffLineKind::Del || new.kind != DiffLineKind::Add {
                continue;
            }
            if old.text.len().max(new.text.len()) > MAX_ENRICH_LINE_BYTES {
                continue;
            }
            old.words = diff_word_spans(&new.text, &old.text);
            new.words = diff_word_spans(&old.text, &new.text);
        }
    }
}

/// Attaches intraline word-diff spans and stateful per-hunk syntax spans to an
/// opened `DiffFileView`, respecting line/byte/time budgets.
pub fn enrich_diff_file(file: &mut DiffFileView) {
    if file.change == DiffChangeKind::Binary || file.hunks.is_empty() {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let started = std::time::Instant::now();
    let mut used = 0usize;
    let has_highlighter = crate::highlight::LineHighlighter::for_path(&file.path).is_some();
    for hunk in &mut file.hunks {
        #[cfg(not(target_arch = "wasm32"))]
        if started.elapsed() > ENRICH_BUDGET {
            return;
        }
        highlight_words(&mut hunk.lines);
        if !has_highlighter {
            used += hunk.lines.len();
            if used > MAX_ENRICH_LINES {
                return;
            }
            continue;
        }
        let Some(mut old_hl) = crate::highlight::LineHighlighter::for_path(&file.path) else {
            return;
        };
        let Some(mut new_hl) = crate::highlight::LineHighlighter::for_path(&file.path) else {
            return;
        };
        for line in &mut hunk.lines {
            used += 1;
            if used > MAX_ENRICH_LINES {
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if used.is_multiple_of(64) && started.elapsed() > ENRICH_BUDGET {
                return;
            }
            if line.kind == DiffLineKind::Note {
                continue;
            }
            if line.text.len() > MAX_ENRICH_LINE_BYTES {
                old_hl.reset();
                new_hl.reset();
                continue;
            }
            if line.kind != DiffLineKind::Add {
                let spans = old_hl.highlight_line(&line.text);
                if line.kind == DiffLineKind::Del {
                    line.syntax = spans;
                }
            }
            if line.kind != DiffLineKind::Del {
                line.syntax = new_hl.highlight_line(&line.text);
            }
        }
    }
}

/// Above this many pairs of lines, a line diff is printed as every old line
/// removed and every new one added: the table would cost more than the reply
/// is worth. A summary applies the same cut, so its counts agree with the
/// lines the opened row builds.
const LCS_LIMIT: usize = 4_000_000;

fn strip_prefix(p: &str) -> String {
    p.strip_prefix("a/")
        .or_else(|| p.strip_prefix("b/"))
        .unwrap_or(p)
        .to_owned()
}

/// Parses the start and length of a unified hunk range.
fn hunk_range(token: Option<&str>, sign: char) -> Option<(u32, u32)> {
    let range = token?.strip_prefix(sign)?;
    match range.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((range.parse().ok()?, 1)),
    }
}

/// One file being read. `with_hunks` decides whether its lines are kept;
/// the counts, path and change kind are worked out either way.
struct FileParser {
    view: DiffFileView,
    has_hunks: bool,
    /// The path on the `---` line, waiting for `+++` to say whether it moved.
    old_hint: Option<String>,
    /// The file began at a `diff --git` header, so its paths are already known.
    from_git: bool,
    /// A binary patch's payload lines are not additions or deletions.
    binary: bool,
    in_hunk: bool,
    remaining: Option<(u32, u32)>,
    old_no: u32,
    new_no: u32,
    with_hunks: bool,
}

impl FileParser {
    fn new(with_hunks: bool) -> Self {
        Self {
            view: DiffFileView::default(),
            has_hunks: false,
            old_hint: None,
            from_git: false,
            binary: false,
            in_hunk: false,
            remaining: None,
            old_no: 0,
            new_no: 0,
            with_hunks,
        }
    }

    fn git_header(&mut self, rest: &str) {
        let (old, new) = match rest.split_once(" b/") {
            Some((a, b)) => (strip_prefix(a), b.to_owned()),
            None => (String::new(), rest.to_owned()),
        };
        // The old side of a rename is the path before `b/`; for a plain
        // modification it is the same path and not worth carrying.
        if !old.is_empty() && old != new {
            self.view.old_path = Some(old);
        }
        self.view.path = new;
        self.from_git = true;
    }

    fn hunk_has_data_left(&self) -> bool {
        self.in_hunk && self.remaining.is_some_and(|remaining| remaining != (0, 0))
    }

    /// Reads one line, distinguishing metadata from hunk content.
    fn line(&mut self, line: &str) {
        if self.binary {
            return;
        }
        if self.hunk_has_data_left() && line.starts_with(['+', '-', ' ', '\\']) {
            self.hunk_line(line);
        } else if line.starts_with("new file mode") {
            self.view.change = DiffChangeKind::Added;
            self.view.old_path = None;
            self.old_hint = None;
        } else if line.starts_with("deleted file mode") {
            self.view.change = DiffChangeKind::Deleted;
        } else if let Some(path) = line.strip_prefix("rename from ") {
            self.view.change = DiffChangeKind::Renamed;
            self.view.old_path = Some(path.to_owned());
        } else if let Some(path) = line.strip_prefix("rename to ") {
            self.view.change = DiffChangeKind::Renamed;
            self.view.path = path.to_owned();
        } else if let Some(path) = line.strip_prefix("copy from ") {
            self.view.old_path = Some(path.to_owned());
        } else if let Some(path) = line.strip_prefix("copy to ") {
            self.view.path = path.to_owned();
        } else if line.starts_with("Binary files ")
            || line == "GIT binary patch"
            || line.starts_with("Binary files differ")
        {
            self.view.change = DiffChangeKind::Binary;
            self.binary = true;
            self.in_hunk = false;
        } else if let Some(p) = line.strip_prefix("--- ") {
            self.in_hunk = false;
            if p == "/dev/null" {
                self.view.change = DiffChangeKind::Added;
                self.view.old_path = None;
                self.old_hint = None;
            } else {
                let old = strip_prefix(p);
                if !self.from_git && self.view.path.is_empty() {
                    self.view.path = old.clone();
                }
                self.old_hint = Some(old);
            }
        } else if let Some(p) = line.strip_prefix("+++ ") {
            self.in_hunk = false;
            if p == "/dev/null" {
                self.view.change = DiffChangeKind::Deleted;
            } else {
                let new = strip_prefix(p);
                if self.from_git {
                    if self.view.path.is_empty() {
                        self.view.path = new;
                    }
                } else {
                    if let Some(old) = self.old_hint.take()
                        && old != new
                    {
                        self.view.old_path = Some(old);
                    }
                    self.view.path = new;
                }
            }
        } else if line.starts_with("@@") {
            let mut fields = line.split_whitespace().skip(1);
            let old = hunk_range(fields.next(), '-');
            let new = hunk_range(fields.next(), '+');
            self.old_no = old.map_or(1, |(start, _)| start);
            self.new_no = new.map_or(1, |(start, _)| start);
            self.remaining = old.zip(new).map(|((_, old), (_, new))| (old, new));
            self.in_hunk = true;
            self.has_hunks = true;
            if self.with_hunks {
                self.view.hunks.push(DiffHunkView {
                    header: line.to_owned(),
                    lines: vec![],
                });
            }
        } else if self.in_hunk {
            self.hunk_line(line);
        }
    }

    fn hunk_line(&mut self, line: &str) {
        let (kind, text, old, new) = match line.as_bytes().first() {
            Some(b'+') => (DiffLineKind::Add, &line[1..], None, Some(self.new_no)),
            Some(b'-') => (DiffLineKind::Del, &line[1..], Some(self.old_no), None),
            Some(b'\\') => (DiffLineKind::Note, line, None, None),
            _ => (
                DiffLineKind::Ctx,
                line.strip_prefix(' ').unwrap_or(line),
                Some(self.old_no),
                Some(self.new_no),
            ),
        };
        match kind {
            DiffLineKind::Add => {
                self.new_no = self.new_no.saturating_add(1);
                self.view.additions += 1;
            }
            DiffLineKind::Del => {
                self.old_no = self.old_no.saturating_add(1);
                self.view.deletions += 1;
            }
            DiffLineKind::Ctx => {
                self.old_no = self.old_no.saturating_add(1);
                self.new_no = self.new_no.saturating_add(1);
            }
            DiffLineKind::Note => {}
        }
        if let Some((old_left, new_left)) = &mut self.remaining {
            *old_left = old_left.saturating_sub(u32::from(old.is_some()));
            *new_left = new_left.saturating_sub(u32::from(new.is_some()));
        }
        if self.with_hunks
            && let Some(h) = self.view.hunks.last_mut()
        {
            h.lines.push(DiffLineView {
                kind,
                old_line: old,
                new_line: new,
                text: text.into(),
                ..Default::default()
            });
        }
    }

    fn finish(self) -> ParsedFile {
        ParsedFile {
            view: self.view,
            has_hunks: self.has_hunks,
        }
    }
}

/// One file a patch parser read, and whether it had a hunk (a summary needs
/// that even when it did not collect the lines).
struct ParsedFile {
    view: DiffFileView,
    has_hunks: bool,
}

/// The one patch parser: every file when `first_only` is false, its lines
/// only when `with_hunks` is true.
fn parse_patch(patch: &str, with_hunks: bool, first_only: bool) -> Vec<ParsedFile> {
    let mut files: Vec<ParsedFile> = vec![];
    let mut current: Option<FileParser> = None;
    for line in patch.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if current.is_some() && first_only {
                break;
            }
            if let Some(file) = current.take() {
                files.push(file.finish());
            }
            let mut file = FileParser::new(with_hunks);
            file.git_header(rest);
            current = Some(file);
            continue;
        }
        if current.is_none() {
            if line.starts_with("--- ") {
                current = Some(FileParser::new(with_hunks));
            } else {
                continue;
            }
        }
        let Some(file) = current.as_mut() else {
            continue;
        };
        // A plain `diff -u` starts a second file at its `---` line; a git
        // patch's `---` belongs to the file its `diff --git` began.
        if !file.from_git
            && line.starts_with("--- ")
            && file.has_hunks
            && !file.hunk_has_data_left()
        {
            if first_only {
                break;
            }
            let old = current.take();
            if let Some(file) = old {
                files.push(file.finish());
            }
            let mut next = FileParser::new(with_hunks);
            next.line(line);
            current = Some(next);
            continue;
        }
        file.line(line);
    }
    if let Some(file) = current {
        files.push(file.finish());
    }
    files
}

pub fn parse_unified(diff: &str) -> Vec<DiffFileView> {
    parse_patch(diff, true, false)
        .into_iter()
        .map(|file| file.view)
        .collect()
}

/// A file change as a row shows it before its lines are opened: what kind of
/// change it is, on which file (and on which it was, for a rename), how many
/// lines it adds and removes, and whether there is anything to open. Building
/// a diff's lines costs about a tenth of a millisecond for a large edit and
/// kilobytes to keep, so a row folded over it keeps this instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSummary {
    pub path: String,
    pub old_path: Option<String>,
    pub change: DiffChangeKind,
    pub additions: u32,
    pub deletions: u32,
    pub has_hunks: bool,
}

impl DiffSummary {
    /// The file as a folded row carries it: its paths and counts, no lines.
    pub fn folded(&self) -> DiffFileView {
        DiffFileView {
            path: self.path.clone(),
            old_path: self.old_path.clone(),
            change: self.change,
            additions: self.additions,
            deletions: self.deletions,
            ..Default::default()
        }
    }

    fn of(file: ParsedFile) -> Self {
        let ParsedFile { view, has_hunks } = file;
        Self {
            path: view.path,
            old_path: view.old_path,
            change: view.change,
            additions: view.additions,
            deletions: view.deletions,
            has_hunks,
        }
    }
}

/// The common prefix and suffix two texts share, and what is left in between.
fn trimmed(a: &[&str], b: &[&str]) -> (usize, usize, usize, usize) {
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    (prefix, a.len() - suffix, prefix, b.len() - suffix)
}

/// Whether every line of `short` appears in `long` in the same order.
fn is_subsequence(short: &[&str], long: &[&str]) -> bool {
    let mut at = 0;
    for line in long {
        if at < short.len() && *line == short[at] {
            at += 1;
            if at == short.len() {
                return true;
            }
        }
    }
    at == short.len()
}

/// The length of the longest common subsequence of two slices, with one
/// rolling row: O(min(n, m)) memory instead of a cell for every pair.
fn lcs_len(a: &[&str], b: &[&str]) -> usize {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut previous = vec![0u32; short.len() + 1];
    let mut current = vec![0u32; short.len() + 1];
    for line in long {
        for (x, other) in short.iter().enumerate() {
            current[x + 1] = if line == other {
                previous[x] + 1
            } else {
                previous[x + 1].max(current[x])
            };
        }
        std::mem::swap(&mut previous, &mut current);
        current.fill(0);
    }
    previous[short.len()] as usize
}

/// How many lines two slices have in common, counting duplicates: a line
/// that appears twice in both counts twice. This is the most an LCS can be,
/// and matches the LCS when one side is a subsequence of the other.
fn common_lines(a: &[&str], b: &[&str]) -> usize {
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut counts: rustc_hash::FxHashMap<&str, u32> = rustc_hash::FxHashMap::default();
    for line in small {
        *counts.entry(line).or_insert(0) += 1;
    }
    let mut common = 0;
    for line in large {
        if let Some(left) = counts.get_mut(line)
            && *left > 0
        {
            *left -= 1;
            common += 1;
        }
    }
    common
}

/// What an old/new edit adds and removes, exactly as `diff_texts` prints it,
/// without building a line. A moved block counts as removed and added again,
/// because that is what the opened diff shows.
fn text_counts(a: &[&str], b: &[&str]) -> (u32, u32) {
    if a.len().saturating_mul(b.len()) > LCS_LIMIT {
        return (b.len() as u32, a.len() as u32);
    }
    let (a_start, a_end, b_start, b_end) = trimmed(a, b);
    let (a_mid, b_mid) = (&a[a_start..a_end], &b[b_start..b_end]);
    // Disjoint sides and entire subsequences can be counted without a table.
    let common = common_lines(a_mid, b_mid);
    let lcs = if common == 0 {
        0
    } else if is_subsequence(a_mid, b_mid) || is_subsequence(b_mid, a_mid) {
        a_mid.len().min(b_mid.len())
    } else {
        lcs_len(a_mid, b_mid)
    };
    let (removed, added) = (a_mid.len() - lcs, b_mid.len() - lcs);
    (added as u32, removed as u32)
}

/// What a row says of an edit before its lines are opened: its path, how many
/// lines it adds and removes, and whether it can be opened. It applies the
/// same cutoff and LCS count as the opened row.
pub fn diff_texts_summary(path: String, old: &str, new: &str) -> DiffSummary {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (additions, deletions) = text_counts(&a, &b);
    DiffSummary {
        path,
        old_path: None,
        change: if old.is_empty() {
            DiffChangeKind::Added
        } else {
            DiffChangeKind::Modified
        },
        additions,
        deletions,
        // `diff_texts` always gives its file one hunk, so a row can open it.
        has_hunks: true,
    }
}

/// The first file of a unified patch, as `parse_unified` would summarize it,
/// without building its lines.
pub fn patch_summary(patch: &str) -> DiffSummary {
    parse_patch(patch, false, true)
        .into_iter()
        .next()
        .map(DiffSummary::of)
        .unwrap_or(DiffSummary {
            path: String::new(),
            old_path: None,
            change: DiffChangeKind::Modified,
            additions: 0,
            deletions: 0,
            has_hunks: false,
        })
}

/// A one-hunk diff of two texts (longest-common-subsequence on lines).
pub fn diff_texts(path: &str, old: &str, new: &str) -> DiffFileView {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let over_limit = a.len().saturating_mul(b.len()) > LCS_LIMIT;
    // The full edit determines the cutoff. Below it, the original traceback
    // always matches the shared prefix, and can match duplicate suffix lines earlier.
    let prefix = if over_limit {
        0
    } else {
        a.iter().zip(&b).take_while(|(old, new)| old == new).count()
    };
    let (a_mid, b_mid) = (&a[prefix..], &b[prefix..]);
    let mut lines = vec![];
    lines.extend(a[..prefix].iter().enumerate().map(|(i, t)| DiffLineView {
        kind: DiffLineKind::Ctx,
        old_line: Some(i as u32 + 1),
        new_line: Some(i as u32 + 1),
        text: (*t).into(),
        ..Default::default()
    }));
    if over_limit {
        lines.extend(a_mid.iter().enumerate().map(|(i, t)| DiffLineView {
            kind: DiffLineKind::Del,
            old_line: Some((prefix + i) as u32 + 1),
            new_line: None,
            text: (*t).into(),
            ..Default::default()
        }));
        lines.extend(b_mid.iter().enumerate().map(|(i, t)| DiffLineView {
            kind: DiffLineKind::Add,
            old_line: None,
            new_line: Some((prefix + i) as u32 + 1),
            text: (*t).into(),
            ..Default::default()
        }));
    } else {
        let mut t = vec![vec![0u32; b_mid.len() + 1]; a_mid.len() + 1];
        for i in (0..a_mid.len()).rev() {
            for j in (0..b_mid.len()).rev() {
                t[i][j] = if a_mid[i] == b_mid[j] {
                    t[i + 1][j + 1] + 1
                } else {
                    t[i + 1][j].max(t[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a_mid.len() || j < b_mid.len() {
            if i < a_mid.len() && j < b_mid.len() && a_mid[i] == b_mid[j] {
                lines.push(DiffLineView {
                    kind: DiffLineKind::Ctx,
                    old_line: Some((prefix + i) as u32 + 1),
                    new_line: Some((prefix + j) as u32 + 1),
                    text: a_mid[i].into(),
                    ..Default::default()
                });
                i += 1;
                j += 1;
            } else if i < a_mid.len() && (j == b_mid.len() || t[i + 1][j] >= t[i][j + 1]) {
                // Deletions before additions, as git prints them.
                lines.push(DiffLineView {
                    kind: DiffLineKind::Del,
                    old_line: Some((prefix + i) as u32 + 1),
                    new_line: None,
                    text: a_mid[i].into(),
                    ..Default::default()
                });
                i += 1;
            } else {
                lines.push(DiffLineView {
                    kind: DiffLineKind::Add,
                    old_line: None,
                    new_line: Some((prefix + j) as u32 + 1),
                    text: b_mid[j].into(),
                    ..Default::default()
                });
                j += 1;
            }
        }
    }
    let additions = lines.iter().filter(|l| l.kind == DiffLineKind::Add).count() as u32;
    let deletions = lines.iter().filter(|l| l.kind == DiffLineKind::Del).count() as u32;
    debug_assert_eq!((additions, deletions), text_counts(&a, &b));
    DiffFileView {
        path: path.into(),
        change: if old.is_empty() {
            DiffChangeKind::Added
        } else {
            DiffChangeKind::Modified
        },
        additions,
        deletions,
        hunks: vec![DiffHunkView {
            header: String::new(),
            lines,
        }],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_diffs() {
        let d = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -3,3 +3,4 @@ fn x\n ctx\n-old\n+new\n+more\n ctx2\ndiff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hi\n\\ No newline at end of file\n";
        let f = parse_unified(d);
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[0].path.as_str(), f[0].additions, f[0].deletions),
            ("src/a.rs", 2, 1)
        );
        let l = &f[0].hunks[0].lines;
        assert_eq!((l[0].old_line, l[0].new_line), (Some(3), Some(3)));
        assert_eq!((l[1].kind.as_str(), l[1].old_line), ("del", Some(4)));
        assert_eq!((l[2].kind.as_str(), l[2].new_line), ("add", Some(4)));
        assert_eq!((l[4].old_line, l[4].new_line), (Some(5), Some(6)));
        assert_eq!(
            (f[1].change.as_str(), f[1].hunks[0].lines[1].kind.as_str()),
            ("added", "note")
        );
    }

    #[test]
    fn odd_hunk_headers_do_not_panic() {
        // Text after `@@` that starts with a wide character, and numbers too
        // big for a line count.
        let d = "--- a/x\n+++ b/x\n@@ 函数 @@\n+a\n@@ -1 +4294967295 @@\n+b\n c\n";
        let f = parse_unified(d);
        assert_eq!(f[0].hunks.len(), 2);
        assert_eq!(
            f[0].hunks[0].lines[0].new_line,
            Some(1),
            "an unreadable start counts from 1"
        );
        assert_eq!(
            f[0].hunks[1].lines[1].new_line,
            Some(u32::MAX),
            "held at the largest line number"
        );
    }

    /// A folded row's counts are the opened diff's, for the edits that change
    /// lines rather than move them (a moved block counts as removed and added
    /// again, exactly as the opened row prints it).
    #[test]
    fn a_folded_summary_counts_what_the_opened_diff_counts() {
        for (old, new) in [
            ("a\nb\nc\n", "a\nB\nc\n"),
            ("", "x\ny\n"),
            ("x\ny\n", ""),
            ("a\nb\n", "a\nb\n"),
            ("", ""),
            ("a\nb\nc\nd\n", "c\nd\na\nb\n"),
            ("same\nsame\nsame\nlast\n", "same\nsame\nsame\nchanged\n"),
        ] {
            let opened = diff_texts("f.rs", old, new);
            let folded = diff_texts_summary("f.rs".into(), old, new);
            assert_eq!(
                (folded.additions, folded.deletions),
                (opened.additions, opened.deletions),
                "{old:?} -> {new:?}"
            );
            assert_eq!(folded.path, opened.path);
            assert_eq!(folded.change, opened.change);
            assert_eq!(folded.has_hunks, !opened.hunks.is_empty());
        }
    }

    /// A folded patch says what the first file of the patch says.
    #[test]
    fn a_folded_patch_summary_says_what_the_opened_file_says() {
        let patch = "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,3 @@\n-one\n+uno\n+extra\n two\n";
        let opened = parse_unified(patch).into_iter().next().expect("a file");
        let folded = patch_summary(patch);
        assert_eq!(
            (
                folded.path.as_str(),
                folded.change,
                folded.additions,
                folded.deletions,
                folded.has_hunks
            ),
            (
                opened.path.as_str(),
                opened.change,
                opened.additions,
                opened.deletions,
                !opened.hunks.is_empty()
            )
        );
        assert_eq!(
            (folded.additions, folded.deletions),
            (2, 1),
            "one line replaced, one added"
        );
    }

    /// Renames, deletions, additions and binary patches agree on the path,
    /// the old path, the change kind and the counts.
    #[test]
    fn folded_and_opened_agree_on_every_change_kind() {
        let patches = [
            "diff --git a/src/old.rs b/src/new.rs\nsimilarity index 90%\nrename from src/old.rs\nrename to src/new.rs\nindex 1..2 100644\n--- a/src/old.rs\n+++ b/src/new.rs\n@@ -1,2 +1,2 @@\n same\n-old\n+new\n",
            "diff --git a/gone.txt b/gone.txt\ndeleted file mode 100644\n--- a/gone.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n",
            "diff --git a/fresh.txt b/fresh.txt\nnew file mode 100644\n--- /dev/null\n+++ b/fresh.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n",
            "diff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n",
            "diff --git a/old.bin b/new.bin\nsimilarity index 100%\nrename from old.bin\nrename to new.bin\n",
            "--- deleted.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone\n",
            "--- /dev/null\n+++ added.txt\n@@ -0,0 +1 @@\n+there\n",
        ];
        for patch in patches {
            let opened = parse_unified(patch).into_iter().next().expect("a file");
            let folded = patch_summary(patch);
            assert_eq!(
                (
                    folded.path.as_str(),
                    folded.old_path.as_deref(),
                    folded.change,
                    folded.additions,
                    folded.deletions,
                    folded.has_hunks
                ),
                (
                    opened.path.as_str(),
                    opened.old_path.as_deref(),
                    opened.change,
                    opened.additions,
                    opened.deletions,
                    !opened.hunks.is_empty()
                ),
                "{patch}"
            );
        }
    }

    #[test]
    fn header_like_edits_are_content_and_plain_files_share_boundaries() {
        let patch = "--- old.txt\n+++ new.txt\n@@ -1,2 +1,2 @@\n--- old text\n+++ new text\n tail\n--- second.txt\n+++ second.txt\n@@ -1 +1 @@\n-a\n+b\n";
        let files = parse_unified(patch);
        assert_eq!(files.len(), 2);
        let first = &files[0];
        let lines: Vec<_> = first.hunks[0]
            .lines
            .iter()
            .map(|line| line.text.as_ref())
            .collect();
        assert_eq!(lines, ["-- old text", "++ new text", "tail"]);
        let folded = patch_summary(patch);
        assert_eq!((folded.additions, folded.deletions), (1, 1));
        assert_eq!(folded.path, first.path);
    }

    #[test]
    fn duplicate_suffix_keeps_the_parent_traceback() {
        let diff = diff_texts("f.txt", "a\nx\n", "x\nx\n");
        let matches: Vec<_> = diff.hunks[0]
            .lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Ctx)
            .map(|line| (line.old_line, line.new_line))
            .collect();
        assert_eq!(matches, [(Some(2), Some(1))]);
    }

    #[test]
    fn diffs_two_texts() {
        let f = diff_texts("a.py", "a\nb\nc\n", "a\nB\nc\nd\n");
        let kinds: Vec<&str> = f.hunks[0].lines.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, ["ctx", "del", "add", "ctx", "add"]);
        assert_eq!((f.additions, f.deletions), (2, 1));
    }

    #[test]
    fn a_large_edit_keeps_the_existing_cut() {
        let old = "same\n".repeat(3000);
        let new = format!("{old}different\n");
        let opened = diff_texts("big.txt", &old, &new);
        let folded = diff_texts_summary("big.txt".into(), &old, &new);
        assert_eq!(
            (folded.additions, folded.deletions),
            (opened.additions, opened.deletions)
        );
        assert_eq!((folded.additions, folded.deletions), (3001, 3000));
    }

    #[test]
    fn enrich_diff_file_adds_ebe_syntax_and_utf8_word_spans() {
        let patch = "diff --git a/src/app.ebe b/src/app.ebe\n--- a/src/app.ebe\n+++ b/src/app.ebe\n@@ -1,2 +1,2 @@\n-let size = screen.size(); // old ż\n+let size = initial_size(window); // new ż\n";
        let mut file = parse_unified(patch).into_iter().next().unwrap();
        enrich_diff_file(&mut file);
        let lines = &file.hunks[0].lines;
        let del_words: Vec<&str> = lines[0]
            .words
            .iter()
            .map(|w| &lines[0].text[w.start as usize..w.end as usize])
            .collect();
        let add_words: Vec<&str> = lines[1]
            .words
            .iter()
            .map(|w| &lines[1].text[w.start as usize..w.end as usize])
            .collect();
        assert!(del_words.iter().any(|w| w.contains("screen.size")));
        assert!(add_words.iter().any(|w| w.contains("initial_size")));
        assert!(lines[0].syntax.iter().any(|s| s.kind == crate::view::SyntaxKind::Keyword));
        assert!(lines[1].syntax.iter().any(|s| s.kind == crate::view::SyntaxKind::Function));
        assert!(is_image_path("assets/logo.PNG"));
        assert!(is_image_path("icons/eye.svg"));
        assert!(!is_image_path("src/app.ebe"));
    }

    #[test]
    fn enrich_diff_file_skips_oversized_lines() {
        let huge = "a".repeat(MAX_ENRICH_LINE_BYTES + 10);
        let mut file = diff_texts("big.rs", &format!("{huge}\n"), &format!("b{huge}\n"));
        enrich_diff_file(&mut file);
        assert!(file.hunks[0].lines.iter().all(|l| l.words.is_empty()));
        assert!(file.hunks[0].lines.iter().all(|l| l.syntax.is_empty()));
    }
}
