//! Left sidebar: unified 2-row header (inline search + split New Thread / Add menu,
//! Status/Project grouping + unread & attention filters), zero footer, ellipsized
//! uniform-height thread rows with compact source marks and hover quick-actions,
//! and a tight Project grouping with a pinned collapsible Needs You section.

use domovoi_core::Event;
use domovoi_core::view::{ProjectIconView, SidebarProjectView, SidebarSectionView, SidebarView, ThreadRowView};
use iced::widget::{Column, Space, button, column, container, mouse_area, row, stack, text};
use iced::{Alignment, Background, Border, Element, Length, Padding, Theme, mouse};

use crate::app::{App, Message, Overlay, now_ms};
use crate::ui::fonts;
use crate::ui::icons::Icon;
use crate::ui::theme::colors;
use crate::ui::tokens::*;
use crate::ui::widgets as w;

/// Stable widget IDs for sidebar controls (used by layout/interaction tests).
pub const NEW_THREAD_ID: &str = "sidebar-new-thread";
pub const ADD_MENU_ID: &str = "sidebar-add-menu";

const ROW_TITLE_H: f32 = 18.0;
const ROW_SUB_H: f32 = 16.0;

fn core(e: Event) -> Message {
    Message::Core(Box::new(e))
}

pub fn view(app: &App) -> Element<'_, Message> {
    let sb = &app.vm.sidebar;
    let by_status = sb.grouping != "project";
    let narrow = app.pane_widths().0.unwrap_or(app.prefs.sidebar_width) < 230.0;

    // Row 1: Inline search + split [+ | ▾] creation/workspace menu.
    let mut search_box = row![
        w::input_compact("Search threads…", &app.search_input)
            .on_input(Message::SearchChanged)
            .width(Length::Fill),
    ]
    .spacing(XXS)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if !app.search_input.is_empty() {
        search_box = search_box.push(w::icon_button_compact(
            Icon::X,
            "Clear search",
            Some(Message::SearchChanged(String::new())),
        ));
    }

    let new_btn = w::with_tooltip(
        container(
            button(container(w::themed_icon(Icon::Plus, ICON_SMALL, |c| c.accent)).center_y(Length::Fill))
                .height(CONTROL_H - 2.0)
                .padding([0.0, S])
                .style(w::ghost_style)
                .on_press(core(Event::NewThread { project_id: None })),
        )
        .id(NEW_THREAD_ID),
        &format!("New thread ({})", w::shortcut_label("Mod+N")),
    );
    let split_sep = container(Space::new().width(1.0).height(CONTROL_H - 10.0)).style(|t: &Theme| container::Style {
        background: Some(Background::Color(colors(t).border)),
        ..Default::default()
    });
    let add_menu_btn = w::with_tooltip(
        container(
            button(container(w::themed_icon(Icon::ChevronDown, ICON_XS, |c| c.muted)).center_y(Length::Fill))
                .height(CONTROL_H - 2.0)
                .padding([0.0, TIGHT])
                .style(w::ghost_style)
                .on_press(Message::Overlay(Some(Overlay::SidebarAddMenu))),
        )
        .id(ADD_MENU_ID),
        "Add project, import, or scratch…",
    );
    let split_new = container(row![new_btn, split_sep, add_menu_btn].align_y(Alignment::Center))
        .height(CONTROL_H)
        .style(|t: &Theme| {
            let c = colors(t);
            container::Style {
                background: Some(Background::Color(c.raised)),
                border: Border { radius: RADIUS_MEDIUM.into(), width: 1.0, color: c.border },
                ..Default::default()
            }
        });

    let top_row = row![search_box, split_new].spacing(TIGHT).align_y(Alignment::Center);

    // Row 2: Grouping toggle (Status | Project) + Unread filter + Attention jump.
    let mut filter_bar = row![
        w::segmented(
            &[
                (true, Some(Icon::Inbox), if narrow { "" } else { "Status" }),
                (false, Some(Icon::Folder), if narrow { "" } else { "Project" }),
            ],
            by_status,
            |status| core(Event::SetSidebarGrouping { grouping: if status { "status" } else { "project" }.into() }),
        ),
        Space::new().width(Length::Fill),
        w::icon_button_tinted(
            Icon::Bell,
            if sb.unread_only { "Showing unread only" } else { "Filter unread & waiting" },
            Some(core(Event::SetUnreadOnly { on: !sb.unread_only })),
            sb.unread_only,
        ),
    ]
    .spacing(XS)
    .align_y(Alignment::Center);
    if sb.threads_needing_attention > 0 {
        let n = sb.threads_needing_attention;
        filter_bar = filter_bar.push(w::with_tooltip(
            button(w::icon_capsule(Icon::Bell, n.to_string(), |c| c.warning))
                .padding(0)
                .style(w::ghost_style)
                .on_press_maybe(next_needing_you(sb)),
            &format!("{n} {} you — go to the next one", if n == 1 { "thread needs" } else { "threads need" }),
        ));
    }

    let header = container(column![top_row, filter_bar].spacing(TIGHT)).padding([S, S]);

    // Reserve a slightly wider right margin so the overlay/always scrollbar never crowds timestamps.
    let mut list = Column::new()
        .spacing(SECTION_GAP)
        .padding(Padding { top: TIGHT, bottom: S, left: S, right: S + XS });

    if !sb.search_query.is_empty() && !sb.search_results.is_empty() {
        let mut group = Column::new()
            .spacing(XXS)
            .push(group_header(Icon::Search, |c| c.accent, "Message matches", Some(sb.search_results.len()), None));
        for hit in &sb.search_results {
            let selected = sb.selected_thread_id.as_deref() == Some(hit.thread_id.as_str());
            group = group.push(
                button(
                    column![
                        w::ellipsized(&hit.title, TEXT_UI).font(fonts::medium()),
                        w::muted(&hit.snippet, TEXT_SMALL),
                        w::ellipsized(&hit.project_title, TEXT_CAPTION).faint(),
                    ]
                    .spacing(XXS)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding(SIDEBAR_ROW_PAD)
                .style(w::row_style(selected))
                .on_press(core(Event::SelectThread { thread_id: hit.thread_id.clone() })),
            );
        }
        list = list.push(group);
    }

    let mut listed_any = !sb.search_results.is_empty();
    if app.all_terminal_servers {
        listed_any = true;
        let dismiss = w::small_button("This Server", w::ghost_style, Some(Message::ToggleAllTerminalServers)).into();
        let mut group = Column::new().spacing(XXS).push(group_header(
            Icon::Globe,
            |c| c.info,
            "All Servers",
            Some(app.vm.connection.environments.len()),
            Some(dismiss),
        ));
        for environment in &app.vm.connection.environments {
            let server = app.terminal_servers.get(&environment.id);
            let state = match server {
                Some(server) if server.stale => " · Stale",
                Some(server) if server.loaded => "",
                _ => " · Loading",
            };
            group = group.push(
                container(w::muted(format!("{}{state}", environment.label), TEXT_CAPTION).font(fonts::semibold()))
                    .padding(Padding { top: XS, bottom: XXS, left: S, right: S }),
            );
            if let Some(server) = server {
                for terminal in &server.terminals {
                    let (status, tone): (&str, w::Tone) = match terminal.agent.as_ref().map(|agent| agent.activity.as_str()) {
                        Some("needsInput") => ("Needs input", |c| c.warning),
                        Some("working") => ("Working", |c| c.success),
                        Some("finished") => ("Finished", |c| c.info),
                        _ if terminal.exit_code.is_some_and(|code| code != 0) => ("Failed", |c| c.danger),
                        _ => continue,
                    };
                    let name = terminal.title.as_deref().unwrap_or(&terminal.label);
                    group = group.push(
                        w::list_row(
                            row![
                                w::themed_icon(Icon::Terminal, ICON_SMALL, tone),
                                w::ellipsized(name, TEXT_SMALL),
                                w::micro_badge(status, Some(tone)),
                            ]
                            .spacing(S)
                            .align_y(Alignment::Center),
                            false,
                            false,
                        )
                        .on_press_maybe((!server.stale).then(|| core(Event::OpenTerminalOnEnvironment {
                            environment_id: environment.id.clone(),
                            thread_id: terminal.thread_id.clone(),
                            terminal_id: terminal.terminal_id.clone(),
                        }))),
                    );
                }
            }
        }
        list = list.push(group);
    }
    if !app.all_terminal_servers && !sb.terminal_attention.is_empty() {
        listed_any = true;
        let mut group = Column::new()
            .spacing(XXS)
            .push(group_header(Icon::Terminal, |c| c.warning, "Terminal activity", Some(sb.terminal_attention.len()), None));
        for terminal in &sb.terminal_attention {
            let (status, tone): (&str, w::Tone) = match terminal.agent.as_ref().map(|agent| agent.activity.as_str()) {
                Some("needsInput") => ("Needs input", |c| c.warning),
                Some("finished") => ("Finished", |c| c.info),
                _ => ("Working", |c| c.success),
            };
            let name = terminal.title.as_deref().unwrap_or(&terminal.label);
            let cwd = terminal.reported_cwd.as_deref().unwrap_or(&terminal.cwd);
            let parts: Vec<&str> = cwd.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
            let place = if parts.len() > 2 { format!("…/{}", parts[parts.len() - 2..].join("/")) } else { parts.join("/") };
            let detail = [status.to_owned(), crate::ui::time::ago(&terminal.updated_at), place]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut row_content = row![
                w::themed_icon(Icon::Terminal, ICON_SMALL, tone),
                column![
                    w::ellipsized(name, TEXT_UI).font(fonts::medium()),
                    w::ellipsized(detail, TEXT_CAPTION).colored(tone),
                ]
                .spacing(XXS)
                .width(Length::Fill),
            ]
            .spacing(S)
            .align_y(Alignment::Center);
            if let Some(thread_id) = &terminal.agent_thread_id {
                row_content = row_content.push(w::icon_button_compact(
                    Icon::MessageSquare,
                    "Open conversation",
                    Some(core(Event::SelectThread { thread_id: thread_id.clone() })),
                ));
            }
            group = group.push(
                button(row_content)
                    .width(Length::Fill)
                    .padding(SIDEBAR_ROW_PAD)
                    .style(w::row_style(false))
                    .on_press(core(Event::OpenTerminalAttention {
                        thread_id: terminal.thread_id.clone(),
                        terminal_id: terminal.terminal_id.clone(),
                    })),
            );
        }
        list = list.push(group);
    }

    if by_status {
        for sec in &sb.sections {
            listed_any = true;
            list = list.push(status_section(app, sec));
        }
    } else {
        // Pinned collapsible "Needs You" section at the top of Project grouping.
        if sb.search_query.is_empty() {
            let waiting: Vec<&ThreadRowView> = sb.projects.iter().flat_map(|p| &p.threads).filter(|t| t.status == "approval").collect();
            if !waiting.is_empty() {
                listed_any = true;
                list = list.push(needs_you_section(app, &waiting));
            }
        }
        for proj in &sb.projects {
            listed_any = true;
            list = list.push(project_section(app, proj));
        }
        if !sb.snoozed.is_empty() && sb.search_query.is_empty() {
            listed_any = true;
            let mut snoozed_group = Column::new()
                .spacing(XXS)
                .push(group_header(Icon::Clock, |c| c.info, "Snoozed", Some(sb.snoozed.len()), None));
            for t in &sb.snoozed {
                snoozed_group = snoozed_group.push(thread_row(app, t, true));
            }
            list = list.push(snoozed_group);
        }
    }

    if !listed_any {
        let note = if !sb.search_query.is_empty() {
            format!("No threads match “{}”.", sb.search_query)
        } else if sb.unread_only {
            "All caught up — no unread threads.".into()
        } else {
            "No threads yet. Start a new thread or add a project.".into()
        };
        list = list.push(container(w::faint(note, TEXT_SMALL)).padding([L, S]));
    }

    column![header, w::divider(), w::scroll(list).height(Length::Fill)]
        .height(Length::Fill)
        .into()
}

