use super::*;
use crate::view::BotsView;
use domovoi_model::typed::OptionValue;
use serde_json::{Value, json};

fn sample() -> (Value, Value) {
    let sample: Value = serde_json::from_str(include_str!(
        "../../../../crates/domovoi-model/tests/samples/orchestration.getArchivedShellSnapshot.json"
    ))
    .expect("the sample");
    (sample["projects"][0].clone(), sample["threads"][0].clone())
}

fn bot(id: &str, chat: Option<&str>) -> Bot {
    serde_json::from_value(json!({
        "id": id, "slug": id, "name": format!("Bot {id}"), "homeThreadId": chat,
        "modelSelection": { "instanceId": "codex", "model": "gpt-6" },
        "runtimeMode": "auto-accept-edits", "interactionMode": "default", "paused": false,
        "sidebarOrder": 0, "homePath": format!("/home/bots/{id}"),
        "createdAt": "2026-12-01T10:00:00.000Z", "updatedAt": "2026-12-01T10:00:00.000Z",
    }))
    .expect("a bot")
}

fn project(model: &mut Model, id: &str, of: Option<&str>) {
    let (mut project, _) = sample();
    project["id"] = id.into();
    project["title"] = id.into();
    project["workspaceRoot"] = format!("/code/{id}").into();
    project["archivedAt"] = Value::Null;
    if let Some(bot) = of {
        project["botId"] = bot.into();
    }
    model
        .projects
        .push(serde_json::from_value(project).expect("a project"));
}

fn thread(model: &mut Model, id: &str, project: &str, more: Value) {
    let (_, mut thread) = sample();
    thread["id"] = id.into();
    thread["title"] = id.into();
    thread["projectId"] = project.into();
    thread["archivedAt"] = Value::Null;
    thread["deletedAt"] = Value::Null;
    thread["lineage"] =
        json!({ "parentThreadId": null, "relationshipToParent": null, "rootThreadId": id });
    thread["status"] = "running".into();
    for (key, value) in more.as_object().expect("fields") {
        thread[key] = value.clone();
    }
    model
        .threads
        .push(serde_json::from_value(thread).expect("a thread"));
}

/// Two bots with workspaces, a project, and a thread of each kind.
fn model() -> Model {
    let mut model = Model::default();
    project(&mut model, "own-a", Some("a"));
    project(&mut model, "own-b", Some("b"));
    project(&mut model, "site", None);
    model.pages.bots.list = vec![bot("a", Some("chat-a")), bot("b", None)];
    thread(&mut model, "chat-a", "own-a", json!({}));
    thread(&mut model, "digest", "own-a", json!({}));
    let from =
        json!({ "delegatedFrom": { "environmentId": "e", "threadId": "chat-a", "title": "a" } });
    thread(&mut model, "worker", "site", from);
    thread(&mut model, "fix", "site", json!({}));
    model
}

fn whose(model: &Model, thread: &str) -> Option<String> {
    of_thread(model, thread).map(|bot| bot.id.clone())
}

#[test]
fn a_thread_is_a_bots_by_where_it_runs() {
    let mut model = model();
    assert_eq!(whose(&model, "chat-a").as_deref(), Some("a"));
    assert_eq!(whose(&model, "digest").as_deref(), Some("a"));
    assert_eq!(whose(&model, "worker"), None, "handed over");
    assert_eq!(whose(&model, "fix"), None);
    let all = by_thread(&model);
    let mut ids: Vec<_> = all.keys().copied().collect();
    ids.sort_unstable();
    assert_eq!(ids, ["chat-a", "digest"], "the same answer for all at once");

    // The threads came before the bots: known once the bots do.
    let bots = std::mem::take(&mut model.pages.bots.list);
    assert_eq!(whose(&model, "chat-a"), None);
    model.pages.bots.list = bots;
    assert_eq!(whose(&model, "digest").as_deref(), Some("a"));
}

