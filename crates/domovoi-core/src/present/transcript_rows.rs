//! The rows of a thread's transcript.

use super::*;

/// The thread's timeline as shown, each item as the thread shares it (a row
/// is kept with the records it was built from).
pub(super) fn shown_items(thread: &Thread) -> Vec<&Arc<TurnItem>> {
    let all = thread.turn_items.as_slice();
    let mut next = 0;
    thread
        .visible_turn_item_refs()
        .into_iter()
        .filter_map(|item| {
            // The items shown are the thread's own, in its order: each is
            // found a little after the one before.
            match all[next..]
                .iter()
                .position(|held| std::ptr::eq(&**held, item))
            {
                Some(offset) => {
                    next += offset + 1;
                    all.get(next - 1)
                }
                None => thread.turn_items.shared(item.id()),
            }
        })
        .collect()
}

pub(super) fn attachment_name(attachment: &ChatAttachment) -> &str {
    match attachment {
        ChatAttachment::Image(image) => &image.name,
        ChatAttachment::File(file) => &file.name,
        ChatAttachment::Other(other) => &other.name,
    }
}

/// Long command output and tool input show their last lines until expanded.
pub(super) const OUTPUT_LINES: usize = 200;
pub(super) const OUTPUT_BYTES: usize = 16 * 1024;

/// The end of `text` within the limits, and whether anything was cut.
pub(crate) fn tail(text: &str) -> (String, bool) {
    let mut start = text.len().saturating_sub(OUTPUT_BYTES);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut cut = &text[start..];
    let lines = cut.lines().count();
    if lines > OUTPUT_LINES {
        let skip = lines - OUTPUT_LINES;
        cut = cut.splitn(skip + 1, '\n').last().unwrap_or(cut);
    }
    if cut.len() == text.len() {
        (text.to_owned(), false)
    } else {
        (format!("…\n{cut}"), true)
    }
}

impl BuiltRow {
    /// Whether the row was built from exactly this: these very records (a
    /// changed record is another one), and its output
    /// cut or in full as now.
    pub(super) fn is_of(
        &self,
        item: &Arc<TurnItem>,
        message: Option<&Arc<ConversationMessage>>,
        expanded: bool,
    ) -> bool {
        let same_message = match (&self.message, message) {
            (Some(built_from), Some(message)) => Arc::ptr_eq(built_from, message),
            (None, None) => true,
            _ => false,
        };
        Arc::ptr_eq(&self.item, item) && same_message && self.expanded == expanded
    }
}

/// A `user_input_request` item's questions.
pub(super) fn questions(item: &UserInputRequestItem) -> Vec<QuestionView> {
    item.questions
        .iter()
        .map(|q| QuestionView {
            id: q.id.clone(),
            header: q.header.clone(),
            question: q.question.clone(),
            multi_select: q.multi_select == Some(true),
            allow_custom_answer: q.allow_custom_answer.unwrap_or(true),
            required: q.required.unwrap_or(true),
            link: q
                .url
                .clone()
                .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
                .unwrap_or_default(),
            options: q
                .options
                .iter()
                .map(|o| QuestionOptionView {
                    label: o.label.clone(),
                    value: o.value.clone().unwrap_or_else(|| o.label.clone()),
                    description: o.description.clone(),
                })
                .collect(),
        })
        .collect()
}

/// The file a `file_change` item edits.
pub(super) fn file_change_path(change: &FileChangeItem) -> String {
    change
        .changes
        .as_ref()
        .and_then(|changes| changes.first())
        .map_or_else(|| change.file_name.clone(), |first| first.path.clone())
}

/// A `file_change` item's edit as a diff, with its lines: old and new text
/// (Claude's Edit), or a unified patch.
pub(crate) fn file_change_diff(change: &FileChangeItem) -> Option<DiffFileView> {
    let mut file = match (&change.old_str, &change.new_str) {
        (Some(old), Some(new)) => Some(diff::diff_texts(&file_change_path(change), old, new)),
        _ => change
            .diff_str
            .as_deref()
            .and_then(|patch| diff::parse_unified(patch).into_iter().next()),
    }?;
    diff::enrich_diff_file(&mut file);
    Some(file)
}

/// A `file_change` item's edit as its row shows it. A folded row (the usual
/// one: the shell shows it closed) gets the path and the counts; the lines are
/// built only for a row that is open, as they cost more than all the rest.
pub(super) fn file_change_view(
    change: &FileChangeItem,
    open: bool,
) -> Option<(DiffFileView, diff::DiffSummary)> {
    // Old and new text (Claude's Edit), or the patch as the provider sent it.
    let (texts, patch) = match (&change.old_str, &change.new_str) {
        (Some(old), Some(new)) => (Some((old, new)), None),
        _ => (None, change.diff_str.as_deref()),
    };
    let (summary, view) = match (&texts, patch) {
        (Some((old, new)), _) => {
            let path = file_change_path(change);
            let summary = diff::diff_texts_summary(path.clone(), old, new);
            let view = open.then(|| {
                let mut f = diff::diff_texts(&path, old, new);
                diff::enrich_diff_file(&mut f);
                f
            });
            (summary, view)
        }
        (None, Some(patch)) => {
            let summary = diff::patch_summary(patch);
            let view = if open {
                diff::parse_unified(patch)
                    .into_iter()
                    .next()
                    .map(|mut f| {
                        diff::enrich_diff_file(&mut f);
                        f
                    })
            } else {
                None
            };
            (summary, view)
        }
        (None, None) => return None,
    };
    Some((view.unwrap_or_else(|| summary.folded()), summary))
}

/// Every file a `file_change` item edits, as diffs (a Codex patch can hold
/// several).
pub(super) fn file_change_diffs(change: &FileChangeItem) -> Vec<DiffFileView> {
    match &change.diff_str {
        Some(patch) if change.old_str.is_none() => diff::parse_unified(patch)
            .into_iter()
            .map(|mut f| {
                diff::enrich_diff_file(&mut f);
                f
            })
            .collect(),
        _ => file_change_diff(change).into_iter().collect(),
    }
}

/// One answer as text: several choices joined with ", ". (The schema leaves
/// an answer's shape open.)
pub(super) fn answer_text(a: &Value, question: &domovoi_model::typed::UserInputQuestion) -> String {
    let label = |value: &str| {
        question
            .options
            .iter()
            .find(|option| option.value.as_deref() == Some(value))
            .map_or_else(|| value.to_owned(), |option| option.label.clone())
    };
    match a {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(label)
            .collect::<Vec<_>>()
            .join(", "),
        Value::String(s) => label(s),
        _ => String::new(),
    }
}

