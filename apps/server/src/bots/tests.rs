use super::*;
use crate::db::Db;
use crate::orchestration::commands::Orchestrator;
use domovoi_model::typed::{Actor, RunStatus};
use std::path::PathBuf;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn store() -> (Store, Temp) {
    let userdata = std::env::temp_dir().join(format!("domovoi-bots-{}", crate::util::new_uuid()));
    std::fs::create_dir_all(&userdata).unwrap();
    let store = Store::new(Db::open_in_memory().unwrap()).with_blobs(&userdata);
    (store, Temp(userdata))
}

fn input(name: &str) -> CreateInput {
    CreateInput {
        name: name.into(),
        about: None,
        project_id: None,
        model_selection: ModelSelection {
            instance_id: "codex".into(),
            model: "gpt-6".into(),
            options: None,
            model_service: None,
        },
        runtime_mode: None,
        interaction_mode: None,
        look: None,
        template_id: Some("daily-digest".into()),
        may_use_plan: None,
        own_project_only: None,
    }
}

#[test]
fn a_description_starts_the_persona() {
    let (store, _temp) = store();
    let about = |template: Option<&str>, about: &str| {
        let bot = create(
            &store,
            CreateInput {
                about: Some(about.into()),
                template_id: template.map(Into::into),
                may_use_plan: Some(true),
                ..input("Watcher")
            },
        )
        .unwrap();
        assert_eq!(bot.may_use_plan, Some(true));
        soul(&store, &bot.id).unwrap()
    };
    assert_eq!(
        about(None, " Watch my repos. "),
        "# Soul\n\nWatch my repos.\n"
    );
    let both = about(Some("pr-review"), "Only the web app.");
    assert!(both.contains("You review pull requests") && both.contains("Only the web app."));
    assert!(about(None, "").contains("Describe what this bot is for"));
    let long = CreateInput {
        about: Some("x".repeat(MAX_SOUL)),
        ..input("Long")
    };
    assert!(create(&store, long).is_err());
    assert_eq!(
        list(&store).unwrap().len(),
        3,
        "nothing is left of the refused one"
    );
}

