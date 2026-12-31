//! `@` mentions and `/` commands in the composer.

use super::*;

/// Copies a `file_change` row's changed lines without keeping its hunks in
/// the view: the text is exactly what `diff_texts`/`parse_unified` would give
/// the opened row, built on demand from the thread's own record.
pub fn copy_changed_lines(model: &mut Model, item_id: &str) -> Cmd {
    let item = model
        .thread
        .as_ref()
        .and_then(|thread| thread.turn_items.get(item_id))
        .or_else(|| {
            model
                .side_chat
                .as_ref()?
                .thread
                .as_ref()?
                .turn_items
                .get(item_id)
        });
    let Some(item) = item else {
        return Command::done();
    };
    let domovoi_model::typed::TurnItem::FileChange(change) = item else {
        return Command::done();
    };
    let Some(diff) = crate::present::file_change_diff(change) else {
        return Command::done();
    };
    let lines: Vec<&str> = diff
        .hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter())
        .map(|line| line.text.as_ref())
        .collect();
    if lines.is_empty() {
        return Command::done();
    }
    let text = lines.join("\n");
    Command::request_from_shell(crate::copy::CopyOperation { text })
        .then_send(|_| crate::Event::Copied)
}

/// The `@query` being typed at the end of the draft, if any.
pub fn mention_query(draft: &str) -> Option<String> {
    let start = draft.rfind('@')?;
    let q = &draft[start + 1..];
    let boundary = start == 0 || draft[..start].ends_with(char::is_whitespace);
    (boundary && !q.contains(char::is_whitespace) && q.len() <= 120).then(|| q.to_owned())
}

/// The id of the `@` list's item at `index` (`MentionItemView.id`): the
/// picks' mentions, then the files as `file:<path>`.
pub fn mention_item_id(m: &Mention, index: usize) -> Option<String> {
    match m.picks.get(index) {
        Some(pick) => Some(pick.token.clone()),
        None => m
            .results
            .get(index - m.picks.len())
            .map(|e| format!("file:{}", e.path)),
    }
}

pub(super) const MENTIONED_MODELS: usize = 8;
pub(super) const MENTIONED_THREADS: usize = 5;
pub(super) const MENTIONED_MACHINES: usize = 3;
/// How long a list of linked machines is used before it is asked again.
pub(super) const LINKED_MACHINES_FOR_MS: i64 = 60_000;

/// The words of an `@` query, with `:`, `/` and `-` splitting them as a
/// mention can't hold a space (`@gpt:astra`). `None` under two letters: a
/// bare `@` and one letter stay a file picker.
pub(super) fn mention_words(query: &str) -> Option<Vec<String>> {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || ":/-_".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    (words.iter().map(|w| w.chars().count()).sum::<usize>() >= 2).then_some(words)
}

/// Every word starts a word of `haystack`: fuzzy hits would push the files
/// out of the list.
pub(super) fn starts_words(haystack: &str, words: &[String]) -> bool {
    let haystack = haystack.to_lowercase();
    let parts: Vec<&str> = haystack
        .split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .filter(|w| !w.is_empty())
        .collect();
    words
        .iter()
        .all(|w| parts.iter().any(|part| part.starts_with(w.as_str())))
}

