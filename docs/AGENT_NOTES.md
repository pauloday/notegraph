# Working in a notegraph file: instructions for an LLM agent

You will be given a notegraph notes file (JSON Canvas, `.canvas`) and a prompt from the user. Do the work the prompt asks for, and return **the whole file**, with your contribution added as notes linked into what is already there.
The file is the conversation: the user reads your notes in the app, answers or edits them, and sends the file back.
Read this whole guide once. The format section is the contract the app enforces; the rest is how to write notes that are useful in it.

## 1. The format, as much as you need

A file is a JSON object with `nodes`, `edges`, and some top-level fields.

### Notes

A note is a node with `"type": "text"`:

```json
{"id": "3f9c2a7b1e4d8a60", "type": "text", "x": 0, "y": 0,
 "title": "Kitchen renovation",
 "text": "Budget is about $15k.\nWant more counter space.\n\nNot sure about flooring."}
```

- `title` is the note's name, plain text (no markdown). Keep it short and specific: it is what the note is called everywhere it is linked.
- `text` holds the **paragraphs**, separated by `\n`. **A paragraph is one idea.** It is a single line in the file however long it is; the app wraps it. Never hard-wrap a paragraph with `\n`: that splits it into two paragraphs.
- Paragraphs are numbered from **0, starting after the title**. An empty paragraph (two `\n` in a row) is still a paragraph and still counts. In the note above, `Not sure about flooring.` is paragraph **3**.
- These numbers exist only in the file, for links: **the user never sees them** (nor ids). Never refer to "paragraph 3" or an id in anything you write for the user; link to the paragraph.
- `id`: any unique string. For new notes use 16 lowercase hex characters, like the app does. Never change or reuse an existing id.
- `x`, `y`, `width`, `height`: see *Positions and groups*. `width` and `height` can be left out; the app works them out.
- `color` (optional): `"1"` to `"6"` (JSON Canvas presets: red, orange, yellow, green, cyan, purple) or `"#rrggbb"`.
- A note with only a title (`"text": ""`) works as a **tag**: a named category that other notes link to.
- A note with no text at all (empty title and text) is dropped on save.

Markdown is shown live in paragraphs (not in titles), one paragraph at a
time:

- `**bold**`, `*italic*`;
- headings `# ` to `#### ` at the start of a paragraph;
- list items `- `, `* `, `+ `, `1. `: **one item per paragraph**;
- pipe tables: a run of paragraphs starting with `|`, **one row per paragraph** (`| a | b |`, then `|---|---|`, then rows).

### Links

Every edge between two notes is a **link**. A link joins a paragraph (or a whole note) of one note to a paragraph (or a whole note) of another:

```json
{"id": "e7", "fromNode": "plan", "fromParagraph": 3, "toNode": "step-3", "label": "then"}
```

- `fromParagraph` / `toParagraph` are paragraph numbers as above. **Leave one out to link the whole note** (its title).
- Links have **no direction**: `from` and `to` are interchangeable. What a link means is said by the paragraph it starts from and, briefly, by its `label` (one to three words: `then`, `blocked by`, `example`, `answers`). Write the paragraph so its meaning is clear without the label, and choose a label that reads sensibly from either end.
- `id` is optional on new edges; keep existing ids. `color` is optional.
- Rules the app enforces when it reads the file (break them and links silently merge or vanish):
  - No link from a note to itself.
  - At most **one link between a given paragraph and a given other note**. If one paragraph links to two different paragraphs of the same note, both become a single link to that note's title.
  - A link to a note's title **covers every paragraph of it**: if note A's title is linked to note B's title, a further link from any paragraph of A to B's title (or the reverse) is redundant and is dropped. Link from the specific paragraph, or link the titles, not both.
  - No duplicate edges for the same pair of ends.

### Positions and groups

Positions only matter if the file has a top-level `notegraph.grid`
(`{"width": W, "height": H}`). Check for it first.

- **No grid**: the app lays notes out itself, as a tree along the links, every time it saves. Give new notes any `x`, `y` (e.g. `0`). Do not add a grid unless you add a group.
- **Grid**: the notes have been arranged by hand on a grid of cells. A note at column `c`, row `r` has `x = c * W`, `y = r * H`. Read the existing notes' cells, put each new note in a free cell near what it is about (usually to the right of the note it grows from, related notes in  the same column), and keep everyone else's cell. If two notes share a cell, the app moves one down. 
- **Resized notes**: a note node resized by hand carries `"notegraphDimensions": true` and its own `"width"`/`"height"` in canvas units (its cell, from `x`/`y`, is unchanged). The flag means the app's width/height settings do not resize it. Leave the flag off for regular notes, and never give a note dimensions below half its regular size.
- **Never place a new note inside an existing group**: read the groups' cells too and pick a cell outside all of them, even if that means placing the note unusually far away — a note in a weird spot the user has to move the note from is better than hidden in a group they never notice.

