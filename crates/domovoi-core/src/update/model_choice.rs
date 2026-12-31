//! Which model and options the composer sends with.

use super::*;

/// Every enabled provider's models: each model's record as the server sent
/// it, with what the composer selects it by.
pub fn model_options(model: &Model) -> Vec<(&ServerProviderModel, ModelOption)> {
    model
        .providers
        .iter()
        .filter(|p| p.enabled)
        .flat_map(|p| {
            let instance = p.instance_id.as_str();
            let provider = p.display_name.as_deref().unwrap_or(instance);
            p.models.iter().map(move |m| {
                let service = m
                    .model_service
                    .as_ref()
                    .and_then(|_| m.sub_provider.as_deref())
                    .filter(|label| !label.is_empty());
                let opt = ModelOption {
                    instance_id: instance.to_owned(),
                    model: m.slug.clone(),
                    label: match service {
                        Some(service) => format!("{provider} · {service} · {}", m.name),
                        None => format!("{provider} · {}", m.name),
                    },
                    model_service_id: Some(
                        m.model_service
                            .as_ref()
                            .map_or(domovoi_model::typed::NATIVE_MODEL_SERVICE, |s| {
                                s.id.as_str()
                            })
                            .to_owned(),
                    ),
                    model_service_revision: Some(
                        m.model_service.as_ref().map_or(1, |s| s.revision),
                    ),
                };
                (m, opt)
            })
        })
        .collect()
}

/// Whether an option is reached through a particular service.
pub fn option_service_matches(
    opt: &ModelOption,
    service: &domovoi_model::typed::ModelServiceRef,
) -> bool {
    opt.model_service_id.as_deref() == Some(service.id.as_str())
        && opt.model_service_revision == Some(service.revision)
}

pub(crate) fn find_option<'a>(
    model: &'a Model,
    instance: &str,
    slug: &str,
    service: Option<&domovoi_model::typed::ModelServiceRef>,
) -> Option<(&'a ServerProviderModel, ModelOption)> {
    model_options(model)
        .into_iter()
        .find(|(record, opt)| {
            opt.instance_id == instance
                && record.answers_to(slug)
                && service.is_none_or(|service| option_service_matches(opt, service))
        })
        .map(|(record, mut opt)| {
            // A selection made through an alias stays written as the alias.
            opt.model = slug.to_owned();
            (record, opt)
        })
}

/// Why a provider can't take a message, or empty when it can (or its status
/// is not known yet).
pub fn provider_blocked(model: &Model, instance: &str) -> String {
    let Some(p) = model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance)
    else {
        return String::new();
    };
    if !matches!(
        p.status,
        ServerProviderState::Error | ServerProviderState::Disabled
    ) && p.enabled
    {
        return String::new();
    }
    let name = p
        .display_name
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or(instance);
    p.message
        .as_deref()
        .filter(|m| !m.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{name} can't run on the server right now."))
}

pub(super) fn provider_ready(model: &Model, instance: &str) -> bool {
    model
        .providers
        .iter()
        .any(|p| p.instance_id.as_str() == instance && p.status == ServerProviderState::Ready)
}

/// The listed model of `instance` that `slug` names (its own slug first,
/// else an alias), with how the composer selects it: by `slug`, as saved.
pub fn model_record<'a>(
    model: &'a Model,
    instance: &str,
    slug: &str,
) -> Option<(&'a ServerProviderModel, ModelOption)> {
    let provider = model
        .providers
        .iter()
        .find(|provider| provider.enabled && provider.instance_id.as_str() == instance)?;
    let record = provider.model_named(slug)?;
    let label = format!(
        "{} · {}",
        provider.display_name.as_deref().unwrap_or(instance),
        record.name
    );
    Some((
        record,
        ModelOption {
            instance_id: instance.to_owned(),
            model: slug.to_owned(),
            label,
            model_service_id: Some(
                record
                    .model_service
                    .as_ref()
                    .map_or(domovoi_model::typed::NATIVE_MODEL_SERVICE, |s| {
                        s.id.as_str()
                    })
                    .to_owned(),
            ),
            model_service_revision: Some(record.model_service.as_ref().map_or(1, |s| s.revision)),
        },
    ))
}

