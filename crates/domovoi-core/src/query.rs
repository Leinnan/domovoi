//! Search query grammar: a query is a list of chips, each with a text token.
//!
//! Typed text, pasted text, saved searches, recents and autocomplete all use
//! the text form; chips are what the evaluator and the chip bar work with.
//! The model is `lwa_fm`'s (`dirfleet_core::search::query`), adapted to
//! Domovoi's keys (see `docs/tags-search-spikes.md`).

use crate::app::millis_from_iso;
use crate::model::Model;
use crate::replies::shell_status;
use crate::sidebar::{is_pinned, is_plan_ready, is_settled, is_unread, snoozed_until};
use domovoi_model::typed::{ServerProvider, ShellStatus, ThreadShell};

/// A rolling age for `updated:` / `created:` filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Age {
    Today,
    Week,
    Month,
    Year,
}

impl Age {
    pub const ALL: [Age; 4] = [Age::Today, Age::Week, Age::Month, Age::Year];

    pub const fn as_str(self) -> &'static str {
        match self {
            Age::Today => "today",
            Age::Week => "week",
            Age::Month => "month",
            Age::Year => "year",
        }
    }

    pub fn parse(s: &str) -> Option<Age> {
        let s = s.trim().to_ascii_lowercase();
        Age::ALL.into_iter().find(|age| age.as_str() == s)
    }

    /// The window in milliseconds (`today` is the last 24 hours).
    pub const fn millis(self) -> i64 {
        match self {
            Age::Today => 86_400_000,
            Age::Week => 7 * 86_400_000,
            Age::Month => 31 * 86_400_000,
            Age::Year => 366 * 86_400_000,
        }
    }
}

/// A value of `status:`: the six `ShellStatus` values plus the lifecycle
/// pseudo-statuses `settled`, `snoozed` and `archived`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusTerm {
    Approval,
    Working,
    Failed,
    Interrupted,
    Completed,
    Idle,
    Settled,
    Snoozed,
    Archived,
}

impl StatusTerm {
    pub const ALL: [StatusTerm; 9] = [
        StatusTerm::Approval,
        StatusTerm::Working,
        StatusTerm::Failed,
        StatusTerm::Interrupted,
        StatusTerm::Completed,
        StatusTerm::Idle,
        StatusTerm::Settled,
        StatusTerm::Snoozed,
        StatusTerm::Archived,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            StatusTerm::Approval => "approval",
            StatusTerm::Working => "working",
            StatusTerm::Failed => "failed",
            StatusTerm::Interrupted => "interrupted",
            StatusTerm::Completed => "completed",
            StatusTerm::Idle => "idle",
            StatusTerm::Settled => "settled",
            StatusTerm::Snoozed => "snoozed",
            StatusTerm::Archived => "archived",
        }
    }

    /// Canonical names and their aliases, for autocomplete.
    pub const NAMES: [(&'static str, StatusTerm); 14] = [
        ("approval", StatusTerm::Approval),
        ("waiting", StatusTerm::Approval),
        ("working", StatusTerm::Working),
        ("running", StatusTerm::Working),
        ("failed", StatusTerm::Failed),
        ("interrupted", StatusTerm::Interrupted),
        ("completed", StatusTerm::Completed),
        ("done", StatusTerm::Completed),
        ("idle", StatusTerm::Idle),
        ("settled", StatusTerm::Settled),
        ("closed", StatusTerm::Settled),
        ("snoozed", StatusTerm::Snoozed),
        ("later", StatusTerm::Snoozed),
        ("archived", StatusTerm::Archived),
    ];

    pub fn parse(s: &str) -> Option<StatusTerm> {
        let s = s.trim().to_ascii_lowercase();
        let s = match s.as_str() {
            "needs-you" | "needs_you" => "waiting",
            other => other,
        };
        StatusTerm::NAMES
            .into_iter()
            .find(|(name, _)| *name == s)
            .map(|(_, term)| term)
    }
}

