use super::*;
use crate::client::TabAvailability;
use domovoi_model::typed::{
    ProjectShell, SourceControlProviderInfo, ThreadShell, VcsStatusLocal, VcsWorkingTree,
};

fn vcs(repo: bool, provider: Option<&str>) -> VcsStatusLocal {
    VcsStatusLocal {
        is_repo: repo,
        source_control_provider: provider.map(|kind| SourceControlProviderInfo {
            kind: kind.into(),
            name: kind.into(),
            base_url: String::new(),
        }),
        has_primary_remote: provider.is_some(),
        is_default_ref: false,
        ref_name: None,
        has_working_tree_changes: false,
        working_tree: VcsWorkingTree {
            root_path: None,
            files: vec![],
            insertions: 0,
            deletions: 0,
        },
        branch_changes: None,
        untrusted: None,
    }
}

fn shell_sample() -> (serde_json::Value, serde_json::Value) {
    let sample: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../crates/domovoi-model/tests/samples/orchestration.getArchivedShellSnapshot.json"
    ))
    .expect("the sample");
    (sample["projects"][0].clone(), sample["threads"][0].clone())
}

/// A model with one session whose directory is `cwd`, after its git
/// status has arrived (or while it has not: `local` is `None`).
fn model_in(cwd: &str, local: Option<VcsStatusLocal>) -> Model {
    let (mut project, mut thread) = shell_sample();
    project["workspaceRoot"] = cwd.into();
    thread["projectId"] = project["id"].clone();
    thread["worktreePath"] = serde_json::Value::Null;
    let project: ProjectShell = serde_json::from_value(project).expect("project");
    let thread: ThreadShell = serde_json::from_value(thread).expect("thread");
    let mut model = Model::default();
    model.projects.push(project);
    model.selected_thread = Some(thread.id.as_str().to_owned());
    model.threads.push(thread);
    model.panel.git.cwd = cwd.into();
    model.panel.git.local = local;
    model
}

fn model_with_git(cwd: &str, provider: Option<&str>) -> Model {
    model_in(cwd, Some(vcs(true, provider)))
}

#[test]
fn tabs_follow_the_selected_sessions_directory() {
    let model = Model::default();
    assert_eq!(model.git_tab_availability(), TabAvailability::Absent);
    assert_eq!(
        model.pull_request_tab_availability(),
        TabAvailability::Absent
    );

    let plain = model_in("/plain", Some(vcs(false, None)));
    assert_eq!(plain.git_tab_availability(), TabAvailability::Absent);
    assert_eq!(
        plain.pull_request_tab_availability(),
        TabAvailability::Absent
    );

    let repo = model_with_git("/repo", None);
    assert_eq!(repo.git_tab_availability(), TabAvailability::Present);
    assert_eq!(
        repo.pull_request_tab_availability(),
        TabAvailability::Absent
    );

    let github = model_with_git("/repo", Some("github"));
    assert_eq!(github.git_tab_availability(), TabAvailability::Present);
    assert_eq!(
        github.pull_request_tab_availability(),
        TabAvailability::Present
    );

    let gitlab = model_with_git("/repo", Some("gitlab"));
    assert_eq!(
        gitlab.pull_request_tab_availability(),
        TabAvailability::Present
    );

    let other = model_with_git("/repo", Some("bitbucket"));
    assert_eq!(other.git_tab_availability(), TabAvailability::Present);
    assert_eq!(
        other.pull_request_tab_availability(),
        TabAvailability::Absent
    );
}

#[test]
fn status_for_another_directory_is_not_used() {
    let mut model = model_with_git("/repo", Some("github"));
    model.panel.git.cwd = "/somewhere-else".into();
    assert_eq!(model.git_tab_availability(), TabAvailability::Unknown);
    assert_eq!(
        model.pull_request_tab_availability(),
        TabAvailability::Unknown
    );
}

#[test]
fn a_loading_session_does_not_hide_tabs_yet() {
    let mut model = model_in("/repo", None);
    model.panel.open = true;
    let _ = update(Event::ShowPanel { tab: "git".into() }, &mut model);
    assert_eq!(model.panel.tab.as_str(), "git");
    model.panel.tab = "pr".into();
    model.panel.open = false;
    let _ = update(Event::ShowPanel { tab: "pr".into() }, &mut model);
    assert_eq!(model.panel.tab.as_str(), "pr");
}

#[test]
fn hidden_tabs_cannot_be_opened() {
    let mut model = model_in("/plain", Some(vcs(false, None)));
    model.panel.open = true;
    model.panel.tab = "files".into();
    let _ = update(Event::ShowPanel { tab: "git".into() }, &mut model);
    assert_eq!(model.panel.tab.as_str(), "files");
    let _ = update(Event::ShowPanel { tab: "pr".into() }, &mut model);
    assert_eq!(model.panel.tab.as_str(), "files");
    let _ = update(
        Event::InspectPullRequest {
            key: "p#r#1".into(),
        },
        &mut model,
    );
    assert_eq!(model.panel.tab.as_str(), "files");

    let mut repo = model_with_git("/repo", None);
    repo.panel.tab = "files".into();
    let _ = update(Event::ShowPanel { tab: "git".into() }, &mut repo);
    assert_eq!(repo.panel.tab.as_str(), "git");
    let _ = update(Event::ShowPanel { tab: "pr".into() }, &mut repo);
    assert_eq!(repo.panel.tab.as_str(), "git");
}

#[test]
fn an_active_tab_gives_way_when_the_session_no_longer_offers_it() {
    let mut model = model_with_git("/repo", Some("github"));
    model.panel.open = true;
    model.panel.tab = "pr".into();
    model.panel.git.local = Some(vcs(false, None));
    let _ = settle_panel_tab(&mut model);
    assert!(model.panel.open);
    assert_eq!(model.panel.tab.as_str(), "files");

    let mut model = model_with_git("/repo", Some("github"));
    model.panel.open = true;
    model.panel.tab = "git".into();
    model.panel.git.local = Some(vcs(false, None));
    let _ = settle_panel_tab(&mut model);
    assert_eq!(model.panel.tab.as_str(), "files");
}

#[test]
fn a_new_thread_leaves_the_hidden_tab_behind() {
    let mut model = model_with_git("/repo", Some("github"));
    model.panel.open = true;
    model.panel.tab = "pr".into();
    let _ = start_new_thread(&mut model, None);
    assert_eq!(model.panel.tab.as_str(), "files");
    assert!(model.panel.open);
}

#[test]
fn a_thread_selected_before_it_arrives_shows_its_own_files() {
    let mut model = model_in("/project", None);
    model.panel.files.root = "/project".into();
    model.route = "thread".into();
    let mut late = serde_json::to_value(&model.threads[0]).expect("thread");
    late["id"] = "thread:bot".into();
    late["worktreePath"] = "/userdata/bots/andrzej".into();
    // `bots.openChat` answered; the thread itself is not here yet.
    let _ = select_thread(&mut model, "thread:bot".into());
    assert_eq!(model.panel.files.root, "", "not the last project's files");
    let sent = serde_json::json!({
        "kind": "thread.updated", "sequence": 1, "location": "active", "thread": late,
    });
    let _ = crate::replies::shell_chunk(&mut model, sent);
    assert_eq!(
        model.active_cwd().as_deref(),
        Some("/userdata/bots/andrzej")
    );
    assert_eq!(model.panel.files.root, "/userdata/bots/andrzej");
}
