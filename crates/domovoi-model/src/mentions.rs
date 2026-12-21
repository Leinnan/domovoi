//! What a mention picked from a composer's `@` menu writes into a prompt,
//! and how to find it again (after t3code's `composerModelMentions.ts`).
//!
//! A mention is plain prompt text, with no `@` (which marks a file), so it
//! reads the same in every client, in a copied prompt and in a scheduled
//! task, and the agent sees exactly what the user picked:
//!
//! - `model:<instance>/<model>`: a model of a provider instance on its
//!   own service, and `model:<instance>/<model>@<service>` one reached
//!   through a model service (`service-…` ids). Model ids may hold `/`
//!   (`opencode/anthropic/opus`) and `@` (`claude-sonnet@20250101`), so
//!   only a trailing `@service-…` is a service.
//! - `thread:<id>`: a thread. An id that already starts with `thread:`
//!   (`thread:project:…`) is written as it is.
//! - `machine:<environment>`: a linked machine.
//!
//! Clients draw a found mention as a chip and agents are told what each
//! means; nothing on the server rewrites them.

/// What a mention names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MentionKind {
    Model {
        instance_id: String,
        model: String,
        /// A model service's id; `None` for the provider's own.
        service: Option<String>,
    },
    /// What follows `thread:`; see [`thread_ids`] for the thread it names.
    Thread {
        reference: String,
    },
    Machine {
        environment_id: String,
    },
}

/// One mention found in a text, by byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionOccurrence {
    pub kind: MentionKind,
    pub start: usize,
    pub end: usize,
}

const SERVICE_PREFIX: &str = "service-";

/// How a task delegated to a linked machine (a `machine:` mention) is named
/// by `delegate_task` here: `remote:<id>`. Its thread is on that machine.
pub const REMOTE_TASK_PREFIX: &str = "remote:";

/// `model:<instance>/<model>`, with `@<service>` for a model service (the
/// built-in `native` service is left out).
pub fn format_model_mention(instance_id: &str, model: &str, service: Option<&str>) -> String {
    match service.filter(|s| *s != crate::typed::NATIVE_MODEL_SERVICE && !s.is_empty()) {
        Some(service) => format!("model:{instance_id}/{model}@{service}"),
        None => format!("model:{instance_id}/{model}"),
    }
}

pub fn format_thread_mention(thread_id: &str) -> String {
    if thread_id.starts_with("thread:") {
        thread_id.to_owned()
    } else {
        format!("thread:{thread_id}")
    }
}

pub fn format_machine_mention(environment_id: &str) -> String {
    format!("machine:{environment_id}")
}

/// The thread ids a `thread:` reference may name, likeliest first: the
/// whole token (`thread:project:…`), then what follows `thread:` (a bare
/// id, or `import:…`).
pub fn thread_ids(reference: &str) -> [String; 2] {
    [format!("thread:{reference}"), reference.to_owned()]
}

/// Every mention in `text`, in order.
pub fn collect_mentions(text: &str) -> Vec<MentionOccurrence> {
    if !(text.contains("model:") || text.contains("thread:") || text.contains("machine:")) {
        return vec![];
    }
    let mut found = vec![];
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let parsed = at_boundary(text, at)
            .then(|| {
                parse_model(rest)
                    .or_else(|| parse_thread(rest))
                    .or_else(|| parse_machine(rest))
            })
            .flatten();
        match parsed {
            Some((kind, len)) => {
                found.push(MentionOccurrence {
                    kind,
                    start: at,
                    end: at + len,
                });
                at += len;
            }
            None => at += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    found
}

/// A mention starts the text or follows a space or an opening mark.
fn at_boundary(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || ",([\"'".contains(c))
}

/// The token's characters: up to a space, a comma or a quote.
fn token(text: &str) -> &str {
    let end = text
        .find(|c: char| c.is_whitespace() || ",\"'".contains(c))
        .unwrap_or(text.len());
    &text[..end]
}

const SENTENCE_PUNCTUATION: &str = ".;:!?";

/// Drops sentence punctuation and closing brackets prose put after a
/// token, keeping brackets the token balances (`foo(bar)`, `opus[1m]`).
fn trim_token(token: &str) -> &str {
    let mut end = token.len();
    while let Some(last) = token[..end].chars().next_back() {
        if SENTENCE_PUNCTUATION.contains(last) {
            end -= last.len_utf8();
            continue;
        }
        let opening = match last {
            ')' => '(',
            ']' => '[',
            _ => break,
        };
        let kept = &token[..end];
        if kept.matches(last).count() <= kept.matches(opening).count() {
            break;
        }
        end -= 1;
    }
    &token[..end]
}

