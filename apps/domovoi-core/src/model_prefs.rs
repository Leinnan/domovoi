//! What the user set for the models the providers offer: which are favorites,
//! which are hidden, and the order of the models, of the sections they are
//! listed in and of the favorites.
//!
//! A *section* is a provider instance's own models, or its models on one
//! model service. The model picker and the Models settings page both read
//! [`catalog`], so they always agree.

use crate::model::{Connection, Model};
use crate::present::{model_match_score, upstream_provider};
use crate::requests::{self, SettingsPatch};
use crate::update::{Cmd, model_options, settings_change};
use crate::view::{ModelOption, ModelPrefGroupView, ModelRowView, ModelsSettingsView};
use crux_core::{Command, render::render};
use domovoi_model::typed::{
    ModelFavorite, ModelGroupRef, NATIVE_MODEL_SERVICE, ProviderInstanceId,
    ProviderModelPreference, ServerProvider, ServerProviderModel, ServerProviderState,
    ServerSettings, ServiceModelPreference,
};
use std::collections::{HashMap, HashSet};

/// A section: the provider instance, and the model service (empty for the
/// instance's own models).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Section {
    pub instance: String,
    pub service: String,
}

impl Section {
    pub fn new(instance: &str, service: &str) -> Self {
        Self {
            instance: instance.to_owned(),
            service: own_or(service).to_owned(),
        }
    }

    fn of(option: &ModelOption) -> Self {
        Self::new(
            &option.instance_id,
            option.model_service_id.as_deref().unwrap_or_default(),
        )
    }

    /// Names the section in a list; clients read nothing from it.
    pub fn key(&self) -> String {
        if self.service.is_empty() {
            self.instance.clone()
        } else {
            format!("{}@{}", self.instance, self.service)
        }
    }

    fn service(&self) -> Option<String> {
        Some(self.service.clone()).filter(|s| !s.is_empty())
    }

    fn reference(&self) -> ModelGroupRef {
        ModelGroupRef {
            provider: ProviderInstanceId::from(self.instance.as_str()),
            service: self.service(),
        }
    }
}

/// A service id, empty for the agent's own however it is written.
fn own_or(service: &str) -> &str {
    if service == NATIVE_MODEL_SERVICE {
        ""
    } else {
        service
    }
}

/// A model in its section.
pub type Key = (Section, String);

pub struct Entry<'a> {
    pub record: &'a ServerProviderModel,
    pub option: ModelOption,
    /// OpenCode's and Pi's upstream provider, else empty.
    pub detail: String,
    pub favorite: bool,
    pub hidden: bool,
}

impl Entry<'_> {
    pub fn row(&self) -> ModelRowView {
        ModelRowView {
            name: if self.record.name.is_empty() {
                self.option.model.clone()
            } else {
                self.record.name.clone()
            },
            detail: self.detail.clone(),
            favorite: self.favorite,
            hidden: self.hidden,
            chosen: false,
            option: self.option.clone(),
        }
    }
}

pub struct Group<'a> {
    pub section: Section,
    pub provider: &'a ServerProvider,
    /// `Claude Code`, or `Claude Code · DeepSeek` on a service.
    pub title: String,
    /// The user put the models in an order of their own.
    pub custom_order: bool,
    pub models: Vec<Entry<'a>>,
}

impl Group<'_> {
    pub fn status(&self) -> String {
        self.provider.status.as_str().to_owned()
    }

    /// Why the provider cannot be used, when it can't.
    pub fn message(&self) -> String {
        if self.provider.status == ServerProviderState::Ready {
            return String::new();
        }
        self.provider.message.clone().unwrap_or_default()
    }

    fn slugs(&self) -> Vec<String> {
        self.models.iter().map(|e| e.option.model.clone()).collect()
    }

    /// A favorite's row says which section it is from.
    pub fn favorite_row(&self, entry: &Entry) -> ModelRowView {
        let mut row = entry.row();
        row.detail = if entry.detail.is_empty() {
            self.title.clone()
        } else {
            format!("{} · {}", self.title, entry.detail)
        };
        row
    }
}

pub struct Catalog<'a> {
    /// Every section in the user's order, with every model in it.
    pub groups: Vec<Group<'a>>,
    /// Where the favorites are: indexes into `groups` and its `models`.
    pub favorites: Vec<(usize, usize)>,
}

