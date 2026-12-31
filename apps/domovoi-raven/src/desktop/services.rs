//! The model services manager on the Providers pane: the services Codex
//! and Claude Code can run on, each agent's default, and the editor that
//! adds and changes them.
//!
//! Text fields are built once per opened editor and read when a button
//! sends the draft to the core, so a rerender never takes away what is
//! being typed; what the core says about the draft (problems, checks,
//! listed models) is drawn in a part of its own.

use domovoi_core::view::{
    ModelServicesView, ProviderPlanUsageView, ServiceDefaultView, ServiceEditorView,
    ServiceModelRowView, ServiceRowView,
};
use domovoi_core::{Event, ServiceModelDraft};
use raven::*;

use super::ui::Action;
use super::widgets::*;

/// What a button of the editor asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceOp {
    Save,
    Test,
    /// List the models the address for this agent offers.
    Discover(String),
    /// Add the listed models the editor does not have yet.
    AddDiscovered,
    RemoveKey,
    Cancel,
}

struct Form {
    /// The editor this form was built for (its service and title).
    identity: (String, String),
    label: Rid,
    use_claude: Rid,
    claude_url: Rid,
    claude_auth: Rid,
    claude_model: Rid,
    claude_small_model: Rid,
    use_codex: Rid,
    codex_url: Rid,
    models: Rid,
    key: Rid,
    status: Rid,
    /// The models last put in the models field, with what the field does
    /// not show (agents, window, reasoning levels), by id.
    models_shown: Vec<ServiceModelRowView>,
    status_shown: Option<ServiceEditorView>,
}

#[derive(Default)]
pub struct Services {
    form: Option<Form>,
}

fn checked(widget: Rid) -> bool {
    unsafe { Rcheckbox_is_checked(widget) != 0 }
}

fn set_checked(widget: Rid, on: bool) {
    unsafe { Rcheckbox_set_checked(widget, on.into()) };
}

fn muted(parent: Rid, text: &str, size: f32) -> Rid {
    let widget = add(parent, label(text, size, false));
    class(widget, "muted");
    widget
}

