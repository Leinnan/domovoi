//! What the panel beside a thread loads: the working tree, diffs, files,
//! artifacts and the pull request.

use super::*;

/// Subscribes to push-based filesystem changes while the Files panel is open.
pub(crate) fn sync_workspace_changes(model: &mut Model) -> Cmd {
    let desired = (model.panel.open
        && model.panel.tab == crate::client::PanelTab::Files
        && !model.panel.files.root.is_empty())
    .then(|| model.panel.files.root.clone());
    let stale: Vec<Route> = model
        .rpc_routes()
        .into_iter()
        .filter(|route| match route {
            Route::WorkspaceChanges(cwd) => desired.as_deref() != Some(cwd.as_str()),
            _ => false,
        })
        .collect();
    let mut cmds: Vec<Cmd> = stale.iter().map(|r| unsubscribe(model, r)).collect();
    if let Some(cwd) = desired {
        cmds.push(subscribe(
            model,
            requests::projects_subscribe_changes(&cwd),
            Route::WorkspaceChanges(cwd),
        ));
    }
    Command::all(cmds)
}

/// Opens a file preview, or reads the open one again. What is already known of
/// the file stays on screen until the server answers.
pub(crate) fn open_file(model: &mut Model, path: String) -> Cmd {
    let cwd = if !model.panel.files.root.is_empty() {
        model.panel.files.root.clone()
    } else {
        model.active_cwd().unwrap_or_default()
    };
    if path.is_empty() {
        return Command::done();
    }
    let files = &mut model.panel.files;
    if let Some(open) = files.preview.as_mut().filter(|p| p.path == path)
        && open.reading
    {
        open.read_again = true;
        return Command::done();
    }
    let shown = files
        .preview
        .take()
        .filter(|p| p.path == path && !p.loading && p.error.is_none())
        .or_else(|| files.take_cached_preview(&cwd, &path));
    let request = uuid();
    let preview = shown.unwrap_or_else(|| crate::model::Preview {
        path: path.clone(),
        loading: true,
        ..Default::default()
    });
    files.preview = Some(crate::model::Preview {
        request: request.clone(),
        reading: true,
        ..preview
    });
    call(
        model,
        requests::projects_preview_file(&cwd, &path),
        Route::ReadFile { cwd, path, request },
    )
    .and(render())
}

/// Re-fetches root + expanded directories and clears the file preview cache.
pub(crate) fn refresh_files(model: &mut Model) -> Cmd {
    let cwd = model.panel.files.root.clone();
    if cwd.is_empty() {
        return Command::done();
    }
    model.panel.files.invalidate_preview_cache(&cwd, None);
    model.panel.files.refreshing = true;
    let mut dirs: Vec<String> = vec![String::new()];
    dirs.extend(model.panel.files.expanded.iter().cloned());
    dirs.sort();
    dirs.dedup();
    let cmds: Vec<Cmd> = dirs.iter().map(|d| list_dir(model, d)).collect();
    Command::all(cmds)
}

/// Live data for the active working directory: git status, composer branches,
/// and whichever panel tab is showing.
pub fn refresh_context(model: &mut Model) -> Cmd {
    let Some(cwd) = model.active_cwd() else {
        return forget_context(model);
    };
    let mut cmds = vec![crate::opencode::load_agents(model)];
    if model.panel.git.cwd != cwd {
        let old = model.panel.git.cwd.clone();
        if !old.is_empty() {
            cmds.push(unsubscribe(model, &Route::VcsStatus(old)));
        }
        let old_files = model.panel.files.root.clone();
        if !old_files.is_empty() {
            cmds.push(unsubscribe(model, &Route::WorkspaceChanges(old_files)));
        }
        model.panel.files.park_tree();
        model.panel.git = Default::default();
        model.panel.git.cwd = cwd.clone();
        // A reconnect comes through here in the same folder: the diff stays as
        // it was left.
        if model.panel.files.root != cwd {
            model.panel.diff = Default::default();
        }
        model.commits.workspace_changed();
        let files = &mut model.panel.files;
        files.root = cwd.clone();
        files.children.clear();
        files.expanded.clear();
        files.loading.clear();
        files.refreshing = false;
        files.query.clear();
        files.revision += 1;
        files.results.clear();
        files.preview = None;
        files.artifact_preview = None;
        files.restore_tree(&cwd);
    }
    cmds.push(subscribe(
        model,
        requests::subscribe_vcs_status(&cwd),
        Route::VcsStatus(cwd.clone()),
    ));
    if model.composer.branches_cwd != cwd {
        model.composer.branches_cwd = cwd.clone();
        model.composer.branches.clear();
        model.composer.worktree_entries.clear();
        cmds.push(call(
            model,
            requests::vcs_list_refs(&cwd),
            Route::ListRefs(cwd.clone()),
        ));
        cmds.push(call(
            model,
            requests::vcs_list_worktrees(&cwd),
            Route::ListWorktrees(cwd),
        ));
    }
    cmds.push(sync_workspace_changes(model));
    if model.panel.open {
        cmds.push(load_panel_tab(model));
    }
    Command::all(cmds)
}

