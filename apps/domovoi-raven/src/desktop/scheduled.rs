//! Settings › Scheduled: the server's scheduled tasks, their runs and webhooks.

use domovoi_core::Event;
use domovoi_core::view::{
    ProjectSettingsView, ScheduledRunView, ScheduledTaskView, SettingsView, WebhookDeliveryView,
};
use raven::*;

use super::schedule;
use super::ui::Action;
use super::widgets::*;

const FILTERS: [(&str, &str); 4] = [
    ("all", "All"),
    ("active", "Active"),
    ("paused", "Paused"),
    ("webhook", "Webhooks"),
];

#[derive(Clone, PartialEq)]
struct Shown {
    connected: bool,
    tasks: Vec<ScheduledTaskView>,
    runs: (String, Vec<ScheduledRunView>),
    deliveries: (String, Vec<WebhookDeliveryView>),
    delivery: (String, String),
    zone: String,
    filter: &'static str,
    query: String,
}

pub struct ScheduledPage {
    tools: Rid,
    filters: Rid,
    list: Rid,
    create: Rid,
    filter: &'static str,
    query: String,
    shown: Option<Shown>,
}

impl ScheduledPage {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let tools = add(parent, panel(R_WIDGET_VBOX, SPACE_SM));
        let search = add(tools, input("Search tasks…", ""));
        name(search, "scheduled-search");
        on_text(search, actions, Action::SearchScheduled);
        let filters = wrap_row(tools);
        let list = add(parent, panel(R_WIDGET_VBOX, SPACE_SM));
        let create = name(
            chip(
                row(parent, 0.0),
                "New task…",
                actions,
                Action::NewScheduledTask,
            ),
            "scheduled-new",
        );
        Self {
            tools,
            filters,
            list,
            create,
            filter: "all",
            query: String::new(),
            shown: None,
        }
    }

    pub fn set_filter(&mut self, filter: &'static str) {
        self.filter = filter;
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    pub fn update(&mut self, view: &SettingsView, connected: bool, actions: &Actions) {
        enabled(self.create, connected && !view.projects.is_empty());
        let next = Shown {
            connected,
            tasks: view.scheduled_tasks.clone(),
            runs: (
                view.scheduled_runs_task.clone(),
                view.scheduled_runs.clone(),
            ),
            deliveries: (
                view.webhook_deliveries_task.clone(),
                view.webhook_deliveries.clone(),
            ),
            delivery: (
                view.webhook_delivery_id.clone(),
                view.webhook_delivery_text.clone(),
            ),
            zone: view.scheduled_time_zone.clone(),
            filter: self.filter,
            query: self.query.clone(),
        };
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        visible(self.tools, next.tasks.len() > 3 || !next.query.is_empty());
        unsafe { Rwidget_clear_children(self.filters) };
        let webhooks = next
            .tasks
            .iter()
            .any(|task| task.schedule_kind == "webhook");
        for (filter, title) in FILTERS {
            if filter == "webhook" && !webhooks {
                continue;
            }
            let title = if filter == "all" {
                format!("All ({})", next.tasks.len())
            } else {
                title.to_owned()
            };
            let button = chip(
                self.filters,
                &title,
                actions,
                Action::FilterScheduled(filter),
            );
            name(button, &format!("scheduled-filter:{filter}"));
            unsafe {
                Rbutton_set_style(
                    button,
                    if filter == next.filter {
                        R_BUTTON_PRIMARY
                    } else {
                        R_BUTTON_FLAT
                    },
                );
            }
        }
        unsafe { Rwidget_clear_children(self.list) };
        heading(
            self.list,
            &if next.zone.is_empty() {
                "Tasks".into()
            } else {
                format!("Tasks ({})", next.zone)
            },
        );
        let wanted = next.query.trim().to_lowercase();
        let mut listed = next.tasks.iter().filter(|task| {
            let fits = match next.filter {
                "active" => task.enabled,
                "paused" => !task.enabled,
                "webhook" => task.schedule_kind == "webhook",
                _ => true,
            };
            fits && [
                &task.name,
                &task.prompt,
                &task.project_title,
                &task.thread_title,
            ]
            .iter()
            .any(|text| text.to_lowercase().contains(&wanted))
        });
        let mut any = false;
        for task in listed.by_ref() {
            any = true;
            self.card(task, &next, actions);
        }
        if !any {
            note(
                self.list,
                if next.tasks.is_empty() {
                    "No scheduled tasks."
                } else {
                    "No tasks match the current filter."
                },
                "muted",
            );
        }
        self.shown = Some(next);
    }

    fn card(&self, task: &ScheduledTaskView, shown: &Shown, actions: &Actions) {
        let connected = shown.connected;
        let column = card_column(self.list, SPACE_SM);
        let id = || task.id.clone();
        let head = row(column, 8.0);
        let title = wide(head, &task.name, 13.0, "row-title");
        unsafe { Rlabel_set_wrap(title, 0) };
        let failed = !task.blocked_by_policy.is_empty() || task.last_run_status == "failed";
        if !task.enabled || !task.run_state.is_empty() || failed {
            word(
                head,
                schedule::status_text(
                    &task.run_state,
                    &task.blocked_by_policy,
                    &task.last_run_status,
                    task.enabled,
                ),
                11.5,
                if failed { "error-text" } else { "meta" },
            );
        }
        let switch = add(
            head,
            checkbox(
                "Enabled",
                actions,
                Action::core(Event::SetScheduledEnabled {
                    id: id(),
                    enabled: !task.enabled,
                }),
            ),
        );
        name(switch, &format!("scheduled-enabled:{}", task.id));
        unsafe {
            Rcheckbox_set_checked(switch, task.enabled.into());
            Rslot_set_valign(switch, R_VALIGN_CENTER);
        }
        enabled(switch, connected);
        let mut more = vec![(
            "Duplicate…".to_owned(),
            Action::DuplicateSchedule(task.id.clone()),
        )];
        if !task.webhook_url.is_empty() {
            more.push((
                "Copy webhook URL".into(),
                Action::CopyText(task.webhook_url.clone()),
            ));
        }
        if connected {
            more.push((
                "Delete…".into(),
                Action::Confirm {
                    title: "Delete scheduled task?".into(),
                    detail: format!(
                        "“{}” stops running. Threads it already started stay.",
                        task.name
                    ),
                    event: Box::new(Event::DeleteScheduled { id: id() }),
                },
            ));
        }
        name(
            more_button(head, &format!("More for {}", task.name), actions, more),
            &format!("scheduled-more:{}", task.id),
        );

        note(column, &brief(&task.prompt), "meta");
        let next = schedule::next_run(
            &task.next_run,
            &task.next_run_at,
            task.enabled,
            &task.schedule_kind,
        )
        .map_or_else(String::new, |next| format!("Next {next}"));
        let last = match task.last_run_age.as_str() {
            "" => task.last_run.clone(),
            "now" => "Last run just now".into(),
            age => format!("Last run {age} ago"),
        };
        let runs = match task.run_count {
            0 => String::new(),
            runs => count(runs as usize, "run"),
        };
        note(
            column,
            &[
                task.schedule.clone(),
                task.project_title.clone(),
                schedule::destination(task),
                task.model_label.clone(),
                next,
                last,
                runs,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            "muted",
        );
        let problem = if task.blocked_by_policy.is_empty() {
            &task.last_error
        } else {
            &task.blocked_by_policy
        };
        if !problem.is_empty() {
            note(column, problem, "error-text");
        }

        let buttons = wrap_row(column);
        if task.schedule_kind != "webhook" {
            let run = chip(
                buttons,
                "Run now",
                actions,
                Action::core(Event::RunScheduledNow { id: id() }),
            );
            name(run, &format!("scheduled-run:{}", task.id));
            enabled(run, connected && task.blocked_by_policy.is_empty());
        }
        let (thread, open) = if task.thread_id.is_empty() {
            (&task.last_thread_id, "Open last run")
        } else {
            (&task.thread_id, "Open thread")
        };
        if !thread.is_empty() {
            name(
                chip(buttons, open, actions, open_thread(thread)),
                &format!("scheduled-open:{}", task.id),
            );
        }
        let showing = shown.runs.0 == task.id;
        let runs = chip(
            buttons,
            if showing { "Hide runs" } else { "Runs" },
            actions,
            Action::core(Event::LoadScheduledRuns {
                id: if showing { String::new() } else { id() },
            }),
        );
        name(runs, &format!("scheduled-runs:{}", task.id));
        let edit = chip(buttons, "Edit…", actions, Action::EditSchedule(id()));
        name(edit, &format!("scheduled-edit:{}", task.id));
        enabled(edit, connected);
        if showing {
            runs_list(column, &shown.runs.1, actions);
        }
        if task.schedule_kind == "webhook" && !task.webhook_url.is_empty() {
            webhook(column, task, shown, actions);
        }
    }
}

/// The start of a prompt, on one line.
fn brief(prompt: &str) -> String {
    const MOST: usize = 160;
    let mut line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = line.char_indices().nth(MOST) {
        line.truncate(end);
        line.push('…');
    }
    line
}

fn open_thread(thread_id: &str) -> Action {
    Action::core(Event::SelectThread {
        thread_id: thread_id.into(),
    })
}

fn runs_list(parent: Rid, runs: &[ScheduledRunView], actions: &Actions) {
    if runs.is_empty() {
        note(parent, "No runs yet.", "muted");
    }
    for run in runs {
        let line = row(parent, 8.0);
        word(
            line,
            &run.status,
            12.0,
            if run.failed {
                "error-text"
            } else {
                "row-title"
            },
        );
        let what = if run.error.is_empty() {
            &run.thread_title
        } else {
            &run.error
        };
        wide(
            line,
            &[&run.trigger, &run.started, what]
                .into_iter()
                .filter(|part| !part.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" · "),
            12.0,
            if run.failed { "error-text" } else { "muted" },
        );
        if !run.thread_id.is_empty() {
            chip(line, "Open", actions, open_thread(&run.thread_id));
        }
    }
}

/// A webhook task's URL with copy and a new token, and its last requests.
fn webhook(parent: Rid, task: &ScheduledTaskView, shown: &Shown, actions: &Actions) {
    let url = note(parent, &task.webhook_url, "muted");
    unsafe { Rlabel_set_selectable(url, 1) };
    let buttons = wrap_row(parent);
    chip(
        buttons,
        "Copy URL",
        actions,
        Action::CopyText(task.webhook_url.clone()),
    );
    let rotate = chip(
        buttons,
        "New URL…",
        actions,
        Action::Confirm {
            title: "Give this task a new URL?".into(),
            detail: "The current URL stops working.".into(),
            event: Box::new(Event::RotateWebhookToken {
                id: task.id.clone(),
            }),
        },
    );
    enabled(rotate, shown.connected);
    let showing = shown.deliveries.0 == task.id;
    let load = chip(
        buttons,
        if showing { "Refresh" } else { "Deliveries" },
        actions,
        Action::core(Event::LoadWebhookDeliveries {
            id: task.id.clone(),
        }),
    );
    name(load, &format!("scheduled-deliveries:{}", task.id));
    enabled(load, shown.connected);
    if !showing {
        return;
    }
    if shown.deliveries.1.is_empty() {
        note(parent, "No requests yet.", "muted");
    }
    for delivery in &shown.deliveries.1 {
        let line = row(parent, 8.0);
        word(line, &delivery.outcome, 12.0, "row-title");
        word(line, &delivery.method, 12.0, "meta");
        wide(line, &delivery.detail, 12.0, "muted");
        word(line, &delivery.received, 11.5, "muted");
        let open = shown.delivery.0 == delivery.id;
        chip(
            line,
            if open { "Hide" } else { "Details" },
            actions,
            Action::core(Event::LoadWebhookDelivery {
                id: task.id.clone(),
                delivery_id: if open {
                    String::new()
                } else {
                    delivery.id.clone()
                },
            }),
        );
        if open {
            note(parent, &shown.delivery.1, "meta");
        }
    }
}

/// The project a new task starts in: a real one before the "No project" folder.
pub fn default_project(projects: &[ProjectSettingsView]) -> Option<&ProjectSettingsView> {
    projects
        .iter()
        .find(|project| !project.is_scratch)
        .or_else(|| projects.first())
}
