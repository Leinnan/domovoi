//! `git.generateCommitMessage`: a commit message drafted when someone asks for
//! one, by the model the `commitMessageModelSelection` setting names.
//!
//! The model sees what the commit would hold, worked out in a temporary index:
//! asking stages nothing. It runs in an empty folder with no tools, so it
//! cannot change the checkout either. Nothing stands in for the chosen model:
//! without one, or when it can't be used, the answer says what to do.

use super::{
    Failure, git_ok_on, manager_error, stage_on, status_details, tidy_description,
    writing_instructions,
};
use crate::model_services;
use crate::state::AppState;
use crate::text_gen::{self, TextGenerationError, own_error};
use crate::vcs_ops::GitCommandError;
use domovoi_model::typed::{
    GitGenerateCommitMessageInput, GitGenerateCommitMessageResult, ModelSelection, ModelServiceRef,
    ServerProvider, ServerProviderState, TextGenerationModelSelection,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

const OPERATION: &str = "generateCommitMessage";
const WHERE: &str = "Settings → Source control";

/// A copy of the checkout's index, gone when dropped.
struct DraftIndex(PathBuf);

impl Drop for DraftIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        // What a `git add` that was stopped leaves beside it.
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

impl DraftIndex {
    async fn copy_of(cwd: &str) -> Result<Self, Failure> {
        let args = ["rev-parse", "--path-format=absolute", "--git-path", "index"];
        let path = git_ok_on(None, "GitVcsDriver.prepareCommitContext", cwd, &args).await?;
        let copy = DraftIndex(
            std::env::temp_dir().join(format!("domovoi-draft-index-{}", crate::util::new_uuid())),
        );
        match std::fs::copy(crate::util::without_line_ending(&path), &copy.0) {
            Ok(_) => Ok(copy),
            // Nothing was ever staged here: git starts one.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(copy),
            Err(e) => Err(manager_error(
                OPERATION,
                cwd,
                format!("The repository's index could not be read: {e}"),
            )),
        }
    }
}

/// The summary and patch of what a commit of `paths` (or of everything) would
/// hold; `None` when that is nothing.
async fn changes(cwd: &str, paths: Option<&[String]>) -> Result<Option<(String, String)>, Failure> {
    if paths.is_some_and(<[String]>::is_empty) {
        return Ok(None);
    }
    let index = DraftIndex::copy_of(cwd).await?;
    let index: &Path = &index.0;
    if !stage_on(Some(index), cwd, paths).await? {
        return Ok(None);
    }
    let summary = diff(index, cwd, "--stat", paths).await?;
    let patch = diff(index, cwd, "--patch", paths).await?;
    Ok(Some((summary, patch)))
}

async fn diff(
    index: &Path,
    cwd: &str,
    format: &str,
    paths: Option<&[String]>,
) -> Result<String, GitCommandError> {
    let mut args = vec![
        "--literal-pathspecs",
        "diff",
        "--cached",
        format,
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--",
    ];
    args.extend(paths.into_iter().flatten().map(String::as_str));
    git_ok_on(Some(index), "GitVcsDriver.prepareCommitContext", cwd, &args).await
}

/// Why the agent's own `chosen` model can't be asked, as far as the server's
/// provider list (`provider`, its entry) says. `on_service`: the entry speaks
/// of a model service the agent runs on by default, not of its own sign-in.
fn unavailable(
    chosen: &ModelSelection,
    provider: Option<&ServerProvider>,
    label: &str,
    on_service: bool,
) -> Option<String> {
    let Some(provider) = provider else {
        return Some(format!(
            "{label} is not available on this server. Choose another commit message model in {WHERE}."
        ));
    };
    if provider.status == ServerProviderState::Error && !on_service {
        let why = provider
            .message
            .clone()
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| format!("{label} is not ready."));
        return Some(format!(
            "{why} Fix that, or choose another commit message model in {WHERE}."
        ));
    }
    let offered = provider
        .models
        .iter()
        .any(|m| m.model_service.is_none() && m.answers_to(&chosen.model));
    (!offered).then(|| {
        format!(
            "{label} no longer offers {}. Choose another commit message model in {WHERE}.",
            chosen.model
        )
    })
}

