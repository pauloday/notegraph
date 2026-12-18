//! Linked canvases in the app: linking and unlinking canvas files, and
//! moving notes, groups and whole canvases on the map, between files too.

use std::path::{Path, PathBuf};
use std::time::Instant;

use notegraph_core::grid;
use notegraph_core::multicanvas::{self, CanvasSlot, MoveError, Moving};
use notegraph_core::settings::Values;
use notegraph_core::{Canvas as CanvasFile, Document, NodeId, Page, Settings, Workspace};

use super::map_undo::MapUndo;
use super::{App, Mode, Target, UserEvent};
use crate::dialog;
use crate::graph::{Dragged, GraphView, LoadedCanvas, Stage};
use crate::logfiles;
use crate::overlay::{Confirm, ConfirmButton, PickItem, Picker};
use crate::storage;
use crate::view::{LinkRef, Shown};

/// The id the file opened goes by among the loaded canvases while another
/// is the active one.
pub(super) const ROOT: &str = "\u{1f}root";

/// Between a linked canvas's id and a note's in the map index's values.
pub(super) const LINKED: char = '\u{1f}';

impl App {
    /// The page `id` in the open file or in any linked canvas.
    pub(super) fn page_in_any_file(&self, id: &NodeId) -> Option<&Page> {
        self.file
            .document
            .page(id)
            .or_else(|| self.others.iter().find_map(|o| o.canvas.document.page(id)))
    }

    /// Drops the group being dragged in the group or canvas overview into
    /// the cell under it: the group and the notes seated in it move
    /// there, into another canvas's file if the cell is in its part of
    /// the map.
    pub(super) fn drop_group(&mut self, now: Instant) {
        let (Mode::Graph(view), Some(id), Some(offset)) =
            (&self.mode, self.map_group.clone(), self.moving_offset())
        else {
            return;
        };
        let view = view.clone();
        let from = self.map_canvas.take().unwrap_or_else(|| NodeId::from(""));
        let target = view.drop_target(&self.scene(), &from, Dragged::Group(&id), offset);
        self.drag = None;
        self.map_group = None;
        let Some((to, cell)) = target else {
            return self.request_redraw();
        };
        self.drop_into(view, (&from, &to), Moving::Group(&id), cell, now);
    }

