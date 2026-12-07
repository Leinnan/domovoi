# Configuring the server

Everything that changes how Domovoi Server behaves, in one place: its files,
its command line, its environment variables, and which wins when two disagree.
Most of it can also be set from the apps (**Settings**), which write the same
files through the running server.

`<home>` below is the server's data directory: `~/.domovoi`, or what
`--home-dir` names.

## What wins

From weakest to strongest:

1. **Built-in defaults.**
2. **`<home>/userdata/settings.json`**, written by the apps' settings and by
   `domovoi-server providers ...`.
3. **The command line and the environment** of one run. They are not saved:
   a server started without them goes back to its settings. (`--remote` is the
   exception: it is remembered in `remote.json`.)
4. **The administrator policy** (`policy.json`). What it locks cannot be
   changed by anything above, and a write that tries is refused with the
   reason.

## Files

| File | What it holds | Changed by |
| --- | --- | --- |
| `<home>/userdata/settings.json` | Server settings: provider instances, models, who pays for unattended work, text generation, worktrees, and the rest of the apps' server settings. | The apps, `domovoi-server providers`, or an editor while the server is stopped. |
| `<home>/userdata/keybindings.json` | Keyboard shortcuts of the desktop apps. | The apps' shortcut settings. |
| `<home>/remote.json` | Remote access: on or off, relays, the fixed local-network port (`lanPort`). | `--remote`, `domovoi-server remote on\|off`, the status bar icon. See [Remote access](remote-access.md). |
| `<home>/push.json` | The APNs key for iPhone push (`keyPath`, `keyId`, `teamId`, `topic`, `privateAlerts`, `activityStart`). | You. See [Push notifications](remote-access.md#push-notifications-iphone). |
| `policy.json` (system path, below) | An administrator's locks and limits. | An administrator. See [Security and privacy](security-and-privacy.md#administrator-policy-policyjson). |

The policy is read from `/Library/Application Support/Domovoi/policy.json` on
macOS, `/etc/domovoi/policy.json` on Linux and `Program Files\Domovoi\policy.json`
on Windows.

The server also keeps its database (`<home>/userdata/domovoi.sqlite`), logs
(`<home>/userdata/logs`), stored credentials (`<home>/userdata/secrets`) and
`<home>/local/server.json` (how apps on the same machine find it) there. None
of those is meant to be edited.

Edit `settings.json` by hand only while the server is stopped: a running
server holds the settings in memory and writes the whole file on its next
save. A setting this version does not know is kept as it is.

## Providers: turning one off, and what is imported

Each coding agent the server can run is a *provider instance* with an id.
The built-in ones are `codex`, `claudeAgent`, `opencode`, `pi`, `antigravity`,
`grok`, `kiro` and `fx`; ACP agents and extra accounts you add get ids of
their own. `domovoi-server providers list` shows them all.

Two switches belong to each instance, under `providerInstances.<id>` in
`settings.json`:

| Setting | Default | Off means |
| --- | --- | --- |
| `enabled` | `true` (`false` for `grok`, `kiro`, `fx`) | The server leaves the provider alone: it does not run or look for its CLI, runs no turn on it (a thread of that provider is told it is disabled), never picks it for failover or text generation, does not import its sessions and does not read its usage logs. A turn already running finishes; the provider's idle processes are stopped. |
| `importSessions` | `true` | Only the import stops: sessions you make in the provider's terminal CLI are no longer added as threads or kept in step. The provider still runs turns, and its usage still counts in the usage summary. Applies to `claudeAgent`, `codex` and `pi`, the three whose sessions are imported. |

```json
{
  "providerInstances": {
    "pi": { "driver": "pi", "enabled": false },
    "codex": { "driver": "codex", "importSessions": false }
  }
}
```

There are three ways to set them.

**In an app.** **Settings > Providers**: each provider has an **Enabled**
switch, and Claude, Codex and Pi have **Import Terminal Sessions**.

**From a terminal.** These reach the server that uses the same `--home-dir`
and `--port`; with none running they change `settings.json` for the next start.

```sh
domovoi-server providers list                 # id, driver, enabled, import, status, what turned it off
domovoi-server providers disable pi
domovoi-server providers enable pi
domovoi-server providers import codex off     # or: on
domovoi-server providers remove-imported codex
```

**For one run.** `--disable-provider <id>` (repeat it, or separate ids with
commas) or `DOMOVOI_DISABLED_PROVIDERS=pi,opencode` turns providers off
whatever the settings say, and saves nothing. The apps show such a provider as
turned off at start, with its switch locked; `providers list` says `start-up`
under `OFF BY`. An id that names no provider is reported in the log.

`providers list` names what turned a provider off: `settings`, `start-up`, or
`policy` (the administrator policy leaves its driver out).

### Sessions already imported

Turning import off, or a provider off, keeps the threads that were imported
before. To clear them out:

```sh
domovoi-server providers remove-imported codex                      # says how many there are
domovoi-server providers remove-imported codex --yes                # removes them
domovoi-server providers remove-imported codex --yes --include-continued
```

or **Remove Imported Sessions** under the provider in an app. Imported threads
that you continued in Domovoi are kept unless you include them. Removed
sessions do not come back when import runs again; sessions made in the
terminal afterwards are imported as usual. The files of the provider's own CLI
(`~/.claude/projects`, `~/.codex/sessions`, pi's sessions folder) are never
touched.

`--no-session-import` (or `DOMOVOI_NO_SESSION_IMPORT=1`) is the switch for all
providers at once: no automatic import and no following of terminal work for
that run. The apps' import picker still works.

## Command line

`domovoi-server --help` lists these with the same words.

| Flag | What it does |
| --- | --- |
| `--home-dir <dir>` | The data directory (default `~/.domovoi`). |
| `--host <address>`, `--port <port>` | Where the server listens (default `127.0.0.1:13773`). |
| `--allowed-host <host>` | Another name the server answers to over plain HTTP, such as a reverse proxy's (repeatable). See [What the server answers to over HTTP](remote-access.md#what-the-server-answers-to-over-http). |
| `--no-local-sign-in` | Apps on this machine pair with a code instead of signing in by themselves. |
| `--remote` | Serve remote clients over iroh; remembered in `remote.json`. |
| `--relay <url>` | A self-hosted iroh relay (repeatable); `disabled` keeps remote access on the local network. |
| `--tray` | Show the status bar icon (builds that have it). |
| `--no-startup-code` | Print no pairing URL at start. |
| `--no-session-import` | No automatic import of terminal sessions, for any provider. |
| `--disable-provider <id>` | Turn a provider off for this run (above). |
| `--hooks-listen <address>`, `--hooks-url <origin>` | Serve only webhook task URLs on another address, and the public origin they are shown with. See [Webhook tasks](remote-access.md#webhook-tasks). |
| `--apns-key <file>`, `--apns-key-id`, `--apns-team-id`, `--apns-topic`, `--apns-private-alerts`, `--apns-activity-start <approval\|always\|off>` | iPhone push, and when a Live Activity is started on a phone whose app is closed; the same values can live in `push.json`. |

Subcommands, each for the server using the same `--home-dir` and `--port`:
`pair`, `remote`, `providers`, `stop`, `doctor`, `autostart`, and `service`
(Linux). `domovoi-server doctor` checks what the server needs and reports a
provider that is turned off as disabled without looking for its CLI.

A server started at login (the login item, the systemd unit, the Windows
scheduled task) is started with the home, host, port, relays, allowed hosts
and `--no-local-sign-in` it was installed with. Other flags, `--disable-provider`
among them, are not carried over: to keep a provider off there, use its
`enabled` setting.

## Environment variables

Set them in the environment the server is started from.

### Behaviour

| Variable | What it does |
| --- | --- |
| `DOMOVOI_DISABLED_PROVIDERS` | Provider ids, separated by commas or spaces, turned off for this run. Same as `--disable-provider`. |
| `DOMOVOI_NO_SESSION_IMPORT=1` | Same as `--no-session-import`. |
| `DOMOVOI_NO_SHELL_ENV=1` | Do not take `PATH` and related variables from your login shell; use the environment the server was started with. |
| `DOMOVOI_NO_AGENT_TOOLS=1` | Do not give agents Domovoi's own tools (reading sibling threads, delegating, scheduling, publishing artifacts). |
| `DOMOVOI_CLAUDE_DRIVER=stream-json` | Run Claude Code with the older driver instead of the adapter. See [Claude Code in Domovoi](claude-code.md). |
| `DOMOVOI_PI_ARGS` | Extra arguments for every `pi` the server starts. |
| `DOMOVOI_SHELL` | Windows: the shell terminals open. |
| `DOMOVOI_SERVER_BROWSER_SANDBOX=0` | Run the preview browser without Chrome's sandbox. |
| `RUST_LOG` | What is logged (default `info`). `DOMOVOI_STDERR_LOG` sets it for stderr alone. |

### Where a program is

Each names the executable to run instead of the one found on `PATH`. A path
that does not exist makes the program count as missing.

| Variable | Program |
| --- | --- |
| `DOMOVOI_CLAUDE_BINARY` | `claude` |
| `DOMOVOI_CLAUDE_ACP_BINARY` | The adapter the server runs Claude Code with, instead of the one it installs. |
| `DOMOVOI_CODEX_BINARY` | `codex` |
| `DOMOVOI_OPENCODE_BINARY` | `opencode` |
| `DOMOVOI_PI_BINARY` | `pi` |
| `DOMOVOI_ANTIGRAVITY_BINARY` | `agy` |
| `DOMOVOI_GROK_BINARY`, `DOMOVOI_KIRO_BINARY`, `DOMOVOI_FX_BINARY` | `grok`, `kiro-cli`, `fx` |
| `DOMOVOI_GH_BINARY`, `DOMOVOI_GLAB_BINARY` | `gh`, `glab` |
| `DOMOVOI_PREVIEW_BROWSER_BINARY` | The Chrome, Chromium or Edge the web preview runs. |

A provider's own variables (`ANTHROPIC_API_KEY`, `CODEX_HOME`,
`CLAUDE_CONFIG_DIR`, `PI_CODING_AGENT_DIR` and so on) reach its CLI from the
server's environment. To give one provider a variable the others do not see,
set it on the instance: `providerInstances.<id>.environment` in
`settings.json`.

### Where a service is

For a mirror or a server of your own: `DOMOVOI_USAGE_RATES_URL` (the token
price list the usage summary is costed with), `DOMOVOI_ACP_REGISTRY_URL` (the
ACP agent registry) and `DOMOVOI_LINEAR_API_URL` (Linear's API).

Other `DOMOVOI_*` variables in the source exist for the test suites
(`DOMOVOI_AGENT_SESSIONS_HOME`, the `_MS` timings, the `DOMOVOI_LIVE_*` and
`DOMOVOI_PERF_*` families); see [Verification](verification.md) and
[Development](development.md).
