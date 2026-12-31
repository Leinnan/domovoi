//! The composer and its menus.

use super::*;

pub(crate) fn runtime_modes() -> Vec<ChoiceView> {
    [
        ("approval-required", "Ask for approval"),
        ("auto-accept-edits", "Auto-accept edits"),
        ("full-access", "Full access"),
    ]
    .into_iter()
    .map(|(value, label)| ChoiceView {
        value: value.into(),
        label: label.into(),
    })
    .collect()
}

/// The most commands the `/` list shows.
pub(super) const SLASH_LIMIT: usize = 8;

/// The commands matching a draft that is `/` and one word, the app's own
/// first and then the provider's (its `/clear` is the app's): names starting
/// with the word first, then ones containing it.
pub(super) fn slash_commands(
    model: &Model,
    instance_id: &str,
    draft: &str,
) -> Vec<SlashCommandView> {
    let Some(query) = draft
        .strip_prefix('/')
        .filter(|q| !q.contains(char::is_whitespace))
    else {
        return vec![];
    };
    let query = query.to_lowercase();
    let provider = model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance_id);
    let in_thread = model.selected_thread.is_some();
    let plan_mode = provider.is_none_or(|p| p.show_interaction_mode_toggle != Some(false));
    let builtins = crate::update::BUILTIN_COMMANDS
        .iter()
        .filter(|(name, _, _)| match *name {
            "fork" | "clear" => in_thread,
            "side" | "btw" => model
                .selected_thread
                .as_deref()
                .is_some_and(|tid| can_ask_side_chat(model, tid)),
            "plan" => plan_mode,
            _ => true,
        })
        .map(|(name, hint, description)| SlashCommandView {
            name: (*name).into(),
            description: (*description).into(),
            kind: "builtin".into(),
            hint: (*hint).into(),
        });
    let has_open_code_compact = instance_id == "opencode" && crate::opencode::can_inspect(model);
    let open_code_compact = has_open_code_compact.then(|| SlashCommandView {
        name: "compact".into(),
        description: "Compact this conversation's context".into(),
        kind: "command".into(),
        hint: String::new(),
    });
    let taken = |name: &str| {
        (name == "compact" && has_open_code_compact)
            || crate::update::BUILTIN_COMMANDS
                .iter()
                .any(|(n, _, _)| *n == name)
    };
    let provided = provider
        .and_then(|p| p.slash_commands.as_ref())
        .into_iter()
        .flatten()
        .filter(|c| !taken(c.name.trim_start_matches('/')))
        .map(|c| SlashCommandView {
            name: c.name.trim_start_matches('/').to_owned(),
            description: c.description.clone().unwrap_or_default(),
            kind: "command".into(),
            hint: c.input.as_ref().map(|i| i.hint.clone()).unwrap_or_default(),
        });
    let all: Vec<SlashCommandView> = builtins.chain(provided).chain(open_code_compact).collect();
    if all.iter().any(|c| c.name.to_lowercase() == query) {
        return vec![]; // typed in full
    }
    let (mut starts, contains): (Vec<_>, Vec<_>) = all
        .into_iter()
        .filter(|c| c.name.to_lowercase().contains(&query))
        .partition(|c| c.name.to_lowercase().starts_with(&query));
    starts.extend(contains);
    starts.truncate(SLASH_LIMIT);
    starts
}

