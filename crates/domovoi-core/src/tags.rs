//! User tags: definitions live in server settings, assignments on threads and
//! projects. Threads inherit their project's tags in search.

use crate::model::{Model, SavedSearch};
use crate::view::{TagRefView, TagSettingView};
use domovoi_model::typed::{ProjectShell, TagDefinition, ThreadShell};

/// Device-store keys for saved searches and recents (not `cache:` keys: those
/// may be purged).
pub const KEY_SAVED_SEARCHES: &str = "savedSearches";
pub const KEY_RECENT_SEARCHES: &str = "recentSearches";

/// Recents kept: newest first, deduplicated.
pub const MAX_RECENTS: usize = 20;

/// The default query when the server setting is unset.
pub const DEFAULT_QUERY: &str = "-status:archived";

pub const MAX_TAG_NAME: usize = 64;

/// Palette suggestions when the server does not set `tagColors`.
pub const DEFAULT_TAG_COLORS: [&str; 12] = [
    "#e5484d", "#f78c2e", "#f2c91b", "#46a758", "#3a84f5", "#a45dd8", "#8e8e93", "#e93d82",
    "#12a594", "#0090ff", "#f5a623", "#8e4ec6",
];

/// The tag definitions in server settings (`[]` when none).
pub fn definitions(model: &Model) -> &[TagDefinition] {
    model
        .settings
        .as_ref()
        .and_then(|settings| settings.tags.as_deref())
        .unwrap_or(&[])
}

pub fn definition<'a>(model: &'a Model, id: &str) -> Option<&'a TagDefinition> {
    definitions(model)
        .iter()
        .find(|definition| definition.id == id)
}

/// The definition a tag name names (case-folded, trimmed).
pub fn tag_by_name<'a>(model: &'a Model, name: &str) -> Option<&'a TagDefinition> {
    let folded = crate::query::fold(name.trim());
    definitions(model)
        .iter()
        .find(|definition| crate::query::fold(definition.name.trim()) == folded)
}

/// `#rrggbb`.
pub fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn normalize_color(color: &str) -> String {
    color.trim().to_ascii_lowercase()
}

/// The palette suggestions: the server's valid `tagColors`, else the defaults.
pub fn palette(model: &Model) -> Vec<String> {
    let given: Vec<String> = model
        .settings
        .as_ref()
        .and_then(|settings| settings.tag_colors.as_deref())
        .unwrap_or(&[])
        .iter()
        .filter(|color| valid_color(color))
        .map(|color| normalize_color(color))
        .collect();
    if given.is_empty() {
        DEFAULT_TAG_COLORS.iter().map(|c| (*c).to_owned()).collect()
    } else {
        given
    }
}

/// The first palette colour no tag uses, or the palette's first.
pub fn next_color(model: &Model) -> String {
    let palette = palette(model);
    let used: Vec<String> = definitions(model)
        .iter()
        .map(|d| normalize_color(&d.color))
        .collect();
    palette
        .iter()
        .find(|color| !used.contains(color))
        .cloned()
        .or_else(|| palette.first().cloned())
        .unwrap_or_else(|| DEFAULT_TAG_COLORS[0].to_owned())
}

/// Why `name` cannot be a tag name ("" when it can). `editing` is the tag
/// being renamed, so keeping its own name (or recasing it) is allowed.
pub fn tag_problem(model: &Model, editing: Option<&str>, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return "A tag needs a name.".into();
    }
    if name.chars().count() > MAX_TAG_NAME {
        return format!("A tag name can have at most {MAX_TAG_NAME} characters.");
    }
    if name.chars().any(|c| c.is_control() || c == '"') {
        return "A tag name can't contain that character.".into();
    }
    let folded = crate::query::fold(name);
    if definitions(model).iter().any(|definition| {
        Some(definition.id.as_str()) != editing
            && crate::query::fold(definition.name.trim()) == folded
    }) {
        return "Another tag has this name.".into();
    }
    String::new()
}

pub fn new_tag_id() -> String {
    crate::update::uuid()
}

