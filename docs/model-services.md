# Model services

A **model service** lets Claude Code and Codex run on an API other than Anthropic's and OpenAI's. It can be a vendor such as DeepSeek or Z.ai (GLM), a model server you host yourself, or any other compatible endpoint. The agent stays the same program, with its sessions, tools and permissions; only the place its model requests go changes.

A service is one connection. It can have:

- an **Anthropic Messages** address, used by Claude Code;
- an **OpenAI Responses** address, used by Codex;
- one API key, which is optional for a self-hosted server;
- the models it offers.

One service with both addresses serves both agents with the same key.

## Adding one

In any client, open the server's **Providers** settings. **Model services** lists the services, each agent's status on each, and the default for new work. **Add service** starts from a preset:

| Preset | Claude Code address | Codex address | Key |
| --- | --- | --- | --- |
| DeepSeek | `https://api.deepseek.com/anthropic` | `https://api.deepseek.com` | required |
| Z.ai (GLM) | `https://api.z.ai/api/anthropic` | `https://api.z.ai/api/v1` | required |
| oMLX | `http://localhost:8000` | `http://localhost:8000/v1` | optional |
| Self-hosted (Anthropic API) | `http://localhost:4000` (edit it) | none | optional |
| Self-hosted (Responses API) | none | `http://localhost:11434/v1` (edit it) | optional |
| Custom | none (enter it) | none (enter it) | required |

The editor shows:

- the service's name;
- the address for each agent;
- the key, with a link to where the vendor issues one;
- the models, which **Fetch models** reads from the service's `/v1/models`;
- under Claude Code, the models it uses for its main work and for background work and subagents.

**Test** sends each agent's smallest request: one Messages request per model Claude Code uses, and one Responses request for Codex. It reports a result per agent. A test may cost the account a token or two. A refusal shows what the service said, with its error code. Vendors use HTTP statuses loosely: Z.ai, for example, answers a key with no Coding Plan quota and no balance with 429 and code 1113, not a rate limit. Where a preset knows a code, it adds what to do.

For Z.ai's GLM Coding Plan, the key must be one made under the **Personal Coding Plan** tab of z.ai's API keys page. A standard API key draws on the account balance, even on the Coding Plan addresses.

A service's models get a section of their own in the model picker, beside the agent it serves ("Claude Code · DeepSeek"). You can star, hide and reorder them under **Settings → Models**, apart from a model of the same name on another service. Each agent has a **default service** for new work: its own (Anthropic for Claude Code, OpenAI for Codex) unless you choose one. A service must pass its test for that agent before it can be the default. Any conversation can still pick another service from the model picker.

## From the command line

`domovoi-server services` does the same on the server's machine. It goes through the running server, or, when none runs, changes the home directory's files directly.

```sh
domovoi-server services presets
domovoi-server services detect
domovoi-server services add --preset omlx --model qwen3-coder="Qwen3 Coder"
printenv DEEPSEEK_API_KEY | domovoi-server services add --preset deepseek --key-stdin
domovoi-server services test deepseek
domovoi-server services default claude deepseek
domovoi-server services add --preset local-responses --label "Home GPU" \
  --codex-url http://192.168.1.20:8000/v1 --model qwen3-coder="Qwen3 Coder"
domovoi-server services models "home gpu" codex
domovoi-server services list --json
domovoi-server services default codex builtin
domovoi-server services remove "home gpu" --yes
```

A key is never an argument: give it on standard input (`--key-stdin`) or name an environment variable that holds it (`--key-env NAME`). `edit` changes only what it is given, and `edit <service> --remove-key` forgets the key. A service can be named by its id, the start of its id, or its name.

## Self-hosting

Any server that speaks one of the two APIs works, for example LiteLLM, vLLM, LM Studio or Ollama. Its key is optional: without one, Codex sends none, and Claude Code gets a placeholder because it will not start without some key.

HTTPS addresses are accepted everywhere. Plain HTTP is accepted only for hosts that cannot be on the public internet:

- this machine;
- private and link-local addresses;
- carrier-grade NAT addresses, as Tailscale uses;
- names that resolve only locally: `.local`, `.lan`, `.internal`, `.home.arpa`, `.ts.net`, `.localhost` and `.test`.

This keeps a key from crossing the internet in the clear.

### oMLX

The **oMLX** preset connects both Claude Code (`http://localhost:8000`) and Codex (`http://localhost:8000/v1`) to a local oMLX server with optional authentication (`Authorization: Bearer` by default; `x-api-key` also works).

In **Settings → Providers → Model Services**, click **Detect oMLX** (or run `domovoi-server services detect`) to probe for a running local oMLX server. Detection never runs automatically on server startup, Settings open, or Usage/Limits. When clicked, it checks:

- local endpoints of already-saved oMLX services;
- non-secret fields from `~/.omlx/settings.json` (`server.host`, `server.port`, legacy top-level `host`/`port`, `model.default_model`, `skip_api_key_verification`, and `auth.allow_unauthenticated_inference` — never `auth.api_key`, `sub_keys`, or `admin_key`);
- optional `DOMOVOI_OMLX_URL` (local addresses only) and `OMLX_PORT` environment variables;
- default port `8000` (`127.0.0.1`, falling back to `[::1]` on connect failure).

When oMLX is found, Domovoi reads `/v1/models/status` (falling back to `/v1/models` with `max_model_len` on older releases), keeps chat/VLM models (`llm`, `vlm`, or untyped) while excluding embeddings, rerankers, and decision models, and offers **Add oMLX** (or **Sync N new models** if already added) with the editor pre-filled. Once saved, the detected address, models, main Claude Code role, and credential policy persist in `model-services.json` across restarts with no automatic re-probing.