/// The provider's skills matching a `$word` being typed at the draft's end
/// (the ones a user may invoke and that are on).
pub(super) fn skills(model: &Model, instance_id: &str, draft: &str) -> Vec<SlashCommandView> {
    let Some((_, query)) = crate::update::skill_query(draft) else {
        return vec![];
    };
    let query = query.to_lowercase();
    let provider = model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance_id);
    let all: Vec<SlashCommandView> = provider
        .and_then(|p| p.skills.as_ref())
        .into_iter()
        .flatten()
        .filter(|s| s.enabled && s.user_invocable != Some(false))
        .filter(|s| {
            query.is_empty()
                || s.name.to_lowercase().contains(&query)
                || s.display_name
                    .as_deref()
                    .is_some_and(|d| d.to_lowercase().contains(&query))
        })
        .map(|s| SlashCommandView {
            name: s.name.clone(),
            description: s
                .short_description
                .clone()
                .or_else(|| s.description.clone())
                .unwrap_or_default(),
            kind: "skill".into(),
            hint: s.scope.clone().unwrap_or_default(),
        })
        .collect();
    if all.iter().any(|s| s.name.to_lowercase() == query) {
        return vec![]; // typed in full
    }
    let (mut starts, contains): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|s| s.name.to_lowercase().starts_with(&query));
    starts.extend(contains);
    starts.truncate(SLASH_LIMIT);
    starts
}

/// How well a model matches a picker search, lower being better, or `None`
/// when it doesn't: every word of the query has to be in the model's name,
/// slug or provider. The name matching the whole query ranks first (exactly,
/// at its start, at a word's start, anywhere), then by how well each word
/// matches the name.
pub(crate) fn model_match_score(
    query: &str,
    name: &str,
    slug: &str,
    provider: &str,
) -> Option<u32> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let name = name.to_lowercase();
    let haystack = format!(
        "{name}\n{}\n{}",
        slug.to_lowercase(),
        provider.to_lowercase()
    );
    let words: Vec<&str> = query.split_whitespace().collect();
    if !words.iter().all(|w| haystack.contains(w)) {
        return None;
    }
    let in_name = |q: &str| -> u32 {
        if name == q {
            0
        } else if name.starts_with(q) {
            1
        } else if name
            .split(|c: char| !c.is_alphanumeric() && c != '.')
            .any(|w| w.starts_with(q))
        {
            2
        } else if name.contains(q) {
            3
        } else {
            4
        }
    };
    if name.contains(&query) {
        return Some(in_name(&query));
    }
    Some(4 + words.iter().map(|w| in_name(w)).sum::<u32>())
}

/// The upstream provider of an OpenCode or Pi model (`openrouter` in
/// `openrouter/anthropic/claude`), empty for other providers.
pub(crate) fn upstream_provider(driver: &str, slug: &str) -> String {
    if !matches!(driver, "opencode" | "pi") {
        return String::new();
    }
    slug.split_once('/')
        .map(|(p, _)| p.to_owned())
        .unwrap_or_default()
}

