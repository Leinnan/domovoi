//! The Git pane of a conversation.

use domovoi_core::Event;
use domovoi_core::client::DiffChangeKind;
use domovoi_core::view::{ChangedFileView, GitFileDiffView, GitPanelView};
use raven::*;

use super::dialog::{Field, Prompt, given};
use super::ui::Action;
use super::widgets::*;

pub struct GitPane {
    pub root: Rid,
    branch: Rid,
    position: Rid,
    scripts: Rid,
    spinner: Rid,
    status: Rid,
    scroll: Rid,
    request: Rid,
    list: Rid,
    commit: Commit,
    worktrees: Rid,
    activity: Rid,
    last_context: (String, bool),
    last: Option<GitPanelView>,
}

/// The next commit's text and the buttons that use it. The fields stay while
/// the rest of the pane is drawn again, so typing isn't interrupted.
struct Commit {
    root: Rid,
    subject: Rid,
    description: Rid,
    state: Rid,
    buttons: Rid,
    /// The folder and revision whose text the fields hold.
    loaded: Option<(String, u32)>,
}

impl GitPane {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        name(root, "git-pane");
        let header = row(root, 8.0);
        let glyph = icon(header, "git-branch", 16.0);
        unsafe { Rslot_set_valign(glyph, R_VALIGN_CENTER) };
        let branch = add(
            header,
            menu_button("Git", actions, Action::GitMenu(GitMenu::Branches)),
        );
        class(branch, "chip");
        name(branch, "git-branch");
        unsafe { Rslot_set_valign(branch, R_VALIGN_CENTER) };
        let position = wide(header, "", 12.0, "muted");
        let spinner = word(header, "Working…", 12.0, "muted");
        visible(spinner, false);
        let scripts = add(
            header,
            menu_button("Run script", actions, Action::GitMenu(GitMenu::Scripts)),
        );
        class(scripts, "chip");
        name(scripts, "git-scripts");
        visible(scripts, false);
        chip(header, "Refresh", actions, Action::core(Event::RefreshGit));
        let status = note(root, "", "muted");
        visible(status, false);
        let scroll = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let content = add(scroll, panel(R_WIDGET_VBOX, 12.0));
        let request = add(content, panel(R_WIDGET_VBOX, 6.0));
        let list = add(content, panel(R_WIDGET_VBOX, 6.0));
        let commit = Commit::new(content, actions);
        let worktrees = add(content, panel(R_WIDGET_VBOX, 6.0));
        let activity = add(content, panel(R_WIDGET_VBOX, 4.0));
        visible(root, false);
        Self {
            root,
            branch,
            position,
            scripts,
            spinner,
            status,
            scroll,
            request,
            list,
            commit,
            worktrees,
            activity,
            last_context: (String::new(), false),
            last: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.last = None;
    }

