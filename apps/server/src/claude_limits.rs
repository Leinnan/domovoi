//! A Claude account's usage limits as a running session of the native
//! driver reports them: Claude Code's `get_usage` control request, which
//! names the five-hour and weekly windows. Asked only of a session a turn
//! already started; Domovoi starts no Claude Code to ask it.

#![expect(clippy::disallowed_types, clippy::disallowed_macros, reason = "Claude Code's control requests and answers, in its format")]

use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(20);

/// `skip_behaviors`: only the limits, not the scan of local transcripts.
fn request() -> Value {
    json!({ "subtype": "get_usage", "skip_behaviors": true })
}

/// Keeps a `get_usage` answer (a control response's `response`) as the
/// instance's limits; an answer that doesn't say whether the account has
/// limits (a Claude Code without `get_usage`) changes nothing.
fn keep(instance: &str, answer: &Value) {
    if answer["subtype"] == "success" && answer["response"]["rate_limits_available"].is_boolean() {
        crate::usage_limits::set(instance, crate::usage_limits::claude_usage_limits(&answer["response"]));
    }
}

/// Asks a running session for the account's limits, in the background.
pub fn read_from(cli: Arc<crate::claude_cli::ClaudeCli>, instance: &str) {
    let instance = instance.to_owned();
    tokio::spawn(async move {
        if let Ok(Ok(answer)) = tokio::time::timeout(DEADLINE, cli.control(request())).await {
            keep(&instance, &answer);
        }
    });
}
