use std::collections::HashMap;

use domovoi_core::view::{
    ChoiceView, FailoverInstanceView, FailoverPoolView, ImportedSessionsView, ModelServicesView,
    ProviderView, SettingsView,
};
use domovoi_core::{Event, ProviderInstanceEdit};
use raven::*;

use super::ui::Action;
use super::widgets::*;

pub struct Providers {
    pub root: Rid,
    list: Rid,
    cards: Rid,
    editor_root: Rid,
    editor: Option<Editor>,
    previous: Vec<ProviderView>,
    previous_limits: Vec<domovoi_core::view::ProviderLimitsView>,
    previous_services: Option<ModelServicesView>,
    /// Where the service editor is shown, in place of the list.
    service_root: Rid,
    pub services: super::services::Services,
    availability: Option<(
        bool,
        (bool, bool),
        Vec<FailoverPoolView>,
        Vec<FailoverInstanceView>,
    )>,
    redirects: HashMap<String, Rid>,
}

impl Providers {
    pub fn new(parent: Rid) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        let list = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        let column = add(list, panel(R_WIDGET_VBOX, 0.0));
        unsafe {
            Rwidget_set_size(column, 860.0, -1.0);
            Rslot_set_halign(column, R_HALIGN_CENTER);
            Rslot_set_padding(column, 28.0, 24.0, 28.0, 24.0);
        }
        let cards = add(column, panel(R_WIDGET_VBOX, 12.0));
        let editor_root = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        visible(editor_root, false);
        let service_root = fill(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        visible(service_root, false);
        unsafe {
            Rwidget_set_name(list, c"providers-scroll".as_ptr());
            Rwidget_set_name(service_root, c"service-editor-scroll".as_ptr());
        }
        Self {
            root,
            list,
            cards,
            editor_root,
            editor: None,
            previous: Vec::new(),
            previous_limits: Vec::new(),
            previous_services: None,
            service_root,
            services: super::services::Services::default(),
            availability: None,
            redirects: HashMap::new(),
        }
    }

    pub fn update(
        &mut self,
        settings: &SettingsView,
        usage_limits: &[domovoi_core::view::ProviderLimitsView],
        connected: bool,
        actions: &Actions,
    ) {
        let availability = (
            connected,
            (settings.can_add_antigravity, settings.can_add_claude),
            settings.failover_pools.clone(),
            settings.failover_instances.clone(),
        );
        // The service editor stands in for the list while it is open.
        self.services.update_editor(
            self.service_root,
            settings.services.editor.as_ref(),
            connected,
            actions,
        );
        let editing = self.services.editing();
        visible(self.service_root, editing);
        if self.editor.is_none() {
            visible(self.list, !editing);
        }
        let mut listed = settings.services.clone();
        listed.editor = None;
        if self.availability.as_ref() == Some(&availability)
            && self.previous == settings.providers
            && self.previous_services.as_ref() == Some(&listed)
            && self.previous_limits == usage_limits
        {
            return;
        }
        let scroll = offset(self.list);
        let drafts = self
            .redirects
            .drain()
            .filter_map(|(id, field)| {
                let old = self
                    .previous
                    .iter()
                    .find(|provider| provider.instance_id == id)?;
                let new = settings
                    .providers
                    .iter()
                    .find(|provider| provider.instance_id == id)?;
                (connected && new.sign_in.takes_redirect && old.sign_in.url == new.sign_in.url)
                    .then(|| (id, input_text(field)))
            })
            .collect::<HashMap<_, _>>();
        unsafe { Rwidget_clear_children(self.cards) };
        let toolbar = add(self.cards, panel(R_WIDGET_HBOX, 8.0));
        let title = fill(toolbar, label("Providers", 22.0, true));
        unsafe { Rslot_set_valign(title, R_VALIGN_CENTER) };
        let refresh = add(
            toolbar,
            button(
                "Check again",
                R_BUTTON_DEFAULT,
                actions,
                Action::core(Event::RefreshProviders),
            ),
        );
        class(refresh, "btn-secondary");
        enabled(refresh, connected);
        unsafe { Rslot_set_valign(refresh, R_VALIGN_CENTER) };
        for (offered, text, action) in [
            (
                settings.can_add_claude,
                "Add Claude account…",
                Action::NewClaudeAccount,
            ),
            (
                settings.can_add_antigravity,
                "Add Antigravity account…",
                Action::EditProvider(None),
            ),
        ] {
            if !connected || !offered {
                continue;
            }
            let add_button = add(toolbar, button(text, R_BUTTON_DEFAULT, actions, action));
            class(add_button, "btn-primary");
            unsafe { Rslot_set_valign(add_button, R_VALIGN_CENTER) };
        }
        let models_btn = add(
            toolbar,
            button(
                "Models",
                R_BUTTON_DEFAULT,
                actions,
                Action::OpenPane(super::workspace::Pane::Models),
            ),
        );
        class(models_btn, "chip");
        unsafe { Rslot_set_valign(models_btn, R_VALIGN_CENTER) };
        let settings_btn = add(
            toolbar,
            button(
                "Server & Projects",
                R_BUTTON_DEFAULT,
                actions,
                Action::OpenPane(super::workspace::Pane::Settings),
            ),
        );
        class(settings_btn, "chip");
        unsafe { Rslot_set_valign(settings_btn, R_VALIGN_CENTER) };
        let close_btn = add(
            toolbar,
            button(
                "Close",
                R_BUTTON_FLAT,
                actions,
                Action::OpenPane(super::workspace::Pane::Chat),
            ),
        );
        class(close_btn, "chip");
        unsafe { Rslot_set_valign(close_btn, R_VALIGN_CENTER) };
        if !connected {
            let notice = add(
                self.cards,
                label("Connect to the server to set up providers.", 14.0, false),
            );
            class(notice, "muted");
        } else if settings.providers.is_empty() {
            let notice = add(
                self.cards,
                label("No providers reported by this server.", 14.0, false),
            );
            class(notice, "muted");
        }
        self.services
            .render_list(self.cards, &settings.services, connected, actions);
        for provider in &settings.providers {
            let draft = drafts.get(&provider.instance_id).map_or("", String::as_str);
            let structured = usage_limits
                .iter()
                .find(|l| l.instance_id == provider.instance_id);
            let redirect =
                provider_card(self.cards, provider, structured, draft, connected, actions);
            if let Some(redirect) = redirect {
                self.redirects
                    .insert(provider.instance_id.clone(), redirect);
            }
        }
        failover(self.cards, settings, connected, actions);
        self.previous.clone_from(&settings.providers);
        self.previous_limits = usage_limits.to_vec();
        self.previous_services = Some(listed);
        self.availability = Some(availability);
        if !connected {
            self.clear_editor();
        }
        unsafe { Rscroll_box_set_offset(self.list, 0.0, scroll) };
    }