/// The tag ids of a project (`[]` when unknown or none).
pub fn project_tag_ids<'a>(model: &'a Model, project_id: &str) -> &'a [String] {
    model
        .projects
        .iter()
        .find(|project| project.id.as_str() == project_id)
        .and_then(|project| project.tag_ids.as_deref())
        .unwrap_or(&[])
}

/// A project's own tags, in definition order.
pub fn project_tag_refs(model: &Model, project: &ProjectShell) -> Vec<TagRefView> {
    let ids = project.tag_ids.as_deref().unwrap_or(&[]);
    definitions(model)
        .iter()
        .filter(|definition| ids.iter().any(|id| id == &definition.id))
        .map(|definition| TagRefView {
            id: definition.id.clone(),
            name: definition.name.clone(),
            color: definition.color.clone(),
            inherited: false,
            detail: String::new(),
        })
        .collect()
}

/// A thread's tags: its own, plus its project's marked inherited (in
/// definition order; a tag both hold shows as own).
pub fn thread_tag_refs(model: &Model, thread: &ThreadShell) -> Vec<TagRefView> {
    let own = thread.tag_ids.as_deref().unwrap_or(&[]);
    let inherited = project_tag_ids(model, thread.project_id.as_str());
    definitions(model)
        .iter()
        .filter_map(|definition| {
            let is_own = own.iter().any(|id| id == &definition.id);
            let is_inherited = !is_own && inherited.iter().any(|id| id == &definition.id);
            (is_own || is_inherited).then(|| TagRefView {
                id: definition.id.clone(),
                name: definition.name.clone(),
                color: definition.color.clone(),
                inherited: is_inherited,
                detail: if is_inherited {
                    "From the project".into()
                } else {
                    String::new()
                },
            })
        })
        .collect()
}

/// Every definition, for pickers.
pub fn all_tag_refs(model: &Model) -> Vec<TagRefView> {
    definitions(model)
        .iter()
        .map(|definition| TagRefView {
            id: definition.id.clone(),
            name: definition.name.clone(),
            color: definition.color.clone(),
            inherited: false,
            detail: String::new(),
        })
        .collect()
}

/// Definitions with how many threads and projects hold each (own assignments).
pub fn tag_settings(model: &Model) -> Vec<TagSettingView> {
    let live = model
        .threads
        .iter()
        .chain(model.archived.iter())
        .filter(|thread| thread.deleted_at.is_none());
    definitions(model)
        .iter()
        .map(|definition| {
            let thread_count = live
                .clone()
                .filter(|thread| {
                    thread
                        .tag_ids
                        .as_deref()
                        .is_some_and(|ids| ids.iter().any(|id| id == &definition.id))
                })
                .count();
            let project_count = model
                .projects
                .iter()
                .filter(|project| {
                    project
                        .tag_ids
                        .as_deref()
                        .is_some_and(|ids| ids.iter().any(|id| id == &definition.id))
                })
                .count();
            TagSettingView {
                id: definition.id.clone(),
                name: definition.name.clone(),
                color: definition.color.clone(),
                thread_count: u32::try_from(thread_count).unwrap_or(u32::MAX),
                project_count: u32::try_from(project_count).unwrap_or(u32::MAX),
            }
        })
        .collect()
}

/// The effective default query text: the server setting (`None` →
/// `-status:archived`, `Some("")` → cleared).
pub fn effective_default_query(model: &Model) -> String {
    model
        .settings
        .as_ref()
        .and_then(|settings| settings.default_thread_query.clone())
        .unwrap_or_else(|| DEFAULT_QUERY.to_owned())
}

/// The server refused `request`: what was held before comes back.
pub fn refused(model: &mut Model, request: &str) {
    let Some(key) = model
        .pending_tags
        .iter()
        .find(|(_, pending)| pending.request == request)
        .map(|(key, _)| key.clone())
    else {
        return;
    };
    if let Some(pending) = model.pending_tags.remove(&key) {
        show_tags(model, &key, pending.previous);
    }
}

