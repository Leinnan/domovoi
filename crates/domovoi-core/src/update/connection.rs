//! `update`: Launching, pairing, the socket and saved servers.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::Launch {
            surface,
            device_label,
            device_os,
        } => crate::environments::launch(model, surface, device_label, device_os),
        Event::EnvironmentsLoaded { value } => {
            crate::environments::environments_loaded(model, value)
        }
        Event::ActiveEnvironmentLoaded { value } => {
            crate::environments::active_loaded(model, value)
        }
        Event::DraftsLoaded {
            environment_id,
            value,
        } => crate::offline::drafts_loaded(model, environment_id, value),
        Event::CacheLoaded {
            environment_id,
            value,
        } => crate::offline::cache_loaded(model, environment_id, value),
        Event::ThreadCacheLoaded {
            environment_id,
            thread_id,
            value,
        } => crate::offline::thread_cache_loaded(model, environment_id, thread_id, value),
        Event::FlushOfflineCache => crate::offline::flush_now(model),
        Event::TokenLoaded {
            environment_id,
            value,
        } => crate::environments::token_loaded(model, environment_id, value),
        Event::Stored => Command::done(),
        Event::Connect {
            server_url,
            pairing_code,
        } => crate::environments::connect_local(model, server_url, pairing_code),
        Event::ConnectRemote { link } => crate::environments::connect_remote(model, link),
        Event::OpenLink { link } => crate::environments::open_link(model, link),
        Event::AnswerLinkRequest { id, accept } => {
            crate::environments::answer_link_request(model, id, accept)
        }
        Event::ConnectLocalServer => crate::environments::connect_local_asked(model),
        Event::LocalAutoLoaded { value } => crate::environments::local_auto_loaded(model, value),
        Event::LocalServer { out } => crate::environments::local_server_output(model, out),
        Event::LocalRequested { attempt, out } => {
            crate::environments::local_requested(model, attempt, out)
        }
        Event::LocalSignedIn { attempt, res } => {
            crate::environments::local_signed_in(model, attempt, res)
        }
        Event::ForgetTokenLoaded {
            id,
            label,
            url,
            value,
        } => crate::environments::forget_token_loaded(model, id, label, url, value),
        Event::ForgottenSignedOut { label, res } => {
            crate::environments::forgotten_signed_out(model, label, res)
        }
        Event::SelectEnvironment { id } => {
            model.pending_terminal_target = None;
            if model.active_env.as_deref() == Some(id.as_str())
                && model.connection == Connection::Connected
            {
                return Command::done();
            }
            crate::environments::select(model, id, None)
        }
        Event::ForgetEnvironment { id } => crate::environments::forget(model, id),
        Event::SignedOut { id } => crate::environments::signed_out(model, id),
        Event::RenameEnvironment { id, label } => crate::environments::rename(model, id, label),
        Event::SetCompanion { id, look } => crate::companion::save(model, &id, Some(look)),
        Event::ResetCompanion { id } => crate::companion::save(model, &id, None),
        Event::MoveEnvironment { id, delta } => {
            crate::environments::move_environment(model, id, delta)
        }
        Event::TokenIssued {
            attempt,
            environment_id,
            res,
        } => crate::environments::token_issued(model, attempt, environment_id, res),
        Event::FallbackTokenLoaded {
            attempt,
            environment_id,
            value,
        } => crate::environments::fallback_token_loaded(model, attempt, environment_id, value),
        Event::TicketIssued { attempt, res } => {
            if attempt != model.attempt {
                return Command::done();
            }
            crate::environments::ticket_issued(model, res)
        }
        Event::Tunnel { tunnel_gen, out } => {
            if tunnel_gen != model.tunnel_gen {
                return Command::done();
            }
            crate::environments::tunnel_output(model, out)
        }
        // A socket of an abandoned attempt says nothing about this one.
        Event::Socket { attempt, .. } if attempt != model.attempt => Command::done(),
        Event::AppendToDraft { text } => {
            let key = model.draft_key();
            append_to_draft(model, &key, text);
            render()
        }
        Event::EditMessage { text } => {
            let key = model.draft_key();
            model.composer.drafts.insert(key, text);
            model.composer.draft_revision += 1;
            render()
        }
        Event::ReloadThread => {
            let Some(tid) = model.selected_thread.clone() else {
                return Command::done();
            };
            let route = Route::Thread(tid.clone().into());
            let stop = unsubscribe(model, &route);
            model.thread = None;
            model.thread_sequence = 0;
            model.thread_gaps = 0;
            stop.and(subscribe_thread(model, &tid)).and(render())
        }
        Event::LoadEarlier => load_earlier(model),
        Event::CopyChangedLines { item_id } => copy_changed_lines(model, &item_id),
        Event::LoadArtifactGallery => crate::gallery::ensure(model),
        Event::LoadMoreArtifacts => crate::gallery::load_more(model),
        Event::RevealItem { item_id } => reveal_artifact_item(model, item_id),
        Event::Copied => Command::done(),
        Event::ExpandItem { id } => {
            let detail = model.thread.as_ref().and_then(|thread| {
                let domovoi_model::typed::TurnItem::CommandExecution(command) =
                    thread.turn_items.get(id.as_str())?
                else {
                    return None;
                };
                (command.output_omitted == Some(true)).then(|| thread.record.id.as_str().to_owned())
            });
            model.expanded.insert(id.clone());
            if let Some(thread_id) = detail {
                let request = requests::orchestration_get_turn_item(&thread_id, &id);
                let route = Route::ThreadItemDetail {
                    thread_id: thread_id.into(),
                    item_id: id.into(),
                    generation: model.history_generation,
                };
                if !model.rpc.has(&route) {
                    return call(model, request, route).and(render());
                }
            }
            render()
        }
        Event::CancelSend { id } => {
            let route = Route::Send(id);
            // Only one still waiting: one the server may have taken can't be unsent.
            if model.connection == Connection::Connected {
                return Command::done();
            }
            if let Some(out) = outbox_done(model, &route) {
                give_back(model, &out);
            }
            render()
        }
        Event::Reconnect => crate::environments::reconnect_now(model),
        Event::Resync => resync(model),
        Event::RetryTimer { retry_gen } => crate::environments::retry_timer(model, retry_gen),
        Event::NetworkStatus { online } => crate::environments::network_status(model, online),
        Event::Suspend => crate::environments::suspend(model),
        Event::Resume => crate::environments::resume(model),
        Event::NetworkChanged => crate::environments::network_changed(model),
        Event::PushToken { token, environment } => {
            crate::environments::push_token(model, token, environment)
        }
        Event::PushEndpoint {
            endpoint,
            p256dh,
            auth,
        } => crate::environments::push_endpoint(model, endpoint, p256dh, auth),
        Event::ActivityToken {
            server_id,
            thread_id,
            token,
            environment,
        } => crate::environments::activity_token(model, server_id, thread_id, token, environment),
        Event::ActivityStartToken { token, environment } => {
            crate::environments::activity_start_token(model, token, environment)
        }
        Event::SyncPushPreferences {
            prefs_json,
            e2ee_public_key,
        } => crate::environments::sync_push_preferences(model, prefs_json, e2ee_public_key),
        Event::FleetActivityToken {
            server_id,
            token,
            environment,
        } => crate::environments::fleet_activity_token(model, server_id, token, environment),
        Event::FleetStartToken { token, environment } => {
            crate::environments::fleet_start_token(model, token, environment)
        }
        Event::BackgroundAction {
            action_id,
            environment_id,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
        } => crate::environments::background_action(
            model,
            action_id,
            environment_id,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
        ),
        Event::BackgroundActionTokenLoaded {
            action_id,
            environment_id,
            url,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
            token,
        } => crate::environments::background_action_token_loaded(
            model,
            action_id,
            environment_id,
            url,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
            token,
        ),
        Event::BackgroundActionReplied {
            action_id,
            environment_id,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
            response,
        } => crate::environments::background_action_replied(
            model,
            action_id,
            environment_id,
            thread_id,
            request_id,
            question_id,
            kind,
            text,
            response,
        ),
        Event::PushPrefsSynced(res) => crate::environments::push_prefs_synced(model, res),
        Event::ThreadHandoff { action, value } => crate::handoff::act(model, &action, value),
        Event::ThreadMove { action, value } => crate::thread_move::act(model, &action, value),
        Event::AgentTools {
            action,
            name,
            value,
        } => crate::agent_tools::act(model, &action, name, &value),
        Event::SaveToolServer { draft } => crate::agent_tools::save_draft(model, draft),
        Event::ThreadTools {
            action,
            name,
            value,
        } => crate::agent_tools::act_in_thread(model, &action, name, &value),
        Event::OpenNotification {
            environment_id,
            thread_id,
        } => crate::environments::open_notification(model, environment_id, thread_id),
        Event::RespondFromNotification {
            environment_id,
            thread_id,
            request_id,
            decision,
        } => {
            // Only the server in use: answering another would switch servers unseen.
            if !crate::environments::is_current_server(model, &environment_id) {
                return Command::done();
            }
            let respond = dispatch(
                model,
                respond(&thread_id, &request_id, &decision, None),
                "Respond",
            );
            respond.and(crate::environments::resume(model))
        }
        Event::RespondToThread {
            environment_id,
            thread_id,
            decision,
        } => {
            if !crate::environments::is_current_server(model, &environment_id) {
                return Command::done();
            }
            // The approval waiting in the thread (a question needs the app).
            let pending = model
                .threads
                .iter()
                .find(|t| t.id.as_str() == thread_id)
                .and_then(|t| t.pending_runtime_request.as_ref());
            let Some(request_id) = pending
                .filter(|pending| pending.kind != RuntimeRequestKind::UserInput)
                .map(|pending| pending.id.as_str().to_owned())
            else {
                return Command::done();
            };
            let respond = dispatch(
                model,
                respond(&thread_id, &request_id, &decision, None),
                "Respond",
            );
            respond.and(crate::environments::resume(model))
        }
        Event::StopThread {
            environment_id,
            thread_id,
        } => {
            if !crate::environments::is_current_server(model, &environment_id) {
                return Command::done();
            }
            // If the thread list is already loaded and the thread is idle, skip.
            if !model.threads.is_empty()
                && !model
                    .threads
                    .iter()
                    .find(|t| t.id.as_str() == thread_id)
                    .is_some_and(|t| t.active_run_id.is_some())
            {
                return Command::done();
            }
            let stop = dispatch(
                model,
                ThreadStop {
                    command_id: command_id(),
                    thread_id: thread_id.into(),
                    reason: None,
                    stop_delegated_tasks: None,
                },
                "Stop",
            );
            stop.and(crate::environments::resume(model))
        }
        Event::AnswerFromNotification {
            environment_id,
            thread_id,
            request_id,
            question_id,
            text,
        } => {
            let text = text.trim().to_owned();
            if !crate::environments::is_current_server(model, &environment_id) || text.is_empty() {
                return Command::done();
            }
            let answer = dispatch(
                model,
                respond(
                    &thread_id,
                    &request_id,
                    "accept",
                    Some(vec![(question_id, vec![text])]),
                ),
                "Answer",
            );
            answer.and(crate::environments::resume(model))
        }
        Event::PushRegistered(res) => crate::environments::push_registered(model, res),
        Event::LoadRemoteAccess => crate::environments::load_remote_access(model),
        Event::SetRemoteAccess { enabled } => {
            crate::environments::set_remote_access(model, enabled)
        }
        Event::CreatePairingLink => crate::environments::create_pairing_link(model),
        Event::RevokeClient { session_id } => crate::environments::revoke_client(model, session_id),
        Event::RemoteAccessLoaded(res) => crate::environments::remote_access_loaded(model, res),
        Event::PairingLinkCreated(res) => crate::environments::pairing_link_created(model, res),
        Event::ClientRevoked(res) => crate::environments::client_revoked(model, res),
        Event::Socket {
            event: SocketEvent::Opened,
            ..
        } => {
            model.connection = Connection::Connected;
            model.error = None;
            model.in_flight = false;
            model.retry_in = 0;
            // Attempts reset once the server answers (its welcome): one that
            // accepts the socket and drops it at once keeps backing off.
            // A reconnect to the same server keeps the terminals it drew:
            // their screens, tabs and watch mode stay, and each waits for
            // its stream to reattach (input is dropped meanwhile). The
            // metadata stream then says which of them the server still
            // holds, and which ended, were removed or were replaced.
            for session in model.panel.terminals.iter_mut() {
                session.reattaching = true;
            }
            for session in model.workspace.open.iter_mut() {
                session.reattaching = true;
            }
            model.panel.git.cwd.clear();
            model.composer.branches_cwd.clear();
            model.refusals = 0;
            let core = subscribe_core(model);
            let workspace = if model.workspace.should_resubscribe() {
                crate::host_terminals::opened(model)
            } else {
                Command::done()
            };
            core.and(resend_outbox(model))
                .and(crate::search::refresh_messages(model))
                .and(crate::gallery::reconnected(model))
                .and(workspace)
                .and(render())
        }
        Event::Socket {
            event: SocketEvent::Message { text },
            ..
        } => {
            // One render for the whole frame, however many replies it carried.
            // A packed frame is unpacked here and stays alive while its
            // thread chunks are applied: their items borrow it, not copy it.
            let Ok(frame) = domovoi_rpc::packed::unpack(&text) else {
                return render();
            };
            let replies = model.rpc.decode(&frame);
            let render_after = !replies.is_empty();
            let cmds = Command::all(
                replies
                    .into_iter()
                    .map(|r| crate::replies::handle(model, r))
                    .collect::<Vec<_>>(),
            );
            if render_after {
                cmds.and(render())
            } else {
                cmds
            }
        }
        Event::Socket {
            event: SocketEvent::Closed { reason },
            ..
        } => {
            let was = model.connection;
            // Uploads start over: the message goes back with its images.
            if let Some(text) = model.composer.pending_send.take() {
                model.composer.sending = false;
                for a in model.composer.attachments.iter_mut() {
                    a.uploading = false;
                    a.upload_id = None;
                }
                let key = model.draft_key();
                let draft = model.composer.drafts.entry(key).or_default();
                if draft.trim().is_empty() {
                    *draft = text;
                    model.composer.draft_revision += 1;
                }
            }
            requests_lost(model);
            model.in_flight = false;
            // Later replies of this attempt are of no use.
            model.attempt += 1;
            if model.manual_disconnect || model.suspended {
                model.connection = Connection::Disconnected;
            } else if was == Connection::Connected
                || was == Connection::Reconnecting
                || model.token.is_some()
            {
                model.connection = Connection::Reconnecting;
                crate::environments::schedule_retry(model);
            } else {
                model.connection = Connection::Failed;
                if !reason.is_empty() {
                    model.error = Some(reason);
                }
            }
            render()
        }
        Event::Disconnect => crate::environments::disconnect(model),
        Event::Tick { now_ms } => {
            model.now_ms = now_ms;
            let pending = model.composer.outbox.len();
            let mut save = if model.drafts_dirty {
                crate::offline::save_drafts(model)
            } else {
                Command::done()
            };
            let cache_due = model.cache_flush_at_ms > 0 && now_ms >= model.cache_flush_at_ms;
            if model.cache_dirty
                && (cache_due || now_ms - model.cache_saved_ms >= crate::offline::CACHE_EVERY_MS)
            {
                save = save.and(crate::offline::save_cache(model));
            }
            save = save.and(expire_outbox(model));
            let mut changed = model.composer.outbox.len() != pending;
            let mut assets_expired = false;
            model.asset_url_expiries.retain(|key, expires| {
                if *expires > now_ms {
                    return true;
                }
                model.asset_urls.remove(key);
                assets_expired = true;
                false
            });
            if assets_expired {
                save = save.and(request_asset_urls(model));
                changed = true;
            }
            if model.connection == Connection::Connected
                && model.panel.open
                && model.panel.tab == "artifacts"
                && model.panel.artifacts.mode != "code"
                && model
                    .panel
                    .artifacts
                    .preview_url
                    .as_ref()
                    .and_then(|preview| preview.expires_at)
                    .is_some_and(|at| at <= now_ms)
            {
                save = save.and(load_active_artifact(model));
                changed = true;
            }
            // A pairing link past its expiry is of no use: stop showing it.
            if model
                .pages
                .remote_link
                .as_ref()
                .is_some_and(|link| crate::app::millis_from_iso(link.expires_at.as_str()) <= now_ms)
            {
                model.pages.remote_link = None;
                changed = true;
            }
            // Relative times ("2 min ago") need a render now and then.
            if changed || now_ms - model.tick_rendered_ms >= 20_000 {
                model.tick_rendered_ms = now_ms;
                return save.and(render());
            }
            // The view tells ages from `shown_ms`: a quiet tick shows nothing new.
            model.changes.nothing_shown();
            save
        }
        Event::AppFocus { focused } => {
            model.focused = focused;
            model.changes.nothing_shown();
            Command::done()
        }
        Event::DismissToast => {
            model.toast = model.toast_queue.pop_front();
            render()
        }
        Event::ShowNotice { kind, message } => {
            let kind = if matches!(kind.as_str(), "error" | "info" | "success") {
                kind
            } else {
                "info".to_owned()
            };
            model.toast(&kind, message);
            render()
        }
        Event::ToastAction => {
            let action = model
                .toast
                .as_ref()
                .map(|t| t.action.clone())
                .unwrap_or_default();
            model.toast = model.toast_queue.pop_front();
            match action.split_once(':') {
                Some(("unsnooze", thread_id)) => {
                    let wake = ThreadUnsnooze {
                        command_id: command_id(),
                        thread_id: thread_id.into(),
                        reason: Some(ByUser::User),
                    };
                    dispatch(model, wake, "Wake thread").and(render())
                }
                Some(("open", thread_id)) => select_thread(model, thread_id.to_owned()),
                Some(("unarchive", thread_id)) => {
                    let c = dispatch(
                        model,
                        ThreadUnarchive {
                            command_id: command_id(),
                            thread_id: thread_id.into(),
                        },
                        "Unarchive thread",
                    );
                    let refresh = call(
                        model,
                        requests::orchestration_get_archived_shell_snapshot(),
                        Route::Archived,
                    );
                    c.and(refresh).and(render())
                }
                _ => render(),
            }
        }
        Event::Notified => Command::done(),
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

