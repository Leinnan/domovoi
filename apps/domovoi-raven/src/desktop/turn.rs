use domovoi_core::{
    Event,
    view::{
        BubbledRequestView, DelegateView, MachineHandoffView, PendingSendView, QueuedMessageView,
        SubscriptionChoiceView, ThreadMoveView, ThreadPageView, ThreadToolRowView, ThreadToolsView,
        UntrustedFolderView,
    },
};
use raven::*;

use super::schedule;
use super::ui::{Action, TextEdit};
use super::widgets::*;
use super::work::WorkCard;

pub struct Turn {
    work: WorkCard,
    scroll: Rid,
    queue: Rid,
    limit_card: Rid,
    limit_body: Rid,
    limit_state: Option<(String, String)>,
    choice_card: Rid,
    choice_body: Rid,
    choice_state: Option<SubscriptionChoiceView>,
    trust_card: Rid,
    trust_body: Rid,
    trust_state: Option<UntrustedFolderView>,
    status_card: Rid,
    status: Rid,
    progress_card: Rid,
    progress_body: Rid,
    progress_state: Option<(String, Option<String>, Option<String>)>,
    handoff: Rid,
    thread_move: Rid,
    delegates_card: Rid,
    delegates_body: Rid,
    delegates_state: Vec<DelegateView>,
    bubbled_card: Rid,
    bubbled_body: Rid,
    bubbled_state: (Vec<BubbledRequestView>, bool, String, bool),
    queue_state: (Vec<PendingSendView>, Vec<QueuedMessageView>, bool),
    handoff_state: Option<MachineHandoffView>,
    move_state: Option<ThreadMoveView>,
    tools: Rid,
    tools_state: Option<ThreadToolsView>,
    status_state: Vec<(String, Option<Event>)>,
}

