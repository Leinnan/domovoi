//! Advisory activity inferred from a recognized foreground terminal program.

use serde::Serialize;
#[cfg(unix)]
use std::collections::HashMap;

#[cfg_attr(
    not(unix),
    allow(
        dead_code,
        reason = "foreground process groups are only sampled on Unix"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Agent {
    ClaudeCode,
    Codex,
}

#[cfg_attr(
    not(unix),
    allow(
        dead_code,
        reason = "foreground process groups are only sampled on Unix"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Activity {
    Unknown,
    Idle,
    Working,
    NeedsInput,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Presence {
    pub(super) agent: Agent,
    pub(super) activity: Activity,
    pub(super) revision: u64,
}

impl Presence {
    pub(super) fn to_model(self) -> domovoi_model::typed::TerminalAgent {
        let agent = match self.agent {
            Agent::ClaudeCode => "claudeCode",
            Agent::Codex => "codex",
        };
        let activity = match self.activity {
            Activity::Unknown => "unknown",
            Activity::Idle => "idle",
            Activity::Working => "working",
            Activity::NeedsInput => "needsInput",
            Activity::Finished => "finished",
        };
        domovoi_model::typed::TerminalAgent {
            agent: agent.to_owned(),
            activity: activity.to_owned(),
            revision: self.revision,
        }
    }
}

#[derive(Default)]
pub(super) struct ScreenMetadata {
    pub(super) title: Option<String>,
    pub(super) cwd: Option<String>,
    /// Cursor-position replies collected while output was processed, to be
    /// written to the PTY afterwards.
    pub(super) replies: Vec<Vec<u8>>,
}

/// Replies still owed to the shell: enough for a program that asks in a
/// tight loop, few enough that a runaway one is not answered forever.
const MAX_PENDING_REPLIES: usize = 8;

impl ScreenMetadata {
    /// The replies collected so far, leaving none behind.
    pub(super) fn take_replies(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.replies)
    }
}

impl vt100::Callbacks for ScreenMetadata {
    fn set_window_title(&mut self, _screen: &mut vt100::Screen, title: &[u8]) {
        self.title = clean(title, 128);
    }

    /// The standard cursor-position request (`ESC[6n`) reaches this callback
    /// because vt100 doesn't answer device-status queries itself. Programs
    /// like Atuin wait for the reply, so it is captured here — with the
    /// cursor as the request saw it, everything before it already applied —
    /// and the pump writes it to the PTY. Windows sessions are ConPTY, which
    /// answers the shell's own queries and whose startup query
    /// `AnswerCursorQuery` handles; a second answer would confuse it.
    #[allow(unused_variables, reason = "the reply path is skipped on ConPTY hosts")]
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if cfg!(windows)
            || i1.is_some()
            || i2.is_some()
            || c != 'n'
            || params.len() != 1
            || params[0] != [6u16]
        {
            return;
        }
        let (row, col) = screen.cursor_position();
        if self.replies.len() < MAX_PENDING_REPLIES {
            self.replies
                .push(format!("\x1b[{};{}R", row + 1, col + 1).into_bytes());
        }
    }

    fn unhandled_osc(&mut self, _screen: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"7", cwd] = params
            && let Ok(uri) = std::str::from_utf8(cwd)
            && uri.len() <= 4096
            && let Ok(url) = url::Url::parse(uri)
            && url.scheme() == "file"
            && let Ok(path) = url.to_file_path()
        {
            self.cwd = clean(path.to_string_lossy().as_bytes(), 1024);
        }
    }
}

fn clean(bytes: &[u8], limit: usize) -> Option<String> {
    let text: String = String::from_utf8_lossy(bytes)
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(unix)]
pub(super) fn is_agent(command: &str) -> Option<Agent> {
    match command.rsplit('/').next()? {
        "claude" => Some(Agent::ClaudeCode),
        "codex" => Some(Agent::Codex),
        _ => None,
    }
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
pub(super) struct Foreground {
    pub(super) agent: Agent,
    pub(super) native_session: Option<String>,
}

#[cfg(unix)]
impl Foreground {
    pub(super) fn driver(&self) -> &'static str {
        match self.agent {
            Agent::ClaudeCode => "claudeAgent",
            Agent::Codex => "codex",
        }
    }
}

#[cfg(unix)]
fn resumed_session(
    agent: Agent,
    mut args: impl Iterator<Item = impl AsRef<str>>,
) -> Option<String> {
    let expected = match agent {
        Agent::ClaudeCode => "--resume",
        Agent::Codex => "resume",
    };
    let executable = args.next()?;
    if is_agent(executable.as_ref()) != Some(agent) || args.next()?.as_ref() != expected {
        return None;
    }
    let id = args.next()?;
    uuid::Uuid::parse_str(id.as_ref()).ok()?;
    Some(id.as_ref().to_owned())
}

