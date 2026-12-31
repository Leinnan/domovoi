# Bots: comparison with Orca and polish plan

Written 2026-12-22 on `dev/bots` at `feb0f04`. Nothing here is implemented yet. Line numbers are from that commit, except in "How bot threads look today", which was read at `1aeadcc8`.

## Summary

The server side of bots is mostly there: a home folder, `SOUL.md`, a guarded memory, items, suggestions, automations. What lags is everything around it. A bot is created blind, starts silent, and then lives as an ordinary thread under "No project".

**Should a bot have a project?** No, not as the place it lives. Every bot should live in its own folder, always. That folder already exists (`~/.domovoi/userdata/bots/<slug>`), but the rest of the app does not know it: threads need a project, so a bot's chat is filed under "No project", or under the project you picked. A project should be an optional *link*, meaning "this is the code I usually mean", which can change at any time without losing the chat. This is also how Orca does it.

**Why you saw the wrong files.** It is a client bug, confirmed with a failing test. A new bot's chat is selected before the client has received the thread. The client does not know the folder yet, so it skips the refresh and keeps the last project's files, and nothing refreshes them later. Reopening the chat shows the right folder.

**Why you could not pick the agent.** The server accepts an agent and model on create. The clients never ask, and silently send the model of whichever thread is selected at that moment.

**Why bot threads look like threads without a project.** Because to the clients they are. Nothing in a thread's row or page says that it belongs to a bot, so every screen falls back to the project, which is "No project". The clients already receive each bot's chat id and picture when they connect, so this can be fixed early and without touching stored data.

The plan has ten stages. Stage 1 is small fixes worth shipping alone. Stage 2 makes bot threads look like bots. Stages 3 to 5 cover the other things you reported: a folder of its own, creation, and the first conversation. Stages 6 to 10 close the rest of the gap.

## How this was studied

| | Source | Limits |
|---|---|---|
| Orca 1.4.316 | The running app (sidebar, bot panel, settings, new-bot dialog, agent picker, templates), its shipped code and its bot folders | I did not create a bot, so the first-run screen is known from code only |
| Domovoi Mac | The running app and its source | None of note |
| Raven, iPhone, Android | Source | Not run |
| Domovoi server and core | Source, the live database (read only), and a test in a throwaway copy | None of note |

## Side by side

| | Orca | Domovoi today |
|---|---|---|
| Where bots appear | Their own section above Projects: picture, last line, time, unread, needs-you | A "Bots" button that opens a page. The chat sits among inactive threads with a generic icon |
| Create | Picture, name, "Who it is and what it does", computer, agent + model + effort + permissions, optional project link, template | Name, template name, project |
| After Create | Opens the chat | Stays on the list |
| First contact | The bot greets you, asks one question, does one small piece of work, then writes its own `SOUL.md` | An empty chat, and a `SOUL.md` with placeholder text |
| Where it works | Always its own folder. Files, terminal and tabs follow it | Its own folder, filed under "No project" |
| Project | Optional link, changeable | Fixed at creation. Changing it on the server silently starts a new chat |
| Other projects | Hands work to any project by name | Cannot see or reach other projects |
| Beside the chat | Items, project, automations with next run, connectors, chats, files | Ordinary thread panel. Nothing about the bot |
| Settings | Agent and model, permissions, project, upkeep, stale items, soul, memory, skills, tools, notifications | Name, permissions, "Does repository work itself", paused |
| Templates | Gallery by category with a sample, "What it does first" and what comes with it | Five names in a drop-down |
| Needs you | Badge in the sidebar, notification, answer buttons | A list on the Bots page, read only when the page opens |

Worth keeping from ours:

- **Safer default permissions.** Ours is Auto-accept edits; Orca's picker showed Full access as the default.
- **Guarded memory** with history and undo, and framing of remembered text as notes, not instructions.
- **Consent for the Claude plan** on unattended work.