/// The key a project's remembered model is kept under.
pub(super) fn project_model_key(model: &Model, project_id: &str) -> (String, String) {
    (
        model.active_env.clone().unwrap_or_default(),
        project_id.to_owned(),
    )
}

/// Remembers a model for a project in the active environment.
pub(super) fn remember_project_model(
    model: &mut Model,
    environment_id: &str,
    project_id: &str,
    option: &ModelOption,
) {
    if project_id.is_empty() {
        return;
    }
    model.project_models.insert(
        (environment_id.to_owned(), project_id.to_owned()),
        option.clone(),
    );
}

/// The model a new message uses: the thread's, the selected project's
/// remembered model or newest thread's model (while still listed), the
/// composer's global choice, the default from settings, or the first ready
/// provider's default model.
pub fn current_model(model: &Model) -> Option<ModelOption> {
    let find =
        |instance: &str, slug: &str, service: Option<&domovoi_model::typed::ModelServiceRef>| {
            find_option(model, instance, slug, service).map(|(_, o)| o)
        };
    if let Some(t) = model
        .selected_thread
        .as_deref()
        .and_then(|t| model.thread_shell(t))
    {
        let (i, m) = (
            t.model_selection.instance_id.as_str(),
            t.model_selection.model.as_str(),
        );
        return find(i, m, t.model_selection.model_service.as_ref()).or_else(|| {
            Some(ModelOption {
                instance_id: i.into(),
                model: m.into(),
                label: m.into(),
                model_service_id: t
                    .model_selection
                    .model_service
                    .as_ref()
                    .map(|s| s.id.clone()),
                model_service_revision: t
                    .model_selection
                    .model_service
                    .as_ref()
                    .map(|s| s.revision),
            })
        });
    }
    if let Some(project_id) = model.selected_project.as_deref() {
        if let Some(remembered) = model
            .project_models
            .get(&project_model_key(model, project_id))
            && let Some(o) = find(
                &remembered.instance_id,
                &remembered.model,
                remembered
                    .model_service_id
                    .as_ref()
                    .map(|id| {
                        domovoi_model::typed::ModelServiceRef::new(
                            id.clone(),
                            remembered.model_service_revision.unwrap_or(1),
                        )
                    })
                    .as_ref(),
            )
        {
            return Some(o);
        }
        if let Some(t) = model
            .threads
            .iter()
            .filter(|thread| thread.project_id.as_str() == project_id)
            .max_by(|a, b| a.updated_at.cmp(&b.updated_at))
        {
            let (i, m) = (
                t.model_selection.instance_id.as_str(),
                t.model_selection.model.as_str(),
            );
            if let Some(o) = find(i, m, t.model_selection.model_service.as_ref()) {
                return Some(o);
            }
        }
    }
    // A pick the provider no longer lists (signed out, another account) is no pick.
    if let Some(m) = &model.composer.model
        && let Some(o) = find(
            &m.instance_id,
            &m.model,
            m.model_service_id
                .as_ref()
                .map(|id| {
                    domovoi_model::typed::ModelServiceRef::new(
                        id.clone(),
                        m.model_service_revision.unwrap_or(1),
                    )
                })
                .as_ref(),
        )
    {
        return Some(o);
    }
    default_model(model)
}

