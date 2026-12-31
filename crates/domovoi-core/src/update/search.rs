//! `update`: search, saved searches, recents and user tags.

use super::*;
use crate::model::{Connection, PendingTags, SavedSearch};
use crate::query::{self, Chip};
use crate::search;
use crate::tags;
use domovoi_model::typed::command::ThreadTagsSet;
use domovoi_model::typed::{ProjectId, TagDefinition};

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::SetSearch { query } => {
            model.search.text = query;
            model.search.focused = true;
            search::extract_into_chips(model);
            search::settle_any(model);
            search::refresh_messages(model).and(render())
        }
        Event::SetSearchFocus { on } => {
            model.search.focused = on;
            render()
        }
        Event::CommitSearch => {
            let parsed = query::parse(model.search.text.trim());
            if !model.search.text.trim().is_empty() {
                model.search.any |= parsed.any;
                for chip in parsed.chips {
                    query::merge_chip(&mut model.search.chips, chip);
                }
                search::set_text(model, String::new());
            }
            let recent = record_recent(model);
            let refresh = search::refresh_messages(model);
            recent.and(refresh).and(render())
        }
        Event::AcceptSearchSuggestion { token } => {
            search::insert_suggestion(model, &token);
            search::refresh_messages(model).and(render())
        }
        Event::RemoveSearchChip { index } => {
            let index = index as usize;
            let defaults = search::active_default_chips(model);
            if let Some(chip) = defaults.get(index) {
                model.search.removed_defaults.push(query::chip_token(chip));
            } else {
                let at = index - defaults.len();
                if at < model.search.chips.len() {
                    model.search.chips.remove(at);
                }
            }
            search::settle_any(model);
            search::refresh_messages(model).and(render())
        }
        Event::ToggleSearchChipNegated { index } => {
            let index = index as usize;
            let defaults = search::active_default_chips(model).len();
            if index >= defaults {
                let at = index - defaults;
                // A message phrase has no "without".
                if let Some(chip) = model.search.chips.get(at).cloned()
                    && !matches!(chip, Chip::Content(_))
                {
                    let toggled = match chip {
                        Chip::Not(inner) => *inner,
                        other => Chip::Not(Box::new(other)),
                    };
                    model.search.chips.remove(at);
                    query::merge_chip(&mut model.search.chips, toggled);
                }
            }
            search::settle_any(model);
            search::refresh_messages(model).and(render())
        }
        Event::ClearSearch => {
            search::set_text(model, String::new());
            model.search.chips.clear();
            model.search.any = false;
            model.search.removed_defaults.clear();
            model.search.show_all = false;
            search::refresh_messages(model).and(render())
        }
        Event::RestoreSearchDefault => {
            model.search.removed_defaults.clear();
            search::refresh_messages(model).and(render())
        }
        Event::ShowAllSearchResults => {
            model.search.show_all = true;
            render()
        }
        Event::SetSearchSort { sort } => {
            let Some(sort) = crate::sidebar::SearchSort::parse(&sort) else {
                return Command::done();
            };
            model.sidebar_layout.search_sort = sort;
            navigation::save_sidebar_layout(model).and(render())
        }
        Event::SaveSearch { name } => {
            let query_text = search::current_query_text(model);
            if query_text.is_empty() {
                return render();
            }
            let base_name = if name.trim().is_empty() {
                query_text
                    .chars()
                    .take(40)
                    .collect::<String>()
                    .trim()
                    .to_owned()
            } else {
                name.trim().to_owned()
            };
            if base_name.is_empty() {
                return render();
            }
            let name = tags::free_saved_name(&model.search.saved, &base_name);
            model.search.saved.push(SavedSearch {
                id: uuid(),
                name,
                query: query_text,
            });
            save_saved(model).and(render())
        }
        Event::RunSavedSearch { id } => {
            let Some(saved) = model.search.saved.iter().find(|saved| saved.id == id) else {
                return render();
            };
            let query = saved.query.clone();
            run_query(model, &query)
        }
        Event::RunRecentSearch { query } => run_query(model, &query),
        Event::DeleteSavedSearch { id } => {
            model.search.saved.retain(|saved| saved.id != id);
            save_saved(model).and(render())
        }
        Event::DeleteRecentSearch { query } => {
            model.search.recents.retain(|recent| *recent != query);
            save_recents(model).and(render())
        }
        Event::ClearRecentSearches => {
            model.search.recents.clear();
            save_recents(model).and(render())
        }
        Event::SavedSearchesLoaded { value } => {
            model.search.saved = tags::parse_saved(value.as_deref());
            render()
        }
        Event::RecentsLoaded { value } => {
            model.search.recents = tags::parse_recents(value.as_deref());
            render()
        }
        Event::CreateTag {
            name,
            color,
            thread_id,
            project_id,
        } => create_tag(model, name, color, thread_id, project_id),
        Event::UpdateTag { id, name, color } => update_tag(model, id, name, color),
        Event::DeleteTag { id } => delete_tag(model, &id),
        Event::MergeTags { from, to } => merge_tags(model, from, to),
        Event::SetThreadTag {
            thread_id,
            tag_id,
            on,
        } => set_thread_tag(model, thread_id, tag_id, on),
        Event::SetProjectTag {
            project_id,
            tag_id,
            on,
        } => set_project_tag(model, project_id, tag_id, on),
        Event::SetTagPalette { colors } => {
            let colors: Vec<String> = colors
                .iter()
                .filter(|color| tags::valid_color(color))
                .map(|color| tags::normalize_color(color))
                .collect();
            let patch =
                requests::server_update_settings(SettingsPatch::TagColors { colors: &colors });
            settings_change(model, patch, |model| {
                model.settings.get_or_insert_default().tag_colors = Some(colors);
            })
        }
        Event::SetDefaultThreadQuery { query } => {
            let query = query.trim().to_owned();
            if query::parse(&query)
                .chips
                .iter()
                .any(|chip| matches!(chip, Chip::Content(_)))
            {
                model.toast("error", "A default query can't search messages (content:).");
                return render();
            }
            let patch = requests::server_update_settings(SettingsPatch::DefaultThreadQuery {
                query: &query,
            });
            let cmd = settings_change(model, patch, |model| {
                model.settings.get_or_insert_default().default_thread_query = Some(query);
            });
            let refresh = search::refresh_messages(model);
            cmd.and(refresh)
        }
        _ => Command::done(),
    }
}

