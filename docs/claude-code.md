# Claude Code in Domovoi

Domovoi runs Claude Code through [`claude-agent-acp`](https://github.com/agentclientprotocol/claude-agent-acp), the adapter that wraps Anthropic's Agent SDK and starts the `claude` it ships with. Anthropic's code makes every request and holds every credential; Domovoi speaks ACP to the adapter.

The driver this replaced is still in the tree: Domovoi speaking Claude Code's stream-json protocol to the `claude` you installed. A server started with `DOMOVOI_CLAUDE_DRIVER=stream-json` uses it. It will be removed.

| | Adapter (the default) | Stream-json driver (`DOMOVOI_CLAUDE_DRIVER=stream-json`) |
| --- | --- | --- |
| What runs | `claude-agent-acp` and the `claude` beside it, both installed by Domovoi | The `claude` you installed, started with `--output-format stream-json` |
| Who speaks Claude Code's protocol | Anthropic's SDK | Domovoi (`apps/server/src/claude_cli.rs`) |
| Billing guard | On unless settings allow a subscription (below) | None |
| Code | `claude_acp/`, the Claude parts of `adapters/acp.rs` | `claude_cli.rs`, `adapters/claude.rs` |

Both keep the same threads: a thread's session id is Claude Code's own, and either driver resumes it.

## What Domovoi never does

These hold for both drivers.

- It reads no Claude credential: not `~/.claude/.credentials.json`, not the keychain, not a token in the environment. Who is signed in is what `claude auth status` (stream-json driver) or the adapter's `auth/status` says.
- It makes no request to Anthropic of its own for Claude. Usage limits are the ones Claude Code reports while a turn runs; nothing is started or polled to ask for them.
- It writes nothing to `~/.claude/settings.json` or `~/.claude.json`. Settings one run needs (the pull request review's tool guard) go on that run's command line.
- It does not say it is another program. A Claude process Domovoi starts gets nothing of a parent Claude Code session's environment (`CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT` and the like), and names its own entrypoint.

## The adapter

### Its runtime

Domovoi installs one release of the adapter: the one `apps/server/defaults/claude-acp.json` names for the platform, with the SHA-256 recorded there. It changes only with Domovoi. The archive holds the adapter and its `claude` side by side; it is downloaded from the adapter's GitHub releases (about 200 MB), checked, unpacked under `<home>/userdata/tools/claude-acp/`, and run once before it becomes the active one.

It is installed from **Settings > Providers**, or by the first Claude turn that finds none (that turn says so and fails; send the message again once the install is done). A provider check installs nothing.

`DOMOVOI_CLAUDE_ACP_BINARY=/path/to/claude-agent-acp` runs an adapter of your own instead, which then finds its `claude` beside it.

### Signing in

Claude Code signs in; Domovoi only asks who did. The adapter's `claude` uses the same sign-in as a `claude` you installed yourself, so one of these on the server is enough:

```sh
claude auth login --console          # an Anthropic Console account (API billing)
claude auth login --claudeai         # a claude.ai subscription
```

Without a `claude` of your own, the adapter's can be run directly; the provider's message in Settings shows the full command (`<adapter> --cli auth login --console`).

An API key can be given to Claude alone, as a variable of the Claude provider instance in settings (`providerInstances.claudeAgent.environment`), or to the server's environment as `ANTHROPIC_API_KEY`. A credential the instance sets is the only one its Claude sees: an inherited other is removed, so the account that pays is the one chosen there.

### Who pays

`claudeSubscriptionUse` (**Settings > Agents > Claude subscription use**) says whether a claude.ai subscription (Pro, Max, Team) may pay for Claude's work:

| Value | A turn you send | Work no one attends |
| --- | --- | --- |
| `never` (the default) | refused | refused |
| `attended` | runs | refused |
| `always` | runs | runs |

An API key, a Console sign-in, an Enterprise plan, Bedrock, Vertex and gateways are never refused.

- A refused launch runs the adapter with `--hide-claude-auth`: the adapter itself turns the session away, at its start and before every prompt. Domovoi adds one thing: a subscription's token in the environment (`CLAUDE_CODE_OAUTH_TOKEN`) is not passed to such a launch, because the adapter lets a token named there through.
- **Work no one attends** is what the server starts by itself: a scheduled task or webhook (also when run by hand), a pull request watcher's wake-up or review, a continuation after a usage limit, a handoff to another provider instance. A run is attended when its message was sent from an app by its user, or by an agent working on such a run (a delegated task, a thread it messages); a turn continued after the server restarted is what the turn it continues was. The server decides this; a client cannot set it.
- Titles, branch names, commit messages, pull request texts and reviews are written by Claude Code run once (`claude -p`), which the adapter's guard does not cover. Domovoi asks who is signed in before each such run and does not start it for an account that may not pay; it does not start it either when the adapter would not say.

### What differs from the stream-json driver

- Usage limits appear after a turn reported them, not before the first.
- A subagent cannot be stopped on its own; stopping the turn stops it.
- "Allow for Thread" allows a command word for word and any other tool by its name. Domovoi keeps these rules itself; Claude Code is never told to write a rule into a settings file.
- A tool call shows once its input is known, not while it is being written (an artifact has no live preview).
- A rollback continues in a copy of the session that ends before the first undone turn. Turns run by the stream-json driver kept no such point: rolling back past them starts a new session.
- The mode `full-access` needs a session opened for it. A thread switched to it mid-conversation resumes its session in a new process.
- A plan is taken when Claude asks to leave plan mode. A draft of it written to the plan file before that is not shown.
- No update is offered for Claude Code: it comes with the adapter, whose release changes with Domovoi.

## Turning it off

**Settings > Providers > Claude > Enabled**, `domovoi-server providers disable claudeAgent`, or `--disable-provider claudeAgent` for one run. Off, the server does not run `claude` or the adapter at all, not even to ask whether you are signed in, and does not read `~/.claude/projects`. To keep Claude for turns and only stop the import of your terminal sessions, turn off **Import Terminal Sessions** (`domovoi-server providers import claudeAgent off`). See [Configuring the server](configuration.md#providers-turning-one-off-and-what-is-imported).

## Checking it

```sh
# The adapter's stand-in (apps/server/tests/claude_acp): sign-in states, the billing
# guard, turns, questions, plans, subagents, rollback, a restart, the install.
cargo test -p domovoi-server --test provider_turns claude_acp::

# A real adapter, asked who is signed in. No session is opened and no model called.
DOMOVOI_CLAUDE_ACP_BINARY=/path/to/claude-agent-acp \
  cargo test -p domovoi-server --bin domovoi-server the_real_adapter -- --ignored --nocapture

# The real release installed by a server, from the manifest you name.
DOMOVOI_LIVE_CLAUDE_ACP_MANIFEST=apps/server/defaults/claude-acp.json \
  cargo test -p domovoi-server --test provider_turns the_real_adapter_installs -- --ignored --nocapture

# Turns of a real model through the real adapter (spends tokens): the adapter
# DOMOVOI_CLAUDE_ACP_BINARY names, else the one your own Domovoi installed.
# With a claude.ai subscription signed in, say that these turns may use it.
DOMOVOI_LIVE_CLAUDE_SUBSCRIPTION=attended just live claude
DOMOVOI_LIVE_CLAUDE_SUBSCRIPTION=always just live claude scheduled_run
```

The stand-in answers as adapter 0.113.0 does: its messages were taken from the adapter's source, from the real adapter asked everything that needs no prompt (the handshake, sign-in status in each state, opening and resuming a session, modes, models and options, its errors), and from the protocol logs of the live turns. [verification.md](verification.md#live-turns-of-the-real-clis) has what the live turns found.

The tests of the stream-json driver run as before, on servers started with `DOMOVOI_CLAUDE_DRIVER=stream-json`: the scripted `claude` of `provider_turns.rs`, and the recorded answers of `just rpc-groups`.

To move to another release of the adapter, change `version` and each platform's `sha256` in `apps/server/defaults/claude-acp.json` (the checksums are in the ACP registry's `claude-acp` entry and on the GitHub release), then run the checks above.