    pub fn edit(&mut self, provider: Option<&ProviderView>, actions: &Actions) {
        self.open(provider, "antigravity", actions);
    }

    /// The editor of a new Claude account.
    pub fn new_claude(&mut self, actions: &Actions) {
        self.open(None, CLAUDE, actions);
    }

    fn open(&mut self, provider: Option<&ProviderView>, driver: &str, actions: &Actions) {
        self.clear_editor();
        self.editor = Some(Editor::new(self.editor_root, provider, driver, actions));
        visible(self.list, false);
        visible(self.editor_root, true);
        unsafe { Rscroll_box_set_offset(self.editor_root, 0.0, 0.0) };
    }

    pub fn clear_editor(&mut self) {
        if self.editor.take().is_some() {
            unsafe { Rwidget_clear_children(self.editor_root) };
            visible(self.editor_root, false);
            visible(self.list, true);
        }
    }

    pub fn scope_changed(&mut self) {
        self.clear_editor();
        for field in self.redirects.values() {
            set_input(*field, "");
        }
        self.availability = None;
    }

    pub fn update_editor(&self) {
        if let Some(editor) = &self.editor {
            editor.update();
        }
    }

    pub fn edited(&self) -> Result<Option<ProviderInstanceEdit>, &'static str> {
        self.editor.as_ref().map(Editor::value).transpose()
    }

    pub fn redirect(&self, id: &str) -> Option<String> {
        let value = input_text(*self.redirects.get(id)?);
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    }

    pub fn clear_redirect(&self, id: &str) {
        if let Some(&field) = self.redirects.get(id) {
            set_input(field, "");
        }
    }
}

fn provider_status_kind(status: &str, signed_in: bool) -> &'static str {
    let lower = status.to_ascii_lowercase();
    if lower.contains("ready") || lower == "ok" || lower == "authenticated" {
        "ready"
    } else if lower.contains("error")
        || lower.contains("fail")
        || lower.contains("unauthenticated")
        || lower.contains("missing")
        || lower.contains("unavailable")
        || lower.contains("not signed")
    {
        "error"
    } else if !signed_in && status.is_empty() {
        "error"
    } else {
        "neutral"
    }
}

fn provider_status_label(provider: &ProviderView) -> String {
    if !provider.status.is_empty() {
        let mut chars = provider.status.chars();
        match chars.next() {
            Some(first) if first.is_lowercase() => {
                first.to_uppercase().collect::<String>() + chars.as_str()
            }
            _ => provider.status.clone(),
        }
    } else if provider.signed_in {
        "Ready".into()
    } else {
        "Unauthenticated".into()
    }
}

