//! Delegated threads, mentions and the file tree.

use super::*;

/// Connected, or reconnecting to a server this device is signed in to.
pub(super) fn can_queue(model: &Model) -> bool {
    match model.connection {
        Connection::Connected => true,
        Connection::Reconnecting | Connection::Connecting => {
            model.token.is_some() && !model.server_changed
        }
        _ => false,
    }
}

pub(super) fn is_directory(e: &ProjectEntry) -> bool {
    e.kind == ProjectEntryKind::Directory
}

/// The Domovoi MCP tool that starts a delegated task, as each provider names it.
pub(super) fn is_delegate_tool(i: &domovoi_model::typed::DynamicToolItem) -> bool {
    i.tool_name.as_deref().is_some_and(|name| {
        name == "delegate_task"
            || name.ends_with("__delegate_task")
            || name.ends_with(".delegate_task")
            || name.ends_with("/delegate_task")
    })
}

/// The child thread of a `delegate_task` call, from its result: the tool's
/// JSON as it is, as MCP's `structuredContent`, or as a text block holding it.
pub(crate) fn delegated_child(i: &domovoi_model::typed::DynamicToolItem) -> Option<String> {
    delegated_field(i, &["childThreadId", "threadId", "taskId"])
}

/// The first of `keys` a `delegate_task` result has, however the provider
/// wrapped it (content blocks, JSON in text).
pub(super) fn delegated_field(
    i: &domovoi_model::typed::DynamicToolItem,
    keys: &[&str],
) -> Option<String> {
    fn find(value: &Value, keys: &[&str], depth: u8) -> Option<String> {
        if depth > 4 {
            return None;
        }
        match value {
            Value::Object(map) => keys
                .iter()
                .find_map(|key| map.get(*key).and_then(Value::as_str))
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .or_else(|| map.values().find_map(|v| find(v, keys, depth + 1))),
            Value::Array(items) => items.iter().find_map(|v| find(v, keys, depth + 1)),
            Value::String(text) if text.trim_start().starts_with('{') => {
                serde_json::from_str::<Value>(text)
                    .ok()
                    .and_then(|v| find(&v, keys, depth + 1))
            }
            _ => None,
        }
    }
    is_delegate_tool(i)
        .then(|| i.output.as_ref().and_then(|output| find(output, keys, 0)))
        .flatten()
}

/// A delegated child thread as its parent shows it.
pub(super) fn delegate_view(model: &Model, child: &str) -> Option<DelegateView> {
    let shell = model.thread_shell(child)?;
    let status = shell_status(shell);
    let progress = match status {
        ShellStatus::Working => "Working",
        ShellStatus::Approval => "Waiting for an answer",
        ShellStatus::Failed => "Failed",
        ShellStatus::Interrupted => "Stopped",
        ShellStatus::Completed | ShellStatus::Idle => "Done",
    };
    Some(DelegateView {
        thread_id: child.to_owned(),
        title: shell.title.clone(),
        model: model_label_of(model, &shell.model_selection).unwrap_or_default(),
        status: status.as_str().to_owned(),
        progress: progress.to_owned(),
        can_stop: matches!(status, ShellStatus::Working | ShellStatus::Approval),
    })
}

/// The tasks `parent`'s agent delegated, working and waiting ones first,
/// then the newest.
pub(super) fn delegates_of(model: &Model, parent: &str) -> Vec<DelegateView> {
    delegates_of_all(model, |thread| thread == parent)
}

/// The tasks delegated from any thread `from` says yes to, in that order.
pub(crate) fn delegates_of_all(model: &Model, from: impl Fn(&str) -> bool) -> Vec<DelegateView> {
    let mut children: Vec<&ThreadShell> = model
        .threads
        .iter()
        .filter(|t| {
            t.delegated_from
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|asked| from(asked.thread_id.as_str()))
        })
        .collect();
    children.sort_by(|a, b| b.updated_at.as_str().cmp(a.updated_at.as_str()));
    let mut delegates: Vec<DelegateView> = children
        .into_iter()
        .filter_map(|t| delegate_view(model, t.id.as_str()))
        .collect();
    delegates.sort_by_key(|d| !d.can_stop);
    delegates
}

/// The `@` list: the picks, then the files found.
pub(super) fn mention_view(m: &crate::model::Mention) -> MentionView {
    let picks = m.picks.iter().map(|p| MentionItemView {
        id: p.token.clone(),
        kind: p.kind.into(),
        label: p.label.clone(),
        detail: p.detail.clone(),
        provider: p.provider.clone(),
        mention_look: p.look.clone(),
    });
    let files = m.results.iter().map(|e| {
        let (folder, name) = e.path.rsplit_once('/').unwrap_or(("", &e.path));
        MentionItemView {
            id: format!("file:{}", e.path),
            kind: if is_directory(e) { "directory" } else { "file" }.into(),
            label: name.to_owned(),
            detail: folder.to_owned(),
            provider: String::new(),
            mention_look: None,
        }
    });
    MentionView {
        query: m.query.clone(),
        items: picks.chain(files).collect(),
        highlighted: m.highlighted as u32,
    }
}