/// Every model offered, in the order the user wants them.
///
/// Built from indexes: an OpenCode can list hundreds of models, and this is
/// read for every view.
pub fn catalog(model: &Model) -> Catalog<'_> {
    let settings = model.settings.as_ref();
    let providers: HashMap<&str, &ServerProvider> = model
        .providers
        .iter()
        .map(|p| (p.instance_id.as_str(), p))
        .collect();
    let favorites = favorites(settings);
    let starred: HashSet<&Key> = favorites.iter().collect();
    let hidden = hidden(settings);

    let mut groups: Vec<Group> = Vec::new();
    let mut at: HashMap<Section, usize> = HashMap::new();
    for (record, option) in model_options(model) {
        let Some(provider) = providers.get(option.instance_id.as_str()).copied() else {
            continue;
        };
        let section = Section::of(&option);
        let index = *at.entry(section.clone()).or_insert_with(|| {
            let name = provider.display_name.as_deref().unwrap_or_default();
            groups.push(Group {
                title: match record.sub_provider.as_deref() {
                    Some(service) if !section.service.is_empty() && !service.is_empty() => {
                        format!("{name} · {service}")
                    }
                    _ => name.to_owned(),
                },
                section: section.clone(),
                provider,
                custom_order: false,
                models: Vec::new(),
            });
            groups.len() - 1
        });
        let key = (section, option.model.clone());
        groups[index].models.push(Entry {
            record,
            detail: if key.0.service.is_empty() {
                upstream_provider(provider.driver.as_str(), &option.model)
            } else {
                String::new()
            },
            favorite: starred.contains(&key),
            hidden: hidden.contains(&key),
            option,
        });
    }
    // A provider that lists no models (signed out) still shows, with why.
    for provider in &model.providers {
        if provider.enabled
            && provider.models.is_empty()
            && provider.status != ServerProviderState::Ready
            && provider.message.as_deref().is_some_and(|m| !m.is_empty())
        {
            groups.push(Group {
                section: Section::new(provider.instance_id.as_str(), ""),
                provider,
                title: provider.display_name.clone().unwrap_or_default(),
                custom_order: false,
                models: Vec::new(),
            });
        }
    }

    for group in &mut groups {
        if matches!(group.provider.driver.as_str(), "opencode" | "pi") {
            // OpenCode and Pi list models in no particular order.
            group.models.sort_by_cached_key(|e| {
                let name = if e.record.name.is_empty() {
                    &e.option.model
                } else {
                    &e.record.name
                };
                (e.detail.clone(), name.to_lowercase())
            });
        }
        let order = model_order(settings, &group.section);
        if !order.is_empty() {
            group.custom_order = true;
            let rank = ranks(order.iter().map(String::as_str));
            group
                .models
                .sort_by_key(|e| *rank.get(e.option.model.as_str()).unwrap_or(&usize::MAX));
        }
    }
    let sections = group_order(settings);
    if !sections.is_empty() {
        let rank = ranks(sections.iter());
        groups.sort_by_key(|g| *rank.get(&g.section).unwrap_or(&usize::MAX));
    }

    let mut place: HashMap<(&Section, &str), (usize, usize)> = HashMap::new();
    for (g, group) in groups.iter().enumerate() {
        for (m, entry) in group.models.iter().enumerate() {
            place
                .entry((&group.section, entry.option.model.as_str()))
                .or_insert((g, m));
        }
    }
    let favorites = favorites
        .iter()
        .filter_map(|(section, slug)| place.get(&(section, slug.as_str())).copied())
        .collect();
    Catalog { groups, favorites }
}

/// Where each item comes in a saved order (its first place, if it is there twice).
fn ranks<T: Eq + std::hash::Hash>(order: impl Iterator<Item = T>) -> HashMap<T, usize> {
    let mut rank = HashMap::new();
    for (index, item) in order.enumerate() {
        rank.entry(item).or_insert(index);
    }
    rank
}

// ---- the settings as they are ----

/// The favorites, in their order.
fn favorites(settings: Option<&ServerSettings>) -> Vec<Key> {
    settings
        .and_then(|s| s.favorites.as_ref()?.as_ref())
        .into_iter()
        .flatten()
        .map(|f| {
            (
                Section::new(
                    f.provider.as_str(),
                    f.service.as_deref().unwrap_or_default(),
                ),
                f.model.clone(),
            )
        })
        .collect()
}

