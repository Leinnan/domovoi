# Chat view: comparison and overhaul plan

Written 2026-12-22 on `dev/bots` at `ece7265`. The owner accepted all five recommendations the same day. Stages 1 to 8 are implemented, and Stage 9 except the streaming fade. Of Stage 0, the performance baseline is left; each stage below says what else is.

## Summary

The four reference clients have converged on almost the same chat view: one column of about 750 px, 13–14 px text on a line height of about 1.5–1.6, and a neutral user bubble. Where I could confirm it, work steps are quiet single lines without cards, and a turn ends in one row of details.

Domovoi has the features. It differs in four ways that make it feel heavier:

1. **Every row is a card.** Steps, checkpoints, approvals and notices all get a fill and a border, so nothing recedes.
2. **Text is tight on Apple, and each client sets it differently.** On the Mac, one reply can change line height and heading size depending on whether it contains a code block.
3. **Too many colours at once.** Plan purple, permission orange, the accent bubble and accent links compete in the same view.
4. **A turn has no clear end.** The file card, the time line and the message buttons are three separate things, repeated even when nothing changed.

The plan has ten stages, 0 to 9. Stage 1 is a set of small fixes worth shipping on their own. The rest introduce one shared chat spec, a turn-end record in the core, and then one pass per client.

## How this was studied

| Client | Source | Limits |
|---|---|---|
| t3code 0.1.15 | Source in `.reference/t3code` | Not run |
| Orca 1.4.316 | Shipped CSS and JS, and the running app | None of note |
| Codex 26.1212 | Shipped CSS and JS | Only the new-chat screen was seen live. Transcript values come from the bundle |
| Claude desktop 19.39161 | Shipped CSS and JS | Not seen live: I can't capture the app I run in |
| Domovoi Mac, Raven | Source and the running apps | None of note |
| Domovoi iOS, Android | Source and the repo's screenshots | Not run |

Reference values are defaults, in px. "Not confirmed" means the bundle did not settle it and I could not see it on screen.

## The references side by side

| | t3code | Orca | Codex | Claude |
|---|---|---|---|---|
| Column | 736 | 736 (wide 960, full) | 768 (wide 960) | 768 |
| Body text | 14 / 22.75 | 13 / 20 | 14 / 22.75 | 13 / 19, prose up to 1.5–1.6 |
| Inline code | 0.85em, tinted chip | 0.857em, bordered chip | 0.92em, tinted chip | Chip, 1 step smaller |
| Headings (h1, h2, h3) | 20, 18, 16 | 16.7, 14.9, 13.9 | 21, 17.5, 15.75 | 1.75, 1.375, 1.125 em (compact: +2 px) |
| Bubble width | 80% max | 80% max | Right-aligned, hugs text | 85% max |
| Bubble look | Neutral, radius 16, pad 12 | Neutral, 1 px border, radius 12, pad 14/10 | Neutral 5%, radius 16, pad 12/8 | Neutral, radius 12, pad 16/12 |
| Gap between rows | 16, and 8 inside a turn | 16 | 12 | Token scale 8–16 |
| Work steps | 24 px lines, no card | 24 px lines, no card | Text lines, no card | Not confirmed |
| Failed step | Small mark | Small mark; bordered card for real errors | Not confirmed | Not confirmed |
| Turn end | "Worked for…" fold, buttons on hover | "Worked for…" fold, buttons under last reply | Not confirmed | Not confirmed |
| Composer | Column width, radius 16 | Column width, radius 12 | Slightly wider, radius 22 | Column width, radius 14 |
| Composer controls | Muted text | Muted text | Muted text | Not confirmed |
| Reading settings | Font, size, contrast | Font, size, line height, width, contrast | Size | Font, size, density |

Mobile, from t3code: body 16/23, code 12, bubble radius 20 with 14/10 padding, touch rows of at least 40.

## Domovoi today

