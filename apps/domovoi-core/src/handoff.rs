//! Shared picker and approval flow for moving a thread to another machine.
use crate::model::{Connection, Model};
use crate::requests;
use crate::rpc::Route;
use crate::update::{Cmd, call};
use crate::view::{ChoiceView, MachineHandoffView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    InteractionMode, MachineHandoff, MachineHandoffCancel, MachineHandoffDestination,
    MachineHandoffOptions, MachineHandoffPhase as Phase, MachineHandoffProject,
    MachineHandoffQuery, MachineHandoffStart, MachineHandoffTarget,
};
use serde::Deserialize;

#[derive(Default)]
pub struct State {
    thread_id: String,
    proposal_id: Option<String>,
    options: Option<MachineHandoffOptions>,
    target: Option<MachineHandoffTarget>,
    environment: String,
    project: String,
    model: Option<usize>,
    prompt: String,
    pairing: String,
    error: Option<String>,
    loading: bool,
    opened: bool,
    opening_destination: Option<(String, String)>,
}

fn current(model: &Model, thread_id: &str) -> Option<MachineHandoff> {
    match model.thread_shell(thread_id) {
        Some(thread) => thread.machine_handoff.clone(),
        None => model
            .held_thread(thread_id)
            .and_then(|thread| thread.record.machine_handoff.clone()),
    }
}

pub fn locked(model: &Model, thread_id: &str) -> bool {
    current(model, thread_id).is_some_and(|handoff| handoff.locked())
}

fn enabled(model: &Model) -> bool {
    model
        .settings
        .as_ref()
        .and_then(|settings| settings.linked_environments_enabled)
        == Some(true)
}

fn query(model: &Model, environment: Option<String>) -> MachineHandoffQuery {
    MachineHandoffQuery {
        thread_id: model.handoff.thread_id.as_str().into(),
        environment_id: environment,
    }
}

fn request_options(model: &mut Model, environment: Option<String>) -> Cmd {
    model.handoff.loading = true;
    model.handoff.error = None;
    let input = query(model, environment.clone());
    call(
        model,
        requests::handoff_options(&input),
        Route::HandoffOptions {
            thread_id: model.handoff.thread_id.clone(),
            environment_id: environment,
        },
    )
    .and(render())
}