Not worth copying: Orca shows a "Home Chat" row under every bot even when it is the only chat, and its settings list has more rows than most bots need.

## Findings

### Defects

These are wrong whatever design is chosen.

| # | What happens | Cause |
|---|---|---|
| D1 | The side panel shows another project's files in a new bot's chat | `BotAction::Chat` selects the thread as soon as the server answers. `refresh_context` returns early while the folder is unknown (`panel_data.rs:9`), and `ThreadUpdated` never retries it (`replies.rs:337`) |
| D2 | A bot gets a model nobody chose | `Create` uses `current_selection`, the selected thread's model (`bots.rs:156`) |
| D3 | Changing the bot's model would not change its chat, and changing the model in its chat does not change the bot | `bots::update` writes only the bot's row; the composer writes only the thread |
| D4 | "New Automation…" is disabled when there are no projects, and otherwise files a project-less bot's automation under the *first project in the list* | `BotsPage.swift:199-204`, `raven/desktop/bots.rs:367`. Android hides it |
| D5 | Runs in their own thread, and work begun from a suggestion, don't know they are the bot: no soul, no memory, no bot tools | Identity is matched on the home thread only (`bots/prompt.rs:121`, `mcp/bots.rs:162`) |
| D6 | A bot without a project can delegate only into "No project" | `delegate` always uses the caller's project (`mcp/tasks.rs:437`) |
| D7 | Bots without a project share one project, so they can read each other's chats and any other project-less thread | `Caller::peer` allows everything in the same project (`mcp/mod.rs:392`) |
| D8 | Bots without a project don't work at all when Domovoi's home is inside a Git repository | `scratch_project` refuses (`rpc/projects.rs:210`) |
| D9 | Deleting a bot leaves its chat behind, pointing at a folder that was moved to the trash | `bots::delete` does not touch the thread |
| D10 | Renaming a bot leaves its chat with the old name | `bots::update` |
| D11 | Changing project or "Does repository work itself" drops the current chat without a word | `bots::update`, line 437 |
| D12 | You can't allow a bot to use your Claude plan | `LetUsePlan` exists in the core; no client calls it |
| D13 | Items, suggestions and loop results go stale until the page is reopened | Only the bot list is streamed; items never signal a change |
| D14 | Two bots can have the same name | Nothing checks it |
| D15 | A project-less bot's chat offers "Make This Folder a Project", which always fails | All four clients show it for any "No project" thread with a folder. The server accepts only folders under its scratch root (`managed.rs:56`), and a bot's folder is not there |
| D16 | Archiving a bot's chat makes the next "Chat" start an empty one, without a word | `open_chat` replaces an archived thread (`bots/mod.rs`), and the ordinary thread menu offers Archive |

D7 matters more than it looks: a bot that reads the web can also read unrelated private chats.

### Seen in your bot

Andrzej shows three things that code alone does not:

- It runs on Antigravity with Gemini Helium, inherited from the thread that was open at the time (D2).
- Moving the run from 00:00 to 12:00 made it edit `SOUL.md`, `MEMORY.md` and `projects.md`, because it had copied the schedule into its notes. The schedule should live in one place.
- It showed you `scheduled-task:mcp-schedule:36f80a18-…` and a UTC timestamp. Nothing tells it not to.

### How bot threads look today

`ThreadRowView` and `ThreadPageView` have no field for a bot. This is what follows on each screen:

| Where | What a project-less bot's chat shows | Same on |
|---|---|---|
| Sidebar row | The "No project" icon, then "No project · model". Filed under Inactive once read, or inside the "No project" group | All clients |
| Header | "No project" under the title, with the model on Mac and Raven | All clients |
| Empty chat | A generic icon with "No project" as the headline | All clients |
| Composer | "Reply…", as anywhere | All (the text comes from the core) |
| Messages | An automation's prompt sits in a bubble on your side, as if you had typed it | All (`item_view` drops the author and the task) |
| Search | "No project · snippet" | All clients |
| Widgets, Live Activity, shortcuts | The project's name | iPhone, Android |
| Thread menu | Make a Project, Move to Project, Regenerate Title, Settle, Archive, Delete, Pull Request | All clients, with small differences |