fn version_label(version: &str) -> Option<String> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(if trimmed.starts_with('v') || trimmed.starts_with('V') {
        trimmed.to_owned()
    } else {
        format!("v{trimmed}")
    })
}

fn parse_limits(limits: &str) -> (Vec<(String, u32)>, String) {
    let mut rows = Vec::new();
    let mut resets = String::new();
    let mut pending_prefix: Option<&str> = None;
    for piece in limits.split(['·', ',']) {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        if let Some(rest) = piece.strip_prefix("resets ") {
            resets = rest.trim().to_owned();
            pending_prefix = None;
            continue;
        }
        if let Some(percent_pos) = piece.rfind('%') {
            let before = piece[..percent_pos].trim_end();
            let digits_start = before
                .rfind(|c: char| !c.is_ascii_digit())
                .map_or(0, |index| index + 1);
            if let Ok(percent) = before[digits_start..].parse::<u32>() {
                let raw_label = before[..digits_start].trim();
                let base_label = if raw_label.is_empty() {
                    "Usage"
                } else {
                    raw_label
                };
                let full_label = match pending_prefix.take() {
                    Some(prefix) => format!("{prefix} · {base_label}"),
                    None => base_label.to_owned(),
                };
                rows.push((full_label, percent.min(100)));
            }
        } else {
            pending_prefix = Some(piece);
        }
    }
    (rows, resets)
}

fn usage_class(percent: u32) -> &'static str {
    if percent >= 90 {
        "usage-high"
    } else if percent >= 75 {
        "usage-warn"
    } else {
        "usage-ok"
    }
}

fn usage_text_class(percent: u32) -> &'static str {
    if percent >= 90 {
        "usage-high-text"
    } else if percent >= 75 {
        "usage-warn-text"
    } else {
        "usage-ok-text"
    }
}

fn split_message(message: &str) -> (String, Option<String>) {
    let trimmed = message.trim();
    if trimmed.contains('`') {
        let mut parts = trimmed.splitn(2, '`');
        let explanation = parts
            .next()
            .unwrap_or("")
            .trim_end_matches(':')
            .trim()
            .to_owned();
        if let Some(rest) = parts.next()
            && let Some(command) = rest.split('`').next().map(str::trim)
            && !command.is_empty()
        {
            return (
                if explanation.is_empty() {
                    "Command".into()
                } else {
                    explanation
                },
                Some(command.to_owned()),
            );
        }
    }
    let mut lines = trimmed.lines();
    let first = lines.next().unwrap_or("").trim().to_owned();
    let rest = lines.collect::<Vec<_>>().join("\n");
    if !rest.trim().is_empty() {
        return (first, Some(rest.trim().to_owned()));
    }
    if let Some(command) = trimmed.strip_prefix("$ ") {
        return ("Run this command".into(), Some(command.trim().to_owned()));
    }
    (first, None)
}

