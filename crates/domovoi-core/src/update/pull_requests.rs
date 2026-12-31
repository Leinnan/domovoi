//! `update`: Pull requests and usage.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        event @ (Event::ConnectIssueTracker { .. }
        | Event::BindProjectIssueTracker { .. }
        | Event::LoadIssues { .. }
        | Event::SetIssueFilter { .. }
        | Event::LoadMoreIssues
        | Event::SelectIssue { .. }
        | Event::StartIssueThread { .. }
        | Event::OpenIssuePicker { .. }
        | Event::SearchIssues { .. }
        | Event::LoadOlderIssueComments
        | Event::NewIssue { .. }
        | Event::CreateIssue { .. }
        | Event::CommentOnIssue { .. }
        | Event::SetIssueState { .. }
        | Event::SetIssuePickerQuery { .. }
        | Event::SearchIssuePicker
        | Event::LoadMoreIssuePicker
        | Event::SelectIssuePickerResult { .. }
        | Event::ConfirmOutsideIssue
        | Event::CloseIssuePicker
        | Event::DetachIssue
        | Event::SetAssignIssueToMe { .. }) => crate::issues::update(model, event),
        event @ (Event::PreparePullRequest
        | Event::GeneratePullRequestDraft
        | Event::SetPullRequestSheetField { .. }
        | Event::TogglePullRequestFile { .. }
        | Event::CreatePullRequest
        | Event::ClosePullRequestSheet
        | Event::HandReviewCommentsToAgent
        | Event::WatchPullRequest { .. }
        | Event::LinkPullRequest { .. }
        | Event::UnlinkPullRequest { .. }) => crate::pull_request_sheet::update(model, event),
        Event::FilterPullRequests {
            project_id,
            state,
            query,
            involvement,
            checks,
            review,
            draft,
        } => {
            let p = &mut model.pages;
            if p.prs_project.as_ref() != Some(&project_id) {
                p.prs.clear();
                p.prs_notice = None;
                p.prs_project_errors.clear();
                p.prs_truncated = false;
            }
            model.pages.prs_project = Some(project_id);
            model.pages.prs_state =
                if matches!(state.as_str(), "open" | "closed" | "merged" | "all") {
                    state
                } else {
                    "open".into()
                };
            model.pages.prs_query = query.trim().to_owned();
            model.pages.prs_involvement = involvement;
            model.pages.prs_checks = checks;
            model.pages.prs_review = review;
            model.pages.prs_draft = draft;
            update(Event::LoadPullRequests, model)
        }
        Event::CheckProjectIntegration { project_id } => {
            model.pages.integration_revision += 1;
            let revision = model.pages.integration_revision;
            model.pages.integration = Some(crate::view::ProjectIntegrationView {
                project_id: project_id.clone(),
                status: if model.connection == Connection::Connected {
                    "checking"
                } else {
                    "failed"
                }
                .into(),
                message: if model.connection == Connection::Connected {
                    ""
                } else {
                    "Connect to the Domovoi server to check repository access."
                }
                .into(),
                ..Default::default()
            });
            call(
                model,
                requests::project_integration(&project_id),
                Route::ProjectIntegration(project_id, revision),
            )
            .and(render())
        }
        Event::LoadPullRequests => {
            let p = &mut model.pages;
            let project = p
                .prs_project
                .get_or_insert_with(|| model.selected_project.clone().unwrap_or_default());
            let state = if p.prs_state.is_empty() {
                "open"
            } else {
                p.prs_state.as_str()
            };
            let request = requests::pull_requests_list(
                (!project.is_empty()).then_some(project.as_str()),
                state,
                &p.prs_query,
                &p.prs_involvement,
                &p.prs_checks,
                &p.prs_review,
                &p.prs_draft,
            );
            p.prs_revision += 1;
            let route = Route::PullRequests(p.prs_revision);
            p.prs_loading = model.connection == Connection::Connected;
            p.prs_error =
                (!p.prs_loading).then(|| "Connect to the server to load pull requests.".into());
            let sub = if model.connection == Connection::Connected
                && !model.rpc.has(&Route::PullRequestsRefreshStream)
            {
                subscribe(
                    model,
                    requests::pull_requests_subscribe_refreshes(),
                    Route::PullRequestsRefreshStream,
                )
            } else {
                Command::done()
            };
            call(model, request, route).and(sub).and(render())
        }
        Event::InspectPullRequest { key } => {
            // A specific PR can be inspected from a link or a phone's own
            // screen even where the session has no PR tab. Only opening the
            // tab itself requires it to be offered.
            let opens_tab =
                model.pull_request_tab_availability() != crate::client::TabAvailability::Absent;
            if key.is_empty() && !opens_tab {
                return render();
            }
            if opens_tab {
                model.panel.open = true;
                model.panel.tab = "pr".into();
            }
            if key.is_empty() {
                ensure_active_pr_loaded(model).and(render())
            } else {
                select_pull_request(model, key)
            }
        }
        Event::PullRequestAction {
            key,
            action,
            merge_method,
        } => {
            let method = matches!(action.as_str(), "merge" | "enable-auto-merge").then(|| {
                PullRequestMergeMethod::from(if merge_method.is_empty() {
                    "merge"
                } else {
                    merge_method.as_str()
                })
            });
            let update_method = (action == "update-branch").then(|| {
                if merge_method.is_empty() {
                    "merge"
                } else {
                    merge_method.as_str()
                }
            });
            let done = match action.as_str() {
                "merge" => "Merged.",
                "enable-auto-merge" => "Auto-merge enabled.",
                "disable-auto-merge" => "Auto-merge disabled.",
                "update-branch" => "Branch updated.",
                "delete-branch" => "Branch deleted.",
                "revert" => "Revert pull request created.",
                "approve-workflows" => "Workflows approved.",
                "close" => "Closed.",
                "reopen" => "Reopened.",
                "ready" => "Marked ready for review.",
                "draft" => "Turned back into a draft.",
                _ => "Done.",
            };
            let action = typed::PullRequestAction::from(action.as_str());
            pr_call(
                model,
                &key,
                |pull_request| {
                    requests::pull_requests_run_action(
                        pull_request,
                        &action,
                        method.as_ref(),
                        update_method,
                    )
                },
                done,
            )
        }
        Event::ReviewPullRequest { key, verdict, body } => {
            let done = match verdict.as_str() {
                "approve" => "Approved.",
                "request-changes" => "Changes requested.",
                _ => "Review sent.",
            };
            pr_call(
                model,
                &key,
                |pull_request| {
                    requests::pull_requests_submit_review(pull_request, &verdict, body.trim())
                },
                done,
            )
        }
        Event::CommentOnPullRequest { key, body } => pr_call(
            model,
            &key,
            |pull_request| requests::pull_requests_comment(pull_request, body.trim()),
            "Comment posted.",
        ),
        Event::ReplyToPullRequestThread {
            key,
            thread_id,
            body,
        } => pr_call(
            model,
            &key,
            |pull_request| {
                requests::pull_requests_reply_to_thread(pull_request, &thread_id, body.trim())
            },
            "Reply posted.",
        ),
        Event::SetPullRequestThreadResolved {
            key,
            thread_id,
            resolved,
        } => {
            let done = if resolved {
                "Thread resolved."
            } else {
                "Thread reopened."
            };
            pr_call(
                model,
                &key,
                |pull_request| {
                    requests::pull_requests_set_thread_resolution(
                        pull_request,
                        &thread_id,
                        resolved,
                    )
                },
                done,
            )
        }
        Event::SetPullRequestFileViewed { key, path, viewed } => {
            let Some(entry) = resolve_pr_entry(model, &key) else {
                return Command::done();
            };
            if viewed {
                model.pages.pr_files_viewed.insert(path.clone());
            } else {
                model.pages.pr_files_viewed.remove(&path);
            }
            call(
                model,
                requests::pull_request_set_file_viewed(&entry, &path, viewed),
                Route::Command("Mark file viewed".into()),
            )
            .and(render())
        }
        Event::GeneratePullRequestGuide { key } => {
            let Some(entry) = resolve_pr_entry(model, &key) else {
                return Command::done();
            };
            if model.connection != Connection::Connected {
                model.pages.pr_guide_error =
                    Some("Connect to the server to generate a review guide.".into());
                return render();
            }
            model.pages.pr_guide_loading = true;
            model.pages.pr_guide_error = None;
            let revision = model.pages.pr_detail_revision;
            call(
                model,
                requests::pull_request_generate_review_guide(&entry),
                Route::PullRequestGuide(key, revision),
            )
            .and(render())
        }
        Event::StartPullRequestThread { key } => {
            if model.pages.pr_busy.is_some() {
                return render();
            }
            if model.connection != Connection::Connected {
                model.toast(
                    "error",
                    "Connect to the server before starting a worktree thread.",
                );
                return render();
            }
            let Some(e) = resolve_pr_entry(model, &key) else {
                return Command::done();
            };
            let reference = e.number.to_string();
            let Some(cwd) = model
                .project(e.project_id.as_str())
                .map(|p| p.workspace_root.clone())
            else {
                model.toast("error", "That pull request's project isn't on this server.");
                return render();
            };
            model.pages.pr_busy = Some(key.clone());
            call(
                model,
                requests::git_prepare_pull_request_thread(&cwd, &reference),
                Route::PullRequestThread(key),
            )
            .and(render())
        }
        Event::LoadPullRequestFiles { key } => {
            let p = &mut model.pages;
            let Some(entry) = p
                .pr_entry
                .as_ref()
                .filter(|entry| crate::present::pr_key(entry) == key)
                .cloned()
            else {
                return render();
            };
            if p.pr_files_loading {
                return render();
            }
            p.pr_files_loading = model.connection == Connection::Connected;
            p.pr_files_error = (!p.pr_files_loading)
                .then(|| "Connect to the server to load changed files.".into());
            let revision = p.pr_detail_revision;
            let files = call(
                model,
                requests::pull_request_changed_files(&entry),
                Route::PullRequestFiles(key.clone(), revision),
            );
            let viewed = call(
                model,
                requests::pull_request_files_viewed(&entry),
                Route::PullRequestFilesViewed(key, revision),
            );
            files.and(viewed).and(render())
        }
        Event::SelectPullRequest { key } => select_pull_request(model, key),
        Event::StartPrReview { key, full } => {
            let Some(e) = resolve_pr_entry(model, &key) else {
                return Command::done();
            };
            model.pages.pr_review_busy = true;
            model.pages.pr_review_phase_message = Some("Starting AI review…".into());
            call(
                model,
                requests::pull_requests_reviews_start(&e, full),
                Route::PrReviewAction {
                    key,
                    done: "AI review started.".into(),
                },
            )
            .and(render())
        }
        Event::CancelPrReview { run_id } => {
            let key = model.pages.pr_selected.clone().unwrap_or_default();
            call(
                model,
                requests::pull_requests_reviews_cancel(&run_id),
                Route::PrReviewAction {
                    key,
                    done: "Review cancelled.".into(),
                },
            )
            .and(render())
        }
        Event::TogglePrFinding {
            run_id,
            finding_id,
            selected,
        } => {
            if let Some(review) = model.pages.pr_review.as_mut()
                && let Some(f) = review.findings.iter_mut().find(|f| f.id == finding_id)
            {
                f.selected = selected;
            }
            let key = model.pages.pr_selected.clone().unwrap_or_default();
            call(
                model,
                requests::pull_requests_reviews_set_finding_selected(
                    &run_id,
                    &finding_id,
                    selected,
                ),
                Route::PrReviewAction {
                    key,
                    done: String::new(),
                },
            )
            .and(render())
        }
        Event::SetAllPrFindingsSelected { run_id, selected } => {
            let key = model.pages.pr_selected.clone().unwrap_or_default();
            let ids: Vec<String> = model
                .pages
                .pr_review
                .as_mut()
                .map(|review| {
                    review
                        .findings
                        .iter_mut()
                        .filter(|f| f.selected != selected)
                        .map(|f| {
                            f.selected = selected;
                            f.id.clone()
                        })
                        .collect()
                })
                .unwrap_or_default();
            let cmds: Vec<Cmd> = ids
                .into_iter()
                .map(|finding_id| {
                    call(
                        model,
                        requests::pull_requests_reviews_set_finding_selected(
                            &run_id,
                            &finding_id,
                            selected,
                        ),
                        Route::PrReviewAction {
                            key: key.clone(),
                            done: String::new(),
                        },
                    )
                })
                .collect();
            Command::all(cmds).and(render())
        }
        Event::PublishPrReview { key, run_id } => {
            let Some(e) = resolve_pr_entry(model, &key) else {
                return Command::done();
            };
            model.pages.pr_review_busy = true;
            model.pages.pr_review_phase_message = Some("Publishing validated findings…".into());
            call(
                model,
                requests::pull_requests_reviews_publish(&e, &run_id),
                Route::PrReviewAction {
                    key,
                    done: "Review published.".into(),
                },
            )
            .and(render())
        }
        Event::ReindexProject { project_id } => {
            model.pages.project_indexes.insert(
                project_id.clone(),
                domovoi_model::typed::ProjectIndexStatus {
                    project_id: project_id.clone(),
                    status: "indexing".into(),
                    ..Default::default()
                },
            );
            call(
                model,
                requests::projects_reindex(&project_id, true),
                Route::ProjectIndex(project_id),
            )
            .and(render())
        }
        Event::SaveFailoverPool {
            pool_id,
            name,
            instance_ids,
            same_driver_first,
            allow_cross_provider,
        } => {
            let mut pools = model
                .settings
                .as_ref()
                .and_then(|s| s.failover_pools.clone())
                .unwrap_or_default();
            let entry = domovoi_model::typed::FailoverPoolConfig {
                id: if pool_id.is_empty() {
                    "default".into()
                } else {
                    pool_id
                },
                name: if name.trim().is_empty() {
                    "Default Failover Pool".into()
                } else {
                    name
                },
                instance_ids: instance_ids
                    .into_iter()
                    .map(ProviderInstanceId::from)
                    .collect(),
                same_driver_first,
                allow_cross_provider,
            };
            if let Some(existing) = pools.iter_mut().find(|p| p.id == entry.id) {
                *existing = entry;
            } else {
                pools.push(entry);
            }
            let a = call(
                model,
                requests::server_update_failover_pools(&pools),
                Route::Settings,
            );
            let b = call(
                model,
                requests::providers_failover_status(),
                Route::FailoverStatus,
            );
            a.and(b).and(render())
        }
        Event::LoadUsage { days } => {
            let days = days.max(1);
            model.pages.usage_days = days;
            model.pages.usage_loading = true;
            model.pages.usage_error = None;
            let until = local_day(model, model.now_ms);
            let since = local_day(model, model.now_ms - (days as i64 - 1) * 86_400_000);
            let tz = if model.time_zone.is_empty() {
                "UTC"
            } else {
                model.time_zone.as_str()
            };
            call(
                model,
                requests::server_get_usage_summary(&since, &until, tz, days == 1),
                Route::Usage,
            )
            .and(render())
        }
        Event::FilterUsageProvider { provider } => {
            model.pages.usage_provider_filter = provider;
            render()
        }
        Event::LoadLimits => {
            let providers = call(
                model,
                requests::server_refresh_providers(false),
                Route::UsageLimits,
            );
            let services = if crate::services::loaded(model) {
                call(model, requests::model_services_list(), Route::ModelServices)
            } else {
                crate::services::load(model)
            };
            providers.and(services).and(render())
        }
        Event::RefreshLimits => {
            model.pages.usage_limits_refreshing = true;
            let providers = call(
                model,
                requests::server_refresh_providers(true),
                Route::UsageLimits,
            );
            let reports = crate::services::refresh_all_reports(model);
            providers.and(reports).and(render())
        }
        Event::SetTimeZone {
            iana,
            utc_offset_secs,
        } => {
            model.time_zone = iana;
            model.utc_offset_secs = utc_offset_secs;
            Command::done()
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

fn pr_call(
    model: &mut Model,
    key: &str,
    request: impl FnOnce(&PullRequestListEntry) -> Request,
    done: &str,
) -> Cmd {
    if model.pages.pr_busy.is_some() {
        return render();
    }
    if model.connection != Connection::Connected {
        model.pages.pr_submission = Some((
            key.to_owned(),
            Some("Connect to the server before trying again.".into()),
        ));
        return render();
    }
    let Some(e) = resolve_pr_entry(model, key) else {
        return Command::done();
    };
    let request = request(&e);
    model.pages.pr_busy = Some(key.to_owned());
    model.pages.pr_submission = None;
    call(
        model,
        request,
        Route::PullRequestAction {
            key: key.to_owned(),
            done: done.to_owned(),
        },
    )
    .and(render())
}

fn utc_day(ms: i64) -> String {
    iso_from_millis(ms)[..10].to_owned()
}

fn local_day(model: &Model, ms: i64) -> String {
    utc_day(ms.saturating_add(i64::from(model.utc_offset_secs) * 1_000))
}
