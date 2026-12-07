//! Floating thread composer: multi-line text editor, @mentions, /commands,
//! $skills, attachments, model/effort/permissions/traits popovers, draft stash,
//! and Send / Steer / Stop / Force Stop actions.

use domovoi_core::Event;
use iced::widget::{Column, button, column, container, row, text, text_editor};
use iced::{Alignment, Background, Border, Element, Length, Padding, Theme};

use crate::app::{App, ComposerPopover, Message};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::theme::{alpha, colors};
use crate::ui::tokens::*;
use crate::ui::widgets as w;

/// Widget id of the composer card (layout tests read its bounds).
pub const CARD_ID: &str = "composer-card";

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

/// Rows shown in the mention / command lists (and cycled by Up/Down).
pub const LIST_LIMIT: usize = 12;

/// What the composer's keys do beyond editing, decided from the state at render.
struct KeyContext {
    /// `@file` suggestions are open (the core tracks the highlight).
    mention: Option<String>,
    /// A `/command` or `$skill` list is open (the shell tracks the highlight).
    commands: bool,
    /// Up on the first line / Down on the last recalls earlier messages.
    recall: bool,
    first_line: bool,
    last_line: bool,
    toggles_plan: bool,
}

fn composer_key(cx: &KeyContext, kp: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, key::Named};
    use text_editor::Binding;
    if !matches!(kp.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    let m = kp.modifiers;
    let plain = !m.shift() && !m.alt() && !m.control() && !m.logo();
    let list_open = cx.mention.is_some() || cx.commands;
    let custom = |msg: Message| Some(Binding::Custom(msg));
    match kp.key.as_ref() {
        Key::Named(Named::Enter) if plain => return custom(Message::ComposerEnter),
        Key::Named(Named::Tab) if plain && list_open => return custom(Message::ComposerEnter),
        Key::Named(Named::Tab) if m.shift() && !list_open && cx.toggles_plan => return custom(Message::Shortcut("toggle-plan")),
        Key::Named(dir @ (Named::ArrowUp | Named::ArrowDown)) if plain => {
            let delta = if dir == Named::ArrowUp { -1 } else { 1 };
            if cx.mention.is_some() {
                return custom(core(Event::MoveMention { delta }));
            }
            if cx.commands {
                return custom(Message::MoveCommand(delta));
            }
            if cx.recall && ((delta < 0 && cx.first_line) || (delta > 0 && cx.last_line)) {
                return custom(Message::RecallPrompt(delta));
            }
        }
        _ => {}
    }
    Binding::from_key_press(kp)
}

/// The popover over the bottom of the area above the composer (mentions,
/// skills, slash commands, or an option picker), laid out as an overlay so
/// opening it does not shift the transcript. `None` when nothing is open.
pub fn popover(app: &App) -> Option<Element<'_, Message>> {
    let comp = &app.vm.composer;
    let pop = if let Some(m) = comp.mention.as_ref().filter(|m| !m.suggestions.is_empty()) {
        mentions_popover(m)
    } else if !comp.skills.is_empty() {
        commands_popover(&comp.skills, "$", app.command_highlight, |name| core(Event::PickSkill { name }))
    } else if !comp.slash_commands.is_empty() {
        commands_popover(&comp.slash_commands, "/", app.command_highlight, |name| core(Event::PickSlashCommand { name }))
    } else {
        option_popover(app, app.composer_popover?)
    };
    let col = Column::new().push(pop).padding(Padding { top: 0.0, bottom: XS, left: CONTENT_GUTTER, right: CONTENT_GUTTER }).max_width(TRANSCRIPT_MAX_WIDTH).width(Length::Fill);
    Some(container(col).center_x(Length::Fill).align_bottom(Length::Fill).into())
}

