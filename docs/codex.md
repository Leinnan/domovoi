# Codex in Domovoi

Domovoi runs Codex through [`codex app-server`](https://learn.chatgpt.com/docs/app-server), the interface OpenAI documents for apps that embed Codex, started from the `codex` you installed. OpenAI's code makes every request and holds every credential; Domovoi speaks JSON-RPC to it over the process's input and output.

One app-server serves every Codex thread on OpenAI. It starts with the first Codex turn, and again with the next turn if it exited. A thread on a [model service](model-services.md) runs in that service's own app-server instead. Titles, branch names, commit messages, pull request texts, reviews and [prompt suggestions](configuration.md#prompt-suggestions-what-they-cost) are written by `codex exec`, read-only and without a session.

## What Domovoi never does

- It reads no Codex credential: not `~/.codex/auth.json`, not a token in the environment. Who is signed in is what Codex answers (`account/read`), or what `codex login status` prints.
- It makes no request to OpenAI of its own. There is no usage endpoint it calls and no sign-in it performs.
- It writes nothing to `~/.codex/config.toml`. What one thread needs (Domovoi's own tools) goes in that thread's parameters.
- It does not say it is another program. Every app-server is told `domovoi` (`clientInfo.name`), which Codex passes on to OpenAI and writes into each session it keeps (`originator`). A Codex process Domovoi starts gets nothing of a parent session's environment that would name another one (`CODEX_INTERNAL_ORIGINATOR_OVERRIDE`, `CODEX_THREAD_ID`, `CODEX_TOOL_CALL_ID`).
- It switches no accounts. Every Codex thread runs on the one sign-in of the `codex` on the server; there is no second Codex account to move a thread to when a usage limit is hit.
- It kills no Codex that may be renewing its sign-in: a process is ended by closing its input and given five seconds to finish.

## Signing in

Codex signs in; Domovoi only asks who did. On the server:

```sh
codex login                                              # a ChatGPT plan
printenv OPENAI_API_KEY | codex login --with-api-key     # an API key, billed by use
```

After signing in differently, check Codex again under **Settings > Providers**.

## Who pays

OpenAI lets a ChatGPT plan pay for Codex in an app you run on your own machine, and asks for an API key where programs do the asking ("Use API key authentication for programmatic Codex CLI workflows", [Authentication](https://learn.chatgpt.com/docs/auth)). `codexSubscriptionUse` (**Settings > Agents > Codex subscription use**) says what a ChatGPT plan may pay for:

| Value | A turn you send | Work no one attends |
| --- | --- | --- |
| `never` | refused | refused |
| `attended` (the default) | runs | refused |
| `always` | runs | runs |

An API key, Amazon Bedrock and Google Cloud are never refused.

- **Work no one attends** is what the server starts by itself: a scheduled task or webhook (not **Run now** in an app, which a person asked for), a pull request watcher's wake-up or review, a continuation after a usage limit, a handoff from another provider instance. A run is attended when its message was sent from an app by its user, or by an agent working on such a run (a delegated task, a thread it messages); a turn continued after the server restarted is what the turn it continues was. The server decides this; a client cannot set it.
- Refused work fails with a message that says why, before anything is asked of Codex for it. That is the run's result: nothing sends it again.
- A text `codex exec` would write is held to the same rule. Where a plan may not pay for it and the sign-in was last looked at more than two minutes ago, `codex login status` is run first.
- An account Codex does not name is taken for a ChatGPT plan.

## Usage limits

Codex reports the account's limits while a turn runs (`account/rateLimits/updated`). Domovoi also reads them (`account/rateLimits/read`):

- once when the turns' app-server starts,
- once in a provider check (at server start, or when you check providers again), on the short-lived app-server that lists the models,
- while an app watches the provider list and the turns' app-server runs, at most once in five minutes, whether or not the last read brought anything.

No process is started to read limits, and nothing is read while no app is connected.

## Permissions

| Thread mode | Approvals | Sandbox |
| --- | --- | --- |
| `approval-required` | `untrusted` | `readOnly` |
| `auto-accept-edits`, `auto` | `on-request` | `workspaceWrite` |
| `full-access` | `never` | `dangerFullAccess` |

A mode this version does not know is treated as `approval-required`. Every approval Codex asks for goes to you.

## The protocol

Every method Domovoi calls is in the stable protocol of `codex` 0.170: `initialize`, `account/read`, `account/rateLimits/read`, `model/list`, `thread/start`, `thread/resume`, `thread/fork`, `thread/revert`, `turn/start`, `turn/interrupt`, `turn/steer`, and `feedback/upload` when you send feedback. The turns' app-server also asks for the experimental protocol, for two fields of `turn/start`: the collaboration mode (plan first) and the context that describes Domovoi's tools. The provider check's does not.

`<home>/userdata/logs/provider/codex-app-server.ndjson` has what the turns' app-server sent, and of what Domovoi sent it each request's method. Only the handshake is logged with its parameters; prompts are not.

## Other APIs

Codex can also run on an API that speaks OpenAI's Responses API, such as DeepSeek, Z.ai (GLM), oMLX, vLLM, LM Studio or Ollama on your own machine or network. Add it as a [model service](model-services.md). Its models then appear in Codex's model picker, and it can be made Codex's default for new work. Each service gets its own `codex app-server`, which receives the service's key in its environment. Work on a service is billed to that key, and the ChatGPT plan settings above do not apply to it.

## Turning it off

**Settings > Providers > Codex > Enabled**, `domovoi-server providers disable codex`, or `--disable-provider codex` for one run. Off, the server does not run `codex` at all (no version check, no `codex login status`, no app-server), so nothing reaches your account from Domovoi, and it does not read `~/.codex/sessions`. To keep Codex for turns and only stop the import of your terminal sessions, turn off **Import Terminal Sessions** (`domovoi-server providers import codex off`). See [Configuring the server](configuration.md#providers-turning-one-off-and-what-is-imported).

## Checking it

```sh
# The stand-in for `codex` (apps/server/tests/codex_account): the name every
# app-server is told, what a Codex process inherits, who pays for what, a restart.
cargo test -p domovoi-server --test provider_turns codex_account::

# The installed Codex, asked for its models, who is signed in and the account's limits. No thread, no model call.
cargo test -p domovoi-server --bin domovoi-server installed_codex_catalog -- --ignored --nocapture

# Turns of a real model (spends tokens). The scheduled run is refused on a
# ChatGPT plan unless these turns may use it.
just live codex
DOMOVOI_LIVE_CODEX_SUBSCRIPTION=always just live codex scheduled_run
```

Codex itself records who it was told it serves: the first line of each file under `~/.codex/sessions` has `"originator"`, which reads `domovoi` for a thread Domovoi started.

```sh
head -1 "$(ls -t ~/.codex/sessions/*/*/*/rollout-*.jsonl | head -1)" | grep -o '"originator":"[^"]*"'
```