/// The open thread's folder is not known yet (it was opened by id, ahead of
/// its shell): an empty panel, rather than the folder of what was open before.
fn forget_context(model: &mut Model) -> Cmd {
    // One being started here is in the project already shown.
    let starting = model
        .selected_thread
        .as_deref()
        .is_some_and(|id| model.launching_shown(id).is_some());
    if starting {
        return Command::done();
    }
    let old = std::mem::take(&mut model.panel.git.cwd);
    if old.is_empty() {
        return Command::done();
    }
    let mut cmds = vec![unsubscribe(model, &Route::VcsStatus(old))];
    let old_files = std::mem::take(&mut model.panel.files.root);
    if !old_files.is_empty() {
        model.panel.files.root = old_files.clone();
        model.panel.files.park_tree();
        model.panel.files.root.clear();
        cmds.push(unsubscribe(model, &Route::WorkspaceChanges(old_files)));
    }
    model.panel.git = Default::default();
    model.panel.diff = Default::default();
    model.commits.workspace_changed();
    let files = &mut model.panel.files;
    files.children.clear();
    files.expanded.clear();
    files.loading.clear();
    files.refreshing = false;
    files.query.clear();
    files.revision += 1;
    files.results.clear();
    files.preview = None;
    files.artifact_preview = None;
    model.composer.branches_cwd.clear();
    model.composer.branches.clear();
    Command::all(cmds)
}

/// The open thread arrived, or moved to another project or folder: what is
/// shown beside it follows.
pub(crate) fn follow_selected_thread(model: &mut Model) -> Cmd {
    let Some(project) = model
        .selected_thread
        .as_deref()
        .and_then(|id| model.thread_shell(id))
        .map(|shell| shell.project_id.as_str().to_owned())
    else {
        return Command::done();
    };
    model.selected_project = Some(project);
    if model
        .active_cwd()
        .is_none_or(|cwd| cwd == model.panel.git.cwd)
    {
        return Command::done();
    }
    refresh_context(model)
}

/// A working-tree update can change every file's diff: drop files that left
/// the status, mark the rest out of date, and reload the ones left open.
pub fn git_working_tree_changed(model: &mut Model) -> Cmd {
    let listed: std::collections::HashSet<String> = model
        .panel
        .git
        .local
        .as_ref()
        .filter(|local| local.is_repo)
        .map(|local| {
            local
                .working_tree
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect()
        })
        .unwrap_or_default();
    model
        .panel
        .git
        .file_diffs
        .retain(|path, _| listed.contains(path));
    for state in model.panel.git.file_diffs.values_mut() {
        state.wanted += 1;
    }
    sync_git_file_diffs(model)
}

/// Marks changes out of date without waiting for a status update (Refresh).
pub fn refresh_git_file_diffs(model: &mut Model) -> Cmd {
    for state in model.panel.git.file_diffs.values_mut() {
        state.wanted += 1;
    }
    sync_git_file_diffs(model)
}

/// Starts each open file diff that has no current answer and no request.
pub(super) fn sync_git_file_diffs(model: &mut Model) -> Cmd {
    let ready: Vec<String> = model
        .panel
        .git
        .file_diffs
        .iter()
        .filter(|(_, state)| {
            state.expanded && state.request.is_none() && state.at != Some(state.wanted)
        })
        .map(|(path, _)| path.clone())
        .collect();
    let mut cmds = Vec::with_capacity(ready.len());
    for path in ready {
        cmds.push(start_git_file_diff(model, &path));
    }
    Command::all(cmds)
}