/// Every model hidden from the picker.
pub fn hidden(settings: Option<&ServerSettings>) -> HashSet<Key> {
    let mut all = HashSet::new();
    let preferences = settings.and_then(|s| s.provider_model_preferences.as_ref()?.as_ref());
    for (instance, preference) in preferences.into_iter().flatten() {
        let instance = instance.as_str();
        let own = std::iter::once(("", &preference.hidden_models));
        let services = preference
            .services
            .iter()
            .flatten()
            .map(|(service, p)| (service.as_str(), &p.hidden_models));
        for (service, slugs) in own.chain(services) {
            let section = Section::new(instance, service);
            all.extend(
                slugs
                    .iter()
                    .flatten()
                    .map(|slug| (section.clone(), slug.clone())),
            );
        }
    }
    all
}

/// Whether a picker option is hidden by one of `hidden`.
pub fn is_hidden(hidden: &HashSet<Key>, option: &ModelOption) -> bool {
    !hidden.is_empty() && hidden.contains(&(Section::of(option), option.model.clone()))
}

fn model_order<'a>(settings: Option<&'a ServerSettings>, section: &Section) -> &'a [String] {
    let preference = settings
        .and_then(|s| s.provider_model_preferences.as_ref()?.as_ref())
        .and_then(|p| p.get(section.instance.as_str()));
    let order = if section.service.is_empty() {
        preference.and_then(|p| p.model_order.as_deref())
    } else {
        preference
            .and_then(|p| p.services.as_ref()?.get(&section.service))
            .and_then(|p| p.model_order.as_deref())
    };
    order.unwrap_or_default()
}

fn group_order(settings: Option<&ServerSettings>) -> Vec<Section> {
    settings
        .and_then(|s| s.model_group_order.as_ref()?.as_ref())
        .into_iter()
        .flatten()
        .map(|g| {
            Section::new(
                g.provider.as_str(),
                g.service.as_deref().unwrap_or_default(),
            )
        })
        .collect()
}

// ---- the local copy, changed the way the server will ----

/// The hidden models and the model order of a section.
type Lists<'a> = (&'a mut Option<Vec<String>>, &'a mut Option<Vec<String>>);

fn preference_mut<'a>(settings: &'a mut ServerSettings, section: &Section) -> Lists<'a> {
    let own = settings
        .provider_model_preferences
        .get_or_insert_default()
        .get_or_insert_default()
        .entry(ProviderInstanceId::from(section.instance.as_str()))
        .or_insert_with(|| ProviderModelPreference {
            hidden_models: Some(vec![]),
            model_order: Some(vec![]),
            services: None,
        });
    if section.service.is_empty() {
        return (&mut own.hidden_models, &mut own.model_order);
    }
    let on_service = own
        .services
        .get_or_insert_default()
        .entry(section.service.clone())
        .or_insert_with(|| ServiceModelPreference {
            hidden_models: Some(vec![]),
            model_order: Some(vec![]),
        });
    (&mut on_service.hidden_models, &mut on_service.model_order)
}

fn mark_favorite(settings: &mut ServerSettings, (section, slug): &Key, favorite: bool) {
    let list = settings
        .favorites
        .get_or_insert_default()
        .get_or_insert_default();
    let record = favorite_record(section, slug);
    if !favorite {
        list.retain(|f| *f != record);
    } else if !list.contains(&record) {
        list.push(record);
    }
}

fn mark_hidden(settings: &mut ServerSettings, (section, slug): &Key, hidden: bool) {
    let (list, order) = preference_mut(settings, section);
    let list = list.get_or_insert_default();
    list.retain(|m| m != slug);
    if hidden {
        list.push(slug.clone());
    }
    order.get_or_insert_default();
}

fn favorite_record(section: &Section, slug: &str) -> ModelFavorite {
    ModelFavorite {
        provider: ProviderInstanceId::from(section.instance.as_str()),
        model: slug.to_owned(),
        service: section.service(),
    }
}

// ---- changes ----

/// Stars a model or not; a hidden one starred is shown again.
pub fn set_favorite(model: &mut Model, section: Section, slug: String, favorite: bool) -> Cmd {
    let key = (section, slug);
    let unhide = favorite && hidden(model.settings.as_ref()).contains(&key);
    change(
        model,
        &[(key.clone(), favorite)],
        if unhide { vec![(key, false)] } else { vec![] },
    )
}