/// `content` with the composer popover, when one is open, over its bottom edge.
pub fn with_popover<'a>(app: &'a App, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    match popover(app) {
        Some(p) => iced::widget::stack![content.into(), p].height(Length::Fill).into(),
        None => content.into(),
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let comp = &app.vm.composer;
    let planning = comp.interaction_mode == "plan";

    // Gutter inside the max width, matching the transcript's edges.
    let mut stack_col = Column::new().spacing(S).padding([0.0, CONTENT_GUTTER]).max_width(TRANSCRIPT_MAX_WIDTH).width(Length::Fill);

    // Main composer card
    let mut panel_col = Column::new().spacing(S);

    // Attachments strip
    if !comp.attachments.is_empty() {
        let mut att_row = row![].spacing(XS).align_y(Alignment::Center);
        for att in &comp.attachments {
            att_row = att_row.push(
                container(
                    row![
                        w::themed_icon(if att.uploading { Icon::Loader } else { Icon::Image }, ICON_XS, |c| c.accent),
                        text(&att.name).size(TEXT_SMALL),
                        w::faint(if att.uploading { "Uploading…" } else { att.size_label.as_str() }, TEXT_CAPTION),
                        button(w::themed_icon(Icon::X, ICON_XS, |c| c.muted))
                            .padding(2.0)
                            .style(w::ghost_style)
                            .on_press(core(Event::RemoveAttachment { id: att.id.clone() })),
                    ]
                    .spacing(XS)
                    .align_y(Alignment::Center),
                )
                .padding(CHIP_PAD)
                .style(w::inset_surface),
            );
        }
        panel_col = panel_col.push(att_row);
    }

    // Blocked / offline / hint banners
    if !comp.blocked_reason.is_empty() {
        panel_col = panel_col.push(
            container(
                row![
                    w::themed_icon(Icon::TriangleAlert, ICON_SMALL, |c| c.warning),
                    w::colored(&comp.blocked_reason, TEXT_SMALL, |c| c.warning),
                ]
                .spacing(XS)
                .align_y(Alignment::Center),
            )
            .padding([XS, S])
            .width(Length::Fill)
            .style(w::banner_style(|c| c.warning)),
        );
    }

    // Multi-line text editor
    let placeholder = if comp.placeholder.is_empty() {
        "Message the agent… (Enter to send, Shift+Enter for newline)"
    } else {
        comp.placeholder.as_str()
    };
    let cursor = app.draft.cursor();
    let key_cx = KeyContext {
        mention: comp.mention.as_ref().filter(|m| !m.suggestions.is_empty()).map(|m| m.query.clone()),
        commands: !comp.skills.is_empty() || !comp.slash_commands.is_empty(),
        recall: app.vm.thread.is_some() && cursor.selection.is_none(),
        first_line: cursor.position.line == 0,
        last_line: cursor.position.line + 1 >= app.draft.line_count(),
        toggles_plan: comp.shows_interaction_mode || planning,
    };
    let editor = text_editor(&app.draft)
        .placeholder(placeholder)
        .on_action(Message::DraftAction)
        .key_binding(move |kp| composer_key(&key_cx, kp))
        .size(app.prefs.text_size)
        .padding([XS, XS])
        .min_height(56.0)
        .max_height(200.0)
        // The composer card is the frame: the field itself draws none.
        .style(|t: &Theme, status| iced::widget::text_editor::Style {
            background: Background::Color(iced::Color::TRANSPARENT),
            border: Border::default(),
            ..w::editor_style(t, status)
        });
    panel_col = panel_col.push(editor);

    if let Some(err) = &app.attachment_error {
        panel_col = panel_col.push(
            row![
                w::colored(err.clone(), TEXT_SMALL, |c| c.danger).width(Length::Fill),
                w::small_button("Dismiss", w::ghost_style, Some(Message::ClearAttachmentError)),
            ]
            .spacing(S)
            .align_y(Alignment::Center),
        );
    }

    // Bottom controls bar
    let model_label = comp
        .selected_model
        .as_ref()
        .map(|m| m.label.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Choose model");
    let policy = &comp.upload_policy;
    let attach_tip = format!(
        "Attach image (scaled to {} px, JPEG {}%, up to {} MB)",
        policy.max_edge,
        policy.jpeg_quality,
        policy.max_bytes / (1024 * 1024)
    );
    let mut controls = row![
        w::icon_button(Icon::Paperclip, &attach_tip, Some(Message::PickAttachment)),
        button(
            row![
                w::themed_icon(Icon::Cpu, ICON_SMALL, |c| c.accent),
                text(model_label).size(TEXT_SMALL).font(fonts::medium()),
                w::themed_icon(Icon::ChevronDown, ICON_XS, |c| c.muted),
            ]
            .spacing(XS)
            .align_y(Alignment::Center)
        )
        .padding(CHIP_PAD)
        .style(w::chip_style(app.composer_popover == Some(ComposerPopover::Model)))
        .on_press(Message::ComposerPopover(Some(ComposerPopover::Model))),
    ]
    .spacing(TIGHT)
    .align_y(Alignment::Center);

    if !comp.efforts.is_empty() {
        let eff_label = comp
            .selected_effort
            .as_deref()
            .and_then(|v| comp.efforts.iter().find(|e| e.value == v))
            .map(|e| e.label.as_str())
            .unwrap_or(&comp.effort_label);
        controls = controls.push(
            button(text(eff_label).size(TEXT_SMALL).font(fonts::medium()))
                .padding(CHIP_PAD)
                .style(w::chip_style(app.composer_popover == Some(ComposerPopover::Effort)))
                .on_press(Message::ComposerPopover(Some(ComposerPopover::Effort))),
        );
    }

    if comp.shows_interaction_mode {
        controls = controls.push(
            button(
                row![
                    w::themed_icon(Icon::ClipboardList, ICON_XS, move |c| if planning { c.violet } else { c.muted }),
                    text("Plan").size(TEXT_SMALL).font(fonts::medium()),
                ]
                .spacing(XS)
                .align_y(Alignment::Center),
            )
            .padding(CHIP_PAD)
            .style(w::chip_style(planning))
            .on_press(core(Event::SetInteractionMode {
                mode: if planning { "default" } else { "plan" }.into(),
            })),
        );
    }

    if !comp.runtime_modes.is_empty() {
        let perm_label = comp
            .runtime_modes
            .iter()
            .find(|m| m.value == comp.runtime_mode)
            .map(|m| m.label.as_str())
            .unwrap_or(&comp.runtime_mode);
        let is_full = comp.runtime_mode == "full-access";
        controls = controls.push(
            button(
                row![
                    w::themed_icon(Icon::Shield, ICON_XS, move |c| if is_full { c.danger } else { c.muted }),
                    text(perm_label).size(TEXT_SMALL).font(fonts::medium()),
                ]
                .spacing(XS)
                .align_y(Alignment::Center),
            )
            .padding(CHIP_PAD)
            .style(w::chip_style(app.composer_popover == Some(ComposerPopover::Permissions)))
            .on_press(Message::ComposerPopover(Some(ComposerPopover::Permissions))),
        );
    }

    if !comp.limits_chip.is_empty() {
        controls = controls.push(
            button(w::colored(&comp.limits_chip, TEXT_CAPTION, |c| c.warning))
                .padding(CHIP_PAD)
                .style(w::chip_style(app.composer_popover == Some(ComposerPopover::Limits)))
                .on_press(Message::ComposerPopover(Some(ComposerPopover::Limits))),
        );
    }

    // The chips wrap onto a second line in a narrow column; the send and
    // stop actions stay on the trailing edge.
    let chips = controls;
    let mut controls = row![].spacing(XS).align_y(Alignment::Center);

    if !app.draft.text().trim().is_empty() {
        controls = controls.push(w::icon_button(Icon::Archive, "Stash draft", Some(core(Event::StashDraft))));
    }
    if !comp.stash.is_empty() {
        controls = controls.push(
            button(w::muted(format!("Stash ({})", comp.stash.len()), TEXT_CAPTION))
                .padding(CHIP_PAD)
                .style(w::chip_style(app.composer_popover == Some(ComposerPopover::Stash)))
                .on_press(Message::ComposerPopover(Some(ComposerPopover::Stash))),
        );
    }

    if comp.can_steer && !app.draft.text().trim().is_empty() {
        controls = controls.push(w::small_button("Steer", w::secondary_style, Some(core(Event::Steer))));
    }
    if comp.can_force_stop {
        controls = controls.push(w::small_button("Force Stop", w::danger_style, Some(core(Event::ForceStop))));
    }
    if comp.can_stop {
        controls = controls.push(w::icon_label_button(Icon::Square, "Stop", w::Kind::Danger, Some(core(Event::Interrupt))));
    }
    if comp.can_send || !comp.can_stop {
        let send_label = if comp.sending {
            "Sending…"
        } else if comp.queues_offline || comp.can_stop {
            "Queue"
        } else if comp.issue_chip.is_some() {
            "Start thread"
        } else {
            "Send"
        };
        controls = controls.push(w::icon_label_button(
            Icon::Send,
            send_label,
            w::Kind::Primary,
            comp.can_send.then(|| core(Event::Send)),
        ));
    }

    panel_col = panel_col.push(row![chips.width(Length::Fill).wrap().vertical_spacing(XS), controls].spacing(S).align_y(Alignment::End));

    if !comp.send_hint.is_empty() {
        panel_col = panel_col.push(w::faint(&comp.send_hint, TEXT_CAPTION));
    }

    let card = container(panel_col)
        .id(CARD_ID)
        .padding(M)
        .width(Length::Fill)
        .style(move |t: &Theme| {
            let c = colors(t);
            container::Style {
                background: Some(Background::Color(c.raised)),
                text_color: Some(c.text),
                border: Border {
                    radius: RADIUS_BUBBLE.into(),
                    width: if planning { 1.5 } else { 1.0 },
                    color: if planning { alpha(c.violet, 0.7) } else { c.border },
                },
                ..Default::default()
            }
        });

    stack_col = stack_col.push(card);

    container(stack_col)
        .center_x(Length::Fill)
        .padding(Padding { top: XS, bottom: L, left: 0.0, right: 0.0 })
        .into()
}

fn mentions_popover(m: &domovoi_core::view::MentionView) -> Element<'_, Message> {
    let mut col = Column::new().spacing(XXS);
    for (idx, entry) in m.suggestions.iter().take(LIST_LIMIT).enumerate() {
        let selected = idx == m.highlighted as usize;
        col = col.push(
            w::list_row(
                row![
                    w::themed_icon(if entry.directory { Icon::Folder } else { Icon::FileText }, ICON_SMALL, |c| c.muted),
                    text(&entry.name).size(TEXT_UI).font(fonts::medium()),
                    w::faint(&entry.path, TEXT_SMALL).width(Length::Fill),
                ]
                .spacing(S)
                .align_y(Alignment::Center),
                selected,
                false,
            )
            .on_press(core(Event::PickMention { path: entry.path.clone() })),
        );
    }
    container(w::scroll(col).height(Length::Shrink)).max_height(240.0).padding(XS).width(Length::Fill).style(w::popover_style).into()
}

