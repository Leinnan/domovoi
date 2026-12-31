# Tags and richer search — Phase 0 research note

Sources: `lwa_fm` @ `555bd88`, `t5code` @ `7c8df19b` (`dev/tags`; the branch now sits at `35169c87`, so re-check line numbers after rebases). Research only; no code changed.

**Verification status.** `t5code` claims (field locations, `tag_set` handler, `tags: None` in `derive.rs`, `SearchThreadsInput`, `ShellStatus`, the settings fields) were re-checked against the working tree on 2026-12-30. `hidden_thread_tags` / `hide_tagged_threads` are referenced only by the settings type and tests. `lwa_fm` is not checked out next to this repo, so every `lwa_fm` file/line citation is **unverified from this tree** and was taken from the `555bd88` review; re-confirm before copying behaviour. Line numbers are approximate pointers, not contracts; prefer symbol names.

## 1. Summary

The `lwa_fm` search model ports well: a query is a list of chips, each with a text token, so typed text, pasted text, chips, saved searches and autocomplete all share one grammar. Copy the grammar/round-trip, the token-under-caret autocomplete flow, the chip-input interaction rules, the `HELP` table pattern, and the saved-search/recents shape.

Four things change relative to the plan's assumptions:

1. **Thread tags already exist on the wire and in storage.** `AppThread.tags: Option<Vec<String>>`, `ThreadShell.tags`, the `thread.tag.set` command, validation, a `thread.tags-updated` event, and conformance tests are all in place. They are unused by the core and every client, and `Thread::shell()` currently drops them (`tags: None`). Phase 2 must decide whether the new tag system builds on this field or sits beside it.
2. **"Status" as described in the plan mixes two axes.** `ShellStatus` has six variants (`approval, working, failed, interrupted, completed, idle`); `settled`, `snoozed`, `archived`, `pinned`, `plan-ready`, `unread` are independent flags/sections, not statuses. Phase 1.2 should define the vocabulary as two axes (or as virtual tags) rather than one status list.
3. **`searchThreads` cannot serve archived threads or metadata filters today.** It hard-excludes archived/side-chat/deleted threads, scans only user/assistant message text, and has no tag/status/date filter. Combining content hits with `status:archived` or with metadata filters needs server changes in Phase 4.
4. **No client has a token/chip input.** Each client builds one from existing primitives (~300–600 lines); the tags settings page follows each client's existing Projects settings page. The shared core carries the model, so per-client work is rendering plus events.

## 2. Comparison: copy, change, skip

### 2.1 Query model and grammar

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Query = list of chips, each with a text token | `Chip` enum + `Parsed { chips, any }` (`search/mod.rs:180-214`, `query.rs:10-15`) | **Copy** | New variants: free text, `content:`, `tag:`, `status:`, `provider:`, `model:`, `branch:`, `project:`, `updated:`, `created:`, flags. Keep one `Chip` type shared by typing, chips, saved searches, help. |
| Tokenisation | whitespace outside `"..."`; quotes kept in token; no escape syntax (`query.rs:47-69`) | **Copy** | Document that `"` has no escape. If a literal quote is ever needed, add `\"` in Phase 2 grammar rather than inventing later. |
| `key:value` filters, unknown key stays free text | `parse_filter` (`query.rs:227-290`) | **Copy** | Important: `http://x` parses key `http`, unknown → free-text token. |
| Negation | `-` on names; `-` or `!` on filters; negated `in:` degrades to an excluded name (`query.rs:286-289`) | **Copy `-` on every chip kind** (including `tag:`, `status:`); **skip** `!` and the `in:` degradation | `!` as a filter alias is optional and not needed for parity. Negation semantics must be defined for inherited tags: `-tag:x` should exclude a thread whose *project* carries `x` (see 5.4). |
| `OR` | one global `any` flag; applies only to positive free-text terms; every filter and exclusion is ANDed (`filter.rs:370-400`) | **Change (settle in Phase 2)** | Same rule is the simplest: `OR` joins free-text terms only. Single-valued keys (`status:`, `provider:`, `model:`, `branch:`, `project:`) need either comma lists (`status:working,failed`) or repeated chips; lwa_fm's `ext:`/`kind:` merge is the model for comma lists. |
| Auto-chip on whitespace | `extract_complete_tokens`: a token becomes a chip only when followed by whitespace, quote-balanced, and `parse_filter` succeeds; Enter commits everything (`query.rs:125-182`) | **Copy** | Keeps partial typing (`status:work`) as text until the space. Free-text words and `OR` chip only on Enter. |
| Active token under caret | `active_token_at(input, cursor_char)` (`query.rs:187-223`) | **Copy** | Character index in, byte range out; unterminated quote runs to end. |
| Chip → text round trip | `chip_token`, `quote_if_needed`; plain terms containing `:`/`*`/`?` or whitespace are quoted (`query.rs:326-375`) | **Copy** | Needed for saved searches, recents, copy-query. Note the quote-if-contains-`:` rule so pasted text re-parses as text. |
| Merging same-kind chips | `add_chip`: same polarity only; Ext/Kind append unseen members; Age/Size same-side replace; identical ignore (`mod.rs:455-498`) | **Copy, adapt per key** | Single-valued keys replace; `tag:` accumulates (AND); `status:` either accumulates as OR or replaces (decide). |
| Invalid token handling | unknown key → plain text; invalid glob/regex stays a chip that matches nothing but renders a `pattern_error` pill | **Copy the unknown-key behaviour; skip regex/glob** | No regex in Domovoi. Unknown `key:value` → free text. |
| `HELP` table | `query::HELP` (17 rows) reused by settings popover and core `search_help()` (`query.rs:18-44`) | **Copy** | One const table feeding syntax help, autocomplete keys and docs, per the plan. |

