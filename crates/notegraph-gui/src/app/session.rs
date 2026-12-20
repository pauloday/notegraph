//! Keeping what the app shows in the notes file (`notegraph.state`), so
//! it opens the same way after a restart to switch renderers and the
//! next time the file is opened.

use notegraph_core::session::{self, Session, View};

use super::{App, Mode};
use crate::graph::GraphView;
use crate::view::Expanded;

impl App {
    /// The pins whose notes still exist, in any canvas loaded: pins are
    /// the map's, whichever file a note is in.
    pub(super) fn live_pins(&self) -> Vec<session::Pin> {
        let documents = || {
            std::iter::once(&self.file.document)
                .chain(self.others.iter().map(|o| &o.canvas.document))
        };
        let pins = self
            .pins
            .iter()
            .filter(|p| documents().any(|d| d.page(&p.note).is_some()));
        pins.cloned().collect()
    }

    /// What the app shows now, to keep in the notes file.
    pub(super) fn session(&self) -> Session {
        let map = match &self.mode {
            Mode::Graph(view) => Some(view),
            _ => self.map.as_ref(),
        };
        let view = match &self.mode {
            Mode::Settings(editor) => View::Settings(editor.scope),
            // A menu, picker or the checklist over the map closes back
            // to it.
            Mode::Checklist(_) if map.is_none() => View::Checklist,
            _ if map.is_some() => View::Map,
            _ => View::Editor,
        };
        let primary = self.workspace.primary();
        let page = primary.and_then(|id| self.file.document.page(id));
        Session {
            view,
            cursor: page.map(|page| page.cursor()),
            expanded: self.expanded.as_ref().map(|e| session::Expanded {
                page: e.page.clone(),
                main_line: e.main_line,
                line: e.line,
            }),
            map: map.map(|view| view.session(&self.scene(), self.map_note.clone())),
            settings_cursor: match &self.mode {
                Mode::Settings(editor) => Some(editor.cursor()),
                _ => None,
            },
            pins: self.live_pins(),
            focus: self.focus_mode,
            side_tab: self.side_tab,
            side_pins: self
                .side_pins
                .iter()
                .filter(|id| self.file.document.page(id).is_some())
                .cloned()
                .collect(),
        }
    }

    /// Shows what `session` kept, as far as the notes still allow: a note
    /// or link that is gone is left out.
    pub(super) fn restore(&mut self, session: &Session) {
        self.pins = session.pins.clone();
        self.pins = self.live_pins();
        self.focus_mode = session.focus;
        self.side_tab = session.side_tab;
        self.side_pins = session.side_pins.clone();
        self.side_pins
            .retain(|id| self.file.document.page(id).is_some());
        let primary = self.workspace.primary().cloned();
        if let (Some(cursor), Some(primary)) = (session.cursor, &primary) {
            if let Some(page) = self.file.document.page_mut(primary) {
                page.set_cursor(cursor);
            }
        }
        if let (Some(e), Some(primary)) = (&session.expanded, &primary) {
            let link = self
                .file
                .document
                .connections(primary, e.main_line)
                .into_iter()
                .find(|c| c.page == e.page && c.line == e.line)
                .map(|c| c.link);
            if link.is_some() {
                self.expanded = Some(Expanded {
                    page: e.page.clone(),
                    link,
                    main_line: e.main_line,
                    line: e.line,
                });
                self.sync_expanded();
            }
        }
        let map = session.map.as_ref().map(|saved| {
            self.map_note = saved
                .note
                .clone()
                .filter(|id| self.file.document.page(id).is_some());
            let view = GraphView::restored(&self.scene(), saved);
            self.map_typing = !view.reflowed();
            view
        });
        match (session.view, map) {
            (View::Checklist, map) => {
                self.open_checklist(web_time::Instant::now());
                // Closing the checklist goes back to the map, if it was
                // open.
                self.map = map;
            }
            (View::Settings(scope), map) => {
                let mut editor = self.settings_editor(scope);
                if let Some(cursor) = session.settings_cursor {
                    editor.place_cursor(cursor);
                }
                self.enter_mode(Mode::Settings(Box::new(editor)));
                // Closing the settings goes back to the map, if it was open.
                self.map = map;
            }
            (_, Some(view)) => self.enter_mode(Mode::Graph(view)),
            (_, None) => {}
        }
    }
}
