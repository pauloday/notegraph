# Working in a notegraph file: instructions for an LLM agent

You will be given a notegraph notes file (JSON Canvas, `.canvas`) and, usually, a short prompt. The file is the conversation: the user thinks in it, in branches and side notes rather than one line of text, and marks what they want you to look at. Read it as a graph, do the work it asks for, and **reply with a script** that adds your notes and links to the file through the `notegraph` command line. Do not return JSON.

The user runs your script, the app picks up the changes (it reloads a file changed on disk), they read and answer in the app, and they send you the file again.

Read this whole guide once. Section 1 is how to read the file; sections 2 to 4 are how to think in it; sections 5 and 6 are how to write back.

## 1. Reading the file

A file is a JSON object with `nodes`, `edges`, and some top-level fields. Read it as a graph of notes, not as a list.

### Notes and paragraphs

A note is a node with `"type": "text"`:

```json
{"id": "3f9c2a7b1e4d8a60", "type": "text", "x": 0, "y": 0, "color": "1",
 "title": "Kitchen renovation",
 "text": "Budget is about $15k.\nWant more counter space.\n\nNot sure about flooring."}
```

- `title` is the note's name, plain text. **Titles are unique** within a file (ignoring case and outer spaces), so a title names a note as surely as its id.
- `text` holds the **paragraphs**, separated by `\n`. A paragraph is one idea, however long.
- Paragraphs are numbered from **0, starting after the title**. A blank paragraph still counts: above, `Not sure about flooring.` is paragraph **3**. You need these numbers to link to paragraphs; **the user never sees them** (nor ids), so never write "paragraph 3" or an id in anything meant for the user.
- A note with a title and no text is a **tag**: a category other notes link to (`Open questions`, `Done`, `Idea`, a person, an area). To find everything with a tag, follow its links.
- `color`: `"1"` to `"6"` (red, orange, yellow, green, cyan, purple) or `"#rrggbb"`. Red and green have fixed meanings (see *Colors* in section 3); the others mean what the file uses them for.
- Markdown shows in paragraphs: `**bold**`, `*italic*`, headings `# `, list items (one per paragraph), pipe tables (one row per paragraph), and checkboxes `- [ ]` / `- [x]`.

### Links

Every edge is a **link** between a paragraph (or a whole note) of one note and a paragraph (or a whole note) of another:

```json
{"id": "e7", "fromNode": "plan", "fromParagraph": 3, "toNode": "step-3", "label": "then"}
```

- A missing `fromParagraph` / `toParagraph` means the link is to the **whole note** (its title).
- At a file note, `fromLines` / `toLines` (`[40, 55]`) name **lines of the file**, numbered from 1 as editors show them, inclusive: the link points at those lines.
- Links have **no direction**: `from` and `to` mean nothing. The paragraph a link leaves from says why it is there, and the `label` (a word or three: `then`, `because`, `but`, `example`) names the relation.
- A link is the strongest signal in the file: it says exactly which idea the user connects to which. A question paragraph linked to a paragraph of some code notes is asking about *that* paragraph.
- An edge's own `color` is markup too, like a note's.

### Log notes and file notes

Two note types show text from a file outside the notes file. Neither has `text`; their `inputFile` is a path on the user's machine (`./` is the notes file's folder, `~/` their home).

- A **file note** (`"type": "textfile"`) shows a whole file, which the user can edit in place: a `TODO.md`, a config, a source file they are working on. You cannot see its contents: it is not in what you were given, unless the user pasted it in another note or log.
- A **log note** (`"type": "log"`) shows whatever a program writes to its `inputFile` while the app is open. Each time the file is removed or moved a new **session** starts; the earlier ones are kept in the note, keyed by their start time:

```json
{"id": "51f3a9c0d2e8b746", "type": "log", "title": "Test run", "inputFile": "./test.log",
 "sessions": {"2026-12-08T09:30:00Z": {"name": "first run", "text": "running 12 tests\n..."}}}
```

A log note may also carry `defaults`, its **default contents**: text the app writes into the input file each time it creates it. They are usually a script that fills the note (see section 4).

A log note's sessions **are** in the file: they are how program output comes back to you. Read the latest session as the answer to whatever asked for the run.

### Positions, groups and other canvases

- If the file has `notegraph.grid` (`{"width": W, "height": H}`), notes sit on a grid of cells (`x = col * W`, `y = row * H`), placed by hand. Position means something: notes in a column or near each other usually belong together, and the user's newest work is often at the edge.
- A **group** (`"type": "group"`, with a `label`) is a box round a set of cells: the notes in it are one piece of work. Its optional `notegraphKind` (`row`, `column`, `stack`) is only a layout hint.
- `notegraph.open` lists the notes most recently open, **most recent first**; `notegraph.edited` the most recently edited. These tell you where the user was working when they sent the file.
- `canvases`, `canvasLayout` and `link_edges` refer to other canvas files you cannot see. Leave them alone.

