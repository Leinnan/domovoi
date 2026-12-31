use domovoi_core::{
    Event, ScheduledTaskEdit,
    view::{ScheduledTaskView, ScheduledThreadChoiceView, ThreadPageView, ViewModel},
};
use jiff::{Timestamp, Zoned, civil::DateTime, tz::TimeZone};
use raven::*;

use super::{ui::Action, widgets::*};

const KINDS: [(&str, &str); 5] = [
    ("interval", "Repeat at an interval"),
    ("fixed_time", "On chosen days"),
    ("once", "Once"),
    ("cron", "Cron expression"),
    ("webhook", "On webhook requests"),
];

/// What a schedule is doing, in one or two words.
pub fn status_text(
    run_state: &str,
    blocked: &str,
    last_status: &str,
    enabled: bool,
) -> &'static str {
    match run_state {
        _ if !blocked.is_empty() => "Blocked",
        "Running" => "Running",
        "Needs you" => "Needs you",
        "Waiting in its thread" => "Waiting in its thread",
        _ if !enabled => "Paused",
        _ if last_status == "failed" => "Last run failed",
        _ => "Active",
    }
}

/// "in 3h · Mon 09:00": how far off the next run is, and its local time.
pub fn next_run(next_run: &str, next_run_at: &str, enabled: bool, kind: &str) -> Option<String> {
    if !enabled || kind == "webhook" {
        return None;
    }
    let relative = match next_run.split('·').next().unwrap_or_default().trim() {
        "—" => "",
        relative => relative,
    };
    let local = local_time(next_run_at);
    match (relative, local) {
        ("now", _) => Some("now".into()),
        ("", None) => None,
        ("", Some(local)) => Some(local),
        (relative, None) => Some(relative.to_owned()),
        (relative, Some(local)) => Some(format!("{relative} · {local}")),
    }
}

/// A server timestamp in this device's time zone.
pub fn local_time(at: &str) -> Option<String> {
    let at: Timestamp = at.parse().ok()?;
    Some(
        at.to_zoned(TimeZone::system())
            .strftime("%a %-d %b %H:%M")
            .to_string(),
    )
}

/// "5m ago", "now": how long ago a server timestamp was.
pub fn ago(at: &str) -> Option<String> {
    let at: Timestamp = at.parse().ok()?;
    let minutes = (Timestamp::now().as_second() - at.as_second()).max(0) / 60;
    Some(match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1440),
    })
}

const THREAD_MODES: [(&str, &str); 3] = [
    ("new_thread", "New thread each run"),
    ("continue", "Same thread"),
    ("fresh_session", "Same thread, fresh session"),
];

const PERMISSIONS: [(&str, &str); 3] = [
    ("approval-required", "Ask first"),
    ("auto-accept-edits", "Accept edits"),
    ("full-access", "Full access"),
];

const ASKS: &str =
    "Each run stops at the first tool that needs your approval, and waits until you answer.";

const RESULTS: [(&str, &str); 5] = [
    ("", "Results: the usual place"),
    ("thread", "Results: its thread"),
    ("bot_chat", "Results: the bot's chat"),
    ("owner_inbox", "Results: my inbox"),
    ("none", "Results: run history only"),
];

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Where a task's runs go, for its row.
pub fn destination(task: &ScheduledTaskView) -> String {
    if task.thread_mode == "new_thread" {
        return "New thread each run".into();
    }
    if task.thread_id.is_empty() {
        return "Thread started on first run".into();
    }
    let title = if task.thread_title.is_empty() {
        "a thread not on this device".to_owned()
    } else {
        format!("“{}”", task.thread_title)
    };
    if task.thread_mode == "fresh_session" {
        format!("In {title} (fresh)")
    } else {
        format!("In {title}")
    }
}

/// A new task in `project_id`: daily at 9:00 in a new thread, in full access,
/// since nobody is there to answer an unattended run's questions.
pub fn new_task(project_id: &str) -> ScheduledTaskEdit {
    ScheduledTaskEdit {
        project_id: project_id.into(),
        schedule_kind: "fixed_time".into(),
        interval_minutes: 60,
        time_of_day: "09:00".into(),
        thread_mode: "new_thread".into(),
        workspace: "root".into(),
        runtime_mode: "full-access".into(),
        interaction_mode: "default".into(),
        enabled: true,
        ..Default::default()
    }
}

