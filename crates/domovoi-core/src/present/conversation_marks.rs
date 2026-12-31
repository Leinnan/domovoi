//! What a conversation gives its rows: who asked what no person typed, the
//! runs that found nothing, and, in a bot's chat, its name and the days.

use super::*;
use domovoi_model::typed::{BOT_FIRST_MESSAGE, BOT_TIDIED_ITEM, BOT_WAIT_MESSAGE};

/// What an automation asked for that ended with nothing to say, by run.
struct Quiet<'a> {
    run: &'a RunId,
    label: String,
    rows: Vec<usize>,
}

fn mark(row: &mut Arc<ItemView>) -> &mut RowMarkView {
    Arc::make_mut(row).mark.get_or_insert_default()
}

/// Who asked: nothing for a message a person typed.
fn origin(model: &Model, message: &ConversationMessage) -> Option<(&'static str, String)> {
    if let Some(task) = &message.scheduled_task_id {
        let title = model
            .pages
            .scheduled
            .iter()
            .find(|t| t.id == *task)
            .map(|t| t.title.clone())
            .filter(|title| !title.is_empty());
        return Some(("automation", title.unwrap_or_else(|| "Automation".into())));
    }
    if message.id.as_str().starts_with(BOT_FIRST_MESSAGE) {
        return Some(("first", "First conversation".into()));
    }
    if message.id.as_str().starts_with(BOT_WAIT_MESSAGE) {
        return Some(("wait", "What it waited for".into()));
    }
    if message.delegated_completion.is_some() {
        return Some(("worker", "Delegated work ended".into()));
    }
    let title = match (&message.linked_sender, &message.sender_thread_id) {
        (Some(linked), _) => linked.title.clone(),
        (None, Some(sender)) => crate::bots::of_thread(model, sender.as_str())
            .map(|bot| bot.name.clone())
            .or_else(|| model.thread_shell(sender.as_str()).map(|t| t.title.clone()))
            .unwrap_or_default(),
        (None, None) => return None,
    };
    let title = if title.is_empty() {
        "Another thread".into()
    } else {
        title
    };
    Some(("thread", title))
}

pub(super) fn mark_conversation(
    model: &Model,
    thread: &Thread,
    shown: &[&Arc<TurnItem>],
    items: &mut [Arc<ItemView>],
) {
    let ms = |at: Option<&Timestamp>| at.map_or(0, |at| crate::app::millis_from_iso(at.as_str()));
    let bot = crate::bots::of_thread(model, thread.record.id.as_str());
    let mut asked: Vec<(&RunId, String)> = vec![];
    for (item, row) in shown.iter().zip(items.iter_mut()) {
        if let (Some(bot), Some(revision)) = (bot, item.id().as_str().strip_prefix(BOT_TIDIED_ITEM))
        {
            let mark = mark(row);
            mark.undo_bot.clone_from(&bot.id);
            mark.undo_revision = revision.to_owned();
        }
        if !matches!(&***item, TurnItem::UserMessage(_)) {
            continue;
        }
        let message = item
            .message_id()
            .and_then(|id| thread.messages.get(id.as_str()));
        let Some(message) = message else {
            continue;
        };
        if let Some((kind, label)) = origin(model, message) {
            if let (Some(run), "automation") = (item.run_id(), kind) {
                asked.push((run, label.clone()));
            }
            let mark = mark(row);
            mark.origin_kind = kind.into();
            mark.origin_label = label;
            mark.origin_ms = ms(Some(&message.created_at));
        }
    }
    let quiet = fold_quiet_runs(thread, shown, items, asked);
    if bot.is_none() {
        return;
    }
    let mut day = None;
    let mut spoke: FxHashSet<&RunId> = FxHashSet::default();
    for (at, item) in shown.iter().enumerate() {
        // Inside a folded line only its first row can be seen.
        if quiet.get(at).copied().unwrap_or(false) && items[at].fold_summary.is_empty() {
            continue;
        }
        let when = item
            .message_id()
            .and_then(|id| thread.messages.get(id.as_str()))
            .map(|message| ms(Some(&message.created_at)))
            .or_else(|| item.started_at().map(|at| ms(Some(at))))
            .unwrap_or_else(|| ms(Some(item.updated_at())));
        if when > 0 {
            let (of, label) = crate::bots::day_of(model.shown_ms, model.utc_offset_secs, when);
            if day != Some(of) {
                day = Some(of);
                mark(&mut items[at]).day_label = label;
            }
        }
        if items[at].kind != "user"
            && !quiet.get(at).copied().unwrap_or(false)
            && let Some(run) = item.run_id()
            && spoke.insert(run)
        {
            mark(&mut items[at]).bot_speaks = true;
        }
    }
}

/// Folds each automation's run whose reply was only that it has nothing to
/// say under one line, and those that follow one another under the same one.
/// Returns which rows that were folded.
fn fold_quiet_runs(
    thread: &Thread,
    shown: &[&Arc<TurnItem>],
    items: &mut [Arc<ItemView>],
    asked: Vec<(&RunId, String)>,
) -> Vec<bool> {
    if asked.is_empty() {
        return vec![];
    }
    let mut quiet: Vec<Quiet<'_>> = vec![];
    for (run, label) in asked {
        let ended = thread
            .runs
            .get(run)
            .is_some_and(|run| run.status == RunStatus::Completed);
        if !ended || quiet.iter().any(|known| known.run == run) {
            continue;
        }
        let rows: Vec<usize> = (0..shown.len())
            .filter(|&at| shown[at].run_id() == Some(run))
            .collect();
        let silent = rows
            .iter()
            .rfind(|&&at| items[at].kind == "assistant")
            .is_some_and(|&at| domovoi_model::typed::is_silence_reply(&items[at].text));
        let typed = rows.iter().any(|&at| {
            items[at].kind == "user"
                && items[at]
                    .mark
                    .as_ref()
                    .is_none_or(|m| m.origin_kind.is_empty())
        });
        if silent && !typed {
            quiet.push(Quiet { run, label, rows });
        }
    }
    let mut folded = vec![false; items.len()];
    let mut from = 0;
    while from < quiet.len() {
        let mut to = from + 1;
        // Next to one another: nothing between the last row and the next first.
        while to < quiet.len()
            && quiet[to].rows.first().copied() == quiet[to - 1].rows.last().map(|at| at + 1)
        {
            to += 1;
        }
        let summary: Arc<str> = if to - from == 1 {
            format!("{} · nothing new", quiet[from].label).into()
        } else {
            format!("{} quiet runs", to - from).into()
        };
        let fold = format!("quiet-{}", quiet[from].run.as_str());
        let rows = quiet[from..to].iter().flat_map(|run| &run.rows);
        for (n, &at) in rows.enumerate() {
            let row = Arc::make_mut(&mut items[at]);
            row.fold.clone_from(&fold);
            row.fold_summary = if n == 0 {
                Arc::clone(&summary)
            } else {
                "".into()
            };
            row.turn_end = None;
            folded[at] = true;
        }
        from = to;
    }
    folded
}