/// The default model from settings, else the first ready provider's.
pub(crate) fn default_model(model: &Model) -> Option<ModelOption> {
    let options = model_options(model);
    if let Some(Some(d)) = model
        .settings
        .as_ref()
        .map(|settings| &settings.default_model_selection)
        && let Some(o) = d
            .as_ref()
            .and_then(|d| find_option(model, d.instance_id.as_str(), &d.model, None))
            .map(|(_, option)| option)
    {
        return Some(o);
    }
    let ready: Vec<&(&ServerProviderModel, ModelOption)> = options
        .iter()
        .filter(|(_, o)| provider_ready(model, &o.instance_id))
        .collect();
    ready
        .iter()
        .find(|(m, _)| m.is_default == Some(true))
        .or(ready.first())
        .map(|(_, o)| o.clone())
}

/// The option descriptors of the model `opt` names.
pub(super) fn descriptors<'a>(
    model: &'a Model,
    opt: &ModelOption,
) -> &'a [ProviderOptionDescriptor] {
    find_option(
        model,
        &opt.instance_id,
        &opt.model,
        opt.model_service_id
            .as_ref()
            .map(|id| {
                domovoi_model::typed::ModelServiceRef::new(
                    id.clone(),
                    opt.model_service_revision.unwrap_or(1),
                )
            })
            .as_ref(),
    )
    .map_or(&[], |(m, _)| m.descriptors())
}

/// Whether a descriptor is a reasoning select by its role (Antigravity's
/// `thought_level`), not by one of the effort ids.
pub(super) fn reasoning_by_role(d: &ProviderOptionDescriptor) -> bool {
    matches!(d, ProviderOptionDescriptor::Select(s) if s.role == Some(domovoi_model::typed::ProviderOptionRole::Reasoning))
        && !matches!(d.id(), Some("effort" | "reasoningEffort"))
}

/// The effort option descriptor of a model: `effort` or `reasoningEffort`,
/// else the select whose role is reasoning (a thinking level).
pub fn effort_descriptor<'a>(
    model: &'a Model,
    opt: &ModelOption,
) -> Option<&'a ProviderOptionDescriptor> {
    let all = descriptors(model, opt);
    all.iter()
        .find(|d| matches!(d.id(), Some("effort" | "reasoningEffort")))
        .or_else(|| all.iter().find(|d| reasoning_by_role(d)))
}

/// Whether the model's effort can be left to the provider: a thinking level
/// the server has not seen for this model (no current value, no default),
/// shown as "Default" and not sent.
pub fn effort_default_allowed(model: &Model, opt: &ModelOption) -> bool {
    effort_descriptor(model, opt).is_some_and(|d| {
        reasoning_by_role(d)
            && d.current_value().is_none()
            && !d.options().iter().any(|o| o.is_default == Some(true))
    })
}

/// The effort a model runs at here, from the draft, thread, history or provider.
pub fn current_effort(model: &Model, opt: &ModelOption) -> Option<String> {
    let d = effort_descriptor(model, opt)?;
    let offered = |v: &str| d.options().iter().any(|o| o.id == v);
    let defaultable = effort_default_allowed(model, opt);
    if let Some(e) = d.id().and_then(|id| model_option_edit(model, opt, id)) {
        if offered(e) {
            return Some(e.to_owned());
        }
        // "Default" picked: left to the provider.
        if e.is_empty() && defaultable {
            return None;
        }
    }
    if let Some(OptionValue::Choice(value)) = saved_model_option(model, opt, d) {
        return Some(value.clone());
    }
    if defaultable {
        return None;
    }
    let current = d
        .current_value()
        .filter(|v| reasoning_by_role(d) && offered(v));
    current.map(str::to_owned).or_else(|| {
        d.options()
            .iter()
            .find(|o| o.is_default == Some(true))
            .or(d.options().first())
            .map(|o| o.id.clone())
    })
}

