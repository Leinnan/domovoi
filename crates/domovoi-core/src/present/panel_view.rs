//! The panel beside a thread: terminals and artifacts.

use super::*;

/// The panel's terminals: all of the view a terminal's output changes.
pub(crate) fn terminal_panel(model: &Model) -> TerminalPanelView {
    let p = &model.panel;
    let detail = |id: &str| {
        p.terminal_details.iter().find(|terminal| {
            terminal.terminal_id == id
                && Some(terminal.thread_id.as_str()) == p.terminal_owner.as_deref()
        })
    };
    let screen = |session: &crate::terminal::Session| {
        let mut view = session.screen_view();
        if let Some(info) = detail(&session.id) {
            view.restored = info.restored;
            view.has_saved_screen = info.has_saved_screen;
        }
        view
    };
    let split = p
        .terminal_splits
        .iter()
        .find(|split| {
            Some(split.environment.as_str()) == model.active_env.as_deref()
                && Some(split.thread.as_str()) == model.selected_thread.as_deref()
        })
        .and_then(|split| {
            let active = p.active_terminal.as_ref()?;
            let mut pair = p
                .terminals
                .iter()
                .enumerate()
                .filter(|(_, terminal)| terminal.id != *active);
            let (other_at, other) = pair.next()?;
            let (active_at, active) = p
                .terminals
                .iter()
                .enumerate()
                .find(|(_, terminal)| terminal.id == *active)?;
            let (left, right) = if active_at < other_at {
                (active, other)
            } else {
                (other, active)
            };
            Some(TerminalSplitView {
                stacked: split.stacked,
                percent: split.percent,
                left: screen(left),
                right: screen(right),
            })
        });
    TerminalPanelView {
        can_rename: p.terminal_details_available,
        split,
        tabs: p
            .terminals
            .iter()
            .map(|t| TerminalTabView {
                id: t.id.clone(),
                label: detail(&t.id)
                    .map(|info| {
                        let generated = format!("Terminal {}", t.id.trim_start_matches("term-"));
                        if info.label != generated {
                            info.label.clone()
                        } else {
                            info.title.clone().unwrap_or_else(|| info.label.clone())
                        }
                    })
                    .unwrap_or_else(|| t.label.clone()),
                running: t.running(),
                active: p.active_terminal.as_deref() == Some(t.id.as_str()),
            })
            .collect(),
        active: p
            .active_terminal
            .as_deref()
            .and_then(|id| p.terminals.iter().find(|t| t.id == id))
            .map(screen),
    }
}