/// One model a line: `id` or `id = Name`.
fn models_text(models: &[ServiceModelRowView]) -> String {
    models
        .iter()
        .map(|m| {
            if m.label.is_empty() || m.label == m.id {
                m.id.clone()
            } else {
                format!("{} = {}", m.id, m.label)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn models_from_text(text: &str, known: &[ServiceModelRowView]) -> Vec<ServiceModelDraft> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (id, name) = line
                .split_once('=')
                .map(|(id, name)| (id.trim(), name.trim()))
                .unwrap_or((line, ""));
            let kept = known.iter().find(|m| m.id == id);
            ServiceModelDraft {
                id: id.to_owned(),
                label: name.to_owned(),
                agents: kept.map(|m| m.agents.clone()).unwrap_or_default(),
                context_window: kept.map(|m| m.context_window).unwrap_or_default(),
                reasoning_efforts: kept
                    .map(|m| m.reasoning_efforts.clone())
                    .unwrap_or_default(),
            }
        })
        .collect()
}

fn agents_line(row: &ServiceRowView) -> String {
    row.agents
        .iter()
        .map(|a| {
            let state = match a.status.as_str() {
                "ready" => "ready",
                "failed" => "last test failed",
                "unavailable" => a.message.as_str(),
                _ => "not tested",
            };
            let default = if a.is_default { ", default" } else { "" };
            format!("{}: {state}{default}", a.agent)
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn usage_line(usage: &ProviderPlanUsageView) -> String {
    if usage.refreshing && !usage.observed {
        return "Reading plan usage…".to_owned();
    }
    if !usage.observed {
        return "Plan usage not read yet.".to_owned();
    }
    if usage.windows.is_empty() {
        return "No GLM Coding Plan usage was reported for this key.".to_owned();
    }
    let mut parts = Vec::new();
    if !usage.plan.is_empty() {
        parts.push(format!("Plan: {}", usage.plan));
    }
    for window in &usage.windows {
        let resets = if window.resets.is_empty() {
            String::new()
        } else if window.resets == "now" {
            " · resets now".to_owned()
        } else {
            format!(" · resets {}", window.resets)
        };
        parts.push(format!("{} {} used{resets}", window.label, window.percent));
    }
    if let Some(allowance) = &usage.mcp_tools {
        parts.push(format!("{} {} used", allowance.label, allowance.percent));
    }
    if !usage.checked.is_empty() {
        parts.push(if usage.checked == "now" {
            "checked now".to_owned()
        } else {
            format!("checked {} ago", usage.checked)
        });
    }
    parts.join(" · ")
}

fn default_picker(parent: Rid, default: &ServiceDefaultView, connected: bool, actions: &Actions) {
    let row = add(parent, panel(R_WIDGET_HBOX, 8.0));
    let name = add(
        row,
        label(&format!("New {} work runs on", default.agent), 13.0, false),
    );
    unsafe { Rslot_set_valign(name, R_VALIGN_CENTER) };
    let combo = add(row, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    let labels: Vec<String> = default
        .choices
        .iter()
        .map(|c| {
            if c.enabled || c.service_id == default.service_id {
                c.label.clone()
            } else {
                format!("{} ({})", c.label, c.reason)
            }
        })
        .collect();
    let selected = default
        .choices
        .iter()
        .position(|c| c.service_id == default.service_id);
    combo_items(combo, labels, selected.or(Some(0)));
    unsafe {
        Rwidget_set_accessible_name(
            combo,
            string(&format!("Default service for {}", default.agent)).as_ptr(),
        )
    };
    enabled(combo, connected && default.choices.len() > 1);
    let choices = default.choices.clone();
    let driver = default.driver.clone();
    let current = default.service_id.clone();
    on_combo(combo, actions, move |index| {
        let chosen = usize::try_from(index)
            .ok()
            .and_then(|i| choices.get(i))
            .filter(|c| c.enabled && c.service_id != current);
        match chosen {
            Some(choice) => Action::core(Event::SetDefaultModelService {
                driver: driver.clone(),
                service_id: choice.service_id.clone(),
            }),
            // A choice that cannot be made: the list is drawn again as it was.
            None => Action::core(Event::LoadModelServices),
        }
    });
}

impl Services {
    pub fn editing(&self) -> bool {
        self.form.is_some()
    }

    /// The services card on the Providers pane.
    pub fn render_list(
        &self,
        cards: Rid,
        view: &ModelServicesView,
        connected: bool,
        actions: &Actions,
    ) {
        let card = add(cards, panel(R_WIDGET_VBOX, 8.0));
        class(card, "card");
        add(card, label("Model services", 16.0, true));
        muted(
            card,
            "Run Codex and Claude Code on another API: DeepSeek, Z.ai (GLM), or a server you host. A service's models join the model picker; new work uses an agent's default service, and any conversation can choose another.",
            12.0,
        );
        for row in &view.services {
            let item = add(card, panel(R_WIDGET_VBOX, 4.0));
            class(item, "card");
            let title = if row.preset_label.is_empty() || row.preset_label == row.label {
                row.label.clone()
            } else {
                format!("{} — {}", row.label, row.preset_label)
            };
            add(item, label(&title, 14.0, true));
            muted(item, &agents_line(row), 12.0);
            let key = if row.key_saved {
                "API key saved on the server."
            } else if row.key_required {
                "No API key saved."
            } else {
                "No API key (not needed)."
            };
            let models: Vec<&str> = row.models.iter().map(|m| m.label.as_str()).collect();
            muted(item, &format!("{key} Models: {}.", models.join(", ")), 12.0);
            if let Some(balance) = &row.balance {
                let amounts: Vec<String> = balance
                    .amounts
                    .iter()
                    .map(|a| format!("{} {}", a.total, a.currency))
                    .collect();
                let text = if balance.observed {
                    format!("Balance: {} ({})", amounts.join(", "), balance.checked)
                } else if balance.refreshing {
                    "Reading the balance…".to_owned()
                } else {
                    "Balance not read yet.".to_owned()
                };
                muted(item, &text, 12.0);
                if !balance.issue.is_empty() {
                    muted(item, &balance.issue, 12.0);
                }
            }
            if let Some(usage) = &row.usage {
                if usage.observed || usage.refreshing || usage.issue.is_empty() {
                    muted(item, &usage_line(usage), 12.0);
                }
                if !usage.issue.is_empty() {
                    muted(item, &usage.issue, 12.0);
                }
            }
            for agent in row.agents.iter().filter(|a| a.status == "failed") {
                muted(item, &format!("{}: {}", agent.agent, agent.message), 12.0);
            }
            if row.preset_updated {
                muted(
                    item,
                    "Its preset has changed since it was added: edit it to compare.",
                    12.0,
                );
            }
            let buttons = add(item, panel(R_WIDGET_HBOX, 8.0));
            let chip = |text: &str, action: Action, on: bool| {
                let b = add(buttons, button(text, R_BUTTON_FLAT, actions, action));
                class(b, "chip");
                enabled(b, connected && on);
            };
            chip(
                if row.testing { "Testing…" } else { "Test" },
                Action::core(Event::TestModelService { id: row.id.clone() }),
                !row.testing,
            );
            chip(
                "Edit…",
                Action::core(Event::StartServiceDraft {
                    preset_id: String::new(),
                    service_id: row.id.clone(),
                }),
                true,
            );
            if row.balance.is_some() {
                chip(
                    "Refresh balance",
                    Action::core(Event::RefreshServiceBalance { id: row.id.clone() }),
                    !row.balance.as_ref().is_some_and(|b| b.refreshing),
                );
            }
            if row.usage.is_some() {
                chip(
                    "Refresh usage",
                    Action::core(Event::RefreshServiceUsage { id: row.id.clone() }),
                    !row.usage.as_ref().is_some_and(|u| u.refreshing),
                );
            }
            chip(
                "Remove",
                Action::core(Event::RemoveModelService { id: row.id.clone() }),
                true,
            );
        }
        if !view.services.is_empty() {
            for default in &view.defaults {
                default_picker(card, default, connected, actions);
            }
        }
        let detect_row = add(card, panel(R_WIDGET_HBOX, 8.0));
        let detect_btn = add(
            detect_row,
            button(
                if view.detecting {
                    "Detecting oMLX…"
                } else {
                    "Detect oMLX"
                },
                R_BUTTON_FLAT,
                actions,
                Action::core(Event::DetectLocalModelServices),
            ),
        );
        class(detect_btn, "chip");
        enabled(detect_btn, connected && !view.detecting);
        let detect_hint = add(
            detect_row,
            label(
                "Probes port 8000 and non-secret ~/.omlx/settings.json only when clicked.",
                12.0,
                false,
            ),
        );
        class(detect_hint, "muted");
        unsafe { Rslot_set_valign(detect_hint, R_VALIGN_CENTER) };
        if !view.detect_message.is_empty() {
            muted(card, &view.detect_message, 12.0);
        }
        for detected in &view.detected {
            let item = add(card, panel(R_WIDGET_VBOX, 4.0));
            class(item, "card");
            let title = if detected.source.is_empty() {
                format!("{} ({})", detected.label, detected.base_url)
            } else {
                format!(
                    "{} ({}) — from {}",
                    detected.label, detected.base_url, detected.source
                )
            };
            add(item, label(&title, 14.0, true));
            let detail = if !detected.note.is_empty() {
                detected.note.clone()
            } else if detected.model_count == 0 {
                "No chat or vision models listed yet.".to_owned()
            } else if detected.loaded_model_count > 0 {
                format!(
                    "{} model{}, {} loaded.",
                    detected.model_count,
                    if detected.model_count == 1 { "" } else { "s" },
                    detected.loaded_model_count
                )
            } else {
                format!(
                    "{} model{} available.",
                    detected.model_count,
                    if detected.model_count == 1 { "" } else { "s" }
                )
            };
            muted(item, &detail, 12.0);
            if detected.configured_service_id.is_empty() {
                let b = add(
                    item,
                    button(
                        &format!("Add {}", detected.label),
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::StartDetectedServiceDraft {
                            detected_id: detected.id.clone(),
                        }),
                    ),
                );
                class(b, "btn-secondary");
                unsafe { Rslot_set_halign(b, R_HALIGN_LEFT) };
                enabled(b, connected);
            } else if detected.new_models_count > 0 {
                let b = add(
                    item,
                    button(
                        &format!(
                            "Sync {} new model{}",
                            detected.new_models_count,
                            if detected.new_models_count == 1 { "" } else { "s" }
                        ),
                        R_BUTTON_FLAT,
                        actions,
                        Action::core(Event::StartDetectedServiceDraft {
                            detected_id: detected.id.clone(),
                        }),
                    ),
                );
                class(b, "chip");
                unsafe { Rslot_set_halign(b, R_HALIGN_LEFT) };
                enabled(b, connected);
            } else {
                muted(item, "Already added.", 12.0);
            }
        }
        let add_title = add(card, label("Add a service", 14.0, true));
        class(add_title, "muted");
        for self_hosted in [false, true] {
            if !view.presets.iter().any(|p| p.self_hosted == self_hosted) {
                continue;
            }
            if self_hosted {
                muted(card, "On a server you run", 12.0);
            }
            let presets = wrap_row(card);
            for preset in view.presets.iter().filter(|p| p.self_hosted == self_hosted) {
                let b = add(
                    presets,
                    button(
                        &preset.label,
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::StartServiceDraft {
                            preset_id: preset.id.clone(),
                            service_id: String::new(),
                        }),
                    ),
                );
                class(b, "btn-secondary");
                enabled(b, connected);
            }
        }
        if view.presets.is_empty() && connected {
            muted(card, "Loading the presets…", 12.0);
        }
    }

    /// Builds, refreshes or takes down the editor in `root`.
    pub fn update_editor(
        &mut self,
        root: Rid,
        editor: Option<&ServiceEditorView>,
        connected: bool,
        actions: &Actions,
    ) {
        let Some(editor) = editor else {
            if self.form.take().is_some() {
                unsafe { Rwidget_clear_children(root) };
            }
            return;
        };
        let identity = (editor.service_id.clone(), editor.title.clone());
        if self.form.as_ref().is_none_or(|f| f.identity != identity) {
            unsafe { Rwidget_clear_children(root) };
            self.form = Some(build(root, editor, actions));
        }
        let Some(form) = self.form.as_mut() else {
            return;
        };
        // Models the core changed (listed models were added) reach the field.
        if form.models_shown != editor.models {
            unsafe {
                Rtext_editor_set_text(form.models, string(&models_text(&editor.models)).as_ptr())
            };
            form.models_shown = editor.models.clone();
        }
        if form.status_shown.as_ref() != Some(editor) {
            draw_status(form.status, editor, connected, actions);
            form.status_shown = Some(editor.clone());
        }
    }

    /// The events a button of the editor sends: the fields as typed, then
    /// what the button asks for.
    pub fn events(&mut self, op: ServiceOp) -> Vec<Event> {
        let Some(form) = self.form.as_ref() else {
            return Vec::new();
        };
        if op == ServiceOp::Cancel {
            return vec![Event::CancelServiceDraft];
        }
        let field = |name: &str, value: String| Event::EditServiceDraft {
            field: name.into(),
            value,
        };
        let auth = if unsafe { Rcombo_box_get_selected(form.claude_auth) } == 1 {
            "apiKey"
        } else {
            "bearer"
        };
        let mut events = vec![
            field("label", input_text(form.label)),
            field("useClaude", checked(form.use_claude).to_string()),
            field("claudeUrl", input_text(form.claude_url)),
            field("claudeAuth", auth.into()),
            field("claudeModel", input_text(form.claude_model)),
            field("claudeSmallModel", input_text(form.claude_small_model)),
            field("useCodex", checked(form.use_codex).to_string()),
            field("codexUrl", input_text(form.codex_url)),
            Event::SetServiceDraftModels {
                models: models_from_text(&editor_text(form.models), &form.models_shown),
            },
        ];
        let typed = input_text(form.key).trim().to_owned();
        let key = (!typed.is_empty()).then_some(typed);
        events.push(match op {
            ServiceOp::Save => Event::SaveServiceDraft { key },
            ServiceOp::RemoveKey => Event::SaveServiceDraft {
                key: Some(String::new()),
            },
            ServiceOp::Test => Event::TestServiceDraft { key },
            ServiceOp::Discover(driver) => Event::DiscoverServiceModels { driver, key },
            ServiceOp::AddDiscovered => Event::AddDiscoveredServiceModels {
                ids: form
                    .status_shown
                    .as_ref()
                    .map(|e| {
                        e.discovered
                            .iter()
                            .filter(|m| !m.in_draft)
                            .map(|m| m.id.clone())
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            ServiceOp::Cancel => Event::CancelServiceDraft,
        });
        events
    }
}

fn build(root: Rid, editor: &ServiceEditorView, actions: &Actions) -> Form {
    let column = add(root, panel(R_WIDGET_VBOX, 10.0));
    unsafe {
        Rwidget_set_size(column, 760.0, -1.0);
        Rslot_set_halign(column, R_HALIGN_CENTER);
        Rslot_set_padding(column, 28.0, 24.0, 28.0, 24.0);
    }
    add(column, label(&editor.title, 22.0, true));
    if !editor.description.is_empty() {
        muted(column, &editor.description, 13.0);
    }
    let caption = |text: &str| {
        let widget = add(column, label(text, 12.0, true));
        class(widget, "muted");
    };
    caption("Name");
    let name = add(column, input("Name", &editor.label));

    let use_claude = add(
        column,
        checkbox(
            "Claude Code (Anthropic-compatible API)",
            actions,
            Action::Noop,
        ),
    );
    set_checked(use_claude, editor.use_claude);
    caption("Address");
    let claude_url = add(
        column,
        input(
            "e.g. https://api.deepseek.com/anthropic",
            &editor.claude_url,
        ),
    );
    caption("How the key is sent");
    let claude_auth = add(column, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
    combo_items(
        claude_auth,
        ["Authorization: Bearer", "x-api-key"],
        Some(usize::from(editor.claude_auth == "apiKey")),
    );
    unsafe { Rwidget_set_accessible_name(claude_auth, c"How Claude Code sends the key".as_ptr()) };
    caption("Main model");
    let claude_model = add(column, input("Main model", &editor.claude_model));
    caption("Background and subagent model");
    let claude_small_model = add(
        column,
        input("Blank: the main model", &editor.claude_small_model),
    );

    let use_codex = add(
        column,
        checkbox("Codex (Responses API)", actions, Action::Noop),
    );
    set_checked(use_codex, editor.use_codex);
    caption("Address");
    let codex_url = add(
        column,
        input("e.g. https://api.deepseek.com", &editor.codex_url),
    );

    caption("Models, one a line: id, or id = Name");
    let models = add(column, unsafe { Rtext_editor_create(c"".as_ptr()) });
    unsafe {
        Rwidget_set_size(models, 0.0, 120.0);
        Rtext_editor_set_line_numbers(models, 0);
        Rtext_editor_set_word_wrap(models, 0);
        Rwidget_set_accessible_name(models, c"Models".as_ptr());
        Rtext_editor_set_text(models, string(&models_text(&editor.models)).as_ptr());
    }
    let listing = add(column, panel(R_WIDGET_HBOX, 8.0));
    for (driver, text) in [
        ("claudeAgent", "List Claude Code models"),
        ("codex", "List Codex models"),
    ] {
        let b = add(
            listing,
            button(
                text,
                R_BUTTON_FLAT,
                actions,
                Action::Service(ServiceOp::Discover(driver.into())),
            ),
        );
        class(b, "chip");
    }

    caption("API key");
    let key = add(
        column,
        input(
            match (editor.key_saved, editor.credential_policy.as_str()) {
                (true, _) => "Saved on the server; type a new one to replace it",
                (false, "optional") => "API key (optional for a server you host)",
                (false, _) => "API key",
            },
            "",
        ),
    );
    unsafe { Rtext_input_set_password(key, 1) };
    let links = wrap_row(column);
    for (text, url) in [
        ("Get an API key", &editor.key_url),
        ("Documentation", &editor.docs_url),
    ] {
        if !url.is_empty() {
            let link = chip(links, text, actions, Action::OpenUrl(url.clone()));
            unsafe { Rwidget_set_tooltip(link, string(url).as_ptr()) };
        }
    }
    muted(column, &editor.note, 12.0);

    let status = add(column, panel(R_WIDGET_VBOX, 6.0));
    Form {
        identity: (editor.service_id.clone(), editor.title.clone()),
        label: name,
        use_claude,
        claude_url,
        claude_auth,
        claude_model,
        claude_small_model,
        use_codex,
        codex_url,
        models,
        key,
        status,
        models_shown: editor.models.clone(),
        status_shown: None,
    }
}

fn draw_status(status: Rid, editor: &ServiceEditorView, connected: bool, actions: &Actions) {
    unsafe { Rwidget_clear_children(status) };
    for problem in &editor.problems {
        muted(status, problem, 12.0);
    }
    if editor.moves_conversations {
        muted(
            status,
            "Saving changes this service's address or Claude Code models: conversations started on it before cannot continue.",
            12.0,
        );
    }
    if !editor.error.is_empty() {
        let error = add(status, label(&editor.error, 13.0, false));
        class(error, "error-text");
    }
    for check in &editor.checks {
        let line = add(
            status,
            label(
                &format!(
                    "{} {}: {}",
                    if check.ok { "✓" } else { "✗" },
                    check.agent,
                    check.message
                ),
                13.0,
                false,
            ),
        );
        if !check.ok {
            class(line, "error-text");
        }
    }
    if editor.discovering {
        muted(status, "Asking the service for its models…", 12.0);
    }
    if !editor.discover_message.is_empty() {
        muted(status, &editor.discover_message, 12.0);
    }
    if !editor.discovered.is_empty() {
        let listed: Vec<&str> = editor.discovered.iter().map(|m| m.id.as_str()).collect();
        muted(status, &format!("Listed: {}", listed.join(", ")), 12.0);
        let missing = editor.discovered.iter().filter(|m| !m.in_draft).count();
        if missing > 0 {
            let b = add(
                status,
                button(
                    &format!(
                        "Add {missing} listed model{}",
                        if missing == 1 { "" } else { "s" }
                    ),
                    R_BUTTON_FLAT,
                    actions,
                    Action::Service(ServiceOp::AddDiscovered),
                ),
            );
            class(b, "chip");
            unsafe { Rslot_set_halign(b, R_HALIGN_LEFT) };
        }
    }
    let controls = add(status, panel(R_WIDGET_HBOX, 8.0));
    let cancel = add(
        controls,
        button(
            "Cancel",
            R_BUTTON_FLAT,
            actions,
            Action::Service(ServiceOp::Cancel),
        ),
    );
    class(cancel, "chip");
    let test = add(
        controls,
        button(
            if editor.testing { "Testing…" } else { "Test" },
            R_BUTTON_DEFAULT,
            actions,
            Action::Service(ServiceOp::Test),
        ),
    );
    class(test, "btn-secondary");
    enabled(test, connected && !editor.testing);
    if editor.key_saved {
        let remove = add(
            controls,
            button(
                "Remove key",
                R_BUTTON_FLAT,
                actions,
                Action::Service(ServiceOp::RemoveKey),
            ),
        );
        class(remove, "chip");
        enabled(remove, connected && !editor.saving);
    }
    let save = add(
        controls,
        button(
            if editor.saving { "Saving…" } else { "Save" },
            R_BUTTON_DEFAULT,
            actions,
            Action::Service(ServiceOp::Save),
        ),
    );
    class(save, "btn-primary");
    enabled(save, connected && !editor.saving);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_field_keeps_what_it_does_not_show() {
        let known = vec![ServiceModelRowView {
            id: "deepseek-flash".into(),
            label: "Flash".into(),
            context_window: 1_048_576,
            reasoning_efforts: vec!["high".into()],
            ..Default::default()
        }];
        assert_eq!(models_text(&known), "deepseek-flash = Flash");
        let back = models_from_text("deepseek-flash = Flash\n\n qwen3 \n", &known);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].context_window, 1_048_576);
        assert_eq!(back[0].reasoning_efforts, vec!["high"]);
        assert_eq!((back[1].id.as_str(), back[1].label.as_str()), ("qwen3", ""));
    }
}