### 2.2 Evaluation

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Compiled query, names All/Any, exclusions always AND, predicates AND with per-predicate negation (`filter.rs:247-401`) | Yes | **Copy** | Pure core function taking `now_ms`; Domovoi's `model.shown_ms` is the existing clock. |
| Case-insensitive substring with folding (`fold`: lowercase, final sigma, curly apostrophes; `filter.rs` / `orchestration.rs:162-174`) | Yes, with collator fallback for non-ASCII | **Copy basic folding** | Title filter today is `title.to_lowercase().contains(q)`; precompute a folded title per shell. Skip collator fallback unless needed. |
| Tags checked outside `matches()`, invert applied last (`filter.rs:336-339`) | Yes | **Copy** | In Domovoi, tags/status/virtual tags become ordinary predicates instead. |
| Invert, case-sensitive toggle, match-mode flag | Yes | **Skip** | Not in Domovoi's search bar. `OR` keyword covers the common case. |
| Performance | predicate over listing indices; patterns compiled once; folded names lazy; parallel above a threshold | **Change** | Domovoi's threads are already in `model.threads` / `model.archived` in core; an O(n) predicate over a few thousand shells per keystroke is fine. Content search is the only server call and must be debounced. |
| Time filters | rolling ages `today=1d, week=7d, month=31d, year=366d` (`mod.rs:166-175`) | **Copy keywords, change fields** | Domovoi: `updated:`, `created:` (and maybe `snoozed:`, `archived:`). Note lwa_fm's "today" is the last 24 h, not calendar day; decide semantics in Phase 2. |

### 2.3 Chip input

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Text → chip on trailing whitespace; Enter commits text to chips or submits (`chip_input.rs:1020-1115`) | Yes | **Copy** |
| Pill keyboard model: Left/Backspace at cursor start selects last pill; Left/Right/Home/End move; Backspace/Delete remove; Enter/F2/Space edit; typing deselects (`pill_keys`, `chip_input.rs:375-416`) | Yes | **Copy** | Same semantics on all clients; each client implements with its own key handling. |
| Mouse: × removes, middle-click removes, body edits, context menu (Edit, Exclude/Include, Remove, Remove all), field-end × clears | Yes (`chip_input.rs:859-881, 975-1067, 1143-1158`) | **Copy** | "Remove all filters" useful with many tags. |
| Pill editor popup with per-kind editor; live preview; deferred edits for expensive keys | Yes (`chip_input.rs:86-103, 1190-1221`) | **Copy concept, skip deferral** | No expensive chip types client-side; content search is debounced anyway. |
| Undo labels for chip edits | Yes | **Skip for first release** | Core has no sidebar-search undo stack. |
| Suppress pill navigation while autocomplete row is highlighted | `suppress_nav_keys` | **Copy** | Needed so Enter accepts a suggestion instead of editing a pill. |