/// The chosen model, checked to be one that can be asked now, and the service
/// it is on when that is not the agent's own.
async fn chosen_model(
    state: &AppState,
    chosen: Option<ModelSelection>,
) -> Result<(ModelSelection, Option<ModelServiceRef>), String> {
    let chosen = chosen.ok_or_else(|| format!("Choose a commit message model in {WHERE}."))?;
    let instance = chosen.instance_id.as_str();
    let label = crate::provider_switch::label(instance);
    if let Some(off) = crate::provider_switch::of(instance).message(&label) {
        return Err(format!(
            "{off} Turn it on, or choose another commit message model in {WHERE}."
        ));
    }
    let driver = crate::orchestration::commands::driver_for_instance(instance);
    // A selection that names no service means the agent's own, and never the
    // default service: that would be another model's bill.
    let service = chosen.model_service.clone().filter(|s| !s.is_native());
    let userdata = &state.paths.userdata;
    if let Some(service) = &service {
        let resolved = model_services::at(userdata)
            .snapshot()?
            .file
            .find(&service.id)
            .map(|stored| (stored.label.clone(), stored.revision));
        match resolved {
            Some((name, revision)) if revision != service.revision => {
                return Err(format!(
                    "{name}'s address has changed since it was chosen for commit messages. Choose the model again in {WHERE}."
                ));
            }
            None => {
                return Err(format!(
                    "The model service chosen for commit messages has been removed. Choose another model in {WHERE}."
                ));
            }
            Some(_) => {}
        }
        model_services::resolve(userdata, service, &driver, &chosen.model)
            .map_err(|why| format!("{why} Commit messages are set up in {WHERE}."))?;
    } else {
        let on_service =
            model_services::default_for(userdata, &driver).is_some_and(|s| !s.is_native());
        // Probes the agents when nothing has asked for them since the start.
        let provider = state
            .providers
            .snapshot()
            .await
            .into_iter()
            .find(|p| p.instance_id.as_str() == instance);
        if let Some(why) = unavailable(&chosen, provider.as_ref(), &label, on_service) {
            return Err(why);
        }
    }
    Ok((chosen, service))
}

/// The message in the model's answer, if it is one.
fn read_answer(answer: &Value) -> Option<GitGenerateCommitMessageResult> {
    let subject = answer.get("subject")?.as_str()?.trim();
    if subject.contains(['\n', '\r']) {
        return None;
    }
    let subject = subject.trim_end_matches('.').trim_end();
    if subject.is_empty() {
        return None;
    }
    let description = match answer.get("description") {
        None | Some(Value::Null) => String::new(),
        Some(description) => tidy_description(description.as_str()?),
    };
    Some(GitGenerateCommitMessageResult {
        subject: subject.to_owned(),
        description,
    })
}

/// The failure as a person may read it: what a CLI or a provider printed goes
/// to the log, and a sentence of our own stands in for it.
fn presentable(failed: TextGenerationError, label: &str) -> TextGenerationError {
    if failed.own_words {
        return failed;
    }
    tracing::warn!("{label} wrote no commit message: {}", failed.detail);
    let why = match crate::failover::classify_usage_limit_error(&failed.detail) {
        Some(_) => format!(
            "{label} has reached its usage limit. Try again later, or write the message yourself."
        ),
        None => format!(
            "{label} could not write a commit message. Try again, or write it yourself. The server's log has the details."
        ),
    };
    own_error(OPERATION, why)
}

