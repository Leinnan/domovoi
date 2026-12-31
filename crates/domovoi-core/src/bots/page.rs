//! What the Bots screen, a bot's own page and its first-run screen show.

use super::{
    agent_label, automations, chat_of, first_line, linked_project, live_line, look, name_of,
    of_thread, when_label,
};
use crate::app::{age_label, millis_from_iso};
use crate::model::Model;
use crate::update;
use crate::view::{
    BotDetailView, BotEditorView, BotItemView, BotPastView, BotRevisionView, BotRowView,
    BotStepView, BotSuggestionView, BotTaskView, BotTemplateView, BotWelcomeView, BotsView,
    ThreadPageView,
};
use domovoi_model::typed::{
    Bot, BotItem, BotItemStatus, BotSuggestion, ScheduledTask, ScheduledTaskRunStatus,
    ScheduledTaskSchedule, Timestamp, is_silence_reply,
};

fn status_label(status: &BotItemStatus) -> &str {
    match status {
        BotItemStatus::Planned => "Planned",
        BotItemStatus::Working => "Working",
        BotItemStatus::Waiting => "Waiting",
        BotItemStatus::NeedsYou => "Needs you",
        BotItemStatus::Done => "Done",
        BotItemStatus::Canceled => "Canceled",
        BotItemStatus::Other(_) => "Unknown",
    }
}

fn item_view(model: &Model, item: &BotItem) -> BotItemView {
    BotItemView {
        item_id: item.id.clone(),
        number_label: format!("#{}", item.number),
        bot_name: name_of(model, &item.bot_id),
        item_group: match item.status {
            BotItemStatus::NeedsYou => "Needs You",
            BotItemStatus::Waiting => "Waiting",
            BotItemStatus::Done | BotItemStatus::Canceled => "Closed",
            _ => "In Progress",
        }
        .into(),
        stale_label: stale_label(model, item),
        item_thread_id: item
            .thread_id
            .as_ref()
            .map(|t| t.as_str().to_owned())
            .unwrap_or_default(),
        item_title: item.title.clone(),
        status_label: status_label(&item.status).to_owned(),
        needs_answer: item.status == BotItemStatus::NeedsYou,
        closed: matches!(item.status, BotItemStatus::Done | BotItemStatus::Canceled),
        question: item.ask.clone(),
        answer_options: item.options.clone(),
        item_note: item.note.clone(),
        unseen: item.unseen,
    }
}

const DAY_MS: i64 = 86_400_000;

/// Work that is to be going on and has not moved for days.
fn stale_label(model: &Model, item: &BotItem) -> String {
    let moving = matches!(item.status, BotItemStatus::Planned | BotItemStatus::Working);
    let at = millis_from_iso(item.last_activity_at.as_str());
    let days = (model.shown_ms - at) / DAY_MS;
    if moving && at > 0 && days >= 3 {
        format!("No change for {days} days")
    } else {
        String::new()
    }
}

/// The work items as they are listed: what needs the owner, then what goes
/// on, waits and is over.
fn grouped(model: &Model, items: &[BotItem]) -> Vec<BotItemView> {
    let mut items: Vec<&BotItem> = items.iter().collect();
    items.sort_by_key(|item| match item.status {
        BotItemStatus::NeedsYou => 0,
        BotItemStatus::Waiting => 2,
        BotItemStatus::Done | BotItemStatus::Canceled => 3,
        _ => 1,
    });
    items
        .into_iter()
        .map(|item| item_view(model, item))
        .collect()
}

fn next_label(model: &Model, at: Option<&Timestamp>) -> String {
    let at = at.map_or(0, |at| millis_from_iso(at.as_str()));
    if at == 0 {
        return String::new();
    }
    format!(
        "Next {}",
        when_label(model.shown_ms, model.utc_offset_secs, at)
    )
}

fn task_view(model: &Model, bot: &Bot, task: &ScheduledTask) -> BotTaskView {
    let failed = task.last_run_status == ScheduledTaskRunStatus::Failed;
    let ran = task.last_run_at.as_ref().map(|at| when(model, at.as_str()));
    BotTaskView {
        task_id: task.id.as_str().to_owned(),
        task_title: task.title.clone(),
        task_schedule: match &task.schedule {
            ScheduledTaskSchedule::Other(_) => String::new(),
            schedule => crate::present::schedule_label(schedule),
        },
        task_enabled: task.enabled,
        task_next: if task.enabled && !bot.paused {
            next_label(model, task.next_run_at.as_ref())
        } else {
            String::new()
        },
        task_last: match (ran, &task.last_run_error) {
            (Some(ago), Some(why)) if failed => format!("Failed {ago}: {why}"),
            (Some(ago), _) if failed => format!("Failed {ago}"),
            (Some(ago), _) => format!("Ran {ago}"),
            (None, _) => "Has not run yet".into(),
        },
        task_failed: failed,
        task_state: crate::present::task_run_state(&model.pages, task.id.as_str()),
    }
}