### 2.4 Autocomplete

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Empty input → Recent searches (top 5, per-row delete, Clear), Saved searches (top 6), filter keys (first 6) (`autocomplete.rs:67-130`) | Yes | **Copy** | Sections in this order. |
| Keys first, then values; value list from live data | Yes | **Change** | Values come from Domovoi data: tags (with colour), providers, models, branches, projects, status values. Add counts for tags/status/projects where cheap (plan asks for counts; lwa_fm only shows `TagView.count`). |
| Negated input → "Exclude tags"/"Exclude …" sections, Ban icon, no colour | Yes (`autocomplete.rs:272-279`) | **Copy** | Tag colour on the icon only when positive. |
| Filter-key completion on partial plain token (`sta` → `status:`) | Yes (`FILTER_KEYS` prefix match) | **Copy** | Section "Filter syntax". |
| Popup keys: Down/Up, Tab/Enter accept, Esc dismiss; text change clears dismissal; footer hint | Yes (`autocomplete.rs:390-624`) | **Copy** | |
| Accept suggestion = `AddChip { replace: (start, end), chip }`, deletes active token, collapses whitespace, merges via `add_chip` | Yes (`top_bottom.rs:556-602`) | **Copy** | |

### 2.5 Tags

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Stable id, rename-safe | `TagDef { id: u32, name, color }`; ids never reused in session (`app/tags.rs:61-67`) | **Copy concept, change id source** | Server allocates ids that are never reused (lwa_fm reuses the highest id after a restart because `next_id = max+1` on load — avoid). |
| Fixed 7-colour palette | `TagColor` enum, RGB per shell (`tags.rs:23-58`, `tags_ui.rs:14-26`) | **Change** | Free colour plus server-provided palette suggestions (plan). Precedent: `ProjectIconColor` (18 named colours) and the contrast check used for project icons (≥4.72:1 light, ≥4.93:1 dark). |
| Definitions separate from assignments | Defs in client state; assignments `path → [ids]` in effects `tags.json`; core keeps a read copy replaced wholesale (`effects/tags.rs:19-25, 188-197`) | **Change** | Server is the source of truth for both; definitions synced to every paired client; assignments on thread and project records. |
| Rename / recolour | Edit def only; id unchanged; assignments untouched (`tags.rs:530-563`) | **Copy** | With id-based assignments, rename is one definition update. |
| Delete | `Forget { tag }` strips the id from every assignment (`effects/tags.rs:177-186`) | **Copy** | Project tag deletion removes inherited matches everywhere automatically. |
| Validation | trim; **no whitespace in names** (so `tag:name` needs no quotes); ASCII-case-insensitive duplicate check (`tags.rs:294-311`) | **Change** | Quoted values are supported, so allow spaces. Use full Unicode case-folded uniqueness (lwa_fm's ASCII check vs full-Unicode lookup lets two tags collide). Cap name length at 64 chars like existing `thread.tag.set`. |
| Reorder, move up/down | `MoveTag` (`tags.rs:578-586`) | **Skip** (optional) | List order by name or creation; not required by the plan. |
| Merge tags | **Not present in lwa_fm** | **New** | Define: merge B into A reassigns B's ids to A on all threads/projects then deletes B; idempotent; Phase 2. |
| Missing/stale assignments (`missing` count, "Remove missing") | Yes (file paths disappear) | **Skip** | Threads are soft-deleted; assignments live on records. |
| Tag results tab (`OpenTag`, `TagPlaceView`) | Yes | **Skip** | Saved search covers "show me everything tagged X". |
| Row dots (max 3 colours, defs order) | `paint_tag_dots` (`tags_ui.rs:27-44`) | **Change** | Row badges/chips with text labels for accessibility; tags configured per server. |
| Tag autocomplete by name, case-insensitive | Yes (`filter.rs:295`) | **Copy** | Match against live definitions. Evaluation rule to keep: a `tag:` value naming no existing definition matches **nothing** (not everything); an empty required-tag set imposes no constraint. Decide whether an unknown tag renders as an error pill, as lwa_fm does for bad patterns. |
| Tag ids not validated in `Set` | Yes (effects trust the core) | **Do not copy** | Server validates every assignment. |
| Excluded tags ignored in one code path (Select-by-Pattern) | Yes (`panes.rs:95-135`) | **Do not copy** | Single evaluator for all paths. |

### 2.6 Saved searches and recents

| Feature | `lwa_fm` | Verdict | Domovoi note |
|---|---|---|---|
| Saved search record | `SavedSearch { id: u64, name, query: Search, scope }`; `normalized()` assigns ids to missing/duplicate entries; `free_name` `"x (2)"` (`saved.rs:32-121`) | **Copy shape, change storage** | No scope/depth/case/invert fields for Domovoi. Storage location is a Phase 2 decision: device-local (like `SidebarLayout` in the device store) or server-synced. Plan says saved searches stay compatible as grammar grows; grammar lives in the text form. |
| Edit, duplicate, move, run, update, revert, `saved_from` badge, undo | Yes (`app/saved.rs`, `saved_searches.rs`) | **Copy basic CRUD; skip undo/scope** | |
| Recents | `PersistedRecentSearch { query: String, favorites, depth }`; cap 20; dedupe by `(query, favorites)`; recorded after 700 ms typing pause or a non-text search event; stores `query::format` output (`finder.rs:1051-1071`) | **Copy** | Store formatted query text; cap 20; dedupe; record after a typing pause. Note text form loses non-grammar flags (none in Domovoi). |

### 2.7 lwa_fm filters to skip

`ext:`, `kind:`, `size:`, `in:`, `modified:`, `opened:`, glob/regex patterns, content regex → **Skip**.
`content:`/`text:` maps to the existing server message search (Phase 4), with substring matching only.
`tag:` → **Copy**.
`status:`, `provider:`, `model:`, `branch:`, `project:`, `updated:`, `created:` → **New for Domovoi**.
Flat-list sort settings → **New** (lwa_fm's listing sort is a different mechanism; no code to lift).

## 3. Corrections to the plan's assumptions

### 3.1 Existing thread tags primitive

Already in the tree:

- `AppThread.tags: Option<Vec<String>>` — `crates/domovoi-model/src/typed/thread.rs:155`
- `ThreadShell.tags: Option<Vec<String>>` — `crates/domovoi-model/src/typed/shell.rs:216`
- Command `thread.tag.set` / `ThreadTagSet { command_id, thread_id, tag, tagged }` — `crates/domovoi-model/src/typed/command.rs:156, 434-441`
- Handler — `apps/server/src/orchestration/commands/thread.rs:460-473`: trims, refuses empty / >64 chars / control chars (`Refusal::InvalidTag`), removes then appends, writes `ThreadChange::TagsUpdated = "thread.tags-updated"` (`event.rs:325`)
- Conformance cases — `apps/server/tests/cases/calls/orchestration.json:21`, `apps/server/src/command_differential.rs:716+`
- Soft delete keeps the field; **fork copies it** through `..source` (`apps/server/src/orchestration/commands/fork.rs:167`), including side chats (side chats only clear pull requests/share/limit recovery); **worktree move and archive keep the same thread id and record**, so tags survive those too.
- Settings `hidden_thread_tags` and `hide_tagged_threads` exist in `ServerSettings` (`settings.rs:210-217`) with docs "Tags whose threads clients hide"; no production consumer anywhere.

Gaps to know:

- `Thread::shell()` hard-codes `tags: None` (`crates/domovoi-model/src/typed/derive.rs:332`), so the server's shell projection and `subscribeShell` stream never carry stored tags. The stream's 5-second duplicate check *does* compare `tags` (`apps/server/src/rpc/shell.rs:257`).
- Nothing in `domovoi-core` reads `tags`; no client displays them; `searchThreads` does not search them.

Two more constraints on the choice:

- **Duplicate/case semantics differ.** `tag_set` compares names case-sensitively and byte-exactly (`held != tag`), so `Wip` and `wip` coexist today; Phase 2's case-folded uniqueness rule would conflict with any legacy data under option A.
- **`hidden_thread_tags` stores names.** Under B it must be migrated to ids (or kept as names resolved through definitions), otherwise a rename silently unhides threads. This is a user-visible settings field, so it needs the same rename/delete handling as assignments.

So the plan's "No user tags on threads or projects exist" is true at the UI/behaviour level but false at the protocol/storage level. Phase 2 must pick one of:

- **A — reuse the string field.** Tags stay names on the thread record; server-side rename rewrites names on every thread (touch=false so `updated_at` does not move); delete either sweeps or filters by missing definitions. Stays t3code wire-compatible; no new per-thread field; stable ids live only in the definitions record.
- **B — id-based field beside it.** Add `tag_ids` to `AppThread`/`ThreadShell` (or a per-thread assignment record), leave `tags` untouched for t3code parity (it is dormant), migrate any legacy strings into named definitions or ignore them; rename/delete touch only the definitions record.

The plan's decisions (stable ids, rename/delete from any client, counts, project tags) fit **B** more directly (this note's recommendation: **B**, with a one-time migration of legacy strings into definitions, since `t3code` wire compatibility of a dormant field is the only thing A buys and that benefit is unconfirmed here); **A** avoids a second tag field but makes rename/delete a multi-thread sweep. Both keep fork-copy, move and archive lifetime for free because those operate on the same thread id/record. Side chats inheriting tags via fork is worth an explicit decision.

### 3.2 Status vocabulary

`ShellStatus` — `crates/domovoi-model/src/typed/notify.rs:13-37` — has exactly six values, computed by `shell_status(&ThreadShell)` (`notify.rs:41-69`):

`approval`, `working`, `failed`, `interrupted`, `completed`, `idle`.

Order of computation: pending runtime request or pending secret request → `Approval`; active run or activity status Starting/Running/Waiting → `Working`; else from `shell.status`: Failed → Failed; Interrupted/Cancelled → Interrupted; Completed → Completed; Running/Starting/Waiting/Preparing → Working; Idle/Queued/RolledBack/Other → Idle.

Row text (`status_label`, `sidebar.rs:382-405`): Approval → "Question" (user-input request) or "Needs you"; Working → "Planning {age}" (plan mode) or "Working {age}"; Failed → "Failed"; else "Plan ready" when `has_actionable_proposed_plan` (else no status word). Row `status` field is the raw `shell_status` string.

The plan's alias list (`settled`=`closed`, `snoozed`=`later`) mixes in things that are **not `ShellStatus`**:

- `Section` (`sidebar.rs:29-103`): Bots, Inbox, NeedsYou ("needs-you", tray only), PlanReady ("plan-ready"), Running, Snoozed, Inactive (wire serde `hibernating`), Archived. `natural_section` precedence: archived → Approval → snoozed → Working → settled → plan ready → unread/pinned → Inactive. In project grouping, trays behave slightly differently (`by_project`, `sidebar.rs:1067-1236`).
- Predicates: `is_pinned` (`pinned_at == Some(Some(_))`), `is_settled` (`(settled_at && settled_override != active) || settled_override == settled`), `snoozed_until` (future; suppressed while Approval), `is_unread` (Completed/Failed, not silent-completed, `last_visited_at < updated_at`, not selected), `is_plan_ready`, `archived_at`.
- Overlaps are real: pinned+working, pinned+settled, pinned+archived (archived wins), Approval+snoozed (snooze ignored), Working+snoozed (Snoozed section wins), settled+plan-ready (Inactive wins), unread+pinned.

Recommendation for Phase 1.2: keep two axes — `status:` = the six `ShellStatus` values (+ aliases), and lifecycle flags as virtual tags (`archived`, `settled`, `snoozed`, `pinned`, `unread`, `plan-ready`) or an `is:`/bare-tag key. If the plan wants `status:archived`/`status:settled` to parse, map them to the flag axis as aliases; document that a thread can carry both a status and flags.

Also note the row label is not the status: "Plan ready" is surfaced by `status_label` even when `shell_status` is Completed/Idle, and "Needs you" also covers a non-Approval thread in `Labels.asked_below`.

### 3.3 `searchThreads` today

- Input (`apps/server/src/rpc/orchestration.rs:357`): `query, limit, olderSettledBefore, projectIds, titlesOnly`. Core sends only `query` and `limit` (`requests.rs:268-273`), limit 20, only when trimmed query length ≥ 2 (`update/navigation.rs:143-157`), guarded by a revision (`Route::SearchThreads`).
- Output: `matches` with `thread_id, project_id, message_id, source ("user"|"assistant"), snippet (≤240 chars, word boundary, markdown stripped, «…» at cuts), message_created_at, quality (always 1), hits`; optionally `snapshot_sequence` and `threads` in older-settled mode. Core view `SearchHitView { thread_id, title, project_title, snippet, source, hit_look }` (`view.rs:720-733`); titles come from local shells, non-listed subagents are filtered out.
- Scope: not deleted, not side_chat, **not archived** (hard exclude), optional `projectIds`. Searches only `TurnItem::UserMessage.text` and `AssistantMessage.text`; titles only in the older-settled/titles-only branch.
- Matching: case-folded non-overlapping substring (`fold` at `orchestration.rs:162-174`). No regex, no tokenisation, no stemming, no FTS, no index. Every request loads and JSON-decodes every live thread's full transcript (`load_thread_records`) and scans turn items on the request's blocking path.
- Ranking: `hits` desc, then newest matching message desc; `limit` default 50, no offset/cursor; no highlight ranges.
- Tests: two success-only cases in `apps/server/tests/cases/calls/orchestration.json`; snippet/fold unit tests; typed sample round trips; core view digest. No assertions on ranking or archived behaviour.

Consequences for the plan: metadata filtering (tags/status/provider/…) runs client-side over `model.threads` + `model.archived` and then content hits are intersected by thread id. For `status:archived` content search (or for skipping transcript decode of non-matching threads) the server input needs an archived opt-in and ideally the metadata predicate in Phase 4. The plan's Phase 4 item "Combine searchThreads content hits with metadata filters" is therefore a real server change, not just glue.

### 3.4 Server settings and colour precedent

- Server-wide settings: `<userdata>/settings.json`, typed `ServerSettings` (`crates/domovoi-model/src/typed/settings.rs`), patched via `server.updateSettings { patch }` with deep-merge semantics (`REPLACE`/`ENTRY_MAPS` key lists in `apps/server/src/settings.rs:32-56`; server-only keys stripped), read via `server.getConfig` and pushed by the `server.subscribeServerConfig` stream (`settingsUpdated`). Core receives it in `Route::Config` → `model.set_settings`.
- Existing server settings UI plumbing: `SettingsView.groups` (`SettingGroupView`/`SettingFieldView` with bool/choice/text kinds) + `Event::LoadSettings { section }` + `SetSettingBool/Text`. Appearance-like fields already exist (`default_theme`, `default_appearance`). So "default query" and "colour palette" fit `ServerSettings` and the generic settings groups with no new sync path; a bespoke client page is only needed if the generic fields are too plain.
- Colour precedent: `ProjectIconColor` has 18 named colours (`project.rs:107-129`); the thread-list-icons verification notes a palette contrast check (≥4.72:1 light, ≥4.93:1 dark across the 18 monogram colours). Free colours need an equivalent rule; theme-aware variants remain open.
- Device-local state precedent: `SidebarLayout` (`grouping`, `collapsed_sections`, `collapsed_projects`) in the device store under `sidebarLayout` (`sidebar.rs:132-151`) — this is the model if the default query or saved searches get a per-client override/local storage.

## 4. Domovoi map

### 4.1 Thread state relevant to virtual tags and sort

From `ThreadShell` (`crates/domovoi-model/src/typed/shell.rs:24-242`): `id, project_id, title, provider_instance_id, model_selection, branch, worktree_path, created_at, updated_at, archived_at, settled_at, settled_override, unsettled_at, snoozed_until, snoozed_at, pinned_at, pin_order_key, active_order_key, auto_settle_disabled_at, tags, last_visited_at, opens, status (ShellThreadStatus: idle, preparing, queued, starting, running, waiting, completed, interrupted, failed, cancelled, rolled_back), active_run_id, activity_run_status, pending_runtime_request, pending_secret_request, has_actionable_proposed_plan, latest_user_message_at, latest_user_message, deleted_at, lineage (parent_thread_id, relationship_to_parent: Fork|Subagent, root_thread_id, side_chat)`.

- Tree shape: flat lists; relation via `lineage`; `is_live_thread` excludes deleted, archived, subagent, side_chat (`sidebar.rs:582-587`). Bot chats appear only in the Bots section.
- Hidden projects (`hidden_projects` server setting) hide their threads unless a search is active or `show_hidden_projects` (`sidebar.rs:593-602, 665-670`).
- Sorting today: projects pinned-first then latest activity then title (`sidebar.rs:1045-1060`); Inbox sort rank Approval > pinned > rest (`sidebar.rs:986-994`). Cheap flat-list keys: `updated_at`, `created_at`, `title` (folded), status priority (from `natural_section`/`shell_status`), pinned first.

### 4.2 Persistence and sync paths (three existing models)

1. **Thread commands (the pins path).** Core `Event` → `orchestration.dispatchCommand` with a typed `Command` (`crates/domovoi-model/src/typed/command.rs`) → orchestrator handler → `write_thread` appends `EventBody::Thread { change, thread }` via `store.append_event` (events row + `threads.record` JSON updated in one transaction) → `orchestration.subscribeShell` stream emits `ShellStreamItem::ThreadUpdated { sequence, location: active|archive, thread }` → core `replies.rs` `shell_chunk` upserts into `model.threads` / `model.archived`. Identical shells (ignoring `updatedAt`) are de-duped for 5 s; the comparison includes `tags`. This is the path for tag assignment commands on threads (and, if extended, tag definition commands).
2. **Project records.** `projects.mutate` (`project.create|update|delete` with `ProjectChanges`) → `store.update_project` (`projects.shell` JSON) → `project.updated` shell item → `upsert_project`. This is the path for project tags.
3. **Server settings.** `server.updateSettings` → `settings::save` → `settingsUpdated` stream → `model.set_settings`. This is the path for the default query and the colour palette.

### 4.3 Clients (what a chip UI costs)

| | Raven desktop | Apple | Android |
|---|---|---|---|
| Toolkit | in-house Raven GUI (C-ABI retained widgets) | SwiftUI + AppKit `NSTableView` (macOS 15, iOS 26) | Compose Material3 (BOM 2026.09.00, minSdk 29) |
| Search today | `R_WIDGET_TEXT_INPUT` in a card (`sidebar.rs:323-371`), `Action::SidebarSearch`, title `contains` + message hits | `.searchable` (`SidebarPane.swift:83`, `ThreadListView.swift:261`), 120 ms debounce | M3 `TextField` inside the list (`ThreadList.kt:271-273, 659-680`), existing `FilterChip` row below it |
| Chip input | **none**; reuse `chip_button`/`chip_shell` (`composer_chips.rs:505-551`), inline composer panel (search+filter+highlight, `ui.rs:2744+`), palette dialog | **none**; reuse `ComposerChip`, `ProjectPicker` popover (search + arrows + Enter), `SidebarCapsuleView` | **none**; reuse `InputChip`, `FlowRow`, mention-picker `SuggestionChip` strip, `PaletteDialog` |
| Autocomplete pattern | composer inline panel; palette | `ProjectPicker` popover (`ComposerPane.swift:878`) | mention picker (`Composer.kt:306-348`) + keyboard handling |
| Tags settings page template | `settings.rs` `TABS` + `build_projects` (`settings.rs:799-1015`), `workspace.rs` `Pane` | `SettingsSectionKind` + `SettingsWindow` switch + `ProjectsSettings` (`SettingsWindow.swift:1115`); iOS `ServerSettingsScreens.swift:263` | `Screen` sealed class + `MainScaffold.kt` entries + `ServerHubScreen` `Nav` rows + `ServerProjectsScreen` (`SettingsScreens.kt:671`) |
| Rough new code | 300–500 lines chip search; 150–250 tags page | 350–600 lines chip search; 250–400 tags page | 350–550 lines chip search; 250–400 tags page |

All view types exported to Swift/Kotlin go through Facet → boltffi → `just mac-typegen` / `just android-typegen` (`just mac-generate` chains both); Raven links `domovoi-core` directly. There is no TypeScript client. Because the core owns filtering, sorting, autocomplete data and the settings view, all three clients render the same view model.

## 5. Open questions

1. **Default query scope.** Server-wide setting fits `ServerSettings` + `subscribeServerConfig` with no new plumbing; a per-client override would follow `SidebarLayout` in the device store. Research does not force either; recommendation: server setting as the base, no local override until asked for.
2. **Explicit chip vs default.** No `lwa_fm` precedent (no default query there). Its chip merge rules suggest treating the default as synthetic chips (`-status:archived`) merged with the typed query: an explicit `status:archived` cancels the default; render the default chips in the bar (dimmed or with one-click remove) so the user sees why archived threads are hidden. Settle in Phase 2.
3. **Colour palette.** `ProjectIconColor`'s 18 named colours and the contrast-check precedent give a palette format; whether a tag colour is one hex or light/dark variants, and the contrast rule for free colours, is still open.
4. **Project tag inheritance.** No precedent in either codebase. `tag:x` matching the union of the thread's tags and its project's tags (inherited by default) is the simplest reading of the plan; a direct-only variant only if needed. Sub-questions: does the thread row show inherited tags (and distinguish them)? Does a thread moved between projects change its inherited tags? Do bots/side chats/subagents inherit? Does `-tag:x` exclude on inherited matches?
5. **New: fate of the existing `thread.tag.set` / `AppThread.tags` field** (3.1: option A vs B) and whether side chats inherit.
6. **New: where saved searches and recents live** — device-local (like `SidebarLayout`) or server-synced (like `ServerSettings`). The plan says they must stay compatible with the grammar; it does not say they sync across devices.
7. **New: single-valued keys with multiple values** — comma lists (`status:working,failed`) vs repeated chips vs `OR`. Decide with the grammar in Phase 2.
8. **New: scale and loading of archived threads.** Client-side filtering assumes `model.archived` holds every archived shell. Confirm the shell stream delivers all archived threads (not a recent window) and measure shell count and per-keystroke cost on a large account before committing to "O(n) is fine"; the same applies to the 120 ms/700 ms debounce numbers, which are copied from existing behaviour, not measured for chips.
9. **New: tag-name normalisation.** Beyond case folding: Unicode NFC normalisation, trimming of inner whitespace runs, and whether names that need quoting (`:`, `"`, leading `-`) are allowed. The round-trip rule (2.1) must re-parse every legal name.

## 6. Suggested plan adjustments

- **Phase 1.2 (status vocabulary):** split `ShellStatus` (6) from lifecycle flags (`archived, settled, snoozed, pinned, unread, plan-ready`) and from `Section`/tray names; document overlaps and the `status_label` vs raw status difference.
- **Phase 1.4 (tag lifetime):** already answered for thread tags — same thread id on archive and worktree move; fork copies via `..source`; soft delete keeps the field. Remaining work is project tags (project record lifetime on rename/delete/archive) and the existing-field decision.
- **Phase 1.5 (sync path):** pins path for tag assignment commands; `projects.mutate` for project tags; `ServerSettings` for default query/palette; fix the `Thread::shell()` `tags: None` gap if the existing field is used.
- **Phase 2:** decide 3.1 option A/B, tag id type (server-allocated, never reused), name validation (≤64 chars; allow spaces; Unicode case-folded uniqueness), `OR` scope and multi-value keys, saved-search/recents storage, default-query precedence.
- **Phase 4:** extend `searchThreads` input for archived opt-in and ideally metadata pre-filters; otherwise content search cannot serve `status:archived` and decodes every transcript on every request.
- **Phase 5:** budget the chip input as new work on every client (~300–600 lines each); reuse each client's existing panel/popover/mention patterns listed in 4.3.

## 7. Key references

lwa_fm: `crates/dirfleet_core/src/search/{query,filter,mod,saved}.rs`, `crates/dirfleet_core/src/app/tags.rs`, `crates/dirfleet_effects/src/tags.rs`, `src/widgets/chip_input.rs`, `src/app/search/{autocomplete,settings_popover}.rs`, `src/app/tags_ui.rs`, `docs/crux-migration/search.md`.

t5code: `crates/domovoi-model/src/typed/{shell,thread,notify,command,event,settings,project,derive}.rs`, `crates/domovoi-core/src/sidebar.rs`, `crates/domovoi-core/src/view.rs`, `apps/server/src/orchestration/commands/{thread,fork}.rs`, `apps/server/src/rpc/{orchestration,shell}.rs`, `apps/server/src/settings.rs`, client files listed in 4.3.
