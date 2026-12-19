# notegraph in the browser

The notegraph app itself, compiled to WebAssembly, in a page whose
JavaScript shim stands in for the desktop: it gives the app its files, the
clipboard and file dialogs, and commits what the app saves to GitHub. The
app does not know it runs in a browser; see *In the browser* in
`docs/DESIGN.md` for how the pieces fit.

## Where files come from

- **GitHub**: the start screen takes `owner/repo@branch:path.canvas` (the
  branch may be left out for the default one) or a github.com link to the
  file. Public repositories open without a token. Committing needs a
  [fine-grained token](https://github.com/settings/personal-access-tokens/new)
  with **Contents: Read and write** on the repository; it stays in the
  browser (for the tab, or in local storage if you tick Remember) and is
  sent only to GitHub.
- **This browser**: the scratch pad, and your default settings, are kept
  in the browser's local storage.

A page address can name a file: `index.html#gh=owner/repo@branch:path.canvas`
opens it straight away; `index.html#scratch` opens the scratch pad.

The app's paths in a repository look like `/gh/owner/repo@branch/path`.
Open… (Ctrl+O) and the other file dialogs list the repository's files, and
take `owner/repo@branch:path` for a file in another repository.

## Saving

The app saves as it does on the desktop; the shim then commits every file
it changed in one commit, 15 seconds after the last save, when you switch
away from the tab, or when you press Commit in the bar at the bottom
right. The bar says what is still to commit. A save that changes only the
view (panning or zooming the map, switching views, opening a note) is not
committed; the view goes along with the next edit. Commits made elsewhere are
brought in every 20 seconds and when the window gets focus: a file the app
has open that changed on GitHub looks changed on disk to it, so the notes
file asks whether to reload, as on the desktop.

Log notes' input files are kept in the browser for the session and never
committed, as the desktop app removes them when it closes, unless GitHub
gets a file at that path (an agent's output, say): then GitHub's version
shows in the note. File notes read and write the repository's files.
Running a log note is not possible in the browser.

## Building and running

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock>
scripts/build-web.sh          # builds web/pkg/ and copies the font into web/fonts/
python3 -m http.server -d web # then open http://localhost:8000
```

The font is DejaVu Sans Mono (the `fonts-dejavu-core` package; set
`FONT_DIR` to its folder if it is elsewhere). Tests of the shim:
`node --test web/test/*.test.js`.

The GitHub Actions workflow `.github/workflows/pages.yml` builds it and
publishes it to GitHub Pages on each push to `main` that changes the app
or the page, once Pages is set to deploy from GitHub Actions in the
repository's settings.