#[test]
fn a_run_stands_under_its_bot_and_nowhere_else() {
    let model = model();
    let view = crate::sidebar::sidebar(&model);
    let bots = view.sections.first().expect("the bots");
    assert_eq!((bots.kind.as_str(), bots.count), ("bots", 2));
    let rows: Vec<_> = bots
        .rows
        .iter()
        .map(|row| {
            let bot = row.bot.as_ref().expect("a bot's");
            (row.title.as_str(), bot.bot_name.as_str(), bot.beside_chat)
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Bot a", "Bot a", false),
            ("digest", "Bot a", true),
            ("Bot b", "Bot b", false)
        ]
    );
    assert!(bots.rows.iter().all(|row| row.project_title.is_empty()));
    let elsewhere: Vec<&str> = view.sections[1..]
        .iter()
        .flat_map(|section| section.rows.iter().map(|row| row.id.as_str()))
        .collect();
    assert!(elsewhere.contains(&"worker") && elsewhere.contains(&"fix"));
    assert!(!elsewhere.contains(&"digest"));
}

#[test]
fn a_bots_folder_is_no_project_to_pick() {
    let mut model = model();
    let projects = |model: &Model| -> Vec<String> {
        let view = crate::sidebar::sidebar(model);
        view.projects.iter().map(|p| p.id.clone()).collect()
    };
    assert_eq!(projects(&model), ["site"]);
    model.sidebar_layout.grouping = crate::sidebar::Grouping::Project;
    assert_eq!(projects(&model), ["site"]);
    assert_eq!(
        crate::sidebar::first_project(&model).as_deref(),
        Some("site")
    );
    // Known by the project alone, before the bots have come.
    model.pages.bots.list.clear();
    assert_eq!(projects(&model), ["site"]);
}

fn providers(model: &mut Model) {
    let effort = json!([{ "type": "select", "id": "effort", "label": "Effort", "options": [
        { "id": "low", "label": "Low" }, { "id": "high", "label": "High", "isDefault": true } ] }]);
    let provider = |instance: &str, driver: &str, status: &str, slugs: &[&str]| {
        let models: Vec<Value> = slugs
            .iter()
            .map(|slug| {
                json!({ "slug": slug, "name": slug, "isCustom": false,
                    "capabilities": { "optionDescriptors": effort } })
            })
            .collect();
        serde_json::from_value(json!({
            "instanceId": instance, "driver": driver, "displayName": driver, "enabled": true,
            "installed": true, "version": null, "status": status, "message": "Sign in first.",
            "auth": { "status": "authenticated", "type": "claude.ai" },
            "checkedAt": "2026-12-01T10:00:00.000Z", "models": models,
            "slashCommands": [], "skills": [],
        }))
        .expect("a provider")
    };
    model.providers = vec![
        provider("codex", "codex", "ready", &["gpt-6", "gpt-6-mini"]),
        provider("claudeAgent", "claudeAgent", "error", &["opus"]),
    ];
}

fn act_on(model: &mut Model, action: BotAction) -> BotsView {
    let _ = act(model, action);
    view(model)
}

fn save_as(name: &str) -> BotAction {
    BotAction::SaveForm {
        name: name.into(),
        about: "Watch my repos.".into(),
        template_id: String::new(),
        project_id: String::new(),
        runtime_mode: "auto-accept-edits".into(),
        own_project_only: false,
        may_use_plan: false,
        paused: false,
    }
}

#[test]
fn a_new_bot_starts_from_the_default_model_not_the_open_threads() {
    let mut model = model();
    providers(&mut model);
    model.selected_thread = Some("fix".into());
    model.threads.iter_mut().for_each(|t| {
        t.model_selection.instance_id = "claudeAgent".into();
        t.model_selection.model = "opus".into();
    });
    let form = act_on(&mut model, BotAction::OpenForm { id: String::new() })
        .form
        .expect("open");
    let chosen = form.form_model.clone().expect("a model");
    assert_eq!(
        (chosen.instance_id.as_str(), chosen.model.as_str()),
        ("codex", "gpt-6")
    );
    assert_eq!(form.form_traits[0].value, "high", "the model's own default");
    assert!(!form.form_asks_plan && form.form_blocked.is_empty());
    let projects: Vec<_> = form
        .form_projects
        .iter()
        .map(|p| p.value.as_str())
        .collect();
    assert_eq!(projects, ["", "site"], "no bot's folder");

    // Claude, which is signed out here, says why and asks about the plan.
    let opus = form
        .form_groups
        .iter()
        .flat_map(|g| &g.models)
        .find(|m| m.name == "opus");
    let option = opus.expect("listed all the same").option.clone();
    let form = act_on(&mut model, BotAction::PickModel { option })
        .form
        .expect("open");
    assert!(form.form_asks_plan);
    assert_eq!(form.form_blocked, "Sign in first.");
}

