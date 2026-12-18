# notegraph web

A viewer and editor for notegraph `.canvas` files that runs in the
browser: plain HTML, CSS and JavaScript modules, no build step and no
dependencies. It shows a file as the map does (notes where the file puts
them, groups, links between paragraphs, the overview's titles when zoomed
out) and edits notes' titles and paragraphs, links and their labels,
colors, and where notes sit.

## Where files come from

- **This computer**: Open file, or drop a file on the page. Chromium
  browsers save back to the same file; others download the saved file.
- **GitHub**: Open from GitHub takes `owner/repo@branch:path.canvas` or a
  github.com link to the file, and can list a repository's `.canvas`
  files. Public repositories open without a token. Saving commits the
  file to its branch through the REST API, which needs a
  [fine-grained token](https://github.com/settings/personal-access-tokens/new)
  with **Contents: Read and write** on the repository. The token stays in
  the browser (for the tab, or in local storage if you tick Remember) and
  is sent only to `api.github.com`. If the file changed on GitHub since
  it was opened, the viewer asks before committing over it.

A page address can name a file: `index.html#gh=owner/repo@branch:path.canvas`
opens it straight away, and the bookmarklet in Help opens the file you are
looking at on github.com.

## How it edits

`canvas.js` is the file model, separate from the page so it is tested
under Node. It edits the parsed JSON in place, so fields and nodes it
does not know survive, and writes the file the way the app does (sorted
keys, two-space indents, `notegraph.open` and `notegraph.edited` on one
line each, whole floats as `1.0`), so a file the app saved and the viewer
saves again diffs only where it was edited.

- Editing a note's text keeps each link on its paragraph as lines are
  added, removed or reworded (a line diff); links from a deleted
  paragraph are removed. Titles stay unique.
- New links merge as the app's `Document::add_link` does.
- On an arranged file (`notegraph.grid`) notes snap to grid cells and
  swap with a note already there; groups are the cells they box, so
  moving a note in or out of a box changes its group, as on the map.
- Log and file notes are shown read-only: their text is in files on the
  machine running the app.
- An empty note is discarded when you leave it, as in the app.
- Right-click a note and pick "Focus: show only linked notes" to hide
  every note not linked to it, as a long click does on the app's map; it
  stays selected, without its dashed outline. A click on empty space (or
  "Show every note") shows them all again.
- Right-click a group and pick "Resize group" to size its box: its top
  left cell stays, its bottom right follows the pointer cell by cell, a
  click sets it (the notes in the new box are the group's), Esc or
  right-click cancels.
- Right-click empty space and pick "Hide links" to hide every link but
  the selected note's, as in the app; "Show links" shows them all again.

## Running and testing

Serve the folder with any static server (modules do not load from
`file://`), e.g. `python3 -m http.server -d web`, and open
`http://localhost:8000`. Tests: `node --test web/test/*.test.js`.

The GitHub Actions workflow `.github/workflows/pages.yml` publishes the
folder to GitHub Pages on each push to `main` that changes it, once Pages
is set to deploy from GitHub Actions in the repository settings. Any
other static host works too: copy the `.html`, `.css` and `.js` files.
