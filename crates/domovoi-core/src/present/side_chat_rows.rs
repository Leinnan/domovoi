//! Side chats and what they quote.

use super::*;

/// Whether a side chat can start beside the thread `tid`: one of the
/// user's own (not a subagent, a delegated task or a side chat), on a server
/// that makes side chats, with a finished turn to start from.
pub(crate) fn can_ask_side_chat(model: &Model, tid: &str) -> bool {
    let Some(shell) = model.thread_shell(tid) else {
        return false;
    };
    let finished = model.held_thread(tid).is_some_and(|thread| {
        thread.runs.iter().any(|r| {
            matches!(
                r.status,
                RunStatus::Completed | RunStatus::Failed | RunStatus::Interrupted
            )
        })
    });
    finished
        && model
            .environment
            .as_ref()
            .is_some_and(|env| env.capabilities.side_chats == Some(true))
        && (shell.lineage.parent_thread_id.is_none() || relation(shell) == "fork")
        && shell.delegated_from.clone().flatten().is_none()
}

/// Whether `t` is a side chat (kept out of the thread lists).
pub(crate) fn is_side_chat(t: &ThreadShell) -> bool {
    t.lineage.side_chat == Some(true)
}

/// The side chats beside `parent` that were asked something, newest first.
pub(crate) fn side_chats_of(model: &Model, parent: &str) -> Vec<ThreadLinkView> {
    let mut found: Vec<&ThreadShell> = model
        .threads
        .iter()
        .filter(|t| {
            is_side_chat(t)
                && t.lineage
                    .parent_thread_id
                    .as_ref()
                    .is_some_and(|p| p.as_str() == parent)
        })
        .filter(|t| {
            t.deleted_at.is_none() && t.archived_at.is_none() && t.latest_user_message_at.is_some()
        })
        .collect();
    found.sort_by(|a, b| b.created_at.as_str().cmp(a.created_at.as_str()));
    found
        .into_iter()
        .map(|t| ThreadLinkView {
            thread_id: t.id.as_str().to_owned(),
            title: if t.title == SIDE_CHAT_TITLE {
                side_chat_title(t)
            } else {
                t.title.clone()
            },
            relation: "side_chat".into(),
        })
        .collect()
}

/// What a new side chat is called until it is renamed.
pub const SIDE_CHAT_TITLE: &str = "Side chat";

/// A side chat's name in a list: its title, or the time it was asked when
/// all of them are called "Side chat".
pub(super) fn side_chat_title(t: &ThreadShell) -> String {
    let at = t
        .latest_user_message_at
        .as_ref()
        .map(|at| at.as_str())
        .unwrap_or_else(|| t.created_at.as_str());
    match at.get(11..16) {
        Some(time) => format!("{SIDE_CHAT_TITLE} · {time}"),
        None => t.title.clone(),
    }
}

/// What a model selection is called in the model list.
pub(crate) fn model_label_of(
    model: &Model,
    selection: &domovoi_model::typed::ModelSelection,
) -> Option<String> {
    Some(
        update::model_record(model, selection.instance_id.as_str(), &selection.model)
            .map_or_else(|| selection.model.clone(), |(_, o)| o.label),
    )
}

/// A quote's first line, shortened, for a chip.
pub(super) fn quote_preview(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let mut preview: String = line.chars().take(80).collect();
    if line.chars().count() > 80 || text.trim().lines().count() > 1 {
        preview.push('…');
    }
    preview
}