/// Hides a model or shows it; a favorite hidden is no favorite any more.
pub fn set_hidden(model: &mut Model, section: Section, slug: String, hide: bool) -> Cmd {
    hide_all(model, vec![(section, slug)], hide)
}

/// Hides or shows every model of a section that the page shows (those its
/// search finds, when there is one).
pub fn set_section_hidden(model: &mut Model, section: &Section, hide: bool) -> Cmd {
    let query = model.pages.models_query.trim();
    let keys = catalog(model)
        .groups
        .iter()
        .filter(|g| g.section == *section)
        .flat_map(|g| g.models.iter().map(move |e| (g, e)))
        .filter(|(g, e)| e.hidden != hide && matches(query, g, e))
        .map(|(g, e)| (g.section.clone(), e.option.model.clone()))
        .collect();
    hide_all(model, keys, hide)
}

fn hide_all(model: &mut Model, keys: Vec<Key>, hide: bool) -> Cmd {
    if keys.is_empty() {
        return Command::done();
    }
    let starred: HashSet<Key> = if hide {
        favorites(model.settings.as_ref()).into_iter().collect()
    } else {
        HashSet::new()
    };
    let unstar: Vec<(Key, bool)> = keys
        .iter()
        .filter(|key| starred.contains(key))
        .map(|key| (key.clone(), false))
        .collect();
    change(
        model,
        &unstar,
        keys.into_iter().map(|key| (key, hide)).collect(),
    )
}

fn change(model: &mut Model, starred: &[(Key, bool)], hidden: Vec<(Key, bool)>) -> Cmd {
    let patch = requests::server_update_settings(SettingsPatch::Models {
        favorites: starred,
        hidden: &hidden,
    });
    settings_change(model, patch, |model| {
        let settings = model.settings.get_or_insert_default();
        for (key, favorite) in starred {
            mark_favorite(settings, key, *favorite);
        }
        for (key, hide) in &hidden {
            mark_hidden(settings, key, *hide);
        }
    })
}

/// Puts a model at place `to` of its section.
pub fn move_model(model: &mut Model, section: Section, slug: &str, to: u32) -> Cmd {
    let shown = catalog(model)
        .groups
        .iter()
        .find(|g| g.section == section)
        .map(Group::slugs)
        .unwrap_or_default();
    let saved = model_order(model.settings.as_ref(), &section).to_vec();
    match moved(saved, shown, &slug.to_owned(), to) {
        Some(order) => set_order(model, section, order),
        None => render(),
    }
}

/// The section's models in the provider's order again.
pub fn reset_order(model: &mut Model, section: Section) -> Cmd {
    set_order(model, section, vec![])
}

fn set_order(model: &mut Model, section: Section, order: Vec<String>) -> Cmd {
    let patch = requests::server_update_settings(SettingsPatch::ModelOrder {
        section: &section,
        order: &order,
    });
    settings_change(model, patch, |model| {
        let (hidden, saved) = preference_mut(model.settings.get_or_insert_default(), &section);
        hidden.get_or_insert_default();
        *saved = Some(order);
    })
}

/// Puts a section at place `to`.
pub fn move_group(model: &mut Model, section: &Section, to: u32) -> Cmd {
    let shown = catalog(model)
        .groups
        .iter()
        .map(|g| g.section.clone())
        .collect();
    let saved = group_order(model.settings.as_ref());
    match moved(saved, shown, section, to) {
        Some(order) => set_group_order(model, Some(order.iter().map(Section::reference).collect())),
        None => render(),
    }
}

/// `None` is the server's own order.
pub fn set_group_order(model: &mut Model, order: Option<Vec<ModelGroupRef>>) -> Cmd {
    let changed = ServerSettings {
        model_group_order: Some(order.clone()),
        ..Default::default()
    };
    let patch = requests::server_update_settings(SettingsPatch::Settings(&changed));
    settings_change(model, patch, |model| {
        model.settings.get_or_insert_default().model_group_order = Some(order);
    })
}

