//! The artifacts a thread made, collected from its rows.

use super::*;

/// Collects all artifacts from the thread (explicit MCP/Claude tools, inline
/// HTML/SVG/React/Mermaid blocks, and previewable workspace files), grouping
/// versions and stamping artifact metadata onto `items` and their blocks.
pub(super) fn collect_and_stamp_artifacts(
    thread: &Thread,
    items: &mut [Arc<ItemView>],
    mut progress: Option<&mut PlanProgressView>,
    cwd: &str,
) -> Vec<crate::artifacts::CollectedArtifact> {
    let raw_by_id: FxHashMap<&str, &TurnItem> = thread
        .turn_items
        .iter()
        .map(|i| (i.id().as_str(), i))
        .collect();
    let mut collector = crate::artifacts::Collector::default();
    let mut plans_with_rows = FxHashSet::default();
    let streaming_plans: FxHashSet<String> = items
        .iter()
        .filter(|row| row.kind == "plan" && row.streaming)
        .map(|row| row.plan_id.clone())
        .collect();

    for row in items.iter_mut() {
        let raw = raw_by_id.get(row.id.as_str()).copied();
        if row.kind == "plan" && !row.plan_id.is_empty() {
            let saved = match thread.plans.get(row.plan_id.as_str()) {
                Some(PlanArtifact::ProposedPlan(plan)) => Some(plan),
                _ => None,
            };
            let run = raw
                .and_then(TurnItem::run_id)
                .or_else(|| saved.and_then(|plan| plan.run_id.as_ref()));
            let rolled_back = run
                .and_then(|id| thread.runs.get(id))
                .is_some_and(|run| run.status == RunStatus::RolledBack);
            if !streaming_plans.contains(&row.plan_id)
                && !rolled_back
                && saved.is_none_or(|plan| {
                    plan.status != PlanStatus::Draft
                        && (plan.markdown.trim().is_empty() || plan.markdown == row.text)
                })
                && plans_with_rows.insert(row.plan_id.clone())
            {
                let mirror = progress
                    .as_deref_mut()
                    .filter(|plan| plan.plan_id == row.plan_id && plan.blocks == row.blocks);
                let row = Arc::make_mut(row);
                stamp_plan_diagrams(&mut collector, &row.plan_id, &row.id, &mut row.blocks);
                if let Some(plan) = mirror {
                    plan.blocks = row.blocks.clone();
                }
            }
        }
        if row.kind == "artifact"
            && let Some(TurnItem::DynamicTool(tool)) = raw
        {
            let meta = dynamic_tool_artifact_meta(tool);
            let normalized_path = meta
                .path
                .as_deref()
                .and_then(|p| crate::artifacts::workspace_artifact_path(cwd, p));
            let (id, version) = collector.push(crate::artifacts::EntryInput {
                explicit_id: meta.explicit_id,
                item_id: row.id.clone(),
                title: meta.title.clone(),
                kind: meta.kind.clone(),
                language: meta.language,
                source: meta.content,
                path: normalized_path,
                hosted_url: meta.hosted_url.clone(),
                summary: meta.summary,
                streaming: row.streaming,
            });
            let row = Arc::make_mut(row);
            row.artifact_id = Some(id);
            row.artifact_title = meta.title;
            row.artifact_kind = meta.kind;
            row.artifact_version = version;
            row.artifact_hosted_url = meta.hosted_url;
            continue;
        }

        if row.kind == "assistant" && !row.streaming {
            let mut block_stamps: Vec<(usize, String, String, String, u32)> = Vec::new();
            let mut linked_paths: Vec<String> = Vec::new();
            for (idx, block) in row.blocks.iter().enumerate() {
                let block_kind = if block.kind == "html_document" {
                    Some("html")
                } else if block.kind == "svg_document" {
                    Some("svg")
                } else if block.kind == "code" && block.fence_closed {
                    crate::artifacts::artifact_kind_for_language(&block.language)
                } else {
                    None
                };
                if let Some(kind) = block_kind {
                    let title = crate::artifacts::extract_title(kind, &block.text, None);
                    let lang = if block.language.is_empty() {
                        kind.to_owned()
                    } else {
                        block.language.clone()
                    };
                    let (id, version) = collector.push(crate::artifacts::EntryInput {
                        explicit_id: None,
                        item_id: format!("{}:{idx}", row.id),
                        title: title.clone(),
                        kind: kind.to_owned(),
                        language: lang,
                        source: Some(block.text.clone()),
                        path: None,
                        hosted_url: None,
                        summary: String::new(),
                        streaming: false,
                    });
                    block_stamps.push((idx, id, title, kind.to_owned(), version));
                }
                for run in block.runs.iter().chain(block.cell_runs.iter().flatten()) {
                    if let Some(link) = &run.workspace_link {
                        linked_paths.push(link.clone());
                    }
                }
            }
            if !block_stamps.is_empty() {
                let blocks = Arc::make_mut(&mut Arc::make_mut(row).blocks);
                for (idx, id, title, kind, version) in block_stamps {
                    if let Some(b) = blocks.get_mut(idx) {
                        b.artifact_id = Some(id);
                        b.artifact_title = title;
                        b.artifact_kind = kind;
                        b.artifact_version = version;
                    }
                }
            }
            for candidate in linked_paths {
                if let Some(path) = crate::artifacts::workspace_artifact_path(cwd, &candidate)
                    && let Some(kind) = crate::artifacts::artifact_kind_for_path(&path)
                {
                    let title = crate::artifacts::extract_title(kind, "", Some(&path));
                    collector.push(crate::artifacts::EntryInput {
                        explicit_id: None,
                        item_id: row.id.clone(),
                        title,
                        kind: kind.to_owned(),
                        language: crate::highlight::language_for_path(&path),
                        source: None,
                        path: Some(path),
                        hosted_url: None,
                        summary: String::new(),
                        streaming: false,
                    });
                }
            }
        }

        if !row.artifact_paths.is_empty() && !row.streaming {
            let mut first_stamp: Option<(String, String, String, u32)> = None;
            for candidate in &row.artifact_paths {
                if let Some(path) = crate::artifacts::workspace_artifact_path(cwd, candidate)
                    && let Some(kind) = crate::artifacts::artifact_kind_for_path(&path)
                {
                    let title = crate::artifacts::extract_title(kind, "", Some(&path));
                    let (id, version) = collector.push(crate::artifacts::EntryInput {
                        explicit_id: None,
                        item_id: row.id.clone(),
                        title: title.clone(),
                        kind: kind.to_owned(),
                        language: crate::highlight::language_for_path(&path),
                        source: None,
                        path: Some(path),
                        hosted_url: None,
                        summary: String::new(),
                        streaming: false,
                    });
                    if first_stamp.is_none() {
                        first_stamp = Some((id, title, kind.to_owned(), version));
                    }
                }
            }
            if let Some((id, title, kind, version)) = first_stamp {
                let row = Arc::make_mut(row);
                row.artifact_id = Some(id);
                row.artifact_title = title;
                row.artifact_kind = kind;
                row.artifact_version = version;
            }
        }
    }

    // Older plans, or plans outside the loaded transcript, can have only the saved Markdown.
    for saved in thread.plans.iter() {
        let PlanArtifact::ProposedPlan(plan) = saved else {
            continue;
        };
        let id = plan.id.as_str();
        if plans_with_rows.contains(id)
            || streaming_plans.contains(id)
            || plan.status == PlanStatus::Draft
            || plan
                .run_id
                .as_ref()
                .and_then(|id| thread.runs.get(id))
                .is_some_and(|run| run.status == RunStatus::RolledBack)
            || !plan
                .markdown
                .as_bytes()
                .windows(7)
                .any(|word| word.eq_ignore_ascii_case(b"mermaid"))
        {
            continue;
        }
        let mirror = progress
            .as_deref_mut()
            .filter(|progress| progress.plan_id == id);
        let mut blocks = mirror.as_ref().map_or_else(
            || markdown::parse(&plan.markdown).into(),
            |progress| progress.blocks.clone(),
        );
        stamp_plan_diagrams(&mut collector, id, "", &mut blocks);
        if let Some(progress) = mirror {
            progress.blocks = blocks;
        }
    }

    collector.finish()
}