pub fn act(model: &mut Model, action: &str, value: String) -> Cmd {
    model.changes.frame_is_wide();
    let Some(thread_id) = model.selected_thread.clone() else {
        return Command::done();
    };
    let handoff = current(model, &thread_id);
    if action == "open" {
        model.handoff = State {
            thread_id,
            proposal_id: handoff
                .as_ref()
                .filter(|h| h.phase == Phase::Proposed)
                .map(|h| h.id.clone()),
            opened: true,
            prompt: handoff
                .as_ref()
                .and_then(|h| h.continuation_prompt.clone())
                .unwrap_or_default(),
            ..Default::default()
        };
        if handoff
            .as_ref()
            .is_some_and(|h| h.phase == Phase::Transferring)
        {
            return render();
        }
        return if enabled(model) && model.connection == Connection::Connected {
            request_options(model, None)
        } else {
            render()
        };
    }
    if action == "openDestination" {
        if let Some((environment, id)) =
            handoff.and_then(|h| Some((h.environment_id?, h.destination_thread_id?)))
        {
            if let Some(target) = model
                .environments
                .iter()
                .filter(|e| e.server_id == environment)
                .max_by_key(|e| e.is_remote())
                .map(|e| e.id.clone())
            {
                let cmd = crate::environments::select(model, target, None);
                model.handoff.opening_destination = Some((environment, id.as_str().to_owned()));
                return cmd;
            }
            let link = if value.is_empty() {
                std::mem::take(&mut model.handoff.pairing)
            } else {
                value
            };
            if !link.trim().is_empty() {
                let cmd = crate::environments::connect_remote(model, link);
                model.handoff.opening_destination = Some((environment, id.as_str().to_owned()));
                return cmd;
            }
            model.toast(
                "info",
                "Pair this app with the destination to open the moved thread.",
            );
            return render();
        }
        return Command::done();
    }
    if model.connection != Connection::Connected
        && !matches!(action, "close" | "prompt" | "pairing")
    {
        model.toast(
            "error",
            "Reconnect to the source before moving this thread.",
        );
        return render();
    }

    match action {
        "cancel" => {
            if let Some(h) = handoff {
                model.handoff.opened = false;
                return call(
                    model,
                    requests::handoff_cancel(&MachineHandoffCancel {
                        thread_id: thread_id.into(),
                        handoff_id: h.id,
                    }),
                    Route::Command("Cancel thread handoff".into()),
                )
                .and(render());
            }
        }
        "close" => {
            model.handoff.opened = false;
            model.handoff.pairing.clear();
        }
        "pairing" => model.handoff.pairing = value,
        "enable" => {
            model.handoff.loading = true;
            return call(
                model,
                requests::enable_handoff_links(),
                Route::HandoffEnabled(thread_id),
            )
            .and(render());
        }
        "link" => {
            let text = if value.is_empty() {
                std::mem::take(&mut model.handoff.pairing)
            } else {
                value
            };
            let Some(link) =
                crate::environments::parse_link(&text).filter(|link| link.code.is_some())
            else {
                model.handoff.error =
                    Some("Enter a Domovoi pairing link with a fresh pairing code.".into());
                return render();
            };
            let expected = handoff
                .as_ref()
                .filter(|h| h.phase == Phase::Transferring)
                .and_then(|h| h.environment_id.as_deref());
            model.handoff.loading = true;
            return call(
                model,
                requests::handoff_link(
                    &link.ticket,
                    link.code.as_deref().unwrap_or_default(),
                    expected,
                ),
                Route::HandoffLinked(thread_id),
            )
            .and(render());
        }
        "environment" => {
            model.handoff.environment = value.clone();
            model.handoff.target = None;
            model.handoff.project.clear();
            model.handoff.model = None;
            return request_options(model, Some(value));
        }
        "clone" => {
            if model.handoff.environment.is_empty() {
                return Command::done();
            }
            model.handoff.loading = true;
            let environment_id = model.handoff.environment.clone();
            return call(
                model,
                requests::handoff_clone(&query(model, Some(environment_id.clone()))),
                Route::HandoffCloned {
                    thread_id,
                    environment_id,
                },
            )
            .and(render());
        }
        "project" => model.handoff.project = value,
        "model" => model.handoff.model = value.parse().ok(),
        "prompt" => model.handoff.prompt = value,
        "confirm" => {
            if model.handoff.loading {
                return Command::done();
            }
            let Some(thread) = model.thread_shell(&thread_id) else {
                return Command::done();
            };
            let Some(target) = model.handoff.target.as_ref() else {
                return Command::done();
            };
            if !target
                .projects
                .iter()
                .any(|candidate| candidate.id == model.handoff.project)
            {
                return Command::done();
            }
            let Some(provider) = model.handoff.model.and_then(|i| target.models.get(i)) else {
                return Command::done();
            };
            let input = MachineHandoffStart {
                thread_id: thread_id.as_str().into(),
                proposal_id: model.handoff.proposal_id.clone(),
                destination: MachineHandoffDestination {
                    repository: model
                        .handoff
                        .options
                        .as_ref()
                        .map_or_else(String::new, |options| options.repository.clone()),
                    environment_id: model.handoff.environment.clone(),
                    project_id: model.handoff.project.clone(),
                    model_selection: provider.selection.clone(),
                    runtime_mode: thread.runtime_mode.clone(),
                    interaction_mode: thread.interaction_mode.clone(),
                    continuation_prompt: model.handoff.prompt.clone(),
                },
            };
            model.handoff.loading = true;
            model.handoff.error = None;
            return call(
                model,
                requests::handoff_start(&input),
                Route::HandoffStarted(thread_id),
            )
            .and(render());
        }
        _ => return Command::done(),
    }
    render()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    environment_id: String,
    label: String,
}

pub enum Answer {
    Options(MachineHandoffOptions),
    Linked(Linked),
    Cloned(MachineHandoffProject),
    Enabled,
    Started,
}