A bot linked to a project is no better: its chat looks like any other thread of that project.

Giving bots their own workspace does not fix this by itself. The same screens would then print the bot's name twice, once as the project and once as the title.

### Experience

- **The Bots page is a settings form.** Chat, Settings and Delete are stacked with equal weight, and raw Markdown is shown for the persona and memory.
- **The words are ours, not yours.** "Does repository work itself", "SOUL.md", "Tidy up at (HH:MM)".
- **The chat has no sign of the bot.** The header says "No project · Antigravity · Gemini Helium" with a generic icon, and has no way to reach its settings or automations.
- **Nothing says what a bot is doing.** The list shows only a name: no last message, next run, failure or model.
- **A failed sign-in appears late,** on the first message or first unattended run.
- **Nothing in `docs/` explains bots.**

## Target design

### Where a bot lives

Each bot gets **a workspace of its own**: a project record with `bot_id` set, rooted at the bot's folder and hidden from every project list.

This is preferred to one shared "Bots" project because the app already scopes files, terminals, automations and agent tools by project. One workspace per bot makes all of them right at once, and it closes D7. The alternative, letting threads have no project, touches every client and the wire format for the same result.

Rules that follow:

- A thread in a bot's workspace is that bot, unless it was delegated. One function answers "whose thread is this?" for prompt, tools and views.
- The home chat, automation runs and suggestions all run in the workspace.
- The linked project is context: its name and path in the prompt, and the default target for delegated work. Changing it never starts a new chat.
- A bot's folder is never treated as part of a Git repository around it.
- "Does repository work itself" goes away. Work in code goes to a worker thread in that project, where you can review it like any other thread.

### Creating one

```
┌ New bot ──────────────────────────────────────┐
│  (◕‿◕)✎   Name                                │
│  ┌──────────────────────────────────────────┐ │
│  │ What should it do?                       │ │
│  └──────────────────────────────────────────┘ │
│  Agent        Claude · Opus 5.6 · High      ▾ │
│  Permissions  Auto-accept edits             ▾ │
│  + Link a project                             │
│                                               │
│  Templates…                 Cancel   Create   │
└───────────────────────────────────────────────┘
```

- **Agent** is the composer's own picker: provider, model, model service and options. It starts from your default model, not the open thread, and shows providers that are missing or signed out with the reason.
- For Claude on a subscription, one line says that unattended runs need an API key or your permission to use the plan, with the switch right there.
- The description becomes the first version of `SOUL.md`. It may be left empty; the first conversation then fills it.
- Create opens the chat. A second bot of the same name is offered as "Name 2".

### The first conversation

1. The chat opens with the bot's picture, "Runs on Claude Opus 5.6", and three steps: created, starting the agent, first message.
2. The server sends a hidden first turn. The bot answers with one greeting that ends in one question. It runs no commands and lists no features.
3. You answer. It does one small, read-only piece of that work and shows the result.
4. It writes what it learned to `SOUL.md`, and says so in one line. If the work repeats, it offers one automation.
5. First run ends. Later turns no longer carry these rules.

If the agent can't start, the same screen says why and offers **Sign in**, **Choose another agent** or **Try again**. Your description is kept.

### In the app

- **Sidebar:** a Bots section above the threads. See "What a bot thread looks like" for its rows.
- **Chat header:** clicking the picture or name opens the bot's panel.
- **Side panel:** a **Bot** tab next to Files, Agents and Terminal, with needs you, in progress, automations with next run and last result, suggestions, linked project.
- **Settings:** one page grouped as Agent (model, permissions, plan use, active), Work (project, automations, look for work, memory upkeep), About (persona, memory, skills), Notifications, and Delete at the end.
- **iPhone and Android:** Bots is a list like the sidebar section. The panel opens from the chat header.