pub(super) fn start_git_file_diff(model: &mut Model, path: &str) -> Cmd {
    let cwd = model.panel.git.cwd.clone();
    if cwd.is_empty() {
        return Command::done();
    }
    let Some(state) = model.panel.git.file_diffs.get_mut(path) else {
        return Command::done();
    };
    if state.request.is_some() {
        return Command::done();
    }
    if model.connection != Connection::Connected {
        state.at = Some(state.wanted);
        state.error = Some("Not connected to the server. Try again once it's back.".into());
        state.file = None;
        return render();
    }
    let id = uuid();
    let wanted = state.wanted;
    state.request = Some(crate::model::GitFileDiffRequest {
        id: id.clone(),
        wanted,
    });
    state.error = None;
    call(
        model,
        requests::review_get_git_file_diff(&cwd, path),
        Route::GitFileDiff {
            cwd,
            path: path.to_owned(),
            request: id,
        },
    )
}

/// The server answered one file's diff. An answer for a request that has been
/// replaced, or for a file no longer listed, is dropped. An answer a newer
/// working tree has already superseded starts one more load.
pub fn git_file_diff_replied(
    model: &mut Model,
    cwd: &str,
    path: &str,
    request: &str,
    mut file: Option<crate::view::DiffFileView>,
    truncated: bool,
    error: Option<String>,
) -> Cmd {
    if model.panel.git.cwd != cwd {
        return Command::done();
    }
    let Some(state) = model.panel.git.file_diffs.get_mut(path) else {
        return Command::done();
    };
    let Some(pending) = &state.request else {
        return Command::done();
    };
    if pending.id != request {
        return Command::done();
    }
    let wanted = pending.wanted;
    state.request = None;
    state.at = Some(wanted);
    if let Some(message) = error {
        state.error = Some(message);
        state.file = None;
        state.truncated = false;
    } else {
        state.error = None;
        if let (Some(prev), Some(next)) = (
            state.file.as_ref().and_then(|f| f.images.clone()),
            file.as_mut(),
        ) {
            next.images = Some(prev);
        }
        state.file = file;
        state.truncated = truncated;
    }
    // A newer working tree or a refresh was asked for while this request was
    // out. One more load settles it, whether this one worked or not; a failure
    // of that newer load waits for Retry.
    let reload = state.expanded && wanted != state.wanted;
    if reload {
        sync_git_file_diffs(model).and(render())
    } else {
        render()
    }
}

/// Starts lazy before/after image loading for an expanded Git Status file.
pub(crate) fn start_git_diff_images(model: &mut Model, path: &str) -> Cmd {
    let cwd = model.panel.git.cwd.clone();
    if cwd.is_empty() || model.connection != Connection::Connected {
        return Command::done();
    }
    let Some(state) = model.panel.git.file_diffs.get_mut(path) else {
        return Command::done();
    };
    let Some(file) = state.file.as_mut() else {
        return Command::done();
    };
    if !crate::diff::is_image_diff_candidate(file) {
        return Command::done();
    }
    let prev_path = file.old_path.clone();
    let mut pair = file.images.clone().unwrap_or_default();
    pair.loading = true;
    pair.error = None;
    file.images = Some(pair);
    let request = state
        .request
        .as_ref()
        .map(|r| r.id.clone())
        .unwrap_or_else(uuid);
    call(
        model,
        requests::review_get_diff_images(&cwd, "working-tree", path, prev_path.as_deref()),
        Route::GitDiffImages {
            cwd,
            path: path.to_owned(),
            request,
        },
    )
}

/// Starts lazy before/after image loading for an expanded `DiffPane` file.
pub(crate) fn start_diff_images(model: &mut Model, path: &str) -> Cmd {
    let source = model.panel.diff.source.clone();
    let source_kind = match source.as_str() {
        "working" => "working-tree",
        "branch" => "branch",
        _ => return Command::done(),
    };
    let owner = diff_owner(model, &source);
    let cwd = model.active_cwd().unwrap_or_default();
    if cwd.is_empty() || model.connection != Connection::Connected {
        return Command::done();
    }
    let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path) else {
        return Command::done();
    };
    let Some(file) = entry.file.as_mut() else {
        return Command::done();
    };
    if !crate::diff::is_image_diff_candidate(file) {
        return Command::done();
    }
    let prev_path = file.old_path.clone().or_else(|| entry.old_path.clone());
    let mut pair = file.images.clone().unwrap_or_default();
    pair.loading = true;
    pair.error = None;
    file.images = Some(pair);
    let request = uuid();
    call(
        model,
        requests::review_get_diff_images(&cwd, source_kind, path, prev_path.as_deref()),
        Route::DiffImages {
            source,
            of: owner,
            path: path.to_owned(),
            request,
        },
    )
}