/// The threads found by the words written, latest first.
fn past(model: &Model) -> Vec<BotPastView> {
    let bots = &model.pages.bots;
    let words: Vec<String> = bots
        .past_query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    bots.past
        .iter()
        .filter(|thread| {
            let text = format!("{} {}", thread.title, thread.said).to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        })
        .map(|thread| BotPastView {
            past_thread_id: thread.thread_id.as_str().to_owned(),
            past_title: if thread.chat {
                "Earlier chat".into()
            } else {
                thread.title.clone()
            },
            past_said: if is_silence_reply(&thread.said) {
                "Nothing new".into()
            } else {
                first_line(&thread.said)
            },
            past_state: match thread.status.as_str() {
                "working" => "Working",
                "failed" => "Failed",
                "stopped" => "Stopped",
                _ => "",
            }
            .into(),
            past_age: when(model, thread.updated_at.as_str()),
        })
        .collect()
}

/// The first-run screen, until the bot's first message begins.
pub(super) fn welcome(model: &Model, bot: &Bot, page: &ThreadPageView) -> Option<BotWelcomeView> {
    let talked = page.items.iter().any(|row| {
        let asked = row.mark.as_ref().is_some_and(|m| !m.origin_kind.is_empty());
        row.kind == "assistant" || (row.kind == "user" && !asked)
    });
    if bot.first_run != Some(true) || talked {
        return None;
    }
    let blocked = update::provider_blocked(model, bot.model_selection.instance_id.as_str());
    let failed = blocked.is_empty() && page.status == "failed" && !page.working;
    let problem = if failed {
        let why = page.items.iter().rfind(|row| row.kind == "error");
        why.map(|row| first_line(&row.text))
            .filter(|why| !why.is_empty())
            .unwrap_or_else(|| "The agent stopped before it said anything.".into())
    } else {
        blocked.clone()
    };
    let started = page.working || failed;
    let step = |label: String, state: &str| BotStepView {
        step_label: label,
        step_state: state.into(),
    };
    Some(BotWelcomeView {
        welcome_detail: format!("Runs on {}", agent_label(model, bot)),
        welcome_steps: vec![
            step(format!("{} is ready", bot.name), "done"),
            step(
                "Starting its agent".into(),
                match (blocked.is_empty(), started) {
                    (false, _) => "failed",
                    (true, true) => "done",
                    (true, false) => "now",
                },
            ),
            step(
                "First message".into(),
                match (failed, started) {
                    (true, _) => "failed",
                    (false, true) => "now",
                    (false, false) => "later",
                },
            ),
        ],
        welcome_problem: problem,
        // Signed in again, it goes on by itself.
        welcome_can_sign_in: !blocked.is_empty(),
        welcome_can_retry: failed,
    })
}

fn when(model: &Model, iso: &str) -> String {
    if millis_from_iso(iso) == 0 {
        return String::new();
    }
    age_label(model.shown_ms, iso)
}

fn suggestion_view(model: &Model, s: &BotSuggestion) -> BotSuggestionView {
    BotSuggestionView {
        suggestion_id: s.id.clone(),
        bot_name: name_of(model, &s.bot_id),
        suggestion_title: s.title.clone(),
        why: s.why.clone(),
        suggested_ask: s.ask.clone(),
    }
}

fn loop_status(model: &Model, state: &domovoi_model::typed::BotLoopState) -> String {
    if let Some(error) = &state.last_error {
        return format!("Failed: {error}");
    }
    match (&state.last_ok_at, &state.last_summary) {
        (Some(at), Some(summary)) => format!("{summary} · {}", when(model, at.as_str())),
        _ => String::new(),
    }
}