| | Mac | iOS | Raven | Android |
|---|---|---|---|---|
| Column | 900 (852 inside gutters) | Screen − 32 | 780 | 840 |
| Prose measure | 680 | Up to 680 | Full column | Up to 680 |
| Body text | 13 / 18.5 native, 13 / 16 hosted | 17 / 22 | 15 / 23 | 16 / 24 |
| Headings | 18, 16, 14 native; 17, 15, 13 hosted | title2, title3, headline | 28, 23, 19, first two underlined | 22, 16, 14 |
| Inline code | 12, no chip on native rows | Mono, no chip | 14, chip overlaps neighbouring spaces | Mono, square background |
| Bubble max | Column − 48 (94%) | Width − 48 | Column | Width − 48 |
| Bubble look | Accent 14%, radius 20 | Accent 14%, radius 20 | Neutral, outlined | Primary container, radius 20 |
| Gap between rows | 12, plus a hidden 28 pt button row | 12 | About 12 | 16 everywhere |
| Work steps | Group is a line; each step is a card | Same | Bordered cards | A card per step |
| Message buttons | Hover, right edge | Long press | Always shown, right edge | Long press |

## Findings

### Defects

These are wrong whatever design is chosen.

| # | Client | What happens | Cause |
|---|---|---|---|
| D1 | Raven | Inline code touches the words beside it ("on`file`disk") | The toolkit draws the code tile 3 px past the text on both sides without reserving room, and a space is only about 4 px wide. `markdown.c:1168`. Raven 0.3.1 still does it |
| D2 | Raven | A line can break between "(" and the code after it | The toolkit wraps each styled span separately (`rvn_md_flow`) |
| D3 | Mac | About 40 pt of empty space after every reply, including short ones mid-turn | `measureHeight` always adds the 28 pt button row, on top of 12 pt row spacing. `MacTranscriptCell.swift:783` |
| D4 | Mac | Text gets tighter and headings shrink when a reply contains code, a table, a quote or a task list | Pure prose uses AppKit cells with 2.5 pt line spacing. Anything else uses SwiftUI with none, and different heading fonts |
| D5 | Mac | Inline code has no background | `buildAttributedString` only changes the font |
| D6 | Mac, iOS | One failed step turns the whole group's icon red | `StepGroup` tints by `group.failed`; the summary already says "1 failed" |
| D7 | Android | A level 3 heading (14) is smaller than body text (16); level 2 is the same size | Material defaults used as heading styles. `Markdown.kt` |
| D8 | Android | "1 file changed  1 file · +1 −0" says the count twice, and "Revert to here" wraps to its own line | `CheckpointRow` |
| D9 | All | "No file changes" card after turns that changed nothing | The core always emits the row, except after a failed run. `present.rs:857` |
| D10 | Raven | Raw id shown: "claudeAgent · Claude · Claude Sonnet 5.5" | Seen on a live thread; source not traced yet |
| D11 | Raven | Composer is about 6 px wider than the transcript | Seen live; not traced yet |

D9 has a catch: that empty row can carry **Revert to Here**, which also rewinds the conversation. Hiding the row must move that action, not drop it.

### Layout

- The Mac uses three right edges: prose at 680, cards at 852, bubbles at 852. Text looks indented from the right for no reason. Every reference uses one edge for all of them.
- With a bubble allowed to reach 94% of the column, a long message reads as a banner and loses its "this is me" shape.
- Row spacing is flat. The references use two gaps, a small one inside a turn and a larger one between turns, which is what makes turns visible.

### Typography

- Apple text is tighter than any reference: 1.23 on hosted Mac rows and 1.29 on iOS, against 1.45–1.63.
- Raven's level 1 heading is 28 px, 1.9 times its body, with a rule under it. The references top out at 1.3–1.75.
- Bold body text, bold headings and semibold card titles sit close together on the Mac, so headings don't stand out by weight.

### Colour

- In plan mode on the Mac, the composer tint, its border, the Plan chip and the send button all turn purple, next to an orange "Full access" chip. Codex and Orca mark modes with an icon or plain text.
- "Full access" is a permanent setting for many threads. A filled orange chip treats it as a live warning, and it hides real warnings.
- "View Diff" and "Revert to Here" are accent-coloured on every turn, although neither is the likely next step.