/// The model picker: favorites first, then the other models by section (a
/// provider, or a provider on a model service), searched by `model_query`;
/// and how many models it can show.
pub(crate) fn model_picker(
    model: &Model,
    selected: Option<&ModelOption>,
) -> (Vec<ModelRowView>, Vec<ModelGroupView>, u32) {
    let query = model.composer.model_query.trim();
    let catalog = crate::model_prefs::catalog(model);
    // The selected model's row, also when it was selected by an alias. Resolve
    // the alias once instead of searching the provider for every row.
    let selected_slug = selected.and_then(|s| {
        model
            .providers
            .iter()
            .find(|p| p.instance_id.as_str() == s.instance_id)
            .and_then(|p| p.model_named(&s.model))
            .map(|record| record.slug.as_str())
    });
    let is_selected = |o: &ModelOption| {
        selected.is_some_and(|s| {
            s.instance_id == o.instance_id
                && s.model_service_id == o.model_service_id
                && s.model_service_revision == o.model_service_revision
                && (s.model == o.model || selected_slug == Some(o.model.as_str()))
        })
    };
    let chosen = |mut row: ModelRowView| {
        row.chosen = is_selected(&row.option);
        row
    };
    // Keeps the rows matching the search, best first (ties keep their order).
    let search = |list: Vec<(ModelRowView, &str)>| -> Vec<ModelRowView> {
        let mut scored: Vec<(u32, ModelRowView)> = list
            .into_iter()
            .filter_map(|(r, title)| {
                model_match_score(query, &r.name, &r.option.model, title).map(|n| (n, r))
            })
            .collect();
        scored.sort_by_key(|(n, _)| *n);
        scored.into_iter().map(|(_, r)| r).collect()
    };

    let count = catalog
        .groups
        .iter()
        .flat_map(|g| &g.models)
        .filter(|e| !e.hidden)
        .count() as u32;
    let favorite_models = search(
        catalog
            .favorites
            .iter()
            .map(|&(g, m)| {
                let group = &catalog.groups[g];
                (
                    chosen(group.favorite_row(&group.models[m])),
                    group.title.as_str(),
                )
            })
            .collect(),
    );

    let mut groups: Vec<ModelGroupView> = Vec::new();
    for group in &catalog.groups {
        let mine = || group.models.iter().filter(|e| !e.favorite);
        let hidden_count = mine().filter(|e| e.hidden).count() as u32;
        let models: Vec<ModelRowView> = if query.is_empty() {
            mine()
                .filter(|e| {
                    !e.hidden || model.composer.show_hidden_models || is_selected(&e.option)
                })
                .map(|e| chosen(e.row()))
                .collect()
        } else {
            search(
                mine()
                    .map(|e| (chosen(e.row()), group.title.as_str()))
                    .collect(),
            )
        };
        // A provider that lists no models (signed out) still shows, with why.
        let says_why = query.is_empty() && group.models.is_empty();
        if models.is_empty() && !says_why && (!query.is_empty() || hidden_count == 0) {
            continue;
        }
        groups.push(ModelGroupView {
            key: group.section.key(),
            instance_id: group.section.instance.clone(),
            provider: group.title.clone(),
            status: group.status(),
            message: group.message(),
            models,
            hidden_count,
        });
    }
    (favorite_models, groups, count)
}

pub(crate) fn composer(model: &Model) -> ComposerView {
    let selected = current_model(model);
    let (favorite_models, model_groups, model_count) = model_picker(model, selected.as_ref());
    ComposerView {
        favorite_models,
        model_groups,
        model_count,
        ..composer_frame(model, selected)
    }
}

/// An option of a model as a control shows it; `chosen` is what was picked,
/// none for the provider's default.
pub(crate) fn trait_view(
    d: &domovoi_model::typed::ProviderOptionDescriptor,
    chosen: Option<domovoi_model::typed::OptionValue>,
) -> Option<TraitView> {
    use domovoi_model::typed::{OptionValue, ProviderOptionDescriptor};
    match d {
        ProviderOptionDescriptor::Boolean(b) => Some(TraitView {
            id: b.id.clone(),
            label: b.label.clone(),
            description: b.description.clone().unwrap_or_default(),
            kind: "switch".into(),
            on: match chosen {
                Some(OptionValue::Switch(on)) => on,
                _ => b.current_value.unwrap_or(false),
            },
            ..Default::default()
        }),
        ProviderOptionDescriptor::Select(sel) => Some(TraitView {
            id: sel.id.clone(),
            label: sel.label.clone(),
            description: sel.description.clone().unwrap_or_default(),
            kind: "choice".into(),
            value: match chosen {
                Some(OptionValue::Choice(v)) => v,
                _ => sel
                    .current_value
                    .clone()
                    .or_else(|| {
                        sel.options
                            .iter()
                            .find(|o| o.is_default == Some(true))
                            .or(sel.options.first())
                            .map(|o| o.id.clone())
                    })
                    .unwrap_or_default(),
            },
            choices: sel
                .options
                .iter()
                .map(|o| ChoiceView {
                    value: o.id.clone(),
                    label: o.label.clone(),
                })
                .collect(),
            ..Default::default()
        }),
        ProviderOptionDescriptor::Other(_) => None,
    }
}

