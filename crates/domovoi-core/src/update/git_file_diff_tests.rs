use super::*;
use crate::view::DiffFileView;

fn model_with(files: &[&str]) -> Model {
    let mut model = Model::default();
    model.connection = Connection::Connected;
    model.panel.git.cwd = "/repo".into();
    set_files(&mut model, files);
    model
}

fn set_files(model: &mut Model, files: &[&str]) {
    model.panel.git.local = Some(
        serde_json::from_value(serde_json::json!({
            "isRepo": true,
            "hasPrimaryRemote": false,
            "isDefaultRef": true,
            "refName": "main",
            "hasWorkingTreeChanges": !files.is_empty(),
            "workingTree": {
                "files": files.iter().map(|path| serde_json::json!({
                    "path": path, "insertions": 1, "deletions": 1
                })).collect::<Vec<_>>(),
                "insertions": files.len(),
                "deletions": files.len(),
            }
        }))
        .unwrap(),
    );
}

fn expand(model: &mut Model, path: &str, expanded: bool) {
    let _ = expand_cmd(model, path, expanded);
}

fn expand_cmd(model: &mut Model, path: &str, expanded: bool) -> Cmd {
    update(
        Event::SetGitFileExpanded {
            path: path.into(),
            expanded,
        },
        model,
    )
}

fn has_render(mut cmd: Cmd) -> bool {
    cmd.effects()
        .any(|effect| matches!(effect, crate::app::Effect::Render(_)))
}

fn opened_file(path: &str) -> DiffFileView {
    DiffFileView {
        path: path.into(),
        ..Default::default()
    }
}

#[test]
fn files_start_collapsed_without_loading() {
    let mut model = model_with(&["a.txt", "b.txt"]);
    assert!(model.panel.git.file_diffs.is_empty());
    expand(&mut model, "a.txt", true);
    let state = &model.panel.git.file_diffs["a.txt"];
    assert!(state.expanded && state.request.is_some());
    assert!(model.panel.git.file_diffs.get("b.txt").is_none());
}

#[test]
fn a_fresh_file_reopens_without_another_request() {
    let mut model = model_with(&["a.txt"]);
    expand(&mut model, "a.txt", true);
    let id = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &id,
        Some(opened_file("a.txt")),
        false,
        None,
    );
    expand(&mut model, "a.txt", false);
    expand(&mut model, "a.txt", true);
    let state = &model.panel.git.file_diffs["a.txt"];
    assert!(state.request.is_none() && state.file.is_some());
}

#[test]
fn a_working_tree_change_reloads_only_an_open_file() {
    let mut model = model_with(&["a.txt", "b.txt"]);
    expand(&mut model, "a.txt", true);
    let first = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &first,
        Some(opened_file("a.txt")),
        false,
        None,
    );
    expand(&mut model, "b.txt", true);
    let b_first = model.panel.git.file_diffs["b.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "b.txt",
        &b_first,
        Some(opened_file("b.txt")),
        false,
        None,
    );
    expand(&mut model, "b.txt", false);

    set_files(&mut model, &["a.txt", "b.txt"]);
    let _ = git_working_tree_changed(&mut model);
    let a = &model.panel.git.file_diffs["a.txt"];
    assert!(
        a.request.is_some() && a.file.is_some(),
        "the open row refreshes in place"
    );
    let b = &model.panel.git.file_diffs["b.txt"];
    assert!(
        b.request.is_none(),
        "a collapsed row waits until it is opened"
    );
}

#[test]
fn an_answer_overtaken_by_a_change_is_followed_by_one_more_load() {
    let mut model = model_with(&["a.txt"]);
    expand(&mut model, "a.txt", true);
    let first = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    set_files(&mut model, &["a.txt"]);
    let _ = git_working_tree_changed(&mut model);
    let _ = git_working_tree_changed(&mut model);
    let state = &model.panel.git.file_diffs["a.txt"];
    assert_eq!(
        state.request.as_ref().unwrap().id,
        first,
        "no second request while one is out"
    );

    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &first,
        Some(opened_file("a.txt")),
        false,
        None,
    );
    let state = &model.panel.git.file_diffs["a.txt"];
    let next = state
        .request
        .as_ref()
        .expect("the newer version is loaded next");
    assert_ne!(next.id, first);
    assert!(state.file.is_some());
}

