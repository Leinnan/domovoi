use super::*;
use domovoi_model::typed::ScheduledTask;

fn stored(schedule: serde_json::Value) -> ScheduledTask {
    serde_json::from_value(serde_json::json!({
        "id": "task-1", "title": "On push", "prompt": "Review", "enabled": true,
        "schedule": schedule, "projectId": "p1", "threadId": null,
        "workspaceStrategy": { "type": "root" },
        "modelSelection": { "instanceId": "codex", "model": "gpt-6" },
        "runtimeMode": "full-access", "interactionMode": "default",
        "createdBy": "user", "creationSource": "web",
        "createdAt": "2026-12-01T00:00:00.000Z", "updatedAt": "2026-12-01T00:00:00.000Z",
        "nextRunAt": null, "lastRunAt": null, "lastRunStatus": "never",
        "lastRunError": null, "runCount": 0
    }))
    .expect("a task")
}

fn blank() -> ScheduledTaskSchedule {
    edited_schedule(&crate::app::ScheduledTaskEdit {
        schedule_kind: "webhook".into(),
        ..Default::default()
    })
    .expect("a webhook schedule")
}

#[test]
fn an_edited_webhook_keeps_its_signature_and_settings() {
    let tasks = [stored(serde_json::json!({
        "type": "webhook",
        "signature": { "header": "x-hub-signature-256", "encoding": "hex", "prefix": "sha256=" },
        "maxDeliveryAgeMinutes": 30,
        "dedupe": { "replayKey": "{{body.id}}" },
    }))];
    let kept = kept_webhook(blank(), "task-1", &tasks);
    assert_eq!(kept, tasks[0].schedule);
    let sent = serde_json::to_value(&kept).expect("json");
    assert_eq!(sent["signature"]["header"], "x-hub-signature-256");
    assert_eq!(sent["maxDeliveryAgeMinutes"], 30);
    assert!(
        sent["signature"].get("secret").is_none(),
        "no secret goes back"
    );
}

#[test]
fn a_new_or_changed_webhook_starts_plain() {
    let tasks = [stored(
        serde_json::json!({ "type": "interval", "everyMs": 60000 }),
    )];
    assert_eq!(kept_webhook(blank(), "task-1", &tasks), blank());
    assert_eq!(kept_webhook(blank(), "", &tasks), blank());
}
