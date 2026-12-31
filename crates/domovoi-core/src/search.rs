//! Search state derived from the model: effective query (default query + user
//! chips + draft text), flat result rows, chip views, autocomplete
//! suggestions, saved searches and recents.

use crate::model::{Connection, MessageAsk, Model};
use crate::query::{self, Chip, CompiledQuery, Parsed};
use crate::replies::shell_status;
use crate::rpc::Route;
use crate::sidebar::{SearchSort, is_pinned, is_plan_ready, is_settled, is_unread, snoozed_until};
use crate::update::Cmd;
use crate::view::{QueryChipView, QuerySuggestionView, SearchHelpView, TagRefView};
use domovoi_model::typed::{ShellStatus, ThreadShell};
use std::collections::HashSet;

/// Filter keys offered by autocomplete ("Filter syntax").
pub const FILTER_KEYS: &[(&str, &str)] = &[
    ("tag:", "Filter by tag"),
    (
        "status:",
        "Status: approval, working, failed, interrupted, completed, idle, settled, snoozed, archived",
    ),
    ("provider:", "Provider instance"),
    ("model:", "Model"),
    ("branch:", "Branch"),
    ("project:", "Project"),
    ("is:", "Flag: pinned, unread, plan-ready"),
    ("updated:", "Updated within today, week, month, year"),
    ("created:", "Created within today, week, month, year"),
    ("content:", "Search message text"),
    ("in:", "Include bots or hidden projects"),
];

/// The user's query: committed chips plus the parsed draft text.
pub fn user_parsed(model: &Model) -> Parsed {
    let mut parsed = Parsed {
        chips: model.search.chips.clone(),
        any: model.search.any,
    };
    let draft = query::parse(&model.search.text);
    if draft.any {
        parsed.any = true;
    }
    for chip in draft.chips {
        query::merge_chip(&mut parsed.chips, chip);
    }
    parsed
}

/// The server default query as parsed chips (`-status:archived` when unset).
pub fn default_parsed(model: &Model) -> Parsed {
    query::parse(&crate::tags::effective_default_query(model).trim())
}

/// The default chips that are active for `user`: not those taken off, nor
/// those the user's own query contradicts or replaces.
fn base_parsed(model: &Model, user: &Parsed) -> Parsed {
    let mut base = default_parsed(model);
    base.chips.retain(|held| {
        let replaced = user.chips.iter().any(|chip| {
            opposes(chip, held)
                || (query::single_valued(chip)
                    && !query::is_excluded(held)
                    && query::same_kind(chip, held))
        });
        !replaced
            && !model
                .search
                .removed_defaults
                .contains(&query::chip_token(held))
    });
    base
}

/// Whether one chip is the other negated.
fn opposes(a: &Chip, b: &Chip) -> bool {
    query::is_excluded(a) != query::is_excluded(b) && query::inner(a) == query::inner(b)
}

/// The active default chips (shown in the bar with `is_default`).
pub fn active_default_chips(model: &Model) -> Vec<Chip> {
    base_parsed(model, &user_parsed(model)).chips
}

/// The query evaluated: the default and the user's, each a query of its own,
/// so neither's `OR` widens the other.
pub struct Effective {
    pub base: CompiledQuery,
    pub user: CompiledQuery,
}

impl Effective {
    pub fn new(model: &Model) -> Effective {
        Effective::of(model, &user_parsed(model))
    }

    fn of(model: &Model, user: &Parsed) -> Effective {
        Effective {
            base: CompiledQuery::new(&base_parsed(model, user)),
            user: CompiledQuery::new(user),
        }
    }

    pub fn allows_bots(&self) -> bool {
        self.base.allows_bots() || self.user.allows_bots()
    }

    pub fn allows_hidden(&self) -> bool {
        self.base.allows_hidden() || self.user.allows_hidden()
    }

    pub fn matches(&self, model: &Model, thread: &ThreadShell, title: &str) -> bool {
        self.base.matches_titled(model, thread, title)
            && self.user.matches_titled(model, thread, title)
    }
}

/// Whether the user has typed text or committed a chip: show the flat list.
pub fn search_active(model: &Model) -> bool {
    !model.search.chips.is_empty() || !model.search.text.trim().is_empty()
}

fn is_bot_project(model: &Model, project_id: &str) -> bool {
    model
        .projects
        .iter()
        .any(|project| project.id.as_str() == project_id && project.bot_id.is_some())
}

/// Threads that pass the query locally (ignoring content terms): live (not
/// deleted, not subagent/side_chat), bot and hidden-project threads only when
/// asked for with `in:bots` / `in:hidden`. A bot's chat goes by the bot's name.
pub fn matched_threads<'a>(model: &'a Model, query: &Effective) -> Vec<&'a ThreadShell> {
    let hidden = crate::sidebar::hidden_project_ids(model);
    let bots = crate::bots::by_thread(model);
    let mut rows = Vec::new();
    for thread in model.threads.iter().chain(model.archived.iter()) {
        if thread.deleted_at.is_some()
            || matches!(crate::sidebar::relation(thread), "subagent" | "side_chat")
        {
            continue;
        }
        let owner = bots.get(thread.id.as_str());
        let bot = owner.is_some() || is_bot_project(model, thread.project_id.as_str());
        if bot && !query.allows_bots() {
            continue;
        }
        if hidden.contains(thread.project_id.as_str()) && !query.allows_hidden() {
            continue;
        }
        let title = owner
            .filter(|bot| crate::bots::is_chat(bot, thread.id.as_str()))
            .map_or(thread.title.as_str(), |bot| bot.name.as_str());
        if query.matches(model, thread, title) {
            rows.push(thread);
        }
    }
    rows
}

/// The committed `content:` phrase: a draft one is not searched yet.
fn content_term(model: &Model) -> Option<&str> {
    model.search.chips.iter().find_map(|chip| match chip {
        Chip::Content(phrase) => Some(phrase.as_str()),
        _ => None,
    })
}

