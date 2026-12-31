# Tags and richer search — Phase 1 spikes

Builds on `docs/tags-search-research.md`. Each spike ends with the decision
Phase 2/3 implement. Line references are pointers, not contracts.

## 1. Grammar

A query is a list of chips (`Chip`) plus one `OR` flag (`any`), derived from a
text form.

```rust
pub enum Chip {
    Text(String),          // free text: title substring
    Content(String),       // content: server message search
    Tag(String),           // tag:<name> (user tag, own or inherited)
    Status(StatusTerm),    // status:<value>
    Provider(String),      // provider:<instance id>
    Model(String),         // model:<model slug>
    Branch(String),        // branch:<name>
    Project(String),       // project:<id or title>
    In(String),            // in:bots | in:hidden
    Updated(Age),          // updated:today|week|month|year
    Created(Age),          // created:today|week|month|year
    Flag(Flag),            // is:pinned | is:unread | is:plan-ready
    Not(Box<Chip>),        // -<chip>
}
```

- **Tokens**: split on whitespace outside `"..."`; the quote character is
  kept in the token; a `"` always toggles quoted mode, no escape syntax.
- **OR**: a standalone, case-sensitive `OR` token sets `any = true`. It
  applies to positive `Text` chips only (all match by default, any match with
  `OR`). Every filter and every `-` exclusion is always ANDed. Position is
  irrelevant. Lowercase `or` is free text.
- **Negation**: one leading `-` on any token negates it: a `key:value` filter
  becomes `Not(chip)`, otherwise `Not(Text(unquoted rest))`. `-` alone is free
  text. `--x` is `Not(Text("-x"))`. `!` is not an operator.
- **Filters** (`key` matched case-insensitively, value unquoted, empty value
  means the token stays free text):
  | key | value | chip |
  |---|---|---|
  | `tag` | tag name | `Tag` |
  | `status` | canonical or alias, case-insensitive | `Status` |
  | `provider` | provider instance id | `Provider` |
  | `model` | model slug | `Model` |
  | `branch` | branch name | `Branch` |
  | `project` | project id or title | `Project` |
  | `in` | `bots` or `hidden` | `In` |
  | `updated`, `created` | `today`, `week`, `month`, `year` | `Updated`/`Created` |
  | `is` | `pinned`, `unread`, `plan-ready` | `Flag` |
  | `content` | any non-empty text | `Content` |
- **Unknown key or bad value** → free text token (e.g. `note:x`,
  `status:bogus`, `http://x`), matching `lwa_fm`.
- **Ages** are rolling durations from `model.shown_ms`:
  `today = 1d, week = 7d, month = 31d, year = 366d` (lwa_fm values; "today" is
  the last 24 h, not a calendar day).
- **Empty query**: no chips, no filtering.

**Round trip.** `chip_token(chip)` produces text that re-parses to the same
chip:

- `Tag "work"` → `tag:work`; names with whitespace → `tag:"In Progress"`.
- `Status(Working)` → `status:working` (canonical, aliases normalise on parse).
- `Not(inner)` → `-` + token of inner.
- Values (after `key:`) are quoted when they contain whitespace, a `"`, are
  empty, or have leading/trailing whitespace.
- Free text is quoted when it contains whitespace, `:`, a `"`, starts with
  `-` or `"`, is `OR`, or is empty. `parse` checks whether the whole token
  starts with `"` (and ends with it) **before** looking for `:`: so
  `quote_text("status:working")` = `"status:working"` stays free text, while
  `tag:"a:b"` does not start with a quote, splits at the first `:`, and its
  value is unquoted to `a:b`.
- `format(Parsed)` = positive `Text` tokens joined with `" OR "` (when `any`)
  or `" "`, then every other chip's token in order, separated by spaces.

**Auto-chip.** `extract_complete_tokens(text)` walks quote-aware tokens; a
token that ends before whitespace (i.e. is followed by whitespace or is not
the last token), is quote-balanced, and parses as a **filter** moves into
chips (through the merge rules below); the remainder is kept as draft text.
Enter (`CommitSearch`) parses everything left in the draft into chips and
clears the draft.