/// Makes `text` (a saved or recent query) the search, replacing what is there.
fn run_query(model: &mut Model, text: &str) -> Cmd {
    let parsed = query::parse(text);
    model.search.chips = parsed.chips;
    model.search.any = parsed.any;
    model.search.show_all = false;
    search::set_text(model, String::new());
    let recent = record_recent(model);
    let refresh = search::refresh_messages(model);
    recent.and(refresh).and(render())
}

fn record_recent(model: &mut Model) -> Cmd {
    let text = search::current_query_text(model);
    if text.is_empty() {
        return Command::done();
    }
    let before = model.search.recents.clone();
    tags::record_recent(&mut model.search.recents, &text);
    if model.search.recents == before {
        Command::done()
    } else {
        save_recents(model)
    }
}

fn save_saved(model: &Model) -> Cmd {
    crate::environments::store(crate::store::StoreOperation::Save {
        key: tags::KEY_SAVED_SEARCHES.into(),
        value: tags::encode_saved(&model.search.saved),
    })
}

fn save_recents(model: &Model) -> Cmd {
    crate::environments::store(crate::store::StoreOperation::Save {
        key: tags::KEY_RECENT_SEARCHES.into(),
        value: tags::encode_recents(&model.search.recents),
    })
}

/// Saves the definitions, with the default query when a tag it names changed.
fn save_tags(model: &mut Model, defs: Vec<TagDefinition>, default: Option<String>) -> Cmd {
    let patch = requests::server_update_settings(match &default {
        Some(query) => SettingsPatch::TagsAndDefaultQuery { defs: &defs, query },
        None => SettingsPatch::Tags { defs: &defs },
    });
    settings_change(model, patch, |model| {
        let settings = model.settings.get_or_insert_default();
        settings.tags = Some(defs);
        if let Some(query) = default {
            settings.default_thread_query = Some(query);
        }
    })
}

/// Follows a tag renamed (or gone, `new` `None`) through the queries that name
/// it: the live chips and, for a rename, what this device saved. Returns the
/// default query when it changed.
fn retag_queries(model: &mut Model, old: &str, new: Option<&str>) -> (Option<String>, Cmd) {
    model.search.chips = tags::rewrite_chips(&model.search.chips, old, new);
    let default = tags::rewrite_query(&tags::effective_default_query(model), old, new);
    let mut cmd = Command::done();
    // A saved search of a deleted tag stays, and says there is no such tag.
    if new.is_some() {
        let mut saved_changed = false;
        for saved in &mut model.search.saved {
            if let Some(query) = tags::rewrite_query(&saved.query, old, new) {
                saved.query = query;
                saved_changed = true;
            }
        }
        if saved_changed {
            cmd = cmd.and(save_saved(model));
        }
        let mut recents_changed = false;
        for recent in &mut model.search.recents {
            if let Some(query) = tags::rewrite_query(recent, old, new) {
                *recent = query;
                recents_changed = true;
            }
        }
        if recents_changed {
            cmd = cmd.and(save_recents(model));
        }
    }
    (default, cmd)
}

