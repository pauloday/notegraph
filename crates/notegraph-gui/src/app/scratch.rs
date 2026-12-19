//! The scratch pad in the app: jotting a scratch note from wherever the
//! keyboard is (the scratch key), going back with Esc, and showing the
//! scratch file on the map as a linked canvas the open file does not
//! link (see `notegraph_core::scratch`). With the `scratch_group`
//! setting on, scratch notes go in the file opened's scratch group
//! instead, and the scratch file is not used.

use std::path::{Path, PathBuf};
use web_time::Instant;

use notegraph_core::grid::{self, Places};
use notegraph_core::multicanvas::LinkEnd;
use notegraph_core::scratch as core;
use notegraph_core::vim::Mode as VimMode;
use notegraph_core::{Canvas as CanvasFile, Cursor, Document, NodeId, Settings};

use super::canvases::{full_path, ROOT};
use super::{App, Mode};
use crate::graph::{GraphView, LoadedCanvas};
use crate::storage;
use crate::view::{Expanded, Focus, Pane};

/// The id the scratch file goes by among the loaded canvases when the
/// open file does not link it.
pub(super) const SCRATCH: &str = "\u{1f}scratch";

/// The title of the bar over the main panel while a scratch note is
/// jotted.
pub(super) const BANNER: &str = "Scratch pad";

/// A scratch note being jotted, and what to go back to.
pub(super) struct Capture {
    /// The scratch note.
    note: NodeId,
    /// The scratch file, in full.
    path: String,
    /// Its time stamp, as it was made: a note with nothing else is
    /// dropped on the way back.
    stamp: String,
    /// The canvas the scratch file is among the loaded ones, while it is
    /// not the active one; `None` when it was already active.
    canvas: Option<NodeId>,
    /// The canvas that was active (as [`App::switch_to`] names it once
    /// the scratch file is): [`ROOT`] for the file opened.
    was: NodeId,
    /// The scratch file was loaded for this note only, and is put away
    /// again after.
    loaded: bool,
    /// The map, if the note was jotted from it, with its selection.
    map: Option<MapState>,
    /// The note went in the scratch group: where the notes and groups
    /// were before, and whether the group was made for it, to put back
    /// if the note is dropped.
    group: Option<(Places, bool)>,
    focus: Focus,
    expanded: Option<Expanded>,
    vim: VimMode,
}

/// The map as it was: the view, the note selected, the canvas it is in
/// and whether it was typed into.
struct MapState {
    view: GraphView,
    note: Option<NodeId>,
    canvas: Option<NodeId>,
    typing: bool,
}

impl App {
    /// The file opened's settings and its path, in full.
    fn root_settings(&self) -> (Settings, String) {
        let (values, path) = if self.active.as_str().is_empty() {
            (&self.file.settings, self.full_path.clone())
        } else {
            match self.others.iter().find(|o| o.id.as_str() == ROOT) {
                Some(root) => (&root.canvas.settings, root.path.clone()),
                None => (&self.file.settings, self.full_path.clone()),
            }
        };
        (Settings::from_values(values, &self.defaults), path)
    }

    /// The scratch file the file opened names (its `scratch_file`
    /// setting, else the default), in full.
    pub(super) fn scratch_path(&self) -> String {
        let (settings, path) = self.root_settings();
        let dir = Path::new(&path).parent().unwrap_or_else(|| Path::new("."));
        full_path(&storage::scratch_path(&settings.scratch_file, dir))
    }

    /// Whether scratch notes go in the file opened's scratch group (its
    /// `scratch_group` setting) rather than the scratch file.
    pub(super) fn scratch_in_group(&self) -> bool {
        self.root_settings().0.scratch_group
    }

    /// Whether a scratch note is being jotted in the active file now: the
    /// main panel then has the scratch pad's bar.
    pub(super) fn jotting(&self) -> bool {
        self.scratch
            .as_ref()
            .is_some_and(|c| c.path == self.full_path)
    }