/// Puts `tag_ids` on the held shell that `key` (a thread id or `project:<id>`) names.
pub fn show_tags(model: &mut Model, key: &str, tag_ids: Option<Vec<String>>) {
    let tag_ids = tag_ids.filter(|ids| !ids.is_empty());
    if let Some(id) = key.strip_prefix("project:") {
        if let Some(project) = model.projects.iter_mut().find(|p| p.id.as_str() == id) {
            project.tag_ids = tag_ids;
        }
    } else if let Some(thread) = model
        .threads
        .iter_mut()
        .chain(model.archived.iter_mut())
        .find(|thread| thread.id.as_str() == key)
    {
        thread.tag_ids = tag_ids;
    }
}

/// `query` with every `tag:old` chip renamed to `new`, or dropped when `new`
/// is `None`. `None` when the query does not name the tag.
pub fn rewrite_query(query: &str, old: &str, new: Option<&str>) -> Option<String> {
    use crate::query;
    let mut parsed = query::parse(query);
    let held = parsed.chips.clone();
    parsed.chips = rewrite_chips(&held, old, new);
    (parsed.chips != held).then(|| query::format(&parsed))
}

/// [`rewrite_query`] over chips.
pub fn rewrite_chips(
    chips: &[crate::query::Chip],
    old: &str,
    new: Option<&str>,
) -> Vec<crate::query::Chip> {
    use crate::query::{self, Chip};
    let old = query::fold(old.trim());
    let mut out = Vec::with_capacity(chips.len());
    for chip in chips {
        match query::inner(chip) {
            Chip::Tag(name) if query::fold(name.trim()) == old => {
                if let Some(new) = new {
                    let renamed = Chip::Tag(new.to_owned());
                    query::merge_chip(
                        &mut out,
                        if query::is_excluded(chip) {
                            Chip::Not(Box::new(renamed))
                        } else {
                            renamed
                        },
                    );
                }
            }
            _ => out.push(chip.clone()),
        }
    }
    out
}

/// `ids` with `tag_id` added or removed, preserving order.
pub fn with_tag(ids: Option<&[String]>, tag_id: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = ids.unwrap_or(&[]).to_vec();
    if on {
        if !out.iter().any(|id| id == tag_id) {
            out.push(tag_id.to_owned());
        }
    } else {
        out.retain(|id| id != tag_id);
    }
    out
}

/// `ids` with `from` replaced by `to`, deduplicated in order.
pub fn merged_tag_ids(ids: &[String], from: &str, to: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        let id = if id == from { to } else { id.as_str() };
        if !out.iter().any(|held| held == id) {
            out.push(id.to_owned());
        }
    }
    out
}

/// Saved searches from the device store (`None` or bad JSON → empty).
pub fn parse_saved(value: Option<&str>) -> Vec<SavedSearch> {
    value
        .and_then(|text| serde_json::from_str::<Vec<SavedSearch>>(text).ok())
        .unwrap_or_default()
}

pub fn encode_saved(saved: &[SavedSearch]) -> String {
    serde_json::to_string(saved).expect("plain data serializes")
}

/// Recents from the device store (`None` or bad JSON → empty).
pub fn parse_recents(value: Option<&str>) -> Vec<String> {
    value
        .and_then(|text| serde_json::from_str::<Vec<String>>(text).ok())
        .unwrap_or_default()
}

pub fn encode_recents(recents: &[String]) -> String {
    serde_json::to_string(recents).expect("plain data serializes")
}

/// Records `query` as the newest recent search: deduplicated, capped.
pub fn record_recent(recents: &mut Vec<String>, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        return;
    }
    recents.retain(|held| held != query);
    recents.insert(0, query.to_owned());
    recents.truncate(MAX_RECENTS);
}

/// A saved name that is free in `saved`: `name`, else `name (2)`, `name (3)`…
pub fn free_saved_name(saved: &[SavedSearch], name: &str) -> String {
    let name = name.trim();
    if !saved.iter().any(|entry| entry.name == name) {
        return name.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name} ({n})");
        if !saved.iter().any(|entry| entry.name == candidate) {
            return candidate;
        }
        n += 1;
    }
}