pub fn answered(model: &mut Model, route: &Route, result: Result<Answer, String>) -> Cmd {
    let thread_id = match route {
        Route::HandoffOptions { thread_id, .. }
        | Route::HandoffCloned { thread_id, .. }
        | Route::HandoffStarted(thread_id)
        | Route::HandoffLinked(thread_id)
        | Route::HandoffEnabled(thread_id) => thread_id,
        _ => return Command::done(),
    };
    if thread_id != &model.handoff.thread_id {
        return Command::done();
    }
    model.handoff.loading = false;
    let value = match result {
        Err(error) => {
            model.handoff.error = Some(error);
            return render();
        }
        Ok(value) => value,
    };
    match (route, value) {
        (Route::HandoffEnabled(_), Answer::Enabled) => return request_options(model, None),
        (Route::HandoffLinked(_), Answer::Linked(link)) => {
            if current(model, thread_id).is_some_and(|h| h.locked()) {
                model.handoff.opened = false;
                return render();
            }
            if let Some(options) = &mut model.handoff.options {
                options
                    .peers
                    .retain(|p| p.environment_id != link.environment_id);
                options
                    .peers
                    .push(domovoi_model::typed::MachineHandoffPeer {
                        environment_id: link.environment_id.clone(),
                        label: link.label,
                        writable: true,
                        error: None,
                    });
            }
            model.handoff.environment = link.environment_id.clone();
            model.handoff.target = None;
            return request_options(model, Some(link.environment_id));
        }
        (Route::HandoffCloned { environment_id, .. }, Answer::Cloned(project)) => {
            model.handoff.project = project.id;
            return request_options(model, Some(environment_id.clone()));
        }
        (Route::HandoffOptions { environment_id, .. }, Answer::Options(mut options)) => {
            if let Some(environment_id) = environment_id {
                if environment_id != &model.handoff.environment {
                    return render();
                }
                if let Some(thread) = model.thread_shell(thread_id)
                    && let Some(target) = options.target.as_mut()
                {
                    target.models.retain(|candidate| {
                        (thread.interaction_mode != InteractionMode::Plan || candidate.plan_mode)
                            && candidate
                                .runtime_modes
                                .as_ref()
                                .is_none_or(|modes| modes.contains(&thread.runtime_mode))
                    });
                    if target.models.is_empty() {
                        model.handoff.error =
                            Some("The destination has no model that supports this thread’s runtime and interaction modes.".into());
                    }
                }
                let preferred = options.target.as_ref().and_then(|target| {
                    let source = model.thread_shell(thread_id)?;
                    let driver = model
                        .providers
                        .iter()
                        .find(|provider| provider.instance_id == source.provider_instance_id)?;
                    target
                        .models
                        .iter()
                        .position(|m| {
                            m.selection.model == source.model_selection.model
                                && m.selection.instance_id == source.provider_instance_id
                        })
                        .or_else(|| {
                            let mut matches = target.models.iter().enumerate().filter(|(_, m)| {
                                m.selection.model == source.model_selection.model
                                    && driver.driver.as_str() == m.driver
                            });
                            let first = matches.next();
                            first
                                .filter(|_| matches.next().is_none())
                                .map(|(index, _)| index)
                        })
                });
                if let Some(target) = &options.target {
                    if !target
                        .projects
                        .iter()
                        .any(|p| p.id == model.handoff.project)
                    {
                        model.handoff.project = if target.projects.len() == 1 {
                            target.projects[0].id.clone()
                        } else {
                            String::new()
                        };
                    }
                    model.handoff.model = preferred;
                }
                model.handoff.target = options.target;
            } else {
                let suggested = current(model, thread_id).and_then(|h| h.environment_id);
                let preferred = options
                    .peers
                    .iter()
                    .find(|peer| peer.writable && suggested.as_ref() == Some(&peer.environment_id))
                    .or_else(|| {
                        let mut available = options.peers.iter().filter(|peer| peer.writable);
                        let first = available.next();
                        first.filter(|_| available.next().is_none())
                    })
                    .map(|peer| peer.environment_id.clone());
                model.handoff.options = Some(options);
                if let Some(env) = preferred {
                    model.handoff.environment = env.clone();
                    return request_options(model, Some(env));
                }
            }
        }
        (Route::HandoffStarted(_), Answer::Started) => model.handoff.opened = false,
        _ => {}
    }
    render()
}