pub(super) fn saved_model_option<'a>(
    model: &'a Model,
    opt: &ModelOption,
    descriptor: &ProviderOptionDescriptor,
) -> Option<&'a OptionValue> {
    let record = model_record(model, &opt.instance_id, &opt.model).map(|(record, _)| record);
    let selection = model
        .selected_thread
        .as_deref()
        .and_then(|thread| model.thread_shell(thread))
        .map(|thread| &thread.model_selection)
        .filter(|selection| {
            selection.instance_id.as_str() == opt.instance_id
                && (selection.model == opt.model
                    || record.is_some_and(|record| record.answers_to(&selection.model)))
        });
    let selection = match selection {
        Some(selection) => selection,
        None => {
            &LastUsedModelSelection::latest(
                model.last_used_model_selections.as_deref()?,
                &opt.instance_id.as_str().into(),
                record?,
            )?
            .selection
        }
    };
    selection
        .options
        .iter()
        .flatten()
        .find(|option| {
            descriptor.id() == Some(option.id.as_str()) && descriptor.accepts(&option.value)
        })
        .map(|option| &option.value)
}

pub(super) fn model_edit_key(model: &Model, instance: &str, slug: &str) -> ModelEditKey {
    let canonical = model_record(model, instance, slug).map_or(slug, |(record, _)| &record.slug);
    ModelEditKey {
        draft: model.draft_key(),
        instance: instance.to_owned(),
        model: canonical.to_owned(),
    }
}

pub(super) fn model_option_edit<'a>(
    model: &'a Model,
    opt: &ModelOption,
    id: &str,
) -> Option<&'a str> {
    model
        .composer
        .model_edits
        .get(&model_edit_key(model, &opt.instance_id, &opt.model))?
        .get(id)
        .map(|edit| edit.value.as_str())
}

pub(super) fn used_model_edits(
    model: &Model,
    instance: &str,
    slug: &str,
) -> Option<UsedModelEdits> {
    let key = model_edit_key(model, instance, slug);
    model
        .composer
        .model_edits
        .contains_key(&key)
        .then_some(UsedModelEdits {
            key,
            revision: model.composer.model_edit_revision,
        })
}

/// The model's options other than effort (fast mode, context window…).
pub fn trait_descriptors<'a>(
    model: &'a Model,
    opt: &ModelOption,
) -> Vec<&'a ProviderOptionDescriptor> {
    let effort = effort_descriptor(model, opt).and_then(ProviderOptionDescriptor::id);
    descriptors(model, opt)
        .iter()
        .filter(|d| {
            matches!(
                d,
                ProviderOptionDescriptor::Select(_) | ProviderOptionDescriptor::Boolean(_)
            )
        })
        .filter(|d| !matches!(d.id(), Some("effort" | "reasoningEffort")) && d.id() != effort)
        .chain(crate::opencode::agent_descriptor(model, opt))
        .collect()
}

/// A model option from the draft, thread or history (`None`: provider default).
pub fn chosen_trait(
    model: &Model,
    opt: &ModelOption,
    d: &ProviderOptionDescriptor,
) -> Option<OptionValue> {
    let id = d.id()?;
    if id == "agent" && opt.instance_id == "opencode" {
        return open_code_agent(model, opt).map(OptionValue::Choice);
    }
    if let Some(v) = model_option_edit(model, opt, id) {
        let value = match d {
            ProviderOptionDescriptor::Boolean(_) => OptionValue::Switch(v == "true"),
            _ => OptionValue::Choice(v.to_owned()),
        };
        if d.accepts(&value) {
            return Some(value);
        }
    }
    saved_model_option(model, opt, d).cloned()
}

pub(super) fn open_code_agent(model: &Model, opt: &ModelOption) -> Option<String> {
    model_option_edit(model, opt, "agent")
        .or_else(|| crate::opencode::saved_agent(model))
        .map(str::to_owned)
}