**Active token.** `active_token_at(text, cursor_char)` returns the quote-aware
token under the caret (character index → byte range). For the first cut the
core uses the token at the end of the draft text (the input always sits after
the chips), so cursor plumbing is not needed; clients may send the whole draft.

**Merge rules** (`add_chip`): identical chips are ignored. Single-valued keys
(`Status`, `Provider`, `Model`, `Branch`, `Project`, `In`, `Updated`,
`Created`, `Content`, `Flag`) replace an existing chip of the same kind and
polarity. `Tag` and `Text` accumulate (AND). `OR` stays a flag.

**Edge cases pinned by tests**: quoted values with spaces (`tag:"In
Progress"`), quoted free text with a colon (`"status:working"` is text),
unknown keys, `status:bogus` stays text, negated filters (`-tag:wip`,
`-status:archived`), `-` alone, `--x`, `OR` only as a standalone uppercase
token, `or` as text, empty value `tag:` as text, round-trip of every chip
kind, and `status:waiting` parsing to `Status(Approval)` and formatting back
as `status:approval`.

**Help table** (single const, feeds syntax help, autocomplete keys and
docs):

| example | meaning |
|---|---|
| `fix login` | Title contains "fix" and "login" |
| `fix OR login` | Title contains either word |
| `-draft` | Title does not contain "draft" |
| `tag:bug` | Has the tag `bug` (thread or its project) |
| `-tag:wip` | Does not have the tag `wip` |
| `status:working` | Working now (also `approval`, `failed`, `interrupted`, `completed`, `idle`, `settled`, `snoozed`, `archived`) |
| `status:waiting` | Alias of `approval`; `running`, `done`, `closed`, `later` are aliases too |
| `provider:codex` | Runs on the `codex` provider instance |
| `model:gpt-5` | Uses that model |
| `branch:main` | On that branch |
| `project:domovoi` | In that project |
| `is:pinned` | Pinned (also `is:unread`, `is:plan-ready`) |
| `updated:week` | Updated in the last 7 days (also `today`, `month`, `year`) |
| `created:today` | Created in the last 24 hours |
| `in:bots` | Include bot threads (hidden by default) |
| `in:hidden` | Include hidden projects' threads (hidden by default) |
| `content:"race condition"` | Message text contains the phrase |

## 2. Status vocabulary

Two axes, evaluated independently; a thread can match several terms.

**`status:` — `ShellStatus` (6), computed by `shell_status(&ThreadShell)`:**

| canonical | aliases | matches |
|---|---|---|
| `approval` | `waiting`, `needs-you` | `shell_status == Approval` |
| `working` | `running` | `Working` |
| `failed` | — | `Failed` |
| `interrupted` | — | `Interrupted` |
| `completed` | `done` | `Completed` |
| `idle` | — | `Idle` |

**`status:` — lifecycle pseudo-statuses (not `ShellStatus`):**

| canonical | aliases | matches |
|---|---|---|
| `settled` | `closed` | `is_settled(t)` |
| `snoozed` | `later` | `snoozed_until(model, t).is_some()` (suppressed while `Approval`) |
| `archived` | — | `t.archived_at.is_some()` |

**`is:` — flags (independent booleans):** `pinned` (`is_pinned`), `unread`
(`is_unread(model, t)`), `plan-ready` (`is_plan_ready(t)`).
`is_plan_ready` and `snoozed_until` become `pub(crate)` in `sidebar.rs`.

**Overlaps** are expected and each chip tests its own predicate: a thread can
match `status:working is:pinned` or `status:completed status:settled`.
`status:archived` matches archived threads regardless of their other state.
`status:snoozed` never matches an `approval` thread (snooze is ignored while
waiting on you). `Section` names are not statuses: `needs-you` is accepted as
an alias of `approval` (it is also the project-tray name for approval), but
`inbox`, `running`, `plan-ready`, `inactive` are not `status:` values —
`plan-ready` is `is:plan-ready`; `inactive` has no single predicate (it is
"whatever natural_section puts there") and is not exposed. The row's
`status_label` ("Plan ready", "Question", "Needs you") is presentation, not
status; `status:` always maps to `shell_status` or the predicates above.