### What a bot thread looks like

The rule: **a bot's thread is shown as someone you talk to, not as a piece of work in a project.** The picture and name come first, and the words "No project" never appear.

```
 Sidebar                          Chat
┌──────────────────────────────┐ ┌────────────────────────────────────────────┐
│ BOTS                       + │ │ (◕‿◕)  Andrzej                        ⋯    │
│ (◕‿◕) Andrzej             2m │ │        Idle · next run Fri 12:00 · Opus 5.6│
│       Found 3 new releases   │ ├────────────────────────────────────────────┤
│ (•_•) Maintainer           ● │ │        ── ⟳ Weekly digest · 12:00 ──       │
│       Needs you: which repo? │ │ (◕‿◕) Andrzej                              │
│                              │ │ Found 3 new releases this week…            │
│ INBOX                        │ │                                            │
│ ▣ Fix the login test      5m │ │                      Thanks, skip betas ◂  │
│   t5code · Opus 5.6          │ ├────────────────────────────────────────────┤
└──────────────────────────────┘ │ Message Andrzej…                           │
                                 └────────────────────────────────────────────┘
```

There are three kinds of thread, and they should not look the same:

| Kind | Where it is listed | How it looks |
|---|---|---|
| The bot's main chat | Bots section only | The full treatment below |
| A run or suggestion in its own thread | Under its bot | Bot's picture, the automation's name as title, its time and result |
| Work the bot handed to a project | In that project, as an ordinary thread | Ordinary row with the project's icon, and "from Andrzej" with a small picture. The header links back to the bot |

**Row.** The bot's picture replaces the project icon, with the status mark on it. The second line is one live line, first match wins: needs you, what it is doing, the last run's failure, the last message, the next run. Never the project or model. A paused bot is dimmed and says "Paused". Main chats never move to Inactive; the section has its own steady order.

**Header.** Picture, name, then state, next run and model. The linked project appears as a small chip only when there is one. No branch or worktree.

**Conversation.**
- The picture and name head each reply, once per turn, so it reads as a conversation. Steps and commands stay folded as today.
- What an automation, a suggestion or the first-run turn asked is a thin centred line with its name and time. Opening it shows the prompt. It is never a bubble on your side.
- A run that found nothing collapses to one quiet line, and several in a row become one: "3 quiet runs".
- A day divider separates days, since these chats last for months.
- No tinted background or special bubbles: the picture, the name and the quiet run lines carry it, and it stays readable in light and dark.

**Empty chat.** The large picture, the name, the one-line description and what it runs on. Stage 5 replaces this with the first-run screen.

**Composer.** "Message Andrzej…". The model shown is the bot's.

**Menu.** Only what makes sense for a bot: Bot settings, Automations, Pause, Mute, New chat, Side chat, Reveal folder, Copy id, Delete bot. "New chat" keeps the old one under earlier chats. Move, Make a Project, Regenerate Title, Settle, Archive, Merge Back and Pull Request are not offered on the main chat.

**Elsewhere.** Search, palette, `@` mentions, notifications, widgets, Live Activity, shortcuts and the window title use the bot's picture and name wherever they now use the project's. A notification says "Andrzej" and then what it needs.

Colour is never the only sign: rows are read out as "Andrzej, bot, needs you".

Words shown to people: "Persona" for the soul, "Memory", "Look for work", "Tidy memory". File names appear only next to "Open in Files".

## Stages

Built on 2026-12-22 on `dev/bots`. A ticked box is code with tests; what still needs a person or a live agent is open under stage 10.

Each stage can ship alone, in this order. Size is relative: S, M or L.

### Stage 1: fix the defects (S)

