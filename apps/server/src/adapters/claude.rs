//! What Claude Code's modes, options, tools and plans mean to a thread. Its
//! turns run in [`super::acp`], through its adapter ([`crate::claude_acp`]).

#![expect(
    clippy::disallowed_types,
    reason = "Claude Code's tool inputs and results"
)]

use super::TurnInput;
use super::turn::Work;
use domovoi_model::typed::{FileChangeDetail, ModelSelection, OptionValue, ProviderRequestKind};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

/// The CLI's permission mode: plan mode (look and propose, change nothing)
/// when the thread plans first, else the runtime mode's.
pub fn mode_for(input: &TurnInput) -> &'static str {
    thread_mode(&input.interaction_mode, &input.runtime_mode)
}

/// [`mode_for`] from the thread's two modes.
pub fn thread_mode(interaction_mode: &str, runtime_mode: &str) -> &'static str {
    if interaction_mode == "plan" {
        "plan"
    } else {
        permission_mode(runtime_mode)
    }
}

/// Claude's permission mode for a runtime mode. A mode this build does not
/// know asks before it acts: only full access itself skips permissions.
pub fn permission_mode(runtime_mode: &str) -> &'static str {
    match runtime_mode {
        "auto-accept-edits" => "acceptEdits",
        // Claude decides what is safe, and asks about the rest.
        "auto" => "auto",
        "full-access" => "bypassPermissions",
        _ => "default",
    }
}

/// The choice the selection makes for the first of its options named one of `ids`.
pub(super) fn chosen<'a>(model_selection: &'a ModelSelection, ids: &[&str]) -> Option<&'a str> {
    match &model_selection
        .options
        .as_ref()?
        .iter()
        .find(|option| ids.contains(&option.id.as_str()))?
        .value
    {
        OptionValue::Choice(choice) => Some(choice),
        OptionValue::Switch(_) => None,
    }
}

/// The effort that is asked for in the message, not set on the session.
pub(super) const ULTRATHINK: &str = "ultrathink";

/// Whether the selection turns the model's thinking on or off (its `thinking` option).
pub(super) fn thinking(model_selection: &ModelSelection) -> Option<bool> {
    model_selection.options.iter().flatten().find_map(|option| {
        match (option.id.as_str(), &option.value) {
            ("thinking", OptionValue::Switch(on)) => Some(*on),
            _ => None,
        }
    })
}

/// The model's id as Claude Code takes it: with a `[1m]` hint for the larger
/// context window, when the selection asks for that.
pub(super) fn model_id(model_selection: &ModelSelection) -> String {
    let model = model_selection.model.trim();
    if selected_window(model_selection) == Some(1_000_000) && !model.ends_with("[1m]") {
        format!("{model}[1m]")
    } else {
        model.to_owned()
    }
}

/// The label of option `id` when the picker offers it for `model`.
pub(super) fn offered_option(model: &str, id: &str) -> Option<String> {
    static MODELS: std::sync::LazyLock<Vec<domovoi_model::typed::ServerProviderModel>> =
        std::sync::LazyLock::new(|| {
            crate::defaults::providers()
                .remove(crate::providers::CLAUDE)
                .map(|entry| entry.models)
                .unwrap_or_default()
        });
    let model = MODELS.iter().find(|m| m.answers_to(model))?;
    let descriptors = model.capabilities.as_ref()?.option_descriptors.as_ref()?;
    let descriptor = descriptors.iter().find(|d| d.id() == Some(id))?;
    Some(descriptor.label().unwrap_or(id).to_owned())
}

/// Whether Claude Code would run `text` as a slash command.
fn is_command(text: &str) -> bool {
    text.trim_start().strip_prefix('/').is_some_and(|rest| {
        let name = rest.split(char::is_whitespace).next().unwrap_or_default();
        !name.is_empty() && !name.contains('/')
    })
}

/// Asks for Ultrathink where the selection does: a word at the start of the
/// message. A command stays as it is, or Claude Code would not run it.
pub(super) fn ask_ultrathink(model_selection: &ModelSelection, texts: &mut [String]) {
    if chosen(model_selection, &["effort", "reasoningEffort"]) != Some(ULTRATHINK) {
        return;
    }
    if let Some(text) = texts.first_mut()
        && !text.trim().is_empty()
        && !is_command(text)
        && !text.trim_start().starts_with("Ultrathink:")
    {
        *text = format!("Ultrathink:\n{text}");
    }
}

