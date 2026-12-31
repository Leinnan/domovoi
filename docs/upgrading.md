# Upgrading to the Domovoi-only server

Domovoi began as a Rust rewrite of T3 Code and kept its wire protocol, its
API and its names. It no longer does. This page lists what changes for an
existing installation, in the order you meet it.

## Update the server and the apps together

The server and the apps speak protocol version 4
(`domovoi_model::PROTOCOL_VERSION`). An app and a server of different
versions do not work together: the app says which of the two to update and
keeps asking, so it connects by itself once the other side is updated.

An app from before the versions were compared (it shows no such message of
its own) is told the same in the one place it shows what a server says: an
error toast.

## Your data is migrated at the first start

The first start of the new server changes the database
(`<home>/userdata/domovoi.sqlite`):

1. The whole database is copied to `<home>/userdata/backups/` first.
2. The event log is cut down to its newest 20,000 events. Every older event
   was already applied to the threads it changed; the log is read only by an
   app that reconnects and asks for what it missed.
3. The execution node recorded beside every turn item is deleted. Nothing
   read them.
4. The file is compacted.

On a home of 1,027 threads this took under six seconds and the database went
from 1,125 MB to 388 MB ([performance.md](performance.md) has the numbers).
`domovoi-server doctor --records` reads every stored record and counts those
that do not decode; it is the check to run before and after.

To go back, stop the server and put the backup in the database's place. A
server of this version or later refuses a database written by a newer one,
and says so; a build from before this change does not check, so do not start
one on a home that has been migrated.

Sessions of the web client (signed in with a cookie) are deleted. Paired
devices stay paired.

## The web client is gone

- `/api/auth/browser-session` and cookie sessions are removed. A session is
  presented as a bearer token only.
- `--web-url` is still read, so that a service installed with it starts, and
  does nothing. Run `domovoi-server autostart on` or `service install` again
  to drop it from the login item or the unit.
- A request that changes something is answered only when it carries no
  `Origin` or the server's own.

## Claude Code runs through Anthropic's Agent SDK

