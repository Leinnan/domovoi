# Chat design

How a conversation looks in every client. The reasons and the comparison behind it are in [chat-view-overhaul-plan.md](chat-view-overhaul-plan.md).

## Metrics

Each client keeps these numbers in one file and draws the transcript, the side chat and the composer from it:

- Mac, iPhone and iPad: `apps/domovoi-apple/Common/ChatMetrics.swift`
- Raven: `apps/domovoi-raven/src/desktop/chat_metrics.rs`
- Android: `apps/domovoi-android/app/src/main/java/com/crayen/domovoi/ui/theme/ChatMetrics.kt`

`just parity` reads this table and fails when a client's number is not the one here. To change a number, change it here and in the clients in one commit. A `–` means the client has no such number, and why is below the table.

| Token | Mac | iOS | Raven | Android | What it is |
|---|---|---|---|---|---|
| `column` | 736 | 736 | 736 | 736 | Widest the column gets: prose, cards, bubble and composer share its edges |
| `body` | 14 | – | 14 | 16 | Prose |
| `body_line` | 22 | – | – | 24 | Line height of prose |
| `step` | 13 | – | 13 | 14 | Step lines, group summaries |
| `meta` | 12 | – | 12 | 12 | Times, counts, captions |
| `heading_1` | 20 | – | – | 22 | Headings, semibold |
| `heading_2` | 17 | – | – | 19 | |
| `heading_3` | 15 | – | – | 17 | |
| `heading_4` | 14 | – | – | 16 | Level 4 and below |
| `heading_above` | 20 | 20 | – | 20 | Space above a heading |
| `heading_below` | 8 | 8 | – | 8 | Space below a heading |
| `paragraph_gap` | 10 | 12 | – | 12 | Between paragraphs and other blocks |
| `list_gap` | 4 | 6 | – | 6 | Between the items of a list |
| `code_radius` | 5 | – | – | 5 | The tile behind inline code |
| `block_radius` | 8 | 8 | 8 | 8 | Code blocks and tables |
| `bubble_share` | 0.8 | 0.85 | 0.8 | 0.85 | Widest a user message gets, of the column |
| `bubble_radius` | 16 | 18 | 16 | 18 | |
| `bubble_pad_x` | 14 | 14 | 14 | 14 | |
| `bubble_pad_y` | 10 | 10 | 10 | 10 | |
| `row_gap` | 8 | 10 | 8 | 10 | Between two rows of a turn |
| `turn_gap` | 24 | 24 | 24 | 24 | Between two turns |
| `step_height` | 26 | 32 | 26 | 32 | A step's line, at the standard text size |
| `step_icon` | 16 | 16 | 16 | 16 | |
| `card_radius` | 12 | 14 | 12 | 14 | Plans, requests that wait, errors, artifacts |
| `composer_radius` | 18 | 24 | 18 | 24 | |

- **iOS** has no text sizes of its own: prose is Dynamic Type's body, steps its subheadline and meta its footnote, so they follow the person's setting. Inline code is drawn by SwiftUI, which has square tiles only.
- **Raven**'s toolkit sets line heights, headings, block gaps and inline code itself. Headings are sent two levels down, which gives 18, 15 and 14 px.
- Text sizes on Mac and Android are for the standard setting and scale with it.

## Rules

**Cards** are for what waits on the person or is a document of its own: a plan, an approval or question that waits, an error that ended the turn, an artifact, a diagram. Everything else is a line. An answered request is a line too.

**Colour.** One accent, for links, send and focus. Text has three strengths. Orange, red and purple mark an icon or a label and never fill a surface, except on a card that waits for the person.

**A turn** is the user's bubble, the work, the reply, and one last line: the turn end (`ItemView.turn_end`). It has the files the turn changed, when it ran and for how long, and the reply's buttons, in that order: hidden buttons then leave no hole at the edge.

- The file count opens the list in place, and the list opens the diff. Without changes there is no count.
- Reverting is in the ⋯ menu and asks first.
- The latest turn always shows its buttons. With a pointer, older turns show them on hover and on keyboard focus; on a touch screen they are in the ⋯ menu.
- The buttons of a user's message stand beside the bubble, not under it.