/// The Files tab carries the old Diff destination as its Changes view. Other
/// tabs are their own destination.
pub fn panel_destination(tab: &str) -> (String, Option<crate::client::FilesMode>) {
    match tab {
        "diff" => ("files".into(), Some(crate::client::FilesMode::Changes)),
        "files" => ("files".into(), Some(crate::client::FilesMode::AllFiles)),
        other => (other.into(), None),
    }
}

/// True once the diff has finished loading without error and has no changed files.
pub(crate) fn diff_is_known_empty(model: &Model) -> bool {
    let d = &model.panel.diff;
    d.loaded && !d.loading && d.error.is_none() && d.files().is_empty()
}

/// The panel is showing the workspace's changes (the old Diff tab).
pub fn showing_changes(model: &Model) -> bool {
    model.panel.open
        && model.panel.tab.as_str() == "files"
        && model.panel.files_mode == crate::client::FilesMode::Changes
}

/// Loads what the Files tab's selected view needs, unless it is already there.
pub fn load_files_mode(model: &mut Model) -> Cmd {
    match model.panel.files_mode {
        crate::client::FilesMode::Changes => {
            if model.panel.diff.loading || model.panel.diff.loaded {
                Command::done()
            } else {
                refresh_diff(model)
            }
        }
        crate::client::FilesMode::AllFiles => {
            if model.panel.files.children.contains_key("") || model.panel.files.root.is_empty() {
                return Command::done();
            }
            list_dir(model, "")
        }
    }
}

/// Moves the panel off a tab the selected session cannot offer. Runs when
/// the session's git state arrives or the session goes away, so the hidden
/// tab is never left as the active one.
pub(crate) fn settle_panel_tab(model: &mut Model) -> Cmd {
    let tab = model.panel.tab;
    if !matches!(
        tab,
        crate::client::PanelTab::Git
            | crate::client::PanelTab::PullRequest
            | crate::client::PanelTab::Agents
            | crate::client::PanelTab::Bot
    ) || model.panel_tab_availability(tab) != crate::client::TabAvailability::Absent
    {
        return Command::done();
    }
    model.panel.tab = crate::client::PanelTab::Files;
    if model.panel.open {
        load_panel_tab(model)
    } else {
        Command::done()
    }
}

pub fn load_panel_tab(model: &mut Model) -> Cmd {
    match model.panel.tab.as_str() {
        "diff" => refresh_diff(model),
        "files" => load_files_mode(model),
        "terminal" => {
            if model.panel.terminals.is_empty()
                && model.selected_thread.is_some()
                && !model.panel.opening_claude_code
            {
                return new_terminal(model);
            }
            Command::done()
        }
        "artifacts" if !model.defer_artifact_history => {
            let load = if model.panel.artifacts.gallery.unsupported {
                load_full_transcript(model)
            } else {
                crate::gallery::ensure(model)
            };
            load.and(ensure_active_artifact_loaded(model))
        }
        "pr" => ensure_active_pr_loaded(model),
        "bot" => crate::bots::follow_chat(model),
        _ => Command::done(),
    }
}

pub(super) fn ensure_active_pr_loaded(model: &mut Model) -> Cmd {
    let key = model
        .selected_thread
        .as_deref()
        .and_then(|id| model.thread_shell(id))
        .and_then(|shell| {
            crate::pull_request_sheet::active_link(shell)
                .map(|link| crate::pull_request_sheet::link_key(shell, link))
        })
        .or_else(|| {
            let pr = model.panel.git.remote.as_ref()?.pr.as_ref()?;
            let (_, repo) = crate::pull_request_sheet::parse_pr_url(&pr.url)?;
            let pid = model
                .selected_thread
                .as_deref()
                .and_then(|id| model.thread_shell(id))
                .map(|s| s.project_id.as_str())
                .or(model.selected_project.as_deref())?;
            Some(format!("{pid}#{repo}#{}", pr.number))
        });
    let Some(key) = key else {
        return Command::done();
    };
    if model.pages.pr_selected.as_deref() == Some(key.as_str())
        && (model.pages.pr_detail.is_some() || model.pages.pr_detail_error.is_none())
    {
        return Command::done();
    }
    select_pull_request(model, key)
}