/// A plan's row: its markdown.
pub(super) fn plan_row(v: &mut ItemView, plan_id: &str, markdown: &str) {
    v.kind = "plan".into();
    v.title = "Plan".into();
    v.plan_id = plan_id.to_owned();
    v.text = markdown.to_owned();
    v.blocks = markdown::parse(&v.text).into();
}

pub(super) fn is_steps_tool(name: Option<&str>) -> bool {
    matches!(
        name.map(|n| n.rsplit("__").next().unwrap_or(n)),
        Some("update_steps" | "Run update_steps")
    )
}

pub(super) fn normalize_todo_status(status: &str) -> String {
    match status {
        "done" | "completed" => "completed".into(),
        "in_progress" | "running" => "in_progress".into(),
        "skipped" => "skipped".into(),
        "failed" => "failed".into(),
        _ => "pending".into(),
    }
}

pub(super) fn todo_views(steps: &[PlanStep]) -> Arc<Vec<TodoView>> {
    steps
        .iter()
        .map(|step| TodoView {
            text: step.text.clone(),
            status: match &step.status {
                PlanStepStatus::Completed => "completed".into(),
                PlanStepStatus::Running => "in_progress".into(),
                PlanStepStatus::Other(status) => normalize_todo_status(status),
                PlanStepStatus::Pending => "pending".into(),
            },
        })
        .collect::<Vec<_>>()
        .into()
}

/// A note someone addressed to the reader, with its author and tone kept
/// apart from the words themselves.
pub(super) fn system_notice_row(
    v: &mut ItemView,
    message: &str,
    source: Option<&str>,
    expanded: bool,
) {
    let (tone, body) = split_notice_tone(message);
    let source = source.unwrap_or_default().trim();
    v.kind = "notice".into();
    v.title = (match (tone, source.is_empty()) {
        ("warning", false) => format!("Warning from {source}"),
        ("warning", true) => "Warning".to_owned(),
        (_, false) => format!("Notice from {source}"),
        (_, true) => "Notice".to_owned(),
    })
    .into();
    v.text = body.to_owned();
    v.notice = Some(Box::new(NoticeView {
        source: source.to_owned(),
        tone: tone.to_owned(),
    }));

    let blocks = markdown::parse(body);
    if !expanded && body.chars().count() > 900 {
        let preview = notice_preview(&blocks);
        if preview.len() < blocks.len() {
            v.blocks = preview.into();
            v.truncated = true;
            return;
        }
    }
    v.blocks = blocks.into();
}

/// A title that says "Warning" is shown as the card's tone instead of repeated
/// at the start of the body. Everything not recognised stays untouched.
pub(super) fn split_notice_tone(message: &str) -> (&'static str, &str) {
    let start = message.trim_start();
    for label in ["**Warning:**", "__Warning:__", "**Warning**:", "Warning:"] {
        if let Some(rest) = start.strip_prefix(label) {
            return ("warning", rest.trim_start());
        }
    }
    ("info", message)
}

/// Enough of a long notice to say what it is about.
pub(super) fn notice_preview(blocks: &[MarkdownBlock]) -> Vec<MarkdownBlock> {
    let mut preview = Vec::new();
    for block in blocks {
        preview.push(block.clone());
        if block.kind == "paragraph" {
            break;
        }
    }
    preview
}

/// The row of an item that is neither conversation nor a step with a look
/// of its own: its title, or else its type in words.
pub(super) fn notice_row(v: &mut ItemView, item: &TurnItem, text: &str) {
    v.kind = "notice".into();
    v.title = item
        .title()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| item.item_type().replace('_', " "))
        .into();
    v.text = text.to_owned();
}