/// The model as a command names it, with the effort and options chosen for it.
pub(super) fn model_selection(model: &Model, opt: &ModelOption) -> ModelSelection {
    let effort = effort_descriptor(model, opt)
        .and_then(ProviderOptionDescriptor::id)
        .zip(current_effort(model, opt));
    let mut options: Vec<OptionSelection> = effort
        .map(|(id, effort)| OptionSelection {
            id: id.to_owned(),
            value: OptionValue::Choice(effort),
        })
        .into_iter()
        .collect();
    for d in trait_descriptors(model, opt)
        .into_iter()
        .filter(|d| !(opt.instance_id == "opencode" && d.id() == Some("agent")))
    {
        if let (Some(id), Some(value)) = (d.id(), chosen_trait(model, opt, d)) {
            options.push(OptionSelection {
                id: id.to_owned(),
                value,
            });
        }
    }
    if opt.instance_id == "opencode"
        && let Some(id) = open_code_agent(model, opt)
    {
        options.push(OptionSelection {
            id: "agent".into(),
            value: OptionValue::Choice(id),
        });
    }
    let resolved = model.last_used_model_selections.is_some()
        && find_option(
            model,
            &opt.instance_id,
            &opt.model,
            opt.model_service_id
                .as_ref()
                .map(|id| {
                    domovoi_model::typed::ModelServiceRef::new(
                        id.clone(),
                        opt.model_service_revision.unwrap_or(1),
                    )
                })
                .as_ref(),
        )
        .is_some();
    ModelSelection {
        instance_id: opt.instance_id.as_str().into(),
        model: opt.model.clone(),
        options: (resolved || !options.is_empty()).then_some(options),
        model_service: match opt.model_service_id.as_deref() {
            Some(domovoi_model::typed::NATIVE_MODEL_SERVICE) => {
                // Saying nothing keeps the built-in service on a client that
                // has never switched, and keeps the request the same as an
                // older core's. It becomes explicit only to leave a custom
                // service for the built-in one on the same agent.
                let leaving_custom = model
                    .selected_thread
                    .as_deref()
                    .and_then(|id| model.thread_shell(id))
                    .and_then(|thread| thread.model_selection.model_service.as_ref())
                    .is_some_and(|service| !service.is_native());
                leaving_custom.then(domovoi_model::typed::ModelServiceRef::native)
            }
            Some(id) => Some(domovoi_model::typed::ModelServiceRef::new(
                id.to_owned(),
                opt.model_service_revision.unwrap_or(1),
            )),
            None => None,
        },
    }
}

pub fn steerable_run(model: &Model, shell: &ThreadShell) -> Option<String> {
    let run = shell.active_run_id.as_ref()?;
    if shell.activity_run_status != Some(Some(ActivityRunStatus::Running))
        || shell.pending_runtime_request.is_some()
    {
        return None;
    }
    let instance = shell.provider_instance_id.as_str();
    let driver = model
        .providers
        .iter()
        .find(|p| p.instance_id.as_str() == instance)
        .map_or(instance, |p| p.driver.as_str());
    domovoi_model::ProviderDriver::parse(driver)
        .is_some_and(domovoi_model::ProviderDriver::can_steer)
        .then(|| run.as_str().to_owned())
}

pub fn composer_runtime_mode(model: &Model) -> String {
    if let Some(t) = model
        .selected_thread
        .as_deref()
        .and_then(|t| model.thread_shell(t))
    {
        return t.runtime_mode.as_str().to_owned();
    }
    if !model.composer.runtime_mode.as_str().is_empty() {
        return model.composer.runtime_mode.as_str().to_owned();
    }
    model
        .settings
        .as_ref()
        .and_then(|settings| settings.default_runtime_mode.as_ref())
        .map_or("full-access", |mode| mode.as_str())
        .to_owned()
}

pub fn composer_interaction_mode(model: &Model) -> String {
    if let Some(t) = model
        .selected_thread
        .as_deref()
        .and_then(|t| model.thread_shell(t))
    {
        return t.interaction_mode.as_str().to_owned();
    }
    if model.composer.interaction_mode.as_str().is_empty() {
        "default".into()
    } else {
        model.composer.interaction_mode.as_str().to_owned()
    }
}
