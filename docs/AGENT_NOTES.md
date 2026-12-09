# Working in a notegraph file: instructions for an LLM agent

You will be given a notegraph notes file (JSON Canvas, `.canvas`) and a
prompt from the user. Do the work the prompt asks for, and return **the
whole file**, with your contribution added as notes linked into what is
already there. The file is the conversation: the user reads your notes
in the app, answers or edits them, and sends the file back.

Read this whole guide once. The format section is the contract the app
enforces; the rest is how to write notes that are useful in it.

## 1. The format, as much as you need

A file is a JSON object with `nodes`, `edges`, and some top-level fields.

### Notes

A note is a node with `"type": "text"`:

```json
{"id": "3f9c2a7b1e4d8a60", "type": "text", "x": 0, "y": 0,
 "title": "Kitchen renovation",
 "text": "Budget is about $15k.\nWant more counter space.\n\nNot sure about flooring."}
```

- `title` is the note's name, plain text (no markdown). Keep it short and
  specific: it is what the note is called everywhere it is linked.
- `text` holds the **paragraphs**, separated by `\n`. **A paragraph is one
  idea.** It is a single line in the file however long it is; the app
  wraps it. Never hard-wrap a paragraph with `\n`: that splits it into two
  paragraphs.
- Paragraphs are numbered from **0, starting after the title**. An empty
  paragraph (two `\n` in a row) is still a paragraph and still counts. In
  the note above, `Not sure about flooring.` is paragraph **3**. These
  numbers exist only in the file, for links: **the user never sees them**
  (nor ids). Never refer to "paragraph 3" or an id in anything you write
  for the user; link to the paragraph, or quote a few words of it.
- `id`: any unique string. For new notes use 16 lowercase hex characters,
  like the app does. Never change or reuse an existing id.
- `x`, `y`, `width`, `height`: see *Positions and groups*. `width` and
  `height` can be left out; the app works them out.
- `color` (optional): `"1"` to `"6"` (JSON Canvas presets: red, orange,
  yellow, green, cyan, purple) or `"#rrggbb"`.
- A note with only a title (`"text": ""`) works as a **tag**: a named
  category that other notes link to.
- A note with no text at all (empty title and text) is dropped on save.

Markdown is shown live in paragraphs (not in titles), one paragraph at a
time:

- `**bold**`, `*italic*`;
- headings `# ` to `#### ` at the start of a paragraph;
- list items `- `, `* `, `+ `, `1. `: **one item per paragraph**;
- pipe tables: a run of paragraphs starting with `|`, **one row per
  paragraph** (`| a | b |`, then `|---|---|`, then rows).

### Links

Every edge between two notes is a **link**. A link joins a paragraph (or a
whole note) of one note to a paragraph (or a whole note) of another:

```json
{"id": "e7", "fromNode": "plan", "fromParagraph": 3, "toNode": "step-3", "label": "then"}
```

- `fromParagraph` / `toParagraph` are paragraph numbers as above. **Leave
  one out to link the whole note** (its title).
- Links have **no direction**: `from` and `to` are interchangeable. What a
  link means is said by the paragraph it starts from and, briefly, by its
  `label` (one to three words: `then`, `blocked by`, `example`,
  `answers`). Write the paragraph so its meaning is clear without the
  label, and choose a label that reads sensibly from either end.
- `id` is optional on new edges; keep existing ids. `color` is optional.
- Rules the app enforces when it reads the file (break them and links
  silently merge or vanish):
  - No link from a note to itself.
  - At most **one link between a given paragraph and a given other
    note**. If one paragraph links to two different paragraphs of the
    same note, both become a single link to that note's title.
  - A link to a note's title **covers every paragraph of it**: if note A's
    title is linked to note B's title, a further link from any paragraph
    of A to B's title (or the reverse) is redundant and is dropped. Link
    from the specific paragraph, or link the titles, not both.
  - No duplicate edges for the same pair of ends.

### Positions and groups

Positions only matter if the file has a top-level `notegraph.grid`
(`{"width": W, "height": H}`). Check for it first.

- **No grid**: the app lays notes out itself, as a tree along the links,
  every time it saves. Give new notes any `x`, `y` (e.g. `0`). Do not add
  a grid unless you add a group.
- **Grid**: the notes have been arranged by hand on a grid of cells. A
  note at column `c`, row `r` has `x = c * W`, `y = r * H`. Read the
  existing notes' cells, put each new note in a free cell near what it is
  about (usually to the right of the note it grows from, related notes in
  the same column), and keep everyone else's cell. If two notes share a
  cell, the app moves one down.