/// A new task that continues `thread`, with its model and modes.
pub fn for_thread(thread: &ThreadPageView) -> ScheduledTaskEdit {
    let mut task = new_task(&thread.project_id);
    task.name.clone_from(&thread.title);
    task.thread_mode = "continue".into();
    task.thread_id.clone_from(&thread.id);
    if !thread.model.is_empty() {
        task.model_instance.clone_from(&thread.model_instance_id);
        task.model.clone_from(&thread.model);
    }
    if !thread.runtime_mode.is_empty() {
        task.runtime_mode.clone_from(&thread.runtime_mode);
    }
    if thread.interaction_mode == "plan" {
        task.interaction_mode = "plan".into();
    }
    task
}

pub fn from_task(task: &ScheduledTaskView) -> ScheduledTaskEdit {
    ScheduledTaskEdit {
        id: task.id.clone(),
        name: task.name.clone(),
        prompt: task.prompt.clone(),
        project_id: task.project_id.clone(),
        schedule_kind: task.schedule_kind.clone(),
        interval_minutes: task.interval_minutes,
        time_of_day: task.time_of_day.clone(),
        weekdays: task.weekdays.clone(),
        run_at: task.run_at.clone(),
        cron_expression: task.cron_expression.clone(),
        time_zone: task.time_zone.clone(),
        thread_mode: task.thread_mode.clone(),
        thread_id: task.thread_id.clone(),
        workspace: task.workspace.clone(),
        base_branch: task.base_branch.clone(),
        model_instance: task.model_instance.clone(),
        model: task.model.clone(),
        runtime_mode: task.runtime_mode.clone(),
        interaction_mode: task.interaction_mode.clone(),
        enabled: task.enabled,
        may_use_plan: task.may_use_plan,
        bot_id: task.bot_id.clone(),
        precheck_command: task.precheck_command.clone(),
        results_to: task.results_to.clone(),
    }
}

/// The same task, ready to save as another one.
pub fn duplicate(task: &ScheduledTaskView) -> ScheduledTaskEdit {
    let mut copy = from_task(task);
    copy.id.clear();
    if !copy.name.is_empty() {
        copy.name.push_str(" Copy");
    }
    copy
}

/// A menu of values with their labels.
pub struct Pick {
    pub widget: Rid,
    options: Vec<(String, String)>,
}

