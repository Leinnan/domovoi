//! An MCP server's sign-in, asked for in the thread (`elicitation/create`
//! with `mode: "url"`): a question with the page to open. Claude Code waits
//! for the browser on this machine and goes on by itself once it returns; a
//! browser elsewhere ends on an address the user pastes as the answer.

#![expect(
    clippy::disallowed_types,
    reason = "the adapter's elicitation, read as it sends it"
)]

use crate::oauth_callback::{Expected, Problem, deliver};
use domovoi_model::typed::{QuestionOption, UserInputQuestion};
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long the page is good for: the adapter gives up then.
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
const DONE: &str = "done";
const NOT_NOW: &str = "not-now";
/// The question's id, which its answer is keyed by.
pub const QUESTION: &str = "sign_in";

pub struct McpSignIn {
    /// The JSON-RPC request the adapter waits on.
    pub request: Value,
    /// What the adapter calls it when it says it is done.
    pub id: String,
    message: String,
    url: String,
    asked: Instant,
}

/// What the user's answer means.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// They opened the page; the adapter sees when it is done.
    Opened,
    Declined,
    /// The address could not be used: ask again, saying this.
    Again(&'static str),
}

/// Whether an elicitation is such a sign-in.
pub fn is_one(method: &str, params: &Value) -> bool {
    method == "elicitation/create" && params["mode"] == "url"
}

impl McpSignIn {
    /// `None` for one without a web page to open.
    pub fn read(request: Value, params: &Value) -> Option<Self> {
        let text = |key: &str| {
            params[key]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let url = text("url").and_then(crate::adapters::acp::web_url)?;
        Some(Self {
            request,
            id: text("elicitationId")?.to_owned(),
            message: text("message")
                .unwrap_or("An MCP server asks you to sign in")
                .chars()
                .take(1024)
                .collect(),
            url,
            asked: Instant::now(),
        })
    }

    pub fn still_open(&self) -> bool {
        self.asked.elapsed() < OPEN_FOR
    }

    /// The question, after `problem` with the last answer.
    pub fn question(&self, problem: Option<&str>) -> UserInputQuestion {
        let site = url::Url::parse(&self.url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default();
        let paste = if Expected::of(&self.url).is_some() {
            " If your browser is on another device than the server, paste the address it ends on."
        } else {
            ""
        };
        let problem = problem.map(|p| format!("{p}\n\n")).unwrap_or_default();
        let option = |label: &str, value: &str, description: &str| QuestionOption {
            label: label.into(),
            description: description.into(),
            value: Some(value.into()),
            preview: None,
        };
        UserInputQuestion {
            id: QUESTION.into(),
            header: "Sign in".into(),
            question: format!(
                "{problem}{}. The page is on {site}; Claude goes on by itself once you are done.{paste}",
                self.message.trim_end_matches('.')
            ),
            options: vec![
                option("Done", DONE, "I signed in on the page"),
                option("Not Now", NOT_NOW, "Go on without this server"),
            ],
            multi_select: None,
            allow_custom_answer: Some(!paste.is_empty()),
            initial_answer: None,
            required: None,
            url: Some(self.url.clone()),
        }
    }

    /// Acts on what the user answered: a pasted address goes to Claude Code.
    pub async fn answered(&self, answer: Option<&str>) -> Answer {
        let pasted = match answer.map(str::trim) {
            None | Some("" | NOT_NOW | "Not Now") => return Answer::Declined,
            Some(DONE | "Done") => return Answer::Opened,
            Some(pasted) => pasted,
        };
        let Some(expected) = Expected::of(&self.url) else {
            return Answer::Again("This sign-in finishes in the browser alone.");
        };
        match expected.check(pasted) {
            Ok(url) => match deliver(&url).await {
                Some(200..=399) => Answer::Opened,
                _ => Answer::Again("Claude Code did not take that address."),
            },
            Err(Problem::Foreign) => Answer::Again("That address does not belong to this sign-in."),
            Err(Problem::NoAnswer) => Answer::Again("That address carries no sign-in answer."),
            Err(Problem::TooLong | Problem::Unreadable) => {
                Answer::Again("Paste the whole address the browser ended on.")
            }
        }
    }
}
