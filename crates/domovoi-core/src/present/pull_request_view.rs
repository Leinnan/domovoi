//! Pull requests and their review.

use super::*;

pub(super) fn format_breakdown(b: &domovoi_model::typed::PullRequestChangeBreakdown) -> String {
    let buckets = [
        ("Code", b.code),
        ("Tests", b.tests),
        ("Mocks", b.mocks),
        ("Generated", b.generated),
        ("Docs", b.docs),
    ];
    let parts: Vec<String> = buckets
        .into_iter()
        .filter(|(_, c)| c.additions > 0 || c.deletions > 0)
        .map(|(label, c)| format!("{label} +{} −{}", c.additions, c.deletions))
        .collect();
    parts.join(" · ")
}

pub(super) fn pr_guide_view(p: &crate::model::Pages) -> Option<PullRequestGuideView> {
    if p.pr_guide_loading {
        return Some(PullRequestGuideView {
            status: "running".into(),
            ..Default::default()
        });
    }
    if let Some(err) = &p.pr_guide_error {
        return Some(PullRequestGuideView {
            status: "failed".into(),
            error: Some(err.clone()),
            ..Default::default()
        });
    }
    let res = p.pr_guide.as_ref()?;
    match &res.run {
        Some(domovoi_model::typed::PullRequestGuideRun::Running { .. }) => {
            return Some(PullRequestGuideView {
                status: "running".into(),
                ..Default::default()
            });
        }
        Some(domovoi_model::typed::PullRequestGuideRun::Failed { detail, .. })
            if res.guide.is_none() =>
        {
            return Some(PullRequestGuideView {
                status: "failed".into(),
                error: Some(detail.clone()),
                ..Default::default()
            });
        }
        _ => {}
    }
    let Some(guide) = &res.guide else {
        return Some(PullRequestGuideView {
            status: "idle".into(),
            ..Default::default()
        });
    };
    let is_stale = res
        .current_head_sha
        .as_deref()
        .is_some_and(|head| !head.is_empty() && head != guide.head_sha);
    let error = match &res.run {
        Some(domovoi_model::typed::PullRequestGuideRun::Failed { detail, .. }) => {
            Some(detail.clone())
        }
        _ => None,
    };
    Some(PullRequestGuideView {
        status: "ready".into(),
        is_stale,
        error,
        stops: guide
            .stops
            .iter()
            .map(|stop| PullRequestGuideStopView {
                title: stop.title.clone(),
                summary: stop.summary.clone(),
                attention_kind: stop
                    .attention
                    .as_ref()
                    .map(|a| a.kind.clone())
                    .unwrap_or_default(),
                attention_note: stop
                    .attention
                    .as_ref()
                    .map(|a| a.note.clone())
                    .unwrap_or_default(),
                files: stop
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .chain(
                        stop.excerpts
                            .iter()
                            .map(|e| format!("{}:{}-{}", e.path, e.start, e.end)),
                    )
                    .collect(),
                questions: stop.questions.clone(),
            })
            .collect(),
    })
}