    pub fn update(
        &mut self,
        view: &GitPanelView,
        workspace_root: &str,
        same_device: bool,
        actions: &Actions,
    ) {
        let context = (workspace_root.to_owned(), same_device);
        if self.last.as_ref() == Some(view) && self.last_context == context {
            return;
        }
        self.last_context = context;
        let last = self.last.replace(view.clone()).unwrap_or_default();
        unsafe {
            Rbutton_set_text(
                self.branch,
                string(match &view.branch {
                    Some(branch) => branch,
                    None if view.is_repo => "Detached HEAD",
                    None => "Git",
                })
                .as_ptr(),
            );
        }
        enabled(self.branch, view.is_repo && !view.busy);
        set_label(
            self.position,
            &if view.has_upstream {
                format!("↑{} ↓{}", view.ahead, view.behind)
            } else {
                String::new()
            },
        );
        visible(self.spinner, view.busy);
        visible(self.scripts, !view.scripts.is_empty());
        let status = if view.loading {
            "Loading git status…"
        } else if !view.is_repo {
            "Not a git repository."
        } else {
            ""
        };
        set_label(self.status, status);
        visible(self.status, !status.is_empty());

        let focused = focused_name(self.list);
        let top = offset(self.scroll);
        if last.pull_request != view.pull_request {
            unsafe { Rwidget_clear_children(self.request) };
            if let Some(pr) = &view.pull_request {
                let line = row(card(self.request, "card", 10.0, 7.0), 8.0);
                super::work::state_badge(line, &pr.state, pr.draft, pr.number);
                wide(line, &pr.title, 12.5, "row-title");
                chip(
                    line,
                    "Inspect",
                    actions,
                    if pr.key.is_empty() {
                        Action::OpenUrl(pr.url.clone())
                    } else {
                        Action::core(Event::InspectPullRequest {
                            key: pr.key.clone(),
                        })
                    },
                );
            }
        }
        unsafe { Rwidget_clear_children(self.list) };
        if view.is_repo {
            heading(
                self.list,
                &format!("Changes (+{} −{})", view.insertions, view.deletions),
            );
            if view.changed_files.is_empty() {
                note(self.list, "Working tree clean.", "muted");
            }
        }
        let diffs_by_path: std::collections::HashMap<&str, &GitFileDiffView> = view
            .file_diffs
            .iter()
            .map(|diff| (diff.path.as_str(), diff))
            .collect();
        for file in &view.changed_files {
            let diff = diffs_by_path.get(file.path.as_str()).copied();
            git_file(self.list, file, diff, workspace_root, same_device, actions);
        }
        visible(self.commit.root, view.is_repo);
        self.commit.update(view, &last, actions);
        unsafe { Rwidget_clear_children(self.worktrees) };
        if view.is_repo {
            self.worktrees(view, same_device, actions);
        }
        unsafe { Rwidget_clear_children(self.activity) };
        if !view.progress.is_empty() || view.error.is_some() {
            heading(self.activity, "Activity");
        }
        for line in &view.progress {
            note(self.activity, line, "muted");
        }
        if let Some(error) = &view.error {
            note(self.activity, error, "error-text");
        }
        unsafe { Rscroll_box_set_offset(self.scroll, 0.0, top) };
        if let Some(name) = focused {
            // The same button, where its row is now.
            let button = unsafe { Rwidget_find(self.list, name.as_ptr()) };
            if button != R_INVALID_ID {
                unsafe { Rwidget_focus(button) };
            }
        }
    }

    fn worktrees(&self, view: &GitPanelView, same_device: bool, actions: &Actions) {
        heading(self.worktrees, "Worktrees");
        for tree in &view.worktrees {
            let line = row(card(self.worktrees, "card", 10.0, 7.0), 8.0);
            let text = fill(line, panel(R_WIDGET_VBOX, 2.0));
            let branch = if tree.branch.is_empty() || tree.detached {
                "Detached"
            } else {
                &tree.branch
            };
            let mut tags = Vec::new();
            if tree.current {
                tags.push("This conversation");
            }
            if tree.missing {
                tags.push("Missing");
            }
            let title = if tags.is_empty() {
                branch.to_owned()
            } else {
                format!("{branch} · {}", tags.join(" · "))
            };
            note(text, &title, "row-title");
            note(text, &tree.path, "muted");
            if !tree.threads.is_empty() {
                let threads = note(text, &count(tree.threads.len(), "conversation"), "muted");
                unsafe {
                    Rwidget_set_tooltip(threads, string(&tree.threads.join("\n")).as_ptr());
                }
            }
            let mut wt_menu = Vec::new();
            if !tree.missing {
                wt_menu.push((
                    "New thread here".to_owned(),
                    Action::NewThreadInWorktree {
                        path: tree.path.clone(),
                        branch: (!tree.branch.is_empty() && !tree.detached)
                            .then(|| tree.branch.clone()),
                    },
                ));
                if !tree.current {
                    wt_menu.push((
                        "Move thread here".to_owned(),
                        Action::MoveThreadToWorktree(tree.path.clone()),
                    ));
                }
            }
            let wt_path = std::path::PathBuf::from(&tree.path);
            if super::local_files::can_reveal(same_device, &wt_path) {
                wt_menu.push((
                    "Reveal in file manager".to_owned(),
                    Action::LocalReveal(wt_path.clone()),
                ));
                wt_menu.push((
                    "Open in terminal".to_owned(),
                    Action::LocalTerminal(wt_path),
                ));
            }
            wt_menu.push(("Copy path".to_owned(), Action::CopyText(tree.path.clone())));
            // The open conversation's own worktree isn't removed from under it.
            if !tree.current {
                let there = match tree.threads.len() {
                    0 => String::new(),
                    1 => " A conversation works there.".into(),
                    many => format!(" {many} conversations work there."),
                };
                let remove = |force: bool| Action::Confirm {
                    title: if force {
                        "Force remove this worktree?".into()
                    } else {
                        "Remove this worktree?".into()
                    },
                    detail: format!(
                        "{branch}: {}{there}",
                        if force {
                            "its folder goes, uncommitted changes included."
                        } else {
                            "its folder goes; a worktree with changes isn't removed."
                        }
                    ),
                    event: Box::new(Event::RemoveWorktree {
                        path: tree.path.clone(),
                        force,
                    }),
                };
                wt_menu.push(("Remove…".into(), remove(false)));
                wt_menu.push(("Force remove…".into(), remove(true)));
            }
            more_button(line, "Worktree actions", actions, wt_menu);
        }
        let create = chip(
            self.worktrees,
            "New worktree…",
            actions,
            Action::Prompt(Box::new(new_worktree(view))),
        );
        unsafe { Rslot_set_halign(create, R_HALIGN_LEFT) };
        enabled(create, !view.busy && !view.branches.is_empty());
    }
}