/// The threads of the flat list: the local matches, restricted to the
/// server's hits when there is a `content:` chip.
pub fn search_matches<'a>(model: &'a Model, query: &Effective) -> Vec<&'a ThreadShell> {
    let mut rows = matched_threads(model, query);
    if let Some(term) = content_term(model) {
        let answered = model
            .search
            .answered
            .as_ref()
            .is_some_and(|ask| ask.query == term);
        let hits: HashSet<&str> = model
            .search
            .results
            .iter()
            .filter(|_| answered)
            .map(|hit| hit.thread_id.as_str())
            .collect();
        rows.retain(|thread| hits.contains(thread.id.as_str()));
    }
    rows
}

/// The threads message hits may come from: everything the query says but its
/// words, which are what is looked for in the messages.
pub fn message_scope(model: &Model) -> Effective {
    let mut user = user_parsed(model);
    if content_term(model).is_none() {
        user.chips.retain(|chip| !matches!(chip, Chip::Text(_)));
    }
    Effective::of(model, &user)
}

/// What to search messages for: the `content:` phrase, else the plain words
/// (two characters or more).
fn message_query(model: &Model) -> Option<String> {
    if let Some(term) = content_term(model) {
        return Some(term.to_owned());
    }
    let words: Vec<String> = user_parsed(model)
        .chips
        .into_iter()
        .filter_map(|chip| match chip {
            Chip::Text(word) => Some(word),
            _ => None,
        })
        .collect();
    let joined = words.join(" ").trim().to_owned();
    (joined.chars().count() >= 2).then_some(joined)
}

/// Threads a message search asks for at most.
const MESSAGE_HITS: usize = 200;

fn message_ask(model: &Model) -> Option<MessageAsk> {
    let query = message_query(model)?;
    let local = matched_threads(model, &message_scope(model));
    if local.is_empty() {
        return None;
    }
    Some(MessageAsk {
        query,
        include_archived: local.iter().any(|thread| thread.archived_at.is_some()),
        thread_ids: local
            .iter()
            .map(|thread| thread.id.as_str().to_owned())
            .collect(),
    })
}

/// Brings message hits up to date with the query. One request is under way at
/// a time: while it is, the old hits stay and its reply asks for what changed,
/// so typing costs a search per round trip, not per key.
pub fn refresh_messages(model: &mut Model) -> Cmd {
    let ask = message_ask(model).filter(|_| model.connection == Connection::Connected);
    let Some(ask) = ask else {
        model.search.revision = model.search.revision.wrapping_add(1);
        model.search.results.clear();
        model.search.searching = false;
        model.search.asking = None;
        model.search.answered = None;
        model.search.failed = None;
        return Cmd::done();
    };
    if model.search.asking.is_some() || model.search.answered.as_ref() == Some(&ask) {
        return Cmd::done();
    }
    model.search.searching = true;
    model.search.revision = model.search.revision.wrapping_add(1);
    let request = crate::requests::orchestration_search_threads(
        &ask.query,
        ask.thread_ids.len().min(MESSAGE_HITS) as u32,
        Some(&ask.thread_ids),
        ask.include_archived,
    );
    model.search.asking = Some(ask);
    let revision = model.search.revision;
    crate::update::call(model, request, Route::SearchThreads(revision))
}

/// Why message hits are missing or partial ("" when they are neither).
pub fn notice(model: &Model) -> String {
    if message_query(model).is_none() {
        return String::new();
    }
    if model.connection != Connection::Connected {
        return "Messages can't be searched while offline.".into();
    }
    if let Some(why) = &model.search.failed {
        return format!("Message search failed: {why}");
    }
    let cut = model.search.answered.as_ref().is_some_and(|ask| {
        ask.thread_ids.len() > MESSAGE_HITS && model.search.results.len() >= MESSAGE_HITS
    });
    if cut {
        format!("Only the first {MESSAGE_HITS} message matches are shown.")
    } else {
        String::new()
    }
}

/// Flat results shown before "Show all": the list is sent whole on every change.
pub const ROWS_SHOWN: usize = 200;

fn status_rank(model: &Model, thread: &ThreadShell) -> u8 {
    if thread.archived_at.is_some() {
        7
    } else if shell_status(thread) == ShellStatus::Approval {
        0
    } else if is_plan_ready(thread) && !is_settled(thread) && snoozed_until(model, thread).is_none()
    {
        1
    } else if shell_status(thread) == ShellStatus::Working {
        2
    } else if is_unread(model, thread) {
        3
    } else if is_pinned(thread) {
        4
    } else if is_settled(thread) {
        6
    } else {
        5
    }
}

/// Orders flat search results by the device's `searchSort`.
pub fn sort_matches<'a>(model: &Model, threads: &mut Vec<&'a ThreadShell>) {
    match model.sidebar_layout.search_sort {
        SearchSort::Recent => {
            threads.sort_by(|a, b| b.updated_at.as_str().cmp(a.updated_at.as_str()));
        }
        SearchSort::Created => {
            threads.sort_by(|a, b| b.created_at.as_str().cmp(a.created_at.as_str()));
        }
        SearchSort::Title => threads.sort_by_cached_key(|thread| {
            (
                query::fold(&thread.title),
                std::cmp::Reverse(thread.updated_at.as_str().to_owned()),
            )
        }),
        SearchSort::Status => threads.sort_by_cached_key(|thread| {
            (
                status_rank(model, thread),
                std::cmp::Reverse(thread.updated_at.as_str().to_owned()),
            )
        }),
    }
}

/// Moves complete filter tokens out of the draft text into committed chips.
pub fn extract_into_chips(model: &mut Model) {
    let (chips, kept) = query::extract_complete_tokens(&model.search.text);
    if chips.is_empty() {
        return;
    }
    for chip in chips {
        query::merge_chip(&mut model.search.chips, chip);
    }
    set_text(model, kept);
}

/// Rewrites the draft, telling the field to take it.
pub fn set_text(model: &mut Model, text: String) {
    model.search.text = text;
    model.search.text_revision = model.search.text_revision.wrapping_add(1);
}

/// `OR` goes with the words it joined.
pub fn settle_any(model: &mut Model) {
    if !model
        .search
        .chips
        .iter()
        .any(|chip| matches!(chip, Chip::Text(_)))
    {
        model.search.any = false;
    }
}