/// A boolean flag tested with `is:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flag {
    Pinned,
    Unread,
    PlanReady,
}

impl Flag {
    pub const ALL: [Flag; 3] = [Flag::Pinned, Flag::Unread, Flag::PlanReady];

    pub const fn as_str(self) -> &'static str {
        match self {
            Flag::Pinned => "pinned",
            Flag::Unread => "unread",
            Flag::PlanReady => "plan-ready",
        }
    }

    pub fn parse(s: &str) -> Option<Flag> {
        let s = s.trim().to_ascii_lowercase();
        Flag::ALL.into_iter().find(|flag| flag.as_str() == s)
    }
}

/// One term of a query.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Chip {
    /// Free text: the title contains it.
    Text(String),
    /// Message text search (the server's `searchThreads`).
    Content(String),
    /// A user tag by name (own or inherited from the project).
    Tag(String),
    Status(StatusTerm),
    Provider(String),
    Model(String),
    Branch(String),
    Project(String),
    /// `bots` or `hidden`.
    In(String),
    Updated(Age),
    Created(Age),
    Flag(Flag),
    Not(Box<Chip>),
}

/// A parsed query: chips plus the global `OR` flag (free text only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub chips: Vec<Chip>,
    pub any: bool,
}

/// A query rewritten into a predicate over threads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompiledQuery {
    text: Vec<String>,
    excluded_text: Vec<String>,
    any: bool,
    predicates: Vec<(bool, Predicate)>,
    content: Vec<String>,
    in_bots: bool,
    not_bots: bool,
    in_hidden: bool,
    not_hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Predicate {
    Tag(String),
    Status(StatusTerm),
    Provider(String),
    Model(String),
    Branch(String),
    Project(String),
    Updated(Age),
    Created(Age),
    Flag(Flag),
}

/// The one syntax help table: settings/help popovers, autocomplete and docs.
pub const HELP: &[(&str, &str)] = &[
    ("fix login", "Title contains \"fix\" and \"login\""),
    ("fix OR login", "Title contains either word"),
    ("-draft", "Title does not contain \"draft\""),
    ("tag:bug", "Has the tag bug (thread or its project)"),
    ("-tag:wip", "Does not have the tag wip"),
    (
        "status:working",
        "Working now (also approval, failed, interrupted, completed, idle, settled, snoozed, archived)",
    ),
    (
        "status:waiting",
        "Alias of approval; running, done, closed, later are aliases too",
    ),
    ("provider:codex", "Runs on the codex provider instance"),
    ("model:gpt-5", "Uses that model"),
    ("branch:main", "On that branch"),
    ("project:domovoi", "In that project"),
    ("is:pinned", "Pinned (also is:unread, is:plan-ready)"),
    (
        "updated:week",
        "Updated in the last 7 days (also today, month, year)",
    ),
    ("created:today", "Created in the last 24 hours"),
    ("in:bots", "Include bot threads (hidden by default)"),
    (
        "in:hidden",
        "Include hidden projects' threads (hidden by default)",
    ),
    (
        "content:\"race condition\"",
        "Message text contains the phrase",
    ),
];

/// Folds a string for case-insensitive comparison: lowercase, final sigma
/// to sigma, curly apostrophes to straight ones.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ς' => out.push('σ'),
            '’' => out.push('\''),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// a token with its byte range in the source text.
struct Span<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

/// Splits on whitespace outside `"..."`; quotes stay in the token.
fn token_spans(text: &str) -> Vec<Span<'_>> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if c.is_whitespace() && !quoted {
            if let Some(s) = start.take() {
                spans.push(Span {
                    start: s,
                    end: i,
                    text: &text[s..i],
                });
            }
            continue;
        }
        if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        spans.push(Span {
            start: s,
            end: text.len(),
            text: &text[s..],
        });
    }
    spans
}

/// The whitespace-separated, quote-aware tokens of `text`.
pub fn tokens(text: &str) -> Vec<&str> {
    token_spans(text)
        .into_iter()
        .map(|span| span.text)
        .collect()
}