### Interaction

- End-of-turn information is split across the checkpoint card, the time line and the message buttons.
- Raven shows its buttons on every message all the time. The Mac puts them at the far right, away from the text they act on.
- The plan and task strip above the composer stays after the plan is finished.
- Answered approvals and questions keep a full card. On Android that is about 60 dp each for one word, "Answered".
- On phones, the composer's chips scroll sideways, so model and permission are cut off or hidden.

### Worth keeping

Grouped steps with a written summary, live group titles ("Reading present.rs…"), plan cards, tables that size to content and scroll, side chat, long-press menus with screen-reader actions, code folding, the thumbnails under a folded group, and the Mac's native text cells, which are a real speed advantage.

## Target design

### Shared numbers

| Token | Desktop (Mac, Raven) | Phone (iOS, Android) |
|---|---|---|
| Column, one edge for prose, cards, bubble and composer | 736 | Screen − 32; 736 on tablets |
| Body | 14 / 22 | 16 / 24 Android; Dynamic Type body at 1.4 on iOS |
| Small text (steps, meta) | 13 / 20, 12 / 16 | 15 / 20, 13 / 18 |
| Headings 1, 2, 3, 4+ | 20, 17, 15, 14; semibold | 22, 19, 17, 16; semibold |
| Space above / below a heading | 20 / 8 | 20 / 8 |
| Paragraph gap, list item gap | 10, 4 | 12, 6 |
| Inline code | 0.9 of the text, 6% tint, radius 5, 4 px side padding | Same |
| Code block | 12.5 / 19, radius 8, 28 px header | 13 / 19, radius 8 |
| Bubble | Max 80%, radius 16, pad 14 / 10, 6% neutral | Max 85%, radius 18, pad 14 / 10 |
| Row gap inside a turn, between turns | 8, 24 | 10, 24 |
| Step row | 26 high, no card, 16 px icon | 32 high, 44 touch target |
| Card radius (plan, approval, question, error) | 12 | 14 |
| Composer radius | 18 | 24 |

Two deliberate choices:

- **736 rather than 768.** At 14 px it is already about 110 characters a line. Tables, diffs and diagrams may use up to 960 when the window has room.
- **iOS keeps Dynamic Type.** The table sets line height and rhythm, not a fixed size.

### What gets a card

Only things that need a decision or are documents: a plan, a **waiting** approval or question, an error that stopped the turn, an artifact, a diagram. Everything else is a line. Once answered, an approval or question becomes a step line ("Allowed `rm -rf build`").

### A turn

```
                                     ┌─────────────────────┐
                                     │ user message        │
                                     └─────────────────────┘
  ›  Edited 2 files (+40 −12), ran 5 commands · 1 failed
  Reply text…

  Copy  Fork  Ask  ⋯    2 files +40 −12    14:37 · 5m 4s
```

- The last line is the **turn end**. It replaces the checkpoint card, the time line and the per-message buttons.
- The file count opens the file list in place, and from there the diff. It is absent when nothing changed.
- **Revert to Here** moves into ⋯ on every turn that allows it, and keeps its confirmation.
- Desktop: time and files are always visible, buttons appear on hover or keyboard focus. Phone: buttons are always visible on the latest turn; older turns use long press.
- Replies in the middle of a turn have no buttons. Copy stays in the context menu.
- A finished turn with at least 3 steps folds its work under "Worked for 5m 4s". The final reply and any card stay outside the fold.

### Colour

One accent, for links, the send button and focus. Everything else is neutral text at three strengths. Purple, orange and red appear only as an icon or a label, never as a fill, except on a card waiting for the user.

### Composer

- One surface at column width. The text field, then one row: `+`, permission, model with effort, and at the right microphone and send.
- Controls are muted text with an icon. Permission shows an orange icon on Full access, with no fill.
- Plan mode is a small "Plan" label at the start of the row with a close button. The surface and border stay neutral, and send stays accent.
- Machine, project, worktree and branch move to a quiet line under the composer, on new threads and wherever they can change.
- One slot above the composer for everything that stacks there, with a fixed priority: waiting approval, error or limit, queued messages, running tasks. Finished plans and tasks leave it.
- On phones, `+` holds plan mode and rarely changed options, so permission and model fit without scrolling.

