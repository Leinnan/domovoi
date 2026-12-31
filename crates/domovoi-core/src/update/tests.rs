use super::*;

#[test]
fn mention_queries() {
    assert_eq!(mention_query("look at @src/ma").as_deref(), Some("src/ma"));
    assert_eq!(mention_query("@").as_deref(), Some(""));
    assert_eq!(mention_query("mail me@example.com"), None);
    assert_eq!(mention_query("@done with it"), None);
}

#[test]
fn old_diff_action_opens_the_files_view_on_changes() {
    let mut model = Model::default();
    let _ = update(Event::ShowPanel { tab: "diff".into() }, &mut model);
    assert!(model.panel.open);
    assert_eq!(model.panel.tab.as_str(), "files");
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::Changes);
}

#[test]
fn files_and_changes_are_one_tab_with_two_views() {
    let mut model = Model::default();
    let _ = update(Event::ShowPanel { tab: "diff".into() }, &mut model);
    let _ = update(
        Event::SelectFilesMode {
            mode: crate::client::FilesMode::AllFiles,
        },
        &mut model,
    );
    assert_eq!(model.panel.tab.as_str(), "files");
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::AllFiles);

    let _ = update(
        Event::SelectFilesMode {
            mode: crate::client::FilesMode::Changes,
        },
        &mut model,
    );
    assert_eq!(model.panel.tab.as_str(), "files");
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::Changes);
}

#[test]
fn an_empty_gallery_gives_way_to_the_workspace() {
    let mut model = Model::default();
    model.selected_thread = Some("t-1".into());
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.panel.files_mode = crate::client::FilesMode::AllFiles;
    model.panel.artifacts.presence.thread_id = Some("t-1".into());
    model.panel.artifacts.presence.generation = 3;
    model.panel.artifacts.presence.loading = true;

    assert!(crate::gallery::presence_arrived(
        &mut model, "t-1", 3, false
    ));
    assert_eq!(model.panel.tab.as_str(), "files");
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::Changes);
}

#[test]
fn a_specific_artifact_keeps_the_gallery_open_when_absence_arrives() {
    let mut model = Model::default();
    model.selected_thread = Some("t-1".into());
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.panel.artifacts.active_id = Some("art-1".into());
    model.panel.artifacts.presence.thread_id = Some("t-1".into());
    model.panel.artifacts.presence.generation = 4;
    model.panel.artifacts.presence.loading = true;

    assert!(crate::gallery::presence_arrived(
        &mut model, "t-1", 4, false
    ));
    assert_eq!(model.panel.tab.as_str(), "artifacts");
}

#[test]
fn mobile_thread_switch_closes_panel() {
    let mut model = Model::default();
    model.surface = "mobile".into();
    model.selected_thread = Some("t-1".into());
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.panel.artifacts.active_id = Some("art-1".into());

    let _ = update(
        Event::SelectThread {
            thread_id: "t-2".into(),
        },
        &mut model,
    );

    assert!(
        !model.panel.open,
        "mobile thread switch must close transient panel"
    );
    assert!(
        model.panel.artifacts.active_id.is_none(),
        "active artifact must be cleared on thread switch"
    );
}

#[test]
fn desktop_thread_switch_keeps_panel_open() {
    let mut model = Model::default();
    model.surface = "desktop".into();
    model.selected_thread = Some("t-1".into());
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.panel.artifacts.active_id = Some("art-1".into());

    let _ = update(
        Event::SelectThread {
            thread_id: "t-2".into(),
        },
        &mut model,
    );

    assert!(
        model.panel.open,
        "desktop side panel stays open across thread switches"
    );
    assert!(model.panel.artifacts.active_id.is_none());
}

#[test]
fn close_panel_is_idempotent() {
    let mut model = Model::default();
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.defer_artifact_history = true;

    let _ = update(Event::ClosePanel, &mut model);
    assert!(!model.panel.open);
    assert!(!model.defer_artifact_history);

    let _ = update(Event::ClosePanel, &mut model);
    assert!(!model.panel.open);
}

#[test]
fn empty_diff_switches_files_mode_to_all_files() {
    let mut model = Model::default();
    model.panel.open = true;
    model.panel.tab = "files".into();
    model.panel.files_mode = crate::client::FilesMode::Changes;
    model.panel.diff.source = "working".into();
    model.panel.diff.loading = true;

    let route = Route::Diff {
        source: "working".into(),
        of: diff_owner(&model, "working"),
        generation: model.panel.diff.generation,
    };
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route,
            ok: true,
            value: serde_json::json!({ "sources": [{ "diff": "", "truncated": false }] }),
        },
    );

    assert!(model.panel.diff.loaded);
    assert!(!model.panel.diff.loading);
    assert!(diff_is_known_empty(&model));
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::AllFiles);
}

