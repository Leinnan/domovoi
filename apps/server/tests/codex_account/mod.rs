//! Codex against its scripted stand-in (`FAKE_CODEX`): who Domovoi says it
//! is, what a Codex process is started with, which account pays for which
//! work, and what happens when the app-server exits.

use super::*;

/// What the stand-in logged: its starts, its `exec` runs, each request it was sent.
fn codex_log(server: &Server) -> Vec<Value> {
    std::fs::read_to_string(server.dir.join("out").join("codex-requests.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The requests of `method` the stand-in was sent.
fn sent(server: &Server, method: &str) -> Vec<Value> {
    codex_log(server)
        .into_iter()
        .filter(|m| m["method"] == method)
        .map(|m| m["params"].clone())
        .collect()
}

/// The app-servers started, each with the `CODEX_` variables it was given.
fn starts(server: &Server) -> Vec<Value> {
    codex_log(server)
        .into_iter()
        .filter(|m| m.get("start").is_some())
        .collect()
}

/// The texts written by `codex exec`.
fn exec_runs(server: &Server) -> Vec<Value> {
    codex_log(server)
        .into_iter()
        .filter(|m| m.get("exec").is_some())
        .collect()
}

fn sign_in_as(server: &Server, account: &str) {
    std::fs::write(server.dir.join("out").join("codex-account"), account).unwrap();
}

async fn settings(ws: &mut Ws, patch: Value) {
    let r = call(
        ws,
        &fresh_id("s"),
        "server.updateSettings",
        json!({ "patch": patch }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// The provider check, which asks Codex who is signed in.
async fn check_codex(ws: &mut Ws) -> Value {
    let r = call(
        ws,
        &fresh_id("p"),
        "server.refreshProviders",
        json!({ "instanceId": "codex" }),
    )
    .await;
    r["exit"]["value"]["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["instanceId"] == "codex")
        .cloned()
        .unwrap_or_else(|| panic!("no Codex entry: {r}"))
}

fn failure_of(all: &[Value]) -> String {
    all.iter()
        .filter(|e| e["type"] == "turn-item.updated" && e["payload"]["type"] == "error")
        .last()
        .and_then(|e| e["payload"]["failure"]["message"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Saves task `id`, which continues thread `t1` on Codex.
async fn save_task(ws: &mut Ws, id: &str, schedule: Value) -> Value {
    let task = json!({ "id": id, "title": "Nightly", "prompt": "hello from the schedule", "enabled": true, "projectId": "p1", "threadMode": "continue", "threadId": "t1",
        "schedule": schedule, "workspaceStrategy": { "type": "root" },
        "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" }, "runtimeMode": "approval-required", "interactionMode": "default" });
    let r = call(ws, &fresh_id("task"), "scheduledTasks.upsert", task).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    r["exit"]["value"]["task"].clone()
}

/// **Run now** in an app, for task `nightly`.
async fn run_now(ws: &mut Ws) {
    let r = call(
        ws,
        &fresh_id("run"),
        "scheduledTasks.runNow",
        json!({ "id": "nightly" }),
    )
    .await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
}

/// Domovoi says who it is, the same way to every app-server it starts, and
/// passes on nothing that would make a Codex count as another program's.
#[tokio::test(flavor = "multi_thread")]
async fn every_codex_is_told_it_is_domovoi_and_inherits_no_other_name() {
    // As a server started from a shell of another app that runs Codex would have them.
    let inherited = [
        ("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "Another App"),
        ("CODEX_THREAD_ID", "a-parent-thread"),
        ("CODEX_TOOL_CALL_ID", "a-parent-call"),
        ("CODEX_KEPT", "kept"),
    ];
    let server = start_with_env("codex-identity", true, &inherited);
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    settings(
        &mut ws,
        json!({ "textGenerationModelSelection": { "instanceId": "codex", "model": "gpt-6-luna" } }),
    )
    .await;
    let r = call(&mut ws, "1", "projects.mutate", json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
        "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let r = call(&mut ws, "2", "orchestration.launchThread", json!({ "commandId": "c2", "creationSource": "web", "threadId": "t1", "projectId": "p1",
        "title": "please add a search bar to the header", "generateTitle": true, "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" },
        "runtimeMode": "approval-required", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": "m1", "text": "please add a search bar to the header", "attachments": [] } })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    until(&mut ws, "t1", "the title", |all| {
        all.iter()
            .filter(|e| e["type"] == "thread.metadata-updated")
            .last()
            .is_some_and(|e| e["payload"]["title"] == "Generated Title")
    })
    .await;

    let hello = sent(&server, "initialize");
    assert!(
        hello.len() >= 2,
        "the provider check's app-server and the turns': {hello:?}"
    );
    let me = json!({ "name": "domovoi", "title": "Domovoi", "version": env!("CARGO_PKG_VERSION") });
    for params in &hello {
        assert_eq!(params["clientInfo"], me, "one name, Domovoi's own");
    }
    let experimental = hello
        .iter()
        .filter(|p| p["capabilities"]["experimentalApi"] == true)
        .count();
    assert_eq!(
        (
            experimental,
            hello
                .iter()
                .filter(|p| p.get("capabilities").is_none())
                .count()
        ),
        (1, hello.len() - 1),
        "only the turns' app-server asks for more than the stable protocol: {hello:?}"
    );

    let mut launched = starts(&server);
    launched.extend(exec_runs(&server));
    assert!(
        !exec_runs(&server).is_empty(),
        "the title was written by `codex exec`"
    );
    for process in &launched {
        let env = process["env"].as_object().unwrap();
        for removed in [
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "CODEX_THREAD_ID",
            "CODEX_TOOL_CALL_ID",
        ] {
            assert!(
                !env.contains_key(removed),
                "{removed} reached a Codex process: {process}"
            );
        }
        assert_eq!(
            env.get("CODEX_KEPT"),
            Some(&json!("kept")),
            "nothing else is taken away: {process}"
        );
    }

    // The log of the turns' app-server shows what it was told, and no prompt.
    let log = std::fs::read_to_string(
        server
            .dir
            .join("home")
            .join("userdata")
            .join("logs")
            .join("provider")
            .join("codex-app-server.ndjson"),
    )
    .expect("the protocol log");
    let outgoing: Vec<Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|l| l["direction"] == "outgoing" && l["payload"].get("method").is_some())
        .map(|l| l["payload"].clone())
        .collect();
    let first = outgoing.first().expect("requests are logged");
    assert_eq!(
        (first["method"].as_str(), &first["params"]["clientInfo"]),
        (Some("initialize"), &me)
    );
    let turn_start = outgoing
        .iter()
        .find(|m| m["method"] == "turn/start")
        .expect("a turn's start is logged by its method");
    assert!(
        turn_start.get("params").is_none() && !log.contains("search bar"),
        "and not by what it says: {turn_start}"
    );
}

/// A ChatGPT plan pays for the turns a person sends and nothing else, unless
/// settings say otherwise; an API key always pays. Work refused is refused
/// before Codex is asked anything for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_chatgpt_plan_pays_only_for_what_settings_allow() {
    let server = start_scripted("codex-guard");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    let turns = |server: &Server| sent(server, "turn/start").len();

    // `attended` (the default): the turn someone sends runs.
    launched(&mut ws, &workspace, "codex", "gpt-6-luna", "hello").await;
    until(&mut ws, "t1", "the attended run", |all| {
        run_status(all, 1).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(turns(&server), 1);

    // What no one attends does not: a webhook's run of the same thread.
    let task = save_task(&mut ws, "hook", json!({ "type": "webhook" })).await;
    let path = task["webhook"]["path"].as_str().unwrap().to_owned();
    assert_eq!(hook(&server, &path, "{}", None, "d1").await.0, 202);
    let all = until(&mut ws, "t1", "the schedule's refused run", |all| {
        run_status(all, 2).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all).contains("only the turns you send yourself"),
        "{}",
        failure_of(&all)
    );
    assert_eq!(
        turns(&server),
        1,
        "no prompt of the schedule's reached Codex"
    );

    // A task run by hand is attended: a person pressed the button.
    let timer = json!({ "type": "interval", "everyMs": 7_200_000 });
    save_task(&mut ws, "nightly", timer).await;
    run_now(&mut ws).await;
    until(&mut ws, "t1", "the run by hand", |all| {
        run_status(all, 3).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(turns(&server), 2);

    // `never`: not a person's turn either.
    settings(&mut ws, json!({ "codexSubscriptionUse": "never" })).await;
    say(
        &mut ws,
        3,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    let all = until(&mut ws, "t1", "the refused run", |all| {
        run_status(all, 4).as_deref() == Some("failed")
    })
    .await;
    assert!(
        failure_of(&all).contains("does not use unless you allow it"),
        "{}",
        failure_of(&all)
    );
    assert_eq!(turns(&server), 2);

    // `always`: the schedule runs too.
    settings(&mut ws, json!({ "codexSubscriptionUse": "always" })).await;
    assert_eq!(hook(&server, &path, "{}", None, "d2").await.0, 202);
    let all = until(&mut ws, "t1", "the schedule's run", |all| {
        run_status(all, 5).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(turns(&server), 3);
    let runs: Vec<Value> = all
        .iter()
        .filter(|e| e["type"] == "run.created")
        .map(|e| e["payload"]["attended"].clone())
        .collect();
    assert_eq!(
        runs,
        [
            json!(true),
            Value::Null,
            json!(true),
            json!(true),
            Value::Null
        ],
        "a run says whether someone is behind it: {runs:?}"
    );

    // An API key pays for anything, whatever the setting says of plans.
    sign_in_as(&server, "apiKey");
    let entry = check_codex(&mut ws).await;
    assert_eq!(entry["auth"]["type"], "apiKey", "{entry}");
    settings(&mut ws, json!({ "codexSubscriptionUse": "never" })).await;
    assert_eq!(hook(&server, &path, "{}", None, "d3").await.0, 202);
    until(&mut ws, "t1", "the schedule's run on a key", |all| {
        run_status(all, 6).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(turns(&server), 4);
}

/// Titles are written by `codex exec`, which runs on whoever is signed in:
/// Domovoi asks who would pay first, and writes nothing on a plan it may not use.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_on_a_plan_that_may_not_pay() {
    let server = start_scripted("codex-textgen");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    settings(&mut ws, json!({ "textGenerationModelSelection": { "instanceId": "codex", "model": "gpt-6-luna" }, "codexSubscriptionUse": "never" })).await;
    let workspace = workspace_repository(&server);
    let r = call(&mut ws, "1", "projects.mutate", json!({ "type": "project.create", "commandId": "c1", "projectId": "p1", "title": "w",
        "workspaceRoot": workspace, "createWorkspaceRootIfMissing": false, "defaultModelSelection": null })).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    let titled = |n: u32| {
        json!({ "commandId": format!("launch-{n}"), "creationSource": "web", "threadId": format!("t{n}"), "projectId": "p1",
        "title": "please add a search bar to the header", "generateTitle": true, "modelSelection": { "instanceId": "codex", "model": "gpt-6-luna" },
        "runtimeMode": "approval-required", "interactionMode": "default", "workspaceStrategy": { "type": "root" },
        "initialMessage": { "messageId": format!("m{n}"), "text": "please add a search bar to the header", "attachments": [] } })
    };

    let r = call(&mut ws, "2", "orchestration.launchThread", titled(1)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t1", "the refused run", |all| {
        all.iter()
            .any(|e| e["type"] == "run.updated" && e["payload"]["status"] == "failed")
    })
    .await;
    // The title's generation was tried and refused: give it its time, then look.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        exec_runs(&server).is_empty(),
        "Codex was not run to write: {:?}",
        exec_runs(&server)
    );
    assert!(
        sent(&server, "thread/start").is_empty() && sent(&server, "turn/start").is_empty(),
        "nor asked for a turn"
    );

    settings(&mut ws, json!({ "codexSubscriptionUse": "attended" })).await;
    let r = call(&mut ws, "3", "orchestration.launchThread", titled(2)).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{r}");
    until(&mut ws, "t2", "the title", |all| {
        all.iter()
            .filter(|e| e["type"] == "thread.metadata-updated")
            .last()
            .is_some_and(|e| e["payload"]["title"] == "Generated Title")
    })
    .await;
    let runs = exec_runs(&server);
    let args: Vec<&str> = runs.last().expect("Codex wrote the title")["exec"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        args.starts_with(&[
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "-s",
            "read-only"
        ]),
        "{args:?}"
    );
}

/// An app-server that exited fails the turn it was running and is started
/// again by the next turn that needs it: once, and not before.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_that_exited_is_started_again_by_the_next_turn_and_not_before() {
    let server = start_scripted("codex-exited");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    let workspace = workspace_repository(&server);
    launched(&mut ws, &workspace, "codex", "gpt-6-luna", "CRASH now").await;
    let all = until(&mut ws, "t1", "the run of the Codex that exited", |all| {
        run_status(all, 1).as_deref() == Some("failed")
    })
    .await;
    assert!(failure_of(&all).contains("exited"), "{}", failure_of(&all));
    // The app-servers of turns (a provider check's asks for less).
    let for_turns = |server: &Server| {
        sent(server, "initialize")
            .iter()
            .filter(|p| p["capabilities"]["experimentalApi"] == true)
            .count()
    };
    assert_eq!(for_turns(&server), 1);
    // Nothing starts one by itself: give that its time, then look.
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert_eq!(
        for_turns(&server),
        1,
        "no Codex is started for its own sake"
    );

    say(
        &mut ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    until(&mut ws, "t1", "the next run", |all| {
        run_status(all, 2).as_deref() == Some("completed")
    })
    .await;
    assert_eq!(
        for_turns(&server),
        2,
        "one start, for the turn that needed it"
    );
    assert_eq!(
        sent(&server, "thread/resume").len(),
        1,
        "which goes on in the thread Codex kept"
    );
}