pub fn opened_environment(model: &mut Model) -> Cmd {
    let Some((environment, thread)) = model.handoff.opening_destination.take() else {
        return Command::done();
    };
    if model
        .environment
        .as_ref()
        .is_some_and(|e| e.environment_id.as_str() == environment)
    {
        crate::update::select_thread(model, thread)
    } else {
        model.toast("error", "That pairing link points to a different machine.");
        render()
    }
}

pub fn view(model: &Model, thread_id: &str) -> Option<MachineHandoffView> {
    let handoff = current(model, thread_id);
    if !model.supports_thread_handoffs && handoff.is_none() {
        return None;
    }
    let editing = &model.handoff;
    let picker = editing.opened && editing.thread_id == thread_id;
    let phase = handoff.as_ref().map(|h| h.phase);
    let status = match phase {
        Some(Phase::Proposed) => "The agent proposed continuing this thread on another machine.",
        Some(Phase::Pending) => "The move will start when the current turn finishes.",
        Some(Phase::Preparing) => "Preparing the conversation and Git workspace…",
        Some(Phase::Transferring) => "Waiting for the destination to confirm the move…",
        Some(Phase::Departed) => "This thread continued on another machine.",
        Some(Phase::Failed) => "The move failed. You can try again.",
        None => "",
    };
    let mut peers: Vec<ChoiceView> = editing
        .options
        .iter()
        .flat_map(|o| &o.peers)
        .filter(|p| p.writable)
        .map(|p| ChoiceView {
            label: p.label.clone(),
            value: p.environment_id.clone(),
        })
        .collect();
    if !editing.environment.is_empty() && !peers.iter().any(|p| p.value == editing.environment) {
        peers.push(ChoiceView {
            label: editing.environment.clone(),
            value: editing.environment.clone(),
        });
    }
    let source = model.thread_shell(thread_id);
    let permissions = source.map_or(String::new(), |t| t.runtime_mode.as_str().to_owned());
    let destination_connected = handoff
        .as_ref()
        .and_then(|h| h.environment_id.as_ref())
        .is_some_and(|id| model.environments.iter().any(|e| &e.server_id == id));
    Some(MachineHandoffView {
        picker,
        status: status.into(),
        error: if picker {
            editing.error.clone()
        } else {
            handoff.as_ref().and_then(|h| h.error.clone())
        },
        can_open: !picker
            && model.connection == Connection::Connected
            && ((matches!(phase, None | Some(Phase::Proposed | Phase::Failed))
                && source.is_some_and(|t| {
                    t.archived_at.is_none()
                        && (t.active_run_id.is_none() || phase == Some(Phase::Proposed))
                }))
                || handoff
                    .as_ref()
                    .is_some_and(|h| h.phase == Phase::Transferring && h.error.is_some())),
        can_decline: matches!(phase, Some(Phase::Proposed | Phase::Pending)),
        departed: phase == Some(Phase::Departed),
        destination_connected,
        locked: handoff.as_ref().is_some_and(MachineHandoff::locked),
        linked_enabled: enabled(model),
        loading: picker && editing.loading,
        repository: editing
            .options
            .as_ref()
            .map_or(String::new(), |o| o.repository.clone()),
        clone_url: editing
            .options
            .as_ref()
            .map_or(String::new(), |o| o.clone_url.clone()),
        peers,
        environment: editing.environment.clone(),
        projects: editing
            .target
            .iter()
            .flat_map(|t| &t.projects)
            .map(|p| ChoiceView {
                label: p.title.clone(),
                value: p.id.clone(),
            })
            .collect(),
        project: editing.project.clone(),
        models: editing
            .target
            .iter()
            .flat_map(|t| t.models.iter().enumerate())
            .map(|(i, m)| ChoiceView {
                label: m.label.clone(),
                value: i.to_string(),
            })
            .collect(),
        model: editing.model.map_or(String::new(), |i| i.to_string()),
        permissions,
        prompt: editing.prompt.clone(),
        pairing: editing.pairing.clone(),
        can_clone: editing
            .target
            .as_ref()
            .is_some_and(|t| t.projects.is_empty())
            && editing
                .options
                .as_ref()
                .is_some_and(|o| !o.clone_url.is_empty()),
        can_confirm: picker
            && !editing.loading
            && !editing.project.is_empty()
            && editing.model.is_some(),
    })
}