Local connection checks allow up to 90 seconds so large MLX models can cold-load from SSD. Because Claude Code runs with an isolated per-revision `CLAUDE_CONFIG_DIR`, entries in `~/.claude/settings.json` do not override the oMLX address. Codex requires an oMLX release that implements `POST /v1/responses`; note upstream caveat [jundot/omlx#3371](https://github.com/jundot/omlx/issues/3371) regarding non-`function` (namespaced) MCP tool types on `/v1/responses`.

## What a conversation keeps

A conversation records the service and the **revision** it started on.

- A new address, a new authorization style, adding or removing an agent's address, or new Claude Code models all make a new revision. Conversations started on the old one are not continued on the new one; they say so, and a new conversation uses the service as it is now.
- A new key keeps the revision. Agent processes started with the old key are replaced before their next turn, and conversations continue.
- A new name or model list changes neither.

## Claude Code on a service

The server sets Claude Code's environment for the service:

- the address and the key, as a bearer token or an `x-api-key`, whichever the service uses;
- the models for Claude Code's Opus, Sonnet and Haiku choices and its subagents, so that no request reaches the service under an Anthropic model name;
- where the preset sets them, the effort level and the compaction window.

Anthropic credentials, subscription tokens, Bedrock, Vertex and Foundry switches, and Claude Code's hosted Artifact tools are removed or turned off for these launches. Work on a service is billed to its key, so the claude.ai subscription guard does not apply. A rejected key, an empty balance or a rate limit is reported as the service's; it never signs you out of Anthropic. A failed turn is never retried on Anthropic.

Each service revision has its own Claude Code configuration directory, `<userdata>/claude-services/<id>/<revision>`, readable only by you. User-level permissions, MCP servers, plugins, hooks and memory in `~/.claude` are not shared with it. Project instructions and project-level Claude configuration still apply.

## Codex on a service

Each service gets its own `codex app-server`. It is started with the service as its model provider, and the key is passed only in that process's environment. Threads on different services never share a process. A model's context window and reasoning levels, where the service's models declare them, are passed to Codex and shown in the picker.

## Mentioning a service model

In the composer, `@` and part of a model's name lists the models of every provider, a service's models among them, labelled with the service. A pick is written as `model:<provider>/<model>@<service>`, and the agent runs that part of the work on that model and that service. See [Orchestrating several models](orchestration.md).

## Commit messages

A service's models can be chosen to write commit messages, under **Settings → Source control** ([who writes them](configuration.md#commit-messages-who-writes-them)). The choice belongs to the service as it was then: after its address changes, or once it is removed, **Generate** asks you to choose again. It never uses the agent's own service instead, and choosing an agent's own model never uses the agent's default service.

## Account reports

Two kinds of account information can be shown beside a model service: DeepSeek's money balance and Z.ai's GLM Coding Plan usage. Both are reports from the account, not local usage accounting, and both use the same account-report collector for scheduling, caching, backoff, persistence and refresh triggers. They are kept apart on **Usage** and in each service's settings row.

For DeepSeek, the account balance is shown as money in the service's row and on **Usage**. For Z.ai, the GLM Coding Plan usage is shown in its own **Account usage** section on **Usage** and as a compact line in settings. It shows the plan tier when reported, the reported **5-hour quota** and **Weekly quota** percentages used with their reset countdowns, the last-checked age, warnings, and the optional **MCP tool allowance** when Z.ai reports it. The MCP allowance is one allowance with no reset countdown. An explicitly reported zero is kept as zero. These percentages are plan utilization reported by Z.ai; Domovoi does not turn them into token counts, money, remaining allowance, usage pace or alert thresholds.

A successful Z.ai response with no token quotas, or Z.ai's no-plan or expired-plan response (code 1113 or 1309), is shown as “No GLM Coding Plan usage was reported for this key.” A rejected key (an authentication error, codes 1000 to 1005) is reported as a rejected saved key, and automatic reads wait until the key changes or you refresh. Network, throttling, server and unreadable responses are reported with the same issue categories as balances; after a temporary failure the last successful report stays visible and is marked out of date. This covers the global Z.ai preset and accounts whose configured addresses are all on `api.z.ai`. It does not add a mainland-China preset or recognize arbitrary custom services by address, and a standard Z.ai API key does not become a Coding Plan report.

A report is read after a passing connection test, when **Usage** opens, when you refresh it, and shortly after work on the service. Cached reports are kept per service with the fingerprint of the key that produced them and with their age, so a restarted server shows them without making a request. Reports are discarded when the key changes or the service is removed or moved. Reading plan usage never changes a service's revision or redirects existing conversations.

An account reader is used only when the service's preset declares it and every address of the service is the vendor's own: `api.deepseek.com` for a balance and `api.z.ai` for GLM Coding Plan usage. A key meant for a proxy or custom server is never sent to either vendor.

## Privacy

Prompts, project content and tool results of work on a service go to that service. Keys are kept in the server's secret store, readable only by you. They are never written to `settings.json`, `model-services.json`, logs, command lines or anything sent to a client; clients are told only whether a key is saved. An agent receives its key in its environment, as the vendors' integrations require. Commands and MCP servers that the agent starts therefore run with an environment that contains it.

## From earlier releases

The Claude Code DeepSeek setting of earlier releases becomes the service `deepseek` the first time the server starts:

- its saved key moves to the service, and a key that had passed its test stays tested;
- "DeepSeek by default" becomes Claude Code's default service;
- `<userdata>/claude-code/deepseek` moves to the service's directory, so its conversations resume.

The old setting and its key are then removed. Threads that ran on DeepSeek continue on the service.