/// The composer apart from the models its picker lists and their count.
pub(crate) fn composer_frame(model: &Model, selected: Option<ModelOption>) -> ComposerView {
    let efforts = selected
        .as_ref()
        .and_then(|m| effort_descriptor(model, m))
        .map(|d| {
            // A thinking level not seen for this model: "Default" leaves it to the provider.
            let default = selected
                .as_ref()
                .is_some_and(|m| crate::update::effort_default_allowed(model, m));
            default
                .then(|| ChoiceView {
                    value: String::new(),
                    label: "Default".into(),
                })
                .into_iter()
                .chain(d.options().iter().map(|o| ChoiceView {
                    value: o.id.clone(),
                    label: o.label.clone(),
                }))
                .collect()
        })
        .unwrap_or_default();
    let effort_label = selected
        .as_ref()
        .and_then(|m| effort_descriptor(model, m))
        .map(|d| match d.id() {
            Some("effort" | "reasoningEffort") => "Effort".to_owned(),
            _ => d
                .label()
                .filter(|l| !l.trim().is_empty())
                .unwrap_or("Thinking")
                .to_owned(),
        })
        .unwrap_or_default();
    let blocked = selected
        .as_ref()
        .map(|m| crate::update::provider_blocked(model, &m.instance_id))
        .unwrap_or_default();
    let draft = model.draft();
    let is_new = model.selected_thread.is_none();
    let working = model
        .selected_thread
        .as_deref()
        .and_then(|t| model.thread_shell(t))
        .is_some_and(|t| {
            matches!(
                shell_status(t),
                ShellStatus::Working | ShellStatus::Approval
            )
        });
    let issue = crate::issues::draft(model);
    let workspace_required = issue.is_some_and(|draft| draft.workspace.is_none());
    let has_content =
        !draft.trim().is_empty() || !model.composer.attachments.is_empty() || issue.is_some();
    let slash = selected
        .as_ref()
        .map(|m| slash_commands(model, &m.instance_id, &draft))
        .unwrap_or_default();
    let service_id = selected
        .as_ref()
        .and_then(|m| m.model_service_id.as_deref())
        .filter(|id| !id.is_empty() && *id != domovoi_model::typed::NATIVE_MODEL_SERVICE);
    let (limits, limits_chip) = if let Some(service_id) = service_id {
        let service = crate::services::find(model, service_id);
        let windows = service
            .and_then(|s| crate::services::plan_usage_as_limits(model, s))
            .map(|(mut l, _, _)| {
                fullest_first(&mut l.windows);
                l.windows
            })
            .unwrap_or_default();
        let plan_chip = limits_chip_from(&windows);
        let chip = if !plan_chip.is_empty() {
            plan_chip
        } else if let Some(balance) = service
            .and_then(|s| crate::services::balance(model, s))
            .filter(|b| b.observed && !b.usable)
        {
            format!("{} balance exhausted", balance.provider)
        } else {
            String::new()
        };
        (windows, chip)
    } else {
        let windows = selected
            .as_ref()
            .and_then(|m| {
                model
                    .providers
                    .iter()
                    .find(|p| p.instance_id.as_str() == m.instance_id)
            })
            .map(|p| limit_windows(model.shown_ms, p.usage_limits.as_ref()))
            .map(|mut windows| {
                fullest_first(&mut windows);
                windows
            })
            .unwrap_or_default();
        let chip = limits_chip_from(&windows);
        (windows, chip)
    };
    let traits = selected
        .as_ref()
        .map(|m| {
            crate::update::trait_descriptors(model, m)
                .into_iter()
                .filter_map(|d| trait_view(d, crate::update::chosen_trait(model, m, d)))
                .collect()
        })
        .unwrap_or_default();
    let skill_list = selected
        .as_ref()
        .map(|m| skills(model, &m.instance_id, &draft))
        .unwrap_or_default();
    // Stop was asked 8 s ago or more and the turn goes on.
    let stop_asked = model.composer.stop_asked_ms;
    ComposerView {
        prompt_suggestion: crate::prompt_suggestions::visible(model),
        limits,
        limits_chip,
        skills: skill_list,
        traits,
        stash: model
            .composer
            .stash
            .iter()
            .map(|s| {
                s.lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect()
            })
            .collect(),
        can_force_stop: working
            && !model.composer.stop_asked_run.is_empty()
            && model.now_ms - stop_asked >= 8_000
            && model
                .selected_thread
                .as_deref()
                .and_then(|t| model.thread_shell(t))
                .and_then(|t| t.active_run_id.as_ref())
                .is_some_and(|r| r.as_str() == model.composer.stop_asked_run),
        model_picker_requested: model.composer.model_picker_requested,
        issue_reference_in_draft: is_new
            && issue.is_none()
            && crate::issues::issue_reference(&draft).is_some(),
        draft,
        draft_revision: model.composer.draft_revision,
        placeholder: if is_new {
            "Ask anything, @ to mention files".into()
        } else if working {
            "Queue a follow-up…".into()
        } else if let Some(bot) = model
            .selected_thread
            .as_deref()
            .and_then(|t| crate::bots::of_thread(model, t))
        {
            format!("Message {}…", bot.name)
        } else {
            "Reply…".into()
        },
        attachments: model
            .composer
            .attachments
            .iter()
            .map(|a| AttachmentView {
                id: a.local_id.clone(),
                name: a.name.clone(),
                size_label: bytes_label(a.size_bytes as f64),
                uploading: a.uploading,
            })
            .collect(),
        model_groups: vec![],
        favorite_models: vec![],
        model_query: model.composer.model_query.clone(),
        model_count: 0,
        show_hidden_models: model.composer.show_hidden_models,
        selected_effort: selected.as_ref().and_then(|m| {
            current_effort(model, m)
                .or_else(|| crate::update::effort_default_allowed(model, m).then(String::new))
        }),
        effort_label,
        selected_model: selected.clone(),
        efforts,
        runtime_modes: runtime_modes(),
        runtime_mode: composer_runtime_mode(model),
        interaction_mode: composer_interaction_mode(model),
        issue_chip: issue.map(|draft| format!("{} · {}", draft.label, draft.issue.scope)),
        issue_available: is_new && crate::issues::available(model),
        issue_disabled_reason: is_new
            .then(|| crate::issues::disabled_reason(model))
            .flatten(),
        issue_picker: is_new.then(|| crate::issues::picker_view(model)).flatten(),
        issue_can_assign: issue.is_some_and(|draft| draft.can_assign),
        issue_assign_to_me: issue.is_some_and(|draft| draft.assign),
        workspace_required,
        issue_handoff: model.composer.issue_handoff,
        workspace_mode: if let Some(issue) = issue {
            issue.workspace.clone().unwrap_or_default()
        } else if is_new && model.composer.existing_worktree.is_some() {
            "existing_worktree".into()
        } else if model.composer.workspace_mode.is_empty() {
            "local".into()
        } else {
            model.composer.workspace_mode.clone()
        },
        base_branch: model.composer.base_branch.clone().or_else(|| {
            model
                .panel
                .git
                .local
                .as_ref()
                .and_then(|local| local.ref_name.clone())
        }),
        branches: model.composer.branches.clone(),
        existing_worktrees: if is_new {
            crate::present::worktree_views(model, "")
                .into_iter()
                .filter(|w| !w.missing)
                .collect()
        } else {
            Vec::new()
        },
        existing_worktree_path: if is_new {
            model
                .composer
                .existing_worktree
                .as_ref()
                .map(|w| w.0.clone())
        } else {
            None
        },
        is_new_thread: is_new,
        slash_commands: slash,
        pr_worktree: if is_new {
            model
                .composer
                .existing_worktree
                .as_ref()
                .map(|w| w.2.clone())
                .unwrap_or_default()
        } else {
            String::new()
        },
        mention: model.composer.mention.as_ref().map(mention_view),
        // Not connected but on the way back: what's sent waits in the outbox.
        can_send: can_queue(model)
            && model
                .selected_thread
                .as_deref()
                .is_none_or(|id| !crate::handoff::locked(model, id))
            && !workspace_required
            && has_content
            && !model.composer.sending
            && (!is_new || model.selected_project.is_some())
            && blocked.is_empty(),
        can_stop: working,
        can_steer: has_content
            && model.connection == Connection::Connected
            && model
                .selected_thread
                .as_deref()
                .and_then(|t| model.thread_shell(t))
                .is_some_and(|t| steerable_run(model, t).is_some()),
        shows_interaction_mode: selected
            .as_ref()
            .and_then(|m| {
                model
                    .providers
                    .iter()
                    .find(|p| p.instance_id.as_str() == m.instance_id)
            })
            .is_none_or(|p| p.show_interaction_mode_toggle != Some(false)),
        sending: model.composer.sending,
        send_hint: if !blocked.is_empty() {
            String::new()
        } else if model.connection == Connection::Connected {
            if model.composer.sending {
                "Starting the thread…".into()
            } else {
                String::new()
            }
        } else if can_queue(model) {
            "Not connected. What you send goes once the server is back.".into()
        } else {
            "Not connected to the server.".into()
        },
        queues_offline: model.connection != Connection::Connected && can_queue(model),
        blocked_reason: blocked,
        upload_policy: crate::view::UploadPolicyView::default(),
    }
}