    /// The note or paragraph a scratch note links back to: the focused
    /// editor's, or the map's selected note. The whole note with the
    /// cursor on its title or in vim's normal mode; in insert mode (or
    /// without vim keys) the cursor's paragraph. A selection makes no
    /// difference.
    fn scratch_source(&self) -> Option<LinkEnd> {
        let inserting = !self.settings.vim || self.vim.mode() == VimMode::Insert;
        let on_map = self.map.is_some() || matches!(self.mode, Mode::Graph(_));
        let (file, page, typing) = match on_map {
            true => {
                let note = self.map_note.clone()?;
                let canvas = self.map_canvas.clone().unwrap_or_else(|| NodeId::from(""));
                (self.canvas_path(&canvas), note, self.map_typing)
            }
            false => (self.full_path.clone(), self.focused_page()?, true),
        };
        let text = self.page_in_any_file(&page)?;
        let cursor = text.cursor().line;
        let blank = text.buffer().line(cursor).trim().is_empty();
        let line = if typing && inserting && !blank && cursor >= text.body_start() {
            cursor
        } else {
            0
        };
        Some(LinkEnd {
            file,
            note: page,
            line,
        })
    }

    /// Jots a scratch note: the scratch file becomes the active one and a
    /// new note opens in the main panel under the scratch pad's bar,
    /// stamped with the time on its second line, the cursor on its title,
    /// linked to the note or paragraph that was focused (shown beside
    /// it). Esc goes back.
    pub(super) fn start_scratch(&mut self, now: Instant) {
        if self.scratch.is_some() {
            return self.set_status("Already jotting a scratch note: Esc goes back");
        }
        let source = self.scratch_source();
        let in_group = self.scratch_in_group();
        let path = match in_group {
            true => self.root_settings().1,
            false => self.scratch_path(),
        };
        // From the map (its key moves it aside, as menus do), the map is
        // kept to go back to.
        let view = match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Graph(view) => Some(view),
            other => {
                self.mode = other;
                self.map.take()
            }
        };
        let map = view.map(|view| MapState {
            view,
            note: self.map_note.take(),
            canvas: self.map_canvas.clone(),
            typing: std::mem::take(&mut self.map_typing),
        });
        let was = match self.active.as_str() {
            "" => NodeId::from(ROOT),
            _ => self.active.clone(),
        };
        let mut capture = Capture {
            note: NodeId::from(""),
            path: path.clone(),
            stamp: core::timestamp(crate::sys::now(), storage::utc_offset()),
            canvas: None,
            was,
            loaded: false,
            map,
            group: None,
            focus: self.focus.clone(),
            expanded: self.expanded.clone(),
            vim: self.vim.mode(),
        };
        if self.full_path != path {
            let canvas = match self.others.iter().find(|o| o.path == path) {
                Some(other) => other.id.clone(),
                None => {
                    self.others.push(load_scratch(&path, &self.defaults));
                    self.linked_watches
                        .push((NodeId::from(SCRATCH), storage::Watch::new(Path::new(&path))));
                    capture.loaded = true;
                    NodeId::from(SCRATCH)
                }
            };
            self.switch_to(&canvas, now);
            capture.canvas = Some(canvas);
        }
        let note = if in_group {
            let document = &mut self.file.document;
            let places = grid::places(document);
            let made = core::group(document).is_none();
            let near = source.as_ref().filter(|s| s.file == path).map(|s| &s.note);
            let note = core::add_to_group(document, "", vec![capture.stamp.clone()], near);
            capture.group = Some((places, made));
            note
        } else {
            core::add_note(&mut self.file, "", vec![capture.stamp.clone()])
        };
        if let Some(source) = source.as_ref().filter(|s| s.file == path && in_group) {
            // A note of the same file: an ordinary link.
            let para = source.line.checked_sub(1);
            let _ = notegraph_core::cli::link(
                &mut self.file.document,
                (&note, None),
                (&source.note, para),
                "",
                None,
            );
        } else if let Some(source) = source {
            let dir = Path::new(&path).parent().unwrap_or_else(|| Path::new("/"));
            let named = Path::new(&source.file).strip_prefix(dir).map_or_else(
                |_| source.file.clone(),
                |p| p.to_string_lossy().into_owned(),
            );
            core::link_source(&mut self.file, &path, &note, source, &named);
        }
        self.workspace.sync(&self.file.document);
        self.workspace.touch(&note);
        self.open_page(&note, now);
        if let Some(page) = self.file.document.page_mut(&note) {
            page.set_cursor(Cursor { line: 0, col: 0 });
        }
        self.focus = Focus::Pane(Pane::Primary);
        self.vim.insert();
        capture.note = note;
        self.scratch = Some(capture);
        self.changed(now);
    }

    /// Goes back from jotting a scratch note to where the scratch key
    /// was pressed. A note with nothing typed in it is dropped; the
    /// scratch file is saved, with the canvases no scratch note links to
    /// any more unlinked from it.
    pub(super) fn end_scratch(&mut self, now: Instant) {
        let Some(capture) = self.scratch.take() else {
            return;
        };
        if capture.path == self.full_path {
            let untouched = self
                .file
                .document
                .page(&capture.note)
                .is_none_or(|p| core::is_untouched(p, &capture.stamp));
            if untouched {
                core::discard_note(&mut self.file, &capture.note);
                if let Some((places, made)) = &capture.group {
                    // The group goes back as it was, or away if made for it.
                    let document = &mut self.file.document;
                    if *made {
                        if let Some(id) = core::group(document).map(|g| g.id.clone()) {
                            document.remove_group(&id);
                        }
                    }
                    grid::restore(document, places);
                }
                if self.file.document.pages().is_empty() {
                    self.file.document = Document::new();
                }
                self.workspace.sync(&self.file.document);
            }
            self.prune_scratch();
            let nothing = self.file.document.pages().iter().all(|p| p.is_empty());
            if untouched && nothing && !crate::sys::fs::exists(&self.path).unwrap_or(false) {
                // Nothing to keep, and no file yet: none is made.
                self.unsaved_since = None;
            } else {
                self.save();
            }
        }
        if capture.canvas.is_some() && capture.path == self.full_path {
            self.switch_to(&capture.was, now);
        }
        if capture.loaded {
            self.put_scratch_away();
        }
        self.collapse();
        if let Some(expanded) = capture.expanded {
            self.expanded = Some(expanded);
            self.sync_expanded();
        }
        self.focus = capture.focus;
        match capture.vim {
            VimMode::Insert => self.vim.insert(),
            _ => self.vim.reset(),
        }
        if let Some(map) = capture.map {
            self.map_note = map.note;
            self.map_canvas = map.canvas;
            self.map_typing = map.typing;
            self.enter_mode(Mode::Graph(map.view));
        }
        self.after_input(now);
    }

    /// Unlinks from the active file, when it is the scratch file, every
    /// canvas it linked for a scratch note that no scratch note links into
    /// any more. Done when the scratch file is opened or a note is dropped,
    /// never as it is saved: a canvas on the map stays while it is worked
    /// on (a note moved in from it no longer links into it).
    pub(super) fn prune_scratch(&mut self) {
        if self.full_path != self.scratch_path() {
            return;
        }
        let dir = self.dialog_dir();
        core::prune_canvases(&mut self.file, |file| full_path(&dir.join(file)));
    }

    /// Unloads the scratch file shown on the map or loaded for a note,
    /// once saved. Where it was arranged in the canvas overview is kept
    /// for when it is shown again.
    fn put_scratch_away(&mut self) {
        let id = NodeId::from(SCRATCH);
        if let Some(other) = self.others.iter_mut().find(|o| o.id == id) {
            let dir = Path::new(&other.path)
                .parent()
                .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
            core::prune_canvases(&mut other.canvas, |file| full_path(&dir.join(file)));
        }
        if !self.linked_dirty.contains(&id) {
            self.linked_dirty.push(id.clone());
        }
        self.save_linked(&[&id]);
        self.others.retain(|o| o.id != id);
        self.linked_watches.retain(|(w, _)| *w != id);
        self.linked_dirty.retain(|d| *d != id);
        self.linked_stale.retain(|s| *s != id);
    }

    /// Shows the scratch file on the map beside the open file's canvases,
    /// as a linked canvas the open file does not link, or hides it.
    pub(super) fn toggle_scratch_pad(&mut self, now: Instant) {
        if !self.scratch_shown && self.scratch_in_group() {
            return self.set_status("Scratch notes go in the Scratch group (scratch_group is on)");
        }
        self.switch_to_root(now);
        if self.scratch_shown {
            self.scratch_shown = false;
            self.put_scratch_away();
            self.set_status("Scratch pad hidden");
        } else {
            let path = self.scratch_path();
            if path == self.full_path || self.others.iter().any(|o| o.path == path) {
                self.set_status("The scratch pad is already on the map");
                return;
            }
            self.scratch_shown = true;
            self.load_scratch_shown();
            self.set_status("Scratch pad shown: drag its notes into any canvas");
        }
        if self.map.is_none() && !matches!(self.mode, Mode::Graph(_)) {
            let view = GraphView::new(&self.scene());
            self.enter_mode(Mode::Graph(view));
        }
        self.request_redraw();
    }

    /// Adds the scratch file to the loaded canvases while it is shown and
    /// is neither the file opened nor linked from it.
    pub(super) fn load_scratch_shown(&mut self) {
        if !self.scratch_shown || self.scratch_in_group() {
            return;
        }
        let path = self.scratch_path();
        let root = self
            .others
            .iter()
            .find(|o| o.id.as_str() == ROOT)
            .map_or(self.full_path.clone(), |o| o.path.clone());
        if path == root || self.others.iter().any(|o| o.path == path) {
            return;
        }
        self.others.push(load_scratch(&path, &self.defaults));
        self.linked_watches
            .push((NodeId::from(SCRATCH), storage::Watch::new(Path::new(&path))));
    }
}

