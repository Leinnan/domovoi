# T3 Code parity: gap analysis and plan

Companion to [upstream-t3code.md](upstream-t3code.md), which has the per-commit
audit. This page turns that audit into an inventory of **missing features** and a
phased plan to close them. Reference: `.reference/t3code` at v0.1.15
(`4a68c84103`) plus 58 commits on `origin/main` (to `ab30ad7e92`, 2026-12-08).

## How the gap was measured

1. **Wire methods**: upstream's `WS_METHODS` + `ORCHESTRATION_V2_WS_METHODS`
   (`packages/contracts/src/rpc.ts`, `orchestrationV2.ts`) compared with
   Domovoi's method table (`crates/domovoi-api/src/lib.rs`).
   Upstream: 259 dotted methods. Domovoi: 223, of which **97 are `Kept`** (served, but no
   app screen calls them). **76 upstream methods have no Domovoi counterpart**
   (4 more, `threadHandoff.*`, exist under the name `threads.handoff.*`).
2. **Orchestration commands**: the 69 `type` literals in `orchestrationV2.ts`.
   Missing: `run.output.submit` / `run.output-submitted`,
   `thread.tool-overrides.set`, `thread.workspace.move`,
   `thread.link-origin.adopt`, `thread.visit-recorded`, `thread.handoff.update`.
3. **Settings keys** in `contracts/src/settings.ts` absent from server and core:
   most are web-only appearance prefs (fonts, sidebar, diff layout); the
   server-relevant ones are `workflowsEnabled`, `mcpGatewayEnabled`,
   `sparseWire`, `agentFeedback`, `readAloud`/`elevenlabs`/`speech*`,
   `loadBalancingEnabled/Weights`, `disabledSkills`, `browserProfiles`,
   `browserRecording*`.
4. Spot checks in code for every "missing" claim in `upstream-t3code.md`.

### Corrections to upstream-t3code.md

- **Moving threads between machines is done**: `apps/server/src/machine_handoff/`
  (`threads.handoff.{options,start,cancel,cloneProject}`, git bundle + transcript).
  Moving a thread to *another project on the same machine* followed on
  2026-12-20 (`threads.moveWorkspace`). Still missing: the dirty-secondary-repo
  refusals that depend on multi-repo projects.
- Everything else listed there was re-confirmed as still missing.

## Gap inventory

Sizes: S ≈ days, M ≈ 1–2 weeks, L ≈ several weeks. "Server" = Rust server +
`domovoi-model`/`domovoi-api`; "Core" = `crates/domovoi-core`; "Apps" = the native
shells.

