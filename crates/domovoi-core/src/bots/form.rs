//! The form that makes a bot, or changes one. The core keeps the agent chosen
//! in it (its options depend on the model) and the picture; the rest is the
//! shell's until it is saved.

use super::{BotAction, find, look};
use crate::companion::CompanionLook;
use crate::model::Model;
use crate::present::{model_picker, runtime_modes, trait_view};
use crate::update;
use crate::view::{BotFormView, ChoiceView, ModelOption, TraitView};
use domovoi_model::typed::{
    Bot, BotLook, LastUsedModelSelection, ModelSelection, ModelServiceRef, NATIVE_MODEL_SERVICE,
    OptionSelection, OptionValue, ProviderOptionDescriptor,
};
use std::collections::BTreeMap;

pub struct Form {
    /// None makes a new bot.
    pub bot: Option<String>,
    /// None while no agent can be chosen.
    pub option: Option<ModelOption>,
    /// The options picked for that model, by their id.
    values: BTreeMap<String, OptionValue>,
    pub look: CompanionLook,
    look_changed: bool,
    pub saving: bool,
    /// Why it could not be saved.
    pub problem: String,
}

/// What saving sends.
pub(super) struct Chosen {
    pub selection: Option<ModelSelection>,
    pub look: Option<BotLook>,
}

fn random_look() -> CompanionLook {
    crate::companion::derive(update::command_id().as_str())
}

fn option_of(model: &Model, selection: &ModelSelection) -> ModelOption {
    let (instance, slug) = (selection.instance_id.as_str(), selection.model.as_str());
    let service = selection.model_service.as_ref();
    update::find_option(model, instance, slug, service)
        .map(|(_, option)| option)
        .unwrap_or_else(|| ModelOption {
            instance_id: instance.into(),
            model: slug.into(),
            label: slug.into(),
            model_service_id: service.map(|s| s.id.clone()),
            model_service_revision: service.map(|s| s.revision),
        })
}

fn values_of(selection: &ModelSelection) -> BTreeMap<String, OptionValue> {
    let options = selection.options.iter().flatten();
    options.map(|o| (o.id.clone(), o.value.clone())).collect()
}

/// How a model was last used, for the options a new choice of it starts with.
fn last_used(model: &Model, option: &ModelOption) -> BTreeMap<String, OptionValue> {
    let record = update::model_record(model, &option.instance_id, &option.model);
    let history = model.last_used_model_selections.as_deref();
    record
        .zip(history)
        .and_then(|((record, _), history)| {
            LastUsedModelSelection::latest(history, &option.instance_id.as_str().into(), record)
        })
        .map(|used| values_of(&used.selection))
        .unwrap_or_default()
}

/// The model's options, its effort first.
fn descriptors<'a>(model: &'a Model, option: &ModelOption) -> Vec<&'a ProviderOptionDescriptor> {
    update::effort_descriptor(model, option)
        .into_iter()
        .chain(update::trait_descriptors(model, option))
        .collect()
}

/// Whether the agent is Claude on a claude.ai plan, which pays for runs
/// nobody started only where the owner lets it.
fn on_a_plan(model: &Model, option: &ModelOption) -> bool {
    let native = option
        .model_service_id
        .as_deref()
        .is_none_or(|id| id == NATIVE_MODEL_SERVICE);
    native
        && model.providers.iter().any(|p| {
            p.instance_id.as_str() == option.instance_id
                && p.driver.as_str() == "claudeAgent"
                && !p
                    .auth
                    .r#type
                    .as_deref()
                    .is_some_and(|kind| kind.to_lowercase().contains("key"))
        })
}

impl Form {
    /// For the bot `id`, or a new one when it is empty.
    pub fn open(model: &Model, id: &str) -> Option<Self> {
        let made = |bot, option, values, look| Form {
            bot,
            option,
            values,
            look,
            look_changed: false,
            saving: false,
            problem: String::new(),
        };
        if id.is_empty() {
            let option = update::default_model(model);
            let values = option
                .as_ref()
                .map(|o| last_used(model, o))
                .unwrap_or_default();
            return Some(made(None, option, values, random_look()));
        }
        let bot = find(model, id)?;
        let option = option_of(model, &bot.model_selection);
        let values = values_of(&bot.model_selection);
        Some(made(Some(bot.id.clone()), Some(option), values, look(bot)))
    }

    fn pick_model(&mut self, model: &Model, picked: ModelOption) {
        // Back to the bot's own model: with the options it has.
        let own = self
            .bot
            .as_deref()
            .and_then(|id| find(model, id))
            .map(|bot| &bot.model_selection)
            .filter(|own| {
                own.instance_id.as_str() == picked.instance_id && own.model == picked.model
            });
        self.values = own.map_or_else(|| last_used(model, &picked), values_of);
        self.option = Some(picked);
    }

    fn pick_option(&mut self, model: &Model, id: String, value: String) {
        let Some(option) = &self.option else { return };
        let descriptor = descriptors(model, option)
            .into_iter()
            .find(|d| d.id() == Some(id.as_str()));
        let value = match descriptor {
            Some(ProviderOptionDescriptor::Boolean(_)) => OptionValue::Switch(value == "true"),
            Some(_) if value.is_empty() => {
                self.values.remove(&id);
                return;
            }
            Some(d) => {
                let value = OptionValue::Choice(value);
                if !d.accepts(&value) {
                    return;
                }
                value
            }
            None => return,
        };
        self.values.insert(id, value);
    }