/// Loads the selected version when its gallery metadata is available.
pub(crate) fn refresh_gallery_version(model: &mut Model) -> Cmd {
    let state = &model.panel.artifacts;
    let Some(artifact_id) = state.active_id.as_deref() else {
        return Command::done();
    };
    let Some(item) = state.gallery.summary_for(artifact_id) else {
        return Command::done();
    };
    let version = state.active_version.unwrap_or(item.latest_version);
    crate::gallery::request_version(model, artifact_id.to_owned(), version)
}

pub(super) fn ensure_active_artifact_loaded(model: &mut Model) -> Cmd {
    let Some(tid) = model.selected_thread.clone() else {
        return Command::done();
    };
    let collected = crate::present::collect_artifacts_for_model(model);
    let valid = model.panel.artifacts.thread_id.as_deref() == Some(tid.as_str())
        && model
            .panel
            .artifacts
            .active_id
            .as_deref()
            .is_some_and(|id| {
                collected.iter().any(|a| a.id == id)
                    || id.starts_with("file:")
                    || model
                        .panel
                        .artifacts
                        .gallery
                        .items
                        .iter()
                        .any(|item| item.id == id)
            });
    if !valid {
        let first_gallery = model
            .panel
            .artifacts
            .gallery
            .items
            .first()
            .map(|item| item.id.clone());
        if let Some(first) = collected.first() {
            model.panel.artifacts.thread_id = Some(tid);
            model.panel.artifacts.active_id = Some(first.id.clone());
            model.panel.artifacts.active_version = None;
            if model.panel.artifacts.mode.is_empty() {
                model.panel.artifacts.mode = "preview".into();
            }
        } else if let Some(first) = first_gallery {
            model.panel.artifacts.thread_id = Some(tid);
            model.panel.artifacts.active_id = Some(first);
            model.panel.artifacts.active_version = None;
            if model.panel.artifacts.mode.is_empty() {
                model.panel.artifacts.mode = "preview".into();
            }
        } else {
            return Command::done();
        }
    }
    load_active_artifact(model)
}

pub(crate) fn load_active_artifact(model: &mut Model) -> Cmd {
    let Some(tid) = model.selected_thread.clone() else {
        return Command::done();
    };
    let Some(active_id) = model.panel.artifacts.active_id.clone() else {
        return Command::done();
    };
    let dark = model.panel.artifacts.dark;
    let connected = model.connection == Connection::Connected;
    let collected = crate::present::collect_artifacts_for_model(model);
    let mut cmds = vec![];

    let (kind, version, source, path) = if let Some((art, version)) =
        crate::present::active_artifact(model, &collected, &active_id)
    {
        let Some(ver) = art.versions.iter().find(|entry| entry.version == version) else {
            return Command::done();
        };
        let path = if matches!(art, std::borrow::Cow::Borrowed(_)) {
            ver.path.clone().or_else(|| art.path.clone())
        } else {
            ver.path.clone()
        };
        (art.kind.clone(), version, ver.source.clone(), path)
    } else if let Some(rel) = active_id.strip_prefix("file:") {
        let kind = crate::artifacts::artifact_kind_for_path(rel)
            .unwrap_or("html")
            .to_owned();
        (kind, 1, None, Some(rel.to_owned()))
    } else {
        return Command::done();
    };

    if source.is_none()
        && let Some(rel_path) = path.as_deref()
        && let Some(root) = model.active_cwd()
        && !model
            .panel
            .artifacts
            .file_read
            .as_ref()
            .is_some_and(|read| {
                read.thread == tid
                    && read.root == root
                    && read.preview.path == rel_path
                    && (read.preview.loading || read.preview.error.is_none())
            })
    {
        let request = uuid();
        model.panel.artifacts.file_read = Some(crate::model::ArtifactRead {
            request: request.clone(),
            thread: tid.clone(),
            root: root.clone(),
            preview: crate::model::Preview {
                path: rel_path.to_owned(),
                loading: connected,
                error: (!connected).then(|| "Connect to the server to preview this file.".into()),
                ..Default::default()
            },
        });
        if connected {
            cmds.push(call(
                model,
                requests::projects_read_file(&root, rel_path),
                Route::ReadPanelArtifactFile(request),
            ));
        }
    }

    if connected {
        let needs_url = !model.panel.artifacts.preview_url.as_ref().is_some_and(|u| {
            u.matches(&tid, &active_id, version)
                && u.dark == dark
                && (u.loading
                    || (u.url.is_some() && u.expires_at.is_none_or(|at| at > model.now_ms)))
        });
        if needs_url {
            let url_req = if kind == "html"
                && source.is_none()
                && let Some(rel_path) = path.as_deref()
                && let Some(root) = model.active_cwd()
            {
                Some(requests::artifact_bundle(&root, rel_path))
            } else if kind == "react"
                && let Some(src) = source.as_deref().filter(|s| !s.trim().is_empty())
            {
                Some(requests::artifact_react_preview(src, dark))
            } else if kind == "mermaid"
                && let Some(src) = source.as_deref().filter(|s| !s.trim().is_empty())
            {
                Some(requests::mermaid_diagram_svg(src, dark))
            } else {
                None
            };
            if let Some(req) = url_req {
                let request = uuid();
                model.panel.artifacts.preview_url = Some(crate::model::ArtifactPreviewUrl {
                    request: request.clone(),
                    thread: tid,
                    artifact_id: active_id,
                    version,
                    dark,
                    url: None,
                    expires_at: None,
                    loading: true,
                    error: None,
                });
                cmds.push(call(model, req, Route::ArtifactPreviewUrl(request)));
            }
        }
    }

    Command::all(cmds)
}