fn new_worktree(view: &GitPanelView) -> Prompt {
    let base = view
        .branch
        .clone()
        .filter(|branch| view.branches.contains(branch))
        .or_else(|| view.branches.first().cloned())
        .unwrap_or_default();
    Prompt::new(
        "New worktree",
        "Create",
        vec![
            Field::Choice {
                label: "Start from".into(),
                options: view
                    .branches
                    .iter()
                    .map(|branch| (branch.clone(), branch.clone()))
                    .collect(),
                value: base,
            },
            Field::text("New branch (empty: check out the base)", ""),
        ],
        |answers| {
            let [base, branch] = answers else {
                return None;
            };
            Some(Event::CreateWorktree {
                base: given(base)?,
                branch: branch.trim().into(),
            })
        },
    )
}

/// The menus of the Git pane's header, read from the view when they open.
#[derive(Clone, Copy)]
pub enum GitMenu {
    Branches,
    Scripts,
}

impl GitMenu {
    pub fn entries(self, view: &GitPanelView) -> Vec<(String, Action)> {
        match self {
            Self::Branches => view
                .branches
                .iter()
                .map(|branch| {
                    (
                        branch.clone(),
                        Action::core(Event::SwitchBranch {
                            name: branch.clone(),
                        }),
                    )
                })
                .chain([(
                    "New branch…".into(),
                    Action::Prompt(Box::new(Prompt::new(
                        "New branch",
                        "Create",
                        vec![Field::text("Name", "")],
                        |answers| {
                            Some(Event::CreateBranch {
                                name: given(answers.first()?)?,
                            })
                        },
                    ))),
                )])
                .collect(),
            Self::Scripts => view
                .scripts
                .iter()
                .map(|script| {
                    (
                        format!("{} — {}", script.name, script.command),
                        Action::core(Event::RunScript {
                            id: script.id.clone(),
                        }),
                    )
                })
                .collect(),
        }
    }
}

fn git_action(action: &str) -> Action {
    Action::core(Event::GitAction {
        action: action.into(),
    })
}

impl Commit {
    fn new(parent: Rid, actions: &Actions) -> Self {
        let root = add(parent, panel(R_WIDGET_VBOX, 6.0));
        heading(root, "Commit");
        let subject = add(root, input("Subject", ""));
        name(subject, "commit-subject");
        on_text(subject, actions, |text| {
            Action::core(Event::SetCommitSubject { text })
        });
        let description = add(root, unsafe { Rtext_editor_create(c"".as_ptr()) });
        name(description, "commit-description");
        unsafe {
            Rtext_editor_set_word_wrap(description, 1);
            Rtext_editor_set_placeholder(description, c"Description (optional)".as_ptr());
            Rwidget_set_accessible_name(description, c"Commit description".as_ptr());
            Rwidget_set_size(description, 0.0, 76.0);
        }
        on_editor_text(description, actions, |text| {
            Action::core(Event::SetCommitDescription { text })
        });
        let state = add(root, panel(R_WIDGET_VBOX, 4.0));
        let buttons = add(root, unsafe { Rwidget_create(R_WIDGET_WRAP_BOX) });
        unsafe { Rpanel_set_spacing(buttons, 6.0) };
        Self {
            root,
            subject,
            description,
            state,
            buttons,
            loaded: None,
        }
    }