pub(super) fn pull_requests(model: &Model) -> PullRequestsView {
    let p = &model.pages;
    let detail = p.pr_detail.as_ref();
    let summary = p.pr_summary.as_ref().or_else(|| detail.map(|d| &d.summary));
    let text = |value: Option<&str>| value.unwrap_or_default().to_owned();
    let to_comment = |comment: &domovoi_model::typed::PullRequestComment| WorkCommentView {
        author: text(comment.author.as_ref().map(|a| a.login.as_str())),
        time: comment.created_at.as_str().to_owned(),
        body: markdown::parse(&comment.body),
        url: comment.url.clone().unwrap_or_default(),
    };
    PullRequestsView {
        loading: p.prs_loading,
        error: p.prs_error.clone(),
        notice: p.prs_notice.clone(),
        project_id: p.prs_project.clone(),
        state_filter: if p.prs_state.is_empty() {
            "open".into()
        } else {
            p.prs_state.clone()
        },
        query: p.prs_query.clone(),
        involvement: p.prs_involvement.clone(),
        checks_filter: p.prs_checks.clone(),
        review_filter: p.prs_review.clone(),
        draft_filter: p.prs_draft.clone(),
        truncated: p.prs_truncated,
        project_errors: p.prs_project_errors.clone(),
        viewers: p.prs_viewers.clone(),
        integration: p.integration.clone(),
        busy: p.pr_busy.is_some(),
        items: p
            .prs
            .iter()
            .map(|e| PullRequestRowView {
                key: pr_key(e),
                repository: e.repository.clone(),
                number: narrow(e.number),
                title: e.title.clone(),
                author: text(e.author.as_ref().map(|author| author.login.as_str())),
                state: e.state.as_str().to_owned(),
                draft: e.is_draft,
                url: e.url.clone(),
                head: e.head_branch.clone(),
                base: e.base_branch.clone(),
                age: age_label(model.shown_ms, e.updated_at.as_str()),
                checks: if e.state == domovoi_model::typed::PullRequestState::Open {
                    text(e.checks_state.as_ref().map(|checks| checks.as_str()))
                } else {
                    String::new()
                },
                review_status: if e.state == domovoi_model::typed::PullRequestState::Open {
                    text(e.review_decision.as_ref().map(|review| review.as_str()))
                } else {
                    String::new()
                },
                review_requested: e.state == domovoi_model::typed::PullRequestState::Open
                    && e.viewer_review_requested,
                additions: narrow(e.additions),
                deletions: narrow(e.deletions),
            })
            .collect(),
        selected: p.pr_entry.as_ref().map(|entry| {
            let key = pr_key(entry);
            let activity = p.pr_conversation.as_ref();
            let permission = detail.map(|d| &d.viewer_permissions);
            let mut conversation: Vec<WorkCommentView> = activity
                .into_iter()
                .flat_map(|a| &a.comments)
                .map(to_comment)
                .collect();
            conversation.sort_by(|a, b| a.time.cmp(&b.time));
            let review_threads: Vec<PullRequestReviewThreadView> = activity
                .into_iter()
                .flat_map(|a| a.review_threads.iter().chain(&a.overview_threads))
                .map(|thread| PullRequestReviewThreadView {
                    id: thread.id.clone(),
                    path: thread.path.clone().unwrap_or_default(),
                    line: thread.line.map_or(0, narrow),
                    side: thread.side.clone().unwrap_or_default(),
                    resolved: thread.is_resolved,
                    outdated: thread.is_outdated,
                    can_resolve: thread.can_resolve || permission.is_some_and(|perm| perm.resolve),
                    comments: thread.comments.iter().map(to_comment).collect(),
                })
                .collect();
            let author = summary
                .and_then(|s| s.author.as_ref().and_then(|a| a.as_ref()))
                .or(entry.author.as_ref())
                .map(|a| a.login.clone())
                .unwrap_or_default();
            let state_enum = summary.map_or(&entry.state, |d| &d.state);
            let is_open = *state_enum == domovoi_model::typed::PullRequestState::Open;
            let review_status = if is_open {
                summary
                    .and_then(|s| s.review_decision.as_ref().and_then(|r| r.as_ref()))
                    .or(entry.review_decision.as_ref())
                    .map(|r| r.as_str().to_owned())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let files = p
                .pr_files
                .as_ref()
                .map(|(files, _)| {
                    files
                        .iter()
                        .map(|f| {
                            let mut f = f.clone();
                            f.viewed = p.pr_files_viewed.contains(&f.path);
                            f
                        })
                        .collect()
                })
                .unwrap_or_default();
            PullRequestDetailView {
                title: summary
                    .map(|d| d.title.clone())
                    .unwrap_or_else(|| entry.title.clone()),
                body: markdown::parse(detail.map(|d| d.body.as_str()).unwrap_or_default()),
                url: summary
                    .map(|d| d.url.clone())
                    .unwrap_or_else(|| entry.url.clone()),
                state: state_enum.as_str().to_owned(),
                additions: summary.and_then(|d| d.additions).map_or(0, narrow),
                deletions: summary.and_then(|d| d.deletions).map_or(0, narrow),
                changed_files: summary.and_then(|d| d.changed_files).map_or(0, narrow),
                checks: detail
                    .into_iter()
                    .flat_map(|d| &d.checks)
                    .map(|c| CheckView {
                        name: c.name.clone(),
                        status: c.status.as_str().to_owned(),
                        description: c.description.clone().unwrap_or_default(),
                        required: c.required == Some(true),
                        url: c.url.clone().unwrap_or_default(),
                    })
                    .collect(),
                loading: detail.is_none() && p.pr_detail_error.is_none(),
                draft: summary.and_then(|d| d.is_draft).unwrap_or(entry.is_draft),
                number: narrow(entry.number),
                base: summary
                    .map(|d| &d.base_branch)
                    .unwrap_or(&entry.base_branch)
                    .clone(),
                head: summary
                    .map(|d| &d.head_branch)
                    .unwrap_or(&entry.head_branch)
                    .clone(),
                ai_review: pr_review_view(p),
                error: p.pr_detail_error.clone(),
                repository: entry.repository.clone(),
                provider: entry.provider.clone(),
                author,
                review_status,
                merge_status: text(detail.and_then(|d| d.merge_blocker.as_deref()).or_else(|| {
                    summary
                        .and_then(|s| s.mergeability.as_ref())
                        .map(|m| m.as_str())
                })),
                reviewers: detail
                    .map(|d| d.reviewers.iter().map(|r| r.login.clone()).collect())
                    .unwrap_or_default(),
                labels: detail
                    .map(|d| d.labels.iter().map(|l| l.name.clone()).collect())
                    .unwrap_or_else(|| entry.labels.iter().map(|l| l.name.clone()).collect()),
                behind_by: detail.and_then(|d| d.behind_by).map_or(0, narrow),
                update_methods: permission
                    .and_then(|p| p.update_methods.clone())
                    .unwrap_or_default(),
                auto_merge_enabled: summary
                    .and_then(|s| s.auto_merge_enabled)
                    .or_else(|| detail.map(|d| d.auto_merge_enabled))
                    .unwrap_or(false),
                allowed_actions: permission
                    .into_iter()
                    .flat_map(|p| &p.actions)
                    .map(|a| a.as_str().to_owned())
                    .collect(),
                merge_methods: detail
                    .map(|d| {
                        let m = &d.merge_capabilities;
                        [
                            (m.merge, "merge"),
                            (m.squash, "squash"),
                            (m.rebase, "rebase"),
                        ]
                        .into_iter()
                        .filter(|(allowed, _)| *allowed)
                        .map(|(_, method)| method.to_owned())
                        .collect()
                    })
                    .unwrap_or_default(),
                review_verdicts: permission.map(|p| p.verdicts.clone()).unwrap_or_default(),
                can_comment: permission.is_some_and(|p| p.comment),
                linked_threads: p
                    .pr_linked_threads
                    .iter()
                    .filter(|t| t.archived_at.is_none())
                    .map(|t| PullRequestLinkedThreadView {
                        id: t.id.clone(),
                        title: t.title.clone(),
                        settled: t.settled,
                    })
                    .collect(),
                conversation,
                review_threads,
                conversation_loading: activity.is_none() && p.pr_conversation_error.is_none(),
                conversation_error: p.pr_conversation_error.clone(),
                conversation_truncated: activity
                    .is_some_and(|a| a.comments_truncated || a.review_threads_truncated),
                files,
                files_loading: p.pr_files_loading,
                files_loaded: p.pr_files.is_some(),
                files_truncated: p.pr_files.as_ref().is_some_and(|(_, truncated)| *truncated),
                files_error: p.pr_files_error.clone(),
                submission_result: p
                    .pr_submission
                    .as_ref()
                    .filter(|(target, _)| target == &key)
                    .map(|(_, error)| error.clone().unwrap_or_default()),
                review_guide: pr_guide_view(p),
                breakdown_summary: p
                    .pr_breakdown
                    .as_ref()
                    .map(format_breakdown)
                    .unwrap_or_default(),
                key,
            }
        }),
    }
}

pub(super) fn pr_review_view(p: &crate::model::Pages) -> Option<PrReviewView> {
    let res = p.pr_review.as_ref();
    let run = res.and_then(|r| r.run.as_ref());
    if run.is_none() && !p.pr_review_busy {
        return None;
    }
    let Some(run) = run else {
        return Some(PrReviewView {
            status: "running".into(),
            phase: "starting".into(),
            phase_message: p.pr_review_phase_message.clone(),
            busy: true,
            ..Default::default()
        });
    };
    let findings: Vec<PrReviewFindingView> = res
        .into_iter()
        .flat_map(|r| &r.findings)
        .map(|f| PrReviewFindingView {
            id: f.id.clone(),
            kind: f.kind.clone(),
            severity: f.severity.clone(),
            title: f.title.clone(),
            detail: f.detail.clone(),
            action: f.action.clone(),
            path: f.path.clone().unwrap_or_default(),
            line: f.line.map_or(0, narrow),
            side: f.side.clone().unwrap_or_default(),
            evidence_quotes: f
                .evidence
                .iter()
                .map(|e| format!("{}:{} — {}", e.path, e.line, e.quote))
                .collect(),
            counter_evidence: f
                .counter_evidence
                .iter()
                .map(|e| format!("{}:{} — {}", e.path, e.line, e.quote))
                .collect::<Vec<_>>()
                .join("\n"),
            selected: f.selected,
            source_stage: f.source_stage.clone(),
        })
        .collect();
    let selected_count = findings.iter().filter(|f| f.selected).count() as u32;
    let current_head = res.and_then(|r| r.current_head_sha.as_deref());
    let is_stale = current_head.is_some_and(|h| !h.is_empty() && h != run.head_sha);
    let busy = p.pr_review_busy || matches!(run.status.as_str(), "queued" | "running");
    let usage_summary = {
        let mut parts = Vec::new();
        if let Some(model) = run.model_selection.as_ref()
            && !model.model.is_empty()
        {
            parts.push(model.model.clone());
        }
        if let Some(u) = run.usage.as_ref() {
            let tokens = u.input_tokens + u.output_tokens;
            let secs = u.duration_ms / 1000;
            if tokens > 0 {
                parts.push(format!("{tokens} tokens"));
            }
            if secs > 0 {
                parts.push(format!("{secs}s"));
            }
        }
        parts.join(" · ")
    };
    Some(PrReviewView {
        run_id: run.id.clone(),
        status: run.status.clone(),
        phase: run.phase.clone(),
        phase_message: p.pr_review_phase_message.clone(),
        scope_mode: run.scope_mode.clone(),
        head_sha: run.head_sha.clone(),
        is_stale,
        risk_score: run.risk_score,
        risk_drivers: run
            .risk_drivers
            .iter()
            .map(|d| PrReviewRiskDriverView {
                points: d.points as i32,
                label: d.label.clone(),
                detail: d.detail.clone(),
            })
            .collect(),
        summary: run.summary_markdown.clone().unwrap_or_default(),
        findings,
        selected_count,
        published_review_id: run.published_review_id.clone(),
        error: run.error_detail.clone(),
        can_publish: run.status == "validated" && !is_stale && !busy,
        busy,
        usage_summary,
    })
}