/// The side chat open beside the thread.
pub fn side_chat(model: &Model) -> Option<SideChatView> {
    let side = model.side_chat.as_ref()?;
    let parent = model.thread_shell(&side.parent_id);
    let shell = side
        .thread_id
        .as_deref()
        .and_then(|id| model.thread_shell(id));
    let thread = side
        .thread
        .as_ref()
        .filter(|t| side.thread_id.as_deref() == Some(t.record.id.as_str()));
    let forking = side
        .thread_id
        .as_ref()
        .is_some_and(|id| model.side_forks.values().any(|f| &f.target == id));
    let status = shell.map_or(ShellStatus::Idle, shell_status);
    let connected = model.connection == Connection::Connected;
    let draft = model
        .composer
        .drafts
        .get(&side.draft_key())
        .cloned()
        .unwrap_or_default();
    let mut view = SideChatView {
        thread_id: side.thread_id.clone(),
        parent_thread_id: side.parent_id.clone(),
        parent_title: parent.map(|p| p.title.clone()).unwrap_or_default(),
        title: shell.map_or_else(|| SIDE_CHAT_TITLE.to_owned(), |t| t.title.clone()),
        status: status.as_str().into(),
        working: forking || matches!(status, ShellStatus::Working | ShellStatus::Approval),
        loading: side.thread_id.is_some() && !forking && (thread.is_none() || side.loading),
        has_earlier: side.history_before.is_some(),
        loading_earlier: side.history_loading,
        quote: side.quote.as_ref().map(|q| SideChatQuoteView {
            item_id: q.item_id.clone(),
            text: q.text.clone(),
            preview: quote_preview(&q.text),
        }),
        can_send: connected && !forking && !draft.trim().is_empty(),
        draft,
        draft_revision: model.composer.draft_revision,
        focus_revision: model.side_chat_focus,
        can_stop: status == ShellStatus::Working,
        can_add_to_chat: side.thread_id.is_some() && !forking && parent.is_some(),
        can_delete: side.thread_id.is_some() && !forking,
        interaction_mode: shell.map_or_else(
            || side.interaction_mode.as_str().to_owned(),
            |t| t.interaction_mode.as_str().to_owned(),
        ),
        interaction_modes: [("default", "Default"), ("plan", "Plan")]
            .into_iter()
            .map(|(value, label)| ChoiceView {
                value: value.into(),
                label: label.into(),
            })
            .collect(),
        model_label: parent
            .and_then(|p| model_label_of(model, &p.model_selection))
            .unwrap_or_default(),
        others: side_chats_of(model, &side.parent_id)
            .into_iter()
            .filter(|o| side.thread_id.as_deref() != Some(o.thread_id.as_str()))
            .collect(),
        ..Default::default()
    };
    let state = if connected { "sending" } else { "waiting" };
    view.pending_sends = model
        .side_forks
        .iter()
        .filter(|(_, f)| side.thread_id.as_deref() == Some(f.target.as_str()))
        .map(|(id, f)| PendingSendView {
            id: id.clone(),
            text: f.text.clone(),
            state: state.into(),
        })
        .chain(
            model
                .composer
                .outbox
                .iter()
                .filter(|o| {
                    side.thread_id.as_deref() == Some(o.draft_key.as_str()) && !o.text.is_empty()
                })
                .filter(|o| {
                    !o.message_id
                        .as_deref()
                        .is_some_and(|m| thread.is_some_and(|t| t.messages.contains(m)))
                })
                .map(|o| PendingSendView {
                    id: match &o.route {
                        crate::rpc::Route::Send(id) => id.clone(),
                        _ => o.message_id.clone().unwrap_or_default(),
                    },
                    text: o.text.clone(),
                    state: state.into(),
                }),
        )
        .collect();
    if forking {
        view.working_activity = Some(WorkingActivityView {
            kind: Some("starting".into()),
            step_item_id: None,
        });
    }
    let Some(thread) = thread else {
        return Some(view);
    };
    let cwd = model.thread_cwd(&side.parent_id).unwrap_or_default();
    // The handoff it began with is the parent's conversation, which the parent shows.
    let shown: Vec<&Arc<TurnItem>> = shown_rows(thread)
        .into_iter()
        .filter(|item| !matches!(&***item, TurnItem::Handoff(_)))
        .collect();
    let mut cache = side
        .cache
        .item_cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut prefixes = side
        .cache
        .markdown_prefixes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Rows of items that are no longer shown stay behind: start over now and then.
    if cache.len() > 4 * shown.len() + 2000 {
        cache.clear();
        prefixes.clear();
    }
    view.items = shown
        .iter()
        .map(|item| {
            let id = item.id();
            let expanded = model.expanded.contains(id.as_str());
            let message = item.message_id().and_then(|m| thread.messages.shared(m));
            let mut row =
                cached_item_view(&mut cache, &mut prefixes, item, message, expanded, &cwd);
            let images = if let (TurnItem::UserMessage(_), Some(message)) = (&***item, message) {
                images(model, message)
            } else {
                step_images(model, item, &cwd)
            };
            if !images.is_empty() {
                Arc::make_mut(&mut row).images = images;
            }
            row
        })
        .collect();
    drop(cache);
    drop(prefixes);
    group_steps(&mut view.items);
    crate::subagents::group_subagents(&mut view.items);
    gather_group_images(&mut view.items);
    mark_turns(thread, &shown, &mut view.items, &[]);
    fold_finished_work(thread, &shown, &mut view.items);
    let ms = |at: Option<&Timestamp>| at.map_or(0, |at| crate::app::millis_from_iso(at.as_str()));
    if view.working
        && status != ShellStatus::Approval
        && let Some(run) = shell
            .and_then(|t| t.active_run_id.as_ref())
            .and_then(|id| thread.runs.get(id))
    {
        view.working_since_ms = ms(run.started_at.as_ref());
        view.working_activity = if matches!(run.status, RunStatus::Preparing | RunStatus::Starting)
        {
            Some(WorkingActivityView {
                kind: Some("starting".into()),
                step_item_id: None,
            })
        } else {
            working_activity(
                &run.id,
                shown
                    .iter()
                    .map(|item| item.run_id())
                    .zip(view.items.iter().map(Arc::as_ref)),
            )
        };
    }
    view.pending_requests = request_views(model, thread);
    Some(view)
}