fn unquote(s: &str) -> &str {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// A value after `key:`: quoted when whitespace or quotes would break the token.
fn quote_value(value: &str) -> String {
    let needs = value.is_empty()
        || value.chars().any(char::is_whitespace)
        || value.starts_with('"')
        || value.ends_with('"');
    if needs {
        format!("\"{value}\"")
    } else {
        value.to_owned()
    }
}

/// Free text: quoted when it would otherwise parse as a filter, negation or OR.
fn quote_text(value: &str) -> String {
    let needs = value.is_empty()
        || value.chars().any(char::is_whitespace)
        || value.contains(':')
        || value.contains('"')
        || value.starts_with('-')
        || value == "OR";
    if needs {
        format!("\"{value}\"")
    } else {
        value.to_owned()
    }
}

fn parse_filter(token: &str) -> Option<Chip> {
    let (negated, rest) = match token.strip_prefix('-') {
        Some(rest) if !rest.is_empty() => (true, rest),
        _ => (false, token),
    };
    let (key, raw_value) = rest.split_once(':')?;
    let key = key.to_ascii_lowercase();
    let value = unquote(raw_value);
    if value.is_empty() {
        return None;
    }
    let chip = match key.as_str() {
        "tag" => Chip::Tag(value.to_owned()),
        "content" => {
            // `-content:` has no defined meaning: keep it as excluded text.
            if negated {
                return None;
            }
            Chip::Content(value.to_owned())
        }
        "status" => Chip::Status(StatusTerm::parse(value)?),
        "provider" => Chip::Provider(value.to_owned()),
        "model" => Chip::Model(value.to_owned()),
        "branch" => Chip::Branch(value.to_owned()),
        "project" => Chip::Project(value.to_owned()),
        "in" => {
            let v = value.to_ascii_lowercase();
            if v != "bots" && v != "hidden" {
                return None;
            }
            Chip::In(v)
        }
        "is" => Chip::Flag(Flag::parse(value)?),
        "updated" => Chip::Updated(Age::parse(value)?),
        "created" => Chip::Created(Age::parse(value)?),
        _ => return None,
    };
    Some(if negated {
        Chip::Not(Box::new(chip))
    } else {
        chip
    })
}

/// Whether `token` is a complete filter (`key:value` with a known key and value).
pub fn is_filter_token(token: &str) -> bool {
    parse_filter(token).is_some()
}

/// Parses query text into chips and the `OR` flag.
pub fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for token in tokens(text) {
        if token == "OR" {
            parsed.any = true;
            continue;
        }
        if let Some(chip) = parse_filter(token) {
            merge_chip(&mut parsed.chips, chip);
            continue;
        }
        let (negated, rest) = match token.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest),
            _ => (false, token),
        };
        let chip = if negated {
            Chip::Not(Box::new(Chip::Text(unquote(rest).to_owned())))
        } else {
            Chip::Text(unquote(rest).to_owned())
        };
        merge_chip(&mut parsed.chips, chip);
    }
    parsed
}

/// The chip inside a `Not`.
pub fn inner(chip: &Chip) -> &Chip {
    match chip {
        Chip::Not(inner) => inner,
        other => other,
    }
}

pub fn is_excluded(chip: &Chip) -> bool {
    matches!(chip, Chip::Not(_))
}

/// Whether two chips are of the same kind, ignoring negation.
pub fn same_kind(a: &Chip, b: &Chip) -> bool {
    std::mem::discriminant(inner(a)) == std::mem::discriminant(inner(b))
}

/// A positive chip of a single-valued kind replaces the one held; tags, text
/// and exclusions accumulate; identical chips are ignored.
pub fn single_valued(chip: &Chip) -> bool {
    !matches!(
        chip,
        Chip::Not(_) | Chip::Text(_) | Chip::Tag(_) | Chip::In(_)
    )
}

