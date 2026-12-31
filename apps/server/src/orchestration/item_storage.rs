//! Bounds what individual tool and command items can store in SQLite, and
//! shrinks settled pre-compaction tool payloads when opt-in retention runs.

#![expect(
    clippy::disallowed_types,
    reason = "a dynamic tool's input and output, which the schema leaves open"
)]

use domovoi_model::typed::TurnItem;
use serde_json::Value;

/// Maximum UTF-8 bytes kept per string inside a stored `command_execution` or
/// `dynamic_tool` item (head and tail are preserved so verdicts stay intact).
pub const MAX_STORED_TEXT_BYTES: usize = 128 * 1024;
/// Maximum UTF-8 bytes kept for inputs/command output once expired by retention.
pub const MAX_EXPIRED_TEXT_BYTES: usize = 4 * 1024;
/// Headroom reserved for `\n[N characters removed]\n`.
const REMOVED_MARKER_BUDGET: usize = 64;
const MAX_DEPTH: usize = 32;

/// Keeps the start and end of `text` within `max_bytes`, snapping to UTF-8
/// boundaries. Returns `None` when `text` already fits (making repeat calls a
/// no-op).
pub fn keep_ends(text: &str, max_bytes: usize) -> Option<String> {
    if text.len() <= max_bytes {
        return None;
    }
    let side = max_bytes.saturating_sub(REMOVED_MARKER_BUDGET) / 2;
    let head_end = text.floor_char_boundary(side);
    let tail_start = text.ceil_char_boundary(text.len().saturating_sub(side));
    if head_end >= tail_start {
        return None;
    }
    let removed = text[head_end..tail_start].chars().count();
    let marker = format!("\n[{removed} characters removed]\n");
    let mut out = String::with_capacity(head_end + marker.len() + (text.len() - tail_start));
    out.push_str(&text[..head_end]);
    out.push_str(&marker);
    out.push_str(&text[tail_start..]);
    Some(out)
}

fn is_image_part(map: &serde_json::Map<String, Value>) -> bool {
    map.get("type").and_then(Value::as_str) == Some("image")
        && (map.contains_key("data") || map.contains_key("blob"))
}

fn is_mcp_app_output(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|map| map.contains_key("_mcpApp") || map.contains_key("mcpApp"))
}

fn cap_value(value: &mut Value, max_bytes: usize, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    match value {
        Value::String(text) => match keep_ends(text, max_bytes) {
            Some(capped) => {
                *text = capped;
                true
            }
            None => false,
        },
        Value::Array(entries) => {
            let mut changed = false;
            for entry in entries {
                changed |= cap_value(entry, max_bytes, depth + 1);
            }
            changed
        }
        Value::Object(map) => {
            if is_image_part(map) {
                return false;
            }
            let mut changed = false;
            for entry in map.values_mut() {
                changed |= cap_value(entry, max_bytes, depth + 1);
            }
            changed
        }
        _ => false,
    }
}

/// Bounds oversized strings inside `command_execution` and `dynamic_tool`
/// items before writing them to SQLite. Returns `true` if `item` was modified.
pub fn cap_tool_item_for_storage(item: &mut TurnItem) -> bool {
    match item {
        TurnItem::CommandExecution(cmd) => {
            let mut changed = false;
            if let Some(capped) = keep_ends(&cmd.input, MAX_STORED_TEXT_BYTES) {
                cmd.input = capped;
                changed = true;
            }
            if let Some(output) = &mut cmd.output
                && let Some(capped) = keep_ends(output, MAX_STORED_TEXT_BYTES)
            {
                *output = capped;
                changed = true;
            }
            changed
        }
        TurnItem::DynamicTool(tool) => {
            if tool.output.as_ref().is_some_and(is_mcp_app_output) {
                return false;
            }
            let mut changed = false;
            if let Some(input) = &mut tool.input {
                changed |= cap_value(input, MAX_STORED_TEXT_BYTES, 0);
            }
            if let Some(output) = &mut tool.output {
                changed |= cap_value(output, MAX_STORED_TEXT_BYTES, 0);
            }
            changed
        }
        _ => false,
    }
}

