//! Client state for OpenCode workspace agents and its on-demand context inspector.

use crate::model::{Connection, Model};
use crate::rpc::Route;
use crate::update::Cmd;
use crate::view::{ContextInspectionView, ModelOption, StatLineView};
use crux_core::Command;
use domovoi_model::typed::{
    OpenCodeContext, OptionValue, ProviderOptionChoice, ProviderOptionDescriptor,
    SelectProviderOptionDescriptor,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    project_id: String,
    thread_id: Option<String>,
    cwd: String,
    attempt: u64,
}

#[derive(Default)]
pub struct State {
    agents: Option<(Workspace, Option<ProviderOptionDescriptor>)>,
    inspector: Option<Inspector>,
    request: u64,
}

struct Inspector {
    thread: String,
    attempt: u64,
    view: ContextInspectionView,
}

pub fn supported(model: &Model) -> bool {
    model
        .environment
        .as_ref()
        .is_some_and(|env| env.capabilities.open_code_session_controls == Some(true))
}

fn workspace(model: &Model) -> Option<Workspace> {
    if model.connection != Connection::Connected || !supported(model) {
        return None;
    }
    let project_id = if let Some(thread_id) = &model.selected_thread {
        let thread = model.thread_shell(thread_id)?;
        if thread.provider_instance_id.as_str() != "opencode" {
            return None;
        }
        thread.project_id.as_str().to_owned()
    } else {
        if crate::update::current_model(model)?.instance_id != "opencode" {
            return None;
        }
        model.selected_project.clone()?
    };
    Some(Workspace {
        project_id,
        thread_id: model.selected_thread.clone(),
        cwd: model.active_cwd()?,
        attempt: model.attempt,
    })
}

pub fn load_agents(model: &mut Model) -> Cmd {
    let Some(workspace) = workspace(model) else {
        return Command::done();
    };
    if model
        .open_code
        .agents
        .as_ref()
        .is_some_and(|(requested, _)| requested == &workspace)
    {
        return Command::done();
    }
    model.open_code.agents = Some((workspace.clone(), None));
    crate::update::call(
        model,
        crate::requests::open_code_agents(&workspace.project_id, workspace.thread_id.as_deref()),
        Route::OpenCodeAgents(workspace.clone()),
    )
}

pub fn agents_answered(
    model: &mut Model,
    requested: &Workspace,
    choices: Vec<ProviderOptionChoice>,
) {
    if let Some((workspace, descriptor)) = &mut model.open_code.agents
        && workspace == requested
        && !choices.is_empty()
    {
        *descriptor = Some(ProviderOptionDescriptor::Select(
            SelectProviderOptionDescriptor {
                id: "agent".into(),
                label: "Agent".into(),
                description: None,
                options: choices,
                current_value: Some("build".into()),
                prompt_injected_values: None,
                role: None,
            },
        ));
    }
}

pub fn agent_descriptor<'a>(
    model: &'a Model,
    opt: &ModelOption,
) -> Option<&'a ProviderOptionDescriptor> {
    let (asked, descriptor) = model.open_code.agents.as_ref()?;
    let current = model.active_cwd()?;
    if opt.instance_id == "opencode"
        && asked.cwd == current
        && asked.thread_id == model.selected_thread
        && asked.attempt == model.attempt
    {
        return descriptor.as_ref();
    }
    None
}

pub fn saved_agent(model: &Model) -> Option<&str> {
    let thread = model.thread_shell(model.selected_thread.as_deref()?)?;
    if thread.model_selection.instance_id.as_str() != "opencode" {
        return None;
    }
    thread
        .model_selection
        .options
        .iter()
        .flatten()
        .find_map(|option| match &option.value {
            OptionValue::Choice(id) if option.id == "agent" => Some(id.as_str()),
            _ => None,
        })
}

pub fn can_inspect(model: &Model) -> bool {
    supported(model)
        && model.thread.as_ref().is_some_and(|thread| {
            thread.record.provider_instance_id.as_str() == "opencode"
                && thread
                    .record
                    .active_provider_thread_id
                    .as_ref()
                    .and_then(|id| thread.provider_threads.get(id))
                    .is_some_and(|provider| {
                        provider.driver.as_str() == "opencode"
                            && provider
                                .native_thread_ref
                                .as_ref()
                                .is_some_and(|reference| reference.native_id.is_some())
                    })
        })
}

pub fn inspect(model: &mut Model) -> Cmd {
    let Some(thread) = model.selected_thread.clone().filter(|_| can_inspect(model)) else {
        return Command::done();
    };
    if model.connection != Connection::Connected {
        return Command::done();
    }
    model.open_code.request = model.open_code.request.wrapping_add(1);
    let request = model.open_code.request;
    let view = model
        .open_code
        .inspector
        .take()
        .filter(|state| state.thread == thread && state.attempt == model.attempt)
        .map_or_else(ContextInspectionView::default, |state| state.view);
    model.open_code.inspector = Some(Inspector {
        thread: thread.clone(),
        attempt: model.attempt,
        view: ContextInspectionView {
            loading: true,
            error: String::new(),
            ..view
        },
    });
    crate::update::call(
        model,
        crate::requests::open_code_context(&thread),
        Route::OpenCodeContext {
            thread_id: thread,
            request,
        },
    )
}

pub fn close_inspector(model: &mut Model) {
    model.open_code.inspector = None;
}

pub fn inspection(model: &Model) -> Option<ContextInspectionView> {
    let inspector = model.open_code.inspector.as_ref()?;
    (model.selected_thread.as_deref() == Some(&inspector.thread)
        && model.attempt == inspector.attempt)
        .then(|| inspector.view.clone())
}

pub fn refresh_inspector(model: &mut Model) -> Cmd {
    if inspection(model).is_some() {
        inspect(model)
    } else {
        Command::done()
    }
}

pub fn context_answered(
    model: &mut Model,
    thread: &str,
    request: u64,
    context: Result<OpenCodeContext, String>,
) {
    let Some(inspector) = &mut model.open_code.inspector else {
        return;
    };
    if inspector.thread != thread || model.open_code.request != request {
        return;
    }
    inspector.view.loading = false;
    let context = match context {
        Ok(context) => context,
        Err(error) => {
            inspector.view.error = error;
            return;
        }
    };
    let mut usage = Vec::new();
    if let Some(used) = context.used_tokens {
        let value = match context.max_tokens {
            Some(max) if max > 0 => format!("{used} / {max} tokens"),
            _ => format!("{used} tokens"),
        };
        usage.push(StatLineView {
            label: "Context usage".into(),
            value,
        });
    }
    match context.buckets {
        Some(buckets) => usage.extend(buckets.into_iter().map(|bucket| {
            let mut label = bucket.id.replace(['-', '_'], " ");
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            StatLineView {
                label,
                value: format!("{} tokens", bucket.tokens),
            }
        })),
        None => usage.push(StatLineView {
            label: "Category breakdown".into(),
            value: "Unavailable".into(),
        }),
    }
    let history = context
        .entries
        .into_iter()
        .map(|entry| StatLineView {
            label: match entry.role.as_str() {
                "user" => "You",
                "summary" => "Compaction summary",
                _ => "OpenCode",
            }
            .into(),
            value: entry.text,
        })
        .collect();
    inspector.view = ContextInspectionView {
        loading: false,
        error: String::new(),
        usage,
        history,
        truncated: context.truncated,
    };
}