#[test]
fn cannot_select_changes_when_diff_is_loaded_empty() {
    let mut model = Model::default();
    model.panel.open = true;
    model.panel.tab = "files".into();
    model.panel.files_mode = crate::client::FilesMode::AllFiles;
    model.panel.diff.loaded = true;
    model.panel.diff.loading = false;
    model.panel.diff.error = None;
    model.panel.diff.set_patch("");

    let _ = update(
        Event::SelectFilesMode {
            mode: crate::client::FilesMode::Changes,
        },
        &mut model,
    );

    assert_eq!(model.panel.files_mode, crate::client::FilesMode::AllFiles);
}

#[test]
fn diff_error_keeps_changes_selectable() {
    let mut model = Model::default();
    model.panel.open = true;
    model.panel.tab = "files".into();
    model.panel.files_mode = crate::client::FilesMode::AllFiles;
    model.panel.diff.source = "working".into();
    model.panel.diff.loading = true;

    let route = Route::Diff {
        source: "working".into(),
        of: diff_owner(&model, "working"),
        generation: model.panel.diff.generation,
    };
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route,
            ok: false,
            value: serde_json::json!({ "message": "boom" }),
        },
    );

    assert!(!model.panel.diff.loaded);
    assert!(!diff_is_known_empty(&model));

    let _ = update(
        Event::SelectFilesMode {
            mode: crate::client::FilesMode::Changes,
        },
        &mut model,
    );
    assert_eq!(model.panel.files_mode, crate::client::FilesMode::Changes);
}

#[test]
fn metadata_first_diff_starts_collapsed_and_caches_per_file() {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.panel.open = true;
    model.panel.tab = "files".into();
    model.panel.files_mode = crate::client::FilesMode::Changes;
    model.panel.git.cwd = "/repo".into();
    model.panel.files.root = "/repo".into();
    model.panel.diff.source = "working".into();
    model.selected_project = Some("p1".into());
    model.projects.push(
        serde_json::from_value(serde_json::json!({
            "id": "p1",
            "title": "Repo",
            "workspaceRoot": "/repo",
            "scripts": [],
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }))
        .unwrap(),
    );

    let _ = load_diff(&mut model);
    let generation = model.panel.diff.generation;
    let owner = diff_owner(&model, "working");
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::Diff {
                source: "working".into(),
                of: owner.clone(),
                generation,
            },
            ok: true,
            value: serde_json::json!({
                "cwd": "/repo",
                "generatedAt": "2026-01-01T00:00:00Z",
                "sources": [{
                    "id": "working",
                    "kind": "working-tree",
                    "title": "Uncommitted changes",
                    "diff": "",
                    "diffHash": "h1",
                    "truncated": false,
                    "patchesDeferred": true,
                    "baseRef": "HEAD",
                    "headRef": null,
                    "files": [
                        { "path": "a.rs", "previousPath": null, "additions": 3, "deletions": 1 },
                        { "path": "b.rs", "previousPath": null, "additions": 2, "deletions": 0 }
                    ]
                }]
            }),
        },
    );
    assert_eq!(model.panel.diff.entries.len(), 2);
    assert!(
        model
            .panel
            .diff
            .entries
            .iter()
            .all(|e| !e.expanded && !e.loaded && e.file.is_none())
    );

    // Expanding a.rs triggers a single-file lazy request.
    let _ = update(
        Event::SetDiffFileExpanded {
            path: "a.rs".into(),
            expanded: true,
        },
        &mut model,
    );
    let req = model.panel.diff.entries[0]
        .request
        .clone()
        .expect("lazy request started");
    assert!(model.panel.diff.entries[0].loading);
    assert!(!model.panel.diff.entries[1].loading);

    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,1 +1,1 @@\n-old\n+new\n";
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::DiffFile {
                source: "working".into(),
                of: owner,
                path: "a.rs".into(),
                request: req,
            },
            ok: true,
            value: serde_json::json!({
                "cwd": "/repo",
                "generatedAt": "2026-01-01T00:00:00Z",
                "sources": [{
                    "id": "working",
                    "kind": "working-tree",
                    "title": "Uncommitted changes",
                    "baseRef": "HEAD",
                    "headRef": null,
                    "diff": patch,
                    "diffHash": "h2",
                    "truncated": false
                }]
            }),
        },
    );
    assert!(model.panel.diff.entries[0].loaded);
    assert!(model.panel.diff.entries[0].file.is_some());

    // Collapsing then re-expanding reuses the loaded diff without a new RPC.
    let _ = update(
        Event::SetDiffFileExpanded {
            path: "a.rs".into(),
            expanded: false,
        },
        &mut model,
    );
    let _ = update(
        Event::SetDiffFileExpanded {
            path: "a.rs".into(),
            expanded: true,
        },
        &mut model,
    );
    assert!(model.panel.diff.entries[0].request.is_none());
    assert!(model.panel.diff.entries[0].file.is_some());
}