pub(super) fn stamp_plan_diagrams(
    collector: &mut crate::artifacts::Collector,
    plan_id: &str,
    item_id: &str,
    blocks: &mut Arc<Vec<MarkdownBlock>>,
) {
    let mut heading = "";
    let mut stamps = vec![];
    for (index, block) in blocks.iter().enumerate() {
        if block.kind == "heading" {
            heading = block.text.trim();
        }
        if block.kind != "code"
            || !block.fence_closed
            || !block.language.eq_ignore_ascii_case("mermaid")
            || block.text.trim().is_empty()
        {
            continue;
        }
        let number = stamps.len() + 1;
        let title = if heading.is_empty() {
            format!("Plan diagram {number}")
        } else {
            format!("{heading} · Diagram {number}")
        };
        let (id, version) = collector.push(crate::artifacts::EntryInput {
            explicit_id: Some(format!("plan-diagram:{plan_id}:{number}")),
            item_id: item_id.to_owned(),
            title: title.clone(),
            kind: "mermaid".into(),
            language: "mermaid".into(),
            source: Some(block.text.clone()),
            path: None,
            hosted_url: None,
            summary: String::new(),
            streaming: false,
        });
        stamps.push((index, id, title, version));
    }
    if !stamps.is_empty() {
        let blocks = Arc::make_mut(blocks);
        for (index, id, title, version) in stamps {
            let block = &mut blocks[index];
            block.artifact_id = Some(id);
            block.artifact_title = title;
            block.artifact_kind = "mermaid".into();
            block.artifact_version = version;
        }
    }
}

/// Collects the active thread's artifacts for update-time actions (`OpenArtifact`,
/// `SelectArtifactVersion`, `AskAboutArtifact`).
pub fn collect_artifacts_for_model(model: &Model) -> Vec<crate::artifacts::CollectedArtifact> {
    thread_page(model)
        .map(|(_, collected)| collected)
        .unwrap_or_default()
}
