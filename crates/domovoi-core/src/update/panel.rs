//! `update`: The panel beside a thread: terminals, files, diffs, previews.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::TogglePanel => {
            model.defer_artifact_history = false;
            let tab_gone = model.panel_tab_availability(model.panel.tab)
                == crate::client::TabAvailability::Absent;
            if tab_gone {
                model.panel.tab = crate::client::PanelTab::Files;
            }
            model.panel.open = !model.panel.open;
            // No side chat to show: the panel's first tab.
            if model.panel.tab == crate::client::PanelTab::Empty
                || model.panel.tab == crate::client::PanelTab::Diff
                || (model.panel.tab == crate::side_chat::PANEL_TAB && model.side_chat.is_none())
            {
                model.panel.tab = "files".into();
                model.panel.files_mode = if diff_is_known_empty(model) {
                    crate::client::FilesMode::AllFiles
                } else {
                    crate::client::FilesMode::Changes
                };
            }
            if model.panel.open {
                sync_workspace_changes(model)
                    .and(load_panel_tab(model))
                    .and(render())
            } else {
                sync_workspace_changes(model).and(render())
            }
        }
        Event::ShowPanel { tab }
            if tab == crate::side_chat::PANEL_TAB.as_str() && model.side_chat.is_none() =>
        {
            render()
        }
        Event::ShowPanel { tab } => {
            let (tab, mode) = panel_destination(&tab);
            if model.panel_tab_availability(tab.as_str().into())
                == crate::client::TabAvailability::Absent
            {
                return render();
            }
            let mode_changed = mode.is_some_and(|mode| model.panel.files_mode != mode);
            let reload = !model.panel.open || model.panel.tab.as_str() != tab || mode_changed;
            model.panel.open = true;
            model.panel.tab = tab.as_str().into();
            if let Some(mode) = mode {
                model.panel.files_mode = mode;
            }
            let watch = sync_workspace_changes(model);
            if reload {
                model.defer_artifact_history = false;
                watch.and(load_panel_tab(model)).and(render())
            } else {
                watch.and(render())
            }
        }
        Event::SelectFilesMode { mode } => {
            let effective =
                if mode == crate::client::FilesMode::Changes && diff_is_known_empty(model) {
                    crate::client::FilesMode::AllFiles
                } else {
                    mode
                };
            if model.panel.files_mode == effective && model.panel.tab.as_str() == "files" {
                return render();
            }
            model.panel.files_mode = effective;
            model.panel.tab = "files".into();
            sync_workspace_changes(model)
                .and(load_files_mode(model))
                .and(render())
        }
        Event::ClosePanel => {
            model.defer_artifact_history = false;
            if model.panel.open {
                model.panel.open = false;
                sync_workspace_changes(model).and(render())
            } else {
                Command::done()
            }
        }
        Event::SelectDiffSource { source } => {
            if model.panel.diff.source != source {
                model.panel.diff.clear_entries();
                model.panel.diff.source = source;
            }
            load_diff(model).and(render())
        }
        Event::RefreshDiff => refresh_diff(model).and(render()),
        Event::SetDiffFileExpanded { path, expanded } => {
            let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path) else {
                return Command::done();
            };
            if entry.expanded == expanded {
                return Command::done();
            }
            entry.expanded = expanded;
            if expanded && !entry.loaded && entry.request.is_none() {
                sync_diff_files(model).and(render())
            } else if expanded
                && entry
                    .file
                    .as_ref()
                    .is_some_and(|f| crate::diff::is_image_diff_candidate(f) && f.images.is_none())
            {
                start_diff_images(model, &path).and(render())
            } else {
                render()
            }
        }
        Event::SetAllDiffFilesExpanded { expanded } => {
            let filter_lower = model.panel.diff.filter.trim().to_ascii_lowercase();
            let mut changed = false;
            for entry in &mut model.panel.diff.entries {
                if expanded
                    && !filter_lower.is_empty()
                    && !entry.path.to_ascii_lowercase().contains(&filter_lower)
                    && !entry
                        .old_path
                        .as_deref()
                        .is_some_and(|old| old.to_ascii_lowercase().contains(&filter_lower))
                {
                    continue;
                }
                if entry.expanded != expanded {
                    entry.expanded = expanded;
                    changed = true;
                }
            }
            if !changed {
                return Command::done();
            }
            if expanded {
                sync_diff_files(model).and(render())
            } else {
                render()
            }
        }
        Event::ReloadDiffFile { path } => {
            let Some(entry) = model.panel.diff.entries.iter_mut().find(|e| e.path == path) else {
                return Command::done();
            };
            entry.expanded = true;
            entry.loaded = false;
            entry.loading = false;
            entry.error = None;
            entry.request = None;
            entry.file = None;
            entry.expanded_context = false;
            entry.expanding_context = false;
            start_diff_file_load(model, &path).and(render())
        }
        Event::ToggleDiffIgnoreWhitespace => {
            model.panel.diff.ignore_whitespace = !model.panel.diff.ignore_whitespace;
            refresh_diff(model).and(render())
        }
        Event::SetDiffFilter { query } => {
            if model.panel.diff.filter == query {
                return Command::done();
            }
            model.panel.diff.filter = query;
            render()
        }
        Event::ExpandDiffFileContext { path } => {
            expand_diff_file_context(model, &path).and(render())
        }
        Event::NewTerminal => new_terminal(model).and(render()),
        Event::TerminalSplitsLoaded { value } => {
            if let Some(splits) = value.and_then(|value| serde_json::from_str(&value).ok()) {
                model.panel.terminal_splits = splits;
            }
            render()
        }
        Event::SetTerminalSplit { mode } => {
            let (Some(thread), Some(environment)) =
                (model.selected_thread.clone(), model.active_env.clone())
            else {
                return Command::done();
            };
            let at = model
                .panel
                .terminal_splits
                .iter()
                .position(|split| split.thread == thread && split.environment == environment);
            if mode == "single" {
                let Some(at) = at else { return Command::done() };
                model.panel.terminal_splits.remove(at);
                let hidden = model
                    .panel
                    .terminals
                    .iter()
                    .find(|terminal| {
                        Some(terminal.id.as_str()) != model.panel.active_terminal.as_deref()
                    })
                    .map(|terminal| terminal.id.clone());
                let detach =
                    hidden.map_or_else(Command::done, |id| set_terminal_watch(model, &id, true));
                return detach.and(save_terminal_splits(model));
            }
            let stacked = match mode.as_str() {
                "stacked" => true,
                "sideBySide" => false,
                _ => return Command::done(),
            };
            if let Some(at) = at {
                model.panel.terminal_splits[at].stacked = stacked;
            } else {
                model.panel.terminal_splits.push(terminal::SplitPreference {
                    environment,
                    thread,
                    stacked,
                    percent: 50,
                });
            }
            if model.panel.terminals.len() < 2 {
                new_terminal(model).and(save_terminal_splits(model))
            } else {
                save_terminal_splits(model)
            }
        }
        Event::ResizeTerminalSplit { percent } => {
            let (Some(thread), Some(environment)) = (
                model.selected_thread.as_deref(),
                model.active_env.as_deref(),
            ) else {
                return Command::done();
            };
            let Some(split) = model
                .panel
                .terminal_splits
                .iter_mut()
                .find(|split| split.thread == thread && split.environment == environment)
            else {
                return Command::done();
            };
            let percent = percent.clamp(15, 85);
            if split.percent == percent {
                return Command::done();
            }
            split.percent = percent;
            save_terminal_splits(model)
        }
        Event::ReopenTerminal => {
            let (Some(thread), Some(id)) = (
                model.panel.terminal_owner.clone(),
                model.panel.active_terminal.as_deref(),
            ) else {
                return Command::done();
            };
            let Some(cwd) = model
                .panel
                .terminals
                .iter()
                .find(|session| session.id == id && !session.running())
                .map(|session| session.cwd.clone())
                .filter(|cwd| !cwd.is_empty())
            else {
                return Command::done();
            };
            if model.panel.terminal_details_available {
                let new_id = format!("term-{}", uuid());
                let preference = terminal_preference_key(model, &thread, &new_id);
                let request = requests::terminal_reopen(&thread.into(), id, &new_id);
                model.panel.interactive_terminals.insert(preference);
                model.panel.focus_terminal = Some(new_id);
                return call(model, request, Route::Command("Open fresh shell".into()));
            }
            new_terminal_in(model, &thread, &cwd).and(render())
        }
        Event::RenameTerminal { label } => {
            if !model.panel.terminal_details_available {
                return Command::done();
            }
            let (Some(thread), Some(id)) = (
                model.panel.terminal_owner.clone(),
                model.panel.active_terminal.clone(),
            ) else {
                return Command::done();
            };
            call(
                model,
                requests::terminal_rename(&thread.into(), &id, &label),
                Route::Command("Rename terminal".into()),
            )
        }
        Event::OpenTerminalOnEnvironment {
            environment_id,
            thread_id,
            terminal_id,
        } => {
            if !model
                .environments
                .iter()
                .any(|environment| environment.id == environment_id)
            {
                return Command::done();
            }
            if model.active_env.as_ref() == Some(&environment_id)
                && model.connection == Connection::Connected
            {
                if model.panel.terminal_details.iter().any(|terminal| {
                    terminal.thread_id == thread_id && terminal.terminal_id == terminal_id
                }) {
                    return update(
                        Event::OpenTerminalAttention {
                            thread_id,
                            terminal_id,
                        },
                        model,
                    );
                }
                model.pending_terminal_target = Some((environment_id, thread_id, terminal_id));
                return Command::done();
            }
            let select = crate::environments::select(model, environment_id.clone(), None);
            model.pending_terminal_target = Some((environment_id, thread_id, terminal_id));
            select
        }
        Event::OpenTerminalAttention {
            thread_id,
            terminal_id,
        } => {
            let Some(detail) = model.panel.terminal_details.iter().find(|terminal| {
                terminal.thread_id == thread_id && terminal.terminal_id == terminal_id
            }) else {
                return Command::done();
            };
            if let Some(agent) = &detail.agent {
                model
                    .panel
                    .terminal_seen
                    .insert(detail.instance_id.clone(), agent.revision);
            }
            let key = terminal_preference_key(model, &thread_id, &terminal_id);
            model.panel.interactive_terminals.remove(&key);
            let selected = select_thread(model, thread_id.clone());
            model.panel.open = true;
            model.panel.tab = "terminal".into();
            model.panel.focus_terminal = Some(terminal_id.clone());
            if let Some(session) = model
                .panel
                .terminals
                .iter_mut()
                .find(|session| session.id == terminal_id)
            {
                model.panel.active_terminal = Some(terminal_id.clone());
                model.panel.focus_terminal = None;
                if !session.watching {
                    return selected.and(update(Event::SetTerminalWatch { watching: true }, model));
                }
            }
            selected.and(render())
        }
        Event::SetTerminalWatch { watching } => {
            let Some(id) = model.panel.active_terminal.clone() else {
                return Command::done();
            };
            set_terminal_watch(model, &id, watching)
        }
        Event::SelectTerminal { terminal_id } => {
            model.panel.active_terminal = Some(terminal_id);
            render()
        }
        Event::CloseTerminal { terminal_id } => {
            let Some(thread) = model.panel.terminal_owner.clone() else {
                return Command::done();
            };
            let route = Route::Terminal {
                thread_id: thread.as_str().into(),
                terminal_id: terminal_id.clone(),
            };
            let key = terminal_preference_key(model, &thread, &terminal_id);
            model.panel.interactive_terminals.remove(&key);
            let u = unsubscribe(model, &route);
            model.panel.terminals.retain(|t| t.id != terminal_id);
            if model.panel.active_terminal.as_deref() == Some(terminal_id.as_str()) {
                model.panel.active_terminal = model.panel.terminals.last().map(|t| t.id.clone());
            }
            u.and(call(
                model,
                requests::terminal_close(&thread.into(), &terminal_id),
                Route::Command("Close terminal".into()),
            ))
            .and(render())
        }
        Event::TerminalScroll { lines } => {
            let Some(id) = model.panel.active_terminal.clone() else {
                return Command::done();
            };
            let Some(t) = model.panel.terminals.iter_mut().find(|t| t.id == id) else {
                return Command::done();
            };
            t.scroll(lines);
            render()
        }
        Event::TerminalKey {
            key,
            text,
            ctrl,
            alt,
        } => {
            let (Some(thread), Some(id)) = (
                model.panel.terminal_owner.clone(),
                model.panel.active_terminal.clone(),
            ) else {
                return Command::done();
            };
            if model.panel.terminals.iter().any(|terminal| {
                terminal.id == id
                    && (terminal.watching || terminal.reattaching || !terminal.running())
            }) {
                return Command::done();
            }
            // Typing shows the live screen, where it lands.
            if let Some(t) = model.panel.terminals.iter_mut().find(|t| t.id == id) {
                t.scroll_to_bottom();
            }
            let app_cursor = model
                .panel
                .terminals
                .iter()
                .find(|t| t.id == id)
                .is_some_and(|t| t.screen().application_cursor());
            let bytes = terminal::key_bytes(&key, &text, ctrl, alt, app_cursor);
            if bytes.is_empty() {
                return Command::done();
            }
            let data = String::from_utf8_lossy(&bytes).into_owned();
            call(
                model,
                requests::terminal_write(&thread.into(), &id, &data),
                Route::Command("Terminal".into()),
            )
        }
        Event::ClearTerminal => {
            let (Some(thread), Some(id)) = (
                model.panel.terminal_owner.clone(),
                model.panel.active_terminal.clone(),
            ) else {
                return Command::done();
            };
            if model.panel.terminals.iter().any(|terminal| {
                terminal.id == id
                    && (terminal.watching || terminal.reattaching || !terminal.running())
            }) {
                return Command::done();
            }
            let thread = ThreadId::from(thread);
            let clear = call(
                model,
                requests::terminal_clear(&thread, &id),
                Route::Command("Clear terminal".into()),
            );
            // Ctrl-L: the shell draws its prompt again on the empty screen.
            let redraw = call(
                model,
                requests::terminal_write(&thread, &id, "\u{c}"),
                Route::Command("Terminal".into()),
            );
            clear.and(redraw)
        }
        Event::TerminalPaste { text } => {
            let (Some(thread), Some(id)) = (
                model.panel.terminal_owner.clone(),
                model.panel.active_terminal.clone(),
            ) else {
                return Command::done();
            };
            if model.panel.terminals.iter().any(|terminal| {
                terminal.id == id
                    && (terminal.watching || terminal.reattaching || !terminal.running())
            }) {
                return Command::done();
            }
            if let Some(t) = model.panel.terminals.iter_mut().find(|t| t.id == id) {
                t.scroll_to_bottom();
            }
            let bracketed = model
                .panel
                .terminals
                .iter()
                .find(|t| t.id == id)
                .is_some_and(|t| t.screen().bracketed_paste());
            let data = if bracketed {
                format!("\x1b[200~{text}\x1b[201~")
            } else {
                text
            };
            call(
                model,
                requests::terminal_write(&thread.into(), &id, &data),
                Route::Command("Terminal".into()),
            )
        }
        Event::TerminalResize { rows, cols } => {
            let Some(id) = model.panel.active_terminal.clone() else {
                return Command::done();
            };
            resize_terminal_pane(model, &id, rows, cols)
        }
        Event::TerminalPaneResize {
            terminal_id,
            rows,
            cols,
        } => resize_terminal_pane(model, &terminal_id, rows, cols),
        Event::OpenHostTerminals => crate::host_terminals::opened(model),
        Event::CloseHostTerminals => crate::host_terminals::closed(model),
        Event::WorkspaceSelect { terminal_id } => {
            crate::host_terminals::select(model, &terminal_id)
        }
        Event::WorkspaceTakeControl { terminal_id } => {
            crate::host_terminals::take_control(model, &terminal_id)
        }
        Event::WorkspaceWatch { terminal_id } => crate::host_terminals::watch(model, &terminal_id),
        Event::WorkspaceDetach { terminal_id } => {
            crate::host_terminals::detach(model, &terminal_id)
        }
        Event::WorkspaceNewTerminal => crate::host_terminals::new_terminal(model),
        Event::WorkspaceDraft { name, cwd } => {
            model.workspace.name = name;
            model.workspace.cwd = cwd;
            render()
        }
        Event::WorkspaceStop { terminal_id } => crate::host_terminals::stop(model, &terminal_id),
        Event::WorkspaceRemove { terminal_id } => {
            crate::host_terminals::remove(model, &terminal_id)
        }
        Event::WorkspaceReopenFresh { terminal_id } => {
            crate::host_terminals::reopen_fresh(model, &terminal_id)
        }
        Event::WorkspaceRename { terminal_id, label } => {
            crate::host_terminals::rename(model, &terminal_id, &label)
        }
        Event::WorkspaceOpenThreadTerminal {
            thread_id,
            terminal_id,
        } => crate::host_terminals::open_thread_terminal(model, &thread_id, &terminal_id),
        Event::WorkspaceKey {
            key,
            text,
            ctrl,
            alt,
        } => crate::host_terminals::key(model, &key, &text, ctrl, alt),
        Event::WorkspacePaste { text } => crate::host_terminals::paste(model, &text),
        Event::WorkspaceScroll { lines } => crate::host_terminals::scroll(model, lines),
        Event::WorkspaceResize {
            terminal_id,
            rows,
            cols,
        } => crate::host_terminals::resize(model, &terminal_id, rows, cols),
        Event::ToggleDirectory { path } => {
            if model.panel.files.expanded.remove(&path) {
                return render();
            }
            model.panel.files.expanded.insert(path.clone());
            if model.panel.files.children.contains_key(&path) {
                return render();
            }
            list_dir(model, &path).and(render())
        }
        Event::OpenArtifactFile { thread_id, path } => {
            if model.selected_thread.as_deref() != Some(thread_id.as_str()) {
                return Command::done();
            }
            let Some(root) = model.active_cwd() else {
                return Command::done();
            };
            let Some(path) = crate::artifacts::workspace_html_path(&root, &path) else {
                return Command::done();
            };
            let request = uuid();
            let connected = model.connection == Connection::Connected;
            model.panel.files.artifact_preview = Some(crate::model::ArtifactRead {
                request: request.clone(),
                thread: thread_id,
                root: root.clone(),
                preview: crate::model::Preview {
                    path: path.clone(),
                    loading: connected,
                    error: (!connected)
                        .then(|| "Connect to the server to preview this file.".into()),
                    ..Default::default()
                },
            });
            if connected {
                call(
                    model,
                    requests::projects_read_file(&root, &path),
                    Route::ReadArtifactFile(request),
                )
                .and(render())
            } else {
                render()
            }
        }
        Event::CloseArtifactFile => {
            model.panel.files.artifact_preview = None;
            render()
        }
        Event::OpenArtifact {
            thread_id,
            artifact_id,
            version,
            dark,
        } => {
            if model.selected_thread.as_deref() != Some(thread_id.as_str()) {
                return Command::done();
            }
            model.panel.open = true;
            model.panel.tab = "artifacts".into();
            model.panel.files.artifact_preview = None;
            if model.panel.artifacts.mode.is_empty() || artifact_id.starts_with("plan-diagram:") {
                model.panel.artifacts.mode = "preview".into();
            }
            model.panel.artifacts.thread_id = Some(thread_id);
            if model.panel.artifacts.active_id.as_deref() != Some(&artifact_id)
                || model.panel.artifacts.active_version != version
            {
                model.panel.artifacts.gallery.clear_detail();
                model.panel.artifacts.file_read = None;
            }
            model.panel.artifacts.gallery.active_summary = model
                .panel
                .artifacts
                .gallery
                .summary_for(&artifact_id)
                .cloned();
            model.panel.artifacts.active_id = Some(artifact_id);
            model.panel.artifacts.active_version = version;
            model.panel.artifacts.dark = dark;
            refresh_gallery_version(model)
                .and(load_active_artifact(model))
                .and(render())
        }
        Event::OpenArtifactWorkspacePath {
            thread_id,
            path,
            dark,
        } => {
            if model.selected_thread.as_deref() != Some(thread_id.as_str()) {
                return Command::done();
            }
            let Some(root) = model.active_cwd() else {
                return Command::done();
            };
            let Some(rel) = crate::artifacts::workspace_artifact_path(&root, &path) else {
                return Command::done();
            };
            let collected = crate::present::collect_artifacts_for_model(model);
            let artifact_id = collected
                .iter()
                .find(|a| a.path.as_deref() == Some(rel.as_str()))
                .map(|a| a.id.clone())
                .unwrap_or_else(|| format!("file:{rel}"));
            update(
                Event::OpenArtifact {
                    thread_id,
                    artifact_id,
                    version: None,
                    dark,
                },
                model,
            )
        }
        Event::SelectArtifactVersion { version, dark } => {
            if model.panel.artifacts.active_version != Some(version) {
                model.panel.artifacts.gallery.cancel_version_request();
                model.panel.artifacts.file_read = None;
            }
            model.panel.artifacts.active_version = Some(version);
            model.panel.artifacts.dark = dark;
            refresh_gallery_version(model)
                .and(load_active_artifact(model))
                .and(render())
        }
        Event::SetArtifactViewMode { mode } => {
            model.panel.artifacts.mode = if mode == "code" { "code" } else { "preview" }.into();
            if model.panel.artifacts.mode == "preview"
                && model
                    .panel
                    .artifacts
                    .preview_url
                    .as_ref()
                    .and_then(|preview| preview.expires_at)
                    .is_some_and(|at| at <= model.now_ms)
            {
                return load_active_artifact(model).and(render());
            }
            render()
        }
        Event::CloseArtifact => {
            model.panel.artifacts.gallery.active_summary = None;
            model.panel.artifacts.gallery.clear_detail();
            model.panel.artifacts.active_id = None;
            model.panel.artifacts.active_version = None;
            model.panel.artifacts.file_read = None;
            model.panel.artifacts.preview_url = None;
            render()
        }
        Event::RefreshArtifactPreview { dark } => {
            model.panel.artifacts.dark = dark;
            model.panel.artifacts.preview_url = None;
            if model
                .panel
                .artifacts
                .file_read
                .as_ref()
                .is_some_and(|read| read.preview.error.is_some())
            {
                model.panel.artifacts.file_read = None;
            }
            refresh_gallery_version(model)
                .and(load_active_artifact(model))
                .and(render())
        }
        Event::AskAboutArtifact {
            artifact_id,
            prompt,
        } => {
            let collected = crate::present::collect_artifacts_for_model(model);
            let title = collected
                .iter()
                .find(|a| a.id == artifact_id)
                .map(|a| a.title.as_str())
                .unwrap_or("artifact");
            let text = if prompt.trim().is_empty() {
                format!("Update artifact \"{title}\": ")
            } else {
                format!("Regarding artifact \"{title}\": {}", prompt.trim())
            };
            let key = model.draft_key();
            let cur = model.composer.drafts.get(&key).cloned().unwrap_or_default();
            let next = if cur.trim().is_empty() {
                text
            } else {
                format!("{}\n\n{text}", cur.trim_end())
            };
            replace_draft(model, next);
            render()
        }
        Event::SaveFile { path, text, base } => {
            let cwd = model.panel.files.root.clone();
            if cwd.is_empty() || path.is_empty() {
                return Command::done();
            }
            model.panel.files.save_conflict = None;
            model
                .panel
                .files
                .invalidate_preview_cache(&cwd, Some(&path));
            call(
                model,
                requests::projects_write_file(&cwd, &path, &text, base.as_deref()),
                Route::SaveFile { cwd, path },
            )
            .and(render())
        }
        // Opening a file, also the one shown, leaves a refused save behind.
        Event::OpenFile { path } => {
            model.panel.files.save_conflict = None;
            open_file(model, path)
        }
        Event::FetchLfsObject { path } => {
            let cwd = model.panel.files.root.clone();
            let Some(preview) = model
                .panel
                .files
                .preview
                .as_mut()
                .filter(|p| p.path == path && p.lfs.is_some() && !p.fetching)
            else {
                return Command::done();
            };
            preview.fetching = true;
            preview.fetch_error = None;
            let request = preview.request.clone();
            call(
                model,
                requests::projects_fetch_lfs_object(&cwd, &path),
                Route::FetchLfs { path, request },
            )
            .and(render())
        }
        Event::SetFileQuery { query } => {
            model.panel.files.query = query.clone();
            model.panel.files.revision += 1;
            if query.trim().is_empty() {
                model.panel.files.results.clear();
                return render();
            }
            let rev = model.panel.files.revision;
            let cwd = model.panel.files.root.clone();
            call(
                model,
                requests::projects_search_entries(&cwd, &query, 50),
                Route::FileSearch { cwd, rev },
            )
            .and(render())
        }
        Event::RefreshFiles => refresh_files(model).and(render()),
        Event::CollapseAllDirectories => {
            if model.panel.files.expanded.is_empty() {
                return Command::done();
            }
            model.panel.files.expanded.clear();
            render()
        }
        Event::SetShowIgnoredFiles { show } => {
            if model.panel.files.hide_ignored != show {
                return Command::done();
            }
            model.panel.files.hide_ignored = !show;
            render()
        }
        Event::CreateWorktree { base, branch } => {
            let cwd = model.panel.git.cwd.clone();
            if cwd.is_empty() || base.trim().is_empty() {
                return Command::done();
            }
            let branch = branch.trim().to_owned();
            let request = requests::vcs_create_worktree(
                &cwd,
                base.trim(),
                (!branch.is_empty()).then_some(branch.as_str()),
            );
            call(model, request, Route::Command("Create worktree".into()))
        }
        Event::RemoveWorktree { path, force } => {
            let cwd = model.panel.git.cwd.clone();
            if cwd.is_empty() || path == cwd {
                model.toast("error", "This thread works in that worktree.");
                return render();
            }
            call(
                model,
                requests::vcs_remove_worktree(&cwd, &path, force),
                Route::Command("Remove worktree".into()),
            )
        }
        Event::RunScript { id } => {
            let project = model
                .selected_thread
                .as_deref()
                .and_then(|t| model.thread_shell(t))
                .map(|t| t.project_id.as_str().to_owned())
                .or_else(|| model.selected_project.clone());
            let Some(script) = project
                .and_then(|p| model.project(&p))
                .and_then(|p| p.scripts.iter().find(|s| s.id == id))
                .cloned()
            else {
                return Command::done();
            };
            let opened = new_terminal(model);
            if let Some(session) = model
                .panel
                .active_terminal
                .clone()
                .and_then(|active| model.panel.terminals.iter_mut().find(|t| t.id == active))
            {
                session.label = script.name.clone();
                session.pending_input = Some(format!("{}\r", script.command));
            }
            model.panel.open = true;
            model.panel.tab = "terminal".into();
            opened.and(render())
        }
        Event::RefreshGit => {
            let cwd = model.panel.git.cwd.clone();
            if cwd.is_empty() {
                return Command::done();
            }
            let a = call(
                model,
                requests::vcs_refresh_status(&cwd),
                Route::Command("Refresh".into()),
            );
            let b = call(model, requests::vcs_list_refs(&cwd), Route::ListRefs(cwd.clone()));
            let d = call(
                model,
                requests::vcs_list_worktrees(&cwd),
                Route::ListWorktrees(cwd),
            );
            let c = refresh_git_file_diffs(model);
            Command::all([a, b, d, c])
        }
        Event::SetGitFileExpanded { path, expanded } => {
            let listed = model
                .panel
                .git
                .local
                .as_ref()
                .is_some_and(|local| local.working_tree.files.iter().any(|f| f.path == path));
            if !listed {
                return Command::done();
            }
            let state = model.panel.git.file_diffs.entry(path).or_default();
            let needs_load =
                expanded && state.request.is_none() && state.at != Some(state.wanted);
            if state.expanded == expanded && !needs_load {
                return Command::done();
            }
            state.expanded = expanded;
            sync_git_file_diffs(model).and(render())
        }
        Event::ReloadGitFileDiff { path } => {
            let Some(state) = model.panel.git.file_diffs.get_mut(&path) else {
                return Command::done();
            };
            state.wanted += 1;
            sync_git_file_diffs(model).and(render())
        }
        event @ (Event::GitAction { .. }
        | Event::SetCommitSubject { .. }
        | Event::SetCommitDescription { .. }
        | Event::GenerateCommitMessage
        | Event::ConfirmCommitGeneration { .. }) => crate::commit_draft::update(model, event),
        Event::GitPull => {
            let cwd = model.panel.git.cwd.clone();
            model.panel.git.busy = true;
            call(
                model,
                requests::vcs_pull(&cwd),
                Route::Command("Pull".into()),
            )
            .and(render())
        }
        Event::SwitchBranch { name } => {
            let cwd = model.panel.git.cwd.clone();
            call(
                model,
                requests::vcs_switch_ref(&cwd, &name),
                Route::Command("Switch branch".into()),
            )
        }
        Event::CreateBranch { name } => {
            let cwd = model.panel.git.cwd.clone();
            call(
                model,
                requests::vcs_create_ref(&cwd, name.trim()),
                Route::Command("Create branch".into()),
            )
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

fn save_terminal_splits(model: &Model) -> Cmd {
    crate::environments::store(crate::store::StoreOperation::Save {
        key: terminal::SPLIT_KEY.into(),
        value: serde_json::to_string(&model.panel.terminal_splits)
            .expect("terminal split preferences serialize"),
    })
    .and(render())
}

fn resize_terminal_pane(model: &mut Model, id: &str, rows: u32, cols: u32) -> Cmd {
    let Some(thread) = model.panel.terminal_owner.clone() else {
        return Command::done();
    };
    let (rows, cols) = (rows.clamp(1, 500) as u16, cols.clamp(1, 1000) as u16);
    let Some(session) = model
        .panel
        .terminals
        .iter_mut()
        .find(|session| session.id == id)
    else {
        return Command::done();
    };
    if session.watching || !session.running() || session.requested_size == Some((rows, cols)) {
        return Command::done();
    }
    session.requested_size = Some((rows, cols));
    let resizing = model.rpc_routes().iter().any(|route| matches!(route,
        Route::TerminalResize { thread_id, terminal_id, .. } if thread_id.as_str() == thread && terminal_id == id));
    if resizing {
        return Command::done();
    }
    send_terminal_size(model, thread, id, rows, cols)
}