#[test]
fn stale_cwd_replies_are_dropped_and_caches_work() {
    let mut model = Model::default();
    model.panel.files.root = "/repo-b".into();
    model.panel.files.revision = 1;
    model.panel.files.preview = Some(crate::model::Preview {
        path: "main.rs".into(),
        request: "req-b".into(),
        loading: true,
        ..Default::default()
    });

    // Stale ListEntries from /repo-a is ignored.
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::ListEntries {
                cwd: "/repo-a".into(),
                dir: String::new(),
            },
            ok: true,
            value: serde_json::json!({
                "entries": [{ "path": "stale.rs", "kind": "file" }],
                "truncated": false
            }),
        },
    );
    assert!(model.panel.files.children.is_empty());

    // Stale FileSearch from /repo-a is ignored.
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::FileSearch {
                cwd: "/repo-a".into(),
                rev: 1,
            },
            ok: true,
            value: serde_json::json!({
                "entries": [{ "path": "stale.rs", "kind": "file" }],
                "truncated": false
            }),
        },
    );
    assert!(model.panel.files.results.is_empty());

    // Preview LRU cache hits and invalidates cleanly.
    let preview = crate::model::Preview {
        path: "lib.rs".into(),
        text: "fn f() {}\n".into(),
        version: 7,
        ..Default::default()
    };
    model.panel.files.cache_preview("/repo-b", preview);
    assert_eq!(
        model
            .panel
            .files
            .take_cached_preview("/repo-b", "lib.rs")
            .map(|p| p.version),
        Some(7)
    );
    model
        .panel
        .files
        .invalidate_preview_cache("/repo-b", Some("lib.rs"));
    assert!(
        model
            .panel
            .files
            .take_cached_preview("/repo-b", "lib.rs")
            .is_none()
    );

    // Entries sort once on arrival: directories first, case-insensitive path.
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::ListEntries {
                cwd: "/repo-b".into(),
                dir: String::new(),
            },
            ok: true,
            value: serde_json::json!({
                "entries": [
                    { "path": "z.rs", "kind": "file" },
                    { "path": "src", "kind": "directory" },
                    { "path": "A.rs", "kind": "file" }
                ],
                "truncated": false
            }),
        },
    );
    let paths: Vec<&str> = model.panel.files.children[""]
        .iter()
        .map(|e| e.path.as_str())
        .collect();
    assert_eq!(paths, vec!["src", "A.rs", "z.rs"]);
}

#[test]
fn panel_patch_isolates_terminal_and_files_tree_updates() {
    use crate::view::{FilePreviewView, PanelPatch, PanelView};

    let old = PanelView::default();
    let mut next_term = old.clone();
    next_term.terminal.can_rename = true;
    let patch = PanelPatch::between(Some(&old), &next_term).expect("terminal patch");
    assert!(patch.terminal.is_some());
    assert!(patch.chrome.is_none());
    assert!(patch.diff.is_none());
    assert!(patch.files.is_none());
    assert!(patch.git.is_none());
    assert!(patch.artifacts.is_none());

    let mut applied = old.clone();
    patch.apply(&mut applied);
    assert_eq!(applied, next_term);

    let mut with_preview = old.clone();
    with_preview.files.preview = Some(FilePreviewView {
        path: "big.rs".into(),
        text: "let x = 1;".repeat(50),
        version: 1,
        ..Default::default()
    });
    let mut tree_changed = with_preview.clone();
    tree_changed.files.refreshing = true;
    let tree_patch = PanelPatch::between(Some(&with_preview), &tree_changed).expect("files patch");
    let fp = tree_patch.files.expect("files sub-patch");
    assert!(fp.tree.is_some());
    assert!(fp.preview.is_none(), "tree change must not resend preview");
    let mut tree_applied = with_preview;
    PanelPatch {
        files: Some(fp),
        ..Default::default()
    }
    .apply(&mut tree_applied);
    assert_eq!(tree_applied, tree_changed);
}