Canonical names are stored; aliases are resolved at parse time
(`StatusTerm::parse`). Unknown values leave the token as free text.

## 3. Tag model

```rust
pub struct TagDefinition {
    pub id: String,     // opaque, server-stored, never reused
    pub name: String,   // display name, unique case-insensitively
    pub color: String,  // "#rrggbb"
}
```

- **Ids**: generated by the core that creates the tag (UUID string, e.g.
  `crate::util::new_uuid()` style; same generator as command ids) and stored
  in the definition. Deleting a tag never frees its id for reuse (new
  creation always makes a new UUID), so stale assignment ids can never
  re-match a new tag.
- **Storage**: definitions live in `ServerSettings.tags: Option<Vec<TagDefinition>>`
  so every paired client gets them through the existing
  `server.subscribeServerConfig` → `settingsUpdated` sync. Patches replace the
  array wholesale (deep merge replaces arrays), so each client edits the full
  list from its current `model.settings.tags`. Server palette suggestions:
  `ServerSettings.tag_colors: Option<Vec<String>>` (valid `#rrggbb` values;
  empty/unset falls back to `DEFAULT_TAG_COLORS`); default query:
  `ServerSettings.default_thread_query: Option<String>` (unset →
  `-status:archived`; `""` → cleared). All three are ordinary client-editable
  server settings (not in `SERVER_ONLY_PATCH_KEYS`).
- **Colours**: free `#rrggbb` strings, normalised to lowercase at save.
  Validation: `#` + 6 hex digits. Palette default: 12 mid-tone colours
  distinct from the 18 `ProjectIconColor` names.
- **Name validation** (`tag_problem`): trim; empty → "A tag needs a name.";
  more than 64 chars → "A tag name can have at most 64 characters.";
  control characters or `"` → "A tag name can't contain that character.";
  another definition with the same `to_lowercase()` name → "Another tag has
  this name." (a tag may change the case of its own name).
- **Counts**: `ThreadTagCount` = threads in `model.threads` + `model.archived`
  whose `tag_ids` contain the id (not deleted; includes archived); project
  count = listed projects whose `tag_ids` contain it. Stale ids (not in
  definitions) are ignored everywhere.
- **Rename**: update the definition's `name`; ids and assignments untouched.
- **Recolour**: update `color`.
- **Delete**: remove the definition. Assignments keep stale ids, which are
  ignored by evaluation, counts and views (no sweep; ids never reused).
- **Merge** (B into A): definitions become `[… without B …]`; every thread
  holding B is updated to hold A (deduplicated); every project holding B is
  updated to hold A. Implemented by the core with existing assignment
  commands plus one settings patch.

`tag_ids` on threads and `tag_ids` on projects are separate from the legacy
`AppThread.tags: Option<Vec<String>>` (`thread.tag.set`) which stays untouched
for t3code wire parity (research note §3.1, option B).

## 4. Tag lifetime

Verified against `apps/server/src/orchestration/commands/fork.rs` and
`thread.rs`:

- **Fork**: `AppThread { …, ..source }` copies every field not explicitly
  reset, so a new `tag_ids` field is copied once at fork time. Later changes
  to the parent never propagate (the fork has its own `Vec`). Side chats are
  forks too (`new.side_chat`) and inherit; side chats/subagents are not listed
  by search, so this is invisible there.
- **Worktree move / adopt folder**: same `ThreadId`, record updated in place
  → tags survive.
- **Archive / unarchive**: same `ThreadId`, `archived_at` set/cleared → tags
  survive (and `status:archived` still matches them).
- **Delete**: soft delete (`deleted_at`), record kept; tags stay on the record
  and are ignored while deleted.