fn create_tag(
    model: &mut Model,
    name: String,
    color: String,
    thread_id: Option<String>,
    project_id: Option<String>,
) -> Cmd {
    let problem = tags::tag_problem(model, None, &name);
    if !problem.is_empty() {
        model.toast("error", problem);
        return render();
    }
    let color = if tags::valid_color(&color) {
        tags::normalize_color(&color)
    } else {
        tags::next_color(model)
    };
    let id = tags::new_tag_id();
    let mut defs = tags::definitions(model).to_vec();
    defs.push(TagDefinition {
        id: id.clone(),
        name: name.trim().to_owned(),
        color,
    });
    let mut cmd = save_tags(model, defs, None);
    // Not saved (offline): there is no tag to put on anything.
    if tags::definition(model, &id).is_none() {
        return cmd;
    }
    if let Some(thread_id) = thread_id {
        cmd = cmd.and(set_thread_tag(model, thread_id, id.clone(), true));
    }
    if let Some(project_id) = project_id {
        cmd = cmd.and(set_project_tag(model, project_id, id, true));
    }
    cmd
}

/// Whether settings can change now; says so when not.
fn connected(model: &mut Model) -> bool {
    let connected = model.connection == Connection::Connected;
    if !connected {
        model.toast(
            "error",
            "Not connected to the server, so nothing was changed.",
        );
    }
    connected
}

fn update_tag(model: &mut Model, id: String, name: String, color: String) -> Cmd {
    let Some(existing) = tags::definition(model, &id).cloned() else {
        return render();
    };
    let problem = tags::tag_problem(model, Some(&id), &name);
    if !problem.is_empty() {
        model.toast("error", problem);
        return render();
    }
    if !connected(model) {
        return render();
    }
    let name = name.trim().to_owned();
    let color = if tags::valid_color(&color) {
        tags::normalize_color(&color)
    } else {
        existing.color.clone()
    };
    let (default, queries) = if name == existing.name {
        (None, Command::done())
    } else {
        retag_queries(model, &existing.name, Some(&name))
    };
    let defs: Vec<TagDefinition> = tags::definitions(model)
        .iter()
        .map(|definition| {
            if definition.id == id {
                TagDefinition {
                    id: id.clone(),
                    name: name.clone(),
                    color: color.clone(),
                }
            } else {
                definition.clone()
            }
        })
        .collect();
    queries.and(save_tags(model, defs, default))
}

fn delete_tag(model: &mut Model, id: &str) -> Cmd {
    let Some(existing) = tags::definition(model, id).cloned() else {
        return render();
    };
    if !connected(model) {
        return render();
    }
    let (default, queries) = retag_queries(model, &existing.name, None);
    let defs: Vec<TagDefinition> = tags::definitions(model)
        .iter()
        .filter(|definition| definition.id != id)
        .cloned()
        .collect();
    queries.and(save_tags(model, defs, default))
}

fn merge_tags(model: &mut Model, from: String, to: String) -> Cmd {
    let (Some(source), Some(target)) = (
        tags::definition(model, &from).cloned(),
        tags::definition(model, &to).cloned(),
    ) else {
        return render();
    };
    if from == to || !connected(model) {
        return render();
    }
    // Deleting the source with archived threads unseen would lose their tag.
    if !model.archived_loaded {
        model.toast(
            "error",
            "Still loading archived threads; merge again in a moment.",
        );
        return call(
            model,
            requests::orchestration_get_archived_shell_snapshot(),
            Route::Archived,
        )
        .and(render());
    }
    let holds = |ids: &Option<Vec<String>>| {
        ids.as_deref()
            .is_some_and(|ids| ids.iter().any(|id| id == &from))
    };
    let threads: Vec<(String, Vec<String>)> = model
        .threads
        .iter()
        .chain(model.archived.iter())
        .filter(|thread| holds(&thread.tag_ids))
        .map(|thread| {
            (
                thread.id.as_str().to_owned(),
                tags::merged_tag_ids(thread.tag_ids.as_deref().unwrap_or(&[]), &from, &to),
            )
        })
        .collect();
    let projects: Vec<(String, Vec<String>)> = model
        .projects
        .iter()
        .filter(|project| holds(&project.tag_ids))
        .map(|project| {
            (
                project.id.as_str().to_owned(),
                tags::merged_tag_ids(project.tag_ids.as_deref().unwrap_or(&[]), &from, &to),
            )
        })
        .collect();
    let mut cmd = Command::done();
    for (thread_id, tag_ids) in threads {
        cmd = cmd.and(assign_thread_tags(model, thread_id, tag_ids, "Merge tags"));
    }
    for (project_id, tag_ids) in projects {
        cmd = cmd.and(assign_project_tags(
            model,
            project_id,
            tag_ids,
            "Merge tags",
        ));
    }
    let (default, queries) = retag_queries(model, &source.name, Some(&target.name));
    let defs: Vec<TagDefinition> = tags::definitions(model)
        .iter()
        .filter(|definition| definition.id != from)
        .cloned()
        .collect();
    cmd.and(queries).and(save_tags(model, defs, default))
}