#[test]
fn same_device_checks_remote_and_loopback() {
    let mut model = Model::default();
    model.environments.push(crate::model::Environment {
        id: "local-1".into(),
        label: "This Mac".into(),
        url: "http://127.0.0.1:3773".into(),
        ..Default::default()
    });
    model.active_env = Some("local-1".into());
    assert!(crate::environments::is_same_device(&model));
    model.environments[0].url = "https://example.com:3773".into();
    assert!(!crate::environments::is_same_device(&model));
}

#[test]
fn a_failed_file_diff_waits_for_retry() {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.panel.diff.source = "working".into();
    model.panel.diff.entries = vec![crate::model::DiffFileState {
        path: "a.rs".into(),
        ..Default::default()
    }];
    let _ = update(
        Event::SetDiffFileExpanded {
            path: "a.rs".into(),
            expanded: true,
        },
        &mut model,
    );
    let request = model.panel.diff.entries[0].request.clone().expect("asked");
    let route = Route::DiffFile {
        source: "working".into(),
        of: diff_owner(&model, "working"),
        path: "a.rs".into(),
        request,
    };
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route,
            ok: false,
            value: serde_json::json!({ "message": "boom" }),
        },
    );
    assert_eq!(model.panel.diff.entries[0].request, None, "not asked again");
    assert!(model.panel.diff.entries[0].error.is_some());

    let _ = update(
        Event::ReloadDiffFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    assert!(model.panel.diff.entries[0].request.is_some());
    assert_eq!(model.panel.diff.entries[0].error, None);
}

fn read_reply(model: &mut Model, contents: &str) {
    let preview = model.panel.files.preview.as_ref().expect("a preview");
    let route = Route::ReadFile {
        cwd: "/repo".into(),
        path: preview.path.clone(),
        request: preview.request.clone(),
    };
    let _ = crate::replies::handle(
        model,
        crate::rpc::Reply::Exit {
            route,
            ok: true,
            value: serde_json::json!({
                "relativePath": "a.rs",
                "contents": contents,
                "byteLength": contents.len(),
                "truncated": false,
            }),
        },
    );
}