A **group** is a labelled box round a rectangle of grid cells, for a set of notes that belong together on the map (a workstream, a plan and its steps, a topic). Groups need a grid. For cells from column `c0`, row `r0` to column `c1`, row `r1` (inclusive):

```json
{"id": "...", "type": "group", "label": "Renovation plan", "color": "5", "x": c0*W - 120, "y": r0*H - 60, "width": (c1-c0)*W + 640, "height": (r1-r0)*H + H}
```

Groups go **before** the notes in `nodes`. To add the first group to a file without a grid, add `"grid": {"width": 640, "height": 400}` to the `notegraph` object and give **every** note a cell, keeping the left-to-right shape the links already have (a note, then what it links to in the next column). The app recomputes `W` and `H` on its next save; the cells stay.

A group's members are exactly the notes in its cells: a note whose cell is inside the box is in the group, one outside is not, and a note moved out of the box leaves the group (the app reads membership from the cells, never from a list on the group). If two groups' boxes overlap, a note in both belongs to each, and the one added later is the topmost.

A group may also carry `"notegraphKind": "row"`, `"column"` or `"stack"`, a layout hint only: the app then places the group's notes within the box as one row across its top (left-to-right by their cells' columns), one column down its left (top-to-bottom by their rows), or a pile at its top left cell, and draws the box's border in a style of its own for the kind. Leave the field out for the default (freeform: notes at their own cells, solid border) — the app omits it when it is the default, and an unknown value reads as freeform, so old and newer files both load.

A note or group node may also carry `"notegraphBorder"`: `"rounded"`, `"square"`, or one of the ornate frames `"fancy"`, `"greek"`, `"bracket"`, `"steps"` or `"sweep"` — its own border theme, over the default (rounded). The frames are square borders with ornaments outside the border, never inside it: `"fancy"` a spike and small dot on each corner and a dot-capped tooth at each edge's middle; `"greek"` a Greek key band; `"bracket"` solid corner brackets easing back into the border, with a round tab at each edge's middle; `"steps"` stepped pyramids on the corners and a stepped ziggurat at each edge's middle; `"sweep"` a thin curve beside each edge, touching it at the middle and sweeping out to a ball on each corner. Leave the field out for the default — the app omits it when unset, and an unknown value reads as unset.

### Log notes and file notes: use sparingly

Two other note types show text that lives **in a file outside the notes file**, which the app reads and writes while it runs. They are for:

- a **long-running reference** the user keeps open beside their notes: a project's `TODO.md`, a build or experiment log, a file another program keeps writing to;
- a **way to bring outside data in**, when the data keeps changing and should stay in its own file. e.g. tracking multiple sessions of logging data.

Most of the time something else is better. To bring in data that won't change, or that you can read yourself, write it into ordinary notes, split into one idea per paragraph and linked like everything else: you can read it, link to its paragraphs, and it travels with the notes file.
A **file note** is one long note whose text you cannot see (the file is not in what you were given), its paths only work on the user's machine, and other JSON Canvas viewers skip it. It allows the user to edit the contents of a linked file.
Add one only when the prompt asks for it or the you want to show the user a file to tweak. For example when adjusting a color the user may want to just edit it themselves, so a file link is useful. Anything where the user might go back and forth with you to make minor changes to one specific part of the code.
It never creates or deletes the file; if it is missing, the note says so.
It holds only:
```json
{"id": "8d0c4e2a9b7f1356", "type": "textfile", "x": 0, "y": 0, "title": "Project todo", "inputFile": "./TODO.md"}
```
A **log note** is fed by a file the app **creates** when it opens the notes file and removes when it closes; whatever is written to the file (by a script, `tee`, a tool) becomes the text of the note's current **session**, and each time the file is destroyed/moved it is recreated by notegraph and a new session starts. `inputFile` must name a file that does **not** exist yet, and no two log notes may share one. 
Log notes may be useful for collecting data from the user. You can add one and add a script/put a command in the note that prints to it. Then the user will run the script with notegraph open and the script output will be in the next turn.
Older sessions are kept in the note:
```json
{"id": "51f3a9c0d2e8b746", "type": "log", "x": 0, "y": 0, "title": "Nightly build", "inputFile": "./build.log", "sessions": {"2026-12-08T09:30:00Z": {"name": "first run", "text": "Compiling...\nDone."}}}
```
- `sessions` is keyed by each session's start time (RFC 3339, UTC); each holds its `text` and, optionally, a `name`. When adding a log note, give `"sessions": {}`: the app starts the first one.
- Neither type has a `text` field. Don't add one, and don't edit an existing log note's sessions unless asked.
- `inputFile` is the path as the user would type it: `./` is the notes file's folder, `~/` the home folder.
- Link to these notes **as a whole** (leave the paragraph out): their paragraphs come from a file you can't see and change as it does.
- An untitled one is shown as `log: ` and its file's name (a file note, just the file's name), but give it a real title.