fn provider_card(
    parent: Rid,
    provider: &ProviderView,
    limits: Option<&domovoi_core::view::ProviderLimitsView>,
    draft: &str,
    connected: bool,
    actions: &Actions,
) -> Option<Rid> {
    let card = add(parent, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    class(card, "provider-card");
    unsafe { Rborder_set_padding(card, 18.0, 16.0, 18.0, 16.0) };
    outline_from_theme(card, 1.0);
    let body = add(card, panel(R_WIDGET_VBOX, 10.0));
    let header = add(body, panel(R_WIDGET_HBOX, 8.0));

    let name = if provider.name.is_empty() {
        &provider.instance_id
    } else {
        &provider.name
    };
    let name_label = add(header, label(name, 15.5, true));
    unsafe {
        Rlabel_set_wrap(name_label, 0);
        Rslot_set_valign(name_label, R_VALIGN_CENTER);
    }
    if let Some(version) = version_label(&provider.version) {
        let pill = add(header, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(pill, "pill-meta");
        unsafe {
            Rborder_set_padding(pill, 6.0, 1.0, 6.0, 1.0);
            Rslot_set_valign(pill, R_VALIGN_CENTER);
        }
        outline_from_theme(pill, 1.0);
        let text = add(pill, label(&version, 10.5, false));
        class(text, "meta");
        unsafe { Rlabel_set_wrap(text, 0) };
    }
    let auth = if !provider.auth.is_empty() {
        provider.auth.as_str()
    } else if provider.signed_in {
        "authenticated"
    } else {
        ""
    };
    if !auth.is_empty() {
        let auth_label = add(header, label(auth, 12.0, false));
        class(auth_label, "meta");
        unsafe {
            Rlabel_set_wrap(auth_label, 0);
            Rslot_set_valign(auth_label, R_VALIGN_CENTER);
        }
    }
    fill(header, unsafe { Rwidget_create(R_WIDGET_SPACER) });

    let kind = provider_status_kind(&provider.status, provider.signed_in);
    let status = provider_status_label(provider);
    let pill = add(header, unsafe { Rwidget_create(R_WIDGET_BORDER) });
    class(pill, &format!("status-pill status-{kind}"));
    outline_from_theme(pill, 1.0);
    unsafe {
        Rborder_set_padding(pill, 8.0, 3.0, 8.0, 3.0);
        Rslot_set_valign(pill, R_VALIGN_CENTER);
    }
    let pill_row = add(pill, panel(R_WIDGET_HBOX, 5.0));
    let dot = add(pill_row, label("●", 8.0, false));
    class(dot, &format!("dot-{kind}"));
    let status_text = add(pill_row, label(&status, 11.5, false));
    class(status_text, &format!("status-{kind}-text"));
    unsafe {
        Rlabel_set_wrap(dot, 0);
        Rlabel_set_wrap(status_text, 0);
        for widget in [dot, status_text] {
            Rslot_set_valign(widget, R_VALIGN_CENTER);
        }
    }

    let id = || provider.instance_id.clone();
    let switch = add(
        header,
        button(
            if provider.enabled {
                "Disable"
            } else {
                "Enable"
            },
            R_BUTTON_DEFAULT,
            actions,
            Action::core(Event::SetProviderEnabled {
                instance_id: id(),
                enabled: !provider.enabled,
            }),
        ),
    );
    class(
        switch,
        if provider.enabled {
            "btn-secondary"
        } else {
            "btn-primary"
        },
    );
    enabled(switch, connected && provider.can_switch);
    unsafe { Rslot_set_valign(switch, R_VALIGN_CENTER) };

    // Quota section: prefer structured LimitWindowView remaining headroom, falling back to string parsing.
    let (quota, resets): (Vec<(String, u32, u32)>, String) =
        match limits.filter(|l| !l.windows.is_empty()) {
            Some(l) => {
                let rows = l
                    .windows
                    .iter()
                    .map(|w| (w.label.clone(), w.percent.min(100), w.remaining_percent.min(100)))
                    .collect();
                let reset = l
                    .windows
                    .iter()
                    .find(|w| !w.resets.is_empty())
                    .map(|w| w.resets.clone())
                    .unwrap_or_default();
                (rows, reset)
            }
            None => {
                let (rows, reset) = parse_limits(&provider.limits);
                (
                    rows.into_iter()
                        .map(|(label, used)| (label, used, 100u32.saturating_sub(used)))
                        .collect(),
                    reset,
                )
            }
        };
    if !quota.is_empty() {
        let section = add(body, panel(R_WIDGET_VBOX, 6.0));
        for (label_text, used_percent, remaining_percent) in &quota {
            let row = add(section, panel(R_WIDGET_HBOX, 8.0));
            let name = add(row, label(label_text, 12.0, false));
            class(name, "meta");
            unsafe {
                Rlabel_set_wrap(name, 0);
                Rwidget_set_min_size(name, 196.0, -1.0);
                Rslot_set_valign(name, R_VALIGN_CENTER);
            }
            let bar = add(row, unsafe { Rwidget_create(R_WIDGET_PROGRESSBAR) });
            class(bar, usage_class(*used_percent));
            unsafe {
                Rwidget_set_size(bar, 180.0, 6.0);
                Rwidget_set_metric(bar, R_METRIC_CORNER_RADIUS, 999.0);
                Rprogress_bar_set_value(bar, *remaining_percent as f32 / 100.0);
                Rslot_set_valign(bar, R_VALIGN_CENTER);
            }
            let pct = add(row, label(&format!("{remaining_percent}% left"), 11.5, true));
            class(pct, usage_text_class(*used_percent));
            unsafe {
                Rlabel_set_wrap(pct, 0);
                Rslot_set_valign(pct, R_VALIGN_CENTER);
            }
        }
        if !resets.is_empty() {
            let note = add(section, label(&format!("resets {}", resets), 11.0, false));
            class(note, "muted");
        }
    }

    // Error / status messages.
    let mut message = provider.message.trim().to_owned();
    if message.is_empty() && provider.sign_in.phase == "failed" {
        message = provider.sign_in.message.trim().to_owned();
    }
    if message.is_empty() && provider.install.phase == "failed" {
        message = provider.install.message.trim().to_owned();
    }
    if !message.is_empty() {
        let callout = add(body, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(callout, "error-card");
        unsafe { Rborder_set_padding(callout, 10.0, 8.0, 10.0, 8.0) };
        outline_from_theme(callout, 1.0);
        let stack = add(callout, panel(R_WIDGET_VBOX, 6.0));
        let (explanation, command) = split_message(&message);
        let line = add(stack, panel(R_WIDGET_HBOX, 8.0));
        let glyph = icon(line, "triangle-alert", 14.0);
        unsafe {
            Rimage_set_tint_color(glyph, 0.97, 0.32, 0.29, 1.0);
            Rslot_set_valign(glyph, R_VALIGN_TOP);
        }
        let text = fill(line, label(&explanation, 12.5, false));
        unsafe {
            Rlabel_set_wrap(text, 1);
            Rslot_set_valign(text, R_VALIGN_TOP);
        }
        if let Some(command) = command {
            let code = add(stack, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(code, "code-surface");
            unsafe { Rborder_set_padding(code, 8.0, 6.0, 8.0, 6.0) };
            outline_from_theme(code, 1.0);
            let code_row = add(code, panel(R_WIDGET_HBOX, 8.0));
            let command_label = fill(code_row, label(&command, 12.0, false));
            let copy = add(
                code_row,
                button(
                    "Copy",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::CopyQuote(command.clone()),
                ),
            );
            class(copy, "btn-secondary btn-pill");
            unsafe {
                Rlabel_set_font(command_label, Rfont_get_monospace());
                Rlabel_set_wrap(command_label, 1);
                Rlabel_set_selectable(command_label, 1);
                Rslot_set_valign(command_label, R_VALIGN_CENTER);
                Rslot_set_valign(copy, R_VALIGN_CENTER);
            }
        }
    }
    if !provider.install.message.is_empty() && provider.install.busy {
        let progress = if provider.install.progress_label.is_empty() {
            provider.install.message.clone()
        } else {
            format!(
                "{} · {}",
                provider.install.message, provider.install.progress_label
            )
        };
        let note = add(body, label(&progress, 12.0, false));
        class(note, "meta");
    }
    let imported = &provider.imported;
    if imported.counted {
        // Counted first, then asked about in place.
        note(body, &removal_question(imported), "meta");
        let line = wrap_row(body);
        let ask = |text: &str, key: &str, event: Event| {
            let button = chip(line, text, actions, Action::core(event));
            super::widgets::name(button, &format!("{key}:{}", provider.instance_id));
            enabled(button, connected && !imported.busy);
            button
        };
        if imported.removable > 0 {
            let remove = ask(
                "Remove",
                "imported-remove",
                Event::RemoveImportedSessions {
                    instance_id: id(),
                    include_continued: false,
                },
            );
            add_class(remove, "danger");
        }
        if imported.continued > 0 {
            let remove = ask(
                "Remove all, continued too",
                "imported-remove-all",
                Event::RemoveImportedSessions {
                    instance_id: id(),
                    include_continued: true,
                },
            );
            add_class(remove, "danger");
        }
        ask(
            "Cancel",
            "imported-cancel",
            Event::DismissImportedSessions { instance_id: id() },
        );
    } else if !imported.notice.is_empty() {
        note(body, &imported.notice, "meta");
    }
    let mut facts = Vec::new();
    if provider.model_count > 0 {
        facts.push(count(provider.model_count as usize, "model"));
    }
    if !provider.install.installed_version.is_empty() {
        facts.push(format!(
            "Runtime {} installed by Domovoi",
            provider.install.installed_version
        ));
    }
    if !facts.is_empty() {
        note(body, &facts.join(" · "), "muted");
    }

    if connected && let Some(choice) = &provider.subscription_choice {
        subscription_choice(body, choice, actions);
    }

    // Single aligned action row.
    let action_row = wrap_row(body);
    if connected {
        if provider.sign_in.busy {
            let control = add(
                action_row,
                button(
                    "Cancel sign-in",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::CancelProviderSignIn { instance_id: id() }),
                ),
            );
            class(control, "btn-secondary");
        } else if provider.can_authenticate && !provider.sign_in_methods.is_empty() {
            // Signed in already, there is signing out instead.
            for method in provider
                .sign_in_methods
                .iter()
                .filter(|_| !provider.signed_in)
            {
                let control = add(
                    action_row,
                    button(
                        &format!("Sign in: {}", method.label),
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::StartProviderSignIn {
                            instance_id: id(),
                            method: method.value.clone(),
                        }),
                    ),
                );
                class(control, "btn-primary");
            }
        } else if provider.can_authenticate && !provider.signed_in {
            let control = add(
                action_row,
                button(
                    "Sign in",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::StartProviderSignIn {
                        instance_id: id(),
                        method: String::new(),
                    }),
                ),
            );
            class(control, "btn-primary");
        }
        if !provider.sign_in.url.is_empty() {
            let control = add(
                action_row,
                button(
                    "Open sign-in page",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::OpenUrl(provider.sign_in.url.clone()),
                ),
            );
            class(control, "btn-primary");
        }
        if !provider.sign_in.terminal_id.is_empty() {
            let control = add(
                action_row,
                button(
                    "Open terminal",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::OpenSignInTerminal(id()),
                ),
            );
            class(control, "btn-primary");
        }
        if !provider.sign_out.is_empty() {
            let control = add(
                action_row,
                button(
                    "Sign out…",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::Confirm {
                        title: format!("Sign {name} out?"),
                        detail: provider.sign_out.clone(),
                        event: Box::new(Event::SignOutProvider { instance_id: id() }),
                    },
                ),
            );
            class(control, "btn-danger");
        }
        if provider.install.busy {
            let control = add(
                action_row,
                button(
                    "Cancel install",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::CancelProviderInstall { instance_id: id() }),
                ),
            );
            class(control, "btn-secondary");
        } else if provider.can_install {
            let text = if provider.install.update_available {
                format!("Update runtime to {}", provider.install.offered_version)
            } else {
                "Install runtime".into()
            };
            let control = add(
                action_row,
                button(
                    &text,
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::InstallProvider { instance_id: id() }),
                ),
            );
            class(control, "btn-secondary");
        }
        if provider.config.editable {
            let control = add(
                action_row,
                button(
                    "Configure…",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::EditProvider(Some(id())),
                ),
            );
            class(control, "btn-secondary");
        }
        if provider.install.can_remove {
            let control = add(
                action_row,
                button(
                    "Remove runtime…",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::Confirm {
                        title: "Remove provider runtime?".into(),
                        detail: format!("Remove the managed runtime for {name} from this server?"),
                        event: Box::new(Event::RemoveProviderInstall { instance_id: id() }),
                    },
                ),
            );
            class(control, "btn-danger");
        }
        if provider.config.editable && !provider.config.built_in {
            let control = add(
                action_row,
                button(
                    "Remove account…",
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::Confirm {
                        title: "Remove provider account?".into(),
                        detail: format!("Remove {name} and its saved setup from this server?"),
                        event: Box::new(Event::RemoveProviderInstance { instance_id: id() }),
                    },
                ),
            );
            class(control, "btn-danger");
        }
        if provider.has_session_import {
            let control = add(
                action_row,
                button(
                    if provider.imports_sessions {
                        "Stop importing sessions"
                    } else {
                        "Import terminal sessions"
                    },
                    R_BUTTON_DEFAULT,
                    actions,
                    Action::core(Event::SetProviderSessionImport {
                        instance_id: id(),
                        enabled: !provider.imports_sessions,
                    }),
                ),
            );
            class(control, "btn-secondary");
            if !imported.counted {
                let control = add(
                    action_row,
                    button(
                        "Remove imported sessions…",
                        R_BUTTON_DEFAULT,
                        actions,
                        Action::core(Event::CountImportedSessions { instance_id: id() }),
                    ),
                );
                class(control, "btn-danger");
                super::widgets::name(control, &format!("imported-count:{}", provider.instance_id));
                enabled(control, !imported.busy);
            }
        }
    }
    let has_actions = unsafe { Rwidget_get_child_count(action_row) > 0 };
    visible(action_row, has_actions);
    if !has_actions {
        unsafe { Rwidget_destroy(action_row) };
    }
    if !connected || !provider.sign_in.takes_redirect {
        return None;
    }
    let row = add(body, panel(R_WIDGET_HBOX, 6.0));
    let field = fill(row, input("Paste redirect URL from browser", draft));
    let complete = add(
        row,
        button(
            "Complete sign-in",
            R_BUTTON_DEFAULT,
            actions,
            Action::CompleteProviderSignIn(id()),
        ),
    );
    class(complete, "btn-primary");
    Some(field)
}