/// The context window the selection asks for (its `contextWindow` option).
fn selected_window(model_selection: &ModelSelection) -> Option<u64> {
    let v = chosen(model_selection, &["contextWindow"])?.to_ascii_lowercase();
    let (num, mult) = match v.strip_suffix('m') {
        Some(n) => (n, 1_000_000.0),
        None => (v.strip_suffix('k')?, 1_000.0),
    };
    num.parse::<f64>().ok().map(|n| (n * mult) as u64)
}

const MAX_PLAN_BYTES: u64 = 256 * 1024;

/// Where the Claude Code of the folder `config` writes its plans.
pub(super) async fn plans_directory(config: &Path, cwd: &Path) -> PathBuf {
    let config = cwd.join(config);
    let configured = async {
        let settings = tokio::fs::read(config.join("settings.json")).await.ok()?;
        let settings = serde_json::from_slice::<Value>(&settings).ok()?;
        Some(
            cwd.join(
                settings["plansDirectory"]
                    .as_str()
                    .filter(|s| !s.is_empty())?,
            ),
        )
    }
    .await;
    configured.unwrap_or_else(|| config.join("plans"))
}

/// Read only a confirmed plan write under Claude's plan directory.
pub(super) async fn plan_snapshot(directory: &Path, path: &Path) -> Option<(PathBuf, String)> {
    if !path.is_absolute() || path.extension().and_then(|s| s.to_str()) != Some("md") {
        return None;
    }
    let directory = tokio::fs::canonicalize(directory).await.ok()?;
    let path = tokio::fs::canonicalize(path).await.ok()?;
    if !path.starts_with(&directory) || !tokio::fs::metadata(&path).await.ok()?.is_file() {
        return None;
    }
    // No O_NOFOLLOW on Windows: a link put there since is refused here.
    #[cfg(windows)]
    if crate::util::is_link(&path) {
        return None;
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(&path).await.ok()?;
    if !file.metadata().await.ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_PLAN_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() as u64 > MAX_PLAN_BYTES {
        return None;
    }
    // A plan written on Windows has CRLF line endings: shown alike everywhere.
    let markdown = String::from_utf8(bytes).ok()?.replace("\r\n", "\n");
    let markdown = markdown.trim();
    (!markdown.is_empty()).then(|| (path, markdown.to_owned()))
}

pub(super) fn request_kind(tool: &str) -> ProviderRequestKind {
    match tool {
        "Bash" => ProviderRequestKind::Command,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ProviderRequestKind::FileChange,
        "Read" | "Glob" | "Grep" => ProviderRequestKind::FileRead,
        _ => ProviderRequestKind::Permission,
    }
}

/// Mirrors a completed Claude Code native `Artifact` publish/update call into
/// Domovoi's durable artifact store so it gets version history and instant
/// local preview alongside its hosted `claude.ai` link.
pub(super) fn capture_claude_artifact(
    thread_id: &str,
    turn_item_id: &str,
    tool_input: &Value,
    output: &str,
) {
    let action = tool_input["action"].as_str().unwrap_or("publish");
    if !matches!(action, "publish" | "create" | "update") {
        return;
    }
    let Some(state) = crate::state::STATE.get() else {
        return;
    };
    let Ok(Some(thread)) = state.store.app_thread(thread_id) else {
        return;
    };
    let hosted_url = extract_claude_artifact_url(output)
        .or_else(|| tool_input["url"].as_str().map(str::to_owned));
    let content = tool_input["content"].as_str().unwrap_or_default();
    if content.is_empty() && hosted_url.is_none() {
        return;
    }
    let title = tool_input["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Claude Code Artifact");
    let kind = if !content.is_empty() {
        tool_input["kind"]
            .as_str()
            .or(tool_input["type"].as_str())
            .unwrap_or("html")
    } else {
        "hosted"
    };
    let artifact_id = tool_input["id"].as_str().or_else(|| {
        hosted_url
            .as_deref()
            .and_then(|u| u.rsplit('/').next())
            .filter(|s| !s.is_empty())
    });
    let _ = crate::artifacts::upsert(
        &state.store,
        crate::artifacts::UpsertInput {
            id: artifact_id,
            thread_id,
            project_id: thread.project_id.as_str(),
            title,
            kind,
            language: tool_input["language"].as_str(),
            source_path: tool_input["path"].as_str(),
            hosted_url: hosted_url.as_deref(),
            run_id: None,
            turn_item_id: Some(turn_item_id),
            summary: tool_input["description"].as_str(),
            content,
        },
    );
}

fn extract_claude_artifact_url(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | '.'
            )
        });
        if cleaned.starts_with("https://claude.ai/")
            || cleaned.starts_with("https://www.claude.ai/")
        {
            return Some(cleaned.to_owned());
        }
    }
    None
}

