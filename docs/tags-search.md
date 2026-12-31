# Tags and search

The thread-list search is one flat, sortable query over text, user tags,
virtual tags and thread state. The research, spikes and design behind it are
in `tags-search-research.md`, `tags-search-spikes.md` and
`tags-search-design.md`.

## Query grammar

A query is a list of chips plus the `OR` flag. Typed `key:value` tokens become
chips when a space follows them (or on Enter); every chip has a text form, so
typed text, saved searches and recents use the same grammar.

| example | meaning |
|---|---|
| `fix login` | Title contains "fix" and "login" (title only; use `content:` for messages) |
| `fix OR login` | Title contains either word (`OR` applies to positive free-text terms only) |
| `-draft` | Title does not contain "draft" |
| `tag:bug` | Has the tag `bug` (the thread's own or its project's) |
| `-tag:wip` | Does not have the tag `wip` |
| `status:working` | Working now (also `approval`, `failed`, `interrupted`, `completed`, `idle`, `settled`, `snoozed`, `archived`) |
| `status:waiting` | Alias of `approval`; `running`, `done`, `closed`, `later` are aliases too |
| `provider:codex` | Runs on the `codex` provider instance |
| `model:gpt-5` | Uses that model |
| `branch:main` | On that branch |
| `project:domovoi` | In that project |
| `is:pinned` | Pinned (also `is:unread`, `is:plan-ready`) |
| `updated:week` | Updated in the last 7 days (also `today`, `month`, `year`, rolling windows) |
| `created:today` | Created in the last 24 hours |
| `in:bots` | Include bot threads (hidden by default) |
| `in:hidden` | Include hidden projects' threads (hidden by default) |
| `content:"race condition"` | Message text contains the phrase (server search among the threads matching the rest) |

- `-` negates any chip. Values and free text containing spaces are quoted:
  `tag:"In Progress"`, `"status:working"` (a whole quoted token is free text).
- Unknown keys or values (`note:x`, `status:bogus`, `http://x`) stay free text.
- `OR` is a standalone uppercase token; lowercase `or` is free text.
- Single-valued keys replace an earlier chip that is not negated (`status:`,
  `provider:`, `model:`, `branch:`, `project:`, `is:`, `updated:`, `created:`,
  `content:`); negated chips, `tag:`, `in:` and free text accumulate (AND).
- `content:` cannot be negated.
- Statuses: `status:` has the six `ShellStatus` values (`approval`, `working`,
  `failed`, `interrupted`, `completed`, `idle`) plus the lifecycle
  pseudo-statuses `settled`, `snoozed` and `archived`; `is:` has `pinned`,
  `unread` and `plan-ready`. A thread can match several.

## Default query and archived threads

`ServerSettings.defaultThreadQuery` is shown as chips in the search bar:

- unset → `-status:archived`
- `""` → cleared (no default)
- any query → applied to the normal thread list and as the base of every
  search. `content:` is refused in a default query.

Threads waiting on you and the Bots section ignore the default in the thread
list. A search is compiled from the default and from your own query
separately, and a thread must pass both, so an `OR` in the default never
widens what you typed. A chip of yours replaces the default chip it
contradicts (`status:archived` against `-status:archived`, or another value of
a single-valued key). The × on a default chip takes off that chip only, for
the current search; **Restore default** brings it back.

## The search field

- An empty, focused field offers recent searches, saved searches and the filter
  keys. ↑ and ↓ move through suggestions, Enter or Tab takes one, Esc clears
  (Raven and hardware keyboards). Android's Back closes the search.
- The core owns the query but the field owns its text: a client overwrites it
  only when `searchTextRevision` changes.
- Plain words of two characters or more filter titles at once and also list
  message hits under **Messages**. `content:` is a filter on the results, and
  applies once it is a chip.
- One message search is in flight at a time; when it answers, the core asks
  again if the query moved on, and after a reconnect. Up to 200 hits are asked
  for. A line under the results says when hits are missing (offline, failed or
  cut off).
- The first 200 results are sent to the client; **Show all** sends the rest.

## Saved searches and recents

Saved searches and the last 20 recent queries are stored on the device
(`savedSearches` / `recentSearches` in the device store, JSON), beside
`sidebarLayout`. Saving asks for an optional name. Running a saved or recent
search replaces the current one. Both can be deleted from the suggestions. Saved queries are the formatted text form of the grammar;
parsing is additive (unknown keys stay free text), so queries saved now keep
working as keys are added. Recents are newest-first and deduplicated. The
existing sidebar search text is the same draft field; layouts saved before
`searchSort` existed load with the default order.