fn removal_question(imported: &ImportedSessionsView) -> String {
    if imported.removable == 0 && imported.continued == 0 {
        return "There are no imported sessions to remove.".into();
    }
    let sessions = count(imported.removable as usize, "imported session");
    if imported.continued == 0 {
        return format!("Remove {sessions}? They can't be brought back.");
    }
    format!(
        "Remove {sessions}? {} more that you continued here can be kept. Removed sessions can't be brought back.",
        imported.continued
    )
}

/// Which accounts can take work now, and the pools a limited one hands over to.
fn failover(parent: Rid, settings: &SettingsView, connected: bool, actions: &Actions) {
    heading(parent, "Failover pools and availability");
    let column = card_column(parent, SPACE_SM);
    if settings.failover_instances.is_empty() {
        note(column, "No live availability data yet.", "muted");
    }
    for instance in &settings.failover_instances {
        let title = if instance.display_name.is_empty() {
            &instance.instance_id
        } else {
            &instance.display_name
        };
        note(column, title, "row-title");
        let mut detail = vec![
            instance.driver.clone(),
            if instance.available {
                "available".into()
            } else {
                "rate-limited".into()
            },
        ];
        if instance.active_jobs > 0 {
            detail.push(format!("{} active", instance.active_jobs));
        }
        if let Some(until) = instance
            .limited_until
            .as_deref()
            .filter(|at| !at.is_empty())
        {
            let until = super::schedule::local_time(until).unwrap_or_else(|| until.to_owned());
            detail.push(format!("until {until}"));
        }
        if let Some(error) = instance
            .last_error
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            detail.push(error.to_owned());
        }
        note(column, &detail.join(" · "), "muted");
    }
    if settings.failover_pools.is_empty() && !settings.providers.is_empty() {
        let create = chip(
            row(column, 0.0),
            "Create default failover pool",
            actions,
            save_pool(&FailoverPoolView {
                id: "default".into(),
                name: "Default Pool".into(),
                instance_ids: settings
                    .providers
                    .iter()
                    .map(|provider| provider.instance_id.clone())
                    .collect(),
                same_driver_first: true,
                allow_cross_provider: true,
            }),
        );
        name(create, "failover-create");
        enabled(create, connected);
    }
    for pool in &settings.failover_pools {
        let line = row(column, 8.0);
        wide(
            line,
            &format!("{} ({})", pool.name, pool.id),
            12.5,
            "row-title",
        );
        if pool.instance_ids.len() > 1 {
            let mut rotated = pool.clone();
            rotated.instance_ids.rotate_left(1);
            let rotate = chip(line, "Rotate", actions, save_pool(&rotated));
            name(rotate, &format!("failover-rotate:{}", pool.id));
            enabled(rotate, connected);
        }
        note(column, &pool.instance_ids.join(" → "), "muted");
        let mut same = pool.clone();
        same.same_driver_first = !pool.same_driver_first;
        let mut cross = pool.clone();
        cross.allow_cross_provider = !pool.allow_cross_provider;
        for (text, on, changed) in [
            ("Same driver first", pool.same_driver_first, same),
            (
                "Allow cross-provider failover",
                pool.allow_cross_provider,
                cross,
            ),
        ] {
            let toggle = add(column, checkbox(text, actions, save_pool(&changed)));
            unsafe { Rcheckbox_set_checked(toggle, on.into()) };
            enabled(toggle, connected);
        }
    }
}