/// Replaces the active draft token with a suggestion token and extracts it
/// when it is a complete filter (a trailing space follows it).
pub fn insert_suggestion(model: &mut Model, token: &str) {
    let text = model.search.text.clone();
    let cursor = text.chars().count();
    let (start, end) = match query::active_token_at(&text, cursor) {
        Some((start, end, raw)) if !raw.starts_with('"') => (start, end),
        _ => (text.len(), text.len()),
    };
    let complete = query::is_filter_token(token);
    let mut next = String::with_capacity(text.len() + token.len() + 1);
    next.push_str(&text[..start]);
    next.push_str(token);
    if complete {
        next.push(' ');
    }
    next.push_str(&text[end..]);
    set_text(model, next);
    extract_into_chips(model);
}

/// The formatted query text of the user's current query (for saving/recents).
pub fn current_query_text(model: &Model) -> String {
    query::format(&user_parsed(model)).trim().to_owned()
}

/// The chip bar: active default chips (marked `is_default`) then committed chips.
pub fn chip_views(model: &Model) -> Vec<QueryChipView> {
    let mut views = Vec::new();
    for chip in active_default_chips(model) {
        views.push(chip_view(model, &chip, true));
    }
    for chip in &model.search.chips {
        views.push(chip_view(model, chip, false));
    }
    views
}

fn chip_view(model: &Model, chip: &Chip, is_default: bool) -> QueryChipView {
    let detail = match query::inner(chip) {
        Chip::Tag(name) => crate::tags::tag_by_name(model, name)
            .map(|definition| definition.name.clone())
            .unwrap_or_else(|| "No such tag".into()),
        _ => String::new(),
    };
    QueryChipView {
        token: query::chip_token(chip),
        label: query::chip_label(chip),
        kind: query::chip_kind(chip).into(),
        negative: query::is_excluded(chip),
        color: tag_color(model, chip),
        detail,
        is_default,
    }
}