/// Everything the client keeps live while connected.
fn subscribe_core(model: &mut Model) -> Cmd {
    let mut cmds = vec![
        subscribe(model, requests::subscribe_server_config(), Route::Config),
        subscribe(
            model,
            requests::subscribe_server_lifecycle(),
            Route::Lifecycle,
        ),
        subscribe(model, shell_subscription(model), Route::Shell),
        subscribe(
            model,
            requests::subscribe_terminal_metadata(),
            Route::TerminalMetadata,
        ),
        subscribe(
            model,
            requests::scheduled_tasks_subscribe(),
            Route::ScheduledTasks,
        ),
        subscribe(model, requests::bots_subscribe(), Route::Bots),
        call(
            model,
            requests::orchestration_get_archived_shell_snapshot(),
            Route::Archived,
        ),
    ];
    if let Some(t) = model.selected_thread.clone() {
        cmds.push(subscribe_thread(model, &t));
    }
    cmds.push(crate::side_chat::subscribe(model));
    cmds.push(refresh_context(model));
    Command::all(cmds)
}

/// Restarts the shell and open-thread streams from the last item seen, so
/// a list that looks stale catches up without dropping the connection.
fn resync(model: &mut Model) -> Cmd {
    if model.connection != Connection::Connected {
        return crate::environments::reconnect_now(model);
    }
    let mut cmds = vec![unsubscribe(model, &Route::Shell)];
    cmds.push(call(model, shell_subscription(model), Route::Shell));
    if let Some(t) = model.selected_thread.clone() {
        cmds.push(unsubscribe(model, &Route::Thread(t.clone().into())));
        cmds.push(subscribe_thread(model, &t));
    }
    if let Some(side) = model.side_chat.as_ref().and_then(|s| s.thread_id.clone()) {
        cmds.push(unsubscribe(model, &Route::Thread(side.into())));
        cmds.push(crate::side_chat::subscribe(model));
    }
    cmds.push(refresh_context(model));
    Command::all(cmds).and(render())
}

