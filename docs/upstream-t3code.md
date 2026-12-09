# Upstream T3 Code

Domovoi's server began as a Rust rewrite of T3 Code and kept T3 Code's wire
protocol, API and defaults. The default settings, keybindings and capabilities
in `apps/server/defaults` are taken from t3code v0.1.11 (`59651c1761`); see
their [NOTICE](../apps/server/defaults/NOTICE.md). This page records what
upstream changed after that pin, which of it Domovoi already has, what is still
missing, and what each upstream fix means for the Rust server.

The reference checkout in `.reference/t3code` is at **v0.1.15**
(`4a68c84103`, 2026-12-07). `.reference/` is ignored by Git; nothing in the
build, the tests or the tooling reads it.

## The pin, and how far upstream has gone

| Ref | Commit | Date | What it is |
|---|---|---|---|
| `f313d0a` | `f313d0a6cb` | 2026-11-13 | The first clone, between v0.1.9 and v0.1.10 |
| `v0.1.11` | `59651c1761` | 2026-11-20 | The pin: the defaults, and the last version Domovoi matched |
| `v0.1.12` | `ca81b7b97a` | 2026-11-25 | Multi-repository projects, workflows beta, linked threads |
| `v0.1.13` | `bc0f04da94` | 2026-11-26 | Workflow subjects and pools |
| `v0.1.14` | `c0eed7328d` | 2026-12-05 | Jira, machine load, thread moves, MCP management |
| `v0.1.15` | `4a68c84103` | 2026-12-07 | The wire-performance series (`[NBR]`), agent setup, read-aloud |

That is **4,697 commits from 436 authors in 17 days**, about 276 a day:

| Range | Commits | `fix` | `feat` | `perf` |
|---|---|---|---|---|
| v0.1.11..v0.1.12 | 1,092 | 738 | 60 | 42 |
| v0.1.12..v0.1.13 | 401 | 374 | 9 | 9 |
| v0.1.13..v0.1.14 | 2,681 | 2,400 | 82 | 27 |
| v0.1.14..v0.1.15 | 523 | 424 | 24 | 61 |

At the time of writing `origin/main` is 58 commits past v0.1.15 (up to
`2026-12-08`), including thread groups and background-task alerts in
v0.1.16 nightlies. Nothing here covers those.

## Regenerating the worklists

Everything below is derived from the checkout, so it can be rebuilt:

```sh
cd .reference/t3code
git fetch origin && git checkout --detach v0.1.15
git log --no-merges --date=short --format='@@@%h%x09%ad%x09%s' --name-only \
  v0.1.11..v0.1.15 > ../../.reference/upstream-audit/raw-log.txt
python3 ../../.reference/upstream-audit/classify.py    # buckets by changed path
```

`classify.py` — a short script written for this audit and kept with the
scratch files under `.reference/upstream-audit/`, which Git ignores — sorts
each commit by the paths it touches rather than by the scope in its subject (a
`fix(web)` commit that also changed the server belongs to the server), and
writes `commits.json`, one TSV per bucket, and the `reports/` the audit is
built from.

Of the 4,697 commits:

| Class | Commits |
|---|---|
| Server or packages, in an audited bucket | 1,790 |
| … of those, about a feature Domovoi does not have | 93 |
| Client only (`apps/web`, `apps/mobile`, `apps/desktop`, `native`) | 2,039 |
| `packages/client-runtime` or `packages/shared` only | 757 |
| Infra, build and docs | 12 |
| Server files, outside every bucket (mostly the workflows engine) | 99 |

The audit backlog is therefore **1,697 commits**. They are bucketed as
authentication and access (130), paths, secrets and previews (374), providers
(501), the agent toolkit and MCP (349), tasks, forges and usage (185), and
terminal, service and persistence (158).

## What upstream has that Domovoi does not

Each item is a feature with no counterpart in the Rust server, with the pull
requests that introduced it and the part of Domovoi a port would touch. Sizes
are rough: a week of work is "medium", several weeks "large".

### Durable workflows (large)

Runs that coordinate agents, code, schedules, webhooks and human approvals,
with questions, subjects, tags and concurrency pools. #38882 (server), #38884
(clients), #42517 (subjects), #42518 (pools), #42506 (withdraw a question),
#42515 (described choices, required reasons, who answered), #48616 (one
workspace), #49582 (agent steps).

Domovoi has the pieces it would be built from — scheduled tasks, webhooks,
delegation, approvals — but nothing that runs a multi-step definition and
survives a restart. A port needs a run model beside `orchestration/`, a
`workflow` contract, and a client. Note the name clash: Domovoi's
`workflow_stop` tool stops a subagent, and has nothing to do with this.

