//! The Agents / Swarm Mission Control pane: concurrent swimlane timeline,
//! turn rollup stats, lineage family roster (`LoadThreadFamily`), bulk stop
//! (`StopAllDelegates`), and read-only Antigravity child work (`LoadNativeChildWork`).

use domovoi_core::Event;
use domovoi_core::view::{AgentRowView, AgentsView, NativeChildWorkView, ThreadPageView};
use raven::*;

use super::ui::Action;
use super::widgets::*;

pub struct AgentsPane {
    pub root: Rid,
    body: Rid,
    signature: String,
}

impl AgentsPane {
    pub fn new(parent: Rid, _actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, SPACE_MD));
        unsafe { Rwidget_set_name(root, c"agents-pane".as_ptr()) };
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let body = add(scroll, panel(R_WIDGET_VBOX, SPACE_SM));
        Self {
            root,
            body,
            signature: String::new(),
        }
    }

    pub fn update(&mut self, thread: Option<&ThreadPageView>, actions: &Actions) {
        let sig = thread
            .map(|t| {
                format!(
                    "{}|{:?}|{}|{:?}|{}",
                    t.id,
                    t.agents,
                    t.native_child_work_loading,
                    t.native_child_work,
                    t.has_native_child_work,
                )
            })
            .unwrap_or_default();
        if self.signature == sig {
            return;
        }
        self.signature = sig;
        unsafe { Rwidget_clear_children(self.body) };

        let Some(thread) = thread else {
            let empty = add(self.body, label("Open a conversation to inspect its subagents.", 13.0, false));
            class(empty, "muted");
            return;
        };

        // Header + actions
        let header = add(self.body, panel(R_WIDGET_HBOX, 8.0));
        let heading = fill(header, label("Agents & Swarm", 16.0, true));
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
        if thread.agents.as_ref().is_some_and(|a| a.active_count > 0 || a.waiting_count > 0) {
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

        if let Some(agents) = &thread.agents {
            self.render_rollup(agents);
            for row in &agents.rows {
                self.render_row(row, actions);
            }
        } else {
            let empty = add(
                self.body,
                label("No subagents or delegated tasks on this thread yet.", 13.0, false),
            );
            class(empty, "muted");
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
        let row = add(card, panel(R_WIDGET_HBOX, 12.0));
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
    }

    fn render_row(&self, row: &AgentRowView, actions: &Actions) {
        let outer = card(self.body, "card", 12.0, 9.0);
        let col = add(outer, panel(R_WIDGET_VBOX, 6.0));
        let top = add(col, panel(R_WIDGET_HBOX, 8.0));
        let glyph = icon(top, "bot", 15.0);
        let title = fill(top, label(&row.title, 13.0, false));
        class(title, "row-title");
        let origin_label = match row.origin.as_str() {
            "native" => "Native",
            "remote" => "Remote",
            _ => "Delegated",
        };
        let badge = add(top, label(origin_label, 11.0, false));
        class(badge, "chip");
        let status_lbl = add(top, label(&row.status, 11.5, false));
        class(status_lbl, "meta");
        unsafe {
            Rslot_set_valign(glyph, R_VALIGN_CENTER);
            Rslot_set_valign(title, R_VALIGN_CENTER);
            Rslot_set_valign(badge, R_VALIGN_CENTER);
            Rslot_set_valign(status_lbl, R_VALIGN_CENTER);
        }

        // Concurrent mini-swimlane bar (0..=1000 per-mille)
        let lane = add(col, panel(R_WIDGET_HBOX, 0.0));
        unsafe { Rwidget_set_min_size(lane, -1.0, 6.0) };
        let lead = row.lane_start;
        let width = row.lane_width.max(20);
        let trail = 1000u32.saturating_sub(lead + width);
        if lead > 0 {
            let s = add(lane, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            unsafe { Rslot_set_fill(s, lead as f32) };
        }
        let bar = add(lane, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        unsafe {
            Rwidget_set_min_size(bar, 4.0, 6.0);
            Rslot_set_fill(bar, width as f32);
            let (r, g, b) = match row.status.as_str() {
                "waiting" => (0.95, 0.65, 0.15),
                "running" | "pending" => (0.35, 0.60, 0.98),
                "failed" => (0.95, 0.35, 0.32),
                "cancelled" | "interrupted" => (0.55, 0.55, 0.55),
                _ => (0.30, 0.78, 0.48),
            };
            Rborder_set_background(bar, r, g, b, 0.9);
            Rborder_set_corner_radius(bar, 3.0, 3.0, 3.0, 3.0);
        }
        if trail > 0 {
            let s = add(lane, unsafe { Rwidget_create(R_WIDGET_SPACER) });
            unsafe { Rslot_set_fill(s, trail as f32) };
        }

        let mut meta_parts = Vec::new();
        if !row.model_label.is_empty() {
            meta_parts.push(row.model_label.clone());
        }
        if !row.duration_label.is_empty() {
            meta_parts.push(row.duration_label.clone());
        }
        if row.tool_calls > 0 {
            meta_parts.push(if row.tool_calls == 1 {
                "1 tool".into()
            } else {
                format!("{} tools", row.tool_calls)
            });
        }
        if !row.stats_label.is_empty() && row.stats_label != row.model_label {
            meta_parts.push(row.stats_label.clone());
        }
        if !meta_parts.is_empty() {
            let meta = add(col, label(&meta_parts.join(" · "), 11.5, false));
            class(meta, "meta");
        }
        if !row.progress.is_empty() {
            let prog = add(col, label(&row.progress, 12.0, false));
            class(prog, "muted");
        }

        if row.can_stop || !row.child_thread_id.is_empty() {
            let btns = add(col, panel(R_WIDGET_HBOX, 6.0));
            if row.can_stop {
                let stop_ev = if row.origin == "delegated" && !row.child_thread_id.is_empty() {
                    Event::StopDelegate {
                        thread_id: row.child_thread_id.clone(),
                    }
                } else {
                    Event::StopSubagent {
                        subagent_id: row.id.clone(),
                    }
                };
                let b = add(btns, button("Stop", R_BUTTON_DEFAULT, actions, Action::core(stop_ev)));
                class(b, "btn-secondary");
            }
            if !row.child_thread_id.is_empty() {
                let b = add(
                    btns,
                    button(
                        "Open",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::SelectThread {
                            thread_id: row.child_thread_id.clone(),
                        }),
                    ),
                );
                class(b, "btn-secondary");
            }
        }
    }

    fn render_native_work(
        &self,
        items: &[NativeChildWorkView],
        loading: bool,
        actions: &Actions,
    ) {
        let header = add(self.body, panel(R_WIDGET_HBOX, 8.0));
        let heading = fill(header, label("Native child work (read-only)", 14.0, true));
        unsafe { Rslot_set_valign(heading, R_VALIGN_CENTER) };
        let btn = add(
            header,
            button(
                if loading { "Loading…" } else if items.is_empty() { "Load" } else { "Refresh" },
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