fn save_pool(pool: &FailoverPoolView) -> Action {
    Action::core(Event::SaveFailoverPool {
        pool_id: pool.id.clone(),
        name: pool.name.clone(),
        instance_ids: pool.instance_ids.clone(),
        same_driver_first: pool.same_driver_first,
        allow_cross_provider: pool.allow_cross_provider,
    })
}

const CLAUDE: &str = "claudeAgent";

struct Editor {
    base: ProviderInstanceEdit,
    methods: Vec<ChoiceView>,
    method: Rid,
    name: Rid,
    key: Rid,
    project: Rid,
    location: Rid,
    binary: Rid,
    /// A Claude account's folder.
    folder: Rid,
    enabled: Rid,
    has_key: bool,
}

impl Editor {
    /// `driver` is what a new instance runs.
    fn new(parent: Rid, provider: Option<&ProviderView>, driver: &str, actions: &Actions) -> Self {
        let form = add(parent, panel(R_WIDGET_VBOX, 9.0));
        let (base, methods, has_key, built_in) = match provider {
            Some(provider) => {
                let config = &provider.config;
                (
                    ProviderInstanceEdit {
                        instance_id: provider.instance_id.clone(),
                        driver: provider.driver.clone(),
                        display_name: config.display_name.clone(),
                        enabled: provider.enabled,
                        auth_method: config.auth_method.clone(),
                        gcp_project: config.gcp_project.clone(),
                        gcp_location: config.gcp_location.clone(),
                        binary_path: config.binary_path.clone(),
                        config_dir: config.config_dir.clone(),
                        ..Default::default()
                    },
                    config.auth_methods.clone(),
                    config.has_api_key,
                    config.built_in,
                )
            }
            None if driver == CLAUDE => (
                ProviderInstanceEdit {
                    driver: CLAUDE.into(),
                    enabled: true,
                    ..Default::default()
                },
                vec![],
                false,
                false,
            ),
            None => (
                ProviderInstanceEdit {
                    driver: "antigravity".into(),
                    enabled: true,
                    auth_method: "gemini-api-key".into(),
                    ..Default::default()
                },
                vec![
                    ChoiceView {
                        value: "gemini-api-key".into(),
                        label: "Gemini API key".into(),
                    },
                    ChoiceView {
                        value: "agent-platform".into(),
                        label: "Agent Platform (Vertex AI)".into(),
                    },
                ],
                false,
                false,
            ),
        };
        add(
            form,
            label(
                if provider.is_some() {
                    "Configure provider"
                } else if driver == CLAUDE {
                    "New Claude account"
                } else {
                    "New Antigravity account"
                },
                20.0,
                true,
            ),
        );
        let name = add(form, input("Display name", &base.display_name));
        visible(name, !built_in);
        let method = add(form, unsafe { Rwidget_create(R_WIDGET_COMBO_BOX) });
        let selected = methods
            .iter()
            .position(|choice| choice.value == base.auth_method);
        combo_items(
            method,
            methods.iter().map(|choice| &choice.label),
            selected.or(Some(0)),
        );
        visible(method, methods.len() > 1);
        unsafe { Rwidget_set_accessible_name(method, c"Sign-in method".as_ptr()) };
        on_combo(method, actions, |_| Action::ProviderMethodChanged);
        let key = add(
            form,
            input(
                if has_key {
                    "API key (saved)"
                } else {
                    "API key"
                },
                "",
            ),
        );
        unsafe { Rtext_input_set_password(key, 1) };
        let project = add(form, input("Google Cloud project ID", &base.gcp_project));
        let location = add(form, input("Google Cloud location", &base.gcp_location));
        let binary = add(
            form,
            input("Runtime path (automatic if blank)", &base.binary_path),
        );
        let folder = add(
            form,
            input(
                "Account folder on the server (automatic if blank)",
                &base.config_dir,
            ),
        );
        let claude = base.driver == CLAUDE;
        visible(folder, claude);
        visible(binary, !claude);
        let enabled = add(
            form,
            checkbox("Enabled", actions, Action::ProviderMethodChanged),
        );
        unsafe { Rcheckbox_set_checked(enabled, base.enabled.into()) };
        let controls = add(form, panel(R_WIDGET_HBOX, 8.0));
        let cancel = add(
            controls,
            button(
                "Cancel",
                R_BUTTON_DEFAULT,
                actions,
                Action::CancelProviderEditor,
            ),
        );
        class(cancel, "btn-secondary");
        let save = add(
            controls,
            button(
                if provider.is_some() {
                    "Save provider"
                } else {
                    "Add provider"
                },
                R_BUTTON_DEFAULT,
                actions,
                Action::SaveProvider,
            ),
        );
        class(save, "btn-primary");
        let editor = Self {
            base,
            methods,
            method,
            name,
            key,
            project,
            location,
            binary,
            folder,
            enabled,
            has_key,
        };
        editor.update();
        editor
    }

