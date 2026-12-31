//! The unified **Tasks** pane (upgraded in place from `AgentsPane`):
//! combines Running & Finished subagents, delegated tasks, background shell
//! commands, monitors, and schedules, with inline `$ command` / stdout / exit
//! code inspection, concurrent swimlane rollup, dismiss/restore, and in-panel
//! transcript drill-down (`CloseTaskInspector` / `InspectBackgroundTask`).

use domovoi_core::Event;
use domovoi_core::view::{
    AgentsView, BackgroundTaskView, NativeChildWorkView, TaskInspectorView, ThreadPageView,
};
use raven::*;

use super::ui::Action;
use super::widgets::*;

pub struct AgentsPane {
    pub root: Rid,
    body: Rid,
    signature: String,
    /// The follow-up composer of the inspected task. It stays while the
    /// transcript above it is drawn again, so typing is not interrupted.
    composer: Rid,
    editor: Rid,
    send: Rid,
    /// The task and draft revision the editor shows.
    shown_draft: Option<(String, u32)>,
}

impl AgentsPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_MD));
        unsafe { Rwidget_set_name(root, c"agents-pane".as_ptr()) };
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let body = add(scroll, panel(R_WIDGET_VBOX, SPACE_SM));
        let composer = card(root, "composer", 12.0, 10.0);
        let column = add(composer, panel(R_WIDGET_VBOX, 6.0));
        let editor = add(column, unsafe { Rtext_editor_create(c"".as_ptr()) });
        class(editor, "composer-editor");
        unsafe {
            Rwidget_set_name(editor, c"task-composer".as_ptr());
            Rwidget_set_accessible_name(editor, c"Message to the task".as_ptr());
            Rwidget_set_size(editor, 0.0, EDITOR_LINE);
            Rtext_editor_set_line_numbers(editor, 0);
            Rtext_editor_set_auto_pairs(editor, 0);
            Rtext_editor_set_tab_inserts_spaces(editor, 0);
            Rtext_editor_set_word_wrap(editor, 1);
            Rtext_editor_set_placeholder(editor, c"Send a follow-up to this task".as_ptr());
        }
        on_editor_text(editor, actions, |text| {
            Action::core(Event::SetTaskInspectorDraft { text })
        });
        let send = add(
            column,
            button(
                "Send",
                R_BUTTON_PRIMARY,
                actions,
                Action::core(Event::SendTaskInspectorMessage),
            ),
        );
        visible(composer, false);
        Self {
            root,
            body,
            signature: String::new(),
            composer,
            editor,
            send,
            shown_draft: None,
        }
    }

    /// The composer follows the inspector on every update, typing included.
    fn update_composer(&mut self, inspector: Option<&TaskInspectorView>) {
        let writable = inspector.filter(|i| i.can_message);
        visible(self.composer, writable.is_some());
        let Some(inspector) = writable else {
            self.shown_draft = None;
            return;
        };
        let shown = (inspector.thread_id.clone(), inspector.draft_revision);
        if self.shown_draft.as_ref() != Some(&shown) {
            if !editor_text_matches(self.editor, &inspector.draft) {
                unsafe { Rtext_editor_set_text(self.editor, string(&inspector.draft).as_ptr()) };
            }
            self.shown_draft = Some(shown);
        }
        enabled(self.send, inspector.can_send);
        editor_height(self.editor);
    }

    pub fn update(
        &mut self,
        thread: Option<&ThreadPageView>,
        inspector: Option<&TaskInspectorView>,
        actions: &Actions,
    ) {
        self.update_composer(inspector);
        let sig = format!(
            "{:?}|{:?}|{:?}|{:?}",
            thread.map(|t| (
                &t.id,
                &t.background_tasks,
                t.dismissed_tasks_count,
                &t.agents,
            )),
            thread.map(|t| (
                t.native_child_work_loading,
                &t.native_child_work,
                t.has_native_child_work
            )),
            inspector.map(|i| (
                &i.task_id,
                &i.thread_id,
                &i.status,
                i.loading,
                i.items.len()
            )),
            inspector.is_some(),
        );
        if self.signature == sig {
            return;
        }
        self.signature = sig;
        unsafe { Rwidget_clear_children(self.body) };

        if let Some(inspector) = inspector {
            self.render_inspector(inspector, actions);
            return;
        }

        let Some(thread) = thread else {
            let empty = add(
                self.body,
                label("Open a conversation to inspect its tasks.", 13.0, false),
            );
            class(empty, "muted");
            return;
        };

        let running: Vec<&BackgroundTaskView> = thread
            .background_tasks
            .iter()
            .filter(|t| t.running)
            .collect();
        let finished: Vec<&BackgroundTaskView> = thread
            .background_tasks
            .iter()
            .filter(|t| !t.running)
            .collect();

        // Header + actions
        let header = add(self.body, panel(R_WIDGET_HBOX, 8.0));
        let heading_text = if running.is_empty() {
            "Tasks".to_owned()
        } else {
            format!("Tasks · {} running", running.len())
        };
        let heading = fill(header, label(&heading_text, 16.0, true));
        unsafe { Rslot_set_valign(heading, R_VALIGN_CENTER) };

        let family_btn = add(
            header,
            button(
                if thread.agents.as_ref().is_some_and(|a| a.family_loading) {
                    "Loading family…"
                } else {
                    "Load family"
                },
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::LoadThreadFamily),
            ),
        );
        class(family_btn, "btn-secondary");
        enabled(
            family_btn,
            !thread.agents.as_ref().is_some_and(|a| a.family_loading),
        );

        if !finished.is_empty() {
            let clear = add(
                header,
                button(
                    "Clear finished",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::ClearFinishedBackgroundTasks),
                ),
            );
            class(clear, "btn-secondary");
        }

        if running
            .iter()
            .any(|t| t.kind == "delegated" || t.status == "waiting")
        {
            let stop_all = add(
                header,
                button(
                    "Stop all",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::StopAllDelegates),
                ),
            );
            class(stop_all, "btn-secondary");
        }

        if let Some(agents) = &thread.agents
            && agents.rows.len() >= 2
        {
            self.render_rollup(agents);
        }

        if !running.is_empty() {
            let lbl = add(
                self.body,
                label(&format!("Running {}", running.len()), 12.5, true),
            );
            class(lbl, "meta");
            for task in &running {
                self.render_task(task, actions);
            }
        }

        if !finished.is_empty() {
            let lbl = add(
                self.body,
                label(&format!("Finished {}", finished.len()), 12.5, true),
            );
            class(lbl, "meta");
            for task in &finished {
                self.render_task(task, actions);
            }
        }

        if running.is_empty() && finished.is_empty() {
            if thread.dismissed_tasks_count > 0 {
                let row = add(self.body, panel(R_WIDGET_HBOX, 8.0));
                let empty = fill(row, label("All finished tasks dismissed.", 13.0, false));
                class(empty, "muted");
                let restore = add(
                    row,
                    button(
                        &format!("Show {} dismissed", thread.dismissed_tasks_count),
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::RestoreDismissedBackgroundTasks),
                    ),
                );
                class(restore, "btn-secondary");
            } else {
                let empty = add(
                    self.body,
                    label(
                        "No agents or background commands on this session yet.",
                        13.0,
                        false,
                    ),
                );
                class(empty, "muted");
            }
        } else if thread.dismissed_tasks_count > 0 {
            let row = add(self.body, panel(R_WIDGET_HBOX, 8.0));
            let restore = add(
                row,
                button(
                    &format!("Show {} dismissed", thread.dismissed_tasks_count),
                    R_BUTTON_FLAT,
                    actions,
                    Action::core(Event::RestoreDismissedBackgroundTasks),
                ),
            );
            class(restore, "btn-secondary");
        }

        // Read-only Antigravity native child work
        if thread.has_native_child_work || !thread.native_child_work.is_empty() {
            self.render_native_work(
                &thread.native_child_work,
                thread.native_child_work_loading,
                actions,
            );
        }
    }

    fn render_rollup(&self, agents: &AgentsView) {
        let card = card(self.body, "card", 12.0, 9.0);
        let col = add(card, panel(R_WIDGET_VBOX, 6.0));
        let row = add(col, panel(R_WIDGET_HBOX, 12.0));
        let mut parts = Vec::new();
        if agents.active_count > 0 {
            parts.push(format!("{} working", agents.active_count));
        }
        if agents.waiting_count > 0 {
            parts.push(format!("{} waiting", agents.waiting_count));
        }
        if !agents.wall_label.is_empty() {
            parts.push(format!("{} wall", agents.wall_label));
        }
        if !agents.compute_label.is_empty() && agents.compute_label != agents.wall_label {
            parts.push(format!("{} compute", agents.compute_label));
        }
        if !agents.cost_summary.is_empty() {
            parts.push(agents.cost_summary.clone());
        }
        let text = if parts.is_empty() {
            format!("{} agents", agents.rows.len())
        } else {
            parts.join(" · ")
        };
        let lbl = fill(row, label(&text, 12.5, false));
        class(lbl, "meta");
        if agents.family_loaded {
            let fam = add(row, label("Family loaded", 11.5, false));
            class(fam, "muted");
        }
        for agent in agents.rows.iter().take(6) {
            let lane = add(col, panel(R_WIDGET_HBOX, 0.0));
            unsafe { Rwidget_set_min_size(lane, -1.0, 5.0) };
            let lead = agent.lane_start;
            let width = agent.lane_width.max(20);
            let trail = 1000u32.saturating_sub(lead + width);
            if lead > 0 {
                let s = add(lane, unsafe { Rwidget_create(R_WIDGET_SPACER) });
                unsafe { Rslot_set_fill(s, lead as f32) };
            }
            let bar = add(lane, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            unsafe {
                Rwidget_set_min_size(bar, 4.0, 5.0);
                Rslot_set_fill(bar, width as f32);
                let (r, g, b) = match agent.status.as_str() {
                    "waiting" => (0.95, 0.65, 0.15),
                    "running" | "pending" => (0.35, 0.60, 0.98),
                    "failed" => (0.95, 0.35, 0.32),
                    "cancelled" | "interrupted" => (0.55, 0.55, 0.55),
                    _ => (0.30, 0.78, 0.48),
                };
                Rborder_set_background(bar, r, g, b, 0.9);
                Rborder_set_corner_radius(bar, 2.5, 2.5, 2.5, 2.5);
            }
            if trail > 0 {
                let s = add(lane, unsafe { Rwidget_create(R_WIDGET_SPACER) });
                unsafe { Rslot_set_fill(s, trail as f32) };
            }
        }
    }

    fn render_task(&self, task: &BackgroundTaskView, actions: &Actions) {
        let is_agent = task.kind == "subagent" || task.kind == "delegated";
        let outer = card(self.body, "card", 12.0, 9.0);
        if task.running {
            unsafe {
                Rborder_set_outline(outer, 1.25, 0.35, 0.60, 0.98, 0.75);
            }
        }
        let col = add(outer, panel(R_WIDGET_VBOX, 6.0));
        let top = add(col, panel(R_WIDGET_HBOX, 8.0));
        let glyph_name = match task.kind.as_str() {
            "command" | "monitor" => "terminal",
            _ => "bot",
        };
        let glyph = icon(top, glyph_name, 15.0);
        let title = fill(top, label(&task.label, 13.0, task.running));
        class(title, "row-title");
        if task.detached {
            let tag = add(top, label("Background", 11.5, false));
            class(tag, "meta");
            unsafe { Rslot_set_valign(tag, R_VALIGN_CENTER) };
        }
        if task.failed_steps > 0 && !task.running {
            let fail = add(
                top,
                label(&format!("{} failed", task.failed_steps), 11.5, false),
            );
            unsafe { Rlabel_set_color(fail, 0.95, 0.35, 0.32, 1.0) };
        }
        let dur_text = if !task.duration_label.is_empty() {
            task.duration_label.as_str()
        } else {
            task.status.as_str()
        };
        let dur = add(top, label(dur_text, 11.5, false));
        class(dur, "meta");
        unsafe {
            Rslot_set_valign(glyph, R_VALIGN_CENTER);
            Rslot_set_valign(title, R_VALIGN_CENTER);
            Rslot_set_valign(dur, R_VALIGN_CENTER);
        }

        if is_agent {
            let mut meta_parts = Vec::new();
            if task.tool_calls > 0 {
                meta_parts.push(if task.tool_calls == 1 {
                    "1 step".into()
                } else {
                    format!("{} steps", task.tool_calls)
                });
            }
            if !task.stats_label.is_empty() {
                meta_parts.push(task.stats_label.clone());
            }
            if !meta_parts.is_empty() {
                let meta = add(col, label(&meta_parts.join(" · "), 11.5, false));
                class(meta, "meta");
            }
            if let Some(progress) = &task.progress
                && !progress.is_empty()
            {
                let prog = add(col, label(progress, 12.0, false));
                class(prog, "muted");
            }
            if let Some(output) = &task.output
                && !output.is_empty()
                && !task.running
            {
                let preview: String = output.chars().take(280).collect();
                let out = add(col, label(&preview, 12.0, false));
                class(out, "muted");
                unsafe { Rlabel_set_wrap(out, 1) };
            }
            let btns = add(col, panel(R_WIDGET_HBOX, 6.0));
            if let Some(child) = &task.child_thread_id
                && !child.is_empty()
            {
                let view_btn = add(
                    btns,
                    button(
                        "View transcript",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::InspectBackgroundTask {
                            task_id: task.id.clone(),
                            thread_id: child.clone(),
                        }),
                    ),
                );
                class(view_btn, "btn-secondary");
                let pop_btn = add(
                    btns,
                    button(
                        "Open",
                        R_BUTTON_FLAT,
                        actions,
                        Action::core(Event::SelectThread {
                            thread_id: child.clone(),
                        }),
                    ),
                );
                class(pop_btn, "btn-secondary");
            }
            if task.can_stop {
                let stop_btn = add(
                    btns,
                    button(
                        "Stop",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::StopBackgroundTask {
                            id: task.id.clone(),
                            kind: task.kind.clone(),
                            child_thread_id: task.child_thread_id.clone(),
                        }),
                    ),
                );
                class(stop_btn, "btn-secondary");
            }
        } else {
            // Shell command / monitor block
            let term = card(col, "code-block", 10.0, 8.0);
            let tcol = add(term, panel(R_WIDGET_VBOX, 4.0));
            if let Some(cmd) = &task.command
                && !cmd.is_empty()
            {
                let c = add(tcol, label(&format!("$ {cmd}"), 12.0, false));
                class(c, "mono");
                unsafe { Rlabel_set_wrap(c, 1) };
            }
            if let Some(output) = &task.output
                && !output.is_empty()
            {
                let preview: String = if output.chars().count() > 2000 {
                    let skip = output.chars().count() - 2000;
                    output.chars().skip(skip).collect()
                } else {
                    output.clone()
                };
                let o = add(tcol, label(&preview, 11.5, false));
                class(o, "mono");
                unsafe { Rlabel_set_wrap(o, 1) };
                if task.output_truncated {
                    let tr = add(tcol, label("Output truncated to last 8 KB.", 11.0, false));
                    class(tr, "muted");
                }
            } else if task.running {
                let r = add(tcol, label("Running in the background…", 11.5, false));
                class(r, "muted");
            }
            if let Some(code) = task.exit_code {
                let exit = add(
                    tcol,
                    label(&format!("[exited with code {code}]"), 11.5, false),
                );
                class(exit, "mono");
                if code != 0 {
                    unsafe { Rlabel_set_color(exit, 0.95, 0.35, 0.32, 1.0) };
                }
            }
        }
    }

    fn render_inspector(&self, inspector: &TaskInspectorView, actions: &Actions) {
        let header = add(self.body, panel(R_WIDGET_HBOX, 8.0));
        let back = add(
            header,
            button(
                "← Tasks",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::CloseTaskInspector),
            ),
        );
        class(back, "btn-secondary");
        let title = fill(header, label(&inspector.title, 14.5, true));
        unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
        let pop = add(
            header,
            button(
                "Open",
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::SelectThread {
                    thread_id: inspector.thread_id.clone(),
                }),
            ),
        );
        class(pop, "btn-secondary");
        if inspector.can_stop {
            let stop = add(
                header,
                button(
                    "Stop",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::StopBackgroundTask {
                        id: inspector.task_id.clone(),
                        kind: if inspector.origin == "delegated" {
                            "delegated".into()
                        } else {
                            "subagent".into()
                        },
                        child_thread_id: Some(inspector.thread_id.clone()),
                    }),
                ),
            );
            class(stop, "btn-secondary");
        }

        if inspector.loading {
            let loading = add(self.body, label("Loading transcript…", 13.0, false));
            class(loading, "muted");
            return;
        }
        if inspector.items.is_empty() {
            let empty = add(
                self.body,
                label(
                    "No activity yet. Steps and tool calls will appear here as this task runs.",
                    13.0,
                    false,
                ),
            );
            class(empty, "muted");
        } else {
            for item in &inspector.items {
                let outer = card(self.body, "card", 10.0, 7.0);
                let col = add(outer, panel(R_WIDGET_VBOX, 4.0));
                let summary = if !item.title.is_empty() {
                    item.title.to_string()
                } else if !item.text.is_empty() {
                    item.text.lines().next().unwrap_or("").to_owned()
                } else {
                    item.kind.as_str().to_owned()
                };
                let head = add(col, label(&summary, 12.0, true));
                class(head, "row-title");
                if !item.text.is_empty() && item.kind.as_str() != "user" {
                    let body: String = item.text.chars().take(600).collect();
                    let formatted = if item.kind.as_str() == "command" {
                        format!("$ {body}")
                    } else {
                        body
                    };
                    let t = add(col, label(&formatted, 11.5, false));
                    class(t, "mono");
                    unsafe { Rlabel_set_wrap(t, 1) };
                }
                if let Some(output) = &item.output
                    && !output.is_empty()
                {
                    let out: String = output.chars().take(1200).collect();
                    let o = add(col, label(&out, 11.5, false));
                    class(o, "mono");
                    unsafe { Rlabel_set_wrap(o, 1) };
                }
            }
        }

        if !inspector.can_message {
            let footer = card(self.body, "card", 10.0, 7.0);
            let lbl = add(
                footer,
                label("Read-only subagent · Runs on its own", 12.0, false),
            );
            class(lbl, "muted");
        }
    }

    fn render_native_work(&self, items: &[NativeChildWorkView], loading: bool, actions: &Actions) {
        let header = add(self.body, panel(R_WIDGET_HBOX, 8.0));
        let heading = fill(header, label("Native child work (read-only)", 14.0, true));
        unsafe { Rslot_set_valign(heading, R_VALIGN_CENTER) };
        let btn = add(
            header,
            button(
                if loading {
                    "Loading…"
                } else if items.is_empty() {
                    "Load"
                } else {
                    "Refresh"
                },
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::LoadNativeChildWork),
            ),
        );
        class(btn, "btn-secondary");
        enabled(btn, !loading);

        for child in items {
            let outer = card(self.body, "card", 12.0, 9.0);
            let col = add(outer, panel(R_WIDGET_VBOX, 4.0));
            let title = add(col, label(&child.role, 13.0, true));
            class(title, "row-title");
            if !child.prompt.is_empty() {
                let p = add(col, label(&child.prompt, 12.0, false));
                class(p, "muted");
            }
            for step in &child.steps {
                let line = [
                    format!("#{}", step.index),
                    step.kind.clone(),
                    step.status.clone(),
                    step.tools.clone(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                let s = add(col, label(&line, 11.5, false));
                class(s, "meta");
                if !step.text.is_empty() {
                    let body = add(col, label(&step.text, 12.0, false));
                    unsafe { Rlabel_set_wrap(body, 1) };
                }
            }
            if child.truncated {
                let note = add(col, label("Output truncated.", 11.5, false));
                class(note, "muted");
            }
            let _ = &child.conversation_id;
        }
    }
}