/// This machine's server, while offering it is of use: not when the app is
/// already using it (or signing in to it), and not for a saved entry that
/// only needs selecting, which the list of saved servers offers.
pub(super) fn local_server(model: &Model) -> Option<LocalServerView> {
    let server = model.local_server.as_ref()?;
    let offered = match crate::environments::local_environment(model, server) {
        None => true,
        // Its entry is open and waits for a pairing code: one click instead.
        Some(entry) => {
            model.active_env.as_deref() == Some(entry.id.as_str())
                && model.token.is_none()
                && !model.in_flight
                && !model.local_signing_in()
        }
    };
    offered.then(|| LocalServerView {
        label: server.label.clone(),
        url: server.url.clone(),
    })
}

/// The link waiting for the user's answer, as the question to ask.
pub(super) fn link_request(model: &Model) -> Option<LinkRequestView> {
    let request = model.link_request.as_ref()?;
    let key = crate::environments::endpoint_key(&request.link.ticket);
    let endpoint = crate::environments::prefix(&key, 10);
    let link_name = request
        .link
        .name
        .as_deref()
        .and_then(crate::environments::shown_name)
        .unwrap_or_default();
    let known = model.environments.iter().find(|e| {
        e.is_remote()
            && !model.unsaved.contains(&e.id)
            && crate::environments::endpoint_key(&e.ticket) == key
    });
    // The key and the names are the client's to lay out beside this (`endpoint`, `known_label`, `link_name`).
    let (title, message) = match known {
        Some(known) => {
            let sign_in = if request.link.code.is_some() { " It carries a pairing code, which signs this device in to it again." } else { "" };
            (format!("Connect to {}?", known.label), format!("A link asks this app to connect to a server saved here.{sign_in}"))
        }
        None => (
            "Connect to a new server?".to_owned(),
            "A link asks this app to connect to a server that is not saved here. Connect only if you made this link on your own server: a server you connect to sees what you send it, and this app shows what it sends back. The name in a link is whatever its author wrote.".to_owned(),
        ),
    };
    Some(LinkRequestView {
        id: request.id,
        title,
        message,
        confirm_label: "Connect".to_owned(),
        endpoint,
        link_name,
        known_label: known.map(|known| known.label.clone()).unwrap_or_default(),
    })
}
