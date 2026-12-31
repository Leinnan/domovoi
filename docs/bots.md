# Bots

A bot is an agent that stays. It has a name and a picture, a persona you write, a memory it keeps, and one long conversation with you. It can run on a schedule, tell you when it needs something, and hand work to other agents in your projects.

Every client has them: Mac, iPhone, Android and Raven. They have their own **Bots** section above your threads, and a chat that is a bot's never appears among the threads of a project.

## Make one

**New bot…** is in the Bots section (the **+** beside its title), on the Bots page and in the command palette. The form asks for:

- **Name and picture.** Shuffle the picture until you like it.
- **Agent and model.** Your default model is chosen first, and any agent and model the picker has can be used instead. If the agent is off or signed out, the form says so.
- **Permissions**, the same three as in a thread.
- **Project**, which is optional. A bot is not part of the project; the link says where its work goes when you don't name a place. **Start work only in this project** keeps it from working anywhere else.
- **Use my Claude plan for its scheduled work**, for a bot on Claude. See [Who pays](claude-code.md#who-pays).

You can also start from a **template**. Each one shows what a report looks like, what it needs, and which automation comes with it. That automation starts switched off.

The bot's chat opens and the bot speaks first: it says hello and asks one question. Your answer decides its first small piece of work. This is a normal turn on the agent you picked, and it uses that account. If the agent can't start, the chat says why and offers to sign in or try again.

## Where it lives

Each bot has a folder of its own in the server's data, `userdata/bots/<name>/`. The Files panel and the terminal of its chat open there.

| File | What it is |
| --- | --- |
| `SOUL.md` | The persona: who it is and how it works. Yours to edit |
| `MEMORY.md` | What it remembers, one line per fact. It is given the first 200 lines |
| `memory/` | Longer notes, a file for each subject |
| `skills/` | Skills only this bot has |

`bot.json`, `AGENTS.md` and `CLAUDE.md` in that folder belong to the server and are written again on every change.

Deleting a bot archives its chat and moves the folder to `userdata/bots/.trash`.

## The Bot panel

Beside a bot's chat, the **Bot** tab (⌥⌘B on the Mac; the bot's picture opens it too) has:

- **Work**, grouped as Needs You, In Progress, Waiting and Closed. A question can be answered with its buttons. Work that has not moved for three days says so.
- **Automations**, with the next run and the last result.
- **Persona** and **Memory**. If one of them changed while you were editing it, saving tells you instead of overwriting the change. Changes to the memory can be undone.
- **Past chats and runs**, with search.

A fact leaves the memory only when you or the bot's own chat asks for it. A line that disappears another way is put back.

## Automations

A bot's automations are [scheduled tasks](features.md#automation-orchestration-and-usage-recovery) that belong to the bot. Ask for one in its chat, or add it in the panel. The chat shows such a run as one line with the automation's name, never as a message from you. Runs that found nothing are folded together and send no notification.

Two more jobs can be turned on for each bot. Both are off at first, and both cost a model call each time:

- **Tidy memory** goes through the memory at night, merges what repeats and moves long notes to files. The chat then says what changed, with **Undo**.
- **Look for work** reads what is going on and suggests up to five things to do. Nothing starts until you press **Start**.

They use the model the server writes texts with, or the bot's own model if you choose that. After several failures in a row they turn themselves off.

## Work in your projects

A bot hands work in a repository to another thread, which gets its own Git worktree.

- The linked project is used unless you name another.
- With **Start work only in this project** on, other projects are refused.
- The other agent never gets more permission than the bot has.
- The thread it starts is in that project, marked "From" and the bot's name. The bot's chat is told when it ends.

A bot can also wait for something, such as a time, a thread or a pull request, and is woken when it happens. It can wait for up to 20 things at once.

Any thread can hand something to a bot: type `@` and its name.

## Change the agent or the model

A bot's settings hold its model. Changing the model keeps the conversation. Changing to another agent starts a new chat; the persona, memory and automations stay, and the old chat is under past chats. If you change the model in the chat's composer instead, the app asks whether that is for this chat or for the bot.

## Notifications

You are notified when a bot needs you, with the bot's name and its question. **Mute** in a bot's menu silences that bot only.

## Upgrading

Bots made before this version keep their chat, history, memory and automations. The server moves them to a workspace of their own the first time it starts, and first makes a backup in `userdata/backups`. An older server refuses the data after that; to go back, restore the backup. See [Upgrading](upgrading.md).

A bot that used to work directly in a project gets a new chat. The old one stays in that project as an ordinary thread.