/// Saves `canvas` to `path` as [`storage::save`] does, but without the
/// slot the scratch pad shown on the map was dragged to: the open file
/// keeps it while the app runs (so the scratch pad can be arranged in
/// the canvas overview), and it is never written, so showing the scratch
/// pad does not change the file.
pub(super) fn save_canvas(path: &Path, canvas: &mut CanvasFile) -> std::io::Result<()> {
    let at = canvas
        .canvas_layout
        .iter()
        .position(|s| s.canvas == SCRATCH);
    let slot = at.map(|at| canvas.canvas_layout.remove(at));
    let saved = storage::save(path, canvas);
    if let (Some(at), Some(slot)) = (at, slot) {
        canvas.canvas_layout.insert(at, slot);
    }
    saved
}

/// The scratch file at `path` as a loaded canvas; a missing file is an
/// empty one, made when first saved.
fn load_scratch(path: &str, defaults: &notegraph_core::settings::Values) -> LoadedCanvas {
    let canvas = storage::load(Path::new(path)).unwrap_or_default();
    LoadedCanvas {
        id: NodeId::from(SCRATCH),
        file: Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned()),
        path: path.to_owned(),
        wallpaper: Settings::from_values(&canvas.settings, defaults).wallpaper,
        canvas,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notegraph_core::multicanvas::CanvasSlot;

    #[test]
    fn the_scratch_pads_slot_is_kept_but_never_saved() {
        let dir = std::env::temp_dir().join(format!("notegraph-test-slot-{}", std::process::id()));
        let path = dir.join("work.canvas");
        let slot = |canvas: &str, col| CanvasSlot {
            canvas: canvas.into(),
            cell: notegraph_core::grid::Cell { col, row: 0 },
        };
        let mut canvas = CanvasFile::default();
        canvas.canvas_layout = vec![slot("", 0), slot(SCRATCH, 1), slot("a", 2)];
        save_canvas(&path, &mut canvas).unwrap();
        assert_eq!(
            canvas.canvas_layout[1],
            slot(SCRATCH, 1),
            "kept, in its place"
        );
        let saved = storage::load(&path).unwrap();
        assert_eq!(saved.canvas_layout, [slot("", 0), slot("a", 2)]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