#[test]
fn a_failure_waits_for_retry_and_removes_the_old_lines() {
    let mut model = model_with(&["a.txt"]);
    expand(&mut model, "a.txt", true);
    let first = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &first,
        Some(opened_file("a.txt")),
        false,
        None,
    );
    let _ = update(
        Event::ReloadGitFileDiff {
            path: "a.txt".into(),
        },
        &mut model,
    );
    let second = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &second,
        None,
        false,
        Some("failed".into()),
    );
    let state = &model.panel.git.file_diffs["a.txt"];
    assert_eq!(state.error.as_deref(), Some("failed"));
    assert!(state.file.is_none() && state.request.is_none());
    expand(&mut model, "a.txt", false);
    expand(&mut model, "a.txt", true);
    assert!(
        model.panel.git.file_diffs["a.txt"].request.is_none(),
        "opening again does not loop on the failure"
    );
    let _ = update(
        Event::ReloadGitFileDiff {
            path: "a.txt".into(),
        },
        &mut model,
    );
    assert!(model.panel.git.file_diffs["a.txt"].request.is_some());
}

#[test]
fn a_failed_outdated_request_still_tries_the_current_version_once() {
    let mut model = model_with(&["a.txt"]);
    expand(&mut model, "a.txt", true);
    let first = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();
    set_files(&mut model, &["a.txt"]);
    let _ = git_working_tree_changed(&mut model);
    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &first,
        None,
        false,
        Some("failed".into()),
    );
    let state = &model.panel.git.file_diffs["a.txt"];
    assert!(
        state.request.is_some() && state.error.is_none(),
        "the newer version is still tried"
    );
}

#[test]
fn a_file_leaving_the_status_loses_its_change() {
    let mut model = model_with(&["a.txt"]);
    expand(&mut model, "a.txt", true);
    set_files(&mut model, &[]);
    let _ = git_working_tree_changed(&mut model);
    assert!(model.panel.git.file_diffs.is_empty());
}

#[test]
fn expand_collapse_reopen_and_reload_emit_render() {
    let mut model = model_with(&["a.txt"]);

    // First expand of an unloaded file renders immediately while requesting the diff.
    let mut cmd = expand_cmd(&mut model, "a.txt", true);
    let effects: Vec<_> = cmd.effects().collect();
    assert!(effects
        .iter()
        .any(|e| matches!(e, crate::app::Effect::Render(_))));
    let first = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();

    // Redundant expand while already expanded and in-flight emits no effects.
    let mut noop = expand_cmd(&mut model, "a.txt", true);
    assert!(noop.effects().next().is_none());

    let _ = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &first,
        Some(opened_file("a.txt")),
        false,
        None,
    );

    // Collapsing emits render immediately.
    assert!(has_render(expand_cmd(&mut model, "a.txt", false)));

    // Redundant collapse emits no effects.
    let mut noop = expand_cmd(&mut model, "a.txt", false);
    assert!(noop.effects().next().is_none());

    // Re-expanding a fresh cached file emits render without starting a new request.
    assert!(has_render(expand_cmd(&mut model, "a.txt", true)));
    assert!(model.panel.git.file_diffs["a.txt"].request.is_none());

    // Reload emits render immediately while requesting the refreshed diff.
    let cmd = update(
        Event::ReloadGitFileDiff {
            path: "a.txt".into(),
        },
        &mut model,
    );
    assert!(has_render(cmd));
    let second = model.panel.git.file_diffs["a.txt"]
        .request
        .as_ref()
        .unwrap()
        .id
        .clone();

    // A reply superseded by a working-tree change still emits render while queueing the follow-up load.
    set_files(&mut model, &["a.txt"]);
    let _ = git_working_tree_changed(&mut model);
    let cmd = git_file_diff_replied(
        &mut model,
        "/repo",
        "a.txt",
        &second,
        Some(opened_file("a.txt")),
        false,
        None,
    );
    assert!(has_render(cmd));
    assert!(model.panel.git.file_diffs["a.txt"].request.is_some());
}