    /// Shows the desktop's save dialog, for where to put a new canvas
    /// file to link to this one, on a background thread.
    pub(super) fn choose_add_canvas(&mut self) {
        if self.dialog_open {
            self.set_status("A file dialog is already open");
            return;
        }
        self.dialog_open = true;
        let dir = self.dialog_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = dialog::choose_new_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::AddCanvasPath(chosen));
        });
    }

    /// Shows the desktop's open dialog, for an existing canvas file to
    /// link to this one, on a background thread.
    pub(super) fn choose_link_canvas(&mut self) {
        if self.dialog_open {
            self.set_status("A file dialog is already open");
            return;
        }
        self.dialog_open = true;
        let dir = self.dialog_dir();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let chosen = dialog::choose_canvas_file(&dir);
            let _ = proxy.send_event(UserEvent::LinkCanvasPath(chosen));
        });
    }

    /// Makes a fresh canvas file at `path` unless one is there already,
    /// links it to this file, and zooms out to the canvas overview.
    pub(super) fn add_canvas_link(&mut self, path: PathBuf, now: Instant) {
        // Canvases are linked to the file opened.
        self.switch_to_root(now);
        if let Err(err) = storage::create(&path) {
            self.set_status(format!("Could not create {}: {err}", path.display()));
            return;
        }
        let dir = self.dialog_dir();
        let file = path
            .strip_prefix(&dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        self.file
            .canvases
            .push(notegraph_core::multicanvas::CanvasLink {
                id: NodeId::generate(),
                file,
                scratch: false,
            });
        self.changed(now);
        self.load_others();
        if let Mode::Graph(view) = &mut self.mode {
            view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
        } else if let Some(view) = self.map.clone() {
            let mut view = view;
            view.zoom = crate::graph::CANVAS_OVERVIEW_ZOOM * 0.8;
            self.enter_mode(Mode::Graph(view));
        }
        self.request_redraw();
    }

    /// Links the existing canvas file at `path` to this file. It is not
    /// copied or opened here.
    pub(super) fn link_canvas(&mut self, path: PathBuf, now: Instant) {
        self.switch_to_root(now);
        let dir = self.dialog_dir();
        let file = path
            .strip_prefix(&dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        if self.file.canvases.iter().any(|link| link.file == file) {
            self.set_status(format!("{} is already linked", path.display()));
            return;
        }
        self.file
            .canvases
            .push(notegraph_core::multicanvas::CanvasLink {
                id: NodeId::generate(),
                file,
                scratch: false,
            });
        self.changed(now);
        self.load_others();
        self.request_redraw();
    }

    /// Removes the linked canvas the menu was opened on, then opens that
    /// file in another window.
    pub(super) fn unlink_canvas(&mut self, now: Instant) {
        let Some(id) = self.menu_canvas.clone() else {
            return;
        };
        let id = self.root_name(&id);
        self.switch_to_root(now);
        let Some(at) = self.file.canvases.iter().position(|link| link.id == id) else {
            return;
        };
        let link = self.file.canvases.remove(at);
        self.file
            .canvas_layout
            .retain(|s| s.canvas != link.id.as_str());
        self.menu_canvas = None;
        self.changed(now);
        self.load_others();
        self.save();
        let path = self.dialog_dir().join(&link.file);
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(&path).spawn();
        } else {
            self.open_file(path);
        }
    }

    /// Opens the linked canvas the menu was opened on in another window,
    /// leaving it linked here. Edits made here are saved first, so the
    /// new window starts from them.
    pub(super) fn open_canvas_in_window(&mut self) {
        let Some(id) = self.menu_canvas.take() else {
            return;
        };
        let path = if self.active == id {
            self.path.clone()
        } else {
            match self.others.iter().find(|o| o.id == id) {
                Some(other) => PathBuf::from(&other.path),
                None => return,
            }
        };
        self.save();
        let spawned = std::env::current_exe()
            .and_then(|exe| std::process::Command::new(exe).arg(&path).spawn());
        if let Err(err) = spawned {
            self.set_status(format!("Could not open {}: {err}", path.display()));
        }
    }

    /// Puts a note or group dragged on the map from canvas `from` into
    /// cell `cell` of canvas `to` (each `""` for the open file): moved
    /// on its grid when they are the same canvas, else moved between
    /// the two files (see [`multicanvas::move_between`]), which are both
    /// saved.
    pub(super) fn drop_into(
        &mut self,
        mut view: GraphView,
        (from, to): (&NodeId, &NodeId),
        what: Moving,
        cell: grid::Cell,
        now: Instant,
    ) {
        // Named as the file opened has them, which becomes the active one
        // if it is not.
        let (from, to) = (self.root_name(from), self.root_name(to));
        let (from, to) = (&from, &to);
        // A linked file may have changed since it was read: start from
        // what is on disk, so saving it loses nothing.
        if !from.as_str().is_empty() || !to.as_str().is_empty() {
            self.load_others();
            if let Mode::Graph(shown) = &self.mode {
                view = shown.clone();
            }
        }
        if from == to {
            let path = self.canvas_path(from);
            let document = match self.others.iter_mut().find(|c| c.id == *from) {
                Some(other) => &mut other.canvas.document,
                None => &mut self.file.document,
            };
            let before = grid::places(document);
            let shift = match what {
                // A drag moves the whole selection when the note is in it.
                Moving::Note(page) => view.move_with_selection(document, page, cell),
                Moving::Group(group) => grid::move_group(document, group, cell),
            };
            let Some(shift) = shift else {
                return self.request_redraw();
            };
            self.record_undo(MapUndo::Places(vec![(path, before)]));
            if from.as_str().is_empty() {
                view.follow_shift(&self.scene(), shift);
                self.enter_mode(Mode::Graph(view));
                return self.changed(now);
            }
            self.save_linked(&[from]);
            return self.request_redraw();
        }
        let moved = match self.move_files(from, to, what, cell, true) {
            Ok(moved) => moved,
            Err(err) => {
                self.set_status(err.to_string());
                return self.request_redraw();
            }
        };
        // Nothing in the open file jumps when its grid shifts.
        let scene = self.scene();
        if from.as_str().is_empty() {
            view.follow_shift(&scene, moved.src_shift);
        } else if to.as_str().is_empty() {
            view.follow_shift(&scene, moved.dst_shift);
        }
        self.enter_mode(Mode::Graph(view));
        let name = match to.as_str() {
            "" => self.file_name.clone(),
            _ => self
                .others
                .iter()
                .find(|c| c.id == *to)
                .map_or_else(String::new, |c| c.file.clone()),
        };
        let what = match what {
            Moving::Note(_) => "the note",
            Moving::Group(_) => "the group",
        };
        self.set_status(format!("Moved {what} to {name}"));
        self.changed(now);
        self.save();
    }

    /// Starts resizing the note the map's menu was opened on: the pointer
    /// then previews a size as an inverted rectangle from the note's top
    /// left corner, and a click sets it (see [`Self::resize_preview`] and
    /// [`Self::apply_resize`]). Only notes in the open file are resized.
    pub(super) fn start_resize(&mut self, page: Option<NodeId>) {
        let Some(page) = page else {
            return;
        };
        if self.file.document.page(&page).is_none() {
            self.set_status("Only notes in the open file can be resized");
            return;
        }
        self.resizing = Some(super::Resizing { page });
        if let Some(view) = self.map.take() {
            self.enter_mode(Mode::Graph(view));
        }
        self.set_cursor_icon(winit::window::CursorIcon::Crosshair);
        self.request_redraw();
    }

    /// The size the pointer previews for the resize `r`, in canvas
    /// units, snapped to the resize snap grid (see
    /// [`crate::graph::GraphView::resize_preview`]).
    pub(super) fn resize_preview(&self, r: &super::Resizing) -> Option<(i64, i64)> {
        let view = match &self.mode {
            Mode::Graph(view) => view,
            _ => self.map.as_ref()?,
        };
        let scene = self.scene();
        let (x, y) = self.pointer_xy();
        view.resize_preview(&scene, &r.page, x, y)
    }

    /// Sets the note being resized to the pointer's preview size, saving
    /// the file at once; the change can be undone like a move. The size
    /// goes straight into the note's JSON Canvas `width`/`height`, flagged
    /// `notegraphDimensions`.
    pub(super) fn apply_resize(&mut self, now: Instant) {
        let Some(r) = self.resizing.take() else {
            return;
        };
        let Some(size) = self.resize_preview(&r) else {
            return self.request_redraw();
        };
        let before = grid::places(&self.file.document);
        let Some(page) = self.file.document.page_mut(&r.page) else {
            return self.request_redraw();
        };
        page.set_dimensions(Some(size));
        self.record_undo(MapUndo::Places(vec![(self.full_path.clone(), before)]));
        self.changed(now);
    }

    /// Starts resizing the group the map's menu was opened in: the
    /// pointer then previews its box from its top left cell to the cell
    /// under the pointer, and a click sets it (see
    /// [`Self::group_resize_preview`] and [`Self::apply_group_resize`]).
    pub(super) fn start_group_resize(&mut self, group: Option<NodeId>) {
        let Some(group) = group else {
            return;
        };
        if self.file.document.group(&group).is_none() {
            return;
        }
        self.resizing = None;
        self.group_resizing = Some(group);
        if let Some(view) = self.map.take() {
            self.enter_mode(Mode::Graph(view));
        }
        self.set_cursor_icon(winit::window::CursorIcon::Crosshair);
        self.request_redraw();
    }

    /// The bottom right cell the pointer previews for resizing `group`
    /// (see [`crate::graph::GraphView::group_resize_preview`]).
    pub(super) fn group_resize_preview(&self, group: &NodeId) -> Option<grid::Cell> {
        let view = match &self.mode {
            Mode::Graph(view) => view,
            _ => self.map.as_ref()?,
        };
        let (x, y) = self.pointer_xy();
        view.group_resize_preview(&self.scene(), group, x, y)
    }

    /// Sets the box of the group being resized to the pointer's preview,
    /// saving the file at once: the notes in its new box are its notes.
    /// The change can be undone like a move.
    pub(super) fn apply_group_resize(&mut self, now: Instant) {
        let Some(group) = self.group_resizing.take() else {
            return;
        };
        let Some(to) = self.group_resize_preview(&group) else {
            return self.request_redraw();
        };
        let before = grid::places(&self.file.document);
        if !grid::resize_group(&mut self.file.document, &group, to) {
            return self.request_redraw();
        }
        self.record_undo(MapUndo::Places(vec![(self.full_path.clone(), before)]));
        self.changed(now);
    }

    /// Gives note `page`, resized by hand, its regular size again:
    /// drops its own `width`/`height`, so the Width:/Height: settings
    /// size it like the rest. Saved at once; undone like a move.
    pub(super) fn reset_size(&mut self, page: Option<NodeId>, now: Instant) {
        let before = grid::places(&self.file.document);
        let Some(note) = page.and_then(|id| self.file.document.page_mut(&id)) else {
            return;
        };
        if note.dimensions().is_none() {
            return;
        }
        note.set_dimensions(None);
        self.record_undo(MapUndo::Places(vec![(self.full_path.clone(), before)]));
        self.changed(now);
    }

    /// Moves a note or a group from canvas `from` into cell `cell` of
    /// canvas `to` (each named as when the file opened is the active one,
    /// which it must be), as [`multicanvas::move_between`] does: log and
    /// file notes' paths named anew, a third canvas linked to a moved note
    /// following it, and the files changed saved. With `record`, the move
    /// can be undone.
    pub(super) fn move_files(
        &mut self,
        from: &NodeId,
        to: &NodeId,
        what: Moving,
        cell: grid::Cell,
        record: bool,
    ) -> Result<multicanvas::Moved, MoveError> {
        let (src_path, dst_path) = (self.canvas_path(from), self.canvas_path(to));
        let moved = {
            let (src, dst) = self.two_canvases(from, to);
            let (Some(src), Some(dst)) = (src, dst) else {
                return Err(MoveError::Missing);
            };
            let before = [
                (src_path.clone(), grid::places(&src.document)),
                (dst_path.clone(), grid::places(&dst.document)),
            ];
            let moved = multicanvas::move_between(src, &src_path, dst, &dst_path, what, cell);
            if let (Ok(moved), true) = (&moved, record) {
                self.record_undo(MapUndo::Moved {
                    notes: moved.notes.clone(),
                    group: match what {
                        Moving::Group(group) => Some(group.clone()),
                        Moving::Note(_) => None,
                    },
                    from: src_path.clone(),
                    to: dst_path.clone(),
                    before: before.to_vec(),
                });
            }
            moved
        };
        let moved = moved?;
        // Log and file notes name their files from their new folder.
        let rewrite = |input: &str| match input.trim().starts_with("./") {
            true => {
                let file = logfiles::resolve(input, Path::new(&src_path));
                logfiles::relative(&file, Path::new(&dst_path))
            }
            false => input.to_owned(),
        };
        let target = match self.others.iter_mut().find(|c| c.id == *to) {
            Some(other) => &mut other.canvas,
            None => &mut self.file,
        };
        multicanvas::rewrite_inputs(target, &moved.notes, rewrite);
        // Any other canvas linked to a moved note follows it.
        let mut followed = Vec::new();
        for other in &mut self.others {
            if other.id != *from
                && other.id != *to
                && multicanvas::retarget(
                    &mut other.canvas.link_edges,
                    &moved.notes,
                    &src_path,
                    &dst_path,
                )
            {
                followed.push(other.id.clone());
            }
        }
        let here = from.as_str().is_empty() || to.as_str().is_empty();
        if !here {
            multicanvas::retarget(
                &mut self.file.link_edges,
                &moved.notes,
                &src_path,
                &dst_path,
            );
        }
        if self.file.document.pages().is_empty() {
            self.file.document = Document::new();
        }
        self.workspace.sync(&self.file.document);
        self.settle();
        let mut saved: Vec<&NodeId> = vec![from, to];
        saved.extend(followed.iter());
        self.save_linked(&saved);
        Ok(moved)
    }

    /// Mutable access to two different canvases, the open file's (`""`)
    /// or linked ones, in the order asked.
    pub(super) fn two_canvases(
        &mut self,
        a: &NodeId,
        b: &NodeId,
    ) -> (Option<&mut CanvasFile>, Option<&mut CanvasFile>) {
        let mut own = Some(&mut self.file);
        let mut first = None;
        let mut second = None;
        if a.as_str().is_empty() {
            first = own.take();
        } else if b.as_str().is_empty() {
            second = own.take();
        }
        for other in &mut self.others {
            if other.id == *a && first.is_none() {
                first = Some(&mut other.canvas);
            } else if other.id == *b && second.is_none() {
                second = Some(&mut other.canvas);
            }
        }
        (first, second)
    }

    /// The full path of canvas `id`'s file (`""`: the open file), which
    /// names it in inter-canvas links.
    pub(super) fn canvas_path(&self, id: &NodeId) -> String {
        match self.others.iter().find(|c| c.id == *id) {
            Some(other) => other.path.clone(),
            None => full_path(&self.path),
        }
    }

    /// Writes the linked canvases `ids` to their files; the open file
    /// (`""`) is saved as usual.
    pub(super) fn save_linked(&mut self, ids: &[&NodeId]) {
        let mut failed = None;
        // One changed on disk since it was edited here waits for an answer.
        let stale: Vec<NodeId> = ids
            .iter()
            .filter(|id| self.linked_stale.contains(id))
            .map(|id| (*id).clone())
            .collect();
        for id in &stale {
            self.prompt_stale(id);
        }
        let ids: Vec<&NodeId> = ids
            .iter()
            .copied()
            .filter(|id| !stale.contains(id))
            .collect();
        // The scratch pad unlinks the canvases it no longer links into.
        let scratch = NodeId::from(super::scratch::SCRATCH);
        if ids.contains(&&scratch) {
            if let Some(other) = self.others.iter_mut().find(|o| o.id == scratch) {
                let dir = Path::new(&other.path)
                    .parent()
                    .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
                notegraph_core::scratch::prune_canvases(&mut other.canvas, |file| {
                    full_path(&dir.join(file))
                });
            }
        }
        for other in self.others.iter_mut().filter(|o| ids.contains(&&o.id)) {
            match super::scratch::save_canvas(Path::new(&other.path), &mut other.canvas) {
                Ok(()) => {
                    self.linked_dirty.retain(|id| *id != other.id);
                    let watch = self
                        .linked_watches
                        .iter_mut()
                        .find(|(id, _)| *id == other.id);
                    if let Some((_, watch)) = watch {
                        watch.note_current();
                    }
                }
                Err(err) => {
                    let message = format!("Could not save {}: {err}", other.file);
                    eprintln!("notegraph: {message}");
                    failed = Some(message);
                }
            }
        }
        if let Some(message) = failed {
            self.set_status(message);
        }
    }

    /// Saves the linked canvases whose notes were edited on the map.
    pub(super) fn save_edited_linked(&mut self) {
        let ids = self.linked_dirty.clone();
        self.save_linked(&ids.iter().collect::<Vec<_>>());
    }

    /// Reads every canvas linked to the open file again, after saving
    /// the edits made to any of them, and watches their files.
    pub(super) fn load_others(&mut self) {
        // The canvases linked are the file opened's.
        self.switch_to_root(Instant::now());
        self.save_edited_linked();
        let old = std::mem::take(&mut self.others);
        self.others = load_linked_canvases(&self.path, &self.file, &self.defaults);
        // Live log and file notes go on as they were.
        for other in &mut self.others {
            if let Some(was) = old.iter().find(|o| o.path == other.path) {
                keep_live_logs(&was.canvas, &mut other.canvas);
            }
        }
        self.linked_watches = self
            .others
            .iter()
            .map(|o| (o.id.clone(), storage::Watch::new(Path::new(&o.path))))
            .collect();
        // The scratch pad stays on the map while shown.
        self.load_scratch_shown();
        self.sync_log_files();
    }

    /// Reads again each linked canvas another program changed on disk
    /// since it was read or saved here, unless its notes were edited here
    /// since: then it says so, and the next save keeps these edits.
    pub(super) fn poll_linked_changes(&mut self) {
        let changed: Vec<NodeId> = self
            .linked_watches
            .iter_mut()
            .filter_map(|(id, watch)| watch.poll().then(|| id.clone()))
            .collect();
        for id in changed {
            let Some(at) = self.others.iter().position(|o| o.id == id) else {
                continue;
            };
            if self.linked_dirty.contains(&id) {
                // Edited here too: ask, over the canvas, without stopping
                // anything; it is not saved until answered.
                if !self.linked_stale.contains(&id) {
                    self.linked_stale.push(id.clone());
                }
                self.prompt_stale(&id);
                continue;
            }
            if let Ok(mut canvas) = storage::load(Path::new(&self.others[at].path)) {
                let wallpaper = Settings::from_values(&canvas.settings, &self.defaults).wallpaper;
                let other = &mut self.others[at];
                keep_live_logs(&other.canvas, &mut canvas);
                other.canvas = canvas;
                other.wallpaper = wallpaper;
                self.request_redraw();
            }
        }
    }

    /// The document of the canvas the note selected on the map is in.
    pub(super) fn map_document(&self) -> &Document {
        let linked = self.map_canvas.as_ref();
        match linked.and_then(|c| self.others.iter().find(|o| o.id == *c)) {
            Some(other) => &other.canvas.document,
            None => &self.file.document,
        }
    }

    /// [`Self::map_document`], to change.
    pub(super) fn map_document_mut(&mut self) -> &mut Document {
        let linked = self.map_canvas.clone();
        match linked.and_then(|c| self.others.iter_mut().find(|o| o.id == c)) {
            Some(other) => &mut other.canvas.document,
            None => &mut self.file.document,
        }
    }

    /// After note `id`, selected on the map, was edited: the open file's
    /// note counts as edited; a linked canvas's is saved with the open
    /// file.
    pub(super) fn map_note_edited(&mut self, id: &NodeId, now: Instant) {
        match self.map_canvas.clone() {
            Some(canvas) if !self.linked_dirty.contains(&canvas) => self.linked_dirty.push(canvas),
            Some(_) => {}
            None => self.workspace.touch(id),
        }
        self.changed(now);
    }

    /// A press in an overview, on this file's note `clicked` or elsewhere:
    /// dragging a note moves it, this file's or a linked canvas's; in the
    /// canvas overview a group is dragged by its block or any note in it,
    /// and a canvas by the rest of its part of the map.
    pub(super) fn overview_press(
        &mut self,
        view: &GraphView,
        clicked: Option<NodeId>,
        (x, y): (f32, f32),
        now: Instant,
    ) {
        let here = NodeId::from("");
        let (note, group, canvas) = {
            let scene = self.scene();
            let note = match clicked {
                Some(id) => Some((here.clone(), id)),
                None => view.neighbour_note_at(&scene, x, y),
            };
            let in_canvases = view.stage() == Stage::CanvasOverview;
            let document = |canvas: &NodeId| match self.others.iter().find(|c| c.id == *canvas) {
                Some(other) => &other.canvas.document,
                None => &self.file.document,
            };
            let group = match &note {
                Some((canvas, id)) => {
                    grid::group_of(document(canvas), id).map(|g| (canvas.clone(), g))
                }
                None => view
                    .group_at(&scene, x, y)
                    .map(|g| (here.clone(), g))
                    .or_else(|| view.neighbour_group_at(&scene, x, y)),
            }
            .filter(|_| in_canvases);
            let canvas = in_canvases.then(|| view.canvas_at(&scene, x, y));
            (note, group, canvas)
        };
        let linked = |canvas: NodeId| (!canvas.as_str().is_empty()).then_some(canvas);
        if let Some((canvas, group)) = group {
            self.map_canvas = linked(canvas);
            self.map_group = Some(group);
            self.drag = Some(Target::MoveGroup(x, y));
        } else if let Some((canvas, id)) = note {
            if canvas == here && self.workspace.primary() != Some(&id) {
                self.open_page(&id, now);
            }
            self.map_canvas = linked(canvas);
            self.map_note = Some(id);
            self.map_typing = false;
            self.drag = Some(Target::MoveNote(x, y));
        } else if let Some(canvas) = canvas {
            // Canvases are arranged as the file opened has them.
            let canvas = self.root_name(&canvas);
            self.switch_to_root(now);
            let ids: Vec<&str> = self.others.iter().map(|c| c.id.as_str()).collect();
            let slots = multicanvas::slots(&self.file.canvas_layout, &ids);
            self.canvas_drag = Some((canvas, slots));
            self.drag = Some(Target::MoveCanvas);
        }
    }

    /// Shows where the canvas being dragged would go, judged against
    /// where every canvas was when the drag began.
    pub(super) fn drag_canvas(&mut self) {
        let (Some((moving, start)), Mode::Graph(view)) = (self.canvas_drag.clone(), &self.mode)
        else {
            return;
        };
        let view = view.clone();
        let (x, y) = self.pointer_xy();
        self.canvas_preview = Some(start.clone());
        let target = view.canvas_drop(&self.scene(), &moving, x, y);
        let mut slots = start;
        if let Some((target, drop)) = target {
            multicanvas::place(&mut slots, moving.as_str(), target.as_str(), drop);
        }
        self.canvas_preview = Some(slots);
        self.request_redraw();
    }

    /// Leaves the canvas dragged where it is shown: the file keeps every
    /// canvas's slot from now on.
    pub(super) fn drop_canvas(&mut self, now: Instant) {
        self.drag = None;
        let start = self.canvas_drag.take().map(|(_, slots)| slots);
        match self.canvas_preview.take() {
            Some(slots) if Some(&slots) != start.as_ref() => {
                if let Some(start) = start {
                    self.record_undo(MapUndo::Layout(start));
                }
                // The scratch pad's slot is kept while the app runs but
                // never saved (see `scratch::save_canvas`).
                self.file.canvas_layout = slots;
                self.changed(now);
            }
            _ => self.request_redraw(),
        }
    }

    /// The map's index: this file's notes, as the editor's index lists
    /// them, then each linked canvas's, named with its file; choosing one
    /// centres it on the map.
    pub(super) fn map_index_picker(&self) -> Picker {
        let hint = "type a title to find a note on the map";
        let mut items = self.note_items(None);
        items.extend(self.linked_note_items());
        Picker::new(hint, items, false, "No matching notes")
    }

    /// Every linked canvas's notes as pick-list items, each named with its
    /// file, their values its canvas's id and its own, [`LINKED`] between.
    pub(super) fn linked_note_items(&self) -> Vec<PickItem> {
        let mut items = Vec::new();
        for other in &self.others {
            for page in other.canvas.document.pages() {
                let title = other.canvas.document.list_label(page);
                items.push(PickItem {
                    label: format!("{title} ({})", other.file),
                    value: format!("{}{LINKED}{}", other.id.as_str(), page.id().as_str()),
                    group: "",
                });
            }
        }
        items
    }

    /// Links paragraph `from` (a note and its line) of the active file to
    /// the whole of a linked canvas's note, named as the pick-lists name
    /// it: an inter-canvas link, kept only in the active file's
    /// `link_edges`, the file that made it.
    pub(super) fn link_across(&mut self, (page, line): (NodeId, usize), value: &str, now: Instant) {
        let Some((canvas, note)) = value.split_once(LINKED) else {
            return;
        };
        let (canvas, note) = (NodeId::from(canvas), NodeId::from(note));
        let Some(other) = self.others.iter().find(|o| o.id == canvas) else {
            return;
        };
        let edge = multicanvas::LinkEdge {
            id: format!("x{}", NodeId::generate().as_str()),
            from: multicanvas::LinkEnd {
                file: self.full_path.clone(),
                note: page,
                line,
            },
            to: multicanvas::LinkEnd {
                file: other.path.clone(),
                note,
                line: 0,
            },
            label: String::new(),
        };
        self.file.link_edges.push(edge);
        self.set_status("Linked to a note of another file: the map shows it");
        self.changed(now);
    }

    /// The inter-canvas edge `id`, in the open file's or a linked
    /// canvas's `link_edges`.
    pub(super) fn edge(&self, id: &str) -> Option<&multicanvas::LinkEdge> {
        self.file
            .link_edges
            .iter()
            .chain(self.others.iter().flat_map(|c| c.canvas.link_edges.iter()))
            .find(|e| e.id == id)
    }

    /// The text of `link`'s label: a document link's or an inter-canvas
    /// edge's.
    pub(super) fn label_text(&self, link: &LinkRef) -> String {
        match link {
            LinkRef::Doc(id) => self
                .file
                .document
                .link(*id)
                .map_or(String::new(), |l| l.label.clone()),
            LinkRef::Edge(id) => self.edge(id).map_or(String::new(), |e| e.label.clone()),
        }
    }

    /// Sets the label of inter-canvas edge `id` in every file that keeps
    /// it, so the two stay in step.
    pub(super) fn set_edge_label(&mut self, id: &str, label: &str, now: Instant) {
        let mut touched = false;
        for (edges, canvas) in std::iter::once((&mut self.file.link_edges, None)).chain(
            self.others
                .iter_mut()
                .map(|c| (&mut c.canvas.link_edges, Some(c.id.clone()))),
        ) {
            for edge in edges.iter_mut().filter(|e| e.id == id) {
                edge.label = label.to_owned();
                touched = true;
            }
            if touched {
                if let Some(canvas) = canvas {
                    if !self.linked_dirty.contains(&canvas) {
                        self.linked_dirty.push(canvas);
                    }
                }
            }
        }
        if touched {
            self.changed(now);
        }
    }

    /// Removes inter-canvas edge `id` from every file that keeps it.
    pub(super) fn remove_edge(&mut self, id: &str, now: Instant) {
        self.file.link_edges.retain(|e| e.id != id);
        for other in &mut self.others {
            let had = other.canvas.link_edges.iter().any(|e| e.id == id);
            other.canvas.link_edges.retain(|e| e.id != id);
            if had && !self.linked_dirty.contains(&other.id) {
                self.linked_dirty.push(other.id.clone());
            }
        }
        self.changed(now);
    }

    /// Opens `shown`'s note in the editor, exactly like any other note:
    /// one of this file opens in the main panel; a linked canvas's makes
    /// its file the active one first and opens there (see
    /// [`Self::open_remote`]).
    pub(super) fn open_shown(&mut self, shown: &Shown, now: Instant) {
        if self.file.document.page(&shown.page).is_some() {
            self.open_page(&shown.page, now);
        } else {
            self.open_remote(shown, now);
        }
    }

    /// Opens `shown`'s note of a linked canvas in the editor: that file
    /// becomes the active one, and the note opens as any other.
    pub(super) fn open_remote(&mut self, shown: &Shown, now: Instant) {
        let Some(LinkRef::Edge(id)) = &shown.link else {
            return;
        };
        let Some(edge) = self.edge(id).cloned() else {
            return;
        };
        let Some(end) = [&edge.from, &edge.to]
            .into_iter()
            .find(|e| e.note == shown.page)
        else {
            return;
        };
        let Some(canvas) = self
            .others
            .iter()
            .find(|c| c.path == end.file)
            .map(|c| c.id.clone())
        else {
            return;
        };
        self.switch_to(&canvas, now);
        self.open_page(&shown.page, now);
    }

    /// Centres a linked canvas's note on the map, as the map's index
    /// names it: the canvas's id and the note's, [`LINKED`] between.
    pub(super) fn centre_linked_note(&mut self, value: &str) {
        let Some((canvas, page)) = value.split_once(LINKED) else {
            return;
        };
        let (canvas, page) = (NodeId::from(canvas), NodeId::from(page));
        let scene = self.scene();
        if let Some(mut view) = self.map.clone() {
            view.centre_on_in(&scene, Some(&canvas), &page);
            self.map = Some(view);
        }
    }

    /// Every canvas's slot as the file opened has them, its own id `""`.
    fn root_slots(&self) -> Vec<CanvasSlot> {
        match &self.layout_view {
            None => {
                let ids: Vec<&str> = self.others.iter().map(|c| c.id.as_str()).collect();
                multicanvas::slots(&self.file.canvas_layout, &ids)
            }
            // Named as the active canvas sees them: back to the opened file's names.
            Some(view) => renamed(view, &[(ROOT, ""), ("", self.active.as_str())]),
        }
    }

    /// Makes canvas `id` (a linked canvas's id, or [`ROOT`] for the file
    /// opened) the active one, the one the editor, the menus and every
    /// other command work on, as the open file always was. The others
    /// stay loaded; the map keeps laid out as the file opened has it, and
    /// still on screen. Each file keeps its own recent lists and is saved
    /// to its own path.
    pub(super) fn switch_to(&mut self, id: &NodeId, now: Instant) {
        let Some(at) = self.others.iter().position(|o| o.id == *id) else {
            return;
        };
        // Where its notes are on screen, to keep them there.
        let content = {
            let scene = self.scene();
            let view = match &self.mode {
                Mode::Graph(view) => Some(view),
                _ => self.map.as_ref(),
            };
            view.and_then(|view| {
                let map = view.canvas_map(&scene);
                map.canvases.iter().find(|c| c.id == *id).map(|c| c.content)
            })
        };
        let root = self.root_slots();
        // The active file joins the others...
        self.file.open = self.workspace.order().to_vec();
        self.file.edited = self.workspace.edited().to_vec();
        let was = match self.active.as_str() {
            "" => NodeId::from(ROOT),
            _ => self.active.clone(),
        };
        let wallpaper = self.settings.wallpaper;
        let stashed = LoadedCanvas {
            id: was.clone(),
            file: std::mem::take(&mut self.file_name),
            path: std::mem::take(&mut self.full_path),
            wallpaper,
            canvas: std::mem::take(&mut self.file),
        };
        if self.unsaved_since.take().is_some() && !self.linked_dirty.contains(&was) {
            self.linked_dirty.push(was.clone());
        }
        // An unanswered change on disk goes with the file: as a linked
        // canvas, it is not saved until answered.
        if std::mem::take(&mut self.file_conflict) && !self.linked_stale.contains(&was) {
            self.linked_stale.push(was.clone());
        }
        let target = self.others.remove(at);
        let watch = match self
            .linked_watches
            .iter()
            .position(|(w, _)| *w == target.id)
        {
            Some(at) => self.linked_watches.remove(at).1,
            None => storage::Watch::new(Path::new(&target.path)),
        };
        let old_watch = std::mem::replace(&mut self.watch, watch);
        self.linked_watches.push((was.clone(), old_watch));
        self.others.push(stashed);
        // ...and the one asked for takes its place.
        if let Some(dirty) = self.linked_dirty.iter().position(|d| *d == target.id) {
            self.linked_dirty.remove(dirty);
            self.unsaved_since = Some(now);
        }
        if let Some(stale) = self.linked_stale.iter().position(|s| *s == target.id) {
            self.linked_stale.remove(stale);
            self.file_conflict = true;
        }
        let opened = target.id.as_str() == ROOT;
        self.active = if opened {
            NodeId::from("")
        } else {
            target.id.clone()
        };
        self.path = PathBuf::from(&target.path);
        self.full_path = target.path;
        self.file_name = target.file;
        self.file = target.canvas;
        self.workspace = Workspace::new(&self.file.document, &self.file.open, &self.file.edited);
        self.apply_settings(Settings::from_values(&self.file.settings, &self.defaults));
        let active = self.active.as_str();
        self.layout_view = (!opened).then(|| renamed(&root, &[("", ROOT), (active, "")]));
        // What was selected keeps its canvas, by its new name.
        self.map_canvas = match self.map_canvas.take() {
            None => Some(was),
            Some(c) if c == target.id => None,
            other => other,
        };
        self.collapse();
        self.label = None;
        self.group_label = None;
        if let Some(content) = content {
            match &mut self.mode {
                Mode::Graph(view) => view.origin = content,
                _ => {
                    if let Some(view) = &mut self.map {
                        view.origin = content;
                    }
                }
            }
        }
        self.request_redraw();
    }

    /// Makes the file opened the active one again, if it is not.
    pub(super) fn switch_to_root(&mut self, now: Instant) {
        if !self.active.as_str().is_empty() {
            self.switch_to(&NodeId::from(ROOT), now);
        }
    }

    /// Canvas `id` as named while the file opened is the active one: the
    /// active canvas (`""`) by its link id, the file opened ([`ROOT`]) as
    /// `""`.
    pub(super) fn root_name(&self, id: &NodeId) -> NodeId {
        match id.as_str() {
            "" => self.active.clone(),
            ROOT => NodeId::from(""),
            _ => id.clone(),
        }
    }

    /// The page `id` in whichever loaded canvas has it, and that canvas
    /// (`None`: the active one).
    pub(super) fn page_anywhere_mut(&mut self, id: &NodeId) -> Option<(Option<NodeId>, &mut Page)> {
        if self.file.document.page(id).is_some() {
            return self.file.document.page_mut(id).map(|p| (None, p));
        }
        let other = self
            .others
            .iter_mut()
            .find(|o| o.canvas.document.page(id).is_some())?;
        let canvas = other.id.clone();
        other
            .canvas
            .document
            .page_mut(id)
            .map(|p| (Some(canvas), p))
    }

    /// Asks again about every linked canvas changed on disk since edited
    /// here whose question was put off.
    pub(super) fn prompt_all_stale(&mut self) {
        for id in self.linked_stale.clone() {
            self.prompt_stale(&id);
        }
    }

    /// Asks, over linked canvas `id` on the map, whether to read it again
    /// from disk or keep the edits made here, unless it already asks.
    fn prompt_stale(&mut self, id: &NodeId) {
        if self.linked_prompts.iter().any(|(p, _)| p == id) {
            return;
        }
        let Some(other) = self.others.iter().find(|o| o.id == *id) else {
            return;
        };
        let lines = vec![
            format!("{} changed on disk.", other.file),
            "Read it again, or keep your edits?".to_owned(),
        ];
        let dialog = Confirm::with_middle(lines, "Reload", Some("Keep mine"));
        self.linked_prompts.push((id.clone(), dialog));
        self.request_redraw();
    }

    /// A click on a button of a prompt over a linked canvas: Reload reads
    /// it again, dropping the edits made here; Keep mine saves them over
    /// the file; Cancel puts the question off until the next save or
    /// focus. Whether the click was on one.
    pub(super) fn stale_prompt_click(&mut self, x: f32, y: f32) -> bool {
        let hit = self
            .linked_prompts
            .iter()
            .find_map(|(id, dialog)| dialog.button_at(x, y).map(|b| (id.clone(), b)));
        let Some((id, button)) = hit else {
            return false;
        };
        self.linked_prompts.retain(|(p, _)| *p != id);
        match button {
            ConfirmButton::Confirm => {
                self.linked_stale.retain(|s| *s != id);
                self.linked_dirty.retain(|d| *d != id);
                if let Some(other) = self.others.iter_mut().find(|o| o.id == id) {
                    if let Ok(mut canvas) = storage::load(Path::new(&other.path)) {
                        keep_live_logs(&other.canvas, &mut canvas);
                        other.canvas = canvas;
                    }
                }
            }
            ConfirmButton::Middle => {
                self.linked_stale.retain(|s| *s != id);
                self.save_linked(&[&id]);
            }
            ConfirmButton::Cancel => {}
        }
        self.request_redraw();
        true
    }

    /// Draws the prompts over the linked canvases they ask about, each in
    /// the middle of the canvas's notes, kept in the window.
    pub(super) fn draw_stale_prompts(
        prompts: &mut [(NodeId, Confirm)],
        view: &GraphView,
        scene: &crate::view::Scene,
        canvas: &mut crate::canvas::Canvas,
        fonts: &mut crate::view::Fonts,
    ) {
        if prompts.is_empty() {
            return;
        }
        let map = view.canvas_map(scene);
        for (id, dialog) in prompts.iter_mut() {
            let Some(shown) = map.canvases.iter().find(|c| c.id == *id) else {
                continue;
            };
            let core = shown.core;
            dialog.centre = Some((core.x + core.w / 2.0, core.y + core.h / 2.0));
            let size = (scene.width, scene.height);
            dialog.draw(canvas, fonts, scene.metrics, scene.theme, size);
        }
    }
}