impl Pick {
    pub fn new(parent: Rid, title: &str, actions: &Actions) -> Self {
        let widget = add(parent, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        unsafe { Rwidget_set_accessible_name(widget, string(title).as_ptr()) };
        on_combo(widget, actions, |_| Action::RefreshForm);
        Self {
            widget,
            options: Vec::new(),
        }
    }

    fn fixed(
        parent: Rid,
        title: &str,
        options: &[(&str, &str)],
        value: &str,
        actions: &Actions,
    ) -> Self {
        let mut pick = Self::new(parent, title, actions);
        pick.set(
            options
                .iter()
                .map(|(value, label)| ((*value).into(), (*label).into()))
                .collect(),
            value,
        );
        pick
    }

    /// Offers `options` with `value` chosen; a value not among them, or the
    /// first option when there is none.
    pub fn set(&mut self, options: Vec<(String, String)>, value: &str) {
        if self.options == options && self.value() == value {
            return;
        }
        let index = options
            .iter()
            .position(|(option, _)| option == value)
            .unwrap_or(0);
        combo_items(
            self.widget,
            options.iter().map(|(_, label)| label),
            (!options.is_empty()).then_some(index),
        );
        self.options = options;
    }

    pub fn value(&self) -> &str {
        usize::try_from(unsafe { Rcombo_box_get_selected(self.widget) })
            .ok()
            .and_then(|index| self.options.get(index))
            .map_or("", |(value, _)| value)
    }

    fn label(&self) -> &str {
        let value = self.value();
        self.options
            .iter()
            .find(|(option, _)| option == value)
            .map_or("", |(_, label)| label)
    }
}

/// Creates or changes a scheduled task: when it runs, where, in which folder
/// and with which agent settings.
pub struct Schedule {
    task: ScheduledTaskEdit,
    /// The project and permissions shown for `thread` last time.
    project_shown: String,
    thread_shown: String,
    name: Rid,
    prompt: Rid,
    tokens: Rid,
    kind: Pick,
    minutes: Rid,
    time_row: Rid,
    time: Rid,
    days: [Rid; 7],
    zone: Rid,
    cron: Rid,
    time_zone: Rid,
    date: Rid,
    webhook_note: Rid,
    place: Rid,
    project: Pick,
    mode: Pick,
    thread: Pick,
    folder_row: Rid,
    folder: Pick,
    base_branch: Rid,
    thread_note: Rid,
    model: Pick,
    permissions: Pick,
    asks: Rid,
    plan: Rid,
    enabled: Rid,
    plan_use: Rid,
    bot: Pick,
    precheck: Rid,
    results: Pick,
    summary: Rid,
    error: Rid,
}

impl Schedule {
    pub fn new(parent: Rid, task: ScheduledTaskEdit, view: &ViewModel, actions: &Actions) -> Self {
        heading(parent, "Task");
        let name_field = add(parent, input("Name", &task.name));
        on_input(name_field, actions, Action::RefreshForm);
        name(name_field, "schedule-name");
        let prompt = add(parent, unsafe {
            Rtext_editor_create(string(&task.prompt).as_ptr())
        });
        name(prompt, "schedule-prompt");
        unsafe {
            Rwidget_set_size(prompt, 0.0, 84.0);
            Rtext_editor_set_line_numbers(prompt, 0);
            Rtext_editor_set_word_wrap(prompt, 1);
            Rwidget_set_accessible_name(prompt, c"Prompt".as_ptr());
        }
        let tokens = add(parent, panel(R_WIDGET_VBOX, 4.0));
        let token_row = wrap_row(tokens);
        for token in ["{{body.path}}", "{{headers.name}}", "{{query.name}}"] {
            name(
                chip(
                    token_row,
                    token,
                    actions,
                    Action::InsertScheduleToken(token),
                ),
                &format!("schedule-token:{token}"),
            );
        }
        note(
            tokens,
            "Each puts a field of the request into the prompt.",
            "muted",
        );

        heading(parent, "When");
        let kind = Pick::fixed(parent, "Schedule", &KINDS, &task.schedule_kind, actions);
        name(kind.widget, "schedule-kind");
        let minutes = add(
            parent,
            input(
                "Minutes between runs",
                &task.interval_minutes.max(1).to_string(),
            ),
        );
        on_input(minutes, actions, Action::RefreshForm);
        let time_row = add(parent, panel(R_WIDGET_VBOX, 4.0));
        let time = add(
            time_row,
            input(
                "Time (HH:MM)",
                if task.time_of_day.is_empty() {
                    "09:00"
                } else {
                    &task.time_of_day
                },
            ),
        );
        on_input(time, actions, Action::RefreshForm);
        let days_row = wrap_row(time_row);
        let days = DAYS.map(|day| add(days_row, checkbox(day, actions, Action::RefreshForm)));
        for (index, day) in days.iter().enumerate() {
            unsafe {
                Rcheckbox_set_checked(
                    *day,
                    (task.weekdays.is_empty() || task.weekdays.contains(&(index as u8))).into(),
                )
            };
        }
        let cron = add(
            parent,
            input(
                "minute hour day month weekday, such as 0 7 * * mon-fri",
                &task.cron_expression,
            ),
        );
        name(cron, "schedule-cron");
        on_input(cron, actions, Action::RefreshForm);
        let time_zone = add(
            parent,
            input(
                "Time zone, such as Europe/Warsaw (empty: the server's)",
                &task.time_zone,
            ),
        );
        name(time_zone, "schedule-zone");
        on_input(time_zone, actions, Action::RefreshForm);
        let zone = note(parent, "", "muted");
        let local = task.run_at.parse::<Timestamp>().ok().map_or_else(
            || {
                Zoned::now()
                    .checked_add(jiff::Span::new().hours(1))
                    .unwrap_or_else(|_| Zoned::now())
                    .strftime("%Y-%m-%d %H:00")
                    .to_string()
            },
            |timestamp| {
                timestamp
                    .to_zoned(TimeZone::system())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            },
        );
        let date = add(
            parent,
            input("Local date and time (YYYY-MM-DD HH:MM)", &local),
        );
        on_input(date, actions, Action::RefreshForm);
        let webhook_note = note(
            parent,
            "Runs on each request to the task's URL, shown once it is saved.",
            "muted",
        );

        // A bot's task runs in the bot's own folder.
        let place = add(parent, panel(R_WIDGET_VBOX, 6.0));
        heading(place, "Where");
        let project = Pick::new(place, "Project", actions);
        name(project.widget, "schedule-project");
        let mode = Pick::fixed(place, "Thread", &THREAD_MODES, &task.thread_mode, actions);
        name(mode.widget, "schedule-mode");
        let thread = Pick::new(place, "Which thread", actions);
        name(thread.widget, "schedule-thread");
        let folder_row = add(place, panel(R_WIDGET_VBOX, 4.0));
        let folder = Pick::fixed(
            folder_row,
            "Folder",
            &[("root", "Project folder"), ("worktree", "New worktree")],
            &task.workspace,
            actions,
        );
        name(folder.widget, "schedule-folder");
        let base_branch = add(folder_row, input("Base branch", &task.base_branch));

        heading(parent, "Agent");
        let thread_note = note(parent, "", "muted");
        let model = Pick::new(parent, "Model", actions);
        name(model.widget, "schedule-model");
        let permissions = Pick::fixed(
            parent,
            "Permissions",
            &PERMISSIONS,
            &task.runtime_mode,
            actions,
        );
        name(permissions.widget, "schedule-permissions");
        let asks = note(parent, ASKS, "muted");
        let plan = add(parent, checkbox("Plan first", actions, Action::RefreshForm));
        unsafe { Rcheckbox_set_checked(plan, (task.interaction_mode == "plan").into()) };
        let plan_use = add(
            parent,
            checkbox("May use my Claude plan", actions, Action::RefreshForm),
        );
        unsafe { Rcheckbox_set_checked(plan_use, task.may_use_plan.into()) };
        note(
            parent,
            "Only for Claude signed in with a claude.ai plan. Runs stop at the share of its week kept for you in Settings.",
            "muted",
        );
        let enabled = add(parent, checkbox("Enabled", actions, Action::RefreshForm));
        unsafe { Rcheckbox_set_checked(enabled, task.enabled.into()) };
        heading(parent, "Automation");
        let bots: Vec<(&str, &str)> = std::iter::once(("", "No bot"))
            .chain(
                view.bots
                    .rows
                    .iter()
                    .map(|bot| (bot.bot_id.as_str(), bot.bot_name.as_str())),
            )
            .collect();
        let bot = Pick::fixed(parent, "Bot", &bots, &task.bot_id, actions);
        name(bot.widget, "schedule-bot");
        let results = Pick::fixed(parent, "Results", &RESULTS, &task.results_to, actions);
        name(results.widget, "schedule-results");
        let precheck = add(
            parent,
            input(
                "Run only if this shell command succeeds (optional)",
                &task.precheck_command,
            ),
        );
        name(precheck, "schedule-precheck");
        on_input(precheck, actions, Action::RefreshForm);
        let summary = note(parent, "", "meta");
        let error = add(parent, label("", 13.0, false));
        class(error, "error-text");
        let mut form = Self {
            project_shown: task.project_id.clone(),
            thread_shown: String::new(),
            task,
            name: name_field,
            prompt,
            tokens,
            kind,
            minutes,
            time_row,
            time,
            days,
            zone,
            cron,
            time_zone,
            date,
            webhook_note,
            place,
            project,
            mode,
            thread,
            folder_row,
            folder,
            base_branch,
            thread_note,
            model,
            permissions,
            asks,
            plan,
            enabled,
            plan_use,
            bot,
            precheck,
            results,
            summary,
            error,
        };
        let opened = form.task.thread_id.clone();
        form.fill_projects(view, &form.task.project_id.clone());
        form.fill_threads(view, &opened);
        form.refresh(view);
        form
    }