pub(crate) fn list_dir(model: &mut Model, dir: &str) -> Cmd {
    let cwd = model.panel.files.root.clone();
    model.panel.files.loading.insert(dir.to_owned());
    call(
        model,
        requests::projects_list_entries(&cwd, dir),
        Route::ListEntries {
            cwd,
            dir: dir.to_owned(),
        },
    )
}

/// The diff sources for the current context, first = default.
pub fn diff_sources(model: &Model) -> Vec<(String, String)> {
    let mut out = vec![];
    if let Some(state) = &model.thread {
        let checkpoints = crate::present::checkpoints(state);
        if !checkpoints.is_empty() {
            out.push(("thread".to_owned(), "All changes in this thread".to_owned()));
            for c in checkpoints.iter().rev() {
                out.push((
                    format!("turn:{}", c.turn_count),
                    format!("Turn {}", c.turn_count),
                ));
            }
        }
    }
    out.push(("working".into(), "Uncommitted changes".into()));
    out.push(("branch".into(), "Branch changes".into()));
    out
}

pub fn load_diff(model: &mut Model) -> Cmd {
    fetch_diff(model, false)
}

/// Stale-while-revalidate refresh for the active diff source.
pub fn refresh_diff(model: &mut Model) -> Cmd {
    let keep = !model.panel.diff.entries.is_empty();
    fetch_diff(model, keep)
}