/// Loads the canvas files `file` links, their paths relative to `path`'s
/// directory, each with its background (`defaults` where it has none of
/// its own). A file that fails to load stands in empty.
pub(super) fn load_linked_canvases(
    path: &Path,
    file: &notegraph_core::jsoncanvas::Canvas,
    defaults: &Values,
) -> Vec<crate::graph::LoadedCanvas> {
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    file.canvases
        .iter()
        .map(|link| {
            let at = dir.join(&link.file);
            let canvas = storage::load(&at)
                .unwrap_or_else(|_| notegraph_core::jsoncanvas::Canvas::default());
            crate::graph::LoadedCanvas {
                id: link.id.clone(),
                file: link.file.clone(),
                path: full_path(&at),
                wallpaper: Settings::from_values(&canvas.settings, defaults).wallpaper,
                canvas,
            }
        })
        .collect()
}

/// `path` in full, symbolic links resolved where it exists, as
/// inter-canvas links name canvas files.
pub(super) fn full_path(path: &Path) -> String {
    let full = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path));
    full.unwrap_or_else(|_| path.to_owned())
        .to_string_lossy()
        .into_owned()
}

/// Where every canvas sits in the grid of canvases, as the map shows it:
/// the file's `layout`, or, while a canvas is dragged (`drag`), the
/// `preview` of where the drop would leave them.
pub(super) fn shown_slots<'a>(
    drag: &Option<Target>,
    preview: &'a Option<Vec<CanvasSlot>>,
    layout: &'a [CanvasSlot],
) -> &'a [CanvasSlot] {
    match (drag, preview) {
        (Some(Target::MoveCanvas), Some(preview)) => preview,
        _ => layout,
    }
}