#[cfg(unix)]
pub(super) fn groups(output: &str) -> HashMap<i32, Foreground> {
    let mut candidates = HashMap::new();
    let mut ambiguous = std::collections::HashSet::new();
    for line in output.lines() {
        let mut columns = line.split_whitespace();
        let Some(group) = columns.next().and_then(|group| group.parse::<i32>().ok()) else {
            continue;
        };
        let Some(agent) = columns.next().and_then(is_agent) else {
            continue;
        };
        let native_session = resumed_session(agent, columns);
        let next = Foreground {
            agent,
            native_session,
        };
        if let Some(previous) = candidates.insert(group, next)
            && candidates.get(&group) != Some(&previous)
        {
            ambiguous.insert(group);
        }
    }
    candidates.retain(|group, _| !ambiguous.contains(group));
    candidates
}

#[cfg(unix)]
pub(super) fn classify(agent: Agent, contents: &str, prior: Option<Activity>) -> Activity {
    let bottom: Vec<_> = contents.lines().rev().take(10).map(str::trim).collect();
    let approval = match agent {
        Agent::ClaudeCode => bottom.iter().any(|line| *line == "Do you want to proceed?"),
        Agent::Codex => bottom
            .iter()
            .any(|line| line.starts_with("Would you like to run the following command?")),
    };
    if approval
        && bottom
            .iter()
            .any(|line| line.contains("1.") && line.contains("Yes"))
    {
        return Activity::NeedsInput;
    }
    if bottom.iter().any(|line| line.contains("esc to interrupt")) {
        return Activity::Working;
    }
    let prompt = match agent {
        Agent::ClaudeCode => "❯",
        Agent::Codex => "›",
    };
    if bottom.iter().any(|line| line.starts_with(prompt))
        && bottom.iter().any(|line| line.contains("? for shortcuts"))
    {
        return match prior {
            Some(Activity::Working | Activity::Finished) => Activity::Finished,
            _ => Activity::Idle,
        };
    }
    Activity::Unknown
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn classifies_confirmed_prompt_shapes_without_marking_startup_done() {
        let ready = "› Ask a question\n? for shortcuts";
        assert_eq!(classify(Agent::Codex, ready, None), Activity::Idle);
        assert_eq!(
            classify(Agent::Codex, ready, Some(Activity::Working)),
            Activity::Finished
        );
        assert_eq!(
            classify(Agent::ClaudeCode, "Do you want to proceed?", None),
            Activity::Unknown
        );
        assert_eq!(
            classify(Agent::ClaudeCode, "Do you want to proceed?\n❯ 1. Yes", None),
            Activity::NeedsInput
        );
    }
}

// The reply itself is skipped on Windows (ConPTY answers its own queries),
// so these tests only apply where the host is the one answering.
#[cfg(all(test, not(windows)))]
mod cursor_reply_tests {
    use super::*;
    use std::num::NonZeroU16;

    fn parser() -> vt100::Parser<ScreenMetadata> {
        vt100::Parser::new_with_callbacks(
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(100).unwrap(),
            0,
            ScreenMetadata::default(),
        )
    }

    #[test]
    fn a_query_is_answered_with_the_cursor_the_request_saw() {
        let mut host = parser();
        host.process(b"\x1b[12;40H\x1b[6n");
        // The cursor moved to row 12, column 40 (one-based); that is what
        // the report says back.
        assert_eq!(
            host.callbacks_mut().take_replies(),
            [b"\x1b[12;40R".to_vec()]
        );
        // A reply is owed once: taking it empties the queue.
        assert!(host.callbacks_mut().take_replies().is_empty());
    }

    #[test]
    fn an_unmoved_cursor_answers_from_the_home_position() {
        let mut host = parser();
        host.process(b"\x1b[6n");
        assert_eq!(host.callbacks_mut().take_replies(), [b"\x1b[1;1R".to_vec()]);
    }

    #[test]
    fn a_query_at_the_right_edge_answers_the_last_column() {
        let mut host = parser();
        host.process(b"\x1b[1;100H\x1b[6n");
        assert_eq!(
            host.callbacks_mut().take_replies(),
            [b"\x1b[1;100R".to_vec()]
        );
    }

    #[test]
    fn a_query_split_across_output_reads_is_answered_once() {
        let mut host = parser();
        host.process(b"\x1b[12;4");
        assert!(host.callbacks_mut().take_replies().is_empty());
        host.process(b"0H\x1b[6n");
        assert_eq!(
            host.callbacks_mut().take_replies(),
            [b"\x1b[12;40R".to_vec()]
        );
    }

    #[test]
    fn repeated_queries_in_one_chunk_are_each_answered() {
        let mut host = parser();
        host.process(b"\x1b[6n\x1b[6n");
        assert_eq!(
            host.callbacks_mut().take_replies(),
            [b"\x1b[1;1R".to_vec(), b"\x1b[1;1R".to_vec()]
        );
    }

    #[test]
    fn only_the_standard_cursor_request_is_answered() {
        let mut host = parser();
        // `ESC[5n` is a different status report, `ESC[?6n` the extended
        // cursor request, `m` a style rather than a query at all.
        host.process(b"\x1b[5n\x1b[?6n\x1b[1;31m");
        assert!(host.callbacks_mut().take_replies().is_empty());
    }

    #[test]
    fn a_runaway_querier_is_capped() {
        let mut host = parser();
        host.process(&b"\x1b[6n".repeat(20));
        assert_eq!(
            host.callbacks_mut().take_replies().len(),
            MAX_PENDING_REPLIES
        );
    }
}