/// The bots, threads, machines and models an `@` query names, in that order.
pub fn mention_picks(model: &Model, query: &str) -> Vec<MentionPick> {
    let Some(words) = mention_words(query) else {
        return vec![];
    };
    let joined = words.join(" ");
    let mut picks = vec![];

    // Mentioning a bot is mentioning its chat, which anything may be sent to.
    let bots = &model.pages.bots.list;
    picks.extend(bots.iter().filter_map(|bot| {
        let chat = bot.home_thread_id.as_ref()?.as_str();
        let other = model.selected_thread.as_deref() != Some(chat);
        (other && starts_words(&bot.name, &words)).then(|| MentionPick {
            kind: "bot",
            token: domovoi_model::mentions::format_thread_mention(chat),
            label: bot.name.clone(),
            detail: "Bot".into(),
            provider: String::new(),
            look: Some(crate::bots::look(bot)),
        })
    }));

    let mut threads: Vec<&ThreadShell> = model
        .threads
        .iter()
        .filter(|t| {
            !bots
                .iter()
                .any(|bot| crate::bots::is_chat(bot, t.id.as_str()))
        })
        .filter(|t| model.selected_thread.as_deref() != Some(t.id.as_str()))
        .filter(|t| starts_words(&t.title, &words))
        .collect();
    threads.sort_by(|a, b| {
        let starts = |t: &ThreadShell| !t.title.to_lowercase().starts_with(&joined);
        starts(a)
            .cmp(&starts(b))
            .then_with(|| b.updated_at.as_str().cmp(a.updated_at.as_str()))
    });
    picks.extend(threads.into_iter().take(MENTIONED_THREADS).map(|t| {
        MentionPick {
            kind: "thread",
            token: domovoi_model::mentions::format_thread_mention(t.id.as_str()),
            label: t.title.clone(),
            detail: model
                .project(t.project_id.as_str())
                .map(|p| p.title.clone())
                .unwrap_or_else(|| "Thread".into()),
            provider: String::new(),
            look: None,
        }
    }));

    if let Some(linked) = model
        .composer
        .linked_machines
        .as_ref()
        .filter(|l| model.active_env.as_deref() == Some(l.environment.as_str()))
    {
        picks.extend(
            linked
                .machines
                .iter()
                .filter(|(_, label, _)| starts_words(label, &words))
                .take(MENTIONED_MACHINES)
                .map(|(id, label, status)| MentionPick {
                    kind: "machine",
                    token: domovoi_model::mentions::format_machine_mention(id),
                    label: label.clone(),
                    detail: match status.as_str() {
                        "reachable" => "Linked machine".into(),
                        other => format!("Linked machine · {other}"),
                    },
                    provider: String::new(),
                    look: None,
                }),
        );
    }

    let ready: std::collections::HashSet<&str> = model
        .providers
        .iter()
        .filter(|p| p.status.as_str() == "ready")
        .map(|p| p.instance_id.as_str())
        .collect();
    let hidden = model_prefs::hidden(model.settings.as_ref());
    let mut models: Vec<(u32, MentionPick)> = vec![];
    for (m, option) in model_options(model) {
        if !ready.contains(option.instance_id.as_str()) || m.is_legacy == Some(true) {
            continue;
        }
        if model_prefs::is_hidden(&hidden, &option) {
            continue;
        }
        let server_provider = model
            .providers
            .iter()
            .find(|p| p.instance_id.as_str() == option.instance_id);
        let provider = server_provider
            .and_then(|p| p.display_name.clone())
            .unwrap_or_else(|| option.instance_id.clone());
        let service = m
            .model_service
            .as_ref()
            .filter(|s| !s.is_native())
            .map(|s| s.id.as_str());
        let detail = match (service, m.sub_provider.as_deref()) {
            (Some(_), Some(label)) => format!("{provider} · {label}"),
            _ => provider.clone(),
        };
        let name = if m.name.is_empty() { &m.slug } else { &m.name };
        let haystack = format!(
            "{name} {} {} {detail} {}",
            m.short_name.as_deref().unwrap_or_default(),
            m.slug,
            option.instance_id
        );
        if !starts_words(&haystack, &words) {
            continue;
        }
        let score =
            crate::present::model_match_score(&joined, name, &m.slug, &detail).unwrap_or(u32::MAX);
        models.push((
            score,
            MentionPick {
                kind: "model",
                token: domovoi_model::mentions::format_model_mention(
                    &option.instance_id,
                    &m.slug,
                    service,
                ),
                label: name.clone(),
                detail,
                provider: server_provider
                    .map(|p| p.driver.as_str().to_owned())
                    .unwrap_or_default(),
                look: None,
            },
        ));
    }
    models.sort_by_key(|(score, _)| *score);
    picks.extend(models.into_iter().take(MENTIONED_MODELS).map(|(_, p)| p));
    picks
}

/// Asks the server for its linked machines when an `@` query could name one
/// and the list is missing or old.
pub(super) fn refresh_linked_machines(model: &mut Model, query: &str) -> Cmd {
    let Some(env) = model.active_env.clone() else {
        return Command::done();
    };
    let fresh = model.composer.linked_machines.as_ref().is_some_and(|l| {
        l.environment == env && model.now_ms - l.fetched_ms < LINKED_MACHINES_FOR_MS
    });
    if fresh || mention_words(query).is_none() {
        return Command::done();
    }
    // Asked once a minute at most, also when the server refuses.
    model.composer.linked_machines = Some(LinkedMachines {
        environment: env.clone(),
        fetched_ms: model.now_ms,
        machines: model
            .composer
            .linked_machines
            .take()
            .filter(|l| l.environment == env)
            .map(|l| l.machines)
            .unwrap_or_default(),
    });
    call(
        model,
        requests::peer_links_list(),
        Route::LinkedMachines(env),
    )
}