Domovoi no longer speaks Claude Code's own protocol to the `claude` you
installed. It runs [`claude-agent-acp`](https://github.com/agentclientprotocol/claude-agent-acp),
which wraps Anthropic's Agent SDK and brings its own `claude`.
[Claude Code in Domovoi](claude-code.md) has the whole of it; what you meet:

- **Its runtime is installed once.** **Settings > Providers** offers it, and
  the first Claude turn installs it otherwise (about 200 MB, from the
  adapter's GitHub releases, checked against the checksum this build
  records). That first turn fails and says so; send the message again once
  the install is done. Your sign-in is the one you have: the adapter's
  `claude` reads the same one.
- **You are asked once whether a claude.ai subscription may be used.** With
  Pro, Max or Team signed in, the first turn asks: only turns you send,
  background work too, or never. Until you choose, turns are refused. An API
  key, a Console sign-in, an Enterprise plan, Bedrock and Vertex are never
  refused.
- **Background work goes to API billing first.** Choose a Claude account
  billed by use under **Settings > Agents > Claude account for background
  work**, or turn on **May use my Claude plan** on a single scheduled task.
  On a subscription it stops at 70% of a weekly limit (you can change that),
  and it does not start when the limits cannot be read. This now holds for
  `always` too.
- **Run now counts as yours.** A task you start from an app may use what your
  own turns may, on Codex as well.
- **Usage limits come from Claude's open session**, weekly limits of single
  models included. Domovoi never starts a Claude Code only to ask.
- **A fork's pull request does not bring its own Claude settings** until you
  trust its folder ([Pull requests from other
  repositories](claude-code.md#pull-requests-from-other-repositories)).
- **A thread keeps its conversation.** A thread's session is Claude Code's
  own, and the adapter resumes it. Rolling a thread back to before a turn the
  old driver ran starts a new session.
- **The mode a thread falls back to is `default`.** A runtime mode Domovoi
  does not know no longer means full access.

## Codex: a ChatGPT plan pays for the turns you send

Codex still runs through `codex app-server` with the `codex` and the sign-in
you have. [Codex in Domovoi](codex.md) has the whole of it; what you meet:

- **Scheduled and background work is refused on a ChatGPT plan.** Scheduled
  tasks, webhooks, pull request watchers and their reviews, continuations
  after a usage limit and handoffs to Codex fail with a message that says so.
  Sign Codex in with an API key (`codex login --with-api-key`), or choose
  `Scheduled and background work too` under **Settings > Agents > Codex
  subscription use**. Turns you send from an app run as before.
- **Codex is told it serves `domovoi`.** Earlier builds said `T3 Code`, then
  `Domovoi`; sessions Codex kept from those keep the name they were made with.
- **Usage limits are read less often.** No Codex is started to read them, and
  they are read at most once in five minutes while an app is connected and a
  Codex turn has run since the server started.
- **The mode a thread falls back to is `approval-required`.** A runtime mode
  Domovoi does not know no longer means full access.
- **A Codex that exited is started again by the next turn.** A server restart
  is no longer needed.

The older Claude Code driver is gone, and `DOMOVOI_CLAUDE_DRIVER` with it: the
variable is ignored. Its threads go on in the same sessions.

## Names that changed

Where something outside the server may still hold the old name, both are
read for now.

| Was | Is | The old name |
|---|---|---|
| MCP server `t3` (Claude tools `mcp__t3__…`) | `domovoi` (`mcp__domovoi__…`) | not served; a call under an old tool name still runs |
| Tools `t3_thread_read`, `t3_artifact_create`, … (35 of them) | `thread_read`, `artifact_create`, … | a call under the old name still runs |
| What a thread was allowed for good (`Allow for Thread`) | kept under the tools' new names | rewritten at the first start |
| `t3.json` in a project's root | `domovoi.json` | read where there is no `domovoi.json`; never renamed |
| `T3CODE_PROJECT_ROOT`, `T3CODE_WORKTREE_PATH`, `T3CODE_THREAD_ID` | `DOMOVOI_PROJECT_ROOT`, `DOMOVOI_WORKTREE_PATH`, `DOMOVOI_THREAD_ID` | set beside the new ones for one release |
| `T3CODE_SERVER_BROWSER_SANDBOX` | `DOMOVOI_SERVER_BROWSER_SANDBOX` | still read |
| Checkpoint refs `refs/t3/orchestration-v2/checkpoints/…`, committed by "T3 Code" | `refs/domovoi/checkpoints/…`, committed by "Domovoi" | old checkpoints keep their refs and still restore |
| Default branch prefix `t3`, new worktrees on `t3/<8 hex>` | `domovoi`, `domovoi/<8 hex>` | a prefix set in the settings wins; existing branches are not renamed |
| A fork's pull request checked out as `t3code/pr-N/…` | `domovoi/pr-N/…` | existing branches are not renamed |
| `/.well-known/t3/environment` | `/.well-known/domovoi/environment` | still answered |
| `urn:t3:params:oauth:token-type:environment-bootstrap` | `urn:domovoi:…` | still accepted |
| `x-t3-hook-outcome`, `x-t3-tunnel-*` response headers | `x-domovoi-hook-outcome`, `x-domovoi-tunnel-*` | gone |
| The server's version `0.1.9` (the T3 Code release it mirrored) | its own (`0.1.0`) | |

If a project script reads `$T3CODE_PROJECT_ROOT`, change it to
`$DOMOVOI_PROJECT_ROOT`: the old name is set for one more release.

If you set a branch name prefix in the settings, nothing changes for you.
If you did not, new branches start with `domovoi/` where they started with
`t3/`.

Kept as they are, because they match what other programs write: the
`/.t3/worktrees/` folders the session import leaves out, the `x-t3-relay-*`
headers a webhook's log redacts, and the `t3-context:` marker in a webhook's
body.

## What an agent sees

An agent resumed from before the update has the old tool names in its
transcript. Its tools are listed again under their new names when it starts,
and a call under an old name is still carried out.

The names of tools in a thread's history are not rewritten: a call is shown
as it was recorded.

## Removed with no replacement

45 RPC methods that only T3 Code's web and desktop clients called, among them
the server's self-update, npm management of the server package, the ChatGPT
sign-in stubs and the editor launcher. The apps never called them.