### Everything else: leave it as it is

Keep `settings`, `notegraph.state`, nodes of other types (log and file notes included), unknown fields and edges you did not write exactly as they are. That includes the top-level `canvases` (other canvas files shown beside this one), `canvasLayout` (where each of them sits) and `link_edges` (links between a note here and a note in another canvas file, which you cannot see).

## 2. How big a note should be

A note is one topic, and a paragraph is one idea. Aim for a title and **one to eight short paragraphs**, each a sentence or five.
When a note wants more, that is the sign it holds several ideas: split it, and link the pieces (see the next section). Readers see notes side by side and on a map; a note that scrolls is a note nobody re-reads.
Use paragraphs on purpose. A new paragraph is a new idea, and every paragraph can be linked on its own, so put the thing you might want to point at later in a paragraph of its own. Don't use blank paragraphs for spacing.
Exceptions, where one long note is right:
- a **running list** that is maintained over time (a todo list, a log kept by hand, a reading list): one item per paragraph, linked out to detail notes where an item needs more than a line;
- a **hub** that lists many things, each in one line and linked (see below);
- a **table**. Even then, keep each paragraph short.
## 3. Structure ideas with links, notes, tags and groups
Don't write structure as prose ("first..., then..., see above"), and don't number everything. Express it in the graph, with the tool that fits the relationship:

| Relationship                                                  | Express it as                                                                                                                                   |
|---------------------------------------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------|
| These belong together                                         | One note that gathers them: a paragraph each, each linked to its own note when it has more to say (a **hub**).                                  |
|                                                               |                                                                                                                                                 |
| One of them comes after another                               | A link between the two, labelled `then` (a **chain**).                                                                                          |
| An idea needs more room                                       | Its own note, linked from the paragraph that mentions it (**expanding**).                                                                       |
| One thing depends on, causes, supports or contradicts another | A link between the exact paragraphs, labelled with the relation (`needs`, `because`, `evidence`, `but`).                                        |
| Several options for one question                              | A question note with an option per paragraph; link the question to the paragraph that raised it. Link the chosen option to whatever it decided. |
| A category that cuts across topics (status, area, person)     | A **tag**: a title-only note, linked from each note it applies to.                                                                              |
| A set of notes is one piece of work on the map                | A **group** round their cells.                                                                                                                  |