    /// Carries out what changes the form alone.
    pub(super) fn edit(&mut self, model: &Model, action: BotAction) {
        self.problem.clear();
        match action {
            BotAction::PickModel { option } => self.pick_model(model, option),
            BotAction::PickOption { option_id, value } => {
                self.pick_option(model, option_id, value);
            }
            BotAction::ShuffleLook => self.set_look(random_look()),
            BotAction::SetLook { look } => self.set_look(look),
            _ => {}
        }
    }

    fn set_look(&mut self, look: CompanionLook) {
        self.look = look;
        self.look_changed = true;
    }

    fn selection(&self, model: &Model) -> Option<ModelSelection> {
        let option = self.option.as_ref()?;
        let options: Vec<OptionSelection> = descriptors(model, option)
            .into_iter()
            .filter_map(|d| {
                let id = d.id()?;
                let value = self.values.get(id).filter(|value| d.accepts(value))?;
                Some(OptionSelection {
                    id: id.to_owned(),
                    value: value.clone(),
                })
            })
            .collect();
        Some(ModelSelection {
            instance_id: option.instance_id.as_str().into(),
            model: option.model.clone(),
            options: (!options.is_empty()).then_some(options),
            model_service: option
                .model_service_id
                .as_ref()
                .filter(|id| *id != NATIVE_MODEL_SERVICE)
                .map(|id| {
                    ModelServiceRef::new(id.clone(), option.model_service_revision.unwrap_or(1))
                }),
        })
    }

    pub(super) fn chosen(&self, model: &Model) -> Chosen {
        let before = self.bot.as_deref().and_then(|id| find(model, id));
        // An unlisted model (signed out) has no options to read here: a form
        // that leaves the agent as it is leaves it alone.
        let kept = before.is_some_and(|bot| {
            self.option.as_ref() == Some(&option_of(model, &bot.model_selection))
                && self.values == values_of(&bot.model_selection)
        });
        Chosen {
            selection: (!kept).then(|| self.selection(model)).flatten(),
            look: (before.is_none() || self.look_changed).then(|| as_record(&self.look)),
        }
    }

    pub fn view(&self, model: &Model) -> BotFormView {
        let bot = self.bot.as_deref().and_then(|id| find(model, id));
        let option = self.option.as_ref();
        let (favorites, groups, _) = model_picker(model, option);
        let mut projects = vec![ChoiceView {
            value: String::new(),
            label: "No project".into(),
        }];
        projects.extend(
            crate::sidebar::listed_projects(model)
                .filter(|p| {
                    !matches!(p.archived_at, Some(Some(_))) && !crate::issues::project_is_scratch(p)
                })
                .map(|p| ChoiceView {
                    value: p.id.as_str().to_owned(),
                    label: p.title.clone(),
                }),
        );
        let traits: Vec<TraitView> = option
            .map(|option| {
                descriptors(model, option)
                    .into_iter()
                    .filter_map(|d| {
                        let picked = self.values.get(d.id()?).filter(|v| d.accepts(v));
                        trait_view(d, picked.cloned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let other_agent = |bot: &Bot| {
            option.is_some_and(|o| o.instance_id != bot.model_selection.instance_id.as_str())
        };
        BotFormView {
            form_bot_id: self.bot.clone().unwrap_or_default(),
            form_name: bot.map(|b| b.name.clone()).unwrap_or_default(),
            form_look: self.look.clone(),
            form_favorites: favorites,
            form_groups: groups,
            form_model: option.cloned(),
            form_traits: traits,
            form_blocked: option.map_or_else(
                || "No agent is set up on this server yet.".into(),
                |o| update::provider_blocked(model, &o.instance_id),
            ),
            form_permissions: runtime_modes(),
            form_permission: bot
                .map_or("auto-accept-edits", |b| b.runtime_mode.as_str())
                .to_owned(),
            form_projects: projects,
            form_project: bot
                .and_then(|b| b.project_id.as_ref())
                .map(|p| p.as_str().to_owned())
                .unwrap_or_default(),
            form_asks_plan: option.is_some_and(|o| on_a_plan(model, o)),
            form_may_use_plan: bot.is_some_and(|b| b.may_use_plan == Some(true)),
            form_own_project_only: bot.is_some_and(|b| b.own_project_only == Some(true)),
            form_paused: bot.is_some_and(|b| b.paused),
            form_new_chat: bot.is_some_and(|b| b.home_thread_id.is_some() && other_agent(b)),
            form_saving: self.saving,
            form_problem: self.problem.clone(),
        }
    }
}

fn as_record(look: &CompanionLook) -> BotLook {
    BotLook {
        body: look.body.clone(),
        eye_shape: look.eye_shape.clone(),
        pupil: look.pupil.clone(),
        pupil_size: look.pupil_size.clone(),
        antenna: look.antenna,
        ears: look.ears.clone(),
        eyebrows: look.eyebrows,
        energy: look.energy.clone(),
        blink: look.blink.clone(),
        follow: look.follow,
    }
}