/// Best-effort failure signal preserved before truncating command output that
/// did not record an explicit exit code.
fn output_looks_failed(output: &str) -> bool {
    let tail_start = output.ceil_char_boundary(output.len().saturating_sub(1024));
    let tail = output[tail_start..].to_ascii_lowercase();
    for marker in ["exited with exit code ", "exit code ", "exit status "] {
        if let Some(idx) = tail.rfind(marker) {
            let rest = &tail[idx + marker.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(code) = digits.parse::<i64>() {
                return code != 0;
            }
        }
    }
    false
}

/// Shrinks a settled pre-compaction `command_execution` or `dynamic_tool` item
/// down to what timeline summaries and failure badges need. Returns `true` if
/// `item` was modified.
pub fn expire_tool_item_output(item: &mut TurnItem) -> bool {
    match item {
        TurnItem::CommandExecution(cmd) => {
            let mut changed = false;
            if cmd.exit_code.is_none()
                && cmd.output_indicates_failure != Some(true)
                && cmd.output.as_deref().is_some_and(output_looks_failed)
            {
                cmd.output_indicates_failure = Some(true);
                changed = true;
            }
            if let Some(capped) = keep_ends(&cmd.input, MAX_EXPIRED_TEXT_BYTES) {
                cmd.input = capped;
                changed = true;
            }
            if let Some(output) = &mut cmd.output
                && let Some(capped) = keep_ends(output, MAX_EXPIRED_TEXT_BYTES)
            {
                *output = capped;
                changed = true;
            }
            changed
        }
        TurnItem::DynamicTool(tool) => {
            if tool.output_expired == Some(true) {
                return false;
            }
            let mut changed = false;
            if let Some(input) = &mut tool.input {
                changed |= cap_value(input, MAX_EXPIRED_TEXT_BYTES, 0);
            }
            if let Some(output) = tool.output.take() {
                let is_error = output
                    .as_object()
                    .and_then(|map| map.get("isError"))
                    .and_then(Value::as_bool);
                tool.output = is_error.map(|flag| {
                    let mut obj = serde_json::Map::new();
                    obj.insert("isError".into(), Value::Bool(flag));
                    Value::Object(obj)
                });
                tool.output_expired = Some(true);
                changed = true;
            }
            changed
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keep_ends_preserves_utf8_bounds_and_is_idempotent() {
        let mut text = "a".repeat(MAX_STORED_TEXT_BYTES / 2);
        text.push_str(&"é".repeat(10_000));
        text.push_str(&"z".repeat(MAX_STORED_TEXT_BYTES / 2));
        let capped = keep_ends(&text, MAX_STORED_TEXT_BYTES).expect("capped");
        assert!(capped.len() <= MAX_STORED_TEXT_BYTES);
        assert!(capped.starts_with("aaaa"));
        assert!(capped.ends_with("zzzz"));
        assert!(capped.contains("characters removed"));
        assert_eq!(keep_ends(&capped, MAX_STORED_TEXT_BYTES), None);
    }

    #[test]
    fn dynamic_tool_cap_skips_image_parts_and_mcp_app_output() {
        let huge = "x".repeat(MAX_STORED_TEXT_BYTES + 50_000);
        let mut item: TurnItem = serde_json::from_value(json!({
            "type": "dynamic_tool", "id": "i1", "threadId": "t1", "ordinal": 1,
            "status": "completed", "updatedAt": "2026-01-01T00:00:00.000Z",
            "toolName": "mcp__x__shot",
            "input": { "payload": huge },
            "output": {
                "content": [
                    { "type": "image", "mimeType": "image/png", "data": huge },
                    { "type": "text", "text": huge }
                ]
            }
        }))
        .unwrap();
        assert!(cap_tool_item_for_storage(&mut item));
        let TurnItem::DynamicTool(tool) = &item else {
            panic!("dynamic_tool");
        };
        assert!(
            tool.input.as_ref().unwrap()["payload"]
                .as_str()
                .unwrap()
                .len()
                <= MAX_STORED_TEXT_BYTES
        );
        let content = tool.output.as_ref().unwrap()["content"].as_array().unwrap();
        assert_eq!(content[0]["data"].as_str().unwrap().len(), huge.len());
        assert!(content[1]["text"].as_str().unwrap().len() <= MAX_STORED_TEXT_BYTES);
        assert!(!cap_tool_item_for_storage(&mut item));
    }

    #[test]
    fn expire_preserves_failure_signal_and_marks_dynamic_tool_expired() {
        let mut cmd: TurnItem = serde_json::from_value(json!({
            "type": "command_execution", "id": "c1", "threadId": "t1", "ordinal": 1,
            "status": "completed", "updatedAt": "2026-01-01T00:00:00.000Z",
            "input": "make",
            "output": format!("{}exited with exit code 2", "line\n".repeat(4_000))
        }))
        .unwrap();
        assert!(expire_tool_item_output(&mut cmd));
        let TurnItem::CommandExecution(c) = &cmd else {
            panic!("command");
        };
        assert_eq!(c.output_indicates_failure, Some(true));
        assert!(c.output.as_ref().unwrap().len() <= MAX_EXPIRED_TEXT_BYTES);
        assert!(!expire_tool_item_output(&mut cmd));

        let mut tool: TurnItem = serde_json::from_value(json!({
            "type": "dynamic_tool", "id": "d1", "threadId": "t1", "ordinal": 2,
            "status": "completed", "updatedAt": "2026-01-01T00:00:00.000Z",
            "toolName": "read",
            "input": { "content": "y".repeat(20_000) },
            "output": { "isError": true, "text": "z".repeat(20_000) }
        }))
        .unwrap();
        assert!(expire_tool_item_output(&mut tool));
        let TurnItem::DynamicTool(t) = &tool else {
            panic!("tool");
        };
        assert_eq!(t.output_expired, Some(true));
        assert_eq!(t.output, Some(json!({ "isError": true })));
        assert!(!expire_tool_item_output(&mut tool));
    }
}