/// Adds `chip` to `chips` under the merge rules.
pub fn merge_chip(chips: &mut Vec<Chip>, chip: Chip) {
    if chips.contains(&chip) {
        return;
    }
    if single_valued(&chip) {
        chips.retain(|held| is_excluded(held) || !same_kind(held, &chip));
    }
    chips.push(chip);
}

/// The text token a chip parses back from.
pub fn chip_token(chip: &Chip) -> String {
    match chip {
        Chip::Text(p) => quote_text(p),
        Chip::Content(p) => format!("content:{}", quote_value(p)),
        Chip::Tag(name) => format!("tag:{}", quote_value(name)),
        Chip::Status(status) => format!("status:{}", status.as_str()),
        Chip::Provider(v) => format!("provider:{}", quote_value(v)),
        Chip::Model(v) => format!("model:{}", quote_value(v)),
        Chip::Branch(v) => format!("branch:{}", quote_value(v)),
        Chip::Project(v) => format!("project:{}", quote_value(v)),
        Chip::In(v) => format!("in:{v}"),
        Chip::Updated(age) => format!("updated:{}", age.as_str()),
        Chip::Created(age) => format!("created:{}", age.as_str()),
        Chip::Flag(flag) => format!("is:{}", flag.as_str()),
        Chip::Not(inner) => format!("-{}", chip_token(inner)),
    }
}

/// The query as text: positive free-text tokens first (joined by ` OR ` when
/// `any`), then every other chip in order.
pub fn format(parsed: &Parsed) -> String {
    let positive_text = |chip: &&Chip| matches!(chip, Chip::Text(_));
    let texts: Vec<String> = parsed
        .chips
        .iter()
        .filter(positive_text)
        .map(chip_token)
        .collect();
    let mut parts: Vec<String> = Vec::new();
    if !texts.is_empty() {
        parts.push(texts.join(if parsed.any { " OR " } else { " " }));
    }
    parts.extend(
        parsed
            .chips
            .iter()
            .filter(|chip| !positive_text(chip))
            .map(chip_token),
    );
    parts.join(" ")
}

/// Moves complete filter tokens (a token followed by whitespace, quote-balanced,
/// not starting with a quote) out of `text` into chips. Returns the chips and
/// the remaining text.
pub fn extract_complete_tokens(text: &str) -> (Vec<Chip>, String) {
    let spans = token_spans(text);
    let trailing = text.chars().last().is_some_and(char::is_whitespace);
    let last = spans.len().saturating_sub(1);
    let mut chips = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    let mut extracted = false;
    for (i, span) in spans.iter().enumerate() {
        let complete = i < last || trailing;
        let balanced = span.text.matches('"').count() % 2 == 0;
        if complete && balanced && !span.text.starts_with('"') {
            if let Some(chip) = parse_filter(span.text) {
                chips.push(chip);
                extracted = true;
                continue;
            }
        }
        kept.push(span.text);
    }
    if !extracted {
        return (chips, text.to_owned());
    }
    let mut kept_text = kept.join(" ");
    if trailing && !kept_text.is_empty() {
        kept_text.push(' ');
    }
    (chips, kept_text)
}

/// The quote-aware token under the caret (character index). None when the
/// caret is in whitespace after a token or in empty text.
pub fn active_token_at(text: &str, cursor_char: usize) -> Option<(usize, usize, &str)> {
    let cursor_byte = text
        .char_indices()
        .nth(cursor_char)
        .map_or(text.len(), |(byte, _)| byte);
    for span in token_spans(text) {
        if cursor_byte >= span.start && cursor_byte <= span.end {
            return Some((span.start, span.end, span.text));
        }
    }
    None
}

/// The kind of a chip, ignoring negation.
pub fn chip_kind(chip: &Chip) -> &'static str {
    match inner(chip) {
        Chip::Text(_) => "text",
        Chip::Content(_) => "content",
        Chip::Tag(_) => "tag",
        Chip::Status(_) => "status",
        Chip::Provider(_) => "provider",
        Chip::Model(_) => "model",
        Chip::Branch(_) => "branch",
        Chip::Project(_) => "project",
        Chip::In(_) => "in",
        Chip::Updated(_) => "updated",
        Chip::Created(_) => "created",
        Chip::Flag(_) => "flag",
        Chip::Not(_) => "text",
    }
}