    fn update(&mut self, view: &GitPanelView, last: &GitPanelView, actions: &Actions) {
        let draft = &view.commit;
        let text = (draft.commit_workspace.clone(), draft.commit_revision);
        if self.loaded.as_ref() != Some(&text) {
            if input_text(self.subject) != draft.commit_subject {
                set_input(self.subject, &draft.commit_subject);
            }
            if !editor_text_matches(self.description, &draft.commit_description) {
                unsafe {
                    Rtext_editor_set_text(
                        self.description,
                        string(&draft.commit_description).as_ptr(),
                    );
                }
            }
            self.loaded = Some(text);
        }
        unsafe {
            Rtext_input_set_read_only(self.subject, draft.commit_locked.into());
            Rtext_editor_set_read_only(self.description, draft.commit_locked.into());
        }
        if draft.commit_confirming && !last.commit.commit_confirming {
            actions.borrow_mut().push(Action::ReplaceCommitMessage);
        }

        unsafe { Rwidget_clear_children(self.state) };
        if let Some(model) = &draft.commit_generating {
            note(self.state, &format!("Generating with {model}…"), "muted");
        } else if draft.commit_generate_offered {
            let line = row(self.state, 8.0);
            let generate = chip(
                line,
                "Generate message",
                actions,
                Action::core(Event::GenerateCommitMessage),
            );
            name(generate, "commit-generate");
            enabled(generate, draft.can_generate_commit);
            wide(
                line,
                draft.commit_generate_hint.as_deref().unwrap_or_default(),
                12.0,
                "muted",
            );
        }
        if let Some(error) = &draft.commit_error {
            note(self.state, error, "error-text");
        }

        unsafe { Rwidget_clear_children(self.buttons) };
        let commit = add(
            self.buttons,
            button("Commit", R_BUTTON_PRIMARY, actions, git_action("commit")),
        );
        class(commit, "btn-primary");
        name(commit, "git-commit");
        let can_commit = draft.can_commit && !view.busy;
        enabled(commit, can_commit);
        let push = chip(
            self.buttons,
            "Commit & push…",
            actions,
            Action::Confirm {
                title: "Commit and push?".into(),
                detail: format!(
                    "Commits {} and pushes {} to the remote.",
                    count(view.changed_files.len(), "changed file"),
                    view.branch.as_deref().unwrap_or("the branch")
                ),
                event: Box::new(Event::GitAction {
                    action: "commit_push".into(),
                }),
            },
        );
        enabled(push, can_commit && view.has_remote);
        let open = chip(
            self.buttons,
            "Commit, push & open PR…",
            actions,
            git_action("commit_push_pr"),
        );
        enabled(open, can_commit && view.has_remote);
        let push = chip(self.buttons, "Push", actions, git_action("push"));
        enabled(
            push,
            !view.busy && view.has_remote && (view.ahead > 0 || !view.has_upstream),
        );
        let pull = chip(self.buttons, "Pull", actions, Action::core(Event::GitPull));
        enabled(pull, !view.busy && view.has_upstream && view.behind > 0);
        if view.pull_request.is_none() {
            let create = chip(
                self.buttons,
                "Create PR…",
                actions,
                Action::core(Event::PreparePullRequest),
            );
            enabled(
                create,
                !view.busy && view.has_remote && view.branch.is_some(),
            );
        }
    }
}