**Finished work folds** (`ItemView.fold`) under "Worked for 5m 4s" when a completed turn took three steps or more, once the next message is sent: the latest turn stays as it was watched. The user's messages, the final reply and cards stay outside. A setting keeps it open, and a search that finds something inside opens it.

**A bot's chat** ([Bots](bots.md)) uses the same rows with marks the core adds (`RowMarkView`): the day, the bot's picture and name above what it says in a turn, and for a message nobody typed one centred line that names its automation or thread and opens to the text. Runs that found nothing fold into "3 quiet runs". In lists and replies the picture never moves.

## Holding still

Nothing moves unless you move it.

- A thread opens at its end, or where you left it (Raven always opens at the end).
- Only your own scrolling leaves or takes the end: any movement up leaves it, coming down to it follows it again.
- A message you send is held at the top and the reply fills in under it. The view stays there however long the reply gets; Jump to End, or scrolling there, follows it. The "Follow output" setting (off) keeps the end on a send instead.
- New output, a turn folding and earlier messages loading leave what you are reading where it is.
- Steps are one line per run, live or finished. The line opens only when you open it, or a find match is inside. What you opened stays open after it scrolls away.

The Mac checks these by replaying a turn into the app (`tools/apple/transcript-check.sh`, with `--ios` for a booted simulator), Android in `TranscriptScrollTest`, Raven in its UI fixture.

## Reading

| | Mac | iPhone, iPad | Android | Raven |
|---|---|---|---|---|
| The message a reply answers, named once it scrolls off | yes | yes, not in a side chat | yes, not in a side chat | yes |
| Copy Turn: what was asked and answered, as Markdown | ⋯ menu | turn menu | ⋯ menu | turn button |
| Wrap long code lines | yes | yes | yes | no |
| Find marks the words, not only the row | yes | yes | prose, code and your messages | no |
| A command's output in the transcript | last 12 lines, the rest in the side panel | last 12 lines, the rest in a sheet | last 12 lines, the rest full screen | as its row opens it |
| A diff in the transcript | first 20 lines, the rest in the side panel | first 20 lines, the rest in a sheet | as its row opens it | as its row opens it |

No preview scrolls up and down inside the transcript on Apple or Android. The Mac also scrolls it with Page Up, Page Down, Home and End.

## The composer

- One neutral surface at column width. The field first, then one row: `+`, permission, model, effort, any usage warning, then the microphone and send.
- Controls are quiet text with an icon and no fill. Colour marks only what needs noticing: the icon of Full access and of a usage warning.
- Plan mode is a purple "Plan ×" at the start of the row. The surface, its edge and the send button stay as they are. On phones it is turned on from `+`; the desktops keep a quiet Plan control and ⇧⇥.
- A new thread's project and checkout stand in a quiet line under the composer on the desktops, and in the new-thread screen on phones.
- When a phone's row is too narrow, the permission's name drops first, never the model's. At the largest text sizes the controls wrap (Android) or show icons (iPhone).
- The strip with the plan and the tasks shows while `shows_work` is on: a plan to accept or being drafted, or steps left. The core turns it off while something above the composer waits for the person, and once the work is done.

## The gallery

One conversation holds what a transcript can draw: short and long messages, an attachment, every markdown block, steps with a failure, a running command, an approval that waits, an error, turns with and without files, and a streaming reply. It is in `crates/domovoi-core/tests/common/gallery.rs`, and the core turns it into the views every client is given.

- `tools/chat-gallery.sh [folder] [simulator id]` draws it in Raven, the Mac app and, with a booted simulator, the iPhone app, as they were last built: light, dark, narrow, and the largest text on the phone. The pictures go to `.reference/chat-gallery`.
- `just android-screenshots` records it as `thread.gallery*.png`, and `just android-test` compares it.

Look at it in every client after a change to a row, and add to it when a row of a new kind is made.