#[test]
fn saving_waits_and_a_refusal_keeps_what_was_written() {
    let mut model = model();
    providers(&mut model);
    act_on(&mut model, BotAction::OpenForm { id: String::new() });
    let form = act_on(&mut model, save_as("  ")).form.expect("open");
    assert_eq!(
        (form.form_saving, form.form_problem.as_str()),
        (false, "Name the bot.")
    );
    let form = act_on(&mut model, save_as("Scout"))
        .form
        .expect("open until it is saved");
    assert!(form.form_saving && form.form_problem.is_empty());
    save_failed(&mut model, "The disk is full.".into());
    let form = view(&model).form.expect("still open");
    assert_eq!(
        (form.form_saving, form.form_problem.as_str()),
        (false, "The disk is full.")
    );
    let made = json!({ "bot": serde_json::to_value(bot("c", None)).unwrap() });
    act_on(&mut model, save_as("Scout"));
    let next = replied(&mut model, BotData::Saved { new: true }, made);
    assert!(view(&model).form.is_none() && model.pages.bots.opening_chat);
    assert_eq!(next.len(), 1, "its chat is opened");
}

#[test]
fn changing_a_bot_sends_only_what_was_changed_about_its_agent() {
    let mut model = model();
    providers(&mut model);
    model.pages.bots.list[0].model_selection.options =
        serde_json::from_value(json!([{ "id": "effort", "value": "low" }])).unwrap();
    let open = |model: &mut Model| {
        act_on(model, BotAction::OpenForm { id: "a".into() })
            .form
            .expect("open")
    };
    let form = open(&mut model);
    assert_eq!(
        (form.form_name.as_str(), form.form_traits[0].value.as_str()),
        ("Bot a", "low")
    );
    let chosen = |model: &Model| model.pages.bots.form.as_ref().unwrap().chosen(model);
    assert!(chosen(&model).selection.is_none() && chosen(&model).look.is_none());

    let high = BotAction::PickOption {
        option_id: "effort".into(),
        value: "high".into(),
    };
    act_on(&mut model, high);
    let sent = chosen(&model).selection.expect("the effort changed");
    assert_eq!(sent.model, "gpt-6");
    assert_eq!(
        sent.options.unwrap()[0].value,
        OptionValue::Choice("high".into())
    );
    act_on(&mut model, BotAction::ShuffleLook);
    assert!(chosen(&model).look.is_some());

    let option = |model: &str, instance: &str| crate::view::ModelOption {
        instance_id: instance.into(),
        model: model.into(),
        ..Default::default()
    };
    let mini = BotAction::PickModel {
        option: option("gpt-6-mini", "codex"),
    };
    assert!(
        !act_on(&mut model, mini).form.unwrap().form_new_chat,
        "the same agent goes on"
    );
    let opus = BotAction::PickModel {
        option: option("opus", "claudeAgent"),
    };
    assert!(act_on(&mut model, opus).form.unwrap().form_new_chat);
}

#[test]
fn a_model_picked_in_the_chat_is_asked_about_once() {
    let mut model = model();
    providers(&mut model);
    let question = |model: &Model| model_question(model, &model.pages.bots.list[0]);
    let chat = model
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "chat-a")
        .unwrap();
    chat.model_selection =
        serde_json::from_value(json!({ "instanceId": "codex", "model": "gpt-6-mini" })).unwrap();
    assert_eq!(question(&model), "", "nothing was picked here");
    model_picked(&mut model, "digest");
    assert_eq!(question(&model), "", "a run beside the chat is not the bot");
    model_picked(&mut model, "chat-a");
    assert_eq!(question(&model), "Use this model for Bot a from now on?");
    act_on(
        &mut model,
        BotAction::KeepModel {
            id: "a".into(),
            always: false,
        },
    );
    assert_eq!(question(&model), "");
}

fn reply(model: &mut Model, data: BotData, sent: Value) -> usize {
    replied(model, data, sent).len()
}

fn needs(id: &str, bot: &str, status: &str, ask: &str) -> Value {
    json!({ "id": id, "number": 1, "botId": bot, "threadId": null, "title": id, "description": "", "doneMeans": "",
        "status": status, "ask": ask, "options": [], "note": "", "snoozedUntil": null, "unseen": false,
        "lastActivityAt": "2026-12-01T10:00:00.000Z", "createdAt": "2026-12-01T10:00:00.000Z" })
}