## Tags

- Definitions live in `ServerSettings.tags` (`id`, `name`, `color`), shared by
  every paired client through `subscribeServerConfig`; palette suggestions in
  `ServerSettings.tagColors` (12 built-in colours when unset).
- Ids are generated once, never reused. Names are trimmed, 1–64 characters,
  without control characters or `"`, and unique case-insensitively.
  Colours are free `#rrggbb` values.
- Assignments: `AppThread.tagIds` / `ThreadShell.tagIds` via the
  `thread.tags.set { commandId, threadId, tagIds }` command (replace-all,
  idempotent, writes `thread.tags-updated`), and `ProjectShell.tagIds` through
  `projects.mutate` `project.update { tagIds }`. The legacy
  `AppThread.tags` / `thread.tag.set` string list is untouched.
- Threads inherit their project's tags in search. A fork copies its parent's
  tag ids once; worktree moves, archiving and soft deletion keep the same
  thread record, so tags survive them. Project tags survive renames and
  archiving.
- Recolour edits only the definition. Delete removes it; stale ids on records
  are ignored (ids are never reused). Merge moves every thread and project
  assignment from one tag to the other, then deletes the first; it needs a
  connection and the archived threads loaded.
- Rename and merge rewrite `tag:` terms in the default query and in this
  device's saved searches, recents and current chips. Saved searches and
  recents on other devices keep the old name.
- Assigning a tag shows at once and is undone if the server refuses it.
- Counts on **Settings → Tags** are own assignments over non-deleted threads
  (archived included) and projects.

## Where the code is

- Core: `crates/domovoi-core/src/query.rs` (grammar, evaluation, help table),
  `search.rs` (effective query, flat results, sorting, chips, suggestions),
  `tags.rs` (definitions, validation, refs, saved/recents helpers),
  `update/search.rs` (search and tag events), `sidebar.rs` (`SearchSort`,
  `search_rows`, default-query filtering).
- Parity: every client has the chips, the default restore, saved and recent
  deletion, tag merge and recolour.
- Model: `tag_ids` on `AppThread`, `ThreadShell`, `ProjectShell`;
  `ThreadTagsSet`; `TagDefinition`, `tags`, `tagColors`, `defaultThreadQuery`
  in `ServerSettings`.
- Server: `commands/thread.rs` `tags_set`; `rpc/shell.rs` project tag ids;
  `rpc/orchestration.rs` `threadIds` / `includeArchived` on `searchThreads`.
- Clients: Raven (`desktop/sidebar.rs`, `settings.rs`, `mod.rs`), Apple
  (`Common/SearchBar.swift`, `Common/TagsSettings.swift`, `macOS/SidebarPane.swift`,
  `macOS/SettingsWindow.swift`, `iOS/ThreadListView.swift`,
  `iOS/ServerSettingsScreens.swift`) and Android (`ui/threads/ThreadSearch.kt`,
  `ui/threads/ThreadList.kt`, `ui/settings/ServerTagsScreen.kt`, navigation).

## Accessibility

Chips, suggestions, tag rows and colour suggestions always carry their text
label beside any colour swatch; the default-query chip and negated chips are
labelled ("Not: Status: archived"); every chip button has a tooltip/token and
the clear and save controls have accessible names.

## Verification

- `cargo test -p domovoi_core` — grammar round-trips, evaluation (statuses,
  aliases, flags, own/inherited tags, provider/model/branch/project, ages,
  bots/hidden, default query override/clear), sorting, suggestions, saved
  names/recents, replay and view digests.
- `cargo test -p domovoi_model` — command and settings round trips.
- `cargo test -p domovoi-server --lib` — `thread.tags.set` validation, dedupe,
  fork copy, archive, workspace move, project tag ids, settings patch,
  `searchThreads` scope.
- `just mac-typegen`, `just android-typegen`; Xcode builds of `Domovoi`
  (macOS) and `DomovoiIOS`; `./gradlew :app:compileDebugKotlin`;
  `bash tools/raven/build.sh test` (Raven's UI is behind a feature, so a plain
  `cargo check -p domovoi-raven` does not compile it).