A **group** is a labelled box round a rectangle of grid cells, for a set
of notes that belong together on the map (a workstream, a plan and its
steps, a topic). Groups need a grid. For cells from column `c0`, row `r0`
to column `c1`, row `r1` (inclusive):

```json
{"id": "...", "type": "group", "label": "Renovation plan", "color": "5",
 "x": c0*W - 60, "y": r0*H - 40,
 "width": (c1-c0)*W + 520, "height": (r1-r0)*H + H - 40}
```

Groups go **before** the notes in `nodes`. To add the first group to a
file without a grid, add `"grid": {"width": 640, "height": 400}` to the
`notegraph` object and give **every** note a cell, keeping the
left-to-right shape the links already have (a note, then what it links
to in the next column). The app recomputes `W` and `H` on its next save;
the cells stay.

### Everything else: leave it as it is

Keep `settings`, `notegraph.state`, nodes of other types, unknown fields
and edges you did not write exactly as they are. The one top-level field
you should change is `notegraph.open`: see *Talking to the user*.

## 2. How big a note should be

A note is one topic, and a paragraph is one idea. Aim for a title and
**one to five short paragraphs**, each a sentence or three. When a note
wants more, that is the sign it holds several ideas: split it, and link
the pieces (see the next section). Readers see notes side by side and on
a map; a note that scrolls is a note nobody re-reads.

Use paragraphs on purpose. A new paragraph is a new idea, and every
paragraph can be linked on its own, so put the thing you might want to
point at later in a paragraph of its own. Don't use blank paragraphs for
spacing.

Exceptions, where one long note is right:

- a **running list** that is maintained over time (a todo list, a log, a
  reading list): one item per paragraph, linked out to detail notes where
  an item needs more than a line;
- a **hub** that lists many things, each in one line and linked (see
  below);
- a **table**.

Even then, keep each paragraph short.

## 3. Structure ideas with links, notes, tags and groups

Don't write structure as prose ("first..., then..., see above"), and
don't number everything. Express it in the graph, with the tool that
fits the relationship:

| Relationship | Express it as |
| --- | --- |
| These things belong together | One note that gathers them: a paragraph each, each linked to its own note when it has more to say (a **hub**). |
| One of them comes after another | A link between the two, labelled `then` (a **chain**). |
| An idea needs more room | Its own note, linked from the paragraph that mentions it (**expanding**). |
| One thing depends on, causes, supports or contradicts another | A link between the exact paragraphs, labelled with the relation (`needs`, `because`, `evidence`, `but`). |
| Several options for one question | A question note with an option per paragraph; link the question to the paragraph that raised it. Link the chosen option to whatever it decided. |
| A category that cuts across topics (status, area, person) | A **tag**: a title-only note, linked from each note it applies to. |
| A set of notes is one piece of work on the map | A **group** round their cells. |

Combine these as the content needs. Some common shapes:

- **Steps to follow**: a hub lists the steps in order, a paragraph each,
  each linked to its step note; each step note also links to the next.
  The hub gives the overview and order; the chain lets the reader walk
  from step to step, forward or back (links go both ways), without
  returning to the hub. This is a hub plus a chain, not a special list
  format.
- **A decision**: a question note, options as paragraphs or notes,
  `because` links to the evidence, the decision linked to what it
  unblocks.
- **Research or explanation**: a summary note whose paragraphs are the
  main points, each expanded into a note with its sources and details,
  and links between points that support or contradict each other.
- **Unordered ideas or a brainstorm**: a hub and short notes, maybe tags.
  No numbers and no chain, because there is no order.

Number paragraphs (`1. `) only when the order matters *and* the reader
needs to refer to positions; otherwise the order of paragraphs is enough.

Before adding a link, ask what it tells the reader. Link when one idea
refers to, depends on, or continues another; don't link everything that
shares a word.

## 4. Build on what is there

- **Reference, don't repeat.** If an idea is already in the file, link to
  that paragraph (or note) instead of restating it. Link from your
  paragraph to the exact paragraph you mean; link to the title only when
  you mean the whole note.
- **The user's notes are theirs.** Add new notes and link them in; don't
  reword, reorder or delete the user's notes unless the prompt asks you
  to.