/// Gives the notes of `new`, `old` read again from its file, the state of
/// their live log and file sessions, which the file does not keep.
fn keep_live_logs(old: &CanvasFile, new: &mut CanvasFile) {
    let ids: Vec<NodeId> = new
        .document
        .pages()
        .iter()
        .filter(|p| p.log().is_some())
        .map(|p| p.id().clone())
        .collect();
    for id in ids {
        if let (Some(was), Some(page)) = (old.document.page(&id), new.document.page_mut(&id)) {
            page.keep_live_log(was);
        }
    }
}

/// `slots` with each canvas named as `names` says (the first pair whose
/// first name is its), the others as they were.
fn renamed(slots: &[CanvasSlot], names: &[(&str, &str)]) -> Vec<CanvasSlot> {
    slots
        .iter()
        .map(|slot| {
            let canvas = names
                .iter()
                .find(|(from, _)| *from == slot.canvas)
                .map_or_else(|| slot.canvas.clone(), |(_, to)| (*to).to_owned());
            CanvasSlot {
                canvas,
                ..slot.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(canvas: &str, col: i64) -> CanvasSlot {
        CanvasSlot {
            canvas: canvas.into(),
            cell: grid::Cell { col, row: 0 },
        }
    }

    #[test]
    fn slots_renamed_for_the_active_canvas_name_back_the_same() {
        let opened = vec![slot("", 0), slot("b", 1), slot("c", 2)];
        // "b" active: it is "" now, and the file opened is ROOT.
        let seen = renamed(&opened, &[("", ROOT), ("b", "")]);
        assert_eq!(seen, vec![slot(ROOT, 0), slot("", 1), slot("c", 2)]);
        assert_eq!(renamed(&seen, &[(ROOT, ""), ("", "b")]), opened);
    }
}