/// A user message's text cut into text and chips for the mentions it
/// holds (`domovoi_model::mentions`); empty when none names something
/// known here, so the message is shown as written.
pub(crate) fn mention_segments(model: &Model, text: &str) -> Vec<TextSegmentView> {
    use domovoi_model::mentions::{MentionKind, collect_mentions, thread_ids};
    let mut segments = vec![];
    let mut at = 0;
    for found in collect_mentions(text) {
        let chip = match &found.kind {
            MentionKind::Model {
                instance_id,
                model: slug,
                service,
            } => model
                .providers
                .iter()
                .find(|p| p.instance_id.as_str() == instance_id)
                .and_then(|p| {
                    let m = p.models.iter().find(|m| {
                        m.answers_to(slug)
                            && m.model_service
                                .as_ref()
                                .filter(|s| !s.is_native())
                                .map(|s| &s.id)
                                == service.as_ref()
                    })?;
                    let provider = p
                        .display_name
                        .clone()
                        .unwrap_or_else(|| instance_id.clone());
                    Some(TextSegmentView {
                        kind: "model".into(),
                        text: if m.name.is_empty() {
                            m.slug.clone()
                        } else {
                            m.name.clone()
                        },
                        detail: match (service, &m.sub_provider) {
                            (Some(_), Some(label)) => format!("{provider} · {label}"),
                            _ => provider,
                        },
                        target: p.driver.as_str().to_owned(),
                    })
                }),
            MentionKind::Thread { reference } => thread_ids(reference)
                .iter()
                .find_map(|id| model.thread_shell(id))
                .map(|t| TextSegmentView {
                    kind: "thread".into(),
                    text: t.title.clone(),
                    detail: match crate::bots::of_thread(model, t.id.as_str()) {
                        Some(bot) => crate::bots::kind_label(bot, t.id.as_str()),
                        None => model
                            .project(t.project_id.as_str())
                            .map(|p| p.title.clone())
                            .unwrap_or_default(),
                    },
                    target: t.id.as_str().to_owned(),
                }),
            MentionKind::Machine { environment_id } => model
                .composer
                .linked_machines
                .iter()
                .flat_map(|l| &l.machines)
                .find(|(id, _, _)| id == environment_id)
                .map(|(_, label, _)| label.clone())
                .or_else(|| {
                    model
                        .environments
                        .iter()
                        .find(|e| &e.server_id == environment_id)
                        .map(|e| e.label.clone())
                })
                .map(|label| TextSegmentView {
                    kind: "machine".into(),
                    text: label,
                    detail: "Linked machine".into(),
                    target: environment_id.clone(),
                }),
        };
        let Some(chip) = chip else { continue };
        if found.start > at {
            segments.push(TextSegmentView {
                kind: "text".into(),
                text: text[at..found.start].to_owned(),
                ..Default::default()
            });
        }
        segments.push(chip);
        at = found.end;
    }
    if !segments.is_empty() && at < text.len() {
        segments.push(TextSegmentView {
            kind: "text".into(),
            text: text[at..].to_owned(),
            ..Default::default()
        });
    }
    segments
}

pub(super) fn entry_view(e: &ProjectEntry) -> FileEntryView {
    let path = e.path.clone();
    let depth = path.matches('/').count() as u32;
    FileEntryView {
        name: path.rsplit('/').next().unwrap_or(&path).to_owned(),
        path,
        depth,
        directory: is_directory(e),
        expanded: false,
        ignored: e.ignored == Some(true),
    }
}

pub(super) fn file_tree(model: &Model, dir: &str, depth: u32, out: &mut Vec<FileEntryView>) {
    let Some(children) = model.panel.files.children.get(dir) else {
        return;
    };
    let hide_ignored = model.panel.files.hide_ignored;
    // Entries are sorted once on arrival in `replies.rs`, avoiding per-render
    // lowercase allocations and sorting.
    for e in children {
        if hide_ignored && e.ignored == Some(true) {
            continue;
        }
        let mut v = entry_view(e);
        v.depth = depth;
        v.expanded = model.panel.files.expanded.contains(&v.path);
        let (path, expanded, is_dir) = (v.path.clone(), v.expanded, v.directory);
        out.push(v);
        if is_dir && expanded {
            file_tree(model, &path, depth + 1, out);
        }
    }
}