/// Quiet tabular count shown on section and project headers.
fn section_count<'a>(n: usize) -> Element<'a, Message> {
    w::faint(n.to_string(), TEXT_CAPTION).font(fonts::medium()).into()
}

/// Consistent non-collapsible section header matching `status_section` geometry.
fn group_header<'a>(
    ic: Icon,
    tone: w::Tone,
    title: &'a str,
    count: Option<usize>,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut r = row![
        Space::new().width(ICON_XS),
        w::themed_icon(ic, ICON_SMALL, tone),
        text(title).size(TEXT_SMALL).font(fonts::semibold()).width(Length::Fill),
    ]
    .spacing(TIGHT)
    .align_y(Alignment::Center);
    if let Some(act) = action {
        r = r.push(act);
    }
    if let Some(n) = count {
        r = r.push(section_count(n));
    }
    container(r).padding([XS, S]).width(Length::Fill).into()
}

/// Full-width subtle utility row (`Show N more`, `Earlier sessions`) aligned on `slot_width`.
fn utility_row<'a>(icon: Icon, label: String, slot_width: f32, msg: Message) -> Element<'a, Message> {
    button(
        row![
            container(w::themed_icon(icon, ICON_XS, |c| c.faint))
                .width(slot_width)
                .center_x(slot_width),
            w::muted(label, TEXT_CAPTION).font(fonts::medium()).width(Length::Fill),
        ]
        .spacing(TIGHT)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([XS, S])
    .style(w::ghost_style)
    .on_press(msg)
    .into()
}

/// The next thread waiting on you after the selected one (wrapping around).
fn next_needing_you(sb: &SidebarView) -> Option<Message> {
    let waiting: Vec<&ThreadRowView> = sb.surface_threads.iter().filter(|t| t.status == "approval").collect();
    let current = waiting.iter().position(|t| sb.selected_thread_id.as_deref() == Some(t.id.as_str()));
    let next = waiting.get(current.map_or(0, |i| (i + 1) % waiting.len()))?;
    Some(core(Event::SelectThread { thread_id: next.id.clone() }))
}

/// A span of time at minute granularity: `3m`, `2h`, `4d` (empty under a minute).
/// Elapsed time rounds down; a countdown (`round_up`) rounds up, so 1h59m left reads `2h`.
fn short_span(ms: i64, round_up: bool) -> String {
    let unit = |u: i64| if round_up { (ms + u - 1) / u } else { ms / u };
    match ms / 60_000 {
        ..1 => String::new(),
        1..60 => format!("{}m", unit(60_000)),
        60..1440 => format!("{}h", unit(3_600_000)),
        _ => format!("{}d", unit(86_400_000)),
    }
}

/// A pull request state's icon and tint, as GitHub colours it.
fn pull_request_look(state: &str) -> (Icon, w::Tone) {
    match state {
        "open" => (Icon::GitPullRequest, |c| c.success),
        "merged" => (Icon::GitMerge, |c| c.violet),
        "closed" => (Icon::CircleX, |c| c.danger),
        _ => (Icon::GitPullRequest, |c| c.muted),
    }
}

fn needs_you_section<'a>(app: &'a App, waiting: &[&'a ThreadRowView]) -> Element<'a, Message> {
    let expanded = app.needs_you_expanded;
    let chev = if expanded { Icon::ChevronDown } else { Icon::ChevronRight };
    let header = button(
        row![
            w::themed_icon(chev, ICON_XS, |c| c.faint),
            w::themed_icon(Icon::Bell, ICON_SMALL, |c| c.warning),
            text("Needs You").size(TEXT_SMALL).font(fonts::semibold()).width(Length::Fill),
            section_count(waiting.len()),
        ]
        .spacing(TIGHT)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([XS, S])
    .style(w::ghost_style)
    .on_press(Message::ToggleNeedsYou);

    let mut col = Column::new().spacing(XXS).push(header);
    if expanded {
        for t in waiting {
            col = col.push(thread_row(app, t, true));
        }
    }
    col.into()
}

fn status_section<'a>(app: &'a App, sec: &'a SidebarSectionView) -> Element<'a, Message> {
    let (ic, tone): (Icon, w::Tone) = match sec.kind.as_str() {
        "inbox" => (Icon::Inbox, |c| c.accent),
        "running" => (Icon::Play, |c| c.success),
        "inactive" => (Icon::Clock, |c| c.muted),
        "archived" => (Icon::Archive, |c| c.faint),
        _ => (Icon::Bell, |c| c.warning),
    };
    let chev = if sec.expanded { Icon::ChevronDown } else { Icon::ChevronRight };
    let header = button(
        row![
            w::themed_icon(chev, ICON_XS, |c| c.faint),
            w::themed_icon(ic, ICON_SMALL, tone),
            text(&sec.title).size(TEXT_SMALL).font(fonts::semibold()).width(Length::Fill),
            section_count(sec.count as usize),
        ]
        .spacing(TIGHT)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([XS, S])
    .style(w::ghost_style)
    .on_press(core(Event::ToggleSection { section: sec.kind.clone() }));

    let mut col = Column::new().spacing(XXS).push(header);
    if sec.expanded {
        for t in &sec.rows {
            col = col.push(thread_row(app, t, true));
        }
        if sec.hidden_count > 0 {
            col = col.push(utility_row(
                Icon::Ellipsis,
                format!("Show {} more", sec.hidden_count),
                SIDEBAR_AVATAR,
                core(Event::ShowAllInSection { section: sec.kind.clone() }),
            ));
        }
    }
    col.into()
}

fn project_section<'a>(app: &'a App, proj: &'a SidebarProjectView) -> Element<'a, Message> {
    let chev = if proj.expanded { Icon::ChevronDown } else { Icon::ChevronRight };
    let hovered = app.hovered_project.as_deref() == Some(proj.id.as_str());
    let total_count = proj.threads.len() + proj.hidden_count as usize;

    let toggle_btn = button(
        row![
            w::themed_icon(chev, ICON_XS, |c| c.faint),
            w::project_icon_tile(&proj.icon, 18.0, &app.images),
            w::ellipsized(&proj.title, TEXT_SMALL).font(fonts::semibold()),
        ]
        .spacing(TIGHT)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([XS, S])
    .style(w::ghost_style)
    .on_press(core(Event::ToggleProject { project_id: proj.id.clone() }));

    let mut header_row = row![toggle_btn].spacing(XXS).align_y(Alignment::Center);

    if hovered {
        header_row = header_row
            .push(w::icon_button_compact(
                Icon::Plus,
                "New thread in project",
                Some(core(Event::NewThread { project_id: Some(proj.id.clone()) })),
            ))
            .push(w::icon_button_compact(
                Icon::Ellipsis,
                "Project options",
                Some(Message::Overlay(Some(Overlay::ProjectMenu(proj.id.clone())))),
            ));
    } else {
        // When collapsed, surface the highest-priority thread state inside this project.
        if !proj.expanded {
            let dot_tone: Option<w::Tone> = if proj.threads.iter().any(|t| t.status == "approval") {
                Some(|c| c.warning)
            } else if proj.threads.iter().any(|t| t.status == "working") {
                Some(|c| c.success)
            } else if proj.threads.iter().any(|t| t.unread) {
                Some(|c| c.accent)
            } else {
                None
            };
            if let Some(tone) = dot_tone {
                header_row = header_row.push(container(w::dot(tone, DOT - 1.0)).padding([0.0, XS]));
            }
        }
        if total_count > 0 {
            header_row = header_row.push(container(section_count(total_count)).padding(Padding { right: S, ..Padding::ZERO }));
        }
    }

    let header = mouse_area(header_row)
        .on_enter(Message::HoverProject(proj.id.clone()))
        .on_exit(Message::HoverProjectExit(proj.id.clone()))
        .on_right_press(Message::Overlay(Some(Overlay::ProjectMenu(proj.id.clone()))));

    let mut col = Column::new().spacing(XXS).push(header);
    if proj.expanded {
        let mut nested = Column::new().spacing(XXS);
        for t in &proj.threads {
            nested = nested.push(thread_row(app, t, false));
        }
        if proj.hidden_count > 0 {
            nested = nested.push(utility_row(
                Icon::Ellipsis,
                format!("Show {} more", proj.hidden_count),
                SIDEBAR_DOT_COL,
                core(Event::ShowAllThreads { project_id: proj.id.clone() }),
            ));
        }
        if proj.earlier_count > 0 {
            let open = app.earlier_shown.contains(&proj.id);
            nested = nested.push(utility_row(
                if open { Icon::ChevronDown } else { Icon::ChevronRight },
                if open {
                    format!("Hide earlier sessions ({})", proj.earlier_count)
                } else {
                    format!("Earlier sessions ({})", proj.earlier_count)
                },
                SIDEBAR_DOT_COL,
                Message::ToggleEarlier(proj.id.clone()),
            ));
            if open {
                for t in &proj.earlier {
                    nested = nested.push(thread_row(app, t, false));
                }
            }
        }
        col = col.push(
            container(nested)
                .padding(Padding { left: SIDEBAR_PROJECT_INDENT, ..Padding::ZERO })
                .width(Length::Fill),
        );
    }
    col.into()
}

/// Project avatar tile with an optional status dot badged cleanly at the bottom-right corner.
/// The cutout ring blends with the row's current hover/selected surface.
fn project_avatar_badged<'a>(
    icon_view: &'a ProjectIconView,
    status_tone: Option<w::Tone>,
    selected: bool,
    hovered: bool,
    images: &'a std::collections::HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let tile = w::project_icon_tile(icon_view, SIDEBAR_AVATAR, images);
    let Some(tone) = status_tone else {
        return container(tile).width(SIDEBAR_AVATAR).height(SIDEBAR_AVATAR).into();
    };
    let badge = container(w::dot(tone, DOT - 1.0))
        .padding(1.5)
        .style(move |t: &Theme| container::Style {
            background: Some(Background::Color(w::row_bg_color(&colors(t), selected, hovered))),
            border: Border { radius: RADIUS_PILL.into(), ..Border::default() },
            ..Default::default()
        });
    stack![
        tile,
        container(badge)
            .width(SIDEBAR_AVATAR)
            .height(SIDEBAR_AVATAR)
            .align_x(Alignment::End)
            .align_y(Alignment::End),
    ]
    .width(SIDEBAR_AVATAR)
    .height(SIDEBAR_AVATAR)
    .into()
}

/// Micro icon button sized to fit inside `ROW_TITLE_H` (18 px) with zero vertical bounce on hover.
fn row_hover_action<'a>(ic: Icon, tip: &str, msg: Message) -> Element<'a, Message> {
    w::with_tooltip(
        button(w::themed_icon(ic, ICON_XS, |c| c.muted))
            .padding([XXS, XS])
            .style(w::ghost_style)
            .on_press(msg),
        tip,
    )
}

fn thread_row<'a>(app: &'a App, t: &'a ThreadRowView, show_project: bool) -> Element<'a, Message> {
    let selected = app.vm.sidebar.selected_thread_id.as_deref() == Some(t.id.as_str());
    let hovered = app.hovered_thread.as_deref() == Some(t.id.as_str());
    let title = if t.title.is_empty() { "New thread" } else { t.title.as_str() };

    let planning = t.plan_mode && t.status == "working";
    let working_tone: w::Tone = if planning { |c| c.violet } else { |c| c.success };
    let now = now_ms();

    let status_tone: Option<w::Tone> = match t.status.as_str() {
        "working" => Some(working_tone),
        "approval" => Some(if t.question { |c| c.info } else { |c| c.warning }),
        "failed" => Some(|c| c.danger),
        _ if t.unread => Some(|c| c.accent),
        _ => None,
    };

    let mut meta_parts: Vec<String> = Vec::new();
    if show_project && !t.project_title.is_empty() {
        meta_parts.push(t.project_title.clone());
    }
    if !t.model_label.is_empty() {
        meta_parts.push(t.model_label.clone());
    }
    if let Some(branch) = &t.branch {
        meta_parts.push(format!("⑂ {branch}"));
    }
    let meta = meta_parts.join(" · ");

    let snoozed = t.snoozed_until_ms > 0;
    let right_label = if t.status == "working" && t.working_since_ms > 0 {
        let doing = if planning { "Planning" } else { "Working" };
        match short_span(now - t.working_since_ms, false) {
            elapsed if elapsed.is_empty() => doing.to_owned(),
            elapsed => format!("{doing} {elapsed}"),
        }
    } else if !t.status_label.is_empty() {
        t.status_label.clone()
    } else if snoozed {
        match short_span(t.snoozed_until_ms - now, true) {
            left if left.is_empty() => "Waking".to_owned(),
            left => format!("Wakes in {left}"),
        }
    } else {
        t.age.clone()
    };
    let right_el: Element<'a, Message> = match t.status.as_str() {
        "approval" => w::colored(right_label, TEXT_CAPTION, if t.question { |c| c.info } else { |c| c.warning }).into(),
        "working" => w::colored(right_label, TEXT_CAPTION, working_tone).font(if planning { fonts::medium() } else { fonts::ui() }).into(),
        "failed" => w::colored(right_label, TEXT_CAPTION, |c| c.danger).into(),
        _ if snoozed => w::colored(right_label, TEXT_CAPTION, |c| c.info).into(),
        _ => w::faint(right_label, TEXT_CAPTION).into(),
    };

    let select_msg = core(Event::SelectThread { thread_id: t.id.clone() });
    let title_el = w::ellipsized(title, TEXT_UI).font(if t.unread || selected { fonts::semibold() } else { fonts::ui() });

    let title_line: Element<'a, Message> = if hovered {
        let settle_tip = if t.settled { "Move to Inbox" } else { "Set aside" };
        let settle_btn = row_hover_action(
            Icon::Check,
            settle_tip,
            core(Event::SettleThread { thread_id: t.id.clone(), settled: !t.settled }),
        );
        let menu_btn = row_hover_action(
            Icon::Ellipsis,
            "Thread actions",
            Message::Overlay(Some(Overlay::ThreadMenu(t.id.clone()))),
        );
        row![
            mouse_area(container(title_el).width(Length::Fill).align_y(Alignment::Center))
                .on_press(select_msg.clone())
                .interaction(mouse::Interaction::Pointer),
            row![settle_btn, menu_btn].spacing(XXS).align_y(Alignment::Center),
        ]
        .spacing(S)
        .height(ROW_TITLE_H)
        .align_y(Alignment::Center)
        .into()
    } else {
        let mut r = row![title_el].spacing(S).height(ROW_TITLE_H).align_y(Alignment::Center);
        if snoozed {
            r = r.push(w::with_tooltip(w::themed_icon(Icon::Clock, ICON_XS, |c| c.info), "Snoozed"));
        }
        r = r.push(right_el);
        mouse_area(r).on_press(select_msg.clone()).interaction(mouse::Interaction::Pointer).into()
    };

    let mut sub_line = row![w::ellipsized(meta, TEXT_CAPTION).muted()]
        .spacing(XS)
        .height(ROW_SUB_H)
        .align_y(Alignment::Center);
    if t.scheduled_task_count > 0 {
        let tip = if t.scheduled_task_count == 1 {
            if t.scheduled_active { "Scheduled task active on this thread".to_owned() } else { "Scheduled task paused on this thread".to_owned() }
        } else {
            format!("{} scheduled tasks on this thread", t.scheduled_task_count)
        };
        let active = t.scheduled_active;
        sub_line = sub_line.push(w::with_tooltip(
            w::themed_icon(Icon::CalendarClock, ICON_XS, move |c| if active { c.accent } else { c.muted }),
            &tip,
        ));
    }
    if t.plan_ready && t.status_label != "Plan ready" {
        sub_line = sub_line.push(w::micro_badge("Plan", Some(|c| c.violet)));
    }
    if !t.pull_request.is_empty() {
        let (ic, tone) = pull_request_look(&t.pull_request_state);
        let tip = if t.pull_request_state.is_empty() {
            format!("Pull request {}", t.pull_request)
        } else {
            format!("Pull request {}, {}", t.pull_request, t.pull_request_state)
        };
        sub_line = sub_line.push(w::with_tooltip(w::micro_icon_capsule(ic, t.pull_request.clone(), tone), &tip));
    }
    if let Some(issue) = &t.issue_badge {
        sub_line = sub_line.push(w::micro_badge(issue, None));
    }
    if t.relation == "fork" {
        sub_line = sub_line.push(w::with_tooltip(w::themed_icon(Icon::GitBranch, ICON_XS, |c| c.muted), "Forked from another thread"));
    }
    if t.in_worktree {
        sub_line = sub_line.push(w::with_tooltip(w::themed_icon(Icon::Layers, ICON_XS, |c| c.muted), "In its own worktree"));
    }
    if !t.source.is_empty() {
        sub_line = sub_line.push(w::source_marks(&t.source));
    }
    if t.pinned {
        sub_line = sub_line.push(w::with_tooltip(w::themed_icon(Icon::Pin, ICON_XS, |c| c.accent), "Pinned"));
    }

    let sub_clickable = mouse_area(sub_line)
        .on_press(select_msg.clone())
        .interaction(mouse::Interaction::Pointer);

    let leading: Element<'a, Message> = if show_project {
        project_avatar_badged(&t.project_icon, status_tone, selected, hovered, &app.images)
    } else {
        let mark: Element<'a, Message> = match status_tone {
            Some(tone) => w::dot(tone, DOT - 1.0),
            None => Space::new().into(),
        };
        container(mark).width(SIDEBAR_DOT_COL).center_x(SIDEBAR_DOT_COL).into()
    };
    let leading_clickable = mouse_area(leading)
        .on_press(select_msg)
        .interaction(mouse::Interaction::Pointer);

    let row_body = row![leading_clickable, column![title_line, sub_clickable].spacing(XXS).width(Length::Fill)]
        .spacing(if show_project { S } else { TIGHT })
        .align_y(Alignment::Center);

    let card = container(row_body)
        .width(Length::Fill)
        .padding(SIDEBAR_ROW_PAD)
        .style(w::row_container_style(selected, hovered));

    mouse_area(card)
        .on_enter(Message::HoverThread(t.id.clone()))
        .on_exit(Message::HoverThreadExit(t.id.clone()))
        .on_right_press(Message::Overlay(Some(Overlay::ThreadMenu(t.id.clone()))))
        .into()
}