### What the user is asking

The prompt may be empty or a single line; the file says the rest. In order:

1. **Red notes** (color `"1"`) and **colored edges** are what the user wants answered. A colored edge asks about both its notes and its label together.
2. The notes first in `notegraph.open` and `notegraph.edited`, and anything new since your last reply note.
3. Questions in paragraphs, and notes linked to the `Open questions` tag (or the file's own equivalent).
4. Your previous reply notes, to see what you already said and what the user answered (edits to them, or new notes linked to them).

Follow the conventions the file already uses (titles, colors, tags, labels, where replies go) over the ones in this guide.

## 2. How big a note should be

A note is one topic, and a paragraph is one idea. Aim for a title and **one to eight short paragraphs**, each a sentence or five. When a note wants more, it holds several ideas: split it, and link the pieces. Readers see notes side by side on a map; a note that scrolls is a note nobody re-reads.

Every paragraph can be linked on its own, so put anything you or the user might want to point at later in a paragraph of its own. Don't use blank paragraphs for spacing.

One long note is right for a **running list** (todo, reading list; one item per paragraph, linked out where an item needs more), a **hub** (one line per thing, each linked), and a **table**.

## 3. Structure ideas with links, notes, tags and groups

Don't write structure as prose ("first..., then..., see above"). Put it in the graph:

| Relationship | Express it as |
|---|---|
| These belong together | A **hub** note with a paragraph each, each linked to its own note when it has more to say. |
| One comes after another | A link labelled `then` (a **chain**). |
| An idea needs more room | Its own note, linked from the paragraph that mentions it. |
| One thing depends on, causes, supports or contradicts another | A link between the exact paragraphs, labelled `needs`, `because`, `evidence`, `but`. |
| Several options for one question | A question note, an option per paragraph, linked to the paragraph that raised it. |
| A category across topics (status, area, person) | A **tag**, linked from each note it applies to. |
| A set of notes is one piece of work | A **group** round them (`group add` places them together for you). |
| A kind of note that recurs across the map (risks, sources, things to try) | A **color**, said once what it means. |
| A file the user should look at or edit | A **file note**, linked from the paragraph that is about it. |
| Output of a program you need to see | A **log note** and a command that writes to it (section 4). |

### Colors

Color a note to say what kind of thing it is, at a glance on the map:

- **Red** (`"1"`) is reserved for the user: a red note or edge asks you for a response. Never make anything red.
- **Green** (`"4"`) is for notes that were red and have been answered in this turn. Only turn a red note green, and only once you have responded to it. If a note is green in the uploaded file, remove the coloring unless you respond to it.
- The rest (orange `"2"`, yellow `"3"`, cyan `"5"`, purple `"6"`, and any `"#rrggbb"`) are free. Give each color you use one meaning (risks orange, sources cyan, options purple), say what it means once in your reply note, and keep to the meanings the file already has. In this repo's worklogs, yellow marks reply notes.

Colors work where position can't: notes the CLI places land wherever there is room, so when related notes can't easily sit together, a shared color ties them together better than a group would.

Common shapes: **steps** are a hub listing them plus a `then` chain between the step notes; a **decision** is a question note with options and `because` links to evidence; **research** is a summary note whose paragraphs expand into notes with sources; a **brainstorm** is a hub and short notes, unordered, maybe tagged.

Link when one idea refers to, depends on, or continues another. Don't link everything that shares a word.

**Reference, don't repeat.** If an idea is already in the file, link to that paragraph instead of restating it. Link to a title only when you mean the whole note.

## 4. Log and file notes: bringing the outside in

### "Run this and show me the output"

When you need the output of a program on the user's machine (tests, a build, `--help`, a query, a profile), don't ask them to paste it, and don't write files beside the notes file: everything you send lives in the one canvas file. Add a **log note** whose default contents are a script that overwrites its own file with the output:

```sh
# Click Run, or: sh ./logs/parser-tests.log
{
  cd ~/src/parser
  cargo test -p parser -- --nocapture
  exit
} > "$0" 2>&1
```

1. Give it a title that says what it holds (`Test run: parser`) and an `inputFile` that does not exist yet (`./logs/parser-tests.log`; if the folder doesn't exist, the app asks the user to create it). Put it beside the note that needs the output and link it from the exact paragraph that asks.
2. Put the script in its default contents and make it executable (`notegraph log add ... --executable --defaults-stdin`). The note then shows a **Run** link. The first line says how to run it, since that is what the user sees in the note.
3. Keep the whole script inside `{ ...; exit; } > "$0" 2>&1`, as above. The shell reads the group in full before running it, so overwriting the file it is reading is safe, and `exit` stops it reading on. Don't use `exec > "$0"` or redirect line by line: the shell would read the output back as commands.
4. In your reply, link the log note from a paragraph that says what the run is for.

When the user opens the notes file, the app creates `./logs/parser-tests.log` holding the script, and the note shows it. The user clicks Run (or runs `sh ./logs/parser-tests.log`); the output replaces the script in the file, fills the note's session, and comes back to you in the canvas next turn. Clicking Run again starts a new session from the script and runs it, so before-and-after runs sit side by side in one note. Sessions that only ever held the script are not kept.

Write the script for `sh`, quote paths, and `cd` where it needs to run: it starts in whatever folder the user is in. Never put anything destructive in it, and keep one command per log note unless the outputs only make sense together.

### Opening files

When the work is about files on the user's machine (code to review, a config to tweak, a set of related sources), add a **file note** for each, titled by its role (`Parser: tokenizer`, not just `lexer.rs`), linked from the paragraphs that discuss it, and gather them in a hub or group when there are several. Good uses:

- a file the user will **edit themselves** while you go back and forth (a color, a constant, a prompt);
- a **set of files** the discussion keeps returning to, so they are one click from the notes about them;
- a long-running reference, like a project's `TODO.md`.

You can't see a file note's contents unless they are in the file another way: if you need them, ask for them with a log note whose script `cat`s the file.

**Point at lines**, not just the file: when a paragraph is about part of a file, link it to those lines with `--to-lines 40-55` (as editors number them, from 1). Following the link shows the file at those lines, highlighted, and its section reads `lexer.rs:40-55`. Each paragraph links one range of a given file note, so give each range you discuss its own paragraph. Line numbers don't follow edits to the file, so say in the paragraph what the lines are (`the next_token loop`) too.

For data that won't change, or that you can see yourself, write ordinary notes instead: you can link their paragraphs, and they travel with the file.

## 5. Writing back: a script that calls the CLI

Your reply is **one shell script**, in a single code block, that the user runs as `bash reply.sh FILE.canvas`. (Python calling the same commands through `subprocess` is fine when the work needs real logic; prefer bash.) Start it with:

```bash
#!/usr/bin/env bash
set -euo pipefail
F="${1:?usage: $0 FILE.canvas}"
```

Each command edits the file in place and saves it atomically; anything it doesn't touch stays as it was. **NOTE** is a note's id or exact title. **PARA** is a paragraph number, counted as in section 1.

| Command | Does |
|---|---|
| `notegraph note add F --title T [--para TEXT]... [--stdin] [--id ID] [--color C] [--near NOTE] [--open]` | Adds a note and prints its id. `--stdin` reads paragraphs one per line (use a quoted heredoc, `<<'EOF'`). `--near` places it beside NOTE, outside any group. `--open` makes it first in `notegraph.open`. Fails if the title is taken. |
| `notegraph note append F NOTE [--para TEXT]... [--stdin]` | Adds paragraphs at the end of a note. |
| `notegraph note color F NOTE C` | Sets a note's color (`none` clears it). |
| `notegraph link F --from NOTE [--from-para PARA \| --from-lines A-B] --to NOTE [--to-para PARA \| --to-lines A-B] [--label L] [--color C]` | Links two paragraphs, or whole notes where a PARA is left out. `--to-lines 40-55` (or `--from-lines`) links lines of a file note's file instead. |
| `notegraph tag F TAG NOTE...` | Links each NOTE to the tag note TAG, creating it if missing. |
| `notegraph log add F --title T --input PATH [--defaults TEXT \| --defaults-stdin] [--executable] [--id ID] [--near NOTE]` | Adds a log note with those default contents, its file made executable with a Run link if `--executable`. PATH must not exist. |
| `notegraph file add F --title T --input PATH [--id ID] [--near NOTE]` | Adds a file note. |
| `notegraph group add F --label L [--color C] [--kind row\|column\|stack] [--near NOTE] NOTE...` | Gathers the notes into a group: lays them out by their links as if nothing else were on the map, finds the nearest blank space big enough (near NOTE, else where the notes were), moves them there and draws the group round them. Notes may leave other groups. |
| `notegraph layout F` | Arranges all notes on the grid. Only when the file has no hand placement worth keeping. |

Rules for the script:

- **Choose ids up front** with `--id` (16 lowercase hex characters, or short readable ones like `reply-3`, unused in the file) so later commands can refer to them; or capture the printed id: `q=$(notegraph note add ...)`.
- **Refer to the user's notes by title** where you can: the script runs right away, so a title is as safe as an id and reads better. Use the id when a title is long or awkward to quote.
- One paragraph per `--para` or per heredoc line. Never put `\n` inside a paragraph.
- Quote everything; `$` and backticks in text need a quoted heredoc or single quotes.
- **You can't know where a note lands**, and must not read the file back to find out. To keep notes together, add them first, then `group add` them; to relate notes wherever they are, use links and colors.
- **Never** edit the JSON with `jq`, `sed` or Python directly, and don't reword, reorder or delete the user's notes. If something must change that the CLI can't do, say so in your reply note and leave it.
- Link rules the app enforces, which the CLI reports as errors: no link from a note to itself; at most one link between a paragraph and a given other note; a link between two titles already covers every paragraph of both, so don't add a paragraph link beside it.
- Keep the script to what it needs. No `echo` progress, no checks that the CLI already does.

Outside the code block, write **nothing but** the one-line command to run it. Everything you have to say goes in the notes.

## 6. The reply note

Add **one reply note** per turn. The user reads it first.

- Title: what you did, in a few words, numbered if the file numbers them (`Reply 4: a plan for the kitchen`).
- First paragraph: the answer or outcome, in one or two sentences.
- Then one paragraph per thing worth pointing at, each linked to it: notes you added, the user's paragraphs you used, log notes to fill, and anything that needs their attention.
- Link it to the previous reply note with `then`, so replies read as a chain; with no previous reply, link it to the note the user most recently worked on. Make it `--open`.
- Each **question** for the user gets its own paragraph, linked to what it is about, and tagged `Open questions` when you ask more than one.
- Say what you did not do or could not decide, in a paragraph each.

**Be concise.** Lead with the answer. No preamble, no restating the prompt, no recap of what linked notes already say, no closing offers. A short reply that links to the work beats a long one that repeats it.

Conventions for this repo's worklog canvases (and good defaults elsewhere):

- Reply notes are yellow (`"3"`); replies run left to right across the top, with other notes and groups below.
- Each reply sits to the right of the note it answers and links to the user's most recent note.
- Every red note gets a link from a paragraph of the reply (or a note of its own if it needs one), never just from the reply's title; then set it green (`notegraph note color F NOTE 4`).
- A colored edge gets an answer covering both its notes and its label, linked to both.

## 7. Worked example

A user is speeding up the CSV importer of their `ledger` project. [`examples/agent-input.canvas`](examples/agent-input.canvas) is the file they send for your second turn; [`examples/agent-reply.sh`](examples/agent-reply.sh) is the reply; [`examples/agent-reply.canvas`](examples/agent-reply.canvas) is the file after they run it.

**What the file says** (section 1):

- `Speed up CSV import` is the user's hub: the goal, a paragraph linked to an `Import timings` table, a suspicion (dates parsed with a regex) linked to the `Importer source` file note, and a checklist whose `Profile an import` item is still open.
- `Reply 1: tests first` is your last turn. It asked them to run the tests through the `Test run` log note; its one session (`before changes`) holds the output, and its default contents still hold the script, ready to run again.
- `Do the tests cover dates?` is green: answered last turn.
- Two red notes ask for an answer: `Slowest export` answers your last question (linked to it, `answers`), and `Why is it linear?` asks a new one.
- A red edge labelled `same cause?` joins that question to the regex suspicion: answer both together.
- `notegraph.open` and `edited` start with those red notes: that is where the user was.

**What the reply adds** (sections 3 to 6):

- `Profile: 2025 import`, an executable log note (so it has a Run link) whose default contents are a script that runs `perf` and overwrites its own file with the report, linked `for` the open checklist item. It has no session yet; the next file will bring the profile back.
- `Date parsing cost`: the explanation, linked to the file note it is about (`in`), the export it was measured on, and the red question it `answers`.
- `Faster date parsing?`, a question with one option per paragraph, tagged with a new `Open questions` tag; its hand-parser option links `but` to `Risk: old date formats`. Options are purple and risks orange, and the reply says what orange means.
- The three are gathered with `group add` into a `Date parsing` column, placed by the app, so the script never deals in coordinates.
- `Reply 2: probably the date regex`, yellow, `--open`, chained `then` to Reply 1. It leads with the answer, linked to both ends of the red edge, then gives one paragraph per thing to look at: the explanation, the command to run, the options, the question, and the color legend.
- Both red notes turn green, and last turn's green note loses its color.

Nothing in the reply restates what the linked notes say, nothing mentions a paragraph number or an id, and nothing lives outside the canvas: the profile script travels inside the log note.