/// A human label for a chip ("Tag: work", "Not: Status: archived").
pub fn chip_label(chip: &Chip) -> String {
    match chip {
        Chip::Text(p) => p.clone(),
        Chip::Content(p) => format!("Contains: {p}"),
        Chip::Tag(name) => format!("Tag: {name}"),
        Chip::Status(status) => format!("Status: {}", status.as_str()),
        Chip::Provider(v) => format!("Provider: {v}"),
        Chip::Model(v) => format!("Model: {v}"),
        Chip::Branch(v) => format!("Branch: {v}"),
        Chip::Project(v) => format!("Project: {v}"),
        Chip::In(v) => format!("In: {v}"),
        Chip::Updated(age) => format!("Updated: {}", age.as_str()),
        Chip::Created(age) => format!("Created: {}", age.as_str()),
        Chip::Flag(flag) => format!("Is: {}", flag.as_str()),
        Chip::Not(inner) => format!("Not: {}", chip_label(inner)),
    }
}

fn predicate_of(chip: &Chip) -> Option<Predicate> {
    Some(match chip {
        Chip::Tag(name) => Predicate::Tag(fold(name.trim())),
        Chip::Status(status) => Predicate::Status(*status),
        Chip::Provider(v) => Predicate::Provider(fold(v.trim())),
        Chip::Model(v) => Predicate::Model(fold(v.trim())),
        Chip::Branch(v) => Predicate::Branch(fold(v.trim())),
        Chip::Project(v) => Predicate::Project(fold(v.trim())),
        Chip::Updated(age) => Predicate::Updated(*age),
        Chip::Created(age) => Predicate::Created(*age),
        Chip::Flag(flag) => Predicate::Flag(*flag),
        _ => return None,
    })
}

impl CompiledQuery {
    /// Compiles parsed chips into a predicate.
    pub fn new(parsed: &Parsed) -> CompiledQuery {
        let mut query = CompiledQuery {
            any: parsed.any,
            ..CompiledQuery::default()
        };
        for chip in &parsed.chips {
            match chip {
                Chip::Text(p) => query.text.push(fold(p)),
                Chip::Content(p) => query.content.push(p.clone()),
                Chip::In(v) => match v.as_str() {
                    "bots" => query.in_bots = true,
                    "hidden" => query.in_hidden = true,
                    _ => {}
                },
                Chip::Not(inner) => match inner.as_ref() {
                    Chip::Text(p) => query.excluded_text.push(fold(p)),
                    Chip::In(v) => match v.as_str() {
                        "bots" => query.not_bots = true,
                        "hidden" => query.not_hidden = true,
                        _ => {}
                    },
                    // `-content:` parses as text, never as Not(Content).
                    Chip::Content(_) => {}
                    other => {
                        if let Some(predicate) = predicate_of(other) {
                            query.predicates.push((true, predicate));
                        }
                    }
                },
                other => {
                    if let Some(predicate) = predicate_of(other) {
                        query.predicates.push((false, predicate));
                    }
                }
            }
        }
        query
    }