/// The shell stream, resumed after the last item seen when there was one.
fn shell_subscription(model: &Model) -> Request {
    let held = !model.projects.is_empty() || !model.threads.is_empty();
    requests::orchestration_subscribe_shell(model.shell_sequence.filter(|_| held))
}

fn reveal_artifact_item(model: &mut Model, item_id: String) -> Cmd {
    if item_id.is_empty()
        || model
            .thread
            .as_ref()
            .is_some_and(|thread| thread.turn_items.contains(item_id.as_str()))
    {
        return Command::done();
    }
    load_history_around(
        model,
        &item_id,
        crate::rpc::HistoryPurpose::Reveal(item_id.clone()),
    )
}

/// Sends what the server never answered again, with the same command ids.
fn resend_outbox(model: &mut Model) -> Cmd {
    let now = model.now_ms;
    let mut cmds = Vec::new();
    let items: Vec<(Request, Route)> = model
        .composer
        .outbox
        .iter_mut()
        .map(|o| {
            o.sent_ms = now;
            (o.request.clone(), o.route.clone())
        })
        .collect();
    for (request, route) in items {
        cmds.push(call(model, request, route));
    }
    Command::all(cmds)
}

/// Sends unanswered for too long while connected: given back.
/// What a thread being started that timed out leaves to do: its page goes back.
fn expire_outbox(model: &mut Model) -> Cmd {
    if model.connection != Connection::Connected {
        return Command::done();
    }
    let now = model.now_ms;
    let (late, keep): (Vec<Outgoing>, Vec<Outgoing>) = std::mem::take(&mut model.composer.outbox)
        .into_iter()
        .partition(|o| now - o.sent_ms >= SEND_TIMEOUT_MS);
    model.composer.outbox = keep;
    if late.is_empty() {
        return Command::done();
    }
    for out in &late {
        if let Some(rpc_id) = model.rpc.id_of(&out.route) {
            model.rpc.forget(&rpc_id);
        }
        if matches!(out.route, Route::Launch(_)) {
            model.composer.sending = false;
        }
        // A side chat never made: its question and quote go back to it.
        if let Route::Send(id) = &out.route {
            let _ = crate::side_chat::fork_failed(model, id, "The server didn't answer.", false);
        }
        give_back(model, out);
    }
    let back: Vec<Cmd> = late
        .iter()
        .filter_map(|out| {
            if let Route::Launch(tid) = &out.route {
                Some(launch_failed(model, tid))
            } else {
                None
            }
        })
        .collect();
    if late.iter().any(|o| !o.text.is_empty()) {
        model.toast("error", "The server didn't answer, so your message is back in the composer. Check the thread list before sending it again.");
    } else {
        let labels: Vec<&str> = late.iter().map(|o| o.label.as_str()).collect();
        model.toast(
            "error",
            format!(
                "The server didn't answer: {} may not have happened.",
                labels.join(", ")
            ),
        );
    }
    Command::all(back)
}