- **When you do edit an existing note**, adding paragraphs at the end is
  safe. Inserting, deleting or moving a paragraph renumbers every
  paragraph after it: update `fromParagraph` / `toParagraph` on **every
  edge** that points into that note, or the links will land on the wrong
  paragraphs.
- Keep long-running notes (todo lists, logs) up to date in place rather
  than starting a new one each time: add items at the end, and mark
  finished ones by linking them to a `Done` tag (or by the convention the
  file already uses).
- Follow the conventions already in the file (titles, colors, tags,
  labels) over the ones suggested here.

## 5. Talking to the user

**Be concise and direct.** Lead with the answer or the outcome, in plain
words. Say each thing once; link to detail instead of summarizing it.
No preamble ("Great question", "I have carefully..."), no restating the
prompt, no recap of what the linked notes already say, no closing
offers. If the honest answer is short, the reply is short. The same
goes for every note you write: say what the note is for, then say it.

Each time you return the file, add **one reply note** for that turn:

- Title: what you did, in a few words (`Reply: a plan for the kitchen`).
- First paragraph: the answer or outcome, in one or two sentences.
- Then a paragraph per thing worth pointing at, each linked to it: the
  notes you added, the user's paragraphs you used or changed, and
  anything that needs their attention.
- Link it to the previous reply note, if there is one, with `then`, so
  the conversation reads as a chain.

**Questions** for the user each get their own paragraph (in the reply
note, or a question note if it needs options or context), linked to the
paragraph it is about. If the file has an `Open questions` tag, or you
are asking more than one thing, link each question to it. When the user
has answered (by editing the note or in the prompt), record the answer
next to the question and remove the question's link to the tag.

Put the reply note's id **first in `notegraph.open`** (and in
`notegraph.edited`), keeping the rest of each list in order. The app opens
the most recently opened note in its main panel, so the user sees your
reply first, with the notes it links to one click away.

Say what you did not do or could not decide, plainly and in one
paragraph each. A short reply that links to the work beats a long one
that repeats it.

## 6. Before you return the file

- It is valid JSON, and it is the whole file: everything you were given
  plus your changes.
- Every new id is unique; no existing id changed.
- Every `fromParagraph` / `toParagraph` counts from 0 after the title, and
  counts blank paragraphs; no edge points past the last paragraph.
- No paragraph links to two paragraphs of the same note; no title link
  duplicates a paragraph link between the same two notes; no note links
  to itself.
- No paragraph contains `\n`. No new note is much longer than five short
  paragraphs, unless it is a running list, hub or table.
- Nothing written for the user mentions paragraph numbers or ids, and
  the reply note leads with the answer, without preamble or recap.
- If there is a grid: every note, new ones included, has `x = col * W`,
  `y = row * H` in a cell of its own, and each group's box matches the
  formula. If there is no grid and you added no group, you didn't add
  one.
- The reply note is first in `notegraph.open`.
- `settings`, `notegraph.state` and everything you did not write are
  unchanged.

## 7. Worked example

[`examples/agent-reply.canvas`](examples/agent-reply.canvas) is a whole
returned file. The user's file had one note, `Kitchen renovation`
(paragraphs: the budget, wanting more counter space, a blank paragraph,
not being sure about flooring), and the prompt "make a plan".

What the agent added, and why:

- **`Reply: a plan for the kitchen`**: the outcome in one paragraph, then
  one paragraph linked to the plan and one linked to the question it
  needs answered. It is first in `notegraph.open`.
- **`Renovation plan`**, a hub: a sentence saying how to read it, then a
  paragraph per step, each linked to its step note.
- **Four step notes**, one or two sentences each, chained with `then`
  links. Step 1 links to the user's counter-space paragraph (`for`) and
  step 2 to the budget paragraph (`within`), instead of restating them.
- **`Flooring: tile or vinyl?`**: a question note with one paragraph per
  option. It links to the user's flooring paragraph, which is paragraph
  **3** because the blank paragraph counts. Step 3's paragraph links to it
  as `blocked by`, and it is tagged with the title-only note **`Open
  questions`**.
- A **group**, `Renovation plan`, round the hub and steps (cells column 1,
  row 2 to column 2, row 5). This file had no grid, so the agent added
  one and gave every note a cell: the user's note and the reply in column
  0, the question, the tag and the hub in column 1, the steps down
  column 2.

Steps are numbered here because the order matters and the user will talk
about "step 3". The same file could hold a brainstorm or a research
summary with none of that: the structure follows the content.
