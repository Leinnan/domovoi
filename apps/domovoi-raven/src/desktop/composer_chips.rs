//! The composer's chip row: one compact, icon-led button per composer option.
//! Options that need a list open an inline expand panel (Raven has no
//! popovers, only menus, dialogs and inline widgets).

use domovoi_core::Event;
use domovoi_core::view::{ComposerView, ProjectIconView, SidebarView, WorktreeView};
use raven::*;

use super::project_icons::{IconTile, ProjectIcons};
use super::shortcuts;
use super::ui::Action;
use super::widgets::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChipPanel {
    Effort,
    Permissions,
    Limits,
    Workspace,
    Project,
}

#[derive(Clone)]
pub struct PanelRow {
    pub label: String,
    pub detail: String,
    pub action: Option<Action>,
    pub checked: Option<bool>,
    pub icon: Option<ProjectIconView>,
    /// What the panel's search field matches (lower-cased on comparison).
    pub search: String,
    /// A hidden project: listed only while searching, or once revealed.
    pub tucked: bool,
}

impl PanelRow {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            action: None,
            checked: None,
            icon: None,
            search: String::new(),
            tucked: false,
        }
    }

    pub fn tucked(mut self) -> Self {
        self.tucked = true;
        self
    }

    pub fn action(mut self, action: Action) -> Self {
        self.action = Some(action);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn icon(mut self, icon: ProjectIconView) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn search(mut self, search: impl Into<String>) -> Self {
        self.search = search.into();
        self
    }
}

#[derive(Clone, PartialEq)]
struct ChipState {
    shows_plan: bool,
    plan: bool,
    efforts: Vec<(String, String)>,
    selected_effort: Option<String>,
    effort_label: String,
    traits: Vec<(String, String, bool, String, Vec<(String, String)>)>,
    runtime_modes: Vec<(String, String)>,
    runtime_mode: String,
    model: Option<String>,
    provider: String,
    limits_chip: String,
    limits: Vec<(String, u32, String)>,
    is_new_thread: bool,
    workspace_mode: String,
    base_branch: Option<String>,
    branches: Vec<String>,
    existing_worktrees: Vec<WorktreeView>,
    existing_worktree_path: Option<String>,
    workspace_required: bool,
    pr_worktree: String,
    active_project: Option<(String, ProjectIconView)>,
    can_force_stop: bool,
    issue: Option<String>,
    /// Whether the attached issue will be assigned to you; `None`: it can't be.
    assign_issue: Option<bool>,
    open: Option<ChipPanel>,
}

fn snapshot(
    view: &ComposerView,
    sidebar: &SidebarView,
    project: Option<(&str, &ProjectIconView)>,
    open: Option<ChipPanel>,
) -> ChipState {
    let active_project = project
        .map(|(title, icon)| (title.to_owned(), icon.clone()))
        .or_else(|| {
            sidebar
                .selected_project_id
                .as_deref()
                .and_then(|id| {
                    sidebar
                        .projects
                        .iter()
                        .find(|project| project.id == id && !project.is_scratch)
                })
                .or_else(|| sidebar.projects.iter().find(|project| !project.is_scratch))
                .map(|project| (project.title.clone(), project.icon.clone()))
        });
    ChipState {
        shows_plan: view.shows_interaction_mode || view.interaction_mode == "plan",
        plan: view.interaction_mode == "plan",
        efforts: view
            .efforts
            .iter()
            .map(|choice| (choice.value.clone(), choice.label.clone()))
            .collect(),
        selected_effort: view.selected_effort.clone(),
        effort_label: view.effort_label.clone(),
        traits: view
            .traits
            .iter()
            .map(|option| {
                (
                    option.id.clone(),
                    option.label.clone(),
                    option.on,
                    option.value.clone(),
                    option
                        .choices
                        .iter()
                        .map(|choice| (choice.value.clone(), choice.label.clone()))
                        .collect(),
                )
            })
            .collect(),
        runtime_modes: view
            .runtime_modes
            .iter()
            .map(|mode| (mode.value.clone(), mode.label.clone()))
            .collect(),
        runtime_mode: view.runtime_mode.clone(),
        model: view
            .selected_model
            .as_ref()
            .map(|model| model.label.clone()),
        provider: view
            .selected_model
            .as_ref()
            .map(|model| {
                view.model_groups
                    .iter()
                    .find(|g| g.instance_id == model.instance_id && !g.provider.is_empty())
                    .map(|g| g.provider.clone())
                    .unwrap_or_else(|| provider_name(&model.instance_id))
            })
            .unwrap_or_default(),
        limits_chip: view.limits_chip.clone(),
        limits: view
            .limits
            .iter()
            .map(|window| (window.label.clone(), window.percent, window.resets.clone()))
            .collect(),
        is_new_thread: view.is_new_thread,
        workspace_mode: view.workspace_mode.clone(),
        base_branch: view.base_branch.clone(),
        branches: view.branches.clone(),
        existing_worktrees: view.existing_worktrees.clone(),
        existing_worktree_path: view.existing_worktree_path.clone(),
        workspace_required: view.workspace_required,
        pr_worktree: view.pr_worktree.clone(),
        active_project,
        can_force_stop: view.can_force_stop,
        issue: view.issue_chip.clone(),
        assign_issue: view.issue_can_assign.then_some(view.issue_assign_to_me),
        open,
    }
}