fn commands_popover<'a>(
    items: &'a [domovoi_core::view::SlashCommandView],
    sigil: &'static str,
    highlighted: usize,
    pick: impl Fn(String) -> Message + Copy + 'a,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(XXS);
    for (idx, item) in items.iter().take(LIST_LIMIT).enumerate() {
        let mut line = row![text(format!("{sigil}{}", item.name)).size(TEXT_UI).font(fonts::MONO_BOLD)]
            .spacing(S)
            .align_y(Alignment::Center);
        if !item.hint.is_empty() {
            line = line.push(w::faint(&item.hint, TEXT_SMALL));
        }
        line = line.push(w::muted(&item.description, TEXT_SMALL).width(Length::Fill));
        col = col.push(
            w::list_row(line, idx == highlighted, false)
                .on_press(pick(item.name.clone())),
        );
    }
    container(w::scroll(col).height(Length::Shrink)).max_height(240.0).padding(XS).width(Length::Fill).style(w::popover_style).into()
}

fn option_popover(app: &App, pop: ComposerPopover) -> Element<'_, Message> {
    let comp = &app.vm.composer;
    let body: Element<'_, Message> = match pop {
        ComposerPopover::Model => {
            let mut col = Column::new().spacing(XS);
            col = col.push(
                row![
                    w::input("Search models…", &comp.model_query)
                        .on_input(|q| core(Event::SetModelQuery { query: q }))
                        .width(Length::Fill),
                    w::small_button(
                        if comp.show_hidden_models { "Hide hidden" } else { "Show hidden" },
                        w::ghost_style,
                        Some(core(Event::SetShowHiddenModels { show: !comp.show_hidden_models })),
                    ),
                    w::icon_button(Icon::X, "Close", Some(Message::ComposerPopover(None))),
                ]
                .spacing(XS)
                .align_y(Alignment::Center),
            );
            let mut list = Column::new().spacing(XXS);
            if !comp.favorite_models.is_empty() {
                list = list.push(w::section("Favorites"));
                for m in &comp.favorite_models {
                    list = list.push(model_row(m));
                }
            }
            for grp in &comp.model_groups {
                list = list.push(w::section(&grp.provider));
                if !grp.message.is_empty() {
                    list = list.push(container(w::faint(&grp.message, TEXT_SMALL)).padding([XXS, S]));
                }
                for m in &grp.models {
                    list = list.push(model_row(m));
                }
            }
            col = col.push(w::scroll(list).height(Length::Fixed(300.0)));
            // Model traits (fast mode, context window, etc.)
            if !comp.traits.is_empty() {
                col = col.push(w::divider());
                for tr in &comp.traits {
                    let mut tr_row = row![
                        column![text(&tr.label).size(TEXT_SMALL).font(fonts::medium()), w::faint(&tr.description, TEXT_CAPTION)]
                            .width(Length::Fill),
                    ]
                    .spacing(S)
                    .align_y(Alignment::Center);
                    if tr.kind == "switch" {
                        tr_row = tr_row.push(w::small_button(
                            if tr.on { "On" } else { "Off" },
                            if tr.on { w::primary_style } else { w::secondary_style },
                            Some(core(Event::SetModelOption {
                                id: tr.id.clone(),
                                value: if tr.on { "false" } else { "true" }.into(),
                            })),
                        ));
                    } else {
                        for ch in &tr.choices {
                            let active = ch.value == tr.value;
                            tr_row = tr_row.push(w::small_button(
                                &ch.label,
                                if active { w::primary_style } else { w::secondary_style },
                                Some(core(Event::SetModelOption { id: tr.id.clone(), value: ch.value.clone() })),
                            ));
                        }
                    }
                    col = col.push(tr_row);
                }
            }
            col.into()
        }
        ComposerPopover::Effort => {
            let mut col = Column::new().spacing(XS).push(w::heading(&comp.effort_label));
            for e in &comp.efforts {
                let selected = comp.selected_effort.as_deref() == Some(e.value.as_str());
                col = col.push(
                    w::list_row(text(&e.label).size(TEXT_UI), selected, false)
                        .on_press(core(Event::SelectEffort { value: e.value.clone() })),
                );
            }
            col.into()
        }
        ComposerPopover::Permissions => {
            let mut col = Column::new().spacing(XS).push(w::heading("Permissions"));
            for mode in &comp.runtime_modes {
                let selected = comp.runtime_mode == mode.value;
                col = col.push(
                    w::list_row(text(&mode.label).size(TEXT_UI), selected, false)
                        .on_press(Message::SetPermissionsRequested(mode.value.clone())),
                );
            }
            col.into()
        }
        ComposerPopover::Stash => {
            let mut col = Column::new().spacing(XS).push(w::heading("Stashed drafts"));
            for (idx, line) in comp.stash.iter().enumerate() {
                col = col.push(
                    row![
                        w::list_row(text(line).size(TEXT_SMALL), false, false)
                            .on_press(core(Event::RestoreStash { index: idx as u32 })),
                        w::icon_button(Icon::Trash2, "Drop stash", Some(core(Event::DropStash { index: idx as u32 }))),
                    ]
                    .spacing(XS)
                    .align_y(Alignment::Center),
                );
            }
            col.into()
        }
        ComposerPopover::Limits => {
            let mut col = Column::new().spacing(XS).push(w::heading("Provider limits"));
            for w_lim in &comp.limits {
                let mut line = row![
                    text(&w_lim.label).size(TEXT_SMALL).font(fonts::medium()).width(Length::Fill),
                    w::colored(format!("{}%", w_lim.percent), TEXT_SMALL, if w_lim.high { |c| c.warning } else { |c| c.muted }),
                ]
                .spacing(S)
                .align_y(Alignment::Center);
                if !w_lim.resets.is_empty() {
                    line = line.push(w::faint(format!("· {}", w_lim.resets), TEXT_CAPTION));
                }
                col = col.push(line);
            }
            col.into()
        }
    };
    container(body).padding(L).width(Length::Fill).style(w::popover_style).into()
}