/// A changed file of the Git pane, with its change opened underneath. The
/// core owns whether it is open, and loads its lines only then.
fn git_file(
    list: Rid,
    file: &ChangedFileView,
    diff: Option<&GitFileDiffView>,
    workspace_root: &str,
    same_device: bool,
    actions: &Actions,
) {
    let open = diff.filter(|diff| diff.expanded);
    let item_card = card(list, "card", 10.0, 7.0);
    let body = add(item_card, panel(R_WIDGET_VBOX, 6.0));
    let row = add(body, panel(R_WIDGET_HBOX, 8.0));
    let (glyph, tip) = if open.is_some() {
        ("chevron-down", format!("Hide changes in {}", file.path))
    } else {
        ("chevron-right", format!("Show changes in {}", file.path))
    };
    named_button(
        row,
        &format!("git-file:{}", file.path),
        glyph,
        &tip,
        actions,
        Action::core(Event::SetGitFileExpanded {
            path: file.path.clone(),
            expanded: open.is_none(),
        }),
    );
    let path = fill(row, label(&file.path, 12.5, false));
    class(path, "row-title");
    let add_lbl = add(row, label(&format!("+{}", file.insertions), 11.5, false));
    class(add_lbl, "diff-add");
    let del_lbl = add(row, label(&format!("-{}", file.deletions), 11.5, false));
    class(del_lbl, "diff-del");
    unsafe {
        Rlabel_set_wrap(add_lbl, 0);
        Rlabel_set_wrap(del_lbl, 0);
        for w in [path, add_lbl, del_lbl] {
            Rslot_set_valign(w, R_VALIGN_CENTER);
        }
    }
    let full = super::local_files::resolve(workspace_root, &file.path);
    let mut file_menu = vec![
        (
            "Open in Files".to_owned(),
            Action::OpenInFiles(file.path.clone()),
        ),
        ("Copy path".to_owned(), Action::CopyText(file.path.clone())),
    ];
    if !workspace_root.is_empty() {
        file_menu.push((
            "Copy full path".to_owned(),
            Action::CopyText(full.to_string_lossy().into_owned()),
        ));
    }
    if super::local_files::can_reveal(same_device, &full) {
        file_menu.push((
            "Reveal in file manager".to_owned(),
            Action::LocalReveal(full.clone()),
        ));
        file_menu.push(("Open in default app".to_owned(), Action::LocalOpen(full)));
    }
    more_button(row, "File actions", actions, file_menu);
    let Some(diff) = open else {
        return;
    };
    let note = |text: &str, classes: &str| {
        let note = add(body, label(text, 12.5, false));
        class(note, classes);
    };
    let shown = diff.file.as_ref();
    let has_lines = shown.is_some_and(|file| !file.hunks.is_empty() || file.images.is_some());
    if diff.loading {
        note(
            if shown.is_some() {
                "Refreshing…"
            } else {
                "Loading change…"
            },
            "muted",
        );
    }
    if let Some(error) = &diff.error {
        note(error, "error-text");
        let retry = add(
            body,
            button(
                "Retry",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::ReloadGitFileDiff {
                    path: file.path.clone(),
                }),
            ),
        );
        class(retry, "chip");
        unsafe {
            Rwidget_set_name(retry, string(&format!("git-retry:{}", file.path)).as_ptr());
            Rslot_set_halign(retry, R_HALIGN_LEFT);
        }
    } else if let Some(shown) = shown.filter(|_| has_lines) {
        let code = add(body, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(code, "diff-code");
        unsafe {
            Rborder_set_padding(code, 0.0, 0.0, 0.0, 0.0);
            Rwidget_set_name(code, string(&format!("git-diff:{}", file.path)).as_ptr());
        }
        outline_from_theme(code, 1.0);
        let lines = add(code, panel(R_WIDGET_VBOX, 0.0));
        super::diff_body::file_body_with_actions(lines, shown, true, Some(actions));
    } else if !diff.truncated {
        match shown {
            Some(shown) => note(
                match shown.change {
                    DiffChangeKind::Binary => "Binary file: its contents have no text diff.",
                    DiffChangeKind::Renamed => "Renamed without changes to its contents.",
                    DiffChangeKind::Added => "The added file is empty.",
                    DiffChangeKind::Deleted => "The deleted file was empty.",
                    DiffChangeKind::Modified => "No line changes to show.",
                },
                "muted",
            ),
            None if !diff.loading => note("No change to show.", "muted"),
            None => {}
        }
    }
    if diff.truncated {
        note(
            if has_lines {
                "Only part of this file's change fits; the rest is not shown."
            } else {
                "This change is too large to show."
            },
            "muted",
        );
    }
}
