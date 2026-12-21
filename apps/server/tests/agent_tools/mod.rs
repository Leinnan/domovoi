//! The user's MCP servers and skill switches as each scripted agent gets
//! them: both kinds of server, a saved secret in place, a switch of one
//! thread taken at its next turn in the same conversation, and the secret
//! nowhere in what Domovoi keeps.

use super::*;

const SECRET: &str = "s3cret-value-of-the-test";

fn logged(server: &Server, file: &str) -> Vec<Value> {
    std::fs::read_to_string(server.dir.join("out").join(file))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

async fn ok(ws: &mut Ws, id: &str, method: &str, payload: Value) -> Value {
    let r = call(ws, id, method, payload).await;
    assert_eq!(r["exit"]["_tag"], "Success", "{method}: {r}");
    r["exit"]["value"].clone()
}

/// One server as a command, one at a URL with a secret, and a skill off.
pub(super) async fn saved(ws: &mut Ws) {
    ok(ws, "save1", "tools.saveServer", json!({ "name": "files", "server": { "enabled": true,
        "transport": { "type": "stdio", "command": "npx", "args": ["-y", "files"], "env": [{ "name": "LEVEL", "value": "low" }] } } })).await;
    let settings = ok(ws, "save2", "tools.saveServer", json!({ "name": "web", "server": { "enabled": true,
        "transport": { "type": "http", "url": "https://x.test/mcp", "headers": [{ "name": "X-Key", "value": SECRET, "sensitive": true }] } } })).await;
    assert!(!settings.to_string().contains(SECRET), "{settings}");
    ok(
        ws,
        "skill",
        "tools.setSkill",
        json!({ "name": "deploy", "enabled": false }),
    )
    .await;
}

pub(super) async fn completed(ws: &mut Ws, ordinal: u64) -> Vec<Value> {
    until(ws, "t1", "the run", |all| {
        run_status(all, ordinal).as_deref() == Some("completed")
    })
    .await
}

/// `files` off for the thread, and the next turn.
pub(super) async fn without_files(ws: &mut Ws) {
    ok(
        ws,
        "off",
        "orchestration.dispatchCommand",
        json!({ "type": "thread.tool-overrides.set", "commandId": "off", "threadId": "t1",
        "kind": "mcp-server", "name": "files", "enabled": false }),
    )
    .await;
    let list = ok(ws, "list", "tools.list", json!({ "threadId": "t1" })).await;
    assert_eq!(
        (
            list["mcpServers"][0]["settingsEnabled"].as_bool(),
            list["mcpServers"][0]["enabled"].as_bool()
        ),
        (Some(true), Some(false)),
        "{list}"
    );
    say(
        ws,
        2,
        "hello again",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    completed(ws, 2).await;
}

/// No file of the server's holds the secret but its own store.
pub(super) fn kept_apart(server: &Server) {
    let mut folders = vec![server.dir.clone()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "server-secrets")
                    && path != server.dir.join("out")
                {
                    folders.push(path);
                }
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            seen += usize::from(path.extension().is_some_and(|e| e == "ndjson"));
            assert!(
                !bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()),
                "{} holds the secret",
                path.display()
            );
        }
    }
    assert!(seen > 0, "a protocol log was looked at");
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_loads_the_thread_again_with_its_changed_servers() {
    let server = start_scripted("tools-codex");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    saved(&mut ws).await;
    let workspace = workspace_repository(&server);
    launched(&mut ws, &workspace, "codex", "gpt-6-luna", "hello").await;
    completed(&mut ws, 1).await;
    let sent = |method: &str| -> Vec<Value> {
        logged(&server, "codex-requests.log")
            .into_iter()
            .filter(|m| m["method"] == method)
            .map(|m| m["params"].clone())
            .collect()
    };
    let config = sent("thread/start")[0]["config"].clone();
    assert_eq!(
        config["mcp_servers.files"],
        json!({ "command": "npx", "args": ["-y", "files"], "env": { "LEVEL": "low" } })
    );
    assert_eq!(
        config["mcp_servers.web"],
        json!({ "url": "https://x.test/mcp", "http_headers": { "X-Key": SECRET } })
    );
    assert!(config["mcp_servers.domovoi"]["url"].is_string(), "{config}");
    assert_eq!(
        config["skills"]["config"],
        json!([{ "name": "deploy", "enabled": false }])
    );
    without_files(&mut ws).await;
    assert_eq!(sent("thread/unsubscribe").len(), 1);
    let resumed = sent("thread/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["threadId"], "codex-thread-1");
    assert!(resumed[0]["config"]["mcp_servers.files"].is_null());
    assert!(resumed[0]["config"]["mcp_servers.web"].is_object());
    say(
        &mut ws,
        3,
        "and once more",
        json!({ "type": "queue_after_active" }),
    )
    .await;
    completed(&mut ws, 3).await;
    assert_eq!(sent("thread/resume").len(), 1, "nothing changed since");
    kept_apart(&server);
}

#[tokio::test(flavor = "multi_thread")]
async fn opencode_has_only_the_servers_a_thread_still_uses() {
    let server = start_scripted("tools-opencode");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    saved(&mut ws).await;
    let workspace = workspace_repository(&server);
    launched(&mut ws, &workspace, "opencode", "fake/m1", "hello").await;
    completed(&mut ws, 1).await;
    let servers = |method: &str| -> Vec<(String, Value)> {
        logged(&server, "opencode-requests.log")
            .into_iter()
            .filter(|r| r["method"] == method)
            .filter_map(|r| {
                let path = r["path"].as_str()?.split('?').next()?.to_owned();
                let name = path.strip_prefix("/api/experimental/mcp/dv")?;
                Some((format!("dv{name}"), r["body"]["config"].clone()))
            })
            .collect()
    };
    let added = servers("PUT");
    assert_eq!(added.len(), 2, "{added:?}");
    let files = added[0].0.clone();
    assert!(files.ends_with("-files"), "{files}");
    assert_eq!(
        added[0].1,
        json!({ "type": "local", "command": ["npx", "-y", "files"], "environment": { "LEVEL": "low" } })
    );
    assert_eq!(added[1].1["headers"]["X-Key"], SECRET);
    let created = logged(&server, "opencode-requests.log")
        .into_iter()
        .find(|r| r["method"] == "POST" && r["path"] == "/api/session")
        .expect("the session");
    let rules = created["body"]["permissions"].as_array().unwrap();
    assert!(
        rules
            .contains(&json!({ "action": format!("{files}_*"), "resource": "*", "effect": "ask" }))
            && rules
                .contains(&json!({ "action": "skill", "resource": "deploy", "effect": "deny" })),
        "{rules:?}"
    );
    without_files(&mut ws).await;
    let removed: Vec<String> = servers("DELETE")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(removed, [files]);
    kept_apart(&server);
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_is_started_again_with_its_changed_servers() {
    let server = start_scripted("tools-pi");
    let token = signed_in(&server).await;
    let mut ws = socket(&server, &token).await;
    saved(&mut ws).await;
    let workspace = workspace_repository(&server);
    launched(&mut ws, &workspace, "pi", "fake/m1", "hello").await;
    completed(&mut ws, 1).await;
    let given = || -> Vec<Value> {
        logged(&server, "pi-args.log")
            .into_iter()
            .map(|start| start["tools"].clone())
            .filter(|tools| !tools.is_null())
            .collect()
    };
    assert_eq!(
        given(),
        [json!({
            "servers": {
                "files": { "command": "npx", "args": ["-y", "files"], "env": { "LEVEL": "low" } },
                "web": { "url": "https://x.test/mcp", "headers": { "X-Key": SECRET } },
            },
            "disabledSkills": ["deploy"],
        })]
    );
    without_files(&mut ws).await;
    let given = given();
    assert_eq!(given.len(), 2);
    assert!(given[1]["servers"]["files"].is_null() && given[1]["servers"]["web"].is_object());
    kept_apart(&server);
}