    /// Whether the query puts any constraint at all.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
            && self.excluded_text.is_empty()
            && self.predicates.is_empty()
            && self.content.is_empty()
            && !self.allows_bots()
            && !self.allows_hidden()
    }

    /// Positive free-text terms (folded).
    pub fn text_terms(&self) -> &[String] {
        &self.text
    }

    /// Content terms in their original spelling; empty when none.
    pub fn content_terms(&self) -> &[String] {
        &self.content
    }

    /// Whether `in:bots` asks for bot threads.
    pub fn allows_bots(&self) -> bool {
        self.in_bots && !self.not_bots
    }

    /// Whether `in:hidden` asks for hidden projects' threads.
    pub fn allows_hidden(&self) -> bool {
        self.in_hidden && !self.not_hidden
    }

    /// Whether a thread passes every term of the query.
    pub fn matches(&self, model: &Model, t: &ThreadShell) -> bool {
        self.matches_titled(model, t, &t.title)
    }

    /// [`Self::matches`] for a thread listed under another name (a bot's chat).
    pub fn matches_titled(&self, model: &Model, t: &ThreadShell, shown: &str) -> bool {
        let title = if self.text.is_empty() && self.excluded_text.is_empty() {
            String::new()
        } else {
            fold(shown)
        };
        if self.any {
            if !self.text.is_empty() && !self.text.iter().any(|p| title.contains(p)) {
                return false;
            }
        } else if !self.text.iter().all(|p| title.contains(p)) {
            return false;
        }
        if self.excluded_text.iter().any(|p| title.contains(p)) {
            return false;
        }
        if self.predicates.is_empty() {
            return true;
        }
        let definitions = crate::tags::definitions(model);
        let project_tags = crate::tags::project_tag_ids(model, t.project_id.as_str());
        let own_tags = t.tag_ids.as_deref().unwrap_or(&[]);
        for (negated, predicate) in &self.predicates {
            let held = predicate.holds(model, t, definitions, own_tags, project_tags);
            if *negated == held {
                return false;
            }
        }
        true
    }
}

impl Predicate {
    fn holds(
        &self,
        model: &Model,
        t: &ThreadShell,
        definitions: &[domovoi_model::typed::TagDefinition],
        own_tags: &[String],
        project_tags: &[String],
    ) -> bool {
        match self {
            Predicate::Tag(name) => {
                let Some(definition) = definitions
                    .iter()
                    .find(|definition| fold(definition.name.trim()) == *name)
                else {
                    // A tag that names no definition matches nothing.
                    return false;
                };
                own_tags.iter().any(|id| id == &definition.id)
                    || project_tags.iter().any(|id| id == &definition.id)
            }
            Predicate::Status(term) => status_holds(model, t, *term),
            Predicate::Provider(value) => {
                if fold(t.provider_instance_id.as_str()) == *value {
                    return true;
                }
                model.providers.iter().any(|provider| {
                    provider.instance_id.as_str() == t.provider_instance_id.as_str()
                        && provider
                            .display_name
                            .as_deref()
                            .is_some_and(|name| fold(name) == *value)
                })
            }
            Predicate::Model(value) => {
                if fold(t.model_selection.model.as_str()) == *value {
                    return true;
                }
                model
                    .providers
                    .iter()
                    .filter(|provider| {
                        provider.instance_id.as_str() == t.provider_instance_id.as_str()
                    })
                    .any(|provider| model_named(provider, t, value))
            }
            Predicate::Branch(value) => t
                .branch
                .as_deref()
                .is_some_and(|branch| fold(branch) == *value),
            Predicate::Project(value) => {
                if fold(t.project_id.as_str()) == *value {
                    return true;
                }
                model
                    .projects
                    .iter()
                    .find(|project| project.id.as_str() == t.project_id.as_str())
                    .is_some_and(|project| fold(&project.title) == *value)
            }
            Predicate::Updated(age) => within(model.shown_ms, *age, t.updated_at.as_str()),
            Predicate::Created(age) => within(model.shown_ms, *age, t.created_at.as_str()),
            Predicate::Flag(flag) => match flag {
                Flag::Pinned => is_pinned(t),
                Flag::Unread => is_unread(model, t),
                Flag::PlanReady => is_plan_ready(t),
            },
        }
    }
}

fn model_named(provider: &ServerProvider, t: &ThreadShell, value: &str) -> bool {
    provider.models.iter().any(|model| {
        model.slug.as_str() == t.model_selection.model.as_str() && fold(&model.name) == value
    })
}