| # | Area | Missing upstream surface | Size | Touches |
|---|---|---|---|---|
| G1 | **Wire / protocol** | Closed 2026-12-20. **Done:** unknown values and unreadable entries are tolerated (#40490, #41236); text deltas (#48441); a pruned window and compact command bodies (#48472, #48506); a terminal client that comes back gets only what it missed (#48490). **Not needed:** zstd and ETag on snapshots (#48474): the apps read them over the socket, which deflates large frames. **Measured or weighed, and left out** ([performance.md](performance.md)): sparse settings (#48486), slimmer provider updates (#48446), batched acks (#48440). **Left out by choice:** folded "Worked for" turns (#48522), a change to every app's transcript and not to the wire | – | – |
| G2 | **Agent toolkit, small** | **Done 2026-12-20:** typed turn results (#38874, #43460: `outputSchema`, `submit_output`, `run.output.submit`); `background_wait` and "Input needed" (#47243, #51045); memory and disk warnings to the user and the agent (#44713/4, #45273). **Not carried over:** CPU and I/O pressure, and a schema on a task for a linked machine, which is refused. **Open:** agent feedback reports `agentFeedback.answerRequest` (#35871, #47721); `orchestration.subscribePromptSuggestion`; `searchThreadStream`; `getOlderSettledThreads`; `thread.visit-recorded`; `shell.openInEditor`; `vcs.refreshBranch`; `server.getProviderRuntimeModeLimits`; `server.reportClientActivity` | S–M | `mcp/`, `orchestration/commands`, `rpc/orchestration.rs` |
| G3 | **MCP client side** | **Done 2026-12-20:** a registry of the user's MCP servers with import from Claude, Codex and OpenCode (#47948), values that name an environment variable (#45306), and servers and skills per project and per thread (#45175). Every agent gets them; agents on ACP other than Claude cannot hide a skill. They are in `agent-tools.json` with `tools.*` RPCs of their own, not in the settings document as in T3. **Done 2026-12-28:** MCP OAuth, with a client ID you registered where the server registers none (#46510; `tools.signIn` and friends, not `provider.mcpSignIn.*`, and no Client ID Metadata Documents). **Open:** agent-added project servers (#45362); gateway `mcpGateway.*` (#47943); MCP Apps `mcpApps.*` (#29803); milestones to outside agents (#40774, #41141) | M–L | `agent_tools/`, adapters, core + apps |
| G4 | **Linked environments, deep** | `peerLinks.subscribeThread/threadHistoryPage/threadItem` (read peer threads before/without pairing, #39406); `pairLink/pairClient` (link through a linked machine, #40036); `names`, batch link (#39426), renewing links (#39399); `answerRequest` from read-only thread (#39439); `thread.link-origin.adopt` | M | `peer_links.rs`, `mcp/environments.rs`, `remote.rs` |
| G5 | **Thread organisation** | **Done 2026-12-20:** moving a thread to another project or folder of its machine (#47234: `threads.moveWorkspace`, `thread.workspace.move`). T3's "scratch" target is left out. **Open:** `projects.createFromThread`-style moves for worktrees; thread groups across projects/machines (#51000, experimental); provider-native goals for Antigravity/OpenCode (#42905, #44462, #46466, #50937; `native_goal` field exists, no state) | M | `orchestration/commands/thread.rs`, adapters |
| G6 | **Multi-repository projects** ("tracked folders") | `workspace.{listFolders,scanFolders,taskFolder,addTaskFolderRepository,layoutCommands,approveLayoutCommands}`; worktree per repo (#35925); approved layout commands (#42386); cleanup across repos (#40119); PRs from all repos (#44399); scoped search (#44705) | L | `Project` model, `store.rs` migration, `worktree_setup.rs`, `vcs*.rs`, `checkpoint.rs`, `git_workflow`, `pr_watcher.rs`, `workspace.rs` |
| G7 | **Durable workflows** | `workflows.{about,answer,cancel,counts,deleteDefinition,get,getDefinition,resume,saveDefinition,subscribe}`; subjects, tags, pools, withdrawable/described questions, agent steps (#38882, #42517, #42518, #42506, #42515, #48616, #49582, #51185) | L | new `workflows/` beside `orchestration/`, store tables, scheduler/webhook triggers, core + apps |
| G8 | **Providers & accounts** | **Done 2026-12-21:** several Claude accounts, Claude sign-in and sign-out from the apps, MCP sign-in from the thread, single subagent stop, background reports. **Left out by choice:** Claude reset credits, which need the account's token. **Open:** ACP registry providers/sessions: `server.{list,set,disable}AcpRegistryProvider`, `logoutAcpRegistry`, `{list,import,delete}AcpRegistrySession`; `provider.auth.{respond,removeMethod}`; `provider.chatgpt.handoff.subscribe`; `provider.uploadFeedback`; load balancing across instances (`loadBalancing*`, Domovoi has failover only); agent setup without a terminal for Codex/Antigravity (#49783, #49448, #36419) | M | `acp_registry.rs`, `claude_acp/`, `codex_account.rs`, `failover.rs`, `rpc/provider.rs` |
| G9 | **Trackers, forges, secrets** | Jira Cloud (+ internal notes vs replies, #38003, #39942); Forgejo, GitCafe, Azure DevOps, Bitbucket, TanStack Source; 1Password secret provider (#25709, #31652, #31670; Domovoi parses then refuses it) | M per host | `rpc/issues/`, `rpc/source_control/`, `secrets.rs`, `server_admin.rs:679` |
| G10 | **Speech** | server speech-to-text (local + OpenAI/xAI/OpenRouter/ElevenLabs), custom words, filler removal, post-processing; read-aloud TTS with word alignment (#35910) | M–L | new `speech/`, settings; apps for playback (or use OS TTS client-side only) |
| G11 | **Smaller server items** | sparse worktrees in `domovoi.json` (#26820); PR-stack auto-merge (#41809); file previews: `.dmg`, GBK/CP949, encrypted archives, EPUB read-along; preview browser profiles + recording (`browserProfiles`, `browserRecording*`) | S each | `worktree_setup.rs`, `pr_watcher.rs`, `document_text.rs`, `preview/` |
| G12 | **Client parity for `Kept` methods** | 88 served methods without a screen: PR page (19), preview browser tabs (11), repository sign-in, lookup and publish (9), admin (7), VCS (5), resource telemetry (5), thread reads (4), issue editing, labels, assignees, reactions and linked threads (4), bots (4), ACP registry (4), and smaller groups (`domovoi_api::kept` names each). **Done 2026-12-28:** every app clones a repository as a project, and files, comments on and closes issues. `just parity` enforces that the apps keep up with the core | L (spread) | core `requests.rs`/`view.rs`, apple/android/raven shells, `tools/parity.py` |

### Out of scope (recommend not porting)

| Upstream | Why |
|---|---|
| T3 Connect / cloud relay, Clerk, `cloud.*`, managed tunnels | Domovoi has its own iroh P2P remote access. |
| `guestShare.create` (guest watches a thread over T3 Connect) | Depends on T3 Connect; revisit only as an iroh/tunnel-based share (see Phase 7 optional). |
| `device.*` (Simlock/EAS simulator and emulator pools, 11 methods) | Expo/EAS-specific; Domovoi drives a preview browser, not devices. |
| `server.updateServer*`, `getNpmRelease`, `commitDesktopUpdate`, `server.probe` | npm/Electron update path; Domovoi ships native installers. |
| Cursor and Muse drivers | Closed protocols; reachable via ACP if they ship ACP. Keep the names in `policy.rs`. |
| Web-only prefs (fonts, sidebar layouts, glass, snap-shot, GitHub star prompt) | Native apps own their own appearance settings. |

## Plan

Ordered by dependency and value-per-effort. Each phase ends green on
`just check`, `cargo test --workspace`, and `just parity`.

### Phase 0 — Correctness backlog (1–2 weeks)

Close the confirmed "Open findings" in `upstream-t3code.md` before adding
surface, starting with data-loss/safety ones:

1. Done 2026-12-19: `git_workflow.rs` acts on the branch read before the step
   (#47553 et al.), restores the index on hook rejection, and reports a recorded
   commit as success (#50993, #47444); no branch switch under a working thread (#49294).
2. Done 2026-12-19, except #49490 (a fresh-session task's background work):
   `scheduled_tasks.rs` keeps runs across restarts and clock steps (#49223,
   #49417, #47732, #47722), edits keep source and pending run (#46583, #45031),
   no worktree in non-git projects (#45560).
3. `process.rs`: Linux children of a killed server (#48077). `PR_SET_PDEATHSIG`
   fires when the thread that spawned the child exits, and Tokio retires
   threads, so this needs a spawning thread of its own.
4. Done 2026-12-19: subagent cleanup on delete, `thread_read` answers, shared
   settle script, plain-folder worktree request (#45963, #44542, #44491,
   #44799). Also sparse reviews, ignored files under pattern-like folders
   (#49131, #48781) and replaced usage logs (#46581).
5. Done 2026-12-20: grapheme-safe truncation and NFC/final-sigma folding helpers in
   `util.rs`, applied at the listed sites.

Each fix gets a regression test that fails first, as in the existing audit.

### Phase 1 — Protocol foundation (done 2026-12-20)

Row G1 above says what became of each item. The list is kept as it was planned.

Needed before new features grow the contract.

1. **Forward compatibility** in `domovoi-model`: unknown enum values decode to
   an `Unknown` variant, unknown fields ignored, unreadable optionals dropped.
   Add golden tests with fields from upstream v0.1.15 fixtures.
2. **Snapshot transport**: enable zstd (drop `no_zstd()` for API routes),
   ETag/`If-None-Match` → 304 on snapshot reads (reuse `http.rs:494` logic).
3. **Streaming text deltas**: wire-only delta frames for in-progress assistant
   items; core `delta.rs` applies them. Measure with `tools/perf.py`
   (target: ≥70% fewer bytes for an active turn).
4. **Sparse settings / config**: send defaults-elided settings and
   ServerConfig, behind `sparseWire` negotiation.
5. **Batched acks**, ping suppression under traffic.
6. **Incremental terminal attach** with a cursor, coalesced output.
7. Window pruning, folded completed turns, compact settled bodies (core +
   server together).

Exit: `docs/performance.md` updated with before/after for each item.

### Phase 2 — Agent toolkit quick wins (2 weeks)

Items 1 to 3 were done on 2026-12-20.

1. `run.output.submit`: optional JSON Schema on `delegate_task`/launch; child
   validates and submits; parent gets a typed result. (Prerequisite for
   workflow agent steps.)
2. Background waits: `background_wait` MCP tool + "Input needed" status when
   a waited-on task asks a question.
3. Machine-load warnings from `rpc/telemetry.rs` thresholds → thread notice +
   agent instruction.
4. Agent feedback: `report_problem` tool, `agentFeedback.answerRequest`,
   scrubbed local store.
5. Small RPCs: `shell.openInEditor`, `vcs.refreshBranch`,
   `orchestration.getOlderSettledThreads`, `searchThreadStream`,
   `subscribePromptSuggestion`, `thread.visit-recorded`,
   `server.getProviderRuntimeModeLimits`, `server.reportClientActivity`.
6. Provider-native goals state for Antigravity/OpenCode (uses existing
   `native_goal` capability).

### Phase 3 — MCP client, registry, per-thread tools (4–5 weeks)

Items 1 to 3 were done on 2026-12-20.

1. `mcp_client/` registry: stdio + streamable HTTP servers, stored in settings
   with env-var references (secrets via `secrets.rs`), import from
   Claude/Codex/OpenCode configs. RPC `tools.list`, `tools.agentMcpServers`.
2. Inject configured servers into each adapter's launch (Claude, Codex,
   OpenCode, pi, ACP `mcpServers`).
3. `thread.tool-overrides.set`: per-thread enable/disable of servers and
   skills; `disabledSkills` setting.
4. MCP OAuth (PKCE, dynamic + user-registered client); `provider.mcpSignIn.*`;
   sign-in from a thread warning.
5. Agent-added project servers with user approval.
6. Gateway (`mcpGateway.*`): one HTTP endpoint re-serving signed-in servers to
   all agents; policy switch `mcpGatewayEnabled`.
7. MCP Apps (`mcpApps.*`): render tool UI resources through the existing
   artifact runtime sandbox.
8. Milestone stream to outside agents.

### Phase 4 — Threads across projects and machines (2–3 weeks)

Item 1 was done on 2026-12-20.

1. `threads.moveWorkspace` / `thread.workspace.move`: same-machine project
   move, carrying tasks (`move_thread_tasks` exists), worktree, checkpoints;
   refusals for dirty/out-of-git workspaces (#49679).
2. Linked environments: `peerLinks.subscribeThread`, `threadHistoryPage`,
   `threadItem`, `answerRequest`, `names`, `pairLink`/`pairClient`, batch link,
   renewing links; `thread.link-origin.adopt`.
3. Thread groups (behind a Labs flag), spanning linked machines.

### Phase 5 — Multi-repository projects (5–6 weeks)

1. Model: `Project` gains `folders[]` (primary + tracked); migration keeps
   single-folder projects unchanged.
2. `workspace.*` RPCs: list/scan folders, task folders, add repository,
   layout commands with human approval.
3. Worktree per repository in `worktree_setup.rs`; checkpoints, diff, VCS
   status, cleanup and `machine_handoff` across all repos (incl. dirty
   secondary-repo refusal, #50112).
4. PR list/watch across repos; search scoped to tracked folders.
5. Sparse worktrees from `domovoi.json` (#26820) land here.

### Phase 6 — Durable workflows (6–8 weeks)

Depends on Phases 2 (typed results, background waits) and 5 (one workspace).

1. Storage: definitions, runs, steps, questions, subjects, tags, pools —
   event-sourced like `orchestration/`, resumable after restart.
2. Engine: steps = agent turn (typed output), code/command, wait (schedule,
   webhook, PR state), human question (described choices, required reason,
   withdraw, who answered); concurrency pools.
3. Triggers reuse `scheduled_tasks.rs` and `webhooks.rs`.
4. RPC `workflows.*` (10 methods) + agent tools; settings
   `workflowsEnabled`, `workflowSkippedRunsKept`; policy switch.
5. Rename internal `workflow_stop` (subagent stop) to avoid the clash, keep an
   alias for one release.

### Phase 7 — Integrations (rolling, M each)

Priority by expected demand:
1. 1Password secret provider (`op` CLI; lift the refusal in `server_admin.rs`).
2. Jira Cloud tracker (internal notes vs public replies).
3. Bitbucket, Azure DevOps, Forgejo remotes/issues (the `rpc/issues/` and
   `rpc/source_control/` traits already abstract hosts).
4. ACP registry provider/session management (7 methods), `provider.auth.respond`
   / `removeMethod`, ChatGPT handoff, Claude reset credits, provider feedback
   upload, Codex/Antigravity install-and-sign-in flows.
5. Load balancing across provider instances, extending `failover.rs`.
6. Speech: server STT (local whisper-class model + cloud keys) and read-aloud;
   alternatively ship read-aloud with OS TTS in the apps first (S) and do server
   speech later.
7. PR-stack auto-merge; extra file previews; preview browser profiles and
   recording.
8. Optional: guest share over Domovoi's own tunnel.

### Phase 8 — Client parity (parallel track, from Phase 1 on)

Run alongside server phases; one owner per platform.

1. Burn down the 97 `Kept` methods, largest first: PR page (19), repositories
   (13), preview tabs (11), issues CRUD (8). Each method moved to `Client` in
   `domovoi-api` once a core request + view exists; `just parity` enforces all
   shells.
2. Every new server feature from Phases 2–7 ships with core view-model + at
   least the desktop shells; mobile follows within the same release or gets a
   `parity-allowlist.toml` entry with a reason.
3. Command palette and saved views (upstream web staples) in the desktop
   shells.

## Tracking

- One issue per G-row; label by phase.
- Keep this page and `upstream-t3code.md` in sync; re-run the method diff when
  re-pinning:

```sh
T=.reference/t3code/packages/contracts/src
{ awk '/^export const WS_METHODS = \{/,/^\}/' $T/rpc.ts
  awk '/^export const ORCHESTRATION_V2_WS_METHODS = \{/,/^\}/' $T/orchestrationV2.ts; } \
  | grep -oE '"[a-zA-Z]+\.[a-zA-Z.]+"' | tr -d '"' | sort -u > /tmp/up.txt
grep -oE '^\s+"[a-zA-Z.]+" =>' crates/domovoi-api/src/lib.rs | grep -oE '"[^"]+"' \
  | tr -d '"' | sort -u > /tmp/dm.txt
comm -23 /tmp/up.txt /tmp/dm.txt   # upstream methods Domovoi lacks
```

## Rough timeline (one server dev + one client dev per platform)

| Phase | Weeks | Cumulative |
|---|---|---|
| 0 Correctness | 1–2 | 2 |
| 1 Protocol | 2–3 | 5 |
| 2 Toolkit quick wins | 2 | 7 |
| 3 MCP client | 4–5 | 12 |
| 4 Threads across projects/machines | 2–3 | 15 |
| 5 Multi-repo projects | 5–6 | 21 |
| 6 Workflows | 6–8 | 29 |
| 7 Integrations | rolling | — |
| 8 Client parity | parallel | — |

Upstream lands ~270 commits a day, so plan a re-pin and delta triage at the end
of each phase rather than chasing `main` continuously.