- [x] **D1:** when the selected thread arrives or its folder changes, set `selected_project` and call `refresh_context`. Clear the panel when the folder is unknown, so it is empty for a moment and never wrong. This fixes every thread opened this way, not only bots.
- [x] **D4:** a bot's automation belongs to the bot, not to the first project. Enable the button without projects on all clients.
- [x] **D9, D10, D14:** archive the chat on delete, rename it with the bot, and suggest a free name.
- [x] **D12:** show the plan switch wherever the bot runs on Claude.
- [x] **D13:** signal changes from items, suggestions and loops, and have the core re-read them.
- [x] Prompt: never repeat schedules in the persona or memory, never show internal ids, give times in the owner's time zone.

**Done when:** a core test selects a thread before its shell arrives and ends with the right files root (the test is at the end of this document, and fails today); a new bot's chat shows its own folder on every client.

### Stage 2: bot threads look like bots (L)

Core and clients only. It needs no server change and no migration, because `bots.subscribe` already brings each bot's `home_thread_id` and look on connect. It recognises main chats; Stage 3 adds the bot's other threads through the same function.

Core:

- [x] One function, `bots::of_thread(model, id)`, and one small `ThreadBotView` (id, name, look, kind of thread, live line, next run, paused). Add it as an optional field to `ThreadRowView`, `ThreadPageView`, `SearchHitView` and the palette item. Clients never compare titles with "No project".
- [x] A `bots` list in `SidebarView` with those rows. Main chats leave `sections`, `projects`, `settled` and `snoozed`, but stay in `surface_threads` and in the attention count.
- [x] Put the bot's name in the composer's placeholder, and leave the project's name out of rows, headers and search for a bot.
- [x] Keep who sent a message: an `origin` on the user row (you, an automation with its name, another thread) taken from the message's author, `scheduled_task_id` and `sender_thread_id`. This also corrects ordinary threads that have a schedule. Suggestions and the first-run turn carry no mark today; the stages that touch them (3 and 5) add one.
- [x] Feed the live line. The last message and the thread's own questions are already in the thread list. Automations and the bot list already arrive on connect; read the bot's items then too when there is a bot, and refresh them through D13.
- [x] Decide the thread menu's entries in the core for bots, so four clients can't differ (D15, D16).
- [x] Keep the bot list with the offline copy, so a bot does not start as a "No project" thread and change a moment later.

Each client:

- [x] **Mac:** the Bots section in `MacSidebarView` and `MacSidebarCells`, the header, reply heading and run line in the transcript, `EmptyThreadHint`, the thread menu.
- [x] **iPhone:** `ThreadListView`, `ThreadScreen`, widgets, Live Activity and shortcuts.
- [x] **Raven:** `sidebar.rs`, the header in `ui.rs`, the transcript, the menu in `mod.rs`. Draw the real picture; today it is a coloured dot.
- [x] **Android:** `ThreadList`, `ThreadScreen`, `Transcript`, widgets and the turn card.
- [x] Use the still picture in lists and replies. Only the header may move, and not with reduced motion.

**Done when:** in a screenshot of any client, someone who has never seen the app can point to the bot threads; "No project" appears nowhere on a bot's chat; an automation's prompt is never shown as yours; a bot linked to a project is as recognisable as one without; the sidebar and transcript are not slower in a paired measurement.

**Checks:** core tests for each kind of thread, for each line of the live line's order, and for a bot whose list arrives after its thread. Fixtures and screenshots per client, light and dark, for: idle, working, needs you, failed run, paused, linked project, long name, several bots.

### Stage 3: a workspace of its own (L)

Server and model.

- [x] Add `bot_id` to `Project`. Make the workspace in `bots::create`, in the same step as the folder, and undo both on failure.
- [x] Hide these projects from project lists, pickers, search, settings and import. Refuse to rename, move or delete them except through the bot.
- [x] Add the server's own `bots::of_thread` and use it in `prompt.rs`, `mcp/bots.rs`, `turn_note` and `agent_instructions` (D5).
- [x] Run the home chat, automations and suggestions in the workspace. Stop using `scratch_project` for bots (D6 in part, D7, D8).
- [x] Turn `project_id` into the link. Changing it keeps the chat (D11).
- [x] Tell the clients which bot a thread belongs to and why (main chat, run, suggestion, handed-over work), so Stage 2's views cover all of them.
- [x] In a run of its own thread, let the bot read its memory and add to it, but not remove from it. Record which run wrote it.
- [x] **Migration:** create a workspace for each existing bot and move its chat and automations there, keeping ids, history and folder. A bot that worked directly in a project gets a new chat; the old one stays in that project as an ordinary thread.