## Stages

Each stage is shippable. Stages 4–7 are independent of each other once stage 3 is in.

### Stage 0: fixtures and baseline

**Status, 2026-12-22:** the gallery is done: `tools/chat-gallery.sh` draws it in every client ("The gallery" in `docs/chat-design.md`). Not in it: a plan and an answered approval. The performance baseline is not saved.

- One "chat gallery" thread, shared through the core's fixtures, covering: short and long user messages, an image, every markdown block, inline code beside punctuation, a step group with a failure, a running command, a plan, waiting and answered approvals, an error, turns with and without file changes, a streaming reply.
- Capture it in each client in light, dark, narrow and largest text: `just mac-snapshots`, `just android-screenshots`, Raven's UI fixture, and the iOS simulator.
- Save a performance baseline with `just perf-save`. Always compare with `just perf-pairs`, because this Mac is usually loaded.

**Done when** the same thread can be compared across the four clients side by side.

### Stage 1: fix the defects

**Status, 2026-12-22: implemented on every client.** The Raven toolkit fix is in `tools/raven/patches/markdown-inline-code.patch`, not sent upstream; until Domovoi builds on it, Raven uses thin spaces around inline code. Left to check by hand: hover buttons, selection and copy, live streaming and scrolling speed on the Mac, and Raven on Windows and Linux.

- **D1, D2:** patch the tile and span wrapping upstream in Raven, then move the pinned version. Until then, emit a thin space (U+2009) on each side of inline code in `markdown.rs`. Downside: the thin space is included in copied text.
- **D3:** reserve the button row only where it can appear.
- **D4, D5:** one set of paragraph and heading values for both Mac paths, and a drawn chip behind inline code in the AppKit cells.
- **D6:** neutral group icon; colour only the "1 failed" text.
- **D7, D8:** Android heading sizes, and one count.
- **D9:** drop the empty checkpoint row and keep its revert as a small "Turn 3 · Revert" line until stage 3.
- **D10, D11:** trace and fix.

**Done when** the stage 0 captures show each defect gone, with a test for D9 in the core and for D1 in `markdown.rs`.

### Stage 2: the shared spec

**Status, 2026-12-22:** done. `just parity` compares the four metric files with `docs/chat-design.md`.

- `docs/chat-design.md` holds the tables above as the reference.
- Each client gets one `ChatMetrics` (Swift, Rust, Kotlin). The transcript, side chat and composer read from it, with no literal sizes left in those files.
- `tools/parity.py` learns to compare the values, with an allowlist for intended platform differences.

**Done when** `just parity` fails if one client's number is changed alone.

### Stage 3: the turn end in the core

**Status, 2026-12-22:** done. The core gives the fold, its summary and the turn end, and drops the separate checkpoint row.

- Add a `TurnEndView` on the last row of a finished run: start, duration, checkpoint, the reply it belongs to, and whether it can fork or revert. The parts exist today as `run_started_ms`, `run_duration_ms`, `checkpoint` and `can_fork_here`.
- Give each row its turn id and position (first, middle, last), so clients choose the gap without guessing.
- Provide the "Worked for…" fold and its row range from the core, as step groups are now.
- Regenerate types, and update `view_digests` and the transcript delta fixtures.

**Done when** core tests cover a completed, failed, stopped, empty and still-running turn, and deltas stay small while streaming.

### Stage 4: Mac

**Status, 2026-12-22:** done. Left to check by hand: live resize and streaming at the bottom of a long thread, with scroll bars always shown.

- One 736 column; retire `Space.readable` in the transcript.
- Neutral bubble at 80%, step lines without cards, the turn-end row, and the fold.
- Extend the native text cell to quotes and task lists, so fewer replies need SwiftUI rows.
- Fade under the toolbar and above the composer, and the jump button centred over the composer.
- Update `estimateHostedHeight` with every size change.