fn tag_color(model: &Model, chip: &Chip) -> String {
    match query::inner(chip) {
        Chip::Tag(name) => crate::tags::tag_by_name(model, name)
            .map(|definition| definition.color.clone())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// The syntax help rows.
pub fn help_views() -> Vec<SearchHelpView> {
    query::HELP
        .iter()
        .map(|(example, meaning)| SearchHelpView {
            example: (*example).to_owned(),
            meaning: (*meaning).to_owned(),
        })
        .collect()
}

/// Tag definitions for pickers.
pub fn tag_refs(model: &Model) -> Vec<TagRefView> {
    crate::tags::all_tag_refs(model)
}

fn chip_suggestion(
    section: &str,
    chip: &Chip,
    detail: impl Into<String>,
    color: impl Into<String>,
    value: impl Into<String>,
) -> QuerySuggestionView {
    let token = query::chip_token(chip);
    QuerySuggestionView {
        section: section.to_owned(),
        label: token.clone(),
        detail: detail.into(),
        token,
        kind: query::chip_kind(chip).to_owned(),
        color: color.into(),
        value: value.into(),
    }
}

fn with_negation(chip: Chip, negated: bool) -> Chip {
    if negated {
        Chip::Not(Box::new(chip))
    } else {
        chip
    }
}

/// Autocomplete suggestions for the draft text's active (last) token, or the
/// empty-input quick switcher (recents, saved searches, filter keys).
pub fn suggestions(model: &Model) -> Vec<QuerySuggestionView> {
    let text = model.search.text.as_str();
    if text.trim().is_empty() {
        let mut out = Vec::new();
        // The quick switcher: only for a field in use with nothing searched,
        // so it never sits above results.
        if !model.search.focused || !model.search.chips.is_empty() {
            return out;
        }
        for recent in model.search.recents.iter().take(5) {
            out.push(QuerySuggestionView {
                section: "Recent searches".into(),
                label: recent.clone(),
                detail: String::new(),
                token: String::new(),
                kind: "recent".into(),
                color: String::new(),
                value: recent.clone(),
            });
        }
        for saved in model.search.saved.iter() {
            out.push(QuerySuggestionView {
                section: "Saved searches".into(),
                label: saved.name.clone(),
                detail: saved.query.clone(),
                token: String::new(),
                kind: "saved".into(),
                color: String::new(),
                value: saved.id.clone(),
            });
        }
        for (key, hint) in FILTER_KEYS {
            out.push(QuerySuggestionView {
                section: "Filter syntax".into(),
                label: (*key).to_owned(),
                detail: (*hint).to_owned(),
                token: (*key).to_owned(),
                kind: "key".into(),
                color: String::new(),
                value: String::new(),
            });
        }
        return out;
    }
    let cursor = text.chars().count();
    let Some((_, _, raw)) = query::active_token_at(text, cursor) else {
        return Vec::new();
    };
    if raw.starts_with('"') {
        return Vec::new();
    }
    if let Some((key, value)) = raw.strip_prefix('-').unwrap_or(raw).split_once(':') {
        return value_suggestions(model, key, value, raw.starts_with('-'));
    }
    if raw.starts_with('-') {
        return Vec::new();
    }
    let folded = query::fold(raw);
    FILTER_KEYS
        .iter()
        .filter(|(key, _)| key.trim_end_matches(':').starts_with(folded.as_str()))
        .map(|(key, hint)| QuerySuggestionView {
            section: "Filter syntax".into(),
            label: (*key).to_owned(),
            detail: (*hint).to_owned(),
            token: (*key).to_owned(),
            kind: "key".into(),
            color: String::new(),
            value: String::new(),
        })
        .collect()
}

fn value_suggestions(
    model: &Model,
    key: &str,
    value: &str,
    negated: bool,
) -> Vec<QuerySuggestionView> {
    let key = key.to_ascii_lowercase();
    let prefix = query::fold(value.trim_start_matches('"'));
    let section = |positive: &str, negative: &str| {
        if negated {
            negative.to_owned()
        } else {
            positive.to_owned()
        }
    };
    match key.as_str() {
        "tag" => {
            let counts: std::collections::HashMap<String, u32> = crate::tags::tag_settings(model)
                .into_iter()
                .map(|setting| (setting.id, setting.thread_count))
                .collect();
            crate::tags::definitions(model)
                .iter()
                .filter(|definition| query::fold(&definition.name).contains(prefix.as_str()))
                .take(8)
                .map(|definition| {
                    let chip = with_negation(Chip::Tag(definition.name.clone()), negated);
                    let color = if negated {
                        String::new()
                    } else {
                        definition.color.clone()
                    };
                    let detail = if negated {
                        "Exclude tag".to_owned()
                    } else {
                        match counts.get(&definition.id).copied().unwrap_or(0) {
                            0 => "Filter by tag · no threads".to_owned(),
                            1 => "Filter by tag · 1 thread".to_owned(),
                            n => format!("Filter by tag · {n} threads"),
                        }
                    };
                    chip_suggestion(
                        &section("Tags", "Exclude tags"),
                        &chip,
                        detail,
                        color,
                        definition.id.clone(),
                    )
                })
                .collect()
        }
        "status" => query::status_suggestions(&prefix)
            .into_iter()
            .map(|(name, term)| {
                let token = format!("{}status:{name}", if negated { "-" } else { "" });
                QuerySuggestionView {
                    section: section("Status", "Exclude status"),
                    label: token.clone(),
                    detail: term.as_str().to_owned(),
                    token,
                    kind: "status".into(),
                    color: String::new(),
                    value: term.as_str().to_owned(),
                }
            })
            .collect(),
        "provider" => {
            let mut seen = HashSet::new();
            model
                .providers
                .iter()
                .filter(|provider| {
                    let id = query::fold(provider.instance_id.as_str());
                    let name = provider
                        .display_name
                        .as_deref()
                        .map(query::fold)
                        .unwrap_or_default();
                    id.contains(prefix.as_str()) || name.contains(prefix.as_str())
                })
                .filter(|provider| seen.insert(provider.instance_id.as_str().to_owned()))
                .take(8)
                .map(|provider| {
                    let chip = with_negation(
                        Chip::Provider(provider.instance_id.as_str().to_owned()),
                        negated,
                    );
                    chip_suggestion(
                        &section("Provider", "Exclude provider"),
                        &chip,
                        provider.display_name.clone().unwrap_or_default(),
                        "",
                        "",
                    )
                })
                .collect()
        }
        "model" => {
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for provider in &model.providers {
                for entry in &provider.models {
                    let slug = entry.slug.as_str();
                    if slug.is_empty() || !seen.insert(slug.to_owned()) {
                        continue;
                    }
                    if !query::fold(slug).contains(prefix.as_str())
                        && !query::fold(&entry.name).contains(prefix.as_str())
                    {
                        continue;
                    }
                    let chip = with_negation(Chip::Model(slug.to_owned()), negated);
                    out.push(chip_suggestion(
                        &section("Model", "Exclude model"),
                        &chip,
                        entry.name.clone(),
                        "",
                        "",
                    ));
                    if out.len() >= 8 {
                        return out;
                    }
                }
            }
            out
        }
        "branch" => {
            let mut seen = HashSet::new();
            let mut branches: Vec<&str> = Vec::new();
            for thread in model.threads.iter() {
                if let Some(branch) = thread.branch.as_deref().filter(|b| !b.is_empty()) {
                    if seen.insert(query::fold(branch)) {
                        branches.push(branch);
                    }
                }
            }
            branches.sort_unstable();
            branches
                .into_iter()
                .filter(|branch| query::fold(branch).contains(prefix.as_str()))
                .take(8)
                .map(|branch| {
                    let chip = with_negation(Chip::Branch(branch.to_owned()), negated);
                    chip_suggestion(&section("Branch", "Exclude branch"), &chip, "", "", "")
                })
                .collect()
        }
        "project" => crate::sidebar::listed_projects(model)
            .filter(|project| {
                query::fold(&project.title).contains(prefix.as_str())
                    || query::fold(project.id.as_str()).contains(prefix.as_str())
            })
            .take(8)
            .map(|project| {
                let chip = with_negation(Chip::Project(project.title.clone()), negated);
                chip_suggestion(
                    &section("Project", "Exclude project"),
                    &chip,
                    project.workspace_root.clone(),
                    "",
                    project.id.as_str().to_owned(),
                )
            })
            .collect(),
        "is" => query::Flag::ALL
            .into_iter()
            .filter(|flag| flag.as_str().starts_with(prefix.as_str()))
            .map(|flag| {
                let chip = with_negation(Chip::Flag(flag), negated);
                chip_suggestion(&section("Flag", "Exclude flag"), &chip, "", "", "")
            })
            .collect(),
        "in" => {
            if negated {
                return Vec::new();
            }
            ["bots", "hidden"]
                .into_iter()
                .filter(|value| value.starts_with(prefix.as_str()))
                .map(|value| {
                    let chip = Chip::In(value.to_owned());
                    let detail = if value == "bots" {
                        "Include bot threads"
                    } else {
                        "Include hidden projects' threads"
                    };
                    chip_suggestion("Include", &chip, detail, "", "")
                })
                .collect()
        }
        "updated" | "created" => {
            let is_updated = key == "updated";
            query::Age::ALL
                .into_iter()
                .filter(|age| age.as_str().starts_with(prefix.as_str()))
                .map(|age| {
                    let chip = with_negation(
                        if is_updated {
                            Chip::Updated(age)
                        } else {
                            Chip::Created(age)
                        },
                        negated,
                    );
                    let (positive, negative) = if is_updated {
                        ("Updated", "Exclude updated")
                    } else {
                        ("Created", "Exclude created")
                    };
                    chip_suggestion(&section(positive, negative), &chip, "", "", "")
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The sort labels in the order a picker offers them.
pub const SEARCH_SORT_OPTIONS: [(&str, &str); 4] = [
    ("recent", "Recent activity"),
    ("created", "Created"),
    ("title", "Title"),
    ("status", "Status"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::StatusTerm;
    use domovoi_model::typed::{
        ProjectId, ProjectShell, ServerSettings, TagDefinition, ThreadShell,
    };
    use serde_json::{Value, json};

    const SAMPLE: &str = include_str!(
        "../../../crates/domovoi-model/tests/samples/orchestration.getArchivedShellSnapshot.json"
    );

    fn sample() -> Value {
        serde_json::from_str(SAMPLE).expect("the sample")
    }

    fn shell(id: &str, given: Value) -> ThreadShell {
        let mut base = sample()["threads"][0].clone();
        base["id"] = json!(id);
        base["projectId"] = json!("p1");
        base["title"] = json!(id);
        base["archivedAt"] = Value::Null;
        base["lineage"]["rootThreadId"] = json!(id);
        for (key, value) in given.as_object().expect("fields").clone() {
            base[key.as_str()] = value;
        }
        serde_json::from_value(base).expect("the shell fits the schema")
    }

    fn project(id: &str, title: &str) -> ProjectShell {
        let mut base = sample()["projects"][0].clone();
        base["id"] = json!(id);
        base["title"] = json!(title);
        serde_json::from_value(base).expect("the project fits the schema")
    }

    fn tag(id: &str, name: &str) -> TagDefinition {
        TagDefinition {
            id: id.into(),
            name: name.into(),
            color: "#e5484d".into(),
        }
    }

    fn model_with(threads: Vec<ThreadShell>) -> Model {
        let mut model = Model::default();
        model.shown_ms = 1_800_000_000_000;
        model.now_ms = model.shown_ms;
        model.projects = vec![project("p1", "Playground")];
        model.threads = threads;
        model
    }

    /// Ids of the threads a user query matches (sorted), through the same
    /// effective query the sidebar evaluates.
    fn matches(model: &Model, text: &str) -> Vec<String> {
        let mut typed = Model {
            settings: model.settings.clone(),
            projects: model.projects.clone(),
            threads: model.threads.clone(),
            shown_ms: model.shown_ms,
            now_ms: model.now_ms,
            ..Model::default()
        };
        typed.search.removed_defaults = model.search.removed_defaults.clone();
        typed.search.text = text.into();
        let mut ids: Vec<String> = matched_threads(&typed, &Effective::new(&typed))
            .into_iter()
            .map(|t| t.id.as_str().to_owned())
            .collect();
        ids.sort();
        ids
    }

    fn sorted(model: &Model) -> Vec<String> {
        let mut threads = search_matches(model, &Effective::new(model));
        sort_matches(model, &mut threads);
        ids(&threads)
    }

    fn ids(threads: &[&ThreadShell]) -> Vec<String> {
        threads.iter().map(|t| t.id.as_str().to_owned()).collect()
    }

    #[test]
    fn filter_keys_are_offerable() {
        assert!(FILTER_KEYS.len() >= 8);
        for (key, hint) in FILTER_KEYS {
            assert!(key.ends_with(':'));
            assert!(!hint.is_empty());
        }
    }

    #[test]
    fn shell_status_terms_and_aliases() {
        let model = model_with(vec![
            shell("approval", json!({ "pendingSecretRequest": "s" })),
            shell("working", json!({ "status": "running" })),
            shell("failed", json!({ "status": "failed" })),
            shell("interrupted", json!({ "status": "cancelled" })),
            shell(
                "idle",
                json!({ "status": "rolled_back", "lastVisitedAt": "2026-11-13T17:00:00.000Z" }),
            ),
        ]);
        assert_eq!(matches(&model, "status:approval"), ["approval"]);
        assert_eq!(matches(&model, "status:waiting"), ["approval"]);
        assert_eq!(matches(&model, "status:needs-you"), ["approval"]);
        assert_eq!(matches(&model, "status:working"), ["working"]);
        assert_eq!(matches(&model, "status:running"), ["working"]);
        assert_eq!(matches(&model, "status:failed"), ["failed"]);
        assert_eq!(matches(&model, "status:interrupted"), ["interrupted"]);
        assert_eq!(matches(&model, "status:idle"), ["idle"]);
        assert_eq!(matches(&model, "-status:approval").len(), 4);
        assert_eq!(
            matches(&model, "status:working -status:working"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn lifecycle_terms_and_flags_overlap_with_status() {
        let model = model_with(vec![
            shell(
                "completed",
                json!({
                    "status": "completed",
                    "lastVisitedAt": "2026-11-13T15:00:00.000Z",
                    "updatedAt": "2026-11-13T16:10:00.000Z"
                }),
            ),
            shell(
                "settled",
                json!({
                    "status": "completed",
                    "settledAt": "2026-11-13T17:00:00.000Z",
                    "lastVisitedAt": "2026-11-13T17:00:00.000Z"
                }),
            ),
            shell(
                "pinned",
                json!({
                    "status": "rolled_back",
                    "pinnedAt": "2026-11-13T15:00:00.000Z",
                    "lastVisitedAt": "2026-11-13T17:00:00.000Z"
                }),
            ),
            shell(
                "plan",
                json!({
                    "status": "rolled_back",
                    "hasActionableProposedPlan": true,
                    "lastVisitedAt": "2026-11-13T17:00:00.000Z"
                }),
            ),
            shell(
                "snoozed",
                json!({
                    "status": "rolled_back",
                    "snoozedUntil": crate::app::iso_from_millis(1_800_000_000_000 + 60_000),
                    "lastVisitedAt": "2026-11-13T17:00:00.000Z"
                }),
            ),
        ]);
        // completed & settled are both completed; settled is also settled.
        assert_eq!(
            matches(&model, "status:completed"),
            ["completed", "settled"]
        );
        assert_eq!(matches(&model, "status:done"), ["completed", "settled"]);
        assert_eq!(matches(&model, "status:settled"), ["settled"]);
        assert_eq!(matches(&model, "status:closed"), ["settled"]);
        assert_eq!(
            matches(&model, "status:completed status:settled"),
            ["settled"]
        );
        assert_eq!(matches(&model, "is:unread"), ["completed"]);
        assert_eq!(matches(&model, "is:pinned"), ["pinned"]);
        assert_eq!(matches(&model, "is:plan-ready"), ["plan"]);
        assert_eq!(matches(&model, "status:snoozed"), ["snoozed"]);
        assert_eq!(matches(&model, "status:later"), ["snoozed"]);
        assert_eq!(
            matches(&model, "-status:snoozed").contains(&"snoozed".into()),
            false
        );
    }

    #[test]
    fn snooze_is_ignored_for_threads_waiting_on_you() {
        let model = model_with(vec![shell(
            "approval",
            json!({
                "pendingSecretRequest": "s",
                "snoozedUntil": crate::app::iso_from_millis(1_800_000_000_000 + 60_000)
            }),
        )]);
        assert!(matches(&model, "status:snoozed").is_empty());
        assert_eq!(matches(&model, "status:approval"), ["approval"]);
    }

    #[test]
    fn archived_matches_only_when_asked_for() {
        let model = model_with(vec![
            shell("live", json!({})),
            shell(
                "archived",
                json!({ "archivedAt": "2026-11-13T16:10:00.000Z" }),
            ),
        ]);
        // The default query hides archived threads.
        assert_eq!(matches(&model, ""), ["live"]);
        // An explicit status:archived cancels the default -status:archived.
        assert_eq!(matches(&model, "status:archived"), ["archived"]);
        assert_eq!(
            matches(&model, "status:archived status:working"),
            Vec::<String>::new()
        );
        assert_eq!(matches(&model, "-status:archived"), ["live"]);
    }

    #[test]
    fn default_query_can_be_cleared_or_customised() {
        let mut model = model_with(vec![
            shell("live", json!({})),
            shell(
                "archived",
                json!({ "archivedAt": "2026-11-13T16:10:00.000Z" }),
            ),
        ]);
        // Taking the default chip off includes archived.
        model.search.removed_defaults = vec!["-status:archived".into()];
        assert_eq!(matches(&model, ""), ["archived", "live"]);
        model.search.removed_defaults.clear();
        // A server default of "" clears it.
        model.settings = Some(ServerSettings {
            default_thread_query: Some(String::new()),
            ..Default::default()
        });
        assert_eq!(matches(&model, ""), ["archived", "live"]);
        // A custom default filters the normal list and applies on top of queries.
        model.settings = Some(ServerSettings {
            default_thread_query: Some("provider:codex".into()),
            ..Default::default()
        });
        assert_eq!(matches(&model, "").len(), 2);
        model.threads[0].provider_instance_id = "claude".into();
        assert_eq!(matches(&model, ""), ["archived"]);
        // Naming a provider replaces the default's.
        assert_eq!(matches(&model, "provider:claude"), ["live"]);
    }

    #[test]
    fn active_default_chips_are_reported_and_overridden() {
        let mut model = model_with(vec![shell("live", json!({}))]);
        let defaults: Vec<String> = active_default_chips(&model)
            .iter()
            .map(query::chip_token)
            .collect();
        assert_eq!(defaults, ["-status:archived"]);
        let views = chip_views(&model);
        assert!(views[0].is_default);
        assert_eq!(views[0].token, "-status:archived");
        // Explicit status:archived removes the default negative chip.
        model.search.chips = vec![Chip::Status(StatusTerm::Archived)];
        assert!(active_default_chips(&model).is_empty());
        let views = chip_views(&model);
        assert_eq!(views.len(), 1);
        assert!(!views[0].is_default);
        assert_eq!(views[0].token, "status:archived");
    }

    #[test]
    fn tag_terms_match_own_and_project_tags() {
        let mut model = model_with(vec![
            shell("own", json!({ "tagIds": ["t1"] })),
            shell("other", json!({})),
            shell("inherited", json!({ "projectId": "p2" })),
        ]);
        let mut widgets = project("p2", "Widgets");
        widgets.tag_ids = Some(vec!["t2".into()]);
        model.projects = vec![project("p1", "Playground"), widgets];
        model.settings = Some(ServerSettings {
            tags: Some(vec![tag("t1", "bug"), tag("t2", "UI")]),
            ..Default::default()
        });
        assert_eq!(matches(&model, "tag:bug"), ["own"]);
        assert_eq!(matches(&model, "tag:UI"), ["inherited"]);
        assert_eq!(matches(&model, "tag:\"ui\""), ["inherited"]);
        assert_eq!(matches(&model, "-tag:bug"), ["inherited", "other"]);
        assert!(matches(&model, "tag:nope").is_empty());
        assert_eq!(matches(&model, "tag:bug tag:ui"), Vec::<String>::new());
        // OR applies to free text only: two tags are ANDed.
        assert_eq!(matches(&model, "tag:bug OR tag:ui"), Vec::<String>::new());
        // Tags on rows: own vs inherited.
        let own_refs = crate::tags::thread_tag_refs(&model, &model.threads[0]);
        assert_eq!(own_refs.len(), 1);
        assert!(!own_refs[0].inherited);
        let inherited_refs = crate::tags::thread_tag_refs(&model, &model.threads[2]);
        assert_eq!(inherited_refs.len(), 1);
        assert!(inherited_refs[0].inherited);
    }

    #[test]
    fn provider_model_branch_and_project_terms() {
        let mut model = model_with(vec![shell(
            "a",
            json!({
                "providerInstanceId": "codex",
                "branch": "main",
                "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna", "options": [] }
            }),
        )]);
        model.projects = vec![project("p1", "Playground")];
        assert_eq!(matches(&model, "provider:codex"), ["a"]);
        assert_eq!(matches(&model, "provider:CODEX"), ["a"]);
        assert!(matches(&model, "provider:claude").is_empty());
        assert_eq!(matches(&model, "model:gpt-6-luna"), ["a"]);
        assert!(matches(&model, "model:other").is_empty());
        assert_eq!(matches(&model, "branch:main"), ["a"]);
        assert!(matches(&model, "branch:other").is_empty());
        assert_eq!(matches(&model, "project:Playground"), ["a"]);
        assert_eq!(matches(&model, "project:p1"), ["a"]);
        assert!(matches(&model, "-provider:codex").is_empty());
        assert_eq!(matches(&model, "-branch:other"), ["a"]);
    }

    #[test]
    fn age_terms_use_rolling_windows() {
        let now = 1_800_000_000_000i64;
        let iso = crate::app::iso_from_millis;
        let model = model_with(vec![
            shell(
                "fresh",
                json!({
                    "updatedAt": iso(now - 3_600_000),
                    "createdAt": iso(now - 3_600_000)
                }),
            ),
            shell(
                "old",
                json!({
                    "updatedAt": iso(now - 10 * 86_400_000),
                    "createdAt": iso(now - 400 * 86_400_000)
                }),
            ),
        ]);
        assert_eq!(matches(&model, "updated:today"), ["fresh"]);
        assert_eq!(matches(&model, "updated:week"), ["fresh"]);
        assert_eq!(matches(&model, "created:today"), ["fresh"]);
        assert_eq!(matches(&model, "updated:month").len(), 2);
        assert_eq!(matches(&model, "created:year"), ["fresh"]);
        assert_eq!(matches(&model, "-updated:week"), ["old"]);
    }

    #[test]
    fn text_and_or_terms_match_titles_only() {
        let model = model_with(vec![
            shell("fix", json!({ "title": "Fix login bug" })),
            shell("bug", json!({ "title": "Bug in parser" })),
            shell("other", json!({ "title": "Docs" })),
        ]);
        assert_eq!(matches(&model, "fix"), ["fix"]);
        assert_eq!(matches(&model, "fix bug"), ["fix"]);
        assert_eq!(matches(&model, "fix OR bug"), ["bug", "fix"]);
        assert_eq!(matches(&model, "-bug"), ["other"]);
        // A quoted phrase is one free-text token; a quoted whole token with
        // a colon stays free text too.
        assert_eq!(matches(&model, "\"fix login\""), ["fix"]);
        assert_eq!(matches(&model, "\"login fix\""), Vec::<String>::new());
        assert_eq!(matches(&model, "\"Fix login\""), ["fix"]);
    }

    #[test]
    fn bots_and_hidden_projects_need_in_terms() {
        let mut model = model_with(vec![
            shell("plain", json!({})),
            shell("in-bot-project", json!({ "projectId": "pbot" })),
            shell("in-hidden-project", json!({ "projectId": "phidden" })),
        ]);
        let mut bot = project("pbot", "Bot workspace");
        bot.bot_id = Some("b1".into());
        model.projects = vec![
            project("p1", "Playground"),
            bot,
            project("phidden", "Secret"),
        ];
        let mut settings = ServerSettings::default();
        settings.hidden_projects = Some(vec![ProjectId::from("phidden".to_owned())]);
        model.settings = Some(settings);
        assert_eq!(matches(&model, ""), ["plain"]);
        assert_eq!(matches(&model, "in:bots"), ["in-bot-project", "plain"]);
        assert_eq!(matches(&model, "in:hidden"), ["in-hidden-project", "plain"]);
        assert_eq!(
            matches(&model, "in:bots in:hidden"),
            ["in-bot-project", "in-hidden-project", "plain"]
        );
    }

    #[test]
    fn search_sort_orders_flat_results() {
        let iso = crate::app::iso_from_millis;
        let now = 1_800_000_000_000i64;
        let mut model = model_with(vec![
            shell(
                "b-title",
                json!({
                    "title": "beta",
                    "updatedAt": iso(now - 10_000),
                    "status": "rolled_back",
                    "lastVisitedAt": iso(now)
                }),
            ),
            shell(
                "a-title",
                json!({
                    "title": "Alpha",
                    "updatedAt": iso(now - 30_000),
                    "status": "rolled_back",
                    "lastVisitedAt": iso(now)
                }),
            ),
            shell(
                "approval",
                json!({
                    "title": "zeta",
                    "updatedAt": iso(now - 20_000),
                    "pendingSecretRequest": "s"
                }),
            ),
        ]);
        model.sidebar_layout.search_sort = SearchSort::Recent;
        assert_eq!(sorted(&model), ["b-title", "approval", "a-title"]);
        model.sidebar_layout.search_sort = SearchSort::Title;
        assert_eq!(sorted(&model), ["a-title", "b-title", "approval"]);
        model.sidebar_layout.search_sort = SearchSort::Status;
        assert_eq!(sorted(&model)[0], "approval");
        model.sidebar_layout.search_sort = SearchSort::Created;
        assert_eq!(sorted(&model).len(), 3);
    }

    #[test]
    fn tag_names_are_validated_and_counted() {
        let mut model = model_with(vec![
            shell("one", json!({ "tagIds": ["t1", "t2"] })),
            shell("two", json!({ "tagIds": ["t1"] })),
        ]);
        model.projects[0].tag_ids = Some(vec!["t2".into()]);
        model.settings = Some(ServerSettings {
            tags: Some(vec![tag("t1", "bug"), tag("t2", "UI")]),
            ..Default::default()
        });
        assert_eq!(
            crate::tags::tag_problem(&model, None, ""),
            "A tag needs a name."
        );
        assert_eq!(
            crate::tags::tag_problem(&model, None, &"x".repeat(65)),
            "A tag name can have at most 64 characters."
        );
        assert_eq!(
            crate::tags::tag_problem(&model, None, "BUG"),
            "Another tag has this name."
        );
        assert_eq!(crate::tags::tag_problem(&model, Some("t1"), "bug"), "");
        assert_eq!(
            crate::tags::tag_problem(&model, None, "a\"b"),
            "A tag name can't contain that character."
        );
        let settings = crate::tags::tag_settings(&model);
        assert_eq!(settings[0].thread_count, 2);
        assert_eq!(settings[0].project_count, 0);
        assert_eq!(settings[1].thread_count, 1);
        assert_eq!(settings[1].project_count, 1);
        assert_eq!(
            crate::tags::with_tag(Some(&["a".into()]), "b", true),
            ["a", "b"]
        );
        assert_eq!(
            crate::tags::with_tag(Some(&["a".into(), "b".into()]), "a", false),
            ["b"]
        );
        assert_eq!(
            crate::tags::merged_tag_ids(&["a".into(), "b".into()], "a", "b"),
            ["b"]
        );
        assert_eq!(
            crate::tags::next_color(&model),
            crate::tags::DEFAULT_TAG_COLORS[1]
        );
    }

    #[test]
    fn suggestions_offer_tags_keys_recents_and_values() {
        let mut model = model_with(vec![]);
        model.settings = Some(ServerSettings {
            tags: Some(vec![tag("t1", "work"), tag("t2", "wip")]),
            ..Default::default()
        });
        model.search.text = "tag:w".into();
        let list = suggestions(&model);
        assert_eq!(list[0].section, "Tags");
        let tokens: Vec<&str> = list.iter().map(|s| s.token.as_str()).collect();
        assert!(tokens.contains(&"tag:work") && tokens.contains(&"tag:wip"));
        assert_eq!(list[0].color, "#e5484d");

        model.search.text = "-tag:w".into();
        let list = suggestions(&model);
        assert_eq!(list[0].section, "Exclude tags");
        assert_eq!(list[0].token, "-tag:work");
        assert!(list[0].color.is_empty());

        model.search.text = "sta".into();
        assert_eq!(suggestions(&model)[0].token, "status:");

        model.search.text = "status:wait".into();
        let list = suggestions(&model);
        assert_eq!(list[0].token, "status:waiting");
        assert_eq!(list[0].detail, "approval");

        model.search.text.clear();
        model.search.focused = true;
        model.search.recents = vec!["tag:work".into()];
        model.search.saved = vec![crate::model::SavedSearch {
            id: "s1".into(),
            name: "Mine".into(),
            query: "tag:work".into(),
        }];
        let list = suggestions(&model);
        assert_eq!(list[0].section, "Recent searches");
        assert_eq!(list[0].value, "tag:work");
        assert!(
            list.iter()
                .any(|s| s.section == "Saved searches" && s.value == "s1")
        );
        assert!(
            list.iter()
                .any(|s| s.section == "Filter syntax" && s.token == "tag:")
        );
    }

    #[test]
    fn accepting_a_suggestion_turns_a_complete_filter_into_a_chip() {
        let mut model = model_with(vec![]);
        model.search.text = "status:work".into();
        insert_suggestion(&mut model, "status:working");
        assert_eq!(model.search.text, "");
        assert_eq!(model.search.chips, vec![Chip::Status(StatusTerm::Working)]);
        model.search.text = "sta".into();
        insert_suggestion(&mut model, "status:");
        assert_eq!(model.search.text, "status:");
        assert_eq!(model.search.chips.len(), 1);
    }

    #[test]
    fn draft_complete_tokens_become_chips() {
        let mut model = model_with(vec![]);
        model.search.text = "tag:bug fix ".into();
        extract_into_chips(&mut model);
        assert_eq!(model.search.chips, vec![Chip::Tag("bug".into())]);
        // Free text stays in the draft.
        assert_eq!(model.search.text, "fix ");
        assert!(search_active(&model));
    }

    fn with_default(model: &mut Model, query: &str) {
        model.settings = Some(ServerSettings {
            default_thread_query: Some(query.into()),
            tags: Some(vec![tag("t1", "work"), tag("t2", "wip")]),
            ..Default::default()
        });
    }

    #[test]
    fn a_default_or_stays_within_the_default() {
        let mut model = model_with(vec![
            shell("a", json!({ "title": "alpha" })),
            shell("b", json!({ "title": "beta" })),
            shell("c", json!({ "title": "gamma" })),
        ]);
        with_default(&mut model, "alpha OR beta");
        assert_eq!(matches(&model, "gamma"), Vec::<String>::new());
        assert_eq!(matches(&model, ""), ["a", "b"]);
    }

    #[test]
    fn the_users_filter_replaces_the_defaults_and_exclusions_add_up() {
        let mut model = model_with(vec![
            shell("failed", json!({ "status": "failed" })),
            shell("running", json!({ "status": "running" })),
            shell("tagged", json!({ "tagIds": ["t2"] })),
        ]);
        with_default(&mut model, "status:working");
        assert_eq!(matches(&model, "status:failed"), ["failed"]);
        with_default(&mut model, "-tag:wip");
        assert_eq!(matches(&model, "tag:wip"), ["tagged"]);
        with_default(&mut model, "-status:failed -status:working");
        assert_eq!(matches(&model, ""), ["tagged"]);
    }

    #[test]
    fn an_empty_field_offers_the_switcher_only_in_use_and_without_chips() {
        let mut model = model_with(vec![]);
        assert!(suggestions(&model).is_empty());
        model.search.focused = true;
        let keys: Vec<String> = suggestions(&model).into_iter().map(|s| s.token).collect();
        assert_eq!(keys.len(), FILTER_KEYS.len());
        model.search.chips = vec![Chip::Status(StatusTerm::Working)];
        assert!(suggestions(&model).is_empty());
    }

    #[test]
    fn every_status_is_offered() {
        let mut model = model_with(vec![]);
        model.search.text = "status:".into();
        let offered: Vec<String> = suggestions(&model).into_iter().map(|s| s.value).collect();
        let all: Vec<&str> = StatusTerm::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(offered, all);
    }

    #[test]
    fn rewriting_a_draft_says_so() {
        let mut model = model_with(vec![]);
        model.search.text = "fix".into();
        extract_into_chips(&mut model);
        assert_eq!(model.search.text_revision, 0);
        model.search.text = "tag:bug ".into();
        extract_into_chips(&mut model);
        assert_eq!(model.search.text_revision, 1);
    }

    #[test]
    fn plain_words_are_looked_for_in_messages_of_the_filtered_threads() {
        let mut model = model_with(vec![
            shell("one", json!({ "status": "failed", "title": "x" })),
            shell("two", json!({ "title": "y" })),
        ]);
        model.search.text = "needle status:failed ".into();
        extract_into_chips(&mut model);
        assert_eq!(message_query(&model).as_deref(), Some("needle"));
        assert_eq!(
            ids(&matched_threads(&model, &message_scope(&model))),
            ["one"]
        );
        assert!(search_matches(&model, &Effective::new(&model)).is_empty());
    }

    #[test]
    fn recents_are_deduped_and_capped() {
        let mut recents: Vec<String> = Vec::new();
        for i in 0..25 {
            crate::tags::record_recent(&mut recents, &format!("tag:t{i}"));
        }
        assert_eq!(recents.len(), crate::tags::MAX_RECENTS);
        assert_eq!(recents[0], "tag:t24");
        crate::tags::record_recent(&mut recents, "tag:t20");
        assert_eq!(recents[0], "tag:t20");
        assert_eq!(recents.iter().filter(|q| *q == "tag:t20").count(), 1);
    }
}