fn provider_name(id: &str) -> String {
    match id.to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" => "Codex".into(),
        "claude" | "claude-code" | "claude-agent-acp" => "Claude".into(),
        "antigravity" => "Antigravity".into(),
        "pi" => "Pi".into(),
        "" => String::new(),
        _ => id.to_owned(),
    }
}

pub struct ComposerChips {
    pub root: Rid,
    /// The quiet line under the composer: where a new thread works.
    place: Rid,
    state: Option<ChipState>,
    icons: Vec<(IconTile, ProjectIconView)>,
}

impl ComposerChips {
    pub fn with_roots(root: Rid, place: Rid) -> Self {
        unsafe {
            Rwidget_set_name(root, c"composer-chips".as_ptr());
            Rwidget_set_name(place, c"composer-place".as_ptr());
        }
        visible(root, false);
        visible(place, false);
        Self {
            root,
            place,
            state: None,
            icons: Vec::new(),
        }
    }

    pub fn icon_sources(&self) -> Vec<ProjectIconView> {
        self.icons.iter().map(|(_, icon)| icon.clone()).collect()
    }

    pub fn update(
        &mut self,
        view: &ComposerView,
        sidebar: &SidebarView,
        project: Option<(&str, &ProjectIconView)>,
        actions: &Actions,
        dark: bool,
        open: Option<ChipPanel>,
        icons: &mut ProjectIcons,
    ) {
        let state = snapshot(view, sidebar, project, open);
        if self.state.as_ref() != Some(&state) {
            unsafe {
                Rwidget_clear_children(self.root);
                Rwidget_clear_children(self.place);
            }
            self.icons.clear();
            self.chips(&state, actions);
            self.place(&state, actions);
            visible(self.place, unsafe {
                Rwidget_get_child_count(self.place) > 0
            });
            visible(self.root, unsafe { Rwidget_get_child_count(self.root) > 0 });
            self.state = Some(state);
        }
        for (tile, icon) in &mut self.icons {
            tile.update(Some(icon), dark, icons);
        }
    }