#[test]
fn the_panel_follows_the_open_chat_and_the_page_does_not() {
    let mut model = model();
    model.selected_thread = Some("digest".into());
    model.panel.tab = crate::client::PanelTab::Bot;
    let _ = update::load_panel_tab(&mut model);
    assert_eq!(view(&model).detail.expect("the bot's").bot_id, "a");
    let shown = act_on(&mut model, BotAction::Show);
    assert!(shown.detail.is_none(), "the page starts at the list");
    // On another thread there is no such tab.
    model.selected_thread = Some("fix".into());
    let _ = update::settle_panel_tab(&mut model);
    assert_eq!(model.panel.tab, crate::client::PanelTab::Files);
}

#[test]
fn beside_the_page_stands_the_open_bots_folder() {
    let mut model = model();
    model.selected_thread = Some("fix".into());
    let before = model.active_cwd();
    model.route = "bots".into();
    let _ = act(&mut model, BotAction::Open { id: "b".into() });
    assert_eq!(model.active_cwd().as_deref(), Some("/home/bots/b"));
    assert_eq!(model.panel.files.root, "/home/bots/b");
    model.route = "thread".into();
    assert_eq!(model.active_cwd(), before);
}

#[test]
fn work_is_grouped_and_what_stopped_is_marked() {
    let mut model = model();
    model.shown_ms = millis_from_iso("2026-12-05T10:00:00.000Z");
    let _ = act(&mut model, BotAction::Open { id: "a".into() });
    let items = json!({ "items": [ needs("over", "a", "done", ""), needs("slow", "a", "working", ""),
        needs("idle", "a", "waiting", ""), needs("mine", "a", "needs_you", "Which?") ] });
    reply(&mut model, BotData::Items("a".into()), items);
    let detail = view(&model).detail.expect("open");
    let rows: Vec<_> = detail
        .work_items
        .iter()
        .map(|i| {
            (
                i.item_title.as_str(),
                i.item_group.as_str(),
                i.stale_label.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("mine", "Needs You", ""),
            ("slow", "In Progress", "No change for 4 days"),
            ("idle", "Waiting", ""),
            ("over", "Closed", "")
        ]
    );
    let handed: Vec<_> = detail
        .bot_workers
        .iter()
        .map(|w| w.thread_id.as_str())
        .collect();
    assert_eq!(handed, ["worker"]);
}

#[test]
fn only_a_new_question_is_told_and_not_to_who_reads_the_chat() {
    let mut model = model();
    let inbox = |items: Value| json!({ "items": items, "openSuggestions": 0 });
    let one = needs("i1", "a", "needs_you", "Which?");
    assert_eq!(
        reply(&mut model, BotData::Inbox, inbox(json!([one]))),
        0,
        "was there already"
    );
    let two = needs("i2", "a", "needs_you", "When?");
    assert_eq!(
        reply(&mut model, BotData::Inbox, inbox(json!([one, two]))),
        1
    );
    assert_eq!(
        reply(&mut model, BotData::Inbox, inbox(json!([one, two]))),
        0
    );
    model.focused = true;
    model.selected_thread = Some("chat-a".into());
    let three = needs("i3", "a", "needs_you", "Who?");
    assert_eq!(
        reply(&mut model, BotData::Inbox, inbox(json!([one, three]))),
        0
    );
}

#[test]
fn a_text_is_saved_against_what_it_was_written_from() {
    let mut model = model();
    let _ = act(&mut model, BotAction::Open { id: "a".into() });
    reply(
        &mut model,
        BotData::Soul("a".into()),
        json!({ "content": "# Old" }),
    );
    let _ = act(&mut model, BotAction::OpenEditor { memory: false });
    // The bot writes its persona while it is being edited.
    reply(
        &mut model,
        BotData::Soul("a".into()),
        json!({ "content": "# Newer" }),
    );
    let shown = act_on(
        &mut model,
        BotAction::SaveEditor {
            text: "# Mine".into(),
        },
    );
    let editor = shown.editor.expect("still open");
    assert_eq!(
        (editor.editor_text.as_str(), editor.editor_saving),
        ("# Old", true)
    );
    write_failed(&mut model, "It changed meanwhile.".into());
    let editor = view(&model).editor.expect("kept");
    assert_eq!(
        (editor.editor_problem.as_str(), editor.editor_saving),
        ("It changed meanwhile.", false)
    );
    let _ = act(
        &mut model,
        BotAction::SaveEditor {
            text: "# Mine".into(),
        },
    );
    reply(&mut model, BotData::Written, json!({}));
    assert!(view(&model).editor.is_none());
}

#[test]
fn moving_a_bot_and_renaming_it_from_its_row() {
    let mut model = model();
    let names = |model: &Model| -> Vec<String> {
        model.pages.bots.list.iter().map(|b| b.id.clone()).collect()
    };
    let _ = act(
        &mut model,
        BotAction::Move {
            id: "b".into(),
            up: true,
        },
    );
    assert_eq!(names(&model), ["b", "a"]);
    assert_eq!(model.pages.bots.list[1].sidebar_order, 1);
    let _ = act(
        &mut model,
        BotAction::Move {
            id: "b".into(),
            up: true,
        },
    );
    assert_eq!(names(&model), ["b", "a"], "already first");
    assert_eq!(named_by(&model, "chat-a").as_deref(), Some("a"));
    assert_eq!(
        named_by(&model, "bot:b").as_deref(),
        Some("b"),
        "before it has a chat"
    );
    assert_eq!(named_by(&model, "digest"), None);
}

#[test]
fn handed_over_work_says_whose_it_is() {
    let model = model();
    let view = crate::sidebar::sidebar(&model);
    let rows = view.sections.iter().flat_map(|s| &s.rows);
    let from: Vec<_> = rows
        .filter_map(|row| {
            Some((
                row.id.as_str(),
                row.from_bot.as_ref()?.origin_bot_name.as_str(),
            ))
        })
        .collect();
    assert_eq!(from, [("worker", "Bot a")]);
}

#[test]
fn a_bot_is_found_by_mention_and_palette() {
    let mut model = model();
    let picks = update::mention_picks(&model, "bot");
    let found: Vec<_> = picks.iter().map(|p| (p.kind, p.label.as_str())).collect();
    assert_eq!(found, [("bot", "Bot a")], "the one with a chat");
    model.palette = Some(crate::model::Palette {
        query: "bot ".into(),
        ..Default::default()
    });
    let items = crate::present::palette_items(&model);
    let ids: Vec<_> = items
        .iter()
        .filter(|i| i.kind == "thread")
        .map(|i| i.id.as_str())
        .collect();
    assert!(
        ids.contains(&"thread:bot:b") && ids.contains(&"thread:chat-a"),
        "{ids:?}"
    );
}

#[test]
fn the_first_run_screen_says_how_far_it_is() {
    let mut model = model();
    providers(&mut model);
    model.pages.bots.list[0].first_run = Some(true);
    let bot = model.pages.bots.list[0].clone();
    let page = |status: &str, working: bool, kinds: &[&str]| ThreadPageView {
        id: "chat-a".into(),
        status: status.into(),
        working,
        items: kinds
            .iter()
            .map(|kind| {
                std::sync::Arc::new(crate::view::ItemView {
                    kind: (*kind).into(),
                    text: "No credit".into(),
                    ..Default::default()
                })
            })
            .collect(),
        ..Default::default()
    };
    let shown = |model: &Model, bot: &Bot, page: &ThreadPageView| {
        let view = page_view(model, bot, page).welcome?;
        let steps: Vec<String> = view
            .welcome_steps
            .iter()
            .map(|s| s.step_state.clone())
            .collect();
        Some((
            steps.join(" "),
            view.welcome_problem,
            view.welcome_can_retry,
            view.welcome_can_sign_in,
        ))
    };
    let is = |steps: &str, problem: &str, retry, sign_in| {
        Some((steps.to_owned(), problem.to_owned(), retry, sign_in))
    };
    assert_eq!(
        shown(&model, &bot, &page("idle", false, &[])),
        is("done now later", "", false, false)
    );
    assert_eq!(
        shown(&model, &bot, &page("working", true, &[])),
        is("done done now", "", false, false)
    );
    assert_eq!(
        shown(&model, &bot, &page("failed", false, &["error"])),
        is("done done failed", "No credit", true, false)
    );
    assert_eq!(
        shown(&model, &bot, &page("working", true, &["assistant"])),
        None,
        "it speaks"
    );
    let mut blocked = bot.clone();
    blocked.model_selection.instance_id = "claudeAgent".into();
    assert_eq!(
        shown(&model, &blocked, &page("idle", false, &[])),
        is("done failed later", "Sign in first.", false, true)
    );
    blocked.first_run = None;
    assert_eq!(shown(&model, &blocked, &page("idle", false, &[])), None);
}