    /// Whether a one-thread task may leave its thread to the first run. A task
    /// already bound in this project can't be unbound by leaving the thread
    /// out (the server keeps the one it has).
    fn first_run_starts_thread(&self) -> bool {
        self.task.id.is_empty()
            || self.task.thread_id.is_empty()
            || self.project.value() != self.task.project_id
    }

    /// Runs go into a thread chosen here: its own model, modes and folder apply.
    fn bound(&self) -> bool {
        self.mode.value() != "new_thread" && !self.thread.value().is_empty()
    }

    fn chosen_thread<'a>(&self, view: &'a ViewModel) -> Option<&'a ScheduledThreadChoiceView> {
        let id = self.thread.value();
        view.settings
            .scheduled_thread_choices
            .iter()
            .find(|choice| !id.is_empty() && choice.id == id)
    }

    fn fill_projects(&mut self, view: &ViewModel, chosen: &str) {
        let mut projects: Vec<(String, String)> = view
            .settings
            .projects
            .iter()
            .map(|project| (project.id.clone(), project.title.clone()))
            .collect();
        if !chosen.is_empty() && !projects.iter().any(|(id, _)| id == chosen) {
            projects.insert(0, (chosen.into(), "This project".into()));
        }
        self.project.set(projects, chosen);
    }

    fn fill_threads(&mut self, view: &ViewModel, chosen: &str) {
        let project = self.project.value().to_owned();
        let mut threads = Vec::new();
        if self.first_run_starts_thread() {
            threads.push((String::new(), "Started by the first run".to_owned()));
        }
        threads.extend(
            view.settings
                .scheduled_thread_choices
                .iter()
                .filter(|choice| choice.project_id == project)
                .map(|choice| {
                    let title = if choice.title.is_empty() {
                        "New Thread"
                    } else {
                        &choice.title
                    };
                    let detail = match choice.detail.as_str() {
                        "" => String::new(),
                        detail => format!(" · {detail}"),
                    };
                    (choice.id.clone(), format!("{title}{detail}"))
                }),
        );
        if !chosen.is_empty() && !threads.iter().any(|(id, _)| id == chosen) {
            let title = view
                .thread
                .as_ref()
                .filter(|page| page.id == chosen)
                .map_or("A thread not on this device", |page| page.title.as_str());
            threads.push((chosen.into(), title.into()));
        }
        self.thread.set(threads, chosen);
    }

    fn fill_models(&mut self, view: &ViewModel) {
        let chosen = if self.model.options.is_empty() {
            if self.task.model.is_empty() {
                String::new()
            } else {
                format!("{}|{}", self.task.model_instance, self.task.model)
            }
        } else {
            self.model.value().to_owned()
        };
        let key = |option: &domovoi_core::view::ModelOption| {
            format!("{}|{}", option.instance_id, option.model)
        };
        let mut models = vec![(String::new(), "The composer's model".to_owned())];
        // Favorites are left out of the groups, so they come first.
        for row in &view.composer.favorite_models {
            models.push((
                key(&row.option),
                if row.detail.is_empty() {
                    format!("★ {}", row.option.label)
                } else {
                    format!("★ {} · {}", row.detail, row.name)
                },
            ));
        }
        for group in &view.composer.model_groups {
            for row in &group.models {
                models.push((
                    key(&row.option),
                    format!("{} · {}", group.provider, row.name),
                ));
            }
        }
        if !models.iter().any(|(id, _)| *id == chosen) {
            let name = chosen.split_once('|').map_or("", |(_, model)| model);
            models.push((chosen.clone(), name.to_owned()));
        }
        self.model.set(models, &chosen);
    }

    /// Shows the fields the choices made so far call for.
    pub fn refresh(&mut self, view: &ViewModel) {
        let project = self.project.value().to_owned();
        self.fill_projects(view, &project);
        // A thread belongs to its project.
        let thread = if project == self.project_shown {
            self.thread.value().to_owned()
        } else {
            String::new()
        };
        self.project_shown = project;
        self.fill_threads(view, &thread);
        self.fill_models(view);

        let kind = self.kind.value();
        visible(self.tokens, kind == "webhook");
        visible(self.minutes, kind == "interval");
        visible(self.time_row, kind == "fixed_time");
        visible(self.date, kind == "once");
        visible(self.cron, kind == "cron");
        let zoned = kind == "fixed_time" || kind == "cron";
        visible(self.time_zone, zoned);
        visible(self.webhook_note, kind == "webhook");
        let zone = &view.settings.scheduled_time_zone;
        set_label(
            self.zone,
            &format!("Times use {zone}, the server's time zone."),
        );
        visible(
            self.zone,
            zoned && !zone.is_empty() && input_text(self.time_zone).trim().is_empty(),
        );

        let bound = self.bound();
        visible(self.place, self.bot.value().is_empty());
        visible(self.thread.widget, self.mode.value() != "new_thread");
        visible(self.folder_row, !bound);
        visible(self.base_branch, self.folder.value() == "worktree");
        visible(self.model.widget, !bound);
        visible(self.plan, !bound);
        visible(self.thread_note, bound);
        let thread = self.thread.value().to_owned();
        let thread = if bound { thread } else { String::new() };
        if thread != self.thread_shown {
            // The permissions shown are the chosen thread's own, or the task's.
            let mode = self.chosen_thread(view).filter(|_| bound).map_or_else(
                || self.task.runtime_mode.clone(),
                |choice| choice.runtime_mode.clone(),
            );
            let mode = if mode.is_empty() {
                "approval-required".into()
            } else {
                mode
            };
            let options = self.permissions.options.clone();
            self.permissions.set(options, &mode);
            self.thread_shown = thread;
        }
        if bound {
            let model = self
                .chosen_thread(view)
                .map(|choice| choice.model_label.as_str())
                .filter(|label| !label.is_empty())
                .map_or_else(String::new, |label| format!(" ({label})"));
            set_label(
                self.thread_note,
                &format!(
                    "Runs use the thread's own model{model}, permissions and folder. A change of permissions here changes the thread."
                ),
            );
        }
        visible(self.asks, self.permissions.value() == "approval-required");
        let summary = self.summary(view);
        set_label(self.summary, &summary);
    }

    /// When and where the task will run, in a sentence.
    fn summary(&self, view: &ViewModel) -> String {
        let when = match self.kind.value() {
            "fixed_time" => {
                let days: Vec<usize> = (0..7)
                    .filter(|day| unsafe { Rcheckbox_is_checked(self.days[*day]) != 0 })
                    .collect();
                let days = match days.as_slice() {
                    [] | [0, 1, 2, 3, 4, 5, 6] => "every day".to_owned(),
                    [1, 2, 3, 4, 5] => "on weekdays".into(),
                    [0, 6] => "on weekends".into(),
                    days => format!(
                        "on {}",
                        days.iter()
                            .map(|day| DAYS[*day])
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                };
                let own = input_text(self.time_zone).trim().to_owned();
                let zone = if own.is_empty() {
                    &view.settings.scheduled_time_zone
                } else {
                    &own
                };
                let zone = if zone.is_empty() {
                    String::new()
                } else {
                    format!(" ({zone})")
                };
                format!("uns {days} at {}{zone}", input_text(self.time).trim())
            }
            "once" => format!("uns once on {}", input_text(self.date).trim()),
            "cron" => format!("uns on the schedule {}", input_text(self.cron).trim()),
            "interval" => format!("uns every {} minutes", input_text(self.minutes).trim()),
            _ => "uns whenever its webhook URL receives a request".into(),
        };
        let place = if self.mode.value() == "new_thread" {
            "in a new thread".to_owned()
        } else if self.thread.value().is_empty() {
            "in the thread its first run starts".into()
        } else {
            let title = self
                .chosen_thread(view)
                .map_or_else(|| self.thread.label(), |choice| choice.title.as_str());
            if self.mode.value() == "fresh_session" {
                format!("in “{title}” (fresh session)")
            } else {
                format!("in “{title}”")
            }
        };
        if unsafe { Rcheckbox_is_checked(self.enabled) } != 0 {
            format!("R{when} {place}.")
        } else {
            format!("Paused: r{when} {place} once enabled.")
        }
    }

    pub fn insert(&self, token: &str) {
        let mut text = editor_text(self.prompt);
        if !text.is_empty() && !text.ends_with([' ', '\n']) {
            text.push(' ');
        }
        text.push_str(token);
        unsafe { Rtext_editor_set_text(self.prompt, string(&text).as_ptr()) };
    }

    /// What saving sends; nothing, with the reason shown, when it can't.
    pub fn save(&self, view: &ViewModel) -> Vec<Event> {
        match self.read() {
            Ok(task) => {
                let mut events = Vec::new();
                let mode = self.permissions.value();
                if self.bound()
                    && self
                        .chosen_thread(view)
                        .is_some_and(|choice| !mode.is_empty() && choice.runtime_mode != mode)
                {
                    events.push(Event::SetThreadRuntimeMode {
                        thread_id: task.thread_id.clone(),
                        mode: mode.into(),
                    });
                }
                events.push(Event::SaveScheduled {
                    task: Box::new(task),
                });
                events
            }
            Err(error) => {
                set_label(self.error, error);
                Vec::new()
            }
        }
    }

    fn read(&self) -> Result<ScheduledTaskEdit, &'static str> {
        let mut task = self.task.clone();
        task.name = input_text(self.name).trim().into();
        task.prompt = editor_text(self.prompt);
        if task.name.is_empty() {
            return Err("Name the task.");
        }
        if task.prompt.trim().is_empty() {
            return Err("Write the prompt it sends.");
        }
        task.project_id = self.project.value().into();
        task.bot_id = self.bot.value().into();
        let in_project = task.bot_id.is_empty();
        if task.project_id.is_empty() && in_project {
            return Err("Choose a project.");
        }
        task.thread_mode = if in_project {
            self.mode.value()
        } else {
            "new_thread"
        }
        .into();
        task.thread_id = if task.thread_mode == "new_thread" {
            String::new()
        } else {
            self.thread.value().into()
        };
        task.workspace = if in_project {
            self.folder.value()
        } else {
            "root"
        }
        .into();
        task.base_branch = if task.workspace == "worktree" {
            input_text(self.base_branch).trim().into()
        } else {
            String::new()
        };
        let (instance, model) = self.model.value().split_once('|').unwrap_or_default();
        task.model_instance = instance.into();
        task.model = model.into();
        if !self.bound() {
            task.runtime_mode = self.permissions.value().into();
        }
        task.interaction_mode = if unsafe { Rcheckbox_is_checked(self.plan) } != 0 {
            "plan"
        } else {
            "default"
        }
        .into();
        task.results_to = self.results.value().into();
        task.precheck_command = input_text(self.precheck).trim().into();
        if task.bot_id.is_empty() && matches!(task.results_to.as_str(), "bot_chat" | "owner_inbox")
        {
            return Err("Choose the bot those results go to.");
        }
        task.schedule_kind = self.kind.value().into();
        task.enabled = unsafe { Rcheckbox_is_checked(self.enabled) != 0 };
        task.may_use_plan = unsafe { Rcheckbox_is_checked(self.plan_use) != 0 };
        task.run_at.clear();
        task.cron_expression = input_text(self.cron).trim().into();
        task.time_zone = input_text(self.time_zone).trim().into();
        match self.kind.value() {
            "cron" if task.cron_expression.split_whitespace().count() == 0 => {
                return Err("Write the cron expression.");
            }
            "interval" => {
                task.interval_minutes = input_text(self.minutes)
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|minutes| *minutes > 0)
                    .ok_or("Enter a positive interval.")?;
            }
            "fixed_time" => {
                let input = input_text(self.time);
                let (hour, minute) = input
                    .trim()
                    .split_once(':')
                    .ok_or("Enter the time as HH:MM.")?;
                let hour = hour
                    .parse::<u8>()
                    .ok()
                    .filter(|hour| *hour < 24)
                    .ok_or("Enter the time as HH:MM.")?;
                let minute = minute
                    .parse::<u8>()
                    .ok()
                    .filter(|minute| *minute < 60)
                    .ok_or("Enter the time as HH:MM.")?;
                task.time_of_day = format!("{hour:02}:{minute:02}");
                task.weekdays = self
                    .days
                    .iter()
                    .enumerate()
                    .filter(|(_, field)| unsafe { Rcheckbox_is_checked(**field) != 0 })
                    .map(|(day, _)| day as u8)
                    .collect();
                if task.weekdays.is_empty() {
                    return Err("Choose at least one day.");
                }
            }
            "once" => {
                let input = input_text(self.date);
                let local = DateTime::strptime("%Y-%m-%d %H:%M", input.trim())
                    .ok()
                    .and_then(|date| date.to_zoned(TimeZone::system()).ok())
                    .ok_or("Enter a local date and time as YYYY-MM-DD HH:MM.")?;
                if local <= Zoned::now() {
                    return Err("Choose a time that has not passed.");
                }
                task.run_at = local.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();
            }
            _ => {}
        }
        Ok(task)
    }
}