**Done when:** Andrzej keeps his conversation, weekly run and memory, and "No project" no longer lists him; two bots can't read each other's threads; a run in its own thread knows its persona; bots work with Domovoi's home inside a repository.

**Risk:** this changes stored data. Test the migration on a copy of the real database first, and keep the backup the upgrade path already makes. Thread ids contain the old project id; I found only code that builds them, none that reads the project back out, and this must be checked again.

### Stage 4: create and configure (M)

- [x] `BotAction::Create` takes description, model selection, permissions, look, link and template. `Update` takes the same fields.
- [x] Reuse the composer's model picker on each client instead of building another.
- [x] Show model, provider state and link in `BotRowView` and `BotDetailView`.
- [x] Open the chat after Create, through `open_when_created`.
- [x] **D3:** the bot's model is the truth. A new model applies to the chat from the next message. A change made in the chat's composer asks once: this chat only, or the bot. Switching to another *agent* starts a fresh chat, after a sheet that says what is kept: persona, memory, automations and the old chat in history.
- [x] Rewrite the settings screen as above, with a time picker and a picture editor.

**Done when:** a bot can be created on any installed agent without a thread open; the record, the chat and the first run all use the chosen model, options and permissions; changing the model keeps the conversation.

### Stage 5: the first conversation (M)

- [x] Add `first_run` to the bot. Send the hidden first turn after the chat is made, exactly once, also across a restart.
- [x] First-run rules as their own prompt section, removed once the owner's first answer has been handled.
- [x] The first-run screen with steps, failure and retry, built once in the core as a view and drawn by each client.
- [x] Each template brings its own opening question.
- [x] Bots that exist already are marked as past their first run.

**Done when:** with a signed-out agent the screen offers the fix and then continues; with a working one the first message arrives without typing; a live run on at least Claude, Codex and Antigravity produces one greeting with one question and no commands.

### Stage 6: bots across the app (M)

Stage 2 gives bots their section and their look. This stage makes them reachable from everywhere.

- [x] Rename, pause, mute, reorder, settings and delete from the sidebar row.
- [x] Runs, suggestions and earlier chats under the bot, using what Stage 3 added.
- [x] The "from Andrzej" mark on work a bot handed to a project.
- [x] Bots in the command palette and in `@` mentions, so any thread can hand something to one.
- [x] Notify when an item needs you, with its question. (Answer buttons inside the notification are not built.) Per-bot mute. Keep quiet runs quiet.
- [x] A useful empty state: what a bot is, New bot, Templates.

**Done when:** from any screen you can see which bots need you and answer without opening the Bots page; silent runs cause no badge or notification.

### Stage 7: the bot panel (M)

- [x] The Bot tab beside the chat, replacing most of today's page.
- [x] Items grouped as Needs you, In progress, Waiting and Closed, with answer buttons and a mark on ones that stopped moving.
- [x] Automations with next run, last result, Run now and Pause.
- [x] Persona and memory rendered as text, with an editor that notices when the file changed underneath it.
- [x] Past runs and earlier chats, with search.
- [x] While the Bots page is open, the side panel follows the open bot, not the last thread.

### Stage 8: working across projects (M)