fn parse_model(text: &str) -> Option<(MentionKind, usize)> {
    let body = text.strip_prefix("model:")?;
    let instance_len = body
        .char_indices()
        .take_while(|(i, c)| {
            if *i == 0 {
                c.is_ascii_alphabetic()
            } else {
                c.is_ascii_alphanumeric() || *c == '_' || *c == '-'
            }
        })
        .count();
    let instance = &body[..instance_len];
    let slug = trim_token(token(body[instance_len..].strip_prefix('/')?));
    if instance.is_empty() || slug.is_empty() {
        return None;
    }
    let (model, service) = match slug.rsplit_once('@') {
        Some((model, service))
            if !model.is_empty()
                && service.len() > SERVICE_PREFIX.len()
                && service.starts_with(SERVICE_PREFIX)
                && service
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-') =>
        {
            (model, Some(service.to_owned()))
        }
        _ => (slug, None),
    };
    let len = "model:".len() + instance.len() + 1 + slug.len();
    Some((
        MentionKind::Model {
            instance_id: instance.to_owned(),
            model: model.to_owned(),
            service,
        },
        len,
    ))
}

fn parse_thread(text: &str) -> Option<(MentionKind, usize)> {
    let reference = trim_token(token(text.strip_prefix("thread:")?));
    (!reference.is_empty()).then(|| {
        (
            MentionKind::Thread {
                reference: reference.to_owned(),
            },
            "thread:".len() + reference.len(),
        )
    })
}

fn parse_machine(text: &str) -> Option<(MentionKind, usize)> {
    let body = text.strip_prefix("machine:")?;
    let len = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(body.len());
    (len > 0).then(|| {
        (
            MentionKind::Machine {
                environment_id: body[..len].to_owned(),
            },
            "machine:".len() + len,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(instance: &str, model: &str, service: Option<&str>) -> MentionKind {
        MentionKind::Model {
            instance_id: instance.into(),
            model: model.into(),
            service: service.map(Into::into),
        }
    }

    fn kinds(text: &str) -> Vec<MentionKind> {
        collect_mentions(text).into_iter().map(|m| m.kind).collect()
    }

    #[test]
    fn a_model_mention_reads_back_as_written() {
        for (instance, slug, service) in [
            ("codex", "gpt-5.3-astra", None),
            ("opencode-2", "opencode/anthropic/opus", None),
            ("claudeAgent", "claude-opus[1m]", None),
            ("claudeAgent", "deepseek-v4-flash", Some("service-1f2e-33")),
            ("acp-gemini", "claude-sonnet@20250101", None),
        ] {
            let text = format!(
                "Ask {} to look.",
                format_model_mention(instance, slug, service)
            );
            assert_eq!(kinds(&text), [model(instance, slug, service)], "{text}");
        }
        assert_eq!(
            format_model_mention("codex", "gpt", Some("native")),
            "model:codex/gpt"
        );
    }

    #[test]
    fn prose_around_a_mention_is_not_part_of_it() {
        let text = "(model:codex/gpt-5), then model:pi/foo(bar). And [model:pi/opus[1m]]; ok";
        assert_eq!(
            kinds(text),
            [
                model("codex", "gpt-5", None),
                model("pi", "foo(bar)", None),
                model("pi", "opus[1m]", None)
            ]
        );
        let found = collect_mentions("see model:codex/gpt-5.");
        assert_eq!(
            &"see model:codex/gpt-5."[found[0].start..found[0].end],
            "model:codex/gpt-5"
        );
    }

    #[test]
    fn a_mention_must_start_a_word() {
        assert!(kinds("supermodel:codex/gpt and athread:x").is_empty());
        assert!(kinds("model: codex and model:/gpt and model:1x/y and thread: x").is_empty());
        assert_eq!(kinds("\"model:codex/gpt\""), [model("codex", "gpt", None)]);
    }

    #[test]
    fn an_at_sign_names_a_service_only_as_a_service_id() {
        assert_eq!(
            kinds("model:claudeAgent/x@service-"),
            [model("claudeAgent", "x@service-", None)]
        );
        assert_eq!(
            kinds("model:claudeAgent/x@service-ab_c"),
            [model("claudeAgent", "x@service-ab_c", None)]
        );
    }

    #[test]
    fn threads_and_machines() {
        let id = "thread:project:p1:0b1c";
        assert_eq!(format_thread_mention(id), id);
        assert_eq!(format_thread_mention("0b1c"), "thread:0b1c");
        let text = format!(
            "Read {}, {} and thread:import:codex:s1. Work on {}.",
            format_thread_mention(id),
            format_thread_mention("0b1c"),
            format_machine_mention("9f-a2")
        );
        assert_eq!(
            kinds(&text),
            [
                MentionKind::Thread {
                    reference: "project:p1:0b1c".into()
                },
                MentionKind::Thread {
                    reference: "0b1c".into()
                },
                MentionKind::Thread {
                    reference: "import:codex:s1".into()
                },
                MentionKind::Machine {
                    environment_id: "9f-a2".into()
                },
            ]
        );
        assert_eq!(thread_ids("project:p1:0b1c")[0], id);
        assert_eq!(thread_ids("0b1c")[1], "0b1c");
    }

    #[test]
    fn non_ascii_text_is_walked_by_character() {
        assert_eq!(
            kinds("Zażółć model:codex/gpt — gęślą thread:ä"),
            [
                model("codex", "gpt", None),
                MentionKind::Thread {
                    reference: "ä".into()
                }
            ]
        );
    }
}