    fn chips(&mut self, state: &ChipState, actions: &Actions) {
        if let Some(issue) = &state.issue {
            let mut entries = vec![
                (
                    "Change issue…".to_owned(),
                    Action::core(Event::OpenIssuePicker {
                        project_id: None,
                        from_draft: false,
                    }),
                ),
                ("Remove issue".to_owned(), Action::core(Event::DetachIssue)),
            ];
            if let Some(assign) = state.assign_issue {
                entries.push((
                    if assign {
                        "Don't assign to me"
                    } else {
                        "Assign to me"
                    }
                    .to_owned(),
                    Action::core(Event::SetAssignIssueToMe { assign: !assign }),
                ));
            }
            let text = if state.assign_issue == Some(true) {
                format!("{issue} · assigned to you")
            } else {
                issue.clone()
            };
            let chip = menu_chip(self.root, &text, actions, entries);
            unsafe {
                Rwidget_set_tooltip(chip, c"The issue this thread works on".as_ptr());
            }
            name(chip, "composer-chip-issue");
        }
        if state.shows_plan {
            let chip = chip_button(
                self.root,
                "composer-chip-plan",
                "list-todo",
                "Plan",
                if state.plan {
                    "chip chip-plan"
                } else {
                    "chip chip-quiet"
                },
                actions,
                Action::core(Event::SetInteractionMode {
                    mode: if state.plan { "default" } else { "plan" }.into(),
                }),
                if state.plan {
                    "Leave plan mode (⇧⇥)"
                } else {
                    "Plan first, then act (⇧⇥)"
                },
            );
            if state.plan {
                let close = icon(unsafe { Rwidget_get_child(chip, 0) }, "x", 11.0);
                unsafe { Rslot_set_valign(close, R_VALIGN_CENTER) };
            }
        }
        let permission = state
            .runtime_modes
            .iter()
            .find(|(value, _)| *value == state.runtime_mode)
            .map_or_else(
                || {
                    if state.runtime_mode.is_empty() {
                        "Permissions".to_owned()
                    } else {
                        state.runtime_mode.clone()
                    }
                },
                |(_, label)| label.clone(),
            );
        let full_access = state.runtime_mode == "full-access"
            || permission.to_ascii_lowercase().contains("full access");
        chip_button(
            self.root,
            "composer-chip-permissions",
            if full_access {
                "triangle-alert"
            } else {
                "shield"
            },
            &permission,
            if full_access {
                "chip chip-caution"
            } else {
                "chip chip-quiet"
            },
            actions,
            Action::Chip(ChipPanel::Permissions),
            &format!("Permissions: {permission}"),
        );
        let model = state.model.as_deref().unwrap_or("Choose model");
        let label = if state.provider.is_empty()
            || state.provider == model
            || model.starts_with(&state.provider)
        {
            model.to_owned()
        } else {
            format!("{} · {model}", state.provider)
        };
        chip_button(
            self.root,
            "composer-chip-model",
            "bot",
            &label,
            "chip chip-quiet",
            actions,
            Action::ModelPicker,
            &format!("Model: {model} ({})", shortcuts::keys("⌘⇧M")),
        );
        if !state.efforts.is_empty() || !state.traits.is_empty() {
            let label = if state.efforts.is_empty() {
                "Options".to_owned()
            } else {
                state
                    .efforts
                    .iter()
                    .find(|(value, _)| Some(value) == state.selected_effort.as_ref())
                    .map_or_else(|| "Default".to_owned(), |(_, label)| label.clone())
            };
            let tooltip = if state.efforts.is_empty() {
                "Model options".to_owned()
            } else {
                let name = if state.effort_label.is_empty() {
                    "Effort"
                } else {
                    &state.effort_label
                };
                format!("{name}: {label} ({})", shortcuts::keys("⌘[ and ⌘]"))
            };
            chip_button(
                self.root,
                "composer-chip-effort",
                "bar-chart",
                &label,
                "chip chip-quiet",
                actions,
                Action::Chip(ChipPanel::Effort),
                &tooltip,
            );
        }
        if !state.limits_chip.is_empty() {
            let high_usage = state.limits.iter().any(|(_, pct, _)| *pct >= 75);
            chip_button(
                self.root,
                "composer-chip-limits",
                if high_usage {
                    "triangle-alert"
                } else {
                    "clock"
                },
                &state.limits_chip,
                if high_usage {
                    "chip chip-caution"
                } else {
                    "chip chip-quiet"
                },
                actions,
                Action::Chip(ChipPanel::Limits),
                "Usage limits",
            );
        }
        if state.can_force_stop {
            chip_button(
                self.root,
                "composer-chip-force-stop",
                "square",
                "Force Stop",
                "chip danger",
                actions,
                Action::core(Event::ForceStop),
                "End the turn even though the agent hasn't stopped",
            );
        }
    }

