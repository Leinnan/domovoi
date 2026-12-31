//! A subagent's tool calls, told twice: its transcript lists them all, with
//! no ids; over ACP only those that need an answer come, as
//! `<conversation id>:<call id>` in the parent's session (agy 1.5.16). Both
//! are one item of the subagent's thread.

#![expect(
    clippy::disallowed_types,
    reason = "a provider tool call's input, compared as it came"
)]

use serde_json::Value;

/// The subagent a tool call id names: a conversation's UUID before the colon,
/// other than the session's own.
pub fn child_of<'a>(session_id: &str, tool_call_id: &'a str) -> Option<&'a str> {
    let (child, call) = tool_call_id.split_once(':')?;
    (child.len() == 36
        && uuid::Uuid::try_parse(child).is_ok()
        && child != session_id
        && !call.is_empty())
    .then_some(child)
}

/// The fields that tell two calls of one tool apart, when both have them.
const TELLING: [&str; 6] = [
    "CommandLine",
    "Path",
    "AbsolutePath",
    "TargetFile",
    "Url",
    "Query",
];
/// Long values are cut in different places on their way here.
const COMPARED: usize = 1000;

fn same_call(name: &str, input: &Value, other: &Call) -> bool {
    let start = |v: &str| v.trim().chars().take(COMPARED).collect::<String>();
    name == other.name
        && TELLING.iter().all(
            |key| match (input[key].as_str(), other.input[key].as_str()) {
                (Some(a), Some(b)) => start(a) == start(b),
                _ => true,
            },
        )
}

struct Call {
    /// The item it is shown as.
    item: String,
    name: String,
    input: Value,
    /// Its id over ACP, once it came that way.
    live: Option<String>,
    /// The transcript told of it.
    listed: bool,
    /// How it ended over ACP, and whether with its output.
    ended: Option<(&'static str, bool)>,
}

/// One subagent's calls so far.
#[derive(Default)]
pub struct ChildCalls(Vec<Call>);

impl ChildCalls {
    /// The item for the call ACP names `id`.
    pub fn live(&mut self, id: &str, name: &str, input: &Value) -> String {
        if let Some(call) = self.0.iter().find(|c| c.live.as_deref() == Some(id)) {
            return call.item.clone();
        }
        if let Some(call) = self
            .0
            .iter_mut()
            .find(|c| c.live.is_none() && same_call(name, input, c))
        {
            call.live = Some(id.to_owned());
            return call.item.clone();
        }
        self.0.push(Call {
            item: id.to_owned(),
            name: name.to_owned(),
            input: input.clone(),
            live: Some(id.to_owned()),
            listed: false,
            ended: None,
        });
        id.to_owned()
    }

    /// The item for a call the transcript lists, `item` when it is a new one;
    /// and whether it is shown already.
    pub fn listed(&mut self, item: &str, name: &str, input: &Value) -> (String, bool) {
        if let Some(call) = self
            .0
            .iter_mut()
            .find(|c| !c.listed && same_call(name, input, c))
        {
            call.listed = true;
            return (call.item.clone(), true);
        }
        self.0.push(Call {
            item: item.to_owned(),
            name: name.to_owned(),
            input: input.clone(),
            live: None,
            listed: true,
            ended: None,
        });
        (item.to_owned(), false)
    }

    pub fn ended(&mut self, item: &str, status: &'static str, output: bool) {
        if let Some(call) = self.0.iter_mut().find(|c| c.item == item) {
            call.ended = Some((status, output));
        }
    }

    /// What is left to show when the transcript closes `item` as `status`:
    /// how it ended over ACP goes before what the transcript implies.
    /// `None` when all of it is shown.
    pub fn close<'a>(&self, item: &str, status: &'a str, output: bool) -> Option<&'a str>
    where
        'static: 'a,
    {
        match self.0.iter().find(|c| c.item == item).and_then(|c| c.ended) {
            Some((_, had_output)) if had_output || !output => None,
            Some((ended, _)) => Some(ended),
            None => Some(status),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SESSION: &str = "0b1f2a3c-1111-4222-8333-444455556666";
    const CHILD: &str = "9b1f2a3c-1111-4222-8333-444455556666";

    #[test]
    fn a_child_is_another_conversations_uuid() {
        assert_eq!(child_of(SESSION, &format!("{CHILD}:call_1")), Some(CHILD));
        assert_eq!(child_of(SESSION, &format!("{SESSION}:call_1")), None);
        assert_eq!(child_of(SESSION, &format!("{CHILD}:")), None);
        assert_eq!(child_of(SESSION, "call_1"), None);
        assert_eq!(child_of(SESSION, "mcp:call_1"), None);
    }

    #[test]
    fn a_call_told_twice_is_one_item_whichever_comes_first() {
        let run = |c: &str| json!({ "CommandLine": c });
        let mut calls = ChildCalls::default();
        assert_eq!(calls.live("c:1", "run_command", &run("ls")), "c:1");
        assert_eq!(
            calls.listed("s1:t0", "run_command", &run("pwd")),
            ("s1:t0".into(), false)
        );
        assert_eq!(
            calls.listed("s1:t1", "run_command", &run("ls")),
            ("c:1".into(), true)
        );
        assert_eq!(calls.live("c:2", "run_command", &run("pwd")), "s1:t0");
        // The same command again is another call.
        assert_eq!(calls.live("c:3", "run_command", &run("ls")), "c:3");
        assert_eq!(
            calls.listed("s2:t0", "run_command", &run("ls")),
            ("c:3".into(), true)
        );
        assert_eq!(
            calls.listed("s3:t0", "run_command", &run("ls")),
            ("s3:t0".into(), false)
        );
    }

    #[test]
    fn how_acp_said_it_ended_stands() {
        let mut calls = ChildCalls::default();
        let item = calls.live("c:1", "run_command", &json!({}));
        assert_eq!(calls.close(&item, "completed", false), Some("completed"));
        calls.ended(&item, "failed", false);
        assert_eq!(calls.close(&item, "completed", false), None);
        assert_eq!(calls.close(&item, "completed", true), Some("failed"));
        calls.ended(&item, "failed", true);
        assert_eq!(calls.close(&item, "completed", true), None);
    }
}