### Multi-repository projects, "tracked folders" (large)

One project and thread covering several repositories, with worktrees per
repository (#35925), layout commands approved by a person (#42386), cleanup
across them (#40119), pull requests from all of them (#44399), search scoped to
them (#44705). Domovoi's `Project` is one folder and `worktree_setup.rs` assumes
one repository.

### Moving and handing off threads (medium)

Move a thread between projects on one machine or between machines (#47234,
#44775), import a conversation from a linked machine (#44773), hand one off
(#44774), with refusals when a secondary repository is dirty (#50112) or the workspace is outside Git
(#49679). Domovoi has `thread_transfer` for worktrees but no project move.

### Linked environments, deeper (medium)

Domovoi has peer links (`peer_links.rs`, `mcp/environments.rs`). Upstream added
reading a linked machine's threads before pairing (#39406), connecting from a
read-only thread (#39439), linking through a machine that is already linked
(#40036), batch linking (#39426), links that renew as they are used (#39399).

### MCP: management, gateway, per-thread servers (medium)

Manage and import MCP servers in Settings (#47948), a gateway that serves
T3-signed-in servers to every agent (#47943), servers and skills per thread
(#45175), servers that name environment variables instead of writing keys
(#45306), agents adding a server for a project (#45362), an OAuth client the
user registered (#46510), sign-in from a thread's warning (#39921), MCP Apps
rendered from tool calls (#29803), milestones streamed to outside agents
(#40774, #41141).

Domovoi serves its own MCP server (`apps/server/src/mcp/`) and has no client
for other servers, no registry of them, and no MCP Apps.

### Typed turn results and background waits (small)

A turn that returns a validated structured result (#38874, #43460), and
`t3_background_wait` so a waiting turn can be told when its work needs a person
(#47243, #51045). Domovoi's `thread_wait` waits on a thread, not on a
background task, and its turns return text.

### Thread groups, native goals, feedback (small, mixed)

Group related threads across projects and machines (#51000, experimental),
provider-native goals for Antigravity and OpenCode (#42905, #44462, #46466,
#50937), and agents that report a problem they hit (#35871, #47721). Domovoi
carries a `native_goal` capability field but no goal state.

### Issue trackers and forges beyond today's (medium, per host)

Jira Cloud as a tracker (#38003) with internal notes versus customer replies
(#39942), Forgejo and GitCafe issues (#19261, #39158), Azure DevOps work items
(#19261), TanStack Source behind a flag (#40207), Bitbucket remotes. Domovoi's
`rpc/issues.rs` serves GitHub, GitLab and Linear, and lists the rest as hosts it
cannot browse.

### Smaller things

- **Machine load**: warn when a host is short of memory or disk, and tell the
  agent (#44713, #44714, #45273). Domovoi already serves
  `subscribeResourceTelemetry` (`rpc/telemetry.rs`); the warnings are missing.
- **Read aloud** of replies across clients (#35910). Nothing in Domovoi.
- **Secret providers**: reference a 1Password item instead of a value (#25709,
  #31652, #31670). Domovoi parses the setting and refuses the driver.
- **Agent setup** from the app: install and sign in to Claude Code, Codex and
  Antigravity without a terminal (#49783, #49448, #36419). Domovoi installs the
  Claude runtime (`claude_acp/install.rs`) and manages Codex; the rest is
  client work.
- **File previews**: `.dmg` (#48518), GBK/CP949 text (#50673),
  password-protected archives (#44008), EPUB read-along (#44015). Domovoi's
  document extraction covers Office and EPUB text, not these.
- **Sparse worktrees** (#26820) written in a project's `domovoi.json`.
- **Auto-merge of a pull-request stack** (#41809); Domovoi's auto-merge is per
  pull request.
- **Simlock device pools** for simulators and emulators (#25259, #37363). No
  counterpart; Domovoi drives a preview browser, not devices.

## Protocol and contract ideas

The wire work is the part most worth reading, because Domovoi speaks the same
protocol. Upstream marked 14 commits `[NBR]` (Dec 6) and landed them together:

| PR | Change | State in Domovoi |
|---|---|---|
| #48474 | zstd, `ETag`/`304` on snapshot reads | gzip and brotli only, `no_zstd()` in `http.rs`; ETag on static assets only |
| #48441 | stream wire-only text deltas (80%+ smaller active turns) | turn items are sent whole |
| #48467 | shell snapshots 80% smaller, live shell wire 60% | `packed.rs` already packs snapshots (233 MB → 77 MB); `wire/shell.rs` already has `snapshot-required` |
| #48486 | ServerConfig and settings 70%+ smaller, sparse settings | settings are sent whole |
| #48446 | provider config 70–90% smaller | — |
| #48440 | batch WebSocket acks, no pings under traffic | one ack per message |
| #48490 | incremental terminal attach, coalesced output, deduped preview frames | `terminal/replay.rs` replays a screen; no incremental cursor |
| #48472 | prune off-window messages on bounded snapshots | bounded by thread, not by window |
| #48522 | defer completed folded turns behind a "Worked for" anchor | — |
| #48506 | preview-compact settled reasoning, subagent and checkpoint bodies | — |
| #48483 | cut full-projection prefetches and visit/activity churn | — |
| #48480 | gate hidden diff fetches, trim VCS status payloads | — |
| #48443 | scope keep-alive to local environments | client only |

Three more contract changes matter even without the performance work:

- **Forward compatibility** (#40490, #41236): an older client drops unknown
  values in a response instead of failing, and an unreadable optional field is
  dropped rather than sent as null. Domovoi's typed model decodes strictly.
- **ACP schema v1.35.0** (#46397) for `packages/effect-acp`. Domovoi's ACP
  adapter declares protocol version 1 (`adapters/acp.rs:137`) and implements the
  subset its providers need.
- **Contracts grew** by 88 files changed and 8,121 lines added, including nine
  new files: `workflow.ts`, `workspaceFolders.ts`, `agentTools.ts`,
  `agentFeedback.ts`, `milestones.ts`, `readAloud.ts`, `relayHostRequests.ts`,
  `orchestrationV2ShellWire.ts`, `canonicalDigest.ts`.

## The audit of the fixes

Every server-relevant commit in the backlog was triaged against the Rust code
with one verdict: `affected` (the same defect exists here), `not-affected`,
`not-applicable` (the mechanism does not exist here), or `follow-up` (it needs
a live provider, a client change, or a decision). `affected` required a
`file:line`, which is what made the difference between a guess and a finding:
an early reading of this page claimed Domovoi lacked machine-load telemetry
until a grep found `subscribeResourceTelemetry` in `rpc/telemetry.rs`.

The triage worked from `commits.json` in slices of about a hundred commits, by
the bucket table above. Each slice's report is a table of one row per commit
and is regenerated by `render_audit.py`; `affected` and `follow-up` rows were
checked again by hand before a fix.

### Coverage

Every one of them is triaged, by bucket:

| Slice | Commits | affected | not-affected | not-applicable | follow-up |
|---|---|---|---|---|---|
| A: authentication and access | 130 | 6 | 20 | 104 | 0 |
| B: paths, secrets and previews | 374 | 54 | 104 | 199 | 17 |
| C: provider drivers | 501 | 99 | 105 | 275 | 22 |
| D: the agent toolkit and MCP | 349 | 61 | 90 | 92 | 106 |
| E: tasks, forges and usage | 185 | 45 | 31 | 108 | 1 |
| F: terminal, service and persistence | 158 | 18 | 36 | 103 | 1 |
| Outside every bucket, by hand (contracts-only) | 22 | 0 | 7 | 15 | 0 |
| **Total** | **1,719** | **283** | **393** | **896** | **147** |

That is all 1,697 commits of the backlog plus the 22 the path buckets did not
claim. The fixed and open findings below are what the triage turned up.

### Fixed in this pass

Each fix is the smallest change that passes the lint gate, with a regression
test that fails before it — except the Pi extension, which has no harness here
and is checked by parsing only.

| Upstream | The defect it fixes here | Fix | Test |
|---|---|---|---|
| #48016 | `peerLinks.list` dialled every peer, and a linked read worked, even with Linked environments off or locked off | `peer_links.rs`: `list` probes nothing and reports each link as unusable with the reason, and `resolve` refuses with the same message `link` uses | `a_link_listed_while_the_feature_is_off_says_why` |
| #49200 | resource telemetry and diagnostics sent each process's whole command line, arguments included | `rpc/telemetry.rs`: `command` is the program's name, never its argv | `a_process_argument_never_reaches_a_client` |
| #46567 | a `Content-Type` parameter that merely named form encoding made a JSON body a form | `webhooks.rs`: the media type is compared, not a substring | `a_mislabelled_content_type_and_repeated_parameters_read_as_one_value` |
| #46606 | `[]` inside a property's own name (`marker[]suffix`) was read as an array wildcard | `webhooks.rs`: a wildcard is a whole segment ending in `[]` | `brackets_inside_a_property_name_are_literal` |
| #49195 | a repeated webhook parameter resolved to its last value in `{{query}}` and its first in `{{query.name}}` | `webhooks.rs`: the first value, everywhere | same test as #46567 |
| #41200 | the server's git commands could trigger Git's auto-maintenance, holding a big repository's lock while a turn waited | `process.rs`: `-c maintenance.auto=false -c gc.auto=0` on every server git command | `the_server_s_own_git_never_starts_auto_maintenance` |
| #41666 #41725 #41777 | `git rev-parse` output was `.trim()`ed, so a repository whose path ends in a space resolved to a folder that does not exist | `util::without_line_ending`, used at five sites in `vcs.rs`, `vcs_ops.rs` and `checkpoint.rs` | `a_path_keeps_the_spaces_trim_would_eat` |
| #44250 | `list_thread_pull_requests` with `states: []` filtered out every pull request instead of filtering none | `mcp/pull_requests.rs`: an empty list means no filter | `an_empty_states_list_filters_nothing` |
| #47364 | a dotfile search lost its leading dot, so `.env` was searched as `env` | `workspace.rs`: a dot is a prefix only as `./` or `../` | `a_dotfile_query_keeps_its_dot` |
| #49258 | Auto-accept edits approved any `edit`/`write` call, including a path outside the thread's folder or through a symlink leading out | `adapters/pi_extension.ts`: the path is resolved (`~`, `@`, `file://`, Unicode spaces) and must stay inside `ctx.cwd` after `realpath`; anything else asks | the embedded extension has no test harness here; checked with `esbuild --loader=ts` |
| #43541 | checking a secret source — which reads a secret store — needed only `settings:write` | `server.checkSecretSource` requires `providers:manage` (`domovoi-api` table, `permissions.rs`) | `payload_dependent_rules` |
| #41979 | a settings patch naming project scripts the host runs needed only `settings:write` | `permissions.rs`: `defaultProjectScripts` also requires `orchestration:operate`, as `projects.mutate` already did | `payload_dependent_rules` |

### Open findings

These were confirmed against the code and are not fixed yet; each needs either
a larger change than this pass could test safely, a live provider, or a
decision. They are the top of the list, not all of it: the full per-commit
tables are in the audit's reports.

| Upstream | Finding | Where |
|---|---|---|
| #49294, #49260 | a branch switch is allowed in a checkout a thread is working in, and branch search misses a Greek final sigma | `vcs_ops.rs:156`, `vcs.rs:330` |
| #47553, #47532, #47526, #47617 | a push, commit or new branch acts on whatever branch the checkout is on when the step runs, not the one read before it | `git_workflow.rs:1316, 1345, 728, 1165` |
| #50993, #47444 | a commit rejected by a hook leaves files staged; a commit that Git recorded is reported as a failure | `git_workflow.rs:1345` |
| #49131, #48781 | the review diff drops untracked files in a sparse checkout; `check-ignore` reads file names as globs | `vcs_ops.rs:414`, `workspace.rs:549` |
| #49231 | a file's match count never says it was capped at 100 | `workspace.rs:470-474` |
| #50673, #50419, #45725 | CP949 diffs are decoded as UTF-8; a relative `.git` pointer is resolved beside the symlink; a remote's changed default branch is not noticed | `vcs_ops.rs:112`, `vcs.rs:88, 141` |
| #50285, #48780, #49391, #50423 | imported Claude titles keep their preamble; Windows path case makes a duplicate project; a cancelled scaffold leaves its folder; a cleanup says "1 days" | `agent_sessions.rs:568`, `store.rs:237`, `rpc/projects.rs:191`, `server_admin.rs:330` |
| #44845, #49309 | a repository path containing a space is keyed differently, or not at all | `agent_sessions.rs:1506, 1525` |
| #46583, #45031 | editing a one-minute-interval task moves its pending run; an edit rewrites its creation source to `web` | `scheduled_tasks.rs:116, 767` |
| #49223, #49417, #47732, #47722, #49490 | a restart loses a one-time run it never sent, skips a fixed-time slot, stops watching the run's turn, and a clock that steps back re-arms a fired slot | `scheduled_tasks.rs:1098, 1118, 1444` |
| #46581 | a usage transcript replaced by an atomic rename is resumed at the old offset | `usage.rs:459` |
| #45560 | a scheduled worktree task in a project that is not a Git repository tries to provision a worktree | `scheduled_tasks.rs:624` |
| #45908, #43633, #46145, #46500 | search and review reads lowercase without folding a final sigma, do not normalise to NFC, and trim a branch or file name's real spaces | `pull_requests.rs:811`, `github.rs:441`, `gitlab.rs:1149, 1475` |
| #44481, #44769, #46740, #47038, #47027 | a title or search snippet is cut by code point, splitting a flag, a joined emoji or a combining mark | `mcp/tasks.rs:343`, `mcp/threads.rs:327`, `rpc/orchestration.rs:316-329` |
| #45963, #44542, #44491, #44799, #46662 | the toolkit: a deleted thread leaves its subagent threads, `thread_read` drops question answers, forks and side chats share a worktree's settle script, a worktree request in a plain folder fails, an unlinked pull request comes back | `commands/thread.rs:304`, `mcp/threads.rs:180`, `project_scripts.rs:176`, `commands/launch.rs:89` |
| #48286 et al. | provider details: an OpenCode MCP tool name over 64 characters, `apply_patch` rendering as a generic tool, musl hosts fetching glibc agents, an Antigravity choice colliding with `_t3/empty` | `opencode.rs:177, 2536`, `acp_registry.rs:75`, `antigravity/mod.rs:890` |
| #48077 | a SIGKILLed server leaves its Unix children running (no `pdeathsig`) | `process.rs:77` |
| #41884, #41495 | "revoke all other sessions" can miss a session created by an exchange still in flight; `service install`/`uninstall` does not restore `-.slice`'s oomd watch | `auth.rs:305, 518`, `service.rs:204, 223` |

Also confirmed and not fixed, from the toolkit and provider slices: a rollback
leaves the discarded turn's plan active (`rollback.rs:36`); a rewound fork
loses its inherited conversation (`message.rs:441`); a schedule-launched
thread's follow-ups go to its first run's session (`message.rs:167`);
`link_issue` can store a link under another project (`issues.rs:256`); an
`until: checks` pull-request watch ends on the first failing check
(`pr_watcher.rs:124`); a slash command sent mid-turn is steered into the turn
and replaces its task; a non-zero Antigravity shell exit is recorded as
completed (`acp.rs:2824`); OpenCode's accept-for-session grants project-wide
(`opencode.rs:1959`); and an over-large document part is dropped whole
(`document_text.rs:363`).

### Failures that predated this work, both now resolved

- The workspace's test targets did not build: `apps/server/tests/rpc_calls.rs`
  and `apps/domovoi-core/tests/client_replay.rs` include
  `fixtures/native/antigravity-plan.md`, which commit `5e58ea6` referenced but
  never added. The fixture is restored here (a two-section plan whose diagrams
  the tests pin by title and kind), and both tests pass with it:
  `mermaid_diagrams_are_drawn_for_clients` and
  `antigravity_plan_diagrams_render_inline_and_open_in_artifacts`.
- `just check`'s lint gate failed on four `serde_json::Value` uses in
  `apps/server/src/usage.rs`, a file this audit otherwise did not touch. The
  module reads OpenCode's stored session messages, which are that program's
  JSON; it now says so in an `expect` naming the reason, as `webhooks.rs` does
  for a hook's body. The gate passes workspace-wide.

What was verified here: `cargo test --workspace --no-fail-fast` — every
target passes except two assertions that depend on load, each of which passes
when run alone:

- `remote_access::an_app_on_this_machine_signs_in_by_writing_a_file`
  (the local descriptor's timing)
- `provider_turns::antigravity_reports_limits_skills_titles_and_batches`
  (a quota read once a minute)

And: the lint gate above, and the pi extension parsing with
`esbuild --loader=ts`.

## What is not applicable

Upstream's own clients (`apps/web`, `apps/mobile`, `apps/mobile-nitro`,
`apps/desktop`, `native/`) are 2,039 commits; Domovoi's apps are native and
share none of that code. `packages/client-runtime` and `packages/shared`
(757 commits) are client logic Domovoi owns in Rust; where a fix there changes
the wire, it appears in the audit through `packages/contracts`. Features
Domovoi does not have account for 93 more in the buckets; across every
class, the workflows engine is 212 commits, T3 Connect and relay 46, device
pools 17, Cursor and Muse 6.

## Re-pinning again

1. `git -C .reference/t3code fetch origin && git checkout --detach <tag>`.
2. Regenerate `raw-log.txt` and `commits.json` with the commands above.
3. Re-triage the new range only: `git log --no-merges v0.1.15..<tag>`.
4. Update the tables here and the reference in this page and in
   `apps/server/defaults/NOTICE.md` if the defaults are re-taken.