impl Turn {
    pub fn new(parent: Rid) -> Self {
        let scroll = add(parent, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe { Rwidget_set_max_size(scroll, -1.0, 164.0) };
        let list = add(scroll, panel(R_WIDGET_VBOX, TIGHT));
        let work = WorkCard::new(list);
        let queue = add(list, panel(R_WIDGET_VBOX, TIGHT));
        let limit_card = add(list, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(limit_card, "limit-callout");
        unsafe {
            Rwidget_set_name(limit_card, c"limit-reset-callout".as_ptr());
            Rborder_set_padding(limit_card, 14.0, 10.0, 14.0, 10.0);
        }
        outline_from_theme(limit_card, 1.0);
        let limit_body = add(limit_card, panel(R_WIDGET_HBOX, 8.0));
        visible(limit_card, false);
        let choice_card = card(list, "card", 12.0, 9.0);
        unsafe { Rwidget_set_name(choice_card, c"subscription-choice".as_ptr()) };
        let choice_body = add(choice_card, panel(R_WIDGET_VBOX, 6.0));
        visible(choice_card, false);
        let trust_card = card(list, "card", 12.0, 9.0);
        unsafe { Rwidget_set_name(trust_card, c"untrusted-folder".as_ptr()) };
        let trust_body = add(trust_card, panel(R_WIDGET_VBOX, 6.0));
        visible(trust_card, false);
        let status_card = card(list, "card", 12.0, 9.0);
        let status = add(status_card, panel(R_WIDGET_VBOX, 6.0));
        visible(status_card, false);
        let progress_card = card(list, "card", 10.0, 6.0);
        unsafe { Rwidget_set_name(progress_card, c"work-progress-strip".as_ptr()) };
        let progress_body = add(progress_card, panel(R_WIDGET_VBOX, 8.0));
        visible(progress_card, false);
        let handoff = add(list, panel(R_WIDGET_VBOX, TIGHT));
        let thread_move = add(list, panel(R_WIDGET_VBOX, TIGHT));
        unsafe { Rwidget_set_name(thread_move, c"thread-move".as_ptr()) };
        let tools = add(list, panel(R_WIDGET_VBOX, TIGHT));
        unsafe { Rwidget_set_name(tools, c"thread-tools".as_ptr()) };
        let delegates_card = card(list, "card", 10.0, 6.0);
        unsafe { Rwidget_set_name(delegates_card, c"delegates-strip".as_ptr()) };
        let delegates_body = add(delegates_card, panel(R_WIDGET_VBOX, 6.0));
        visible(delegates_card, false);
        let bubbled_card = card(list, "card", 12.0, 8.0);
        unsafe { Rwidget_set_name(bubbled_card, c"bubbled-requests".as_ptr()) };
        let bubbled_body = add(bubbled_card, panel(R_WIDGET_VBOX, 6.0));
        visible(bubbled_card, false);
        visible(scroll, false);
        Self {
            work,
            scroll,
            queue,
            limit_card,
            limit_body,
            limit_state: None,
            choice_card,
            choice_body,
            choice_state: None,
            trust_card,
            trust_body,
            trust_state: None,
            status_card,
            status,
            progress_card,
            progress_body,
            progress_state: None,
            handoff,
            thread_move,
            delegates_card,
            delegates_body,
            delegates_state: Vec::new(),
            bubbled_card,
            bubbled_body,
            bubbled_state: (Vec::new(), false, String::new(), false),
            queue_state: Default::default(),
            handoff_state: None,
            move_state: None,
            tools,
            tools_state: None,
            status_state: Vec::new(),
        }
    }

    pub fn update(
        &mut self,
        thread: Option<&ThreadPageView>,
        inspect_pr: bool,
        switched: bool,
        actions: &Actions,
    ) {
        let Some(thread) = thread else {
            visible(self.scroll, false);
            return;
        };
        self.work.update(thread, inspect_pr, actions);
        if switched
            || self.queue_state.0 != thread.pending_sends
            || self.queue_state.1 != thread.queued
            || self.queue_state.2 != thread.queue_held
        {
            unsafe { Rwidget_clear_children(self.queue) };
            for pending in &thread.pending_sends {
                let item_card = card(self.queue, "queued-card", 12.0, 8.0);
                let row = add(item_card, panel(R_WIDGET_HBOX, 8.0));
                let glyph = icon(row, "loader", 13.0);
                let badge = add(
                    row,
                    label(
                        if pending.state == "waiting" {
                            "Waiting"
                        } else {
                            "Sending"
                        },
                        11.5,
                        true,
                    ),
                );
                class(badge, "queued-badge");
                let text = fill(row, label(&pending.text, 12.5, false));
                class(text, "row-title");
                let cancel = icon_button(
                    row,
                    "",
                    "x",
                    22.0,
                    22.0,
                    actions,
                    Action::core(Event::CancelSend {
                        id: pending.id.clone(),
                    }),
                    "Cancel",
                    "icon-btn",
                );
                unsafe {
                    Rlabel_set_wrap(badge, 0);
                    Rlabel_set_wrap(text, 0);
                    for w in [glyph, badge, text, cancel] {
                        Rslot_set_valign(w, R_VALIGN_CENTER);
                    }
                }
            }
            if thread.queue_held {
                let resume = add(
                    self.queue,
                    button(
                        "Resume queue",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::ResumeQueue),
                    ),
                );
                class(resume, "btn-primary btn-pill");
            }
            for queued in &thread.queued {
                let item_card = card(self.queue, "queued-card", 12.0, 8.0);
                let row = add(item_card, panel(R_WIDGET_HBOX, 6.0));
                let glyph = icon(row, "clock", 13.0);
                let badge = add(row, label("Queued", 11.5, true));
                class(badge, "queued-badge");
                let text = fill(row, label(&queued.text, 12.5, false));
                class(text, "row-title");
                let id = &queued.run_id;
                let edit_btn = icon_button(
                    row,
                    "",
                    "pencil",
                    22.0,
                    22.0,
                    actions,
                    Action::EditText {
                        title: "Edit queued message",
                        initial: queued.text.clone(),
                        edit: TextEdit::Queue(id.clone()),
                    },
                    "Edit queued message",
                    "icon-btn",
                );
                let up_btn = icon_button(
                    row,
                    "",
                    "arrow-up",
                    22.0,
                    22.0,
                    actions,
                    Action::core(Event::MoveQueued {
                        run_id: id.clone(),
                        delta: -1,
                    }),
                    "Move up",
                    "icon-btn",
                );
                enabled(up_btn, !queued.first);
                let down_btn = icon_button(
                    row,
                    "",
                    "arrow-down",
                    22.0,
                    22.0,
                    actions,
                    Action::core(Event::MoveQueued {
                        run_id: id.clone(),
                        delta: 1,
                    }),
                    "Move down",
                    "icon-btn",
                );
                enabled(down_btn, !queued.last);
                if queued.can_steer {
                    let steer = icon_button(
                        row,
                        "",
                        "send",
                        22.0,
                        22.0,
                        actions,
                        Action::core(Event::SteerQueued { run_id: id.clone() }),
                        "Steer now",
                        "icon-btn",
                    );
                    unsafe { Rslot_set_valign(steer, R_VALIGN_CENTER) };
                }
                let cancel_btn = icon_button(
                    row,
                    "",
                    "x",
                    22.0,
                    22.0,
                    actions,
                    Action::core(Event::CancelQueued { run_id: id.clone() }),
                    "Remove from queue",
                    "icon-btn",
                );
                unsafe {
                    Rlabel_set_wrap(badge, 0);
                    Rlabel_set_wrap(text, 0);
                    for w in [glyph, badge, text, edit_btn, up_btn, down_btn, cancel_btn] {
                        Rslot_set_valign(w, R_VALIGN_CENTER);
                    }
                }
            }
            self.queue_state = (
                thread.pending_sends.clone(),
                thread.queued.clone(),
                thread.queue_held,
            );
        }
        let mut status = Vec::new();
        if !thread.background.is_empty() {
            status.push((thread.background.clone(), None));
        }
        let running_tasks: Vec<_> = thread
            .background_tasks
            .iter()
            .filter(|t| t.running)
            .collect();
        if !running_tasks.is_empty() {
            let label = if running_tasks.len() == 1 {
                "Tasks · 1 running · Inspect".to_owned()
            } else {
                format!("Tasks · {} running · Inspect", running_tasks.len())
            };
            status.push((label, Some(Event::OpenTasksPanel)));
        }
        for task in running_tasks.iter().take(2) {
            let text = [
                task.label.as_str(),
                task.progress.as_deref().unwrap_or(&task.status),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let ev = task
                .child_thread_id
                .clone()
                .map(|thread_id| Event::InspectBackgroundTask {
                    task_id: task.id.clone(),
                    thread_id,
                })
                .or(Some(Event::OpenTasksPanel));
            status.push((text, ev));
        }
        for child in &thread.waiting_children {
            status.push((
                format!("Waiting · {}", child.title),
                Some(Event::SelectThread {
                    thread_id: child.thread_id.clone(),
                }),
            ));
        }
        for task in &thread.scheduled_tasks {
            let state = schedule::status_text(
                &task.run_state,
                &task.blocked_by_policy,
                &task.last_run_status,
                task.enabled,
            );
            let next = schedule::next_run(
                &task.next_run,
                &task.next_run_at,
                task.enabled,
                &task.schedule_kind,
            )
            .map_or_else(String::new, |next| format!(" · next {next}"));
            status.push((
                format!("{} · {} · {state}{next}", task.name, task.schedule),
                None,
            ));
            for problem in [&task.blocked_by_policy, &task.last_error] {
                if !problem.is_empty() {
                    status.push((problem.clone(), None));
                }
            }
            if task.schedule_kind != "webhook" && task.blocked_by_policy.is_empty() {
                status.push((
                    "Run now".into(),
                    Some(Event::RunScheduledNow {
                        id: task.id.clone(),
                    }),
                ));
            }
        }
        let limit_state = (!thread.limit_resets.is_empty())
            .then(|| (thread.limit_resets.clone(), thread.limit_plan.clone()));
        if switched || self.limit_state != limit_state {
            self.limit_state.clone_from(&limit_state);
            unsafe { Rwidget_clear_children(self.limit_body) };
            if let Some((resets, plan)) = &limit_state {
                let icon_widget = icon(self.limit_body, "clock", 15.0);
                let title = add(
                    self.limit_body,
                    label(&format!("Usage limit resets {resets}"), 13.0, false),
                );
                class(title, "row-title");
                fill(self.limit_body, unsafe { Rwidget_create(R_WIDGET_SPACER) });
                let actions_row = add(self.limit_body, panel(R_WIDGET_HBOX, 8.0));
                unsafe {
                    for widget in [icon_widget, title, actions_row] {
                        Rslot_set_valign(widget, R_VALIGN_CENTER);
                    }
                }
                if plan.is_empty() {
                    let snooze = add(
                        actions_row,
                        button(
                            "Snooze until reset",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::core(Event::PlanForLimitReset { snooze: true }),
                        ),
                    );
                    class(snooze, "btn-secondary btn-pill");
                    let resume = add(
                        actions_row,
                        button(
                            "Resume at reset",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::core(Event::PlanForLimitReset { snooze: false }),
                        ),
                    );
                    class(resume, "btn-limit btn-pill");
                } else {
                    let cancel = add(
                        actions_row,
                        button(
                            "Cancel recovery plan",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::core(Event::CancelLimitPlan),
                        ),
                    );
                    class(cancel, "btn-secondary btn-pill");
                }
            }
        }
        visible(self.limit_card, limit_state.is_some());
        if switched || self.choice_state != thread.subscription_choice {
            self.choice_state.clone_from(&thread.subscription_choice);
            unsafe { Rwidget_clear_children(self.choice_body) };
            if let Some(choice) = &self.choice_state {
                subscription_choice(self.choice_body, choice, actions);
            }
        }
        visible(self.choice_card, self.choice_state.is_some());
        if switched || self.trust_state != thread.untrusted_folder {
            self.trust_state.clone_from(&thread.untrusted_folder);
            unsafe { Rwidget_clear_children(self.trust_body) };
            if let Some(folder) = &self.trust_state {
                untrusted_folder(self.trust_body, folder, actions);
            }
        }
        visible(self.trust_card, self.trust_state.is_some());
        if switched || self.status_state != status {
            unsafe { Rwidget_clear_children(self.status) };
            for (text, event) in &status {
                if let Some(event) = event {
                    let control = add(
                        self.status,
                        button(text, R_BUTTON_DEFAULT, actions, Action::core(event.clone())),
                    );
                    class(control, "btn-secondary btn-pill");
                } else {
                    let text_widget = add(self.status, label(text, 13.0, false));
                    class(text_widget, "meta");
                }
            }
            for task in thread
                .scheduled_tasks
                .iter()
                .filter(|task| task.relation == "bound")
            {
                add(
                    self.status,
                    button(
                        &format!("Edit schedule · {}", task.name),
                        R_BUTTON_FLAT,
                        actions,
                        Action::EditSchedule(task.id.clone()),
                    ),
                );
            }
            self.status_state = status;
        }
        let progress_next = {
            let plan_part = thread.plan.as_ref().map(|plan| {
                if plan.label.is_empty() {
                    if plan.can_implement {
                        "Plan ready".to_owned()
                    } else {
                        "Plan accepted".to_owned()
                    }
                } else {
                    plan.label.clone()
                }
            });
            let task_part = thread
                .tasks
                .as_ref()
                .filter(|tasks| !tasks.label.is_empty())
                .map(|tasks| {
                    let run = if tasks.previous_run {
                        " (previous run)"
                    } else {
                        ""
                    };
                    let why = tasks
                        .explanation
                        .as_ref()
                        .map_or_else(String::new, |why| format!("\n{why}"));
                    format!("{}{run}{why}", tasks.label)
                });
            let summary = [plan_part, task_part]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            if summary.is_empty() || !thread.shows_work {
                None
            } else {
                let implement_id = thread
                    .plan
                    .as_ref()
                    .filter(|plan| plan.can_implement && !plan.plan_id.is_empty())
                    .map(|plan| plan.plan_id.clone());
                let task_count = thread
                    .tasks
                    .as_ref()
                    .filter(|tasks| tasks.total > 0)
                    .map(|tasks| format!("{}/{}", tasks.done, tasks.total));
                Some((summary, task_count, implement_id))
            }
        };
        if switched || self.progress_state != progress_next {
            unsafe { Rwidget_clear_children(self.progress_body) };
            if let Some((summary, task_count, implement_id)) = &progress_next {
                let heading = add(self.progress_body, panel(R_WIDGET_HBOX, 8.0));
                let glyph = icon(heading, "list-todo", 15.0);
                let title = fill(heading, label("Plan progress", 13.0, false));
                class(title, "row-title");
                unsafe {
                    Rlabel_set_wrap(title, 1);
                    Rslot_set_valign(glyph, R_VALIGN_CENTER);
                    Rslot_set_valign(title, R_VALIGN_CENTER);
                }
                if let Some(count) = task_count {
                    let count_lbl = add(heading, label(count, 12.0, false));
                    class(count_lbl, "chip");
                    unsafe {
                        Rlabel_set_wrap(count_lbl, 0);
                        Rslot_set_valign(count_lbl, R_VALIGN_CENTER);
                    }
                }
                if let Some(plan_id) = implement_id {
                    let btn = add(
                        heading,
                        button(
                            "Implement Plan",
                            R_BUTTON_DEFAULT,
                            actions,
                            Action::core(Event::ImplementPlan {
                                plan_id: plan_id.clone(),
                            }),
                        ),
                    );
                    class(btn, "chip plan-on");
                    unsafe { Rslot_set_valign(btn, R_VALIGN_CENTER) };
                }
                let detail = add(self.progress_body, label(summary, 12.0, false));
                class(detail, "meta");
                unsafe { Rlabel_set_wrap(detail, 1) };
            }
            self.progress_state = progress_next;
        }
        visible(self.progress_card, self.progress_state.is_some());
        if switched || self.handoff_state != thread.machine_handoff {
            unsafe { Rwidget_clear_children(self.handoff) };
            if let Some(handoff) = &thread.machine_handoff {
                self.handoff(handoff, actions);
            }
            self.handoff_state.clone_from(&thread.machine_handoff);
        }
        if switched || self.tools_state != thread.tools {
            unsafe { Rwidget_clear_children(self.tools) };
            if let Some(sheet) = thread.tools.as_ref().filter(|sheet| sheet.open) {
                thread_tools(self.tools, sheet, actions);
            }
            self.tools_state.clone_from(&thread.tools);
        }
        visible(
            self.tools,
            self.tools_state.as_ref().is_some_and(|sheet| sheet.open),
        );
        if switched || self.move_state != thread.thread_move {
            unsafe { Rwidget_clear_children(self.thread_move) };
            if let Some(sheet) = thread.thread_move.as_ref().filter(|sheet| sheet.picker) {
                self.thread_move(sheet, actions);
            }
            self.move_state.clone_from(&thread.thread_move);
        }
        visible(
            self.thread_move,
            self.move_state.as_ref().is_some_and(|sheet| sheet.picker),
        );
        if switched || self.delegates_state != thread.delegates {
            unsafe { Rwidget_clear_children(self.delegates_body) };
            self.delegates(&thread.delegates, actions);
            self.delegates_state.clone_from(&thread.delegates);
        }
        visible(self.delegates_card, !self.delegates_state.is_empty());
        let bubbled_key = (
            thread.bubbled_requests.clone(),
            thread.is_read_only_subagent,
            thread.subagent_meta.clone(),
            thread.has_native_child_work,
        );
        if switched || self.bubbled_state != bubbled_key {
            unsafe { Rwidget_clear_children(self.bubbled_body) };
            self.render_bubbled_and_bar(thread, actions);
            self.bubbled_state = bubbled_key;
        }
        visible(
            self.bubbled_card,
            !thread.bubbled_requests.is_empty() || thread.is_read_only_subagent,
        );
        visible(self.queue, unsafe {
            Rwidget_get_child_count(self.queue) > 0
        });
        visible(self.status_card, !self.status_state.is_empty());
        visible(self.handoff, unsafe {
            Rwidget_get_child_count(self.handoff) > 0
        });
        visible(
            self.scroll,
            [
                self.work.root,
                self.queue,
                self.limit_card,
                self.choice_card,
                self.trust_card,
                self.status_card,
                self.progress_card,
                self.handoff,
                self.thread_move,
                self.tools,
                self.delegates_card,
                self.bubbled_card,
            ]
            .into_iter()
            .any(|widget| unsafe { Rwidget_get_visibility(widget) == R_VISIBLE }),
        );
    }

    /// The tasks this thread gave other models: a count, then a row per
    /// child with Stop while it works and a button that opens it.
    fn delegates(&self, delegates: &[DelegateView], actions: &Actions) {
        if delegates.is_empty() {
            return;
        }
        let heading = add(self.delegates_body, panel(R_WIDGET_HBOX, 8.0));
        let glyph = icon(heading, "bot", 15.0);
        let title = fill(heading, label(&delegate_summary(delegates), 13.0, false));
        class(title, "row-title");
        if delegates.iter().any(|d| d.can_stop) {
            let stop_all = add(
                heading,
                button(
                    "Stop all",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::StopAllDelegates),
                ),
            );
            class(stop_all, "btn-secondary");
        }
        unsafe {
            Rslot_set_valign(glyph, R_VALIGN_CENTER);
            Rslot_set_valign(title, R_VALIGN_CENTER);
        }
        for delegate in delegates {
            let row = add(self.delegates_body, panel(R_WIDGET_HBOX, 6.0));
            let text = fill(row, panel(R_WIDGET_VBOX, TIGHT));
            let name = add(text, label(&delegate.title, 12.5, false));
            unsafe { Rlabel_set_wrap(name, 0) };
            let detail = [delegate.model.as_str(), delegate.progress.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let meta = add(text, label(&detail, 11.5, false));
            class(meta, "meta");
            if delegate.can_stop {
                let stop = icon_button(
                    row,
                    "",
                    "square",
                    22.0,
                    22.0,
                    actions,
                    Action::core(Event::StopDelegate {
                        thread_id: delegate.thread_id.clone(),
                    }),
                    "Stop",
                    "icon-btn",
                );
                unsafe { Rslot_set_valign(stop, R_VALIGN_CENTER) };
            }
            let open = icon_button(
                row,
                "",
                "arrow-right",
                22.0,
                22.0,
                actions,
                Action::core(Event::SelectThread {
                    thread_id: delegate.thread_id.clone(),
                }),
                "Open",
                "icon-btn",
            );
            unsafe { Rslot_set_valign(open, R_VALIGN_CENTER) };
        }
    }

    /// Renders actionable bubbled child requests and the read-only subagent bar.
    fn render_bubbled_and_bar(&self, thread: &ThreadPageView, actions: &Actions) {
        if thread.is_read_only_subagent {
            let row = add(self.bubbled_body, panel(R_WIDGET_HBOX, 8.0));
            let glyph = icon(row, "bot", 15.0);
            let info = if thread.subagent_meta.is_empty() {
                "Read-only subagent · Runs on its own".to_owned()
            } else {
                format!("Read-only subagent · {}", thread.subagent_meta)
            };
            let lbl = fill(row, label(&info, 12.5, false));
            class(lbl, "meta");
            unsafe {
                Rslot_set_valign(glyph, R_VALIGN_CENTER);
                Rslot_set_valign(lbl, R_VALIGN_CENTER);
            }
            if thread.has_native_child_work {
                let work = add(
                    row,
                    button(
                        "Subagent work",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::LoadNativeChildWork),
                    ),
                );
                class(work, "btn-secondary");
            }
            if let Some(parent) = &thread.parent {
                let open_p = add(
                    row,
                    button(
                        "Open parent",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::SelectThread {
                            thread_id: parent.thread_id.clone(),
                        }),
                    ),
                );
                class(open_p, "btn-secondary");
            }
        }
        for req in &thread.bubbled_requests {
            let row = add(self.bubbled_body, panel(R_WIDGET_HBOX, 8.0));
            let glyph = icon(row, "hand", 14.0);
            let col = fill(row, panel(R_WIDGET_VBOX, TIGHT));
            let rel = match req.relation.as_str() {
                "side_chat" => "Side thread",
                "fork" => "Fork",
                _ => "Subagent",
            };
            let headline = format!("{rel} · {} — {}", req.thread_title, req.title);
            let title = add(col, label(&headline, 12.5, true));
            class(title, "row-title");
            if !req.detail.is_empty() {
                let detail = add(col, label(&req.detail, 11.5, false));
                class(detail, "meta");
            }
            unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
            if req.kind == "approval" && !req.request_id.is_empty() {
                let allow = add(
                    row,
                    button(
                        "Approve",
                        R_BUTTON_PRIMARY,
                        actions,
                        Action::core(Event::RespondChildRequest {
                            thread_id: req.thread_id.clone(),
                            request_id: req.request_id.clone(),
                            decision: "accept".into(),
                        }),
                    ),
                );
                let deny = add(
                    row,
                    button(
                        "Decline",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::RespondChildRequest {
                            thread_id: req.thread_id.clone(),
                            request_id: req.request_id.clone(),
                            decision: "decline".into(),
                        }),
                    ),
                );
                class(allow, "btn-primary");
                class(deny, "btn-secondary");
            }
            let open = add(
                row,
                button(
                    "Open",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::SelectThread {
                        thread_id: req.thread_id.clone(),
                    }),
                ),
            );
            class(open, "btn-secondary");
        }
    }

    /// The form that moves the thread to another project or folder.
    fn thread_move(&self, state: &ThreadMoveView, actions: &Actions) {
        let row = self.thread_move;
        let act = |action: &str, value: String| {
            Action::core(Event::ThreadMove {
                action: action.into(),
                value,
            })
        };
        add(row, label("Move to project", 13.0, false));
        let about = add(
            row,
            label(
                "The next turn works there. Files and branches of the old folder stay where they are.",
                12.0,
                false,
            ),
        );
        class(about, "meta");
        unsafe { Rlabel_set_wrap(about, 1) };
        if !state.projects.is_empty() {
            let combo = add(row, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
            unsafe {
                Rwidget_set_name(combo, c"thread-move-project".as_ptr());
                Rwidget_set_accessible_name(combo, c"Project".as_ptr());
            }
            combo_items(
                combo,
                std::iter::once("Choose a project")
                    .chain(state.projects.iter().map(|project| project.label.as_str())),
                Some(
                    state
                        .projects
                        .iter()
                        .position(|project| project.value == state.project)
                        .map_or(0, |index| index + 1),
                ),
            );
            let projects = state.projects.clone();
            on_combo(combo, actions, move |index| {
                let chosen = usize::try_from(index - 1)
                    .ok()
                    .and_then(|index| projects.get(index));
                Action::core(Event::ThreadMove {
                    action: "project".into(),
                    value: chosen
                        .map(|project| project.value.clone())
                        .unwrap_or_default(),
                })
            });
        }
        let folder = add(row, input("Or a folder on the machine", &state.path));
        if let Some(error) = &state.error {
            let error = add(row, label(error, 13.0, false));
            unsafe { Rlabel_set_wrap(error, 1) };
        }
        let confirm = add(
            row,
            button(
                if state.moving { "Moving…" } else { "Move" },
                R_BUTTON_PRIMARY,
                actions,
                Action::ThreadMoveConfirm(folder),
            ),
        );
        unsafe { Rwidget_set_name(confirm, c"thread-move-confirm".as_ptr()) };
        enabled(confirm, !state.moving);
        let cancel = add(
            row,
            button(
                "Cancel",
                R_BUTTON_FLAT,
                actions,
                act("close", String::new()),
            ),
        );
        unsafe { Rwidget_set_name(cancel, c"thread-move-cancel".as_ptr()) };
    }

    fn handoff(&self, state: &MachineHandoffView, actions: &Actions) {
        let row = self.handoff;
        let handoff = |action: &str, value: String| {
            Action::core(Event::ThreadHandoff {
                action: action.into(),
                value,
            })
        };
        if !state.status.is_empty() {
            add(row, label(&state.status, 13.0, false));
        }
        if let Some(error) = &state.error {
            add(row, label(error, 13.0, false));
        }
        if state.can_decline {
            add(
                row,
                button(
                    "Cancel move",
                    R_BUTTON_FLAT,
                    actions,
                    handoff("cancel", String::new()),
                ),
            );
        }
        if state.can_open && state.locked && !state.picker {
            add(
                row,
                button(
                    "Review move…",
                    R_BUTTON_DEFAULT,
                    actions,
                    handoff("open", String::new()),
                ),
            );
        }
        if state.picker {
            if state.linked_enabled {
                for (name, action, values, selected) in [
                    (
                        "Destination",
                        "environment",
                        &state.peers,
                        &state.environment,
                    ),
                    ("Project", "project", &state.projects, &state.project),
                    ("Model", "model", &state.models, &state.model),
                ] {
                    if values.is_empty() {
                        continue;
                    }
                    let combo = add(row, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
                    unsafe { Rwidget_set_accessible_name(combo, string(name).as_ptr()) };
                    combo_items(
                        combo,
                        std::iter::once(name).chain(values.iter().map(|item| item.label.as_str())),
                        Some(
                            values
                                .iter()
                                .position(|item| &item.value == selected)
                                .map_or(0, |index| index + 1),
                        ),
                    );
                    let choices = values.clone();
                    on_combo(combo, actions, move |index| {
                        if let Some(item) = usize::try_from(index - 1)
                            .ok()
                            .and_then(|index| choices.get(index))
                        {
                            Action::core(Event::ThreadHandoff {
                                action: action.into(),
                                value: item.value.clone(),
                            })
                        } else {
                            Action::RefreshForm
                        }
                    });
                }
                if state.can_clone {
                    if !state.clone_url.is_empty() {
                        let source = add(row, label(&state.clone_url, 12.0, false));
                        class(source, "meta");
                    }
                    add(
                        row,
                        button(
                            "Clone project on destination",
                            R_BUTTON_FLAT,
                            actions,
                            handoff("clone", String::new()),
                        ),
                    );
                }
                if !state.permissions.is_empty() {
                    add(
                        row,
                        label(&format!("Permissions · {}", state.permissions), 13.0, false),
                    );
                }
                let prompt = add(
                    row,
                    input("Continuation instructions (optional)", &state.prompt),
                );
                let move_button = add(
                    row,
                    button(
                        "Move conversation",
                        R_BUTTON_PRIMARY,
                        actions,
                        Action::HandoffConfirm(prompt),
                    ),
                );
                enabled(move_button, state.can_confirm);
            } else {
                add(
                    row,
                    button(
                        "Enable linked environments",
                        R_BUTTON_DEFAULT,
                        actions,
                        handoff("enable", String::new()),
                    ),
                );
            }
        }
        if state.picker {
            add(
                row,
                button(
                    "Close handoff",
                    R_BUTTON_FLAT,
                    actions,
                    handoff("close", String::new()),
                ),
            );
        }
        if (state.picker && state.linked_enabled)
            || (state.departed && !state.destination_connected)
        {
            let field = add(row, input("Destination pairing link", ""));
            unsafe { Rtext_input_set_password(field, 1) };
            let (title, next) = if state.departed {
                ("Open destination", "openDestination")
            } else {
                ("Link machine with full access", "link")
            };
            add(
                row,
                button(
                    title,
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::HandoffPairing { field, next },
                ),
            );
        } else if state.departed {
            add(
                row,
                button(
                    "Open destination",
                    R_BUTTON_DEFAULT,
                    actions,
                    handoff("openDestination", String::new()),
                ),
            );
        }
    }
}

/// "Delegated · 2 working · 1 done".
fn delegate_summary(delegates: &[DelegateView]) -> String {
    let count = |statuses: &[&str]| {
        delegates
            .iter()
            .filter(|delegate| statuses.contains(&delegate.status.as_str()))
            .count()
    };
    let parts = [
        (count(&["working"]), "working"),
        (count(&["approval"]), "waiting"),
        (count(&["failed"]), "failed"),
        (count(&["interrupted"]), "stopped"),
        (count(&["completed", "idle"]), "done"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, word)| format!("{n} {word}"))
    .collect::<Vec<_>>();
    if parts.is_empty() {
        "Delegated".to_owned()
    } else {
        format!("Delegated · {}", parts.join(" · "))
    }
}

/// The thread's own switches: each server and skill on, off, or as the
/// settings have it.
fn thread_tools(list: Rid, state: &ThreadToolsView, actions: &Actions) {
    add(list, label("Tools", 13.0, false));
    if !state.error.is_empty() {
        note(list, &state.error, "error-text");
    } else if !state.loaded {
        note(list, "Loading tools…", "meta");
    } else {
        note(list, "A change reaches the agent at its next turn.", "meta");
        if state.servers.is_empty() {
            note(
                list,
                "No MCP servers. Add them in Settings, under Tools.",
                "meta",
            );
        }
        for server in &state.servers {
            thread_tool(list, "server", server, actions);
        }
        if !state.skills.is_empty() {
            note(list, "Skills", "meta");
        }
        for skill in &state.skills {
            thread_tool(list, "skill", skill, actions);
        }
    }
    let close = chip(
        list,
        "Done",
        actions,
        Action::core(Event::ThreadTools {
            action: "close".into(),
            name: String::new(),
            value: String::new(),
        }),
    );
    name(close, "thread-tools-close");
}

fn thread_tool(list: Rid, kind: &'static str, tool: &ThreadToolRowView, actions: &Actions) {
    const CHOICES: [&str; 3] = ["default", "on", "off"];
    let line = row(list, 8.0);
    wide(line, &tool.name, 13.0, "");
    let combo = add(line, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    unsafe {
        Rwidget_set_accessible_name(combo, string(&tool.name).as_ptr());
        Rwidget_set_tooltip(combo, string(&tool.detail).as_ptr());
    }
    name(combo, &format!("thread-{kind}:{}", tool.name));
    combo_items(
        combo,
        [tool.default_label.as_str(), "On", "Off"],
        CHOICES.iter().position(|choice| *choice == tool.choice),
    );
    let tool = tool.name.clone();
    on_combo(combo, actions, move |index| {
        let chosen = usize::try_from(index).ok().and_then(|i| CHOICES.get(i));
        Action::core(Event::ThreadTools {
            action: kind.into(),
            name: tool.clone(),
            value: (*chosen.unwrap_or(&"default")).into(),
        })
    });
}