- [x] A `project_list` tool for bots: names, paths and whether each is a repository.
- [x] `delegate_task` takes a project. The default is the link; without one the bot asks a short question.
- [x] Delegated work in a repository gets its own worktree unless told otherwise.
- [x] A worker never gets more permission than its bot. A setting limits reach: linked project only, or any project.
- [x] Workers appear under the bot and in their project, and their end wakes the bot's chat.
- [x] `schedule_task` in a bot's chat makes a bot automation without needing a project.

**Done when:** a bot with no link can start work in a named project; one limited to its link is refused elsewhere; a supervised bot can't start a full-access worker.

### Stage 9: more useful bots (M)

- [x] A template gallery by category, with a sample result, what it does first, and what it needs. Automations that come with a template start off.
- [x] More templates: unreviewed agent work, CI failures, release notes, security check, weekly trends.
- [x] Look for work and Tidy memory show their next run and last result, and may use the bot's own model.
- [x] A bot can wait for something, such as a pull request, a time or a worker, and be woken by it.
- [x] Show "Memory tidied · 2 changes" in the chat, with undo.

### Stage 10: documents and checks (S)

- [x] `docs/bots.md`, and entries in `features.md` and `configuration.md`.
- [x] Raven UI fixtures for creation, first run, needs you and many bots. (No bots and a failed sign-in have no picture; the core tests cover the sign-in state.)
- [ ] A hands-on walk on Mac, iPhone, Raven and Android. So far: pictures from sample data on Mac, Raven and Android; the iPhone app only builds.
- [ ] A live first conversation on Claude, Codex and Antigravity (stage 5). It spends the owner's usage.

## Verification, every stage

- Core tests for each new action and view. A new `ViewModel` field also needs `delta.rs`, Apple's `Core.swift` and Android's `LiveView.kt`.
- `just check`, the parity check at 0 gaps, and `bash tools/raven/build.sh test`, since `just check` does not build Raven's UI.
- Create a bot with no projects, with one, and with a thread from another project open. The last one is the case that failed for you.
- Restart the server between creation and the first message.

## Decisions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | Where does a bot live? | Always in its own folder and hidden workspace. A project is an optional link |
| 2 | Keep "Does repository work itself"? | Remove it. It makes a bot a second kind of thread, and is why changing it loses the chat |
| 3 | Should a new bot speak first? | Yes. It costs one short turn on the chosen agent, and proves that the agent works |
| 4 | Which projects may a bot start work in? | Any, in a separate worktree and never above the bot's own permission, with a per-bot switch to limit it |
| 5 | Which default agent? | Your default model, shown in the form. Never the open thread's |
| 6 | Where do bots go? | A sidebar section. The Bots page stays as the full list and settings |
| 7 | Do bot chats leave the Inbox and project lists? | Yes. They appear only under Bots, with a badge when they need you. Showing them in both places brings back the confusion |

## Not included

Connectors (Slack, Telegram and others), group chats between bots, sharing and importing bots, and bots that move between computers. Orca has them, but each is a project of its own, and none explains why bots feel unfinished here.

## The test for D1

For `crates/domovoi-core/src/update/panel_tab_availability_tests.rs`. Run in a copy of `feb0f04`, the last line failed: the files root was still `/project`.

```rust
#[test]
fn a_thread_selected_before_it_arrives_shows_its_own_files() {
    let mut model = model_in("/project", None);
    model.panel.files.root = "/project".into();
    model.route = "thread".into();
    let mut late = serde_json::to_value(&model.threads[0]).expect("thread");
    late["id"] = "thread:bot".into();
    late["worktreePath"] = "/userdata/bots/andrzej".into();
    // `bots.openChat` answered; the thread itself is not here yet.
    let _ = select_thread(&mut model, "thread:bot".into());
    let sent = serde_json::json!({
        "kind": "thread.updated", "sequence": 1, "location": "active", "thread": late,
    });
    let _ = crate::replies::shell_chunk(&mut model, sent);
    assert_eq!(model.active_cwd().as_deref(), Some("/userdata/bots/andrzej"));
    assert_eq!(model.panel.files.root, "/userdata/bots/andrzej");
}
```