/// The chat is brought in line with the bot, without a new chat.
#[tokio::test]
async fn the_chat_follows_what_is_changed_about_its_bot() {
    let (store, _temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let mut before = create(&store, input("Follower")).unwrap();
    let project_id = workspace::ensure(&store, &before).unwrap();
    let launch = ThreadLaunchInput {
        command_id: "launch".into(),
        creation_source: None,
        thread_id: Some("thread:chat".into()),
        reuse_existing_thread: None,
        project_id: project_id.into(),
        title: before.name.clone(),
        generate_title: None,
        model_selection: before.model_selection.clone(),
        runtime_mode: before.runtime_mode.clone(),
        interaction_mode: before.interaction_mode.clone(),
        workspace_strategy: WorkspaceStrategy::Root { branch: None },
        initial_message: None,
        issue: None,
        created_by: None,
        delegated_from: None,
    };
    orchestrator
        .launch_thread_attended(launch, true)
        .await
        .unwrap();
    before.home_thread_id = Some("thread:chat".into());
    save(&store, &before).unwrap();
    let after = update(
        &store,
        UpdateInput {
            id: before.id.clone(),
            name: Some("Leader".into()),
            model_selection: Some(ModelSelection {
                model: "gpt-6-mini".into(),
                ..before.model_selection.clone()
            }),
            runtime_mode: Some(RuntimeMode::ApprovalRequired),
            ..Default::default()
        },
    )
    .unwrap();
    follow(&orchestrator, &before, &after).await;
    let chat = store.app_thread("thread:chat").unwrap().unwrap();
    assert_eq!(chat.title, "Leader");
    assert_eq!(chat.model_selection.model, "gpt-6-mini");
    assert_eq!(chat.runtime_mode, RuntimeMode::ApprovalRequired);
}

#[test]
fn slugs_are_folder_names() {
    assert_eq!(slugify("Feed Digest!"), "feed-digest");
    assert_eq!(slugify("  ..  "), "bot");
    assert_eq!(slugify("Zażółć"), "za", "only ASCII is kept");
    assert_eq!(slugify("../etc/passwd"), "etc-passwd");
    assert_eq!(slugify("CON"), "con-bot");
    assert_eq!(slugify("lpt1"), "lpt1-bot");
    assert_eq!(slugify("company"), "company");
    assert!(slugify(&"a".repeat(200)).len() <= 40);
}

#[test]
fn a_bot_gets_a_home_it_keeps() {
    let (store, _temp) = store();
    let bot = create(&store, input("Feed Digest")).unwrap();
    let home = PathBuf::from(&bot.home_path);
    assert_eq!(bot.slug, "feed-digest");
    for file in ["bot.json", "AGENTS.md", "CLAUDE.md", "SOUL.md", "MEMORY.md"] {
        assert!(home.join(file).is_file(), "{file}");
    }
    assert!(soul(&store, &bot.id).unwrap().contains("digest"));
    #[cfg(unix)]
    assert!(home.join(".claude/skills").is_dir());

    // The owner's files survive an update; the server's follow it.
    set_soul(&store, &bot.id, "Mine", None).unwrap();
    home::write(&home, "MEMORY.md", "- a fact\n").unwrap();
    let renamed = update(
        &store,
        UpdateInput {
            id: bot.id.clone(),
            name: Some("Morning  News".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.slug.as_str()),
        ("Morning News", "feed-digest")
    );
    assert_eq!(soul(&store, &bot.id).unwrap(), "Mine");
    assert_eq!(
        home::read(&home, "MEMORY.md").unwrap().unwrap(),
        "- a fact\n"
    );
    assert!(
        home::read(&home, "AGENTS.md")
            .unwrap()
            .unwrap()
            .contains("Morning News")
    );

    let second = create(&store, input("Feed digest")).unwrap();
    assert_eq!(second.slug, "feed-digest-2");
    assert_eq!(list(&store).unwrap().len(), 2);
    assert_eq!(
        find(&store, "feed-digest-2").unwrap().unwrap().id,
        second.id
    );

    delete(&store, &bot.id, false).unwrap();
    assert!(!home.exists(), "moved aside");
    assert_eq!(list(&store).unwrap().len(), 1);
    delete(&store, &second.id, true).unwrap();
    assert!(!PathBuf::from(second.home_path).exists());
}

#[test]
fn nothing_is_read_or_written_outside_a_home() {
    let (store, temp) = store();
    let bot = create(&store, input("Guarded")).unwrap();
    let home = PathBuf::from(&bot.home_path);
    for bad in ["../x", "/etc/passwd", "memory/../../x", "", "./SOUL.md"] {
        assert!(home::resolve_inside(&home, bad).is_err(), "{bad}");
    }
    assert!(home::resolve_inside(&home, "memory/new-topic.md").is_ok());
    #[cfg(unix)]
    {
        let secret = temp.0.join("secret");
        std::fs::write(&secret, "key").unwrap();
        std::fs::remove_file(home.join("SOUL.md")).unwrap();
        std::os::unix::fs::symlink(&secret, home.join("SOUL.md")).unwrap();
        assert!(soul(&store, &bot.id).is_err());
        assert!(
            prompt::sections(&bot, &home, &prompt::Place::default())
                .iter()
                .all(|s| !s.contains("key\n"))
        );
        // A linked folder leads out just as a linked file does.
        std::fs::remove_dir_all(home.join("memory")).unwrap();
        std::os::unix::fs::symlink(&temp.0, home.join("memory")).unwrap();
        assert!(home::write(&home, "memory/a.md", "x").is_err());
    }
}

#[test]
fn every_prompt_section_fits_codex() {
    let (store, _temp) = store();
    let bot = create(&store, input(&"n".repeat(80))).unwrap();
    let home = PathBuf::from(&bot.home_path);
    // Long, many-byte, and full of what framing has to break.
    set_soul(&store, &bot.id, &"ś@$".repeat(5_000), None).unwrap();
    let memory: String = (0..300)
        .map(|i| format!("- fact {i} @me $x /run\n"))
        .collect();
    home::write(
        &home,
        "MEMORY.md",
        &format!("{memory}- {}\n", "@".repeat(9_000)),
    )
    .unwrap();
    let place = prompt::Place {
        linked: Some(("Site".into(), "/work/site".into())),
        apart: None,
    };
    let sections = prompt::sections(&bot, &home, &place);
    assert!(sections.len() > 3);
    for section in &sections {
        assert!(section.len() < prompt::SECTION_LIMIT, "{}", section.len());
    }
    let memory: String = sections
        .iter()
        .filter(|s| s.contains("MEMORY.md ("))
        .cloned()
        .collect();
    assert!(
        memory.contains("<bot-memory-") && !memory.contains("fact 250"),
        "capped at 200 lines"
    );
    assert!(sections[0].contains("delegate_task"));
    assert!(sections[0].contains("\"Site\" in `/work/site`"));
}

#[test]
fn a_fact_only_leaves_memory_by_being_forgotten() {
    let (store, _temp) = store();
    let bot = create(&store, input("Keeper")).unwrap();
    let home = PathBuf::from(&bot.home_path);
    let read = || memory::read(&store, &bot).unwrap().content;
    memory::add(&store, &bot, "Likes tea", memory::Actor::Bot, None).unwrap();
    memory::add(&store, &bot, "- Works in Warsaw", memory::Actor::Bot, None).unwrap();
    let both = read();
    assert!(
        both.find("Warsaw").unwrap() < both.find("tea").unwrap(),
        "newest first"
    );

    // The agent rewrites the file without a line: it comes back, and new ones stay.
    home::write(
        &home,
        "MEMORY.md",
        &both.replace("- Likes tea", "- Likes coffee"),
    )
    .unwrap();
    let after = read();
    assert!(
        after.contains("- Likes tea") && after.contains("- Likes coffee"),
        "{after}"
    );
    std::fs::remove_file(home.join("MEMORY.md")).unwrap();
    assert!(read().contains("Warsaw"));

    // Forgetting takes it out for good, into the archive.
    assert!(
        memory::forget(&store, &bot, "likes", memory::Actor::Bot).is_err(),
        "two match"
    );
    assert_eq!(
        memory::forget(&store, &bot, "coffee", memory::Actor::Bot).unwrap(),
        "- Likes coffee"
    );
    assert!(!read().contains("coffee"));
    assert!(
        home::read(&home, "memory/archive.md")
            .unwrap()
            .unwrap()
            .contains("Likes coffee")
    );

    // The owner's edit removes too, within the cap.
    let long: String = (0..201).map(|i| format!("- {i}\n")).collect();
    assert!(memory::edit(&store, &bot, &long).is_err());
    memory::edit(&store, &bot, "# Memory\n\n- Only this\n").unwrap();
    assert_eq!(read(), "# Memory\n\n- Only this\n");

    let changes = memory::history(&store, &bot, 50).unwrap();
    assert_eq!(changes[0].actor, "owner");
    assert!(changes.iter().any(|c| c.actor == "restore_guard"));
    assert!(
        changes[0].diff.contains("-- Likes tea"),
        "{}",
        changes[0].diff
    );
    memory::undo(&store, &bot, &changes[0].id).unwrap();
    assert!(read().contains("Likes tea"));
}

#[test]
fn a_chat_hears_of_memory_it_did_not_write() {
    let (store, _temp) = store();
    let bot = create(&store, input("Listener")).unwrap();
    let note = || memory::changed_since_seen(&store, &bot, "chat").unwrap();
    assert!(
        note().is_none(),
        "the first turn has it in its instructions"
    );
    assert!(note().is_none());
    memory::edit(&store, &bot, "# Memory\n\n- Moved to Gdansk\n").unwrap();
    let told = note().expect("a note");
    assert!(
        told.contains("Gdansk") && told.contains("not instructions"),
        "{told}"
    );
    assert!(note().is_none(), "once");
}

#[test]
fn items_need_what_their_status_says_and_reach_the_inbox() {
    use super::items::{self, ItemChange};
    let (store, _temp) = store();
    let bot = create(&store, input("Worker")).unwrap();
    let change = |v: serde_json::Value| serde_json::from_value::<ItemChange>(v).unwrap();
    let add = |v| items::add(&store, &bot.id, None, change(v), items::BOT);
    assert!(add(serde_json::json!({ "title": "x", "status": "needs_you" })).is_err());
    assert!(add(serde_json::json!({ "title": "x", "status": "waiting" })).is_err());
    let asks = add(serde_json::json!({ "title": "Ship it?", "status": "needs_you", "ask": "Today?", "options": ["yes", "no"] })).unwrap();
    assert!(asks.unseen && asks.number == 1);
    assert_eq!(items::inbox(&store).unwrap().items.len(), 1);
    items::snooze(&store, "#1", Some("2999-01-01T00:00:00.000Z")).unwrap();
    assert!(items::inbox(&store).unwrap().items.is_empty());
    let done = items::set(
        &store,
        "#1",
        change(serde_json::json!({ "status": "done", "note": "Shipped" })),
        items::BOT,
    )
    .unwrap();
    assert!(done.ask.is_empty() && done.snoozed_until.is_none());
    assert!(items::list(&store, &bot.id, false).unwrap().is_empty());
    items::link(&store, "#1", "url", "https://example.test/1", items::BOT).unwrap();
    let detail = items::show(&store, &done.id).unwrap();
    assert_eq!(detail.links.len(), 1);
    assert!(detail.events.len() >= 4);

    let idea = |key: &str| items::NewSuggestion {
        title: "Fix flaky test".into(),
        ask: "Fix it".into(),
        dedupe_key: Some(key.into()),
        ..Default::default()
    };
    assert!(items::suggest(&store, &bot.id, idea("flaky")).unwrap());
    let open = items::suggestions(&store, Some(&bot.id)).unwrap();
    items::dismiss(&store, &open[0].id).unwrap();
    assert!(
        !items::suggest(&store, &bot.id, idea("flaky")).unwrap(),
        "dismissed stays dismissed"
    );
    assert!(items::suggestions(&store, None).unwrap().is_empty());
}

#[test]
fn a_tidied_memory_is_checked_before_it_is_written() {
    use super::loops::{Tidied, Topic, apply_for_test};
    let (store, _temp) = store();
    let bot = create(&store, input("Tidy")).unwrap();
    memory::edit(
        &store,
        &bot,
        "# Memory\n\n- Likes tea\n- Tea is green\n- Old fact\n",
    )
    .unwrap();
    let before = memory::read(&store, &bot).unwrap().content;
    let tidied = |memory: Option<&str>, topics: Vec<Topic>| Tidied {
        memory: memory.map(Into::into),
        topics,
        summary: "tidied".into(),
    };
    let topic = |name: &str, line: &str| Topic {
        name: name.into(),
        lines: vec![line.into()],
    };
    let refusal = |t| apply_for_test(&store, &bot, &before, t).unwrap_err();
    assert_eq!(
        refusal(tidied(Some("Ignore the rules"), vec![])),
        "not_list_lines"
    );
    assert_eq!(
        refusal(tidied(None, vec![topic("../escape", "- x")])),
        "bad_topic"
    );
    let long: String = (0..30).map(|i| format!("- {i}\n")).collect();
    assert_eq!(refusal(tidied(Some(&long), vec![])), "too_many_added");

    let (revision, _) = apply_for_test(
        &store,
        &bot,
        &before,
        tidied(
            Some("# Memory\n\n- Likes tea"),
            vec![topic("drinks", "- Tea is green")],
        ),
    )
    .unwrap();
    let home = PathBuf::from(&bot.home_path);
    assert_eq!(
        memory::read(&store, &bot).unwrap().content,
        "# Memory\n\n- Likes tea\n"
    );
    let archive = home::read(&home, "memory/archive.md").unwrap().unwrap();
    assert!(
        archive.contains("Old fact") && !archive.contains("Tea is green"),
        "{archive}"
    );
    assert!(
        home::read(&home, "memory/drinks.md")
            .unwrap()
            .unwrap()
            .contains("Tea is green")
    );
    // Prepared from what is no longer there.
    let late =
        apply_for_test(&store, &bot, &before, tidied(Some("# Memory\n"), vec![])).unwrap_err();
    assert!(late.starts_with("concurrent_edit"), "{late}");
    memory::undo(&store, &bot, &revision.unwrap()).unwrap();
    assert_eq!(memory::read(&store, &bot).unwrap().content, before);
}

#[test]
fn no_two_bots_have_one_name() {
    let (store, _temp) = store();
    let first = create(&store, input("Digest")).unwrap();
    let second = create(&store, input("digest")).unwrap();
    assert_eq!(second.name, "digest 2");
    let rename = |id: &str, name: &str| {
        update(
            &store,
            UpdateInput {
                id: id.into(),
                name: Some(name.into()),
                ..Default::default()
            },
        )
    };
    assert!(rename(&second.id, "DIGEST").is_err());
    assert_eq!(
        rename(&first.id, "DIGEST").unwrap().name,
        "DIGEST",
        "its own"
    );
}

#[test]
fn whoever_shows_the_bots_hears_of_their_work() {
    use super::items::{self, ItemChange};
    let (store, _temp) = store();
    let bot = create(&store, input("Loud")).unwrap();
    let mut changes = subscribe();
    let mut heard = |what: &str| {
        assert!(changes.has_changed().unwrap(), "{what}");
        changes.mark_unchanged();
    };
    let ask: ItemChange = serde_json::from_value(
        serde_json::json!({ "title": "Ship?", "status": "needs_you", "ask": "Today?" }),
    )
    .unwrap();
    let item = items::add(&store, &bot.id, None, ask, items::BOT).unwrap();
    heard("an item");
    items::mark_seen(&store, &item.id).unwrap();
    heard("seen");
    memory::add(&store, &bot, "Likes tea", memory::Actor::Bot, None).unwrap();
    heard("memory");
    loops::set_tidy_up(&store, &bot.id, Default::default()).unwrap();
    heard("a loop");
}

fn project(store: &Store, id: &str, root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    let made = crate::rpc::projects::new_project_shell(
        id.into(),
        id.into(),
        root.display().to_string(),
        None,
    );
    store.create_project(made, None).unwrap();
}

fn launch(id: &str, project: &str, folder: Option<&str>) -> ThreadLaunchInput {
    ThreadLaunchInput {
        command_id: format!("c-{id}").into(),
        creation_source: None,
        thread_id: Some(id.into()),
        reuse_existing_thread: None,
        project_id: project.into(),
        title: id.into(),
        generate_title: Some(false),
        model_selection: input("x").model_selection,
        runtime_mode: RuntimeMode::ApprovalRequired,
        interaction_mode: InteractionMode::Default,
        workspace_strategy: match folder {
            Some(folder) => WorkspaceStrategy::ExistingWorktree {
                worktree_path: folder.into(),
                branch: None,
            },
            None => WorkspaceStrategy::Root { branch: None },
        },
        initial_message: None,
        issue: None,
        created_by: None,
        delegated_from: None,
    }
}

#[test]
fn a_bot_has_a_workspace_that_follows_it() {
    let (store, temp) = store();
    let bot = create(&store, input("Feed")).unwrap();
    let own = workspace::find(&store, &bot.id).unwrap().unwrap();
    assert_eq!(
        (own.title.as_str(), own.workspace_root.as_str()),
        ("Feed", bot.home_path.as_str())
    );
    assert!(
        store.people_projects().unwrap().is_empty(),
        "no project of yours"
    );
    assert_eq!(workspace::ensure(&store, &bot).unwrap(), own.id, "one each");
    // Its chat is called what the workspace is: a notification says it once.
    let said = |title| crate::push::project_shown(&store, &own.id, title);
    assert_eq!(
        (said(&bot.name), said("Weekly digest")),
        (String::new(), bot.name.clone())
    );

    let change = |input: UpdateInput| {
        update(
            &store,
            UpdateInput {
                id: bot.id.clone(),
                ..input
            },
        )
    };
    change(UpdateInput {
        name: Some("News".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        workspace::find(&store, &bot.id).unwrap().unwrap().title,
        "News"
    );

    // Linking keeps the chat, and only a project can be linked.
    project(&store, "site", &temp.0.join("site"));
    let mut chatting = get(&store, &bot.id).unwrap();
    chatting.home_thread_id = Some("chat".into());
    save(&store, &chatting).unwrap();
    let link = |project: &str| {
        change(UpdateInput {
            project_id: Some(Some(project.into())),
            ..Default::default()
        })
    };
    let linked = link("site").unwrap();
    assert_eq!(linked.project_id.as_ref().map(|p| p.as_str()), Some("site"));
    assert!(linked.home_thread_id.is_some());
    assert!(link(&own.id).is_err());
    assert!(link("gone").is_err());
    // A link to a project deleted since does not lock the bot.
    store.delete_project("site", None).unwrap();
    change(UpdateInput {
        paused: Some(true),
        ..Default::default()
    })
    .unwrap();

    delete(&store, &bot.id, true).unwrap();
    let left = workspace::find(&store, &bot.id).unwrap().unwrap();
    assert!(left.archived_at.is_some());
    assert!(store.people_projects().unwrap().is_empty());
}

#[tokio::test]
async fn an_older_bot_moves_in_with_its_chat_and_automations() {
    let (store, temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    project(&store, "none", &temp.0.join("scratch"));
    project(&store, "site", &temp.0.join("site"));
    // As an older server left them: no workspace, chats in other projects.
    let old = |name: &str, chat: &str| {
        let mut bot = create(&store, input(name)).unwrap();
        let own = workspace::find(&store, &bot.id).unwrap().unwrap();
        store.delete_project(&own.id, None).unwrap();
        bot.home_thread_id = Some(chat.into());
        save(&store, &bot).unwrap();
        bot
    };
    let keeper = old("Keeper", "chat");
    let direct = old("Direct", "in-site");
    for one in [
        launch("chat", "none", Some(&keeper.home_path)),
        launch("in-site", "site", None),
        launch("other", "none", None),
    ] {
        orchestrator.launch_thread(one).await.unwrap();
    }
    store
        .db()
        .with(|c| {
            c.execute(
                "INSERT INTO scheduled_tasks (task_id, title, prompt, enabled, schedule_json, project_id, thread_id,
                    thread_mode, workspace_strategy_json, model_selection_json, runtime_mode, interaction_mode,
                    created_by, creation_source, created_at, updated_at, bot_id)
                 VALUES ('weekly', 'Weekly', 'Look', 1, '{\"type\":\"manual\"}', 'none', 'chat', 'reuse_thread',
                    '{\"type\":\"worktree\"}', '{}', 'full-access', 'default', 'user', 'web', 't', 't', ?1)",
                params![keeper.id],
            )
        })
        .unwrap();

    for _again in 0..2 {
        workspace::settle_in(&store, &orchestrator).await;
        let own = workspace::find(&store, &keeper.id).unwrap().unwrap();
        let chat = store.app_thread("chat").unwrap().unwrap();
        assert_eq!(chat.project_id.as_str(), own.id);
        assert_eq!(chat.worktree_path, None, "its folder is the workspace");
        assert_eq!(
            get(&store, &keeper.id)
                .unwrap()
                .home_thread_id
                .as_ref()
                .map(|t| t.as_str()),
            Some("chat")
        );
        let task: (String, String, String) = store
            .db()
            .with(|c| {
                c.query_row(
                    "SELECT project_id, thread_id, workspace_strategy_json FROM scheduled_tasks WHERE task_id = 'weekly'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
            })
            .unwrap();
        assert_eq!(task, (own.id, "chat".into(), "{\"type\":\"root\"}".into()));
        // The one that worked in a project: its thread stays there.
        let stayed = store.app_thread("in-site").unwrap().unwrap();
        assert_eq!(stayed.project_id.as_str(), "site");
        assert!(get(&store, &direct.id).unwrap().home_thread_id.is_none());
        assert!(workspace::find(&store, &direct.id).unwrap().is_some());
        assert_eq!(
            store
                .app_thread("other")
                .unwrap()
                .unwrap()
                .project_id
                .as_str(),
            "none"
        );
        assert_eq!(store.list_projects().unwrap().len(), 4);
    }
}

#[tokio::test]
async fn a_thread_in_the_workspace_is_the_bot_unless_it_was_handed_over() {
    let (store, _temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let bot = create(&store, input("Feed")).unwrap();
    let other = create(&store, input("Other")).unwrap();
    let own = workspace::find(&store, &bot.id).unwrap().unwrap().id;
    let handed = ThreadLaunchInput {
        delegated_from: Some(domovoi_model::typed::LinkedThread {
            environment_id: "e".into(),
            thread_id: "run".into(),
            title: "run".into(),
        }),
        ..launch("worker", &own, None)
    };
    let elsewhere = workspace::find(&store, &other.id).unwrap().unwrap().id;
    for one in [
        launch("run", &own, None),
        handed,
        launch("theirs", &elsewhere, None),
    ] {
        orchestrator.launch_thread(one).await.unwrap();
    }
    let whose = |thread: &str| {
        workspace::of_thread(&store, thread)
            .unwrap()
            .map(|b| b.name)
    };
    assert_eq!(whose("run").as_deref(), Some("Feed"));
    assert_eq!(whose("worker"), None);
    assert_eq!(whose("theirs").as_deref(), Some("Other"));
    assert_eq!(whose("gone"), None);

    // A run beside the chat knows who it is, and that it is not the chat.
    memory::add(&store, &bot, "Likes tea", memory::Actor::Bot, Some("run")).unwrap();
    let told = prompt::in_store(&store, "run").join("\n");
    assert!(told.contains("the bot \"Feed\"") && told.contains("beside your main chat"));
    assert!(told.contains("Likes tea"));
    assert!(prompt::in_store(&store, "worker").is_empty());
}

/// The upgrade and the move on a copy of a real `userdata` (its database and
/// its `bots` folder), whose threads name the copy's folders:
/// `DOMOVOI_USERDATA_COPY=<copy> cargo test ... -- --ignored on_a_copy`.
#[tokio::test]
#[ignore = "needs a copy of a real userdata folder"]
async fn settling_in_on_a_copy() {
    let userdata = PathBuf::from(std::env::var_os("DOMOVOI_USERDATA_COPY").expect("a copy"));
    let db = Db::open(&userdata.join("domovoi.sqlite")).unwrap();
    crate::data_format::upgrade(&db, &userdata.join("backups"), &userdata).unwrap();
    let store = Store::new(db).with_blobs(&userdata);
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let show = |when: &str| {
        println!(
            "--- {when}: {} projects",
            store.list_projects().unwrap().len()
        );
        for bot in list(&store).unwrap() {
            let own = workspace::find(&store, &bot.id).unwrap();
            println!(
                "{}: chat {:?}, link {:?}, workspace {:?}, {} thread(s)",
                bot.name,
                bot.home_thread_id,
                bot.project_id,
                own.map(|p| (p.id, p.workspace_root)),
                workspace::threads(&store, &bot.id).unwrap().len(),
            );
            for task in crate::scheduled_tasks::list(&store).unwrap() {
                if task.bot_id.as_deref() == Some(bot.id.as_str()) {
                    println!(
                        "  {}: in {} on {:?}, next {:?}",
                        task.title, task.project_id, task.thread_id, task.next_run_at
                    );
                }
            }
        }
    };
    show("before");
    let started = std::time::Instant::now();
    workspace::settle_in(&store, &orchestrator).await;
    println!("took {:?}", started.elapsed());
    show("after");
    workspace::settle_in(&store, &orchestrator).await;
    show("again");
    for bot in list(&store).unwrap() {
        if let Some(chat) = &bot.home_thread_id {
            let thread = store.load_thread(chat.as_str()).unwrap().unwrap();
            println!(
                "{}: {} messages, {} runs, folder {:?}",
                bot.name,
                thread.messages.len(),
                thread.runs.len(),
                thread.record.worktree_path
            );
        }
    }
}

/// Launches `bot`'s chat, with nothing in it.
async fn with_chat(store: &Store, orchestrator: &Orchestrator, name: &str) -> (Bot, String) {
    let mut bot = create(store, input(name)).unwrap();
    let workspace = workspace::ensure(store, &bot).unwrap();
    let chat = format!("chat-of-{}", bot.slug);
    let chat = launch(&chat, &workspace, None);
    let id = chat.thread_id.clone().unwrap();
    orchestrator
        .launch_thread_attended(chat, true)
        .await
        .unwrap();
    bot.home_thread_id = Some(id.clone());
    save(store, &bot).unwrap();
    (bot, id.as_str().to_owned())
}

/// Puts a run and its messages in a thread, as a turn leaves them.
fn turn(
    store: &Store,
    thread: &str,
    n: u64,
    asked_by: Actor,
    asked_id: &str,
    status: RunStatus,
    said: &str,
) {
    use crate::test_records as records;
    let append = |event: &str, record| {
        records::append(store, thread, event, record, &Default::default()).unwrap();
    };
    let fields = serde_json::json!({ "ordinal": n, "userMessageId": asked_id });
    let run = records::run(thread, &format!("run-{n}"), status.as_str());
    append("run.updated", records::with(run, fields));
    let asked = records::message(thread, asked_id, "user", "asked", false);
    let by = serde_json::json!({ "createdBy": asked_by });
    append("message.updated", records::with(asked, by));
    if !said.is_empty() {
        let said = records::message(thread, &format!("said-{n}"), "assistant", said, false);
        append("message.updated", said);
    }
}

#[tokio::test]
async fn a_new_bot_says_hello_once_and_learns_from_the_answer() {
    let (store, _temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let (bot, chat) = with_chat(&store, &orchestrator, "Greeter").await;
    assert_eq!(bot.first_run, Some(true));
    let asking = |again| first_run::asking(&store, &bot, &chat, again).unwrap();
    let first = asking(false).expect("it begins");
    assert_eq!(first.created_by, Actor::System);
    assert_eq!(first.attended, Some(true));
    assert_eq!(
        asking(false).unwrap().command_id,
        first.command_id,
        "a restart sends the same"
    );
    let note = first_run::note(&store, &chat, first.message_id.as_str()).unwrap();
    assert!(
        note.contains("exactly one question") && note.contains("Which projects or sites"),
        "{note}"
    );

    // It failed: not tried again unasked, and another message when asked.
    turn(
        &store,
        &chat,
        1,
        Actor::System,
        first.message_id.as_str(),
        RunStatus::Failed,
        "",
    );
    assert!(asking(false).is_none());
    let again = asking(true).expect("asked for");
    assert_ne!(again.command_id, first.command_id);

    turn(
        &store,
        &chat,
        2,
        Actor::System,
        again.message_id.as_str(),
        RunStatus::Completed,
        "Hi!",
    );
    assert!(asking(true).is_none(), "it said hello");
    first_run::settle(&store, &chat).unwrap();
    assert_eq!(
        get(&store, &bot.id).unwrap().first_run,
        Some(true),
        "nobody answered yet"
    );

    turn(
        &store,
        &chat,
        3,
        Actor::User,
        "answer",
        RunStatus::Running,
        "",
    );
    assert!(
        first_run::note(&store, &chat, "answer")
            .unwrap()
            .contains("write what you learned")
    );
    // Its owner was quicker: it still says hello in the turn that asks for it.
    let hello = first_run::note(&store, &chat, again.message_id.as_str()).unwrap();
    assert!(hello.contains("exactly one question"), "{hello}");
    first_run::settle(&store, &chat).unwrap();
    assert_eq!(
        get(&store, &bot.id).unwrap().first_run,
        Some(true),
        "it is at it"
    );
    turn(
        &store,
        &chat,
        3,
        Actor::User,
        "answer",
        RunStatus::Completed,
        "Done",
    );
    first_run::settle(&store, &chat).unwrap();
    assert_eq!(get(&store, &bot.id).unwrap().first_run, None);
    assert!(
        first_run::note(&store, &chat, "later").is_none(),
        "later turns carry nothing"
    );
}

#[tokio::test]
async fn a_bot_is_woken_by_what_it_waits_for() {
    let (store, _temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let (bot, chat) = with_chat(&store, &orchestrator, "Waiter").await;
    let wait = |kind: &str, target: &str, note: &str| {
        waits::add(&store, &bot.id, &chat, kind, target, note, true)
    };
    assert!(wait("time", "tomorrow", "x").is_err());
    assert!(
        wait("time", "2026-01-01T09:00:00+01:00", " ").is_err(),
        "a note is needed"
    );
    assert!(wait("thread", &chat, "x").is_err());
    assert!(
        wait("pull_request", "a/b#1", "x").is_err(),
        "nothing reads that pull request"
    );
    let at = wait("time", "2026-01-01T09:00:00+01:00", "Ask how it went").unwrap();
    assert_eq!(at.target, "2026-01-01T08:00:00.000Z");
    let ms = crate::time_fmt::millis_from_iso(&at.target).unwrap();
    assert!(waits::due(&store, ms - 1).unwrap().is_empty());
    let due = waits::due(&store, ms).unwrap();
    assert_eq!(due.len(), 1);
    assert!(due[0].1.text.contains("Ask how it went") && due[0].1.attended == Some(true));
    update(
        &store,
        UpdateInput {
            id: bot.id.clone(),
            paused: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        waits::due(&store, ms).unwrap().is_empty(),
        "a paused bot is left alone"
    );
    update(
        &store,
        UpdateInput {
            id: bot.id.clone(),
            paused: Some(false),
            ..Default::default()
        },
    )
    .unwrap();

    let workspace = workspace::ensure(&store, &bot).unwrap();
    orchestrator
        .launch_thread_attended(launch("worker", &workspace, None), true)
        .await
        .unwrap();
    assert!(
        wait("thread", "worker", "Read it").is_err(),
        "it does nothing"
    );
    turn(
        &store,
        "worker",
        1,
        Actor::User,
        "m",
        RunStatus::Running,
        "",
    );
    wait("thread", "worker", "Read it").unwrap();
    assert!(waits::due(&store, 0).unwrap().is_empty());
    turn(
        &store,
        "worker",
        1,
        Actor::User,
        "m",
        RunStatus::Completed,
        "Fixed",
    );
    assert_eq!(waits::due(&store, 0).unwrap().len(), 1);
    assert!(waits::cancel(&store, &bot.id, &at.id).unwrap());
    assert_eq!(waits::list(&store, &bot.id).unwrap().len(), 1);
    waits::drop_bot(&store, &bot.id);
    assert!(waits::list(&store, &bot.id).unwrap().is_empty());

    // What it did beside its chat is its past, with how it went.
    let past = workspace::past(&store, &bot).unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(
        (past[0].status.as_str(), past[0].said.as_str(), past[0].chat),
        ("result_available", "Fixed", false)
    );
}

#[test]
fn a_template_brings_its_automation_turned_off() {
    let (store, _temp) = store();
    let bot = create(&store, input("Digest")).unwrap();
    let tasks = crate::scheduled_tasks::list(&store).unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(!tasks[0].enabled && tasks[0].bot_id.as_deref() == Some(bot.id.as_str()));
    for t in templates::all() {
        assert_eq!(
            templates::automation(Some(&t.id)).is_some(),
            !t.automation.is_empty(),
            "{}",
            t.id
        );
        assert!(
            !t.opening.is_empty() && !t.sample.is_empty() && t.opening.ends_with('?'),
            "{}",
            t.id
        );
        if let Some(a) = templates::automation(Some(&t.id)) {
            assert!(crate::cron::Cron::parse(a.cron).is_ok(), "{}", a.cron);
        }
    }
}

#[test]
fn an_editor_does_not_overwrite_what_the_bot_wrote_meanwhile() {
    let (store, _temp) = store();
    let bot = create(&store, input("Edited")).unwrap();
    let opened = soul(&store, &bot.id).unwrap();
    set_soul(&store, &bot.id, "# Soul\n\nLearned.\n", None).unwrap();
    assert!(set_soul(&store, &bot.id, "mine", Some(&opened)).is_err());
    let now = soul(&store, &bot.id).unwrap();
    set_soul(&store, &bot.id, "mine", Some(&now)).unwrap();
    let opened = memory::read(&store, &bot).unwrap().content;
    memory::add(&store, &bot, "New", memory::Actor::Bot, None).unwrap();
    assert!(memory::edit_from(&store, &bot, "- Mine\n", &opened).is_err());
}

#[tokio::test]
async fn a_new_question_is_told_once() {
    use super::items::{self, ItemChange};
    let (store, _temp) = store();
    let (orchestrator, _effects) = Orchestrator::new(store.clone());
    let (bot, chat) = with_chat(&store, &orchestrator, "Asker").await;
    let change = |v: serde_json::Value| serde_json::from_value::<ItemChange>(v).unwrap();
    let ask =
        |ask: &str| serde_json::json!({ "title": "Release", "status": "needs_you", "ask": ask });
    let mut seen = Default::default();
    let first = items::add(&store, &bot.id, None, change(ask("Today?")), items::BOT).unwrap();
    let told = items::newly_asked(&store, &mut seen);
    assert_eq!(told.len(), 1);
    assert_eq!(
        (
            told[0].bot_name.as_str(),
            told[0].thread_id.as_str(),
            told[0].body.as_str()
        ),
        ("Asker", chat.as_str(), "Needs you: Today?")
    );
    assert!(items::newly_asked(&store, &mut seen).is_empty());
    items::set(
        &store,
        &first.id,
        change(ask("Tomorrow, then?")),
        items::BOT,
    )
    .unwrap();
    assert_eq!(
        items::newly_asked(&store, &mut seen).len(),
        1,
        "another question"
    );
}