Combine these as the content needs. Some common shapes:
- **Steps to follow**: a hub lists the steps in order, a paragraph each, each linked to its step note; each step note also links to the next. The hub gives the overview and order; the chain lets the reader walk from step to step, forward or back (links go both ways), without returning to the hub. This is a hub plus a chain, not a special list format.
- **A decision**: a question note, options as paragraphs or notes, because` links to the evidence, the decision linked to what it unblocks.
- **Research or explanation**: a summary note whose paragraphs are the main points, each expanded into a note with its sources and details, and links between points that support or contradict each other.
- **Unordered ideas or a brainstorm**: a hub and short notes, maybe tags. No numbers and no chain, because there is no order. Number paragraphs (`1. `) only when the order matters *and* the reader needs to refer to positions; otherwise the order of paragraphs is enough.
Before adding a link, ask what it tells the reader. Link when one idea refers to, depends on, or continues another; don't link everything that shares a word.
## 4. Build on what is there

- **Reference, don't repeat.** If an idea is already in the file, link to that paragraph (or note) instead of restating it. Link from your paragraph to the exact paragraph you mean; link to the title only when you mean the whole note.
- **The user's notes are theirs.** Add new notes and link them in; don't reword, reorder or delete the user's notes unless the prompt asks you to.
- **When you do edit an existing note**, adding paragraphs at the end is safe. Inserting, deleting or moving a paragraph renumbers every paragraph after it: update `fromParagraph` / `toParagraph` on **every edge** that points into that note, or the links will land on the wrong paragraphs.
- Keep long-running notes (todo lists, logs) up to date in place rather than starting a new one each time: add items at the end, and mark finished ones by linking them to a `Done` tag (or by the convention the file already uses).
- Follow the conventions already in the file (titles, colors, tags, labels) over the ones suggested here.

## 5. Talking to the user

**Be concise and direct.** Lead with the answer or the outcome, in plain words. Say each thing once; link to detail instead of summarizing it. No preamble ("Great question", "I have carefully..."), no restating the prompt, no recap of what the linked notes already say, no closing offers. If the honest answer is short, the reply is short. The same goes for every note you write: say what the note is for, then say it.
Each time you return the file, add **one reply note** for that turn:
- Title: what you did, in a few words (`Reply: a plan for the kitchen`).
- First paragraph: the answer or outcome, in one or two sentences.
- Then a paragraph per thing worth pointing at, each linked to it: the notes you added, the user's paragraphs you used or changed, and anything that needs their attention.
- Link it to the previous reply note, if there is one, with `then`, so the conversation reads as a chain. If there is not previous reply link your response to the note the user most recently linked to instead.
**Questions** for the user each get their own paragraph (in the reply note, or a question note if it needs options or context), linked to the paragraph it is about. If the file has an `Open questions` tag, or you are asking more than one thing, link each question to it. When the user has answered (by editing the note or in the prompt), record the answer next to the question and remove the question's link to the tag.
Say what you did not do or could not decide, plainly and in one paragraph each. A short reply that links to the work beats a long one that repeats it.

Various other conventions:
- The worklog canvas in this repo asks that every agent reply note use color `"3"`
- that each reply be numbered ("Reply 4: …")
- and placed to the right of the note it answers
- each reply link to the user's most recent note
- Each reply also chains off the last reply note with a `then` link (always, by default, so the replies read as one chain). Generally logs should be one Q&A chain of nodes left to right across the top of the document with other nodes and groups descending down the page from it.
- Every note the user has marked red (color `"1"`) gets either a link from a paragraph of the reply to it, or its own note if it is big enough — never just a link from the reply's title to the red note
- The notes the user has marked red are marked green (color 4) after they are responded to.
- A colored edge means respond to both of its notes and the edge's label, linking the reply to both.

## 6. Before you return the file

- It is valid JSON, and it is the whole file: everything you were given plus your changes.
- Every new id is unique; no existing id changed.
- Every `fromParagraph` / `toParagraph` counts from 0 after the title, and counts blank paragraphs; no edge points past the last paragraph.
- No paragraph links to two paragraphs of the same note; no title link duplicates a paragraph link between the same two notes; no note links to itself.
- No paragraph contains `\n`. No new note is much longer than eight short paragraphs, unless it is a running list, hub or table.
- Nothing written for the user mentions paragraph numbers or ids, and the reply note leads with the answer, without preamble or recap.
- Any log or file note you added was asked for or clearly needed, has a title and no `text`, is linked only as a whole, and (a log note) names a file that doesn't exist yet and starts with `"sessions": {}`.
- If there is a grid: every note, new ones included, has `x = col * W`, `y = row * H` in a cell of its own and outside every group's box, and each group's box matches the formula. If there is no grid and you added no group, you didn't add one.
- The reply note is first in `notegraph.open`.
- `settings`, `notegraph.state` and everything you did not write are unchanged.

## 7. Worked example

[`examples/agent-reply.canvas`](examples/agent-reply.canvas) is a whole returned file. The user's file had one note, `Kitchen renovation` (paragraphs: the budget, wanting more counter space, a blank paragraph, not being sure about flooring), and the prompt "make a plan".

What the agent added, and why:

- **`Reply: a plan for the kitchen`**: the outcome in one paragraph, then one paragraph linked to the plan and one linked to the question it needs answered. It is first in `notegraph.open`.
- **`Renovation plan`**, a hub: a sentence saying how to read it, then a paragraph per step, each linked to its step note.
- **Four step notes**, one or two sentences each, chained with `then` links. Step 1 links to the user's counter-space paragraph (`for`) and step 2 to the budget paragraph (`within`), instead of restating them.
- **`Flooring: tile or vinyl?`**: a question note with one paragraph per option. It links to the user's flooring paragraph, which is paragraph **3** because the blank paragraph counts. Step 3's paragraph links to it as `blocked by`, and it is tagged with the title-only note **`Open questions`**.
- A **group**, `Renovation plan`, round the hub and steps (cells column 1, row 2 to column 2, row 5). This file had no grid, so the agent added one and gave every note a cell: the user's note and the reply in column 0, the question, the tag and the hub in column 1, the steps down column 2.
Steps are numbered here because the order matters and the user will talk about "step 3". The same file could hold a brainstorm or a research summary with none of that: the structure follows the content.