fn fetch_diff(model: &mut Model, keep_existing: bool) -> Cmd {
    let sources = diff_sources(model);
    if !sources.iter().any(|(id, _)| *id == model.panel.diff.source) {
        model.panel.diff.source = sources
            .first()
            .map(|(id, _)| id.clone())
            .unwrap_or_default();
        model.panel.diff.clear_entries();
    }
    let source = model.panel.diff.source.clone();
    let owner = diff_owner(model, &source);
    let d = &mut model.panel.diff;
    // Another folder's or thread's patches are not shown while these load.
    if d.owner != owner {
        d.clear_entries();
    }
    let same_context = keep_existing && !d.entries.is_empty();
    d.owner = owner.clone();
    d.generation = d.generation.wrapping_add(1);
    let generation = d.generation;
    let ignore_ws = d.ignore_whitespace;
    if same_context {
        d.refreshing = true;
        d.loading = false;
    } else {
        d.loading = true;
        d.refreshing = false;
        d.loaded = false;
    }
    d.error = None;
    let thread = model.selected_thread.clone();
    let cwd = model.active_cwd().unwrap_or_default();
    let route = Route::Diff {
        of: owner,
        source: source.clone(),
        generation,
    };
    match (source.as_str(), thread) {
        ("thread", Some(t)) => {
            let to = model
                .held_thread(&t)
                .map(|s| {
                    crate::present::checkpoints(s)
                        .last()
                        .map(|c| c.turn_count)
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            call(
                model,
                requests::orchestration_get_full_thread_diff_opts(&t.into(), to, true, None),
                route,
            )
        }
        (s, Some(t)) if s.starts_with("turn:") => {
            let n: u32 = s[5..].parse().unwrap_or(1);
            call(
                model,
                requests::orchestration_get_turn_diff_opts(&t.into(), n, true, None),
                route,
            )
        }
        ("branch", _) => call(
            model,
            requests::review_get_diff_preview_meta(&cwd, DiffSource::BranchRange, ignore_ws),
            route,
        ),
        _ => call(
            model,
            requests::review_get_diff_preview_meta(&cwd, DiffSource::WorkingTree, ignore_ws),
            route,
        ),
    }
}

const MAX_CONCURRENT_DIFF_LOADS: usize = 6;

/// Starts lazy single-file diff loads for expanded entries up to the concurrency cap.
pub(crate) fn sync_diff_files(model: &mut Model) -> Cmd {
    let active = model
        .panel
        .diff
        .entries
        .iter()
        .filter(|e| e.request.is_some())
        .count();
    let budget = MAX_CONCURRENT_DIFF_LOADS.saturating_sub(active);
    if budget == 0 {
        return Command::done();
    }
    let ready: Vec<String> = model
        .panel
        .diff
        .entries
        .iter()
        // One that failed waits for `ReloadDiffFile`.
        .filter(|e| e.expanded && !e.loaded && e.request.is_none() && e.error.is_none())
        .take(budget)
        .map(|e| e.path.clone())
        .collect();
    let mut cmds = Vec::with_capacity(ready.len());
    for path in ready {
        cmds.push(start_diff_file_load(model, &path));
    }
    Command::all(cmds)
}

pub(crate) fn start_diff_file_load(model: &mut Model, path: &str) -> Cmd {
    let source = model.panel.diff.source.clone();
    let owner = diff_owner(model, &source);
    let ignore_ws = model.panel.diff.ignore_whitespace;
    let cwd = model.active_cwd().unwrap_or_default();
    let thread = model.selected_thread.clone();
    if model.connection != Connection::Connected {
        if let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path)
            && entry.file.is_none()
        {
            entry.loading = false;
            entry.request = None;
            entry.error = Some("Not connected to the server. Try again once it's back.".into());
        }
        return Command::done();
    }
    let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path) else {
        return Command::done();
    };
    if entry.request.is_some() {
        return Command::done();
    }
    let req_id = uuid();
    let prev_path = entry.old_path.clone();
    let full = entry.expanded_context || entry.expanding_context;
    entry.request = Some(req_id.clone());
    entry.loading = true;
    entry.error = None;
    let route = Route::DiffFile {
        source: source.clone(),
        of: owner,
        path: path.to_owned(),
        request: req_id,
    };
    match (source.as_str(), thread) {
        ("thread", Some(t)) => {
            let to = model
                .held_thread(&t)
                .map(|s| {
                    crate::present::checkpoints(s)
                        .last()
                        .map(|c| c.turn_count)
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            call(
                model,
                requests::orchestration_get_full_thread_diff_opts(&t.into(), to, false, Some(path)),
                route,
            )
        }
        (s, Some(t)) if s.starts_with("turn:") => {
            let n: u32 = s[5..].parse().unwrap_or(1);
            call(
                model,
                requests::orchestration_get_turn_diff_opts(&t.into(), n, false, Some(path)),
                route,
            )
        }
        ("branch", _) => call(
            model,
            requests::review_get_diff_preview_file(
                &cwd,
                DiffSource::BranchRange,
                path,
                prev_path.as_deref(),
                ignore_ws,
                full,
            ),
            route,
        ),
        _ => call(
            model,
            requests::review_get_diff_preview_file(
                &cwd,
                DiffSource::WorkingTree,
                path,
                prev_path.as_deref(),
                ignore_ws,
                full,
            ),
            route,
        ),
    }
}

/// Reads an open file again with every unchanged line.
pub(crate) fn expand_diff_file_context(model: &mut Model, path: &str) -> Cmd {
    if !matches!(model.panel.diff.source.as_str(), "working" | "branch") {
        model.toast(
            "info",
            "Full-context expansion is available for uncommitted and branch diffs.",
        );
        return Command::done();
    }
    if model.connection != Connection::Connected {
        model.toast("error", "Not connected to the server.");
        return Command::done();
    }
    let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path) else {
        return Command::done();
    };
    if entry.expanding_context || entry.expanded_context {
        return Command::done();
    }
    entry.expanding_context = true;
    entry.expanded = true;
    // What is on its way is the short one.
    entry.request = None;
    start_diff_file_load(model, path)
}