fn detail(model: &Model, bot: &Bot) -> BotDetailView {
    let bots = &model.pages.bots;
    let loops = &bots.loops;
    BotDetailView {
        agent_label: agent_label(model, bot),
        agent_problem: update::provider_blocked(model, bot.model_selection.instance_id.as_str()),
        bot_id: bot.id.clone(),
        bot_name: bot.name.clone(),
        look: look(bot),
        paused: bot.paused,
        may_use_plan: bot.may_use_plan == Some(true),
        permission_mode: bot.runtime_mode.as_str().to_owned(),
        home_path: bot.home_path.clone(),
        soul_blocks: std::sync::Arc::clone(&bots.soul_blocks),
        bot_muted: chat_of(model, bot)
            .is_some_and(|chat| crate::notification_prefs::is_muted(model, chat.id.as_str())),
        memory_facts: bots
            .memory
            .lines()
            .filter(|l| l.trim_start().starts_with("- ") || l.trim_start().starts_with("* "))
            .map(|l| l.trim().to_owned())
            .collect(),
        revisions: bots
            .history
            .iter()
            .map(|r| BotRevisionView {
                revision_id: r.id.clone(),
                revision_summary: format!(
                    "{} · {} · {}",
                    r.summary,
                    match r.actor.as_str() {
                        "owner" => "you",
                        "bot" => "the bot",
                        "tidy_up" => "tidy up",
                        _ => "Domovoi",
                    },
                    when(model, r.created_at.as_str())
                ),
                diff: r.diff.clone(),
            })
            .collect(),
        work_items: grouped(model, &bots.items),
        bot_workers: crate::present::delegates_of_all(model, |thread| {
            of_thread(model, thread).is_some_and(|of| of.id == bot.id)
        }),
        past: past(model),
        past_query: bots.past_query.clone(),
        bot_chat_id: chat_of(model, bot)
            .map(|chat| chat.id.as_str().to_owned())
            .unwrap_or_default(),
        linked_project: linked_project(model, bot),
        own_project_only: bot.own_project_only == Some(true),
        bot_suggestions: bots
            .suggestions
            .iter()
            .filter(|s| s.bot_id == bot.id)
            .map(|s| suggestion_view(model, s))
            .collect(),
        automations: automations(model, bot)
            .map(|task| task_view(model, bot, task))
            .collect(),
        tidy_on: loops.tidy_up.on,
        tidy_at: loops.tidy_up.at.clone(),
        tidy_own_model: loops.tidy_up.own_model,
        tidy_next: next_label(
            model,
            loops
                .tidy_up_state
                .next_run_at
                .as_ref()
                .filter(|_| loops.tidy_up.on),
        ),
        tidy_status: loop_status(model, &loops.tidy_up_state),
        tidy_can_undo: loops.tidy_up_state.revision.is_some(),
        look_on: loops.look_around.on,
        look_every: loops.look_around.every.clone(),
        look_weekdays_only: loops.look_around.weekdays_only,
        look_focus: loops.look_around.focus.clone(),
        look_own_model: loops.look_around.own_model,
        look_next: next_label(
            model,
            loops
                .look_around_state
                .next_run_at
                .as_ref()
                .filter(|_| loops.look_around.on),
        ),
        look_status: loop_status(model, &loops.look_around_state),
    }
}

pub fn view(model: &Model) -> BotsView {
    let bots = &model.pages.bots;
    BotsView {
        editor: bots.editor.as_ref().map(|editor| BotEditorView {
            editor_memory: editor.memory,
            editor_text: editor.before.clone(),
            editor_saving: editor.saving,
            editor_problem: editor.problem.clone(),
        }),
        form: bots.form.as_ref().map(|form| form.view(model)),
        rows: bots
            .list
            .iter()
            .map(|bot| (bot, live_line(model, bot, chat_of(model, bot))))
            .map(|(bot, (line, tone))| BotRowView {
                row_line: line,
                row_tone: tone.into(),
                agent_label: agent_label(model, bot),
                agent_problem: update::provider_blocked(
                    model,
                    bot.model_selection.instance_id.as_str(),
                ),
                bot_id: bot.id.clone(),
                bot_name: bot.name.clone(),
                look: look(bot),
                paused: bot.paused,
                project_name: linked_project(model, bot),
                waiting_on_you: u32::try_from(
                    bots.inbox.iter().filter(|i| i.bot_id == bot.id).count(),
                )
                .unwrap_or(u32::MAX),
            })
            .collect(),
        inbox: bots.inbox.iter().map(|i| item_view(model, i)).collect(),
        templates: bots
            .templates
            .iter()
            .map(|t| BotTemplateView {
                template_id: t.id.clone(),
                template_name: t.name.clone(),
                template_summary: t.summary.clone(),
                template_category: t.category.clone(),
                template_sample: t.sample.clone(),
                template_needs: t.needs.clone(),
                template_automation: t.automation.clone(),
            })
            .collect(),
        detail: bots
            .open
            .as_ref()
            .and_then(|id| bots.list.iter().find(|b| &b.id == id))
            .map(|bot| detail(model, bot)),
    }
}