/// The ids `key` will hold once what is under way arrives.
fn expected_tags(model: &Model, key: &str, held: Option<&[String]>) -> Option<Vec<String>> {
    match model.pending_tags.get(key) {
        Some(pending) => Some(pending.tag_ids.clone()),
        None => held.map(<[String]>::to_vec),
    }
}

/// Shows `tag_ids` at once and remembers what to restore if refused.
fn expect_tags(
    model: &mut Model,
    key: String,
    held: Option<Vec<String>>,
    request: String,
    tag_ids: Vec<String>,
) {
    let previous = match model.pending_tags.get(&key) {
        Some(pending) => pending.previous.clone(),
        None => held,
    };
    tags::show_tags(model, &key, Some(tag_ids.clone()));
    model.pending_tags.insert(
        key,
        PendingTags {
            request,
            tag_ids,
            previous,
        },
    );
}

fn assign_thread_tags(
    model: &mut Model,
    thread_id: String,
    tag_ids: Vec<String>,
    label: &str,
) -> Cmd {
    let held = model
        .thread_shell(&thread_id)
        .and_then(|thread| thread.tag_ids.clone());
    let request = command_id();
    expect_tags(
        model,
        thread_id.clone(),
        held,
        request.as_str().to_owned(),
        tag_ids.clone(),
    );
    let command = ThreadTagsSet {
        command_id: request,
        thread_id: thread_id.into(),
        tag_ids,
    };
    dispatch(model, command, label).and(render())
}

fn assign_project_tags(
    model: &mut Model,
    project_id: String,
    tag_ids: Vec<String>,
    label: &str,
) -> Cmd {
    if !connected(model) {
        return render();
    }
    let held = model
        .project(&project_id)
        .and_then(|project| project.tag_ids.clone());
    let request = uuid();
    expect_tags(
        model,
        format!("project:{project_id}"),
        held,
        request.clone(),
        tag_ids.clone(),
    );
    let project: ProjectId = project_id.clone().into();
    call(
        model,
        requests::projects_mutate(
            &request,
            ProjectChange::SetTags {
                project: &project,
                tag_ids: &tag_ids,
            },
        ),
        Route::ProjectTags {
            label: label.to_owned(),
            request,
        },
    )
    .and(render())
}

fn set_thread_tag(model: &mut Model, thread_id: String, tag_id: String, on: bool) -> Cmd {
    if tags::definition(model, &tag_id).is_none() {
        return Command::done();
    }
    let Some(thread) = model.thread_shell(thread_id.as_str()) else {
        return render();
    };
    let held = expected_tags(model, &thread_id, thread.tag_ids.as_deref());
    let next = tags::with_tag(held.as_deref(), &tag_id, on);
    if next.as_slice() == held.as_deref().unwrap_or(&[]) {
        return Command::done();
    }
    let label = if on { "Tag thread" } else { "Untag thread" };
    assign_thread_tags(model, thread_id, next, label)
}

fn set_project_tag(model: &mut Model, project_id: String, tag_id: String, on: bool) -> Cmd {
    if tags::definition(model, &tag_id).is_none() {
        return Command::done();
    }
    let Some(project) = model.project(&project_id) else {
        return render();
    };
    let key = format!("project:{project_id}");
    let held = expected_tags(model, &key, project.tag_ids.as_deref());
    let next = tags::with_tag(held.as_deref(), &tag_id, on);
    if next.as_slice() == held.as_deref().unwrap_or(&[]) {
        return Command::done();
    }
    let label = if on { "Tag project" } else { "Untag project" };
    assign_project_tags(model, project_id, next, label)
}