    fn auth_method(&self) -> &str {
        let index = unsafe { Rcombo_box_get_selected(self.method) };
        usize::try_from(index)
            .ok()
            .and_then(|index| self.methods.get(index))
            .map_or(self.base.auth_method.as_str(), |choice| &choice.value)
    }

    fn update(&self) {
        let method = self.auth_method();
        visible(
            self.key,
            matches!(method, "gemini-api-key" | "agent-platform"),
        );
        let project = matches!(method, "oauth-business" | "agent-platform");
        visible(self.project, project);
        visible(self.location, project);
    }

    fn value(&self) -> Result<ProviderInstanceEdit, &'static str> {
        let mut edit = self.base.clone();
        edit.auth_method = self.auth_method().to_owned();
        edit.display_name = input_text(self.name).trim().to_owned();
        edit.enabled = unsafe { Rcheckbox_is_checked(self.enabled) != 0 };
        edit.binary_path = input_text(self.binary).trim().to_owned();
        edit.config_dir = input_text(self.folder).trim().to_owned();
        if matches!(
            edit.auth_method.as_str(),
            "gemini-api-key" | "agent-platform"
        ) {
            edit.api_key = input_text(self.key).trim().to_owned();
        }
        if edit.auth_method == "gemini-api-key" && !self.has_key && edit.api_key.is_empty() {
            return Err("Enter a Gemini API key.");
        }
        if matches!(
            edit.auth_method.as_str(),
            "oauth-business" | "agent-platform"
        ) {
            edit.gcp_project = input_text(self.project).trim().to_owned();
            edit.gcp_location = input_text(self.location).trim().to_owned();
        }
        if edit.auth_method == "oauth-business"
            && (edit.gcp_project.is_empty() || edit.gcp_location.is_empty())
        {
            return Err("Enter both the GCP project and location for Gemini Enterprise.");
        }
        if edit.auth_method == "agent-platform"
            && !self.has_key
            && edit.api_key.is_empty()
            && (edit.gcp_project.is_empty() || edit.gcp_location.is_empty())
        {
            return Err("Enter an API key or both the GCP project and location.");
        }
        Ok(edit)
    }
}
