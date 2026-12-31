//! `update`: The command palette.

use super::*;

pub(super) fn handle(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::OpenPalette => {
            model.palette = Some(Palette::default());
            render()
        }
        Event::ClosePalette => {
            model.palette = None;
            render()
        }
        Event::SetPaletteQuery { query } => {
            if let Some(p) = model.palette.as_mut() {
                p.query = query;
                p.highlighted = 0;
            }
            palette_search(model).and(render())
        }
        Event::SetPaletteMode { mode } => {
            if let Some(p) = model.palette.as_mut() {
                p.mode = if matches!(mode.as_str(), "files" | "content") {
                    mode
                } else {
                    String::new()
                };
                p.query.clear();
                p.results.clear();
                p.highlighted = 0;
                p.searching = false;
            }
            render()
        }
        Event::MovePalette { delta } => {
            let n = crate::present::palette_items(model).len().max(1) as i32;
            if let Some(p) = model.palette.as_mut() {
                p.highlighted =
                    ((p.highlighted as i64 + i64::from(delta)).rem_euclid(i64::from(n))) as usize;
            }
            render()
        }
        Event::RunPaletteItem { id } => {
            let id = if id.is_empty() {
                let items = crate::present::palette_items(model);
                match model
                    .palette
                    .as_ref()
                    .and_then(|p| items.get(p.highlighted))
                {
                    Some(i) => i.id.clone(),
                    None => return Command::done(),
                }
            } else {
                id
            };
            palette_command(model, &id)
        }
        _ => unreachable!("`update` sends only this module's events here"),
    }
}

/// Searches the open workspace for what the palette's files or content mode
/// has typed.
fn palette_search(model: &mut Model) -> Cmd {
    let Some(cwd) = model.active_cwd() else {
        return Command::done();
    };
    let Some(p) = model.palette.as_mut() else {
        return Command::done();
    };
    let query = p.query.trim().to_owned();
    let short = query.is_empty() || (p.mode == "content" && query.chars().count() < 2);
    if !matches!(p.mode.as_str(), "files" | "content") || short {
        p.results.clear();
        p.searching = false;
        return Command::done();
    }
    p.revision += 1;
    p.searching = true;
    let rev = p.revision;
    let request = if p.mode == "files" {
        requests::projects_search_entries(&cwd, &query, 30)
    } else {
        requests::projects_search_contents(&cwd, &query, 50)
    };
    call(model, request, Route::PaletteSearch(rev))
}

fn palette_command(model: &mut Model, id: &str) -> Cmd {
    // Changing mode keeps the palette open.
    match id {
        "action:go-to-file" => {
            return update(
                Event::SetPaletteMode {
                    mode: "files".into(),
                },
                model,
            );
        }
        "action:search-project" => {
            return update(
                Event::SetPaletteMode {
                    mode: "content".into(),
                },
                model,
            );
        }
        _ => {}
    }
    model.palette = None;
    if let Some(path) = id.strip_prefix("file:").or_else(|| {
        id.strip_prefix("match:")
            .map(|m| m.rsplit_once(':').map_or(m, |(path, _)| path))
    }) {
        let path = path.to_owned();
        return update(
            Event::ShowPanel {
                tab: "files".into(),
            },
            model,
        )
        .and(update(Event::OpenFile { path }, model));
    }
    if let Some(t) = id.strip_prefix("thread:") {
        return select_thread(model, t.to_owned());
    }
    if let Some(p) = id.strip_prefix("project:") {
        return start_new_thread(model, Some(p.to_owned()));
    }
    match id {
        "action:new-thread" => start_new_thread(model, None),
        "action:toggle-panel" => update(Event::TogglePanel, model),
        "action:diff" => update(Event::ShowPanel { tab: "diff".into() }, model),
        "action:artifacts" => update(
            Event::ShowPanel {
                tab: "artifacts".into(),
            },
            model,
        ),
        "action:terminal" => update(
            Event::ShowPanel {
                tab: "terminal".into(),
            },
            model,
        ),
        "action:files" => update(
            Event::ShowPanel {
                tab: "files".into(),
            },
            model,
        ),
        "action:git" => update(Event::ShowPanel { tab: "git".into() }, model),
        "action:issues" => update(
            Event::ShowRoute {
                route: "issues".into(),
            },
            model,
        ),
        "action:pull-requests" => update(
            Event::ShowRoute {
                route: "pull-requests".into(),
            },
            model,
        ),
        "action:limits" => update(
            Event::ShowRoute {
                route: "limits".into(),
            },
            model,
        ),
        "action:usage" => update(
            Event::ShowRoute {
                route: "usage".into(),
            },
            model,
        ),
        "action:bots" => update(
            Event::ShowRoute {
                route: "bots".into(),
            },
            model,
        ),
        "action:new-bot" => {
            let id = String::new();
            crate::bots::act(model, crate::bots::BotAction::OpenForm { id })
        }
        "action:scheduled-tasks" => update(
            Event::LoadSettings {
                section: "scheduled".into(),
            },
            model,
        ),
        "action:scratch" => update(Event::OpenScratch, model),
        "action:find" => update(
            Event::FindInThread {
                query: String::new(),
            },
            model,
        ),
        "action:settle" => match model.selected_thread.clone() {
            Some(t) => update(
                Event::SettleThread {
                    thread_id: t,
                    settled: true,
                },
                model,
            ),
            None => render(),
        },
        "action:pin" => match model.selected_thread.clone() {
            Some(t) => {
                let pinned = model
                    .thread_shell(&t)
                    .is_some_and(|s| matches!(s.pinned_at, Some(Some(_))));
                update(
                    Event::PinThread {
                        thread_id: t,
                        pinned: !pinned,
                    },
                    model,
                )
            }
            None => render(),
        },
        _ => render(),
    }
}