- **Project tags**: stored on the `ProjectShell` record (`tag_ids`), updated
  via `projects.mutate` `project.update`; project rename/archive keep the id
  and record. Threads inherit their project's tags at evaluation time
  (union of own and project's), so a thread moved to another project changes
  its inherited tags immediately; its own tags travel with it.
- **Thread delete** does not touch project tags; **project delete** removes the
  record from listings, and a still-existing thread pointing at the deleted
  project simply has no project defs to inherit from.

## 5. Sync path

- **Thread tag assignment**: `Event::SetThreadTag { thread_id, tag_id, on }`
  → core computes the new `tag_ids` list → `orchestration.dispatchCommand`
  with `{"type":"thread.tags.set","threadId":…,"tagIds":[…]}` (new typed
  command `ThreadTagsSet`, idempotent set, trims ids, rejects >64 chars or
  control chars per id like `tag_set`) → server `write_thread(...,
  ThreadChange::TagsUpdated, …)` → `EventBody::Thread` event + `threads.record`
  in one transaction → `orchestration.subscribeShell` emits
  `ThreadUpdated { location, thread }` → core `replies.rs` `shell_chunk`
  inserts into `model.threads` / `model.archived`.
  `Thread::shell()` (`crates/domovoi-model/src/typed/derive.rs`) must copy
  `tag_ids` instead of `None`; `ThreadShell.tag_ids: Option<Vec<String>>`.
- **Project tag assignment**: `Event::SetProjectTag { project_id, tag_id, on }`
  → `ProjectChange::SetTags` → `projects.mutate` `project.update { tagIds }`
  → `ProjectShell.tag_ids` → `project.meta-updated` event → project shell
  update → core `upsert_project` (`ProjectChanges.tag_ids: Option<Vec<String>>`
  and `ProjectShell.tag_ids: Option<Vec<String>>` in the server wire type and
  the model).
- **Definitions, palette, default query**: `server.updateSettings { patch:
  { tags | tagColors | defaultThreadQuery } }` → `settings::save` →
  `settingsUpdated` on `subscribeServerConfig` → core `model.set_settings`.
  `SettingsPatch::Tags { defs }`, `SettingsPatch::TagColors { colors }`,
  `SettingsPatch::DefaultThreadQuery { query }` build the patch JSON.
- **Legacy gap**: `AppThread.tags` remains `None` in `Thread::shell()` as today
  (untouched). Nothing in the new UI reads it.

## 6. Performance

- All metadata/title/tag evaluation is client-side over `model.threads` +
  `model.archived` (a few thousand shells): one linear pass, folded
  comparisons on fields already in memory, no allocations per thread beyond
  lowercase of the typed query pattern (compiled once per evaluation).
  Target well under 1 ms for 5,000 threads per keystroke; no index needed.
- `content:` chips are the only server call. Core sends
  `orchestration.searchThreads` only when the effective query has a
  `Content` chip (not for plain free text — free text is a title match per
  the plan). Clients keep their existing debounce on `SetSearch` (Apple 120 ms;
  Raven/Android send on change) and the core keeps the revision guard; the
  request carries the locally matching thread ids as a whitelist plus
  `includeArchived` (Phase 4), so the server only reports threads that already
  pass the metadata filters.
- Flat sort is an in-memory sort of the matched ids by `ThreadShell` fields
  (`updated_at`, `created_at`, folded `title`, a small status rank).
- Saved searches and recents are device-local (`StoreOperation::Load/Save`
  keys `savedSearches` and `recentSearches`, loaded at launch beside
  `sidebarLayout`), capped (recents 20, dedupe newest-first) and tiny.

## 7. Flat-list sorting

`SearchSort` values, persisted in `SidebarLayout.searchSort` (device-local,
serde default `recent`):

| value | order | keys |
|---|---|---|
| `recent` (default) | latest activity first | `updated_at` desc |
| `created` | newest first | `created_at` desc |
| `title` | A–Z | folded title asc, then `updated_at` desc |
| `status` | what needs you first | rank: approval 0, plan-ready 1, working 2, unread 3, pinned 4, other active 5, settled 6, archived 7; then `updated_at` desc |

All keys are fields on `ThreadShell`; no server work.