/// A draft opens a slash command menu: `/` and a word being typed.
pub(super) fn slash_typed(draft: &str) -> bool {
    draft
        .strip_prefix('/')
        .is_some_and(|q| !q.contains(char::is_whitespace))
}

/// The `$word` being typed at the end of the draft (a skill), as where its
/// `$` is and the word: at the start or after a space, and not money (`$5`).
pub fn skill_query(draft: &str) -> Option<(usize, &str)> {
    let start = draft.rfind('$')?;
    let q = &draft[start + 1..];
    let boundary = start == 0 || draft[..start].ends_with(char::is_whitespace);
    let money = q.chars().next().is_some_and(|c| c.is_ascii_digit());
    (boundary && !money && !q.contains(char::is_whitespace) && q.len() <= 80).then_some((start, q))
}

/// The app's own slash commands (`/model`, `/clear`, `/plan`, `/fork`,
/// `/side` and `/btw`): what they take after their name, and what they do.
pub const BUILTIN_COMMANDS: [(&str, &str, &str); 6] = [
    ("model", "[model]", "Switch the model (or pick one)"),
    ("plan", "", "Plan first: turn plan mode on or off"),
    ("fork", "", "Fork this thread into a new one"),
    (
        "clear",
        "[message]",
        "Start a fresh session; earlier messages stay visible",
    ),
    (
        "side",
        "[question]",
        "Ask a side question in a side chat beside this thread",
    ),
    ("btw", "[question]", "Same as /side"),
];

/// A draft that is one of the app's own commands: its name and what follows.
pub(super) fn builtin_in(draft: &str) -> Option<(&str, &str)> {
    let rest = draft.trim().strip_prefix('/')?;
    let (name, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    BUILTIN_COMMANDS
        .iter()
        .any(|(n, _, _)| *n == name)
        .then(|| (name, arg.trim()))
}

/// Runs one of the app's own commands (`BUILTIN_COMMANDS`).
pub(super) fn run_builtin(model: &mut Model, name: &str, arg: &str) -> Cmd {
    let clear_draft = |model: &mut Model| {
        replace_draft(model, String::new());
        model.changes.composer();
    };
    match name {
        "model" if arg.is_empty() => {
            clear_draft(model);
            model.composer.model_picker_requested += 1;
            render()
        }
        "model" => {
            let found = model_options(model)
                .into_iter()
                .filter_map(|(m, opt)| {
                    let provider = model
                        .providers
                        .iter()
                        .find(|p| p.instance_id.as_str() == opt.instance_id)
                        .and_then(|p| p.display_name.clone())
                        .unwrap_or_default();
                    crate::present::model_match_score(arg, &m.name, &m.slug, &provider)
                        .map(|score| (score, opt))
                })
                .min_by_key(|(score, _)| *score)
                .map(|(_, opt)| opt);
            let Some(opt) = found else {
                model.toast("error", format!("No model matches “{arg}”."));
                return render();
            };
            clear_draft(model);
            update(
                Event::SelectModel {
                    instance_id: opt.instance_id,
                    model: opt.model,
                },
                model,
            )
        }
        "plan" => {
            clear_draft(model);
            let mode = if composer_interaction_mode(model) == "plan" {
                "default"
            } else {
                "plan"
            };
            update(Event::SetInteractionMode { mode: mode.into() }, model)
        }
        "side" | "btw" => {
            if model.selected_thread.is_none() {
                model.toast("error", "Open a thread to ask beside it.");
                return render();
            }
            clear_draft(model);
            let question = (!arg.is_empty()).then(|| arg.to_owned());
            update(
                Event::AskInSideChat {
                    item_id: None,
                    quote: String::new(),
                    question,
                },
                model,
            )
        }
        "fork" => {
            let Some(tid) = model.selected_thread.clone() else {
                model.toast("error", "Open a thread to fork it.");
                return render();
            };
            clear_draft(model);
            update(Event::ForkThread { thread_id: tid }, model)
        }
        "clear" => {
            let Some(tid) = model.selected_thread.clone() else {
                model.toast("error", "A new thread starts fresh already.");
                return render();
            };
            let text = if arg.is_empty() {
                "Let's start fresh."
            } else {
                arg
            };
            clear_draft(model);
            let fresh = MessageDispatch {
                fresh_context: Some(true),
                model_selection: current_model(model).map(|opt| model_selection(model, &opt)),
                ..MessageDispatch::new(
                    command_id(),
                    tid.as_str(),
                    uuid(),
                    text,
                    Actor::User,
                    CreationSource::Web,
                )
            };
            dispatch(model, fresh, "Start fresh").and(render())
        }
        _ => Command::done(),
    }
}