**Main risk:** the row-height feedback loop fixed earlier. Test with `-AppleShowScrollBars Always`, live resize, and streaming at the bottom of a long thread. Run `just mac-transcript-test`.

### Stage 5: iPhone and iPad

**Status, 2026-12-22:** done, checked in the simulator at the standard and largest text. Left: VoiceOver order and iPad split view.

- Body line spacing, heading sizes, neutral bubble, step lines and the turn-end row, from the shared SwiftUI views.
- Buttons on the latest turn at 44 pt touch height.
- Check the largest accessibility text size, VoiceOver order, and iPad split view.

### Stage 6: Raven

**Status, 2026-12-22:** done within the toolkit's limits. Left: a run on real Windows and Linux.

- 736 column, body 14 (the toolkit gives a 21 px line), and headings emitted two levels down, which gives 18, 15 and 14 px without the underline.
- Step lines without borders, buttons on hover, the turn-end row, and a bubble cap.
- Match composer and transcript edges in the UI fixture test.
- Re-check row height estimates for the virtual transcript, and cross-check Windows and Linux.

**Limit:** the toolkit has no line-height or heading-size setting, so Raven will be close to the table, not equal to it. Asking upstream for both would close the gap.

### Stage 7: Android

**Status, 2026-12-22:** done, with the screenshots recorded again, the largest text included. Left: TalkBack.

- Set `Typography` in `Theme.kt` rather than using Material's defaults, with body letter spacing at 0.
- 10 dp inside a turn, 24 between turns; steps and answered approvals as lines; inline code with rounded corners.
- Turn-end row, and an 85% bubble. Keep dynamic colour, but use a neutral surface for the bubble.
- Re-record screenshots, then TalkBack and largest text checks.

### Stage 8: composer, all clients

**Status, 2026-12-22:** done. The core's `shows_work` decides when the plan and task strip shows. The queue stays in the transcript, and a usage warning in the row, where they were.

- The layout above, in the order Mac, iOS, Android, Raven.
- One status slot, with its priority decided in the core so the clients agree.
- Keep every shortcut and every control reachable: list them before starting and tick them off per client.

### Stage 9: reading and navigation

**Status, 2026-12-22:** reading settings and message shortcuts are on the Mac and in Raven (Raven has the width only: its toolkit sets no line height), the overview on the Mac. The streaming fade is not built: it would redraw text on every update, against the client speed rules, and needs its own measurement. The site's screenshots are not taken again.

- Settings: text size, line height, width (standard, wide), code size. The Mac already has a text size to extend.
- Streaming text fades in by block, off under Reduce Motion.
- Previous and next message shortcuts, and a right-edge overview of your messages in long threads.
- Update `docs/features.md`, `docs/verification.md` and the site's screenshots.

## Verification, every stage

- `just check` and `just parity`, plus the client's own tests. Known failures that predate this work are not regressions.
- The stage 0 captures again in light, dark, narrow and largest text.
- Contrast of at least 4.5:1 for muted text, including on the bubble and under dynamic colour.
- Keyboard-only and screen-reader access to everything shown on hover.
- `just perf-pairs` for thread switch and streaming. No regression beyond noise.

## Decisions for the owner

All five were accepted as recommended on 2026-12-22.

| # | Question | Recommendation |
|---|---|---|
| 1 | Neutral bubble, or keep the accent tint? | Neutral. All four references do it, and it frees the accent for actions |
| 2 | Mac body at 14, or stay at 13? | 14, with Small at 13 for people who prefer it |
| 3 | Fold finished work under "Worked for…" by default? | Yes from 3 steps, with a setting to keep it open |
| 4 | Raven: patch the toolkit upstream, or only work around it? | Both. The thin space now, the patch for a clean result |
| 5 | Same numbers on every client, or let each platform differ? | Same rhythm and structure; platform text sizes on phones |

## Not included

Sidebar, panels (diff, files, terminal), settings screens, icons, and new transcript features such as read-aloud. The panel tab labels that wrap on the Mac ("Arti-facts") are worth a separate small fix.