    fn place(&mut self, state: &ChipState, actions: &Actions) {
        if state.is_new_thread {
            if let Some((title, icon)) = &state.active_project {
                let chip = chip_shell(
                    self.place,
                    "composer-chip-project",
                    actions,
                    Action::Chip(ChipPanel::Project),
                );
                class(chip, "chip chip-quiet");
                unsafe { Rwidget_set_tooltip(chip, c"Project".as_ptr()) };
                let row = add(chip, panel(R_WIDGET_HBOX, 4.0));
                let tile = IconTile::new(row);
                unsafe { Rslot_set_valign(tile.root, R_VALIGN_CENTER) };
                let label = add(row, label(title, 11.5, false));
                unsafe {
                    Rlabel_set_wrap(label, 0);
                    Rslot_set_valign(label, R_VALIGN_CENTER);
                }
                self.icons.push((tile, icon.clone()));
            }
        }
        if !state.pr_worktree.is_empty() {
            let chip = chip_button(
                self.place,
                "composer-chip-workspace",
                "git-branch",
                &state.pr_worktree,
                "chip chip-quiet",
                actions,
                Action::Chip(ChipPanel::Workspace),
                "The thread works in this pull request's worktree",
            );
            enabled(chip, false);
        } else if state.is_new_thread {
            let label = if state.workspace_mode == "existing_worktree" {
                let name = state
                    .existing_worktree_path
                    .as_deref()
                    .and_then(|p| state.existing_worktrees.iter().find(|w| w.path == p))
                    .map(|w| {
                        if w.branch.is_empty() || w.detached {
                            "detached".to_owned()
                        } else {
                            w.branch.clone()
                        }
                    })
                    .unwrap_or_else(|| "pick".to_owned());
                format!("Existing · {name}")
            } else if state.workspace_mode == "worktree" {
                format!(
                    "Worktree · {}",
                    state.base_branch.as_deref().unwrap_or("HEAD")
                )
            } else if state.workspace_required {
                "Choose workspace".to_owned()
            } else {
                "Current checkout".to_owned()
            };
            chip_button(
                self.place,
                "composer-chip-workspace",
                "git-branch",
                &label,
                "chip chip-quiet",
                actions,
                Action::Chip(ChipPanel::Workspace),
                "Where the thread works",
            );
        }
    }
}

fn chip_shell(parent: Rid, name: &str, actions: &Actions, action: Action) -> Rid {
    let button = add(
        parent,
        empty_button(R_BUTTON_DEFAULT, actions, move |_| action.clone()),
    );
    class(button, "chip");
    unsafe {
        Rwidget_set_name(button, string(name).as_ptr());
        Rwidget_set_accessible_name(button, string(name).as_ptr());
    }
    button
}

fn chip_button(
    parent: Rid,
    name: &str,
    icon_name: &'static str,
    text: &str,
    classes: &str,
    actions: &Actions,
    action: Action,
    tooltip: &str,
) -> Rid {
    let button = chip_shell(parent, name, actions, action);
    class(button, classes);
    unsafe {
        Rwidget_set_tooltip(button, string(tooltip).as_ptr());
        Rwidget_set_accessible_name(button, string(text).as_ptr());
    }
    let row = add(button, panel(R_WIDGET_HBOX, 3.0));
    let glyph = icon(row, icon_name, 13.0);
    let label = add(row, label(text, 11.5, false));
    // The icon carries the warning; the words stay as quiet as the others.
    if classes
        .split_whitespace()
        .any(|name| name == "chip-caution")
    {
        class(label, "meta");
    }
    unsafe {
        Rlabel_set_wrap(label, 0);
        for widget in [glyph, label] {
            Rslot_set_valign(widget, R_VALIGN_CENTER);
        }
    }
    button
}