/// A subagent's status from Claude's `task_notification` status.
pub fn task_status(status: Option<&str>) -> &'static str {
    match status {
        Some("stopped" | "killed") => "cancelled",
        Some("failed") => "failed",
        _ => "completed",
    }
}

/// The tool result Claude gives for a subagent it started in the background
/// (`run_in_background`): a receipt, not the agent's answer.
pub fn is_background_launch(output: &str) -> bool {
    output.trim_start().starts_with("Async agent launched")
}

/// The before and after an edit tool call shows as its diff: `Edit`'s
/// strings, a new file's content (`Write`), or `MultiEdit`'s edits one
/// after another.
fn edit_texts(tool: &str, input: &Value) -> Option<(String, String)> {
    match tool {
        "Write" => Some((String::new(), input["content"].as_str()?.to_owned())),
        "MultiEdit" => {
            let edits = input["edits"].as_array()?;
            let pick = |k: &str| {
                edits
                    .iter()
                    .filter_map(|e| e[k].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            (!edits.is_empty()).then(|| (pick("old_string"), pick("new_string")))
        }
        _ => Some((
            input["old_string"].as_str()?.to_owned(),
            input["new_string"].as_str()?.to_owned(),
        )),
    }
}

/// What a Claude tool call shows: `result` is its text and whether it
/// failed, `structured` Claude's `tool_use_result` (what the text leaves out:
/// an image's size, the tools a search loaded). An image's bytes are never
/// kept: the file it came from is named instead.
pub fn tool_work(
    name: &str,
    input: &Value,
    result: Option<(&str, bool)>,
    structured: &Value,
) -> Work {
    let failed = result.is_some_and(|(_, failed)| failed);
    match name {
        "Bash" => Work::Command {
            input: input["command"].as_str().unwrap_or_default().to_owned(),
            output: result.map(|(out, _)| {
                structured["returnCodeInterpretation"]
                    .as_str()
                    .filter(|_| out.trim().is_empty())
                    .unwrap_or(out)
                    .to_owned()
            }),
            exit_code: result.map(|(out, failed)| {
                out.lines()
                    .next()
                    .and_then(|line| line.strip_prefix("Exit code "))
                    .and_then(|code| code.trim().parse().ok())
                    .unwrap_or(i64::from(failed))
            }),
        },
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let path = input["file_path"]
                .as_str()
                .or(input["notebook_path"].as_str())
                .unwrap_or("file");
            let file_name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(path.to_owned());
            let operation = if name == "Write" { "add" } else { "update" };
            let changes = vec![FileChangeDetail {
                operation: operation.into(),
                path: path.to_owned(),
                old_path: None,
                file_type: None,
                mime_type: None,
            }];
            let error = result
                .filter(|_| failed)
                .map(|(out, _)| out.trim().to_owned())
                .filter(|e| !e.is_empty());
            Work::FileChange {
                file_name,
                changes,
                texts: edit_texts(name, input),
                patch: None,
                error,
            }
        }
        "Read" if structured["type"] == "image" => {
            let dims = &structured["file"]["dimensions"];
            let size = dims["originalWidth"]
                .as_u64()
                .zip(dims["originalHeight"].as_u64());
            let output =
                size.map_or_else(|| "Image".to_owned(), |(w, h)| format!("Image · {w}×{h}"));
            let path = input["file_path"].as_str().map(str::to_owned);
            Work::Tool {
                name: name.to_owned(),
                input: input.clone(),
                output: Some(Value::String(output)),
                viewed_image_path: path,
            }
        }
        "WebSearch" if !failed => {
            let patterns = input["query"]
                .as_str()
                .or_else(|| structured["query"].as_str())
                .into_iter()
                .map(str::to_owned)
                .collect();
            let results = structured["results"].as_array().map(|groups| {
                groups
                    .iter()
                    .flat_map(|entry| {
                        entry["content"]
                            .as_array()
                            .map_or(std::slice::from_ref(entry), Vec::as_slice)
                    })
                    .filter_map(|entry| {
                        let url = entry["url"].as_str()?.trim();
                        (!url.is_empty()).then(|| domovoi_model::typed::WebSearchResult {
                            title: entry["title"].as_str().map(str::to_owned),
                            url: Some(url.to_owned()),
                            snippet: entry["snippet"].as_str().map(str::to_owned),
                        })
                    })
                    .collect()
            });
            Work::WebSearch { patterns, results }
        }
        "ToolSearch"
            if structured["matches"].is_array()
                && result.is_some_and(|(out, _)| out.trim().is_empty()) =>
        {
            let matches: Vec<&str> = structured["matches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let output = if matches.is_empty() {
                "No matching tools".to_owned()
            } else {
                format!("Loaded {}", matches.join(", "))
            };
            Work::Tool {
                name: name.to_owned(),
                input: input.clone(),
                output: Some(Value::String(output)),
                viewed_image_path: None,
            }
        }
        _ => Work::Tool {
            name: name.to_owned(),
            input: input.clone(),
            output: result.map(|(out, _)| Value::String(out.to_owned())),
            viewed_image_path: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{edit_texts, selected_window, tool_work};
    use crate::adapters::turn::Work;

    #[test]
    fn tool_results_keep_what_their_text_leaves_out() {
        let image = json!({ "type": "image", "file": { "base64": "iVBOR", "type": "image/png", "dimensions": { "originalWidth": 256, "originalHeight": 128 } } });
        let Work::Tool {
            output,
            viewed_image_path,
            ..
        } = tool_work(
            "Read",
            &json!({ "file_path": "/tmp/a.png" }),
            Some(("", false)),
            &image,
        )
        else {
            panic!("a tool")
        };
        assert_eq!(
            (output, viewed_image_path.as_deref()),
            (Some(json!("Image · 256×128")), Some("/tmp/a.png")),
            "the file, never the base64"
        );
        let found =
            json!({ "matches": ["Monitor", "WebSearch"], "query": "select:Monitor,WebSearch" });
        let Work::Tool { output, .. } = tool_work(
            "ToolSearch",
            &json!({ "query": "select:Monitor,WebSearch" }),
            Some(("", false)),
            &found,
        ) else {
            panic!("a tool")
        };
        assert_eq!(output, Some(json!("Loaded Monitor, WebSearch")));
        let web = json!({ "results": [{ "content": [{ "title": "Rust", "url": "https://www.rust-lang.org/" }] }] });
        let Work::WebSearch { patterns, results } = tool_work(
            "WebSearch",
            &json!({ "query": "Rust" }),
            Some(("", false)),
            &web,
        ) else {
            panic!("a web search")
        };
        assert_eq!(patterns, ["Rust"]);
        let results = results.expect("results from Claude");
        assert_eq!(results[0].title.as_deref(), Some("Rust"));
        assert_eq!(
            results[0].url.as_deref(),
            Some("https://www.rust-lang.org/")
        );

        let Work::Command { exit_code, .. } = tool_work(
            "Bash",
            &json!({ "command": "cargo test" }),
            Some(("Exit code 101\nTests failed", true)),
            &serde_json::Value::Null,
        ) else {
            panic!("a command")
        };
        assert_eq!(exit_code, Some(101));
        let edit = json!({ "file_path": "/w/a.rs", "old_string": "x", "new_string": "y" });
        let Work::FileChange { error, .. } = tool_work(
            "Edit",
            &edit,
            Some(("String to replace not found in file.", true)),
            &serde_json::Value::Null,
        ) else {
            panic!("an edit")
        };
        assert_eq!(
            error.as_deref(),
            Some("String to replace not found in file.")
        );
        let Work::FileChange { error, .. } = tool_work(
            "Edit",
            &edit,
            Some(("The file has been updated.", false)),
            &serde_json::Value::Null,
        ) else {
            panic!("an edit")
        };
        assert_eq!(error, None);
    }

    #[test]
    fn a_selection_names_its_context_window() {
        let sel = |options: serde_json::Value| -> domovoi_model::typed::ModelSelection {
            serde_json::from_value(
                json!({ "instanceId": "claudeAgent", "model": "m", "options": options }),
            )
            .unwrap()
        };
        assert_eq!(
            selected_window(&sel(json!([{ "id": "contextWindow", "value": "1m" }]))),
            Some(1_000_000)
        );
        assert_eq!(
            selected_window(&sel(
                json!([{ "id": "fast", "value": true }, { "id": "contextWindow", "value": "200k" }])
            )),
            Some(200_000)
        );
        assert_eq!(
            selected_window(&sel(json!([{ "id": "contextWindow", "value": true }]))),
            None,
            "a switch is not a size"
        );
        assert_eq!(selected_window(&sel(json!([]))), None);
    }
    use serde_json::json;

    #[test]
    fn only_full_access_skips_permissions() {
        use super::{permission_mode, thread_mode};
        assert_eq!(permission_mode("approval-required"), "default");
        assert_eq!(permission_mode("auto-accept-edits"), "acceptEdits");
        assert_eq!(permission_mode("auto"), "auto");
        assert_eq!(permission_mode("full-access"), "bypassPermissions");
        assert_eq!(
            permission_mode("supervised"),
            "default",
            "a mode this build does not know asks"
        );
        assert_eq!(permission_mode(""), "default");
        assert_eq!(thread_mode("plan", "full-access"), "plan", "plan mode wins");
    }

    #[test]
    fn a_background_launch_receipt_is_not_an_answer() {
        assert!(super::is_background_launch(
            "Async agent launched successfully. (internal)\nagentId: a1"
        ));
        assert!(!super::is_background_launch(
            "The files are a.txt and b.txt."
        ));
    }

    #[test]
    fn every_edit_tool_shows_a_before_and_after() {
        assert_eq!(
            edit_texts("Edit", &json!({ "old_string": "a", "new_string": "b" })),
            Some(("a".into(), "b".into()))
        );
        assert_eq!(
            edit_texts("Write", &json!({ "content": "new file" })),
            Some((String::new(), "new file".into()))
        );
        let multi = json!({ "edits": [{ "old_string": "x", "new_string": "y" }, { "old_string": "p", "new_string": "q" }] });
        assert_eq!(
            edit_texts("MultiEdit", &multi),
            Some(("x\np".into(), "y\nq".into()))
        );
        assert_eq!(
            edit_texts("NotebookEdit", &json!({ "notebook_path": "n.ipynb" })),
            None
        );
    }

    #[test]
    fn a_selection_s_window_thinking_and_ultrathink_are_claude_s() {
        use super::{ModelSelection, Value, ask_ultrathink, model_id, offered_option, thinking};
        let sel = |model: &str, options: Value| -> ModelSelection {
            serde_json::from_value(
                json!({ "instanceId": "claudeAgent", "model": model, "options": options }),
            )
            .unwrap()
        };
        let wide = json!([{ "id": "contextWindow", "value": "1m" }]);
        assert_eq!(
            model_id(&sel("claude-opus-4-6", wide.clone())),
            "claude-opus-4-6[1m]"
        );
        assert_eq!(
            model_id(&sel("claude-opus-4-6[1m]", wide)),
            "claude-opus-4-6[1m]"
        );
        let usual = json!([{ "id": "contextWindow", "value": "200k" }]);
        assert_eq!(model_id(&sel("claude-opus-4-6", usual)), "claude-opus-4-6");
        assert_eq!(
            thinking(&sel("m", json!([{ "id": "thinking", "value": false }]))),
            Some(false)
        );
        assert_eq!(thinking(&sel("m", json!([]))), None);
        let ultra = sel("m", json!([{ "id": "effort", "value": "ultrathink" }]));
        let asked = |text: &str| {
            let mut texts = [text.to_owned()];
            ask_ultrathink(&ultra, &mut texts);
            texts[0].clone()
        };
        assert_eq!(asked("why?"), "Ultrathink:\nwhy?");
        assert_eq!(asked("/w/a.txt is wrong"), "Ultrathink:\n/w/a.txt is wrong");
        assert_eq!(asked("/review 7"), "/review 7");
        assert_eq!(asked("Ultrathink:\nwhy?"), "Ultrathink:\nwhy?");
        assert_eq!(
            offered_option("claude-opus-5-5", "fastMode").as_deref(),
            Some("Fast Mode")
        );
        assert_eq!(
            offered_option("opus", "ultracode").as_deref(),
            Some("Ultracode")
        );
        assert_eq!(offered_option("opus", "fastMode"), None);
        assert_eq!(offered_option("claude-haiku-5-5", "fastMode"), None);
    }
}
