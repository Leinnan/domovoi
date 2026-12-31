//! The command palette.

use super::*;

/// Palette entries for the current query: actions, threads, projects.
pub fn palette_items(model: &Model) -> Vec<PaletteItemView> {
    let Some(p) = &model.palette else {
        return vec![];
    };
    if matches!(p.mode.as_str(), "files" | "content") {
        return p.results.clone();
    }
    let q = p.query.trim().to_lowercase();
    let hit = |t: &str| q.is_empty() || t.to_lowercase().contains(&q);
    let mut items = vec![];
    let thread_selected = model.selected_thread.is_some();
    let actions = [
        ("new-thread", "New thread", "⌘N", true),
        ("toggle-panel", "Toggle side panel", "⌘J", true),
        ("diff", "Show diff", "", true),
        ("artifacts", "Show artifacts", "⌘⇧A", thread_selected),
        ("terminal", "Show terminal", "", thread_selected),
        ("files", "Show files", "", true),
        (
            "git",
            "Show git",
            "",
            model.git_tab_availability() != crate::client::TabAvailability::Absent,
        ),
        ("find", "Find in thread", "⌘F", thread_selected),
        (
            "go-to-file",
            "Go to file…",
            "",
            model.active_cwd().is_some(),
        ),
        (
            "search-project",
            "Search in project…",
            "",
            model.active_cwd().is_some(),
        ),
        ("pin", "Pin or unpin thread", "", thread_selected),
        ("settle", "Settle thread", "", thread_selected),
        ("issues", "Issues", "", true),
        ("pull-requests", "Pull requests", "", true),
        ("limits", "Limits", "", true),
        ("usage", "Usage", "", true),
        ("scheduled-tasks", "Scheduled tasks", "", true),
        ("bots", "Bots", "", true),
        ("new-bot", "New bot", "", true),
        ("scratch", "New thread without a project", "", true),
    ];
    for (id, title, shortcut, enabled) in actions {
        if enabled && hit(title) {
            items.push(PaletteItemView {
                id: format!("action:{id}"),
                kind: "action".into(),
                item_look: None,
                title: title.into(),
                subtitle: String::new(),
                shortcut: shortcut.into(),
            });
        }
    }
    let whose = crate::bots::by_thread(model);
    // A bot without a chat has no thread to find: opening it makes one.
    let unopened = model
        .pages
        .bots
        .list
        .iter()
        .filter(|bot| crate::bots::chat_of(model, bot).is_none() && hit(&bot.name));
    items.extend(unopened.map(|bot| PaletteItemView {
        id: format!("thread:{}{}", crate::bots::UNOPENED, bot.id),
        kind: "thread".into(),
        item_look: Some(crate::bots::look(bot)),
        title: bot.name.clone(),
        subtitle: "Bot".into(),
        shortcut: String::new(),
    }));
    let is_chat = |t: &ThreadShell| {
        let bot = whose.get(t.id.as_str());
        bot.is_some_and(|b| crate::bots::is_chat(b, t.id.as_str()))
    };
    let mut threads: Vec<&ThreadShell> = model
        .threads
        .iter()
        .filter(|t| crate::subagents::is_listed_in_palette(t))
        .filter(|t| {
            whose
                .get(t.id.as_str())
                .map_or_else(|| hit(&t.title), |b| hit(&b.name) || hit(&t.title))
        })
        .collect();
    threads.sort_by_key(|t| (!is_chat(t), std::cmp::Reverse(t.updated_at.as_str())));
    for t in threads.into_iter().take(20) {
        let project = model
            .project(t.project_id.as_str())
            .map(|p| p.title.clone())
            .unwrap_or_default();
        let bot = whose.get(t.id.as_str()).copied();
        items.push(PaletteItemView {
            id: format!("thread:{}", t.id),
            kind: "thread".into(),
            item_look: bot.map(crate::bots::look),
            title: bot
                .filter(|b| crate::bots::is_chat(b, t.id.as_str()))
                .map_or_else(|| t.title.clone(), |b| b.name.clone()),
            subtitle: bot.map_or(project, |b| crate::bots::kind_label(b, t.id.as_str())),
            shortcut: String::new(),
        });
    }
    let hidden_projects = crate::sidebar::hidden_project_ids(model);
    let searching_palette = !q.is_empty();
    for pr in crate::sidebar::listed_projects(model)
        .filter(|p| {
            hit(&p.title) && (searching_palette || !hidden_projects.contains(p.id.as_str()))
        })
        .take(10)
    {
        let subtitle = if hidden_projects.contains(pr.id.as_str()) {
            format!("Hidden · {}", pr.workspace_root)
        } else {
            pr.workspace_root.clone()
        };
        items.push(PaletteItemView {
            id: format!("project:{}", pr.id),
            kind: "project".into(),
            item_look: None,
            title: format!("New thread in {}", pr.title),
            subtitle,
            shortcut: String::new(),
        });
    }
    items
}