pub(super) async fn generate(
    state: &AppState,
    input: GitGenerateCommitMessageInput,
) -> Result<GitGenerateCommitMessageResult, Failure> {
    let cwd = input.cwd.as_str();
    let status = status_details(cwd).await?;
    let settings = state.settings.read().await.clone();
    let selection = settings.commit_message_model_selection.clone().flatten();
    let (chosen, service) = chosen_model(state, selection)
        .await
        .map_err(|why| own_error(OPERATION, why))?;
    let Some((summary, patch)) = changes(cwd, input.file_paths.as_deref()).await? else {
        return Err(manager_error(
            OPERATION,
            cwd,
            "There are no changes to write a commit message for.",
        ));
    };
    let label = crate::provider_switch::label(chosen.instance_id.as_str());
    let request = text_gen::Request {
        operation: OPERATION,
        cwd: None,
        prompt: text_gen::commit_message_prompt(
            status.branch.as_deref(),
            &summary,
            &patch,
            writing_instructions(&settings).as_deref(),
        ),
        model: TextGenerationModelSelection {
            instance_id: Some(chosen.instance_id),
            model: Some(chosen.model),
            options: chosen.options,
        },
        model_backend: service.as_ref().map_or_else(
            model_services::claude::anthropic_binding,
            model_services::claude::binding_of,
        ),
        investigate: false,
        attended: true,
        plan_allowed: false,
    };
    let answer: Value = text_gen::generate_draft(request, service)
        .await
        .map_err(|failed| presentable(failed, &label))?;
    read_answer(&answer).ok_or_else(|| {
        own_error(
            OPERATION,
            format!(
                "{label} did not answer with a usable commit message. Try again, or write it yourself."
            ),
        )
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::super::git;
    use super::*;
    use serde_json::json;

    struct Repo(PathBuf);

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Repo {
        async fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("domovoi-draft-{}", crate::util::new_uuid()));
            std::fs::create_dir_all(&dir).unwrap();
            let repo = Repo(dir);
            repo.git(&["init", "-q", "-b", "main"]).await;
            repo.git(&["config", "user.name", "t"]).await;
            repo.git(&["config", "user.email", "t@t"]).await;
            repo
        }

        fn cwd(&self) -> &str {
            self.0.to_str().unwrap()
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }

        async fn git(&self, args: &[&str]) -> String {
            let out = git(self.cwd(), args).await;
            assert!(out.ok, "git {args:?}: {}", out.stderr);
            out.stdout
        }

        /// The index file, what git says of the tree, and the files.
        async fn state(&self) -> (Option<Vec<u8>>, String, Vec<(String, Vec<u8>)>) {
            let index = std::fs::read(self.0.join(".git/index")).ok();
            let mut files: Vec<_> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.is_file())
                .map(|p| (p.display().to_string(), std::fs::read(p).unwrap()))
                .collect();
            files.sort();
            let status = git(
                self.cwd(),
                &["--no-optional-locks", "status", "--porcelain"],
            )
            .await;
            (index, status.stdout, files)
        }

        /// The changes of a commit of `paths`, which must leave no trace.
        async fn changes(&self, paths: Option<&[&str]>) -> Option<(String, String)> {
            let before = self.state().await;
            let paths: Option<Vec<String>> =
                paths.map(|p| p.iter().map(|p| (*p).to_owned()).collect());
            let found = changes(self.cwd(), paths.as_deref()).await.unwrap();
            assert!(before == self.state().await, "the checkout was touched");
            found
        }
    }

    #[tokio::test]
    async fn a_draft_sees_what_the_commit_would_hold_and_stages_nothing() {
        let repo = Repo::new().await;
        assert_eq!(repo.changes(None).await, None, "an empty repository");
        repo.write("partly.txt", "one\n");
        repo.write("gone.txt", "bye\n");
        repo.write("notes1.txt", "n\n");
        let (summary, _) = repo.changes(None).await.expect("a first commit");
        assert!(summary.contains("3 files changed"), "{summary}");
        repo.git(&["add", "-A"]).await;
        repo.git(&["commit", "-qm", "init"]).await;
        assert_eq!(repo.changes(None).await, None, "a clean tree");

        repo.write("partly.txt", "one\nstaged\n");
        repo.git(&["add", "partly.txt"]).await;
        repo.write("partly.txt", "one\nstaged\nunstaged\n");
        std::fs::remove_file(repo.0.join("gone.txt")).unwrap();
        repo.write("notes[1].txt", "untracked\n");
        let (summary, patch) = repo.changes(None).await.unwrap();
        assert!(summary.contains("3 files changed"), "{summary}");
        for line in ["+staged", "+unstaged", "-bye", "+untracked"] {
            assert!(
                patch.lines().any(|l| l == line),
                "{line} is missing: {patch}"
            );
        }

        let (_, patch) = repo.changes(Some(&["notes[1].txt"])).await.unwrap();
        assert!(
            patch.contains("+untracked") && !patch.contains("staged\n+un"),
            "{patch}"
        );
        assert!(!patch.contains("partly.txt"), "{patch}");
        assert_eq!(repo.changes(Some(&["notes1.txt"])).await, None);
        assert_eq!(repo.changes(Some(&[])).await, None);
        let missing = changes(repo.cwd(), Some(&["nowhere.txt".into()])).await;
        assert!(matches!(missing, Err(Failure::Git(_))));
    }

    #[test]
    fn only_a_usable_message_is_accepted() {
        let read = |answer: Value| read_answer(&answer).map(|m| (m.subject, m.description));
        let message = |s: &str, d: &str| Some((s.to_owned(), d.to_owned()));
        assert_eq!(
            read(json!({ "subject": " Add x. ", "description": "\n  - a\n    - b\n\n# H  \n" })),
            message("Add x", "  - a\n    - b\n\n# H")
        );
        for answer in [
            json!({ "subject": "Add x" }),
            json!({ "subject": "Add x", "description": null }),
            json!({ "subject": "Add x", "description": " \n " }),
        ] {
            assert_eq!(read(answer), message("Add x", ""));
        }
        for answer in [
            json!({}),
            json!({ "subject": " " }),
            json!({ "subject": "." }),
            json!({ "subject": 3 }),
            json!({ "subject": "One\nTwo" }),
            json!({ "subject": "Add x", "description": ["a"] }),
        ] {
            assert_eq!(read(answer.clone()), None, "{answer}");
        }
    }

    #[test]
    fn what_a_provider_printed_is_not_shown() {
        let shown = |e| presentable(e, "Codex").detail;
        assert_eq!(
            shown(own_error(OPERATION, "Sign in first.")),
            "Sign in first."
        );
        let raw = shown(text_gen::error(OPERATION, "stack trace sk-123"));
        assert!(raw.starts_with("Codex could not write") && !raw.contains("sk-123"));
        let limited = shown(text_gen::error(OPERATION, "429: usage limit, org-7"));
        assert!(limited.contains("usage limit") && !limited.contains("org-7"));
    }

    #[test]
    fn a_model_that_is_not_offered_is_said_so() {
        let provider = |status: &str, message: Option<&str>| -> ServerProvider {
            serde_json::from_value(json!({
                "instanceId": "codex", "driver": "codex", "enabled": true, "installed": true,
                "status": status, "message": message, "auth": { "status": "authenticated" },
                "checkedAt": "2026-01-01T00:00:00.000Z", "slashCommands": [], "skills": [],
                "models": [
                    { "slug": "gpt", "name": "GPT", "isCustom": false },
                    { "slug": "glm", "name": "GLM", "isCustom": true, "modelService": { "id": "zai", "revision": 1 } },
                ],
            }))
            .unwrap()
        };
        let why = |model: &str, provider: Option<&ServerProvider>, on_service| {
            let chosen: ModelSelection =
                serde_json::from_value(json!({ "instanceId": "codex", "model": model })).unwrap();
            unavailable(&chosen, provider, "Codex", on_service)
        };
        let ready = provider("ready", None);
        assert_eq!(why("gpt", Some(&ready), false), None);
        assert!(
            why("old", Some(&ready), false)
                .unwrap()
                .contains("no longer offers old")
        );
        assert!(
            why("glm", Some(&ready), false).is_some(),
            "a service's model is not the agent's own"
        );
        assert!(why("gpt", None, false).unwrap().contains("not available"));
        let broken = provider("error", Some("Codex is signed out."));
        assert!(
            why("gpt", Some(&broken), false)
                .unwrap()
                .starts_with("Codex is signed out.")
        );
        assert_eq!(
            why("gpt", Some(&broken), true),
            None,
            "the entry speaks of the default service"
        );
    }
}
