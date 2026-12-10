//! Undoing moves on the map. Each zoom past full size keeps its own chain
//! of what was moved there: the overview its notes, the group overview
//! what was moved in it, the canvas overview its groups and canvases.
//! An entry names each canvas it changed by its file's full path, so it
//! goes back to the right file whichever is active. Text is never undone
//! here: each note keeps its own undo, at full size and in the editor.

use std::time::Instant;

use notegraph_core::grid::{self, Places};
use notegraph_core::multicanvas::{CanvasSlot, Moving};
use notegraph_core::NodeId;

use super::{App, Mode};
use crate::graph::Stage;

/// The most moves each zoom's chain keeps.
const MAX_UNDO: usize = 100;

/// One move on the map, to undo.
#[derive(Debug, Clone)]
pub(super) enum MapUndo {
    /// Notes or groups moved within a canvas: where everything in each
    /// canvas (by its file's full path) sat before.
    Places(Vec<(String, Places)>),
    /// Canvases rearranged: every canvas's slot before, as the file
    /// opened has them.
    Layout(Vec<CanvasSlot>),
    /// A note or a group moved from one file to another: moved back, and
    /// where everything in both sat before.
    Moved {
        notes: Vec<NodeId>,
        group: Option<NodeId>,
        from: String,
        to: String,
        before: Vec<(String, Places)>,
    },
}

/// The undo chain of map zoom `stage`; none at full size.
fn chain(stage: Stage) -> Option<usize> {
    match stage {
        Stage::Full => None,
        Stage::Overview => Some(0),
        Stage::GroupOverview => Some(1),
        Stage::CanvasOverview => Some(2),
    }
}

impl App {
    /// The map's zoom stage, if it is showing.
    fn map_stage(&self) -> Option<Stage> {
        match &self.mode {
            Mode::Graph(view) => Some(view.stage()),
            _ => self.map.as_ref().map(|view| view.stage()),
        }
    }

    /// Keeps `entry` to undo, in the chain of the zoom it was made at.
    pub(super) fn record_undo(&mut self, entry: MapUndo) {
        let Some(at) = self.map_stage().and_then(chain) else {
            return;
        };
        let chain = &mut self.map_undo[at];
        chain.push(entry);
        if chain.len() > MAX_UNDO {
            chain.remove(0);
        }
    }

    /// Undoes the last move made at the map's zoom, if any.
    pub(super) fn undo_map_move(&mut self, now: Instant) {
        let Some(at) = self.map_stage().and_then(chain) else {
            return;
        };
        let Some(entry) = self.map_undo[at].pop() else {
            self.set_status("Nothing to undo at this zoom");
            return;
        };
        match entry {
            MapUndo::Places(list) => {
                for (path, places) in &list {
                    self.restore_places(path, places, now);
                }
            }
            MapUndo::Layout(slots) => {
                self.switch_to_root(now);
                self.file.canvas_layout = slots;
                self.changed(now);
            }
            MapUndo::Moved {
                notes,
                group,
                from,
                to,
                before,
            } => {
                self.switch_to_root(now);
                let (Some(src), Some(dst)) = (self.canvas_named(&from), self.canvas_named(&to))
                else {
                    self.set_status("That file is no longer linked");
                    return;
                };
                let places = before.iter().find(|(p, _)| *p == from).map(|(_, p)| p);
                let (what, cell) = match (&group, notes.first()) {
                    (Some(g), _) => (Moving::Group(g), places.and_then(|p| p.group_from(g))),
                    (None, Some(note)) => {
                        (Moving::Note(note), places.and_then(|p| p.cell_of(note)))
                    }
                    (None, None) => return,
                };
                let cell = cell.unwrap_or(grid::Cell { col: 0, row: 0 });
                if let Err(err) = self.move_files(&dst, &src, what, cell, false) {
                    self.set_status(err.to_string());
                    return;
                }
                for (path, places) in &before {
                    self.restore_places(path, places, now);
                }
            }
        }
        self.set_status("Undid the last move");
        self.request_redraw();
    }

    /// The canvas whose file is `path`, named as when the file opened is
    /// the active one.
    fn canvas_named(&self, path: &str) -> Option<NodeId> {
        if self.full_path == path {
            return Some(self.root_name(&NodeId::from("")));
        }
        let other = self.others.iter().find(|o| o.path == path)?;
        Some(self.root_name(&other.id))
    }

    /// Puts the notes and groups of the canvas whose file is `path` back
    /// where `places` has them.
    fn restore_places(&mut self, path: &str, places: &Places, now: Instant) {
        if self.full_path == path {
            grid::restore(&mut self.file.document, places);
            return self.changed(now);
        }
        let Some(other) = self.others.iter_mut().find(|o| o.path == path) else {
            return;
        };
        grid::restore(&mut other.canvas.document, places);
        let id = other.id.clone();
        if !self.linked_dirty.contains(&id) {
            self.linked_dirty.push(id);
        }
        self.changed(now);
    }
}