fn status_holds(model: &Model, t: &ThreadShell, term: StatusTerm) -> bool {
    match term {
        StatusTerm::Approval => shell_status(t) == ShellStatus::Approval,
        StatusTerm::Working => shell_status(t) == ShellStatus::Working,
        StatusTerm::Failed => shell_status(t) == ShellStatus::Failed,
        StatusTerm::Interrupted => shell_status(t) == ShellStatus::Interrupted,
        StatusTerm::Completed => shell_status(t) == ShellStatus::Completed,
        StatusTerm::Idle => shell_status(t) == ShellStatus::Idle,
        StatusTerm::Settled => is_settled(t),
        StatusTerm::Snoozed => snoozed_until(model, t).is_some(),
        StatusTerm::Archived => t.archived_at.is_some(),
    }
}

fn within(now_ms: i64, age: Age, at: &str) -> bool {
    let at = millis_from_iso(at);
    at > 0 && now_ms > 0 && at >= now_ms.saturating_sub(age.millis())
}

/// The canonical text of a status value and its aliases as suggestions.
pub fn status_suggestions(prefix: &str) -> Vec<(&'static str, StatusTerm)> {
    let prefix = prefix.to_ascii_lowercase();
    StatusTerm::NAMES
        .into_iter()
        // With nothing typed, each status once: aliases only when spelled.
        .filter(|(name, term)| !prefix.is_empty() || *name == term.as_str())
        .filter(|(name, _)| name.starts_with(prefix.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filters_text_and_or() {
        let parsed = parse("status:working -tag:wip provider:codex fix OR bug");
        assert!(parsed.any);
        assert_eq!(
            parsed.chips,
            vec![
                Chip::Status(StatusTerm::Working),
                Chip::Not(Box::new(Chip::Tag("wip".into()))),
                Chip::Provider("codex".into()),
                Chip::Text("fix".into()),
                Chip::Text("bug".into()),
            ]
        );
    }

    #[test]
    fn parses_quoted_values_and_text() {
        let parsed = parse("tag:\"In Progress\" \"status:working\" note:x");
        assert_eq!(
            parsed.chips,
            vec![
                Chip::Tag("In Progress".into()),
                Chip::Text("status:working".into()),
                Chip::Text("note:x".into()),
            ]
        );
    }

    #[test]
    fn status_aliases_resolve_to_canonical() {
        for (alias, canonical) in [
            ("waiting", StatusTerm::Approval),
            ("running", StatusTerm::Working),
            ("done", StatusTerm::Completed),
            ("closed", StatusTerm::Settled),
            ("later", StatusTerm::Snoozed),
            ("needs-you", StatusTerm::Approval),
        ] {
            assert_eq!(
                parse(&format!("status:{alias}")).chips,
                vec![Chip::Status(canonical)]
            );
            assert_eq!(
                chip_token(&Chip::Status(canonical)),
                format!("status:{}", canonical.as_str())
            );
        }
        // A bogus status stays free text.
        assert_eq!(
            parse("status:bogus").chips,
            vec![Chip::Text("status:bogus".into())]
        );
    }

    #[test]
    fn every_chip_round_trips_through_its_token() {
        let parsed = parse(
            "status:working -tag:\"In Progress\" provider:codex model:gpt-5 branch:main project:domovoi \
             in:bots is:pinned updated:week created:today content:\"race condition\" -draft \
             \"status:working\" - \
             tag:bug",
        );
        for chip in &parsed.chips {
            let token = chip_token(chip);
            let again = parse(&token);
            assert_eq!(again.chips, vec![chip.clone()], "token {token:?}");
        }
        for helper in [
            Chip::Text("-draft".into()),
            Chip::Text("OR".into()),
            Chip::Text("a:b".into()),
            Chip::Text("a b".into()),
        ] {
            let token = chip_token(&helper);
            assert_eq!(parse(&token).chips, vec![helper.clone()], "token {token:?}");
        }
    }

    #[test]
    fn formats_text_first_and_filters_after() {
        let parsed = parse("b a OR status:working");
        assert_eq!(format(&parsed), "b OR a status:working");
        let parsed = parse("a b status:working");
        assert_eq!(format(&parsed), "a b status:working");
        let parsed = parse("content:x -tag:w");
        assert_eq!(format(&parsed), "content:x -tag:w");
    }

    #[test]
    fn negated_filters_and_text() {
        let parsed = parse("-status:archived -draft --x - !tag");
        assert_eq!(
            parsed.chips,
            vec![
                Chip::Not(Box::new(Chip::Status(StatusTerm::Archived))),
                Chip::Not(Box::new(Chip::Text("draft".into()))),
                Chip::Not(Box::new(Chip::Text("-x".into()))),
                Chip::Text("-".into()),
                // `!` is not an operator: `!tag` is free text.
                Chip::Text("!tag".into()),
            ]
        );
        // `-content:` has no meaning and stays excluded text.
        assert_eq!(
            parse("-content:x").chips,
            vec![Chip::Not(Box::new(Chip::Text("content:x".into())))]
        );
    }

    #[test]
    fn or_is_case_sensitive_and_global_only_for_text() {
        assert!(!parse("or").any);
        assert_eq!(parse("or").chips, vec![Chip::Text("or".into())]);
        assert!(parse("a OR b").any);
        assert_eq!(parse("OR").chips, Vec::<Chip>::new());
    }

    #[test]
    fn extract_complete_tokens_moves_finished_filters_only() {
        let (chips, kept) = extract_complete_tokens("tag:bug status:work fix ");
        assert_eq!(chips, vec![Chip::Tag("bug".into())]);
        assert_eq!(kept, "status:work fix ");

        let (chips, kept) = extract_complete_tokens("status:working");
        assert!(chips.is_empty());
        assert_eq!(kept, "status:working");

        let (chips, kept) = extract_complete_tokens("tag:\"In Progress\" rest");
        assert_eq!(chips, vec![Chip::Tag("In Progress".into())]);
        assert_eq!(kept, "rest");

        let (chips, kept) = extract_complete_tokens("\"tag:x\" y");
        assert!(chips.is_empty());
        assert_eq!(kept, "\"tag:x\" y");
    }

    #[test]
    fn active_token_at_finds_the_token_under_the_caret() {
        let text = "fix  tag:bug";
        assert_eq!(active_token_at(text, 0), Some((0, 3, "fix")));
        // The caret right after a token (before the space) selects it.
        assert_eq!(active_token_at(text, 3), Some((0, 3, "fix")));
        // Between two spaces: none.
        assert_eq!(active_token_at(text, 4), None);
        assert_eq!(active_token_at(text, 9), Some((5, 12, "tag:bug")));
        assert_eq!(active_token_at(text, 12), Some((5, 12, "tag:bug")));
        assert_eq!(active_token_at("", 0), None);
    }

    #[test]
    fn merge_rules_replace_single_valued_and_accumulate_tags() {
        let mut chips = Vec::new();
        merge_chip(&mut chips, Chip::Status(StatusTerm::Working));
        merge_chip(&mut chips, Chip::Status(StatusTerm::Failed));
        assert_eq!(chips, vec![Chip::Status(StatusTerm::Failed)]);
        merge_chip(&mut chips, Chip::Tag("a".into()));
        merge_chip(&mut chips, Chip::Tag("b".into()));
        merge_chip(&mut chips, Chip::Tag("a".into()));
        assert_eq!(
            chips,
            vec![
                Chip::Status(StatusTerm::Failed),
                Chip::Tag("a".into()),
                Chip::Tag("b".into()),
            ]
        );
        // Opposite polarity coexists.
        merge_chip(
            &mut chips,
            Chip::Not(Box::new(Chip::Status(StatusTerm::Failed))),
        );
        assert_eq!(chips.len(), 4);
    }

    #[test]
    fn help_table_is_not_empty() {
        assert!(HELP.len() >= 12);
        for (example, meaning) in HELP {
            assert!(!example.is_empty() && !meaning.is_empty());
            // Every documented example parses to chips.
            assert!(!parse(example).chips.is_empty(), "example {example}");
        }
    }
}