/// The row of one turn item. `message` is the message the item shows, when
/// the thread holds it; `checkpoint` the view of the checkpoint a checkpoint
/// item stands for.
pub(crate) fn item_view(
    item: &TurnItem,
    message: Option<&ConversationMessage>,
    expanded: bool,
    cwd: &str,
    prefixes: &mut FxHashMap<String, markdown::Prefix>,
) -> ItemView {
    let mut v = ItemView {
        id: item.id().as_str().to_owned(),
        status: item.status().as_str().to_owned(),
        ..Default::default()
    };
    let completed = *item.status() == TurnItemStatus::Completed;
    let ctx = tools::Ctx {
        cwd,
        expanded,
        duration_ms: step_duration(item),
    };
    match item {
        TurnItem::UserMessage(i) => {
            v.kind = "user".into();
            v.issue_card = i.issue.as_ref().map(|card| {
                Box::new(IssueCardView {
                    issue_label: format!("{} {}", card.display_key, card.title),
                    issue_url: card.url.clone(),
                })
            });
            // The message holds the text; the item's own copy stands in for a message not held.
            let (text, attachments) =
                message.map_or((&i.text, &i.attachments), |m| (&m.text, &m.attachments));
            v.text = text.clone();
            v.attachments = attachments
                .iter()
                .map(|a| attachment_name(a).to_owned())
                .collect();
        }
        TurnItem::AssistantMessage(i) => {
            v.kind = "assistant".into();
            v.text = message.map_or(&i.text, |m| &m.text).clone();
            v.streaming = i.streaming || message.is_some_and(|m| m.streaming);
            // A streaming reply grows at its end: only the part after its
            // settled prefix is parsed again.
            if v.streaming {
                let (blocks, prefix) = markdown::parse_streaming(prefixes.get(&v.id), &v.text);
                v.blocks = blocks.into();
                match prefix {
                    Some(p) => prefixes.insert(v.id.clone(), p),
                    None => prefixes.remove(&v.id),
                };
            } else {
                prefixes.remove(&v.id);
                v.blocks = markdown::parse(&v.text).into();
            }
        }
        TurnItem::Reasoning(i) => {
            v.kind = "reasoning".into();
            v.title = "Thinking".into();
            v.text = i.text.clone();
            v.collapsed = true;
        }
        TurnItem::CommandExecution(i) => {
            tools::command(&mut v, i, ctx);
            v.collapsed = true;
        }
        TurnItem::FileChange(i) => {
            let path = file_change_path(i);
            let (diff, summary) = match file_change_view(i, expanded || !completed) {
                Some((diff, summary)) => (Some(diff), Some(summary)),
                None => (None, None),
            };
            let created = i
                .changes
                .as_ref()
                .and_then(|c| c.first())
                .is_some_and(|c| matches!(c.operation.as_str(), "add" | "create" | "added"));
            let failed = *item.status() == TurnItemStatus::Failed;
            let error = i.error.as_deref().filter(|_| failed);
            tools::file_change_look(
                &mut v,
                &path,
                summary.as_ref(),
                created,
                error,
                *item.status() == TurnItemStatus::Running,
                ctx,
            );
            v.diff = diff.map(Arc::new);
            v.collapsed = completed;
            if let Some(changes) = i.changes.as_ref().filter(|changes| !changes.is_empty()) {
                v.artifact_paths.extend(
                    changes
                        .iter()
                        .filter(|c| !matches!(c.operation.as_str(), "delete" | "remove"))
                        .map(|c| &c.path)
                        .filter(|path| crate::artifacts::artifact_kind_for_path(path).is_some())
                        .cloned(),
                );
            } else if crate::artifacts::artifact_kind_for_path(&i.file_name).is_some() {
                v.artifact_paths.push(i.file_name.clone());
            }
        }
        TurnItem::TodoList(i) => {
            v.kind = "todo".into();
            v.title = i
                .explanation
                .as_deref()
                .filter(|e| !e.trim().is_empty())
                .unwrap_or("To-dos")
                .into();
            v.todos = todo_views(&i.steps);
        }
        TurnItem::Subagent(i) => {
            v.kind = "subagent".into();
            v.icon = "agent".into();
            v.subagent_origin = if i.remote_child.is_some() {
                "remote"
            } else if i.origin == domovoi_model::typed::SubagentOrigin::AppOwned {
                "delegated"
            } else {
                "native"
            }
            .into();
            v.started_ms = i
                .started_at
                .as_ref()
                .map_or(0, |t| crate::app::millis_from_iso(t.as_str()));
            v.title = i
                .title
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or("Subagent")
                .into();
            v.text = i.prompt.clone();
            v.output = i
                .result
                .as_deref()
                .filter(|r| !r.trim().is_empty())
                .map(|r| tail(r).0.into());
            v.child_thread_id = i
                .child_thread_id
                .as_ref()
                .map(|id| id.as_str().to_owned())
                .unwrap_or_default();
            if let Some(remote) = &i.remote_child {
                v.badge = remote.label.clone();
            }
            v.collapsed = true;
        }
        // A task the agent delegated (`delegate_task`): a subagent row whose
        // child is the task's thread; `thread_page` adds how it is doing.
        TurnItem::DynamicTool(i) if is_delegate_tool(i) => {
            v.kind = "subagent".into();
            v.started_ms = i
                .started_at
                .as_ref()
                .map_or(0, |t| crate::app::millis_from_iso(t.as_str()));
            let input = |key: &str| {
                i.input
                    .as_ref()
                    .and_then(|input| input.get(key))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            };
            v.title = input("title").unwrap_or("Delegated task").into();
            v.text = input("task").unwrap_or_default().to_owned();
            let child = delegated_child(i).unwrap_or_default();
            if child.starts_with(domovoi_model::mentions::REMOTE_TASK_PREFIX) {
                // On a linked machine: no thread here to open; the machine names it.
                v.subagent_origin = "remote".into();
                v.badge = delegated_field(i, &["machine"]).unwrap_or_default();
            } else {
                v.subagent_origin = "delegated".into();
                v.child_thread_id = child;
            }
            v.icon = "agent".into();
            v.collapsed = true;
        }
        // Claude's to-do tool: its input is the list.
        TurnItem::DynamicTool(i) if i.tool_name.as_deref() == Some("TodoWrite") => {
            v.kind = "todo".into();
            v.title = "To-dos".into();
            v.todos = i
                .input
                .as_ref()
                .and_then(|input| input.get("todos"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|t| {
                    let text = |key: &str| t.get(key).and_then(Value::as_str);
                    TodoView {
                        text: text("content")
                            .or(text("activeForm"))
                            .unwrap_or_default()
                            .to_owned(),
                        status: normalize_todo_status(text("status").unwrap_or_default()),
                    }
                })
                .collect::<Vec<_>>()
                .into();
        }
        // Agents' `update_steps` checklist tool: its `input.steps` is the list.
        TurnItem::DynamicTool(i) if is_steps_tool(i.tool_name.as_deref()) => {
            v.kind = "todo".into();
            v.title = "To-dos".into();
            v.todos = i
                .input
                .as_ref()
                .and_then(|input| input.get("steps"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|t| {
                    let text = |key: &str| t.get(key).and_then(Value::as_str);
                    TodoView {
                        text: text("title")
                            .or(text("content"))
                            .or(text("text"))
                            .unwrap_or_default()
                            .to_owned(),
                        status: normalize_todo_status(text("status").unwrap_or_default()),
                    }
                })
                .collect::<Vec<_>>()
                .into();
        }
        TurnItem::DynamicTool(i) if is_artifact_tool(i) => {
            v.kind = "artifact".into();
            v.collapsed = false;
            v.streaming = *item.status() == TurnItemStatus::Running
                || i.input
                    .as_ref()
                    .and_then(|v| v.get("_streaming"))
                    .and_then(Value::as_bool)
                    == Some(true);
            let meta = dynamic_tool_artifact_meta(i);
            v.title = meta.title.clone().into();
            v.artifact_title = meta.title;
            v.artifact_kind = meta.kind;
            v.artifact_hosted_url = meta.hosted_url;
        }
        TurnItem::DynamicTool(i)
            if matches!(
                i.tool_name.as_deref(),
                Some("ArtifactComments" | "ArtifactData")
            ) =>
        {
            tools::dynamic(&mut v, i, ctx);
            let action = i
                .input
                .as_ref()
                .and_then(|v| v.get("action").or_else(|| v.get("db_op")))
                .and_then(Value::as_str)
                .unwrap_or("update");
            let label = if i.tool_name.as_deref() == Some("ArtifactComments") {
                "Artifact comments"
            } else {
                "Artifact data"
            };
            v.title = format!("{label} · {action}").into();
            v.collapsed = true;
        }
        TurnItem::DynamicTool(i) => {
            tools::dynamic(&mut v, i, ctx);
            v.collapsed = true;
        }
        TurnItem::WebSearch(i) => {
            tools::web_search(&mut v, i, ctx);
            v.collapsed = true;
        }
        TurnItem::FileSearch(i) => {
            tools::file_search(&mut v, i, ctx);
            v.collapsed = true;
        }
        TurnItem::UserInputRequest(i) => {
            v.kind = "question".into();
            v.title = i
                .questions
                .iter()
                .map(|q| q.question.as_str())
                .collect::<Vec<_>>()
                .join("\n")
                .into();
        }
        TurnItem::ApprovalRequest(i) => {
            v.kind = "approval".into();
            v.title = i.prompt.as_deref().unwrap_or("Approval requested").into();
            v.subtitle = if i.status == TurnItemStatus::Waiting {
                "Waiting for approval"
            } else {
                "Answered"
            }
            .into();
        }
        TurnItem::ProposedPlan(i) => {
            v.streaming = i.streaming;
            plan_row(&mut v, i.plan_id.as_str(), &i.markdown);
        }
        TurnItem::Error(i) => {
            v.kind = "error".into();
            v.title = i.failure.message.clone().into();
        }
        // An item of a type this build does not know keeps its record as it
        // was sent. Two such types have a look of their own, a tool call and
        // a plan under names the schema does not list; any other is a notice
        // with its text.
        TurnItem::Other(unknown) => {
            let field = |key: &str| unknown.record().get(key);
            let text = |key: &str| field(key).and_then(Value::as_str);
            match unknown.item_type() {
                "mcp_tool_call" => {
                    tools::mcp_call(
                        &mut v,
                        text("toolName").or(item.title()).unwrap_or("tool"),
                        field("input"),
                        field("output"),
                        item.status(),
                        ctx,
                    );
                    v.collapsed = true;
                }
                "plan" => plan_row(
                    &mut v,
                    text("planId").unwrap_or_default(),
                    text("markdown").or(text("text")).unwrap_or_default(),
                ),
                _ => notice_row(&mut v, item, text("text").unwrap_or_default()),
            }
        }
        // A context divider: what compacting freed, and its summary to read.
        TurnItem::Compaction(i) => {
            v.kind = "notice".into();
            v.title = (match (i.before_token_count, i.after_token_count) {
                _ if *item.status() == TurnItemStatus::Failed => "Compaction failed".into(),
                _ if *item.status() == TurnItemStatus::Interrupted => "Compaction stopped".into(),
                _ if *item.status() == TurnItemStatus::Running => "Compacting context…".into(),
                (Some(before), Some(after)) if before > 0 => format!(
                    "Context compacted · {} → {} tokens",
                    token_label(before),
                    token_label(after)
                ),
                (Some(before), _) if before > 0 => {
                    format!("Context compacted · was {} tokens", token_label(before))
                }
                _ if completed => "Context compacted".into(),
                _ => "Compacting context…".into(),
            })
            .into();
            v.text = i.summary.clone().unwrap_or_default();
            v.collapsed = true;
        }
        TurnItem::Handoff(i) => {
            v.kind = "notice".into();
            v.title = (match i.to_model.as_deref().filter(|m| !m.is_empty()) {
                Some(model) => format!("Continued with {model}"),
                None => format!("Continued with {}", i.to_provider_instance_id.as_str()),
            })
            .into();
            v.text = i.summary.clone().unwrap_or_default();
            v.collapsed = true;
        }
        // The card to answer it is `ThreadPageView::secret_requests`; the row says how it went.
        TurnItem::SecretRequest(i) => {
            use domovoi_model::typed::SecretRequestStatus as Asked;
            v.kind = "notice".into();
            v.title = (match &i.secret_status {
                Asked::Pending | Asked::Other(_) => {
                    format!("The agent asks for a secret: {}", i.label)
                }
                Asked::Saved => format!("Secret saved: {}", i.label),
                Asked::Declined => format!("Secret declined: {}", i.label),
                Asked::Cancelled => format!("Secret no longer needed: {}", i.label),
            })
            .into();
            v.text = i.reason.clone();
        }
        TurnItem::LinkRequest(i) => {
            v.kind = "notice".into();
            v.title = format!(
                "The agent asks to link {}",
                i.label
                    .as_deref()
                    .filter(|l| !l.is_empty())
                    .or(i.url.as_deref())
                    .unwrap_or("another machine")
            )
            .into();
            v.text = i.reason.clone();
        }
        TurnItem::SystemNotice(i) => {
            // Records from before notices named their author still know which
            // agent wrote them.
            let author =
                i.native_item_ref
                    .as_ref()
                    .and_then(|native| match native.driver.as_str() {
                        "claudeAgent" => Some("Claude Code"),
                        _ => None,
                    });
            system_notice_row(&mut v, &i.message, i.source.as_deref().or(author), expanded)
        }
        // A checkpoint is part of its turn's end (`turn_ends`), never a row.
        TurnItem::Checkpoint(_)
        | TurnItem::Notification(_)
        | TurnItem::RunInterruptRequest(_)
        | TurnItem::RunInterruptResult(_)
        | TurnItem::Fork(_)
        | TurnItem::ThreadCreated(_) => notice_row(&mut v, item, ""),
    }
    v
}

/// The thread's secret requests that wait for an answer, oldest first.
pub(super) fn secret_requests(
    model: &Model,
    thread: &domovoi_model::typed::Thread,
) -> Vec<SecretRequestView> {
    thread
        .visible_turn_item_refs()
        .into_iter()
        .filter_map(|item| match item {
            TurnItem::SecretRequest(asked) if asked.secret_status == domovoi_model::typed::SecretRequestStatus::Pending => Some((item.id(), asked)),
            _ => None,
        })
        .map(|(id, asked)| {
            let file = asked.delivery.as_ref().is_some_and(|d| *d == domovoi_model::typed::SecretDelivery::File);
            SecretRequestView {
                item_id: id.as_str().to_owned(),
                label: asked.label.clone(),
                reason: asked.reason.clone(),
                url: asked.url.clone().filter(|url| url.starts_with("https://") || url.starts_with("http://")),
                placeholder: asked.placeholder.clone().unwrap_or_default(),
                delivery: asked.delivery.as_ref().map(|d| d.as_str().to_owned()).unwrap_or_default(),
                hint: if file {
                    "Stored on the server; the agent reads it from a private file, gone after 24 hours.".into()
                } else {
                    "Stored on the server; the agent gets a reference to it, never the value.".into()
                },
                sending: model.secrets_answering.contains(id.as_str()),
            }
        })
        .collect()
}

/// The secondary pull requests (excluding the primary active PR already shown
/// in `pull_request_status` and stack-dismissed tombstones) and issues linked to a thread.
pub(super) fn work_links(shell: &ThreadShell) -> Vec<WorkLinkView> {
    use domovoi_model::typed::PullRequestLinkSource;
    let active_key = crate::pull_request_sheet::active_link(shell)
        .map(|link| crate::pull_request_sheet::link_key(shell, link));
    let pull_requests = shell
        .pull_requests
        .iter()
        .flatten()
        .filter(|link| link.source != PullRequestLinkSource::StackDismissed)
        .filter(|link| {
            active_key.as_deref() != Some(crate::pull_request_sheet::link_key(shell, link).as_str())
        })
        .map(|link| {
            let snapshot = link.snapshot.as_ref();
            WorkLinkView {
                kind: "pull_request".into(),
                label: format!("#{}", link.number),
                title: snapshot.map(|s| s.title.clone()).unwrap_or_default(),
                url: link.url.clone(),
                state: crate::pull_request_sheet::link_state(link).to_owned(),
                pr_key: crate::pull_request_sheet::link_key(shell, link),
            }
        });
    let issues = shell.issues.iter().flatten().map(|issue| WorkLinkView {
        kind: "issue".into(),
        label: if issue.display_key.is_empty() {
            issue.key.key.clone()
        } else {
            issue.display_key.clone()
        },
        title: issue.title.clone(),
        url: issue.url.clone(),
        state: String::new(),
        pr_key: String::new(),
    });
    pull_requests.chain(issues).collect()
}

/// How long a finished step took (0: unknown, or still under way).
pub(super) fn step_duration(item: &TurnItem) -> i64 {
    match (item.started_at(), item.completed_at()) {
        (Some(start), Some(end)) => (crate::app::millis_from_iso(end.as_str())
            - crate::app::millis_from_iso(start.as_str()))
        .max(0),
        _ => 0,
    }
}

/// Thinking has a disclosure only when there is something to read.
pub(super) fn has_readable_content(item: &TurnItem) -> bool {
    !matches!(item, TurnItem::Reasoning(i) if i.text.trim().is_empty())
}

/// A row before the page adds context from surrounding rows and the shell.
pub(super) fn cached_item_view(
    cache: &mut FxHashMap<TurnItemId, BuiltRow>,
    prefixes: &mut FxHashMap<String, markdown::Prefix>,
    item: &Arc<TurnItem>,
    message: Option<&Arc<ConversationMessage>>,
    expanded: bool,
    cwd: &str,
) -> Arc<ItemView> {
    let id = item.id();
    if let Some(built) = cache
        .get(id)
        .filter(|built| built.is_of(item, message, expanded))
    {
        return Arc::clone(&built.row);
    }
    let row = Arc::new(item_view(
        item,
        message.map(Arc::as_ref),
        expanded,
        cwd,
        prefixes,
    ));
    cache.insert(
        id.clone(),
        BuiltRow {
            item: Arc::clone(item),
            message: message.cloned(),
            expanded,
            row: Arc::clone(&row),
        },
    );
    row
}

/// Rebuild a visible streaming row whose surrounding context has not changed.
pub(crate) fn regrown_row(model: &Model, item_id: &str, old: &ItemView) -> Option<Arc<ItemView>> {
    let tid = model.selected_thread.as_deref()?;
    let thread = model.held_thread(tid)?;
    let item = thread.turn_items.shared(item_id)?;
    if !has_readable_content(item) {
        return None;
    }
    let message = item.message_id().and_then(|id| thread.messages.shared(id));
    let cwd = model.thread_cwd(tid).unwrap_or_default();
    let mut cache = model
        .transcript_cache
        .item_cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut prefixes = model
        .transcript_cache
        .markdown_prefixes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut row = cached_item_view(
        &mut cache,
        &mut prefixes,
        item,
        message,
        model.expanded.contains(item_id),
        &cwd,
    );
    if old.find_matches != 0
        || old.find_active
        || old.can_retry
        || !old.group.is_empty()
        || !old.group_summary.is_empty()
        || !old.fold.is_empty()
        || old.starts_turn
        || old.turn_end.is_some()
        || old.mark.is_some()
    {
        carry_context(old, Arc::make_mut(&mut row));
    }
    Some(row)
}

/// What `thread_page` writes on a row from where it stands among the others
/// (the search, its turn, the steps around it), not from its own item: kept
/// when the row alone is built again. A row whose text grew keeps its place.
pub(super) fn carry_context(old: &ItemView, row: &mut ItemView) {
    row.find_matches = old.find_matches;
    row.find_active = old.find_active;
    row.can_retry = old.can_retry;
    row.group.clone_from(&old.group);
    row.group_summary.clone_from(&old.group_summary);
    row.fold.clone_from(&old.fold);
    row.fold_summary.clone_from(&old.fold_summary);
    row.starts_turn = old.starts_turn;
    row.turn_end.clone_from(&old.turn_end);
    row.mark.clone_from(&old.mark);
}

/// Rows that are steps of the agent's work rather than conversation.
pub(super) fn is_step(kind: crate::client::TranscriptRowKind) -> bool {
    matches!(
        kind,
        crate::client::TranscriptRowKind::Command
            | crate::client::TranscriptRowKind::FileChange
            | crate::client::TranscriptRowKind::Tool
            | crate::client::TranscriptRowKind::Reasoning
    )
}

/// How long a finished run took, and when it started (ms).
pub(super) fn run_time(run: &Run) -> (i64, i64) {
    let ms = |at: Option<&Timestamp>| at.map_or(0, |at| crate::app::millis_from_iso(at.as_str()));
    let started = ms(run.started_at.as_ref());
    (started, (ms(run.completed_at.as_ref()) - started).max(0))
}

/// Marks each turn's first row, puts the line that closes it on a finished
/// turn's last one, and lets its last reply start a fork.
pub(crate) fn mark_turns(
    thread: &Thread,
    shown: &[&Arc<TurnItem>],
    items: &mut [Arc<ItemView>],
    checkpoints: &[CheckpointView],
) {
    // The first and last row of each run: a row of no run, or of a message
    // sent meanwhile, can stand between its rows.
    let mut runs: Vec<(&RunId, usize, usize)> = Vec::new();
    let mut places: FxHashMap<&RunId, usize> = FxHashMap::default();
    for (idx, item) in shown.iter().enumerate() {
        if let Some(run) = item.run_id() {
            let place = *places.entry(run).or_insert_with(|| {
                runs.push((run, idx, idx));
                runs.len() - 1
            });
            runs[place].2 = idx;
        }
    }
    if runs.is_empty() {
        return;
    }
    let mut captured: FxHashMap<&RunId, &CheckpointView> = FxHashMap::default();
    if !checkpoints.is_empty() {
        let views: FxHashMap<&str, &CheckpointView> =
            checkpoints.iter().map(|c| (c.id.as_str(), c)).collect();
        for item in shown_items(thread) {
            if let TurnItem::Checkpoint(c) = &**item
                && let (Some(run), Some(view)) =
                    (item.run_id(), views.get(c.checkpoint_id.as_str()))
            {
                captured.insert(run, view);
            }
        }
    }
    for (run_id, first, last) in runs {
        if !items[first].starts_turn {
            Arc::make_mut(&mut items[first]).starts_turn = true;
        }
        let Some(run) = thread.runs.get(run_id) else {
            continue;
        };
        if matches!(
            run.status,
            RunStatus::Running
                | RunStatus::Preparing
                | RunStatus::Starting
                | RunStatus::Waiting
                | RunStatus::Queued
        ) {
            continue;
        }
        let of_run = |idx: usize| shown[idx].run_id() == Some(run_id);
        let reply = (first..=last)
            .rev()
            .find(|&idx| of_run(idx) && items[idx].kind == "assistant");
        let failed =
            (first..=last).any(|idx| of_run(idx) && matches!(&**shown[idx], TurnItem::Error(_)));
        let can_fork = run.status == RunStatus::Completed && reply.is_some();
        // What changed nothing is only there to be reverted to, which a run
        // that failed is not.
        let checkpoint = captured
            .get(run_id)
            .filter(|c| c.files_changed > 0 || (c.can_revert && !failed));
        let (started_ms, duration_ms) = run_time(run);
        if started_ms == 0 && checkpoint.is_none() && reply.is_none() {
            continue;
        }
        let end = TurnEndView {
            reply_id: reply.map(|idx| items[idx].id.clone()).unwrap_or_default(),
            can_fork,
            started_ms,
            duration_ms: if started_ms > 0 { duration_ms } else { 0 },
            checkpoint: checkpoint.map(|c| (*c).clone()),
        };
        if can_fork && let Some(reply) = reply {
            Arc::make_mut(&mut items[reply]).can_fork_here = true;
        }
        Arc::make_mut(&mut items[last]).turn_end = Some(Box::new(end));
    }
}

/// The least steps a finished turn folds away.
pub(super) const FOLD_STEPS: usize = 3;

/// Folds what a completed turn did before its last reply under one line. The
/// person's messages stay, and so does what is a card of its own.
pub(super) fn fold_finished_work(
    thread: &Thread,
    shown: &[&Arc<TurnItem>],
    items: &mut [Arc<ItemView>],
) {
    use crate::client::TranscriptRowKind as Kind;
    let mut of_run: FxHashMap<&RunId, Vec<usize>> = FxHashMap::default();
    for (idx, item) in shown.iter().enumerate() {
        if let Some(run) = item.run_id() {
            of_run.entry(run).or_default().push(idx);
        }
    }
    // The latest turn stays as the reader watched it: folding it would take
    // its height from under them. It folds when the next message is sent.
    let latest = shown
        .iter()
        .enumerate()
        .rev()
        .find(|(idx, item)| item.run_id().is_some() || items[*idx].kind == Kind::User)
        .and_then(|(_, item)| item.run_id());
    for (run_id, rows) in of_run {
        if latest == Some(run_id) {
            continue;
        }
        let Some(run) = thread
            .runs
            .get(run_id)
            .filter(|run| run.status == RunStatus::Completed && run.started_at.is_some())
        else {
            continue;
        };
        let Some(reply) = rows.iter().rposition(|&idx| items[idx].kind == "assistant") else {
            continue;
        };
        let folded: Vec<usize> = rows[..reply]
            .iter()
            .copied()
            .filter(|&idx| {
                let row = &items[idx];
                if matches!(row.status.as_str(), "running" | "waiting" | "pending") {
                    return false;
                }
                match row.kind {
                    Kind::Empty | Kind::User | Kind::Plan | Kind::Error | Kind::Artifact => false,
                    // A step in a group stays with it.
                    _ if !row.group.is_empty() => true,
                    _ => {
                        row.artifact_id.is_none()
                            && row.blocks.iter().all(|block| block.artifact_id.is_none())
                    }
                }
            })
            .collect();
        let steps = folded
            .iter()
            .filter(|&&idx| is_step(items[idx].kind) || items[idx].kind == Kind::Subagent)
            .count();
        if steps < FOLD_STEPS {
            continue;
        }
        let fold = format!("work-{}", run_id.as_str());
        let (_, took) = run_time(run);
        for (at, idx) in folded.into_iter().enumerate() {
            let row = Arc::make_mut(&mut items[idx]);
            row.fold.clone_from(&fold);
            if at == 0 {
                row.fold_summary =
                    format!("Worked for {}", crate::subagents::format_duration(took)).into();
            }
        }
    }
}

/// Folds two or more consecutive steps into a group, summarized on its
/// first row.
pub(crate) fn group_steps(items: &mut [Arc<ItemView>]) {
    let mut i = 0;
    while i < items.len() {
        if !is_step(items[i].kind) {
            i += 1;
            continue;
        }
        let start = i;
        while i < items.len() && is_step(items[i].kind) {
            i += 1;
        }
        if i - start < 2 {
            continue;
        }
        let summary = group_summary(&items[start..i]);
        let group = items[start].id.clone();
        for row in &mut items[start..i] {
            Arc::make_mut(row).group.clone_from(&group);
        }
        Arc::make_mut(&mut items[start]).group_summary = summary.into();
    }
}

/// What a group of steps did, most telling first: "Edited 2 files (+40 −12),
/// ran 5 commands, read 14 files and 3 other steps · 1 failed"; while one of
/// them runs, that one ("Reading present.rs…"); of thinking alone "Thought it over".
pub(super) fn group_summary(rows: &[Arc<ItemView>]) -> String {
    if let Some(live) = rows
        .iter()
        .rev()
        .find(|r| r.status == "running" && !r.verb.is_empty())
    {
        let line = if live.title.is_empty() {
            live.verb.clone()
        } else {
            format!("{} {}", live.verb, live.title)
        };
        return format!(
            "{}…",
            domovoi_model::typed::first_line_clipped(&line, 120).unwrap_or(line)
        );
    }
    let distinct = |wanted: &dyn Fn(&ItemView) -> bool| -> usize {
        let mut seen: Vec<&str> = rows
            .iter()
            .filter(|r| wanted(r))
            .map(|r| r.title.as_ref())
            .collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    };
    let count = |wanted: &dyn Fn(&ItemView) -> bool| rows.iter().filter(|r| wanted(r)).count();
    let edits = distinct(&|r| r.kind == "file_change");
    let (added, removed) = rows
        .iter()
        .filter_map(|r| r.diff.as_deref())
        .fold((0, 0), |(a, d), diff| {
            (a + diff.additions, d + diff.deletions)
        });
    let edited = match (edits, added + removed) {
        (0, _) => String::new(),
        (n, 0) => format!("edited {}", plural(n, "file", "files")),
        (n, _) => format!(
            "edited {} (+{added} −{removed})",
            plural(n, "file", "files")
        ),
    };
    let searches = count(&|r| r.icon == "search");
    let searched = match searches {
        1 => rows
            .iter()
            .find(|r| r.icon == "search")
            .map(|r| {
                format!(
                    "searched for {}",
                    domovoi_model::typed::clip_chars(&r.title, 40)
                )
            })
            .unwrap_or_default(),
        n => counted(n, "searched", "time", "times"),
    };
    let parts: [(usize, String); 9] = [
        (edits, edited),
        (
            count(&|r| r.icon == "command"),
            counted(
                count(&|r| r.icon == "command"),
                "ran",
                "command",
                "commands",
            ),
        ),
        (
            count(&|r| r.icon == "read"),
            counted(distinct(&|r| r.icon == "read"), "read", "file", "files"),
        ),
        (
            count(&|r| r.icon == "image"),
            counted(
                distinct(&|r| r.icon == "image"),
                "viewed",
                "image",
                "images",
            ),
        ),
        (searches, searched),
        (
            count(&|r| r.icon == "list"),
            counted(count(&|r| r.icon == "list"), "listed", "folder", "folders"),
        ),
        (
            count(&|r| r.icon == "web"),
            counted(
                count(&|r| r.icon == "web"),
                "searched the web",
                "time",
                "times",
            ),
        ),
        (
            count(&|r| r.icon == "fetch"),
            counted(count(&|r| r.icon == "fetch"), "fetched", "page", "pages"),
        ),
        (
            count(&|r| {
                r.kind != "reasoning"
                    && !matches!(
                        r.icon.as_str(),
                        "command" | "read" | "image" | "search" | "list" | "web" | "fetch" | "edit"
                    )
            }),
            String::new(),
        ),
    ];
    let mut shown: Vec<&str> = vec![];
    let mut others = 0;
    for (n, text) in &parts {
        if *n == 0 {
            continue;
        }
        if shown.len() < 3 && !text.is_empty() {
            shown.push(text);
        } else {
            others += n;
        }
    }
    let mut summary = match (shown.len(), others) {
        (0, 0) => "thought it over".to_owned(),
        (0, n) => counted(n, "used", "tool", "tools"),
        (_, 0) => sentence(&shown),
        (_, n) => format!(
            "{} and {}",
            shown.join(", "),
            plural(n, "other step", "other steps")
        ),
    };
    let failed = rows
        .iter()
        .filter(|r| r.badge_tone == "failed" || r.status == "failed")
        .count();
    if failed > 0 {
        summary.push_str(&format!(" · {failed} failed"));
    }
    if let Some(first) = summary.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    summary
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub(super) fn counted(n: usize, did: &str, one: &str, many: &str) -> String {
    format!("{did} {}", plural(n, one, many))
}

/// "a, b and c".
pub(super) fn sentence(parts: &[&str]) -> String {
    match parts {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The images a step looked at or made, whose URLs have come.
pub(super) fn step_images(model: &Model, item: &TurnItem, cwd: &str) -> Vec<ImageView> {
    let id = item.id().as_str();
    tools::image_sources(item, cwd)
        .into_iter()
        .filter_map(|source| {
            image_view(model, &source.key(id), source.name())
                .filter(|image| !image.url.contains("/api/assets/none/"))
        })
        .collect()
}

/// The most images a folded group shows.
pub(super) const GROUP_IMAGES: usize = 6;

/// A group's first row carries the images its steps viewed, so a folded
/// group still shows them.
pub(super) fn gather_group_images(items: &mut [Arc<ItemView>]) {
    let mut i = 0;
    while i < items.len() {
        if items[i].group.is_empty() || items[i].group_summary.is_empty() {
            i += 1;
            continue;
        }
        let start = i;
        let group = items[start].group.clone();
        let mut gathered: Vec<ImageView> = vec![];
        while i < items.len() && items[i].group == group {
            for image in &items[i].images {
                if gathered.len() < GROUP_IMAGES && !gathered.iter().any(|g| g.url == image.url) {
                    gathered.push(image.clone());
                }
            }
            i += 1;
        }
        if !gathered.is_empty() {
            Arc::make_mut(&mut items[start]).group_images = gathered;
        }
    }
}

/// A user message's images whose URLs have come.
pub(crate) fn images(model: &Model, message: &ConversationMessage) -> Vec<ImageView> {
    message
        .attachments
        .iter()
        .filter_map(|attachment| {
            let ChatAttachment::Image(image) = attachment else {
                return None;
            };
            image_view(model, &image.id, image.name.clone())
        })
        .collect()
}

/// The image whose URL is `asset_urls[key]`, once it has come. While it is
/// asked for again the last answer's stays shown: a shell that holds the
/// bytes under `cache_key` does not need the URL to work.
pub(super) fn image_view(model: &Model, key: &str, name: String) -> Option<ImageView> {
    let detail = model.asset_details.get(key);
    let url = model
        .asset_urls
        .get(key)
        .filter(|url| !url.is_empty())
        .or_else(|| detail.map(|d| &d.url).filter(|url| !url.is_empty()))?;
    let absolute = |relative: &str| {
        if relative.is_empty() {
            String::new()
        } else {
            format!("{}{relative}", model.server_url)
        }
    };
    let fresh = detail.filter(|d| d.url == *url);
    Some(ImageView {
        name,
        url: absolute(url),
        thumb_url: fresh
            .map(|d| absolute(&d.thumbnail_url))
            .unwrap_or_default(),
        cache_key: detail.map(|d| d.cache_key.clone()).unwrap_or_default(),
        width: detail.map_or(0, |d| d.width),
        height: detail.map_or(0, |d| d.height),
    })
}

/// The request a turn item asks the user to answer.
pub(super) fn request_of(item: &TurnItem) -> Option<&RuntimeRequestId> {
    match item {
        TurnItem::ApprovalRequest(approval) => Some(&approval.request_id),
        TurnItem::UserInputRequest(question) => Some(&question.request_id),
        _ => None,
    }
}

/// The thread's queued runs, in the order they run.
pub(super) fn queued_runs(thread: &Thread) -> Vec<&Run> {
    let mut queued: Vec<&Run> = thread
        .runs
        .iter()
        .filter(|r| r.status == RunStatus::Queued)
        .collect();
    queued.sort_by_key(|r| (r.queue_position.flatten().unwrap_or(u64::MAX), r.ordinal));
    queued
}

pub(super) fn working_activity<'a>(
    run_id: &RunId,
    items: impl DoubleEndedIterator<Item = (Option<&'a RunId>, &'a ItemView)> + Clone,
) -> Option<WorkingActivityView> {
    let mut current = items
        .rev()
        .filter_map(|(id, row)| (id == Some(run_id)).then_some(row));
    let live_step = |row: &ItemView| is_step(row.kind) && row.status == "running";
    let kind = current
        .clone()
        .find(|row| live_step(row) || row.kind == "assistant" && row.streaming)
        .map(|row| row.kind.as_str().to_owned());
    let step_item_id = current
        .clone()
        .find(|row| live_step(row))
        .or_else(|| current.find(|row| is_step(row.kind)))
        .map(|row| row.id.clone());
    (kind.is_some() || step_item_id.is_some()).then_some(WorkingActivityView { kind, step_item_id })
}

/// The thread's items that get a row, in order: readable ones, without
/// those another row already shows.
pub(crate) fn shown_rows(thread: &Thread) -> Vec<&Arc<TurnItem>> {
    let visible: Vec<_> = shown_items(thread)
        .into_iter()
        .filter(|item| has_readable_content(item))
        .collect();
    let runs_with = |wanted: fn(&TurnItem) -> bool| -> FxHashSet<&RunId> {
        visible
            .iter()
            .filter(|i| wanted(i))
            .filter_map(|i| i.run_id())
            .collect()
    };
    // A turn whose to-dos came as a list doesn't show the tool call too.
    let todo_runs = runs_with(|i| matches!(i, TurnItem::TodoList(_)));
    // A question asked as a tool call is shown by its question's card.
    let question_runs = runs_with(|i| matches!(i, TurnItem::UserInputRequest(_)));
    let message_question_calls: FxHashSet<_> = visible
        .iter()
        .filter_map(|item| {
            let TurnItem::UserInputRequest(question) = &***item else {
                return None;
            };
            question.response_mode.as_ref()?;
            Some((
                question.run_id.as_ref()?,
                question.native_item_ref.as_ref()?.native_id.as_deref()?,
            ))
        })
        .collect();
    let in_runs =
        |item: &TurnItem, runs: &FxHashSet<&RunId>| item.run_id().is_some_and(|r| runs.contains(r));
    visible
        .into_iter()
        .filter(|item| match &***item {
            // It is part of its turn's end.
            TurnItem::Checkpoint(_) => false,
            TurnItem::DynamicTool(tool) => match tool.tool_name.as_deref() {
                Some("TodoWrite") => !in_runs(item, &todo_runs),
                name if is_steps_tool(name) => !in_runs(item, &todo_runs),
                Some("AskUserQuestion") => !in_runs(item, &question_runs),
                Some("ask_question") => !tool
                    .run_id
                    .as_ref()
                    .zip(
                        tool.native_item_ref
                            .as_ref()
                            .and_then(|native| native.native_id.as_deref()),
                    )
                    .is_some_and(|call| message_question_calls.contains(&call)),
                // The plan it proposed is its own row.
                Some("ExitPlanMode") => false,
                _ => true,
            },
            _ => true,
        })
        .collect()
}

/// The approvals and questions the thread waits on you for.
pub(super) fn request_views(model: &Model, thread: &Thread) -> Vec<RequestView> {
    thread
        .runtime_requests
        .iter()
        .filter(|r| r.status == RuntimeRequestStatus::Pending)
        .map(|r| {
            let items = thread.turn_items.as_slice();
            let item = items.iter().find(|i| request_of(i) == Some(&r.id));
            // An edit waiting for approval: the change it would make, from
            // the provider's item the request belongs to (same native item).
            let files = item
                .filter(|it| it.native_item_ref().is_some())
                .map(|it| {
                    let edits: Vec<&Arc<TurnItem>> = items
                        .iter()
                        .filter(|other| {
                            matches!(&***other, TurnItem::FileChange(_))
                                && other.native_item_ref() == it.native_item_ref()
                        })
                        .collect();
                    let mut cache = model
                        .transcript_cache
                        .approval_diffs
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    match cache.get(r.id.as_str()) {
                        // Worked out from these very edits: none has changed since.
                        Some((from, files))
                            if from.len() == edits.len()
                                && from.iter().zip(&edits).all(|(a, b)| Arc::ptr_eq(a, b)) =>
                        {
                            files.clone()
                        }
                        _ => {
                            let files: Vec<DiffFileView> = edits
                                .iter()
                                .flat_map(|edit| match &***edit {
                                    TurnItem::FileChange(change) => file_change_diffs(change),
                                    _ => vec![],
                                })
                                .collect();
                            if cache.len() >= 16 {
                                cache.clear(); // answered requests' diffs, now and then
                            }
                            cache.insert(
                                r.id.as_str().to_owned(),
                                (edits.into_iter().cloned().collect(), files.clone()),
                            );
                            files
                        }
                    }
                })
                .unwrap_or_default();
            let (prompt, asks) = match item.map(|i| &**i) {
                Some(TurnItem::ApprovalRequest(approval)) => (approval.prompt.as_deref(), vec![]),
                Some(TurnItem::UserInputRequest(question)) => (None, questions(question)),
                _ => (None, vec![]),
            };
            let asked = if r.kind == RuntimeRequestKind::UserInput {
                "The agent has a question"
            } else {
                "Approval required"
            };
            let for_thread = r.native_request_ref.as_ref().is_some_and(|native| {
                matches!(native.driver.as_str(), "claudeAgent" | "antigravity")
            });
            let session_label = if for_thread {
                "Allow for Thread"
            } else {
                "Allow for Session"
            }
            .to_owned();
            RequestView {
                id: r.id.as_str().to_owned(),
                kind: r.kind.as_str().to_owned(),
                prompt: prompt.unwrap_or(asked).to_owned(),
                detail: None,
                questions: asks,
                files,
                session_label,
            }
        })
        .collect()
}