/// The rows an inline expand panel shows for a chip, built from the view.
pub fn panel_rows(kind: ChipPanel, view: &ComposerView, sidebar: &SidebarView) -> Vec<PanelRow> {
    let mut rows = Vec::new();
    match kind {
        ChipPanel::Effort => {
            let name = if view.effort_label.is_empty() {
                "Effort"
            } else {
                &view.effort_label
            };
            for effort in &view.efforts {
                rows.push(
                    PanelRow::new(format!("{name} · {}", effort.label))
                        .action(Action::core(Event::SelectEffort {
                            value: effort.value.clone(),
                        }))
                        .checked(view.selected_effort.as_deref() == Some(effort.value.as_str())),
                );
            }
            for option in &view.traits {
                if option.kind == "switch" {
                    rows.push(
                        PanelRow::new(option.label.clone())
                            .detail(option.description.clone())
                            .action(Action::core(Event::SetModelOption {
                                id: option.id.clone(),
                                value: (!option.on).to_string(),
                            }))
                            .checked(option.on),
                    );
                } else {
                    for choice in &option.choices {
                        rows.push(
                            PanelRow::new(format!("{} · {}", option.label, choice.label))
                                .action(Action::core(Event::SetModelOption {
                                    id: option.id.clone(),
                                    value: choice.value.clone(),
                                }))
                                .checked(option.value == choice.value),
                        );
                    }
                }
            }
        }
        ChipPanel::Permissions => {
            for mode in &view.runtime_modes {
                let event = Event::SetRuntimeMode {
                    mode: mode.value.clone(),
                };
                let action = if mode.value == "full-access" && mode.value != view.runtime_mode {
                    Action::Confirm {
                        title: "Allow full access?".into(),
                        detail:
                            "The agent can run commands and edit files without asking for approval."
                                .into(),
                        event: Box::new(event),
                    }
                } else {
                    Action::core(event)
                };
                rows.push(
                    PanelRow::new(mode.label.clone())
                        .action(action)
                        .checked(mode.value == view.runtime_mode),
                );
            }
        }
        ChipPanel::Limits => {
            for window in &view.limits {
                let resets = if window.resets.is_empty() {
                    String::new()
                } else {
                    format!(" · resets {}", window.resets)
                };
                rows.push(
                    PanelRow::new(format!("{} · {}%{resets}", window.label, window.percent))
                        .detail(window.pace.clone()),
                );
            }
        }
        ChipPanel::Workspace => {
            rows.push(
                PanelRow::new("Current checkout")
                    .detail("Works in the project's folder as it is.")
                    .action(Action::core(Event::SetWorkspaceMode {
                        mode: "local".into(),
                    }))
                    .checked(
                        view.workspace_mode != "worktree"
                            && view.workspace_mode != "existing_worktree",
                    ),
            );
            rows.push(
                PanelRow::new("New worktree")
                    .detail("A separate checkout on its own branch.")
                    .action(Action::core(Event::SetWorkspaceMode {
                        mode: "worktree".into(),
                    }))
                    .checked(view.workspace_mode == "worktree"),
            );
            rows.push(
                PanelRow::new("Existing worktree")
                    .detail("Work inside a checkout that already exists.")
                    .action(Action::core(Event::SetWorkspaceMode {
                        mode: "existing_worktree".into(),
                    }))
                    .checked(view.workspace_mode == "existing_worktree"),
            );
            if view.workspace_mode == "worktree" {
                for branch in &view.branches {
                    rows.push(
                        PanelRow::new(format!("Start from · {branch}"))
                            .action(Action::core(Event::SetBaseBranch {
                                branch: branch.clone(),
                            }))
                            .checked(view.base_branch.as_deref() == Some(branch.as_str())),
                    );
                }
            }
            if view.workspace_mode == "existing_worktree" {
                for wt in &view.existing_worktrees {
                    let label = if wt.branch.is_empty() || wt.detached {
                        "detached"
                    } else {
                        wt.branch.as_str()
                    };
                    rows.push(
                        PanelRow::new(label.to_owned())
                            .detail(wt.path.clone())
                            .action(Action::core(Event::SetExistingWorktree {
                                path: wt.path.clone(),
                                branch: (!wt.branch.is_empty() && !wt.detached)
                                    .then(|| wt.branch.clone()),
                            }))
                            .checked(view.existing_worktree_path.as_deref() == Some(wt.path.as_str())),
                    );
                }
            }
        }
        ChipPanel::Project => {
            let mut listed: Vec<_> = sidebar
                .projects
                .iter()
                .chain(&sidebar.hidden_projects)
                .filter(|project| !project.is_scratch)
                .collect();
            // Pinned first, then the ones used last.
            listed
                .sort_by_key(|project| std::cmp::Reverse((project.pinned, project.last_active_ms)));
            // With the sidebar showing them, hidden projects are listed here too.
            let tucked: std::collections::HashSet<_> = sidebar
                .hidden_projects
                .iter()
                .map(|project| project.id.as_str())
                .collect();
            for project in listed {
                let detail = [
                    project.hidden.then_some("Hidden"),
                    Some(project.last_active.as_str()).filter(|age| !age.is_empty()),
                    Some(project.workspace_root.as_str()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                let row = PanelRow::new(project.title.clone())
                    .detail(detail)
                    .icon(project.icon.clone())
                    .search(format!("{} {}", project.title, project.workspace_root))
                    .action(Action::core(Event::NewThread {
                        project_id: Some(project.id.clone()),
                    }))
                    .checked(sidebar.selected_project_id.as_deref() == Some(project.id.as_str()));
                rows.push(if tucked.contains(project.id.as_str()) {
                    row.tucked()
                } else {
                    row
                });
            }
            if !tucked.is_empty() {
                rows.push(
                    PanelRow::new(format!("Show hidden projects ({})", tucked.len()))
                        .action(Action::RevealHiddenProjects),
                );
            }
        }
    }
    rows
}