fn model_row(m: &domovoi_core::view::ModelRowView) -> Element<'_, Message> {
    let fav = m.favorite;
    let hidden = m.hidden;
    let mut info = Column::new()
        .spacing(XXS)
        .width(Length::Fill)
        .push(text(&m.name).size(TEXT_UI).font(if m.chosen { fonts::semibold() } else { fonts::ui() }));
    if !m.detail.is_empty() {
        info = info.push(w::faint(&m.detail, TEXT_CAPTION));
    }
    row![
        w::list_row(info, m.chosen, !m.detail.is_empty())
            .on_press(core(Event::SelectModel {
                instance_id: m.option.instance_id.clone(),
                model: m.option.model.clone(),
            })),
        w::icon_button_tinted(
            Icon::Star,
            if fav { "Unfavorite" } else { "Favorite" },
            Some(core(Event::SetModelFavorite {
                instance_id: m.option.instance_id.clone(),
                model: m.option.model.clone(),
                favorite: !fav,
            })),
            fav,
        ),
        w::icon_button(
            if hidden { Icon::Eye } else { Icon::EyeOff },
            if hidden { "Show model" } else { "Hide model" },
            Some(core(Event::SetModelHidden {
                instance_id: m.option.instance_id.clone(),
                model: m.option.model.clone(),
                hidden: !hidden,
            })),
        ),
    ]
    .spacing(XXS)
    .align_y(Alignment::Center)
    .into()
}