/// Puts a favorite at place `to` of the favorites.
pub fn move_favorite(model: &mut Model, section: Section, slug: String, to: u32) -> Cmd {
    let found = catalog(model);
    let shown = found
        .favorites
        .iter()
        .map(|&(g, m)| {
            let group = &found.groups[g];
            (group.section.clone(), group.models[m].option.model.clone())
        })
        .collect();
    let saved = favorites(model.settings.as_ref());
    let Some(order) = moved(saved, shown, &(section, slug), to) else {
        return render();
    };
    let list: Vec<ModelFavorite> = order
        .iter()
        .map(|(section, slug)| favorite_record(section, slug))
        .collect();
    let changed = ServerSettings {
        favorites: Some(Some(list.clone())),
        ..Default::default()
    };
    let patch = requests::server_update_settings(SettingsPatch::Settings(&changed));
    settings_change(model, patch, |model| {
        model.settings.get_or_insert_default().favorites = Some(Some(list));
    })
}

/// The order to save once `item` is at place `to` of those `shown`.
///
/// What the saved order holds and is not shown now (a signed-out provider's
/// section, a model not listed at the moment) keeps its place. `None` when
/// nothing moves.
fn moved<T: Clone + Eq + std::hash::Hash>(
    saved: Vec<T>,
    mut shown: Vec<T>,
    item: &T,
    to: u32,
) -> Option<Vec<T>> {
    let mut seen = HashSet::new();
    shown.retain(|i| seen.insert(i.clone()));
    let from = shown.iter().position(|i| i == item)?;
    let to = (to as usize).min(shown.len() - 1);
    if from == to {
        return None;
    }
    let mut order: Vec<T> = Vec::with_capacity(saved.len() + shown.len());
    let mut placed = HashSet::new();
    for i in saved.into_iter().chain(shown.iter().cloned()) {
        if placed.insert(i.clone()) {
            order.push(i);
        }
    }
    let item = shown.remove(from);
    shown.insert(to, item);
    let mut next = shown.into_iter();
    for slot in order.iter_mut().filter(|i| seen.contains(*i)) {
        if let Some(i) = next.next() {
            *slot = i;
        }
    }
    Some(order)
}

// ---- the page ----

fn matches(query: &str, group: &Group, entry: &Entry) -> bool {
    query.is_empty()
        || model_match_score(query, &entry.record.name, &entry.option.model, &group.title).is_some()
}

/// The Models settings page. Empty until it is opened (`LoadSettings("models")`).
pub fn view(model: &Model) -> ModelsSettingsView {
    if !model.pages.models_loaded || model.connection != Connection::Connected {
        return ModelsSettingsView::default();
    }
    let query = model.pages.models_query.trim();
    let found = catalog(model);
    ModelsSettingsView {
        query: model.pages.models_query.clone(),
        favorites: found
            .favorites
            .iter()
            .map(|&(g, m)| (&found.groups[g], &found.groups[g].models[m]))
            .filter(|(g, e)| matches(query, g, e))
            .map(|(g, e)| g.favorite_row(e))
            .collect(),
        custom_group_order: !group_order(model.settings.as_ref()).is_empty(),
        groups: found
            .groups
            .iter()
            .map(|g| ModelPrefGroupView {
                key: g.section.key(),
                instance_id: g.section.instance.clone(),
                service_id: g.section.service.clone(),
                title: g.title.clone(),
                status: g.status(),
                message: g.message(),
                custom_order: g.custom_order,
                hidden_count: g.models.iter().filter(|e| e.hidden).count() as u32,
                models: g
                    .models
                    .iter()
                    .filter(|e| matches(query, g, e))
                    .map(Entry::row)
                    .collect(),
            })
            .filter(|g| query.is_empty() || !g.models.is_empty())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn what_is_not_shown_keeps_its_place() {
        let saved = vec!["a", "gone", "b"];
        // "c" is new: it comes after what was put in order.
        assert_eq!(
            moved(saved.clone(), vec!["a", "b", "c"], &"c", 0),
            Some(vec!["c", "gone", "a", "b"])
        );
        assert_eq!(
            moved(saved.clone(), vec!["a", "b", "c"], &"a", 99),
            Some(vec!["b", "gone", "c", "a"])
        );
        assert_eq!(moved(saved.clone(), vec!["a", "b"], &"a", 0), None);
        assert_eq!(moved(saved, vec!["a", "b"], &"x", 0), None);
    }
}