pub(super) fn panel(
    model: &Model,
    collected_artifacts: &[crate::artifacts::CollectedArtifact],
) -> PanelView {
    let p = &model.panel;
    let git_tab = model.git_tab_availability();
    let pull_request_tab = model.pull_request_tab_availability();
    let tasks_tab = model.tasks_tab_availability();
    let tab = if (p.tab == crate::client::PanelTab::Git
        && git_tab == crate::client::TabAvailability::Absent)
        || (p.tab == crate::client::PanelTab::PullRequest
            && pull_request_tab == crate::client::TabAvailability::Absent)
        || (p.tab == crate::client::PanelTab::Agents
            && tasks_tab == crate::client::TabAvailability::Absent)
    {
        crate::client::PanelTab::Files
    } else {
        p.tab
    };
    let total_files = p.diff.entries.len() as u32;
    let (total_additions, total_deletions) =
        p.diff.entries.iter().fold((0u32, 0u32), |(a, d), e| {
            (a.saturating_add(e.additions), d.saturating_add(e.deletions))
        });
    let filter_lower = p.diff.filter.trim().to_ascii_lowercase();
    let files: Vec<DiffFileEntryView> = p
        .diff
        .entries
        .iter()
        .filter(|e| {
            filter_lower.is_empty()
                || e.path.to_ascii_lowercase().contains(&filter_lower)
                || e.old_path
                    .as_deref()
                    .is_some_and(|old| old.to_ascii_lowercase().contains(&filter_lower))
        })
        .map(|e| DiffFileEntryView {
            path: e.path.clone(),
            old_path: e.old_path.clone(),
            change: e.change,
            additions: e.additions,
            deletions: e.deletions,
            expanded: e.expanded,
            loading: e.loading,
            loaded: e.loaded,
            error: e.error.clone(),
            file: if e.expanded { e.file.clone() } else { None },
            truncated: e.truncated,
            expanded_context: e.expanded_context,
            expanding_context: e.expanding_context,
        })
        .collect();
    let mut entries = vec![];
    file_tree(model, "", 0, &mut entries);
    let local = p.git.local.as_ref();
    let remote = p.git.remote.as_ref();
    let tree = local.map(|local| &local.working_tree);
    let modified_paths: Vec<String> = tree
        .into_iter()
        .flat_map(|t| t.files.iter().map(|f| f.path.clone()))
        .collect();
    PanelView {
        open: p.open,
        tab: if matches!(
            tab,
            crate::client::PanelTab::Empty | crate::client::PanelTab::Diff
        ) {
            crate::client::PanelTab::Files
        } else {
            tab
        },
        git_tab,
        pull_request_tab,
        tasks_tab,
        files_mode: if p.tab == crate::client::PanelTab::Diff {
            crate::client::FilesMode::Changes
        } else {
            p.files_mode
        },
        diff: DiffPanelView {
            sources: update::diff_sources(model)
                .into_iter()
                .map(|(value, label)| ChoiceView { value, label })
                .collect(),
            selected_source: p.diff.source.clone(),
            loading: p.diff.loading,
            loaded: p.diff.loaded,
            refreshing: p.diff.refreshing,
            error: p.diff.error.clone(),
            files,
            truncated: p.diff.truncated,
            ignore_whitespace: p.diff.ignore_whitespace,
            filter: p.diff.filter.clone(),
            total_files,
            total_additions,
            total_deletions,
        },
        terminal: terminal_panel(model),
        files: FilesPanelView {
            root: p.files.root.clone(),
            entries,
            loading: p.files.loading.contains(""),
            refreshing: p.files.refreshing,
            query: p.files.query.clone(),
            results: p.files.results.iter().map(entry_view).collect(),
            modified_paths,
            show_ignored: !p.files.hide_ignored,
            artifact_preview: p
                .files
                .artifact_preview
                .as_ref()
                .filter(|read| read.current(model))
                .map(|read| {
                    let pv = &read.preview;
                    FilePreviewView {
                        path: pv.path.clone(),
                        spans: vec![],
                        text: pv.text.clone(),
                        image_url: None,
                        truncated: pv.truncated,
                        error: pv.error.clone(),
                        loading: pv.loading,
                        editable: false,
                        size_label: None,
                        lfs: None,
                        version: pv.version,
                        save_conflict: false,
                    }
                }),
            preview: p.files.preview.as_ref().map(|pv| FilePreviewView {
                path: pv.path.clone(),
                spans: pv.spans.clone(),
                text: pv.text.clone(),
                image_url: pv
                    .image_url
                    .as_ref()
                    .map(|url| format!("{}{url}", model.server_url)),
                truncated: pv.truncated,
                error: pv.error.clone(),
                loading: pv.loading,
                editable: !pv.loading
                    && !pv.truncated
                    && pv.error.is_none()
                    && pv.image_url.is_none()
                    && pv.lfs.is_none(),
                size_label: (!pv.loading && pv.error.is_none())
                    .then(|| bytes_label(pv.byte_length as f64)),
                lfs: pv.lfs.as_ref().map(|lfs| lfs_view(pv, lfs)),
                version: pv.version,
                save_conflict: p.files.save_conflict.as_deref() == Some(pv.path.as_str()),
            }),
        },
        git: GitPanelView {
            loading: local.is_none(),
            is_repo: local.is_some_and(|local| local.is_repo),
            branch: local
                .and_then(|local| local.ref_name.clone())
                .filter(|name| !name.is_empty()),
            has_upstream: remote.is_some_and(|remote| remote.has_upstream),
            ahead: remote.map_or(0, |remote| narrow(remote.ahead_count)),
            behind: remote.map_or(0, |remote| narrow(remote.behind_count)),
            changed_files: tree
                .into_iter()
                .flat_map(|tree| &tree.files)
                .map(|f| ChangedFileView {
                    path: f.path.clone(),
                    insertions: narrow(f.insertions),
                    deletions: narrow(f.deletions),
                })
                .collect(),
            file_diffs: tree
                .into_iter()
                .flat_map(|tree| &tree.files)
                .filter_map(|f| {
                    let state = p.git.file_diffs.get(&f.path)?;
                    Some(GitFileDiffView {
                        path: f.path.clone(),
                        expanded: state.expanded,
                        loading: state.request.is_some(),
                        error: state.error.clone(),
                        file: state.file.clone(),
                        truncated: state.truncated,
                    })
                })
                .collect(),
            insertions: tree.map_or(0, |tree| narrow(tree.insertions)),
            deletions: tree.map_or(0, |tree| narrow(tree.deletions)),
            pull_request: remote.and_then(|remote| remote.pr.as_ref()).map(|pr| {
                let project_id = model
                    .selected_thread
                    .as_deref()
                    .and_then(|id| model.thread_shell(id))
                    .map(|s| s.project_id.as_str())
                    .or(model.selected_project.as_deref())
                    .unwrap_or_default();
                let repository = crate::pull_request_sheet::parse_pr_url(&pr.url)
                    .map(|(_, repo)| repo)
                    .unwrap_or_default();
                let key = if !project_id.is_empty() && !repository.is_empty() {
                    format!("{project_id}#{repository}#{}", pr.number)
                } else {
                    String::new()
                };
                PullRequestRowView {
                    key,
                    repository,
                    number: narrow(pr.number),
                    title: pr.title.clone(),
                    state: pr.state.as_str().to_owned(),
                    draft: pr.is_draft == Some(true),
                    url: pr.url.clone(),
                    head: pr.head_ref.clone(),
                    base: pr.base_ref.clone(),
                    ..Default::default()
                }
            }),
            branches: model.composer.branches.clone(),
            worktrees: crate::present::worktree_views(model, &p.git.cwd),
            scripts: model
                .selected_thread
                .as_deref()
                .and_then(|t| model.thread_shell(t))
                .map(|t| t.project_id.as_str().to_owned())
                .or_else(|| model.selected_project.clone())
                .and_then(|id| model.project(&id))
                .map(|project| {
                    project
                        .scripts
                        .iter()
                        .map(|s| ScriptView {
                            id: s.id.clone(),
                            name: s.name.clone(),
                            command: s.command.clone(),
                            icon: s.icon.as_str().to_owned(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            busy: crate::commit_draft::busy(model, &p.git.cwd),
            progress: p.git.progress.clone(),
            error: p.git.error.clone(),
            has_remote: local.is_some_and(|local| local.has_primary_remote),
            commit: crate::commit_draft::view(model),
        },
        artifacts: artifacts_panel(model, collected_artifacts),
    }
}

/// Resolves an open preview independently of the visible page.
pub(crate) fn active_artifact<'a>(
    model: &Model,
    collected: &'a [crate::artifacts::CollectedArtifact],
    id: &str,
) -> Option<(
    std::borrow::Cow<'a, crate::artifacts::CollectedArtifact>,
    u32,
)> {
    use crate::artifacts::{CollectedArtifact, CollectedVersion};
    let state = &model.panel.artifacts;
    let local = collected.iter().find(|art| art.id == id);
    let metadata = state
        .gallery
        .detail
        .as_ref()
        .filter(|detail| detail.artifact.id == id);
    let remote = state
        .gallery
        .summary_for(id)
        .or(metadata.map(|detail| &detail.artifact));
    let Some(remote) = remote else {
        let local = local?;
        let latest = local.latest()?.version;
        let version = state
            .active_version
            .filter(|v| local.versions.iter().any(|entry| entry.version == *v))
            .unwrap_or(latest);
        return Some((std::borrow::Cow::Borrowed(local), version));
    };

    let version = state.active_version.unwrap_or(remote.latest_version);
    let detail = metadata.filter(|detail| detail.version == version);
    let matching_local = local.and_then(|artifact| {
        let entry = if version == remote.latest_version && !remote.item_id.is_empty() {
            artifact
                .versions
                .iter()
                .find(|entry| entry.item_id == remote.item_id)
        } else {
            artifact
                .versions
                .iter()
                .find(|entry| entry.version == version)
                .filter(|_| model.history_before.is_none())
        };
        entry.map(|entry| (artifact, entry))
    });
    let local_live = local
        .filter(|art| art.streaming)
        .and_then(|art| art.latest());
    let saved_source = detail.and_then(|detail| {
        detail
            .source_present
            .unwrap_or(!detail.source.is_empty())
            .then(|| detail.source.clone())
    });
    let workspace_path = detail.and_then(|detail| detail.path.clone()).or_else(|| {
        (id.starts_with("file:") && version == remote.latest_version)
            .then(|| remote.path.clone())
            .flatten()
    });
    let mut entry = CollectedVersion {
        version,
        item_id: if version == remote.latest_version {
            remote.item_id.clone()
        } else {
            String::new()
        },
        summary: String::new(),
        source: saved_source,
        path: workspace_path,
        hosted_url: detail
            .and_then(|detail| detail.hosted_url.clone())
            .or_else(|| remote.hosted_url.clone()),
    };
    if let Some(local) = local_live
        .filter(|_| version == remote.latest_version)
        .or_else(|| matching_local.map(|(_, entry)| entry))
    {
        if local_live.is_some() || entry.source.is_none() {
            entry.source.clone_from(&local.source);
        }
        entry.path = local.path.clone().or(entry.path);
        entry.item_id.clone_from(&local.item_id);
        entry.summary.clone_from(&local.summary);
        entry.hosted_url = local.hosted_url.clone().or(entry.hosted_url);
    }
    let mut versions: Vec<_> = metadata
        .map(|detail| {
            detail
                .versions
                .iter()
                .map(|v| CollectedVersion {
                    version: v.version,
                    item_id: v.item_id.clone(),
                    summary: v.summary.clone(),
                    source: None,
                    path: None,
                    hosted_url: None,
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(summary) = versions
        .iter_mut()
        .find(|candidate| candidate.version == version)
    {
        entry.item_id = std::mem::take(&mut summary.item_id);
        entry.summary = std::mem::take(&mut summary.summary);
        *summary = entry;
    } else {
        versions.push(entry);
    }
    Some((
        std::borrow::Cow::Owned(CollectedArtifact {
            id: remote.id.clone(),
            title: remote.title.clone(),
            kind: remote.kind.clone(),
            language: remote.language.clone(),
            path: remote.path.clone(),
            hosted_url: remote.hosted_url.clone(),
            streaming: local_live.is_some() || remote.streaming,
            versions,
        }),
        version,
    ))
}

pub(super) fn artifacts_panel(
    model: &Model,
    collected: &[crate::artifacts::CollectedArtifact],
) -> ArtifactsPanelView {
    let state = &model.panel.artifacts;
    let tid = model.selected_thread.as_deref().unwrap_or_default();
    let mode = if state.mode == "code" {
        "code"
    } else {
        "preview"
    }
    .to_owned();
    // The server's pages describe the whole thread; without them (an older
    // server, or nothing loaded yet) the rows that are loaded are the gallery.
    let from_gallery = state.gallery.loaded && state.gallery.current(tid);
    let items = if from_gallery {
        state.gallery.summary_views()
    } else {
        collected
            .iter()
            .map(|artifact| crate::artifacts::summary_view(artifact.summary()))
            .collect()
    };

    let active = state
        .active_id
        .as_deref()
        .filter(|_| state.thread_id.as_deref() == Some(tid))
        .and_then(|active_id| {
            if let Some((art, version)) = active_artifact(model, collected, active_id) {
                let ver = art.versions.iter().find(|entry| entry.version == version)?;
                let (loading_detail, detail_error) =
                    state.gallery.version_status(active_id, version);
                let file_read = state.file_read.as_ref().filter(|r| {
                    r.current(model) && ver.path.as_deref() == Some(r.preview.path.as_str())
                });
                let (source, spans, loading_file, truncated, file_error) = match &ver.source {
                    Some(src) => (
                        src.clone(),
                        crate::highlight::highlight(src, &art.language),
                        false,
                        false,
                        None,
                    ),
                    None => match file_read {
                        Some(read) => (
                            read.preview.text.clone(),
                            read.preview.spans.clone(),
                            read.preview.loading,
                            read.preview.truncated,
                            read.preview.error.clone(),
                        ),
                        None => (
                            String::new(),
                            vec![],
                            ver.path.is_some() && detail_error.is_none(),
                            false,
                            None,
                        ),
                    },
                };
                let url_state = state
                    .preview_url
                    .as_ref()
                    .filter(|u| u.matches(tid, &art.id, ver.version));
                let preview_url = url_state
                    .and_then(|u| u.url.as_deref())
                    .map(|rel| format!("{}{rel}", model.server_url));
                let loading_url = url_state.is_some_and(|u| u.loading)
                    && (art.kind == "react" || (art.kind == "mermaid" && mode == "preview"));
                let usable = ver.source.is_some()
                    || preview_url.is_some()
                    || ver.hosted_url.is_some()
                    || file_read.is_some();
                let error = detail_error.filter(|_| !usable).or(file_error).or_else(|| {
                    if art.kind == "react" {
                        url_state.and_then(|u| u.error.clone())
                    } else {
                        None
                    }
                });
                Some(ActiveArtifactView {
                    id: art.id.clone(),
                    title: art.title.clone(),
                    kind: art.kind.clone(),
                    language: art.language.clone(),
                    version: ver.version,
                    versions: art
                        .version_views()
                        .into_iter()
                        .map(crate::artifacts::version_view)
                        .collect(),
                    mode: mode.clone(),
                    source,
                    spans,
                    preview_url,
                    hosted_url: ver.hosted_url.clone().or_else(|| art.hosted_url.clone()),
                    path: ver.path.clone().or_else(|| art.path.clone()),
                    item_id: crate::artifacts::row_anchor(&art.id, &ver.item_id).to_owned(),
                    loading: loading_file || loading_url || (loading_detail && !usable),
                    truncated,
                    streaming: art.streaming,
                    error,
                })
            } else if let Some(path) = active_id.strip_prefix("file:") {
                // Workspace artifact opened directly (e.g. from Files pane) not yet listed in transcript.
                let kind = crate::artifacts::artifact_kind_for_path(path).unwrap_or("html");
                let file_read = state
                    .file_read
                    .as_ref()
                    .filter(|r| r.current(model) && r.preview.path == path);
                let url_state = state
                    .preview_url
                    .as_ref()
                    .filter(|u| u.matches(tid, active_id, 1));
                let preview_url = url_state
                    .and_then(|u| u.url.as_deref())
                    .map(|rel| format!("{}{rel}", model.server_url));
                Some(ActiveArtifactView {
                    id: active_id.to_owned(),
                    title: crate::artifacts::extract_title(kind, "", Some(path)),
                    kind: kind.to_owned(),
                    language: crate::highlight::language_for_path(path),
                    version: 1,
                    versions: vec![ArtifactVersionView {
                        version: 1,
                        summary: String::new(),
                        item_id: String::new(),
                    }],
                    mode: mode.clone(),
                    source: file_read
                        .map(|r| r.preview.text.clone())
                        .unwrap_or_default(),
                    spans: file_read
                        .map(|r| r.preview.spans.clone())
                        .unwrap_or_default(),
                    preview_url,
                    hosted_url: None,
                    path: Some(path.to_owned()),
                    item_id: String::new(),
                    loading: file_read.is_none_or(|r| r.preview.loading)
                        || (kind == "mermaid"
                            && mode == "preview"
                            && url_state.is_some_and(|u| u.loading)),
                    truncated: file_read.is_some_and(|r| r.preview.truncated),
                    streaming: false,
                    error: file_read.and_then(|r| r.preview.error.clone()),
                })
            } else {
                None
            }
        });

    ArtifactsPanelView {
        items,
        active,
        total: if from_gallery {
            state.gallery.total
        } else {
            collected.len() as u32
        },
        has_more: from_gallery && state.gallery.next_cursor.is_some(),
        loading: state.gallery.loading,
        loading_more: state.gallery.loading_more,
        can_load_earlier: !from_gallery && model.history_before.is_some(),
        error: state.gallery.error.clone(),
    }
}