#[test]
fn a_cached_preview_is_read_again() {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.panel.files.root = "/repo".into();

    let _ = update(
        Event::OpenFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    read_reply(&mut model, "one\n");
    let first = model.panel.files.preview.as_ref().unwrap().version;

    // Opened again: shown at once, and asked for.
    let _ = update(
        Event::OpenFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    let preview = model.panel.files.preview.as_ref().unwrap();
    assert!(!preview.loading && preview.reading);
    assert_eq!(preview.text, "one\n");
    read_reply(&mut model, "one\n");
    assert_eq!(model.panel.files.preview.as_ref().unwrap().version, first);

    let _ = update(
        Event::OpenFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    // A change while that read is under way asks once more after it.
    let _ = update(
        Event::OpenFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    read_reply(&mut model, "two\n");
    let preview = model.panel.files.preview.as_ref().unwrap();
    assert!(preview.reading, "read again");
    assert_ne!(preview.version, first);
    assert_eq!(preview.text, "two\n");
}

#[test]
fn a_refused_save_is_reported_on_the_preview() {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.panel.files.root = "/repo".into();
    let _ = update(
        Event::OpenFile {
            path: "a.rs".into(),
        },
        &mut model,
    );
    read_reply(&mut model, "one\n");
    let _ = update(
        Event::SaveFile {
            path: "a.rs".into(),
            text: "mine\n".into(),
            base: Some("one\n".into()),
        },
        &mut model,
    );
    let _ = crate::replies::handle(
        &mut model,
        crate::rpc::Reply::Exit {
            route: Route::SaveFile {
                cwd: "/repo".into(),
                path: "a.rs".into(),
            },
            ok: false,
            value: serde_json::json!([{ "error": {
                "failure": "contents_changed",
                "message": "The file changed."
            } }]),
        },
    );
    assert_eq!(model.panel.files.save_conflict.as_deref(), Some("a.rs"));
    assert!(model.panel.files.preview.as_ref().unwrap().reading);

    let _ = update(
        Event::SaveFile {
            path: "a.rs".into(),
            text: "mine\n".into(),
            base: None,
        },
        &mut model,
    );
    assert_eq!(model.panel.files.save_conflict, None);
}

#[test]
fn ignored_files_are_listed_until_hidden() {
    use crux_core::App as _;
    let mut model = Model::default();
    model.panel.files.root = "/repo".into();
    model.panel.files.children.insert(
        String::new(),
        vec![
            serde_json::from_value(
                serde_json::json!({ "path": ".env", "kind": "file", "ignored": true }),
            )
            .unwrap(),
        ],
    );
    let shown = |model: &Model| {
        let tree = crate::DomovoiApp.view(model).panel.files;
        (tree.show_ignored, tree.entries.len())
    };
    assert_eq!(shown(&model), (true, 1));
    let _ = update(Event::SetShowIgnoredFiles { show: false }, &mut model);
    assert_eq!(shown(&model), (false, 0));
}

#[test]
fn artifacts_tab_uses_gallery_and_falls_back_when_unsupported() {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.selected_thread = Some("t1".into());
    model.route = "thread".into();
    model.panel.open = true;
    model.panel.tab = "artifacts".into();
    model.history_before = Some("10:i10".into());
    model.thread_windowed = true;
    model.defer_artifact_history = false;

    let _ = super::load_panel_tab(&mut model);
    assert!(model.thread_windowed, "gallery-capable servers keep windowed transcript");
    assert!(!model.thread_force_full);

    model.panel.artifacts.gallery.unsupported = true;
    let _ = super::load_panel_tab(&mut model);
    assert!(!model.thread_windowed, "unsupported servers fall back to full transcript");
    assert!(model.thread_force_full);
}

#[test]
fn visit_only_echo_on_selected_thread_does_not_widen_frame() {
    let mut model = Model::default();
    let record: domovoi_model::typed::AppThread = serde_json::from_value(serde_json::json!({
        "createdBy": "user",
        "creationSource": "web",
        "id": "t1",
        "projectId": "p1",
        "title": "Thread",
        "providerInstanceId": "claude",
        "modelSelection": { "instanceId": "claude", "model": "sonnet" },
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "branch": null,
        "worktreePath": null,
        "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": "t1" },
        "forkedFrom": null,
        "createdAt": "2026-01-01T00:00:00.000Z",
        "updatedAt": "2026-01-01T00:00:00.000Z",
        "archivedAt": null
    }))
    .unwrap();
    let base = domovoi_model::typed::Thread::new(record).shell();
    model.selected_thread = Some("t1".into());
    model.threads.push(base.clone());
    let mut visited = base;
    visited.last_visited_at = Some(Some("2026-01-01T00:05:00.000Z".into()));
    let _ = crate::replies::shell_chunk(
        &mut model,
        serde_json::json!({
            "kind": "thread.updated",
            "sequence": 2,
            "location": "active",
            "thread": visited
        }),
    );
    assert_eq!(model.changes.end_frame(), crate::model::Ended::Narrow);
}

#[test]
fn transcript_cache_stashes_and_restores_rendered_rows_on_warm_switch() {
    let mut model = Model::default();
    let make_thread = |id: &str| {
        let record: domovoi_model::typed::AppThread = serde_json::from_value(serde_json::json!({
            "createdBy": "user",
            "creationSource": "web",
            "id": id,
            "projectId": "p1",
            "title": id,
            "providerInstanceId": "claude",
            "modelSelection": { "instanceId": "claude", "model": "sonnet" },
            "runtimeMode": "full-access",
            "interactionMode": "default",
            "branch": null,
            "worktreePath": null,
            "lineage": { "parentThreadId": null, "relationshipToParent": null, "rootThreadId": id },
            "forkedFrom": null,
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-01T00:00:00.000Z",
            "archivedAt": null
        }))
        .unwrap();
        domovoi_model::typed::Thread::new(record)
    };
    model.selected_thread = Some("t1".into());
    model.thread = Some(make_thread("t1"));
    model.thread_sequence = 5;
    assert!(model.thread.as_ref().unwrap().approx_bytes() > 0);
    model
        .transcript_cache
        .markdown_prefixes
        .lock()
        .unwrap()
        .insert("item-1".into(), crate::markdown::Prefix::default());

    model.open_thread(Some("t2".into()));
    assert!(
        model
            .transcript_cache
            .markdown_prefixes
            .lock()
            .unwrap()
            .is_empty()
    );
    model.thread = Some(make_thread("t2"));
    model.thread_sequence = 7;

    model.open_thread(Some("t1".into()));
    assert!(
        model
            .transcript_cache
            .markdown_prefixes
            .lock()
            .unwrap()
            .contains_key("item-1")
    );
}
