#[test]
fn only_a_refusal_for_good_replaces_an_antigravity_session() {
    let gone = |code: i64, message: &str| {
        super::session_gone(&serde_json::json!({ "code": code, "message": message }))
    };
    assert!(gone(-32002, "Resource not found: s1") && gone(-32603, "Session not found: s1"));
    assert!(gone(-32603, "Failed to rebuild agent"));
    assert!(!gone(-32603, "connection reset by peer"));
    assert!(!gone(-32603, "unknown model key MODEL_PLACEHOLDER_M1"));
}

use super::*;

#[test]
fn url_sign_ins_are_shown_until_opened_or_replaced() {
    assert_eq!(
        web_url(" https://example.com/login?x=1 ").as_deref(),
        Some("https://example.com/login?x=1")
    );
    assert_eq!(web_url("javascript:alert(1)"), None);
    assert_eq!(web_url("file:///etc/passwd"), None);
    let first = url_auth::request(
        "i-url",
        "e1".into(),
        "https://a.example/1".into(),
        "Sign in".into(),
    );
    assert_eq!(
        url_auth::action("i-url").map(|a| a.elicitation_id),
        Some("e1".into())
    );
    let mut second = url_auth::request(
        "i-url",
        "e2".into(),
        "https://a.example/2".into(),
        "Sign in".into(),
    );
    assert_eq!(
        first.blocking_recv(),
        Ok(false),
        "a newer sign-in declines the older one"
    );
    assert!(!url_auth::accept("i-url", "e1"), "not the one shown");
    assert!(url_auth::accept("i-url", "e2"));
    assert_eq!(second.try_recv(), Ok(true));
    assert!(url_auth::action("i-url").is_none(), "gone once opened");
    assert!(!url_auth::accept("i-url", "e2"), "only once");
}

#[test]
fn steers_wait_for_the_agent_to_read_them() {
    let mut waits = SteerWaits::default();
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    waits.queued("m1".into(), tx);
    assert!(rx.try_recv().is_err(), "queued, not read yet");
    waits.injected("m1");
    assert_eq!(rx.try_recv(), Ok(Ok(())));
    // Read before its send was answered.
    waits.injected("m2");
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    waits.queued("m2".into(), tx);
    assert_eq!(rx.try_recv(), Ok(Ok(())));
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    waits.queued("m3".into(), tx);
    waits.fail_all();
    assert!(matches!(rx.try_recv(), Ok(Err(_))), "the turn ended first");
}

#[test]
fn registry_agents_are_offered_url_sign_ins_and_devin_terminals() {
    let plain = registry_initialize_params(false);
    assert_eq!(
        plain["clientCapabilities"]["elicitation"],
        json!({ "url": {} })
    );
    assert_eq!(plain["clientCapabilities"]["terminal"], false);
    assert_eq!(
        plain["clientCapabilities"]["fs"],
        json!({ "readTextFile": false, "writeTextFile": false })
    );
    assert_eq!(
        registry_initialize_params(true)["clientCapabilities"]["terminal"],
        true
    );
    assert_eq!(
        select_values(
            &json!({ "options": [{ "value": "a" }, { "group": "g", "options": [{ "value": "b" }] }] })
        ),
        ["a", "b"]
    );
}

#[test]
fn decisions_pick_the_agents_options() {
    let options = json!([{ "optionId": "a1", "kind": "allow_once" }, { "optionId": "a2", "kind": "allow_always" }, { "optionId": "r1", "kind": "reject_once" }]);
    assert_eq!(
        permission_outcome(&options, "accept"),
        json!({ "outcome": { "outcome": "selected", "optionId": "a1" } })
    );
    assert_eq!(
        permission_outcome(&options, "acceptForSession"),
        json!({ "outcome": { "outcome": "selected", "optionId": "a2" } })
    );
    assert_eq!(
        permission_outcome(&options, "decline"),
        json!({ "outcome": { "outcome": "selected", "optionId": "r1" } })
    );
    assert_eq!(
        permission_outcome(&options, "cancel"),
        json!({ "outcome": { "outcome": "cancelled" } })
    );
    assert_eq!(
        permission_outcome(
            &json!([{ "optionId": "x", "kind": "allow_always" }]),
            "accept"
        )["outcome"]["optionId"],
        "x"
    );
}

#[test]
fn tool_calls_become_items_by_kind() {
    let cmd = tool_work(
        &json!({ "kind": "execute", "title": "Run ls", "rawInput": { "command": "ls" }, "content": [{ "type": "content", "content": { "type": "text", "text": "a.txt" } }] }),
    );
    assert!(
        matches!(cmd, Work::Command { ref input, output: Some(ref out), .. } if input == "ls" && out == "a.txt")
    );
    let edit = tool_work(
        &json!({ "kind": "edit", "title": "Edit", "content": [{ "type": "diff", "path": "/w/a.txt", "oldText": "a", "newText": "b" }] }),
    );
    assert!(
        matches!(edit, Work::FileChange { ref file_name, texts: Some((ref o, ref n)), .. } if file_name == "a.txt" && o == "a" && n == "b")
    );
    assert!(
        matches!(tool_work(&json!({ "kind": "other", "title": "Ask" })), Work::Tool { ref name, .. } if name == "Ask")
    );
    assert_eq!(
        pick_auth(
            &json!([{ "id": "env", "type": "env_var" }, { "id": "login" }]),
            None
        )
        .as_deref(),
        Some("login")
    );
    assert_eq!(pick_auth(&json!([{ "id": "login" }]), Some("other")), None);
}

#[test]
fn update_steps_tool_calls_become_plan_steps() {
    let call = json!({
        "title": "Run update_steps",
        "rawInput": {
            "steps": [
                { "status": "done", "title": "Update core" },
                { "status": "in_progress", "title": "Add tests" },
                { "status": "pending", "title": "Ship" },
                { "status": "skipped", "title": "Optional" },
            ]
        }
    });
    let steps = steps_from_update_steps(&call).expect("update_steps should parse");
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[0].text, "Update core");
    assert_eq!(steps[0].status, PlanStepStatus::Completed);
    assert_eq!(steps[1].text, "Add tests");
    assert_eq!(steps[1].status, PlanStepStatus::Running);
    assert_eq!(steps[2].status, PlanStepStatus::Pending);
    assert_eq!(steps[3].status, PlanStepStatus::Other("skipped".into()));
    assert!(
        steps_from_update_steps(&json!({ "title": "Read file", "rawInput": { "steps": [] } }))
            .is_none()
    );
}
