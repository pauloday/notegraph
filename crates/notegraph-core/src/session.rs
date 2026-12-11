//! What the app showed when it last closed, kept in the notes file
//! (top-level `notegraph.state`) so it opens the same way: after a
//! restart to switch renderers, and the next time the file is opened.
//!
//! Only what differs from a fresh start is written, so the object stays
//! small: `{"view": "map", "map": {...}}` and the like. Anything missing
//! or malformed reads as the fresh start's.
//!
//! A new view (a checklist, ...) plugs in one place:
//! a `View` variant with its name in `View::name` and `View::from_name`,
//! and its own state as a `Session` field read in [`Session::from_value`]
//! and written in [`Session::to_value`], each lenient so older files
//! without it still open. Editor-local state that is not a view of its
//! own, like the focus mode (`Session::focus`), plugs in the same way:
//! one field, read and written leniently.

use serde_json::{json, Map, Value};

use crate::buffer::Cursor;
use crate::id::NodeId;
use crate::settings::Scope;

/// Which screen was showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// The panels: the main note and its links.
    #[default]
    Editor,
    /// The canvas view.
    Map,
    /// The global checklist: every checkbox in every note.
    Checklist,
    /// The settings view, on the file's settings or the user's defaults.
    Settings(Scope),
}

impl View {
    /// The view's name in `notegraph.state`, or `None` for the editor,
    /// the fresh start, which is written as no `view` at all. A new view
    /// adds its name here.
    fn name(&self) -> Option<&'static str> {
        match self {
            View::Editor => None,
            View::Map => Some("map"),
            View::Checklist => Some("checklist"),
            View::Settings(Scope::File) => Some("settings"),
            View::Settings(Scope::Defaults) => Some("default_settings"),
        }
    }

    /// The view a saved name reads as. A name this build does not know —
    /// from a newer file, or a view removed — reads as the editor, so an
    /// old session still opens. A new view adds its name here.
    fn from_name(name: &str) -> Self {
        match name {
            "map" => View::Map,
            "checklist" => View::Checklist,
            "settings" => View::Settings(Scope::File),
            "default_settings" => View::Settings(Scope::Defaults),
            _ => View::Editor,
        }
    }
}

/// The editor's focus mode: the panels' chrome hidden and the text
/// column centred. Editor-local state, kept in the session so it comes
/// back, but not a `View` of its own (the editor stays the view).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FocusMode {
    /// The panels, as usual.
    #[default]
    Off,
    /// The note's frame filled with the note's own color and stroked in
    /// that color.
    Framed,
    /// The note's frame filled with the canvas wallpaper.
    Wallpaper,
}

impl FocusMode {
    /// The mode's name in `notegraph.state`, or `None` for `Off`, the
    /// fresh start, which is written as no `focus` at all.
    fn name(&self) -> Option<&'static str> {
        match self {
            FocusMode::Off => None,
            FocusMode::Framed => Some("framed"),
            FocusMode::Wallpaper => Some("wallpaper"),
        }
    }

    /// The mode a saved name reads as; one this build does not know
    /// reads as `Off`.
    fn from_name(name: &str) -> Self {
        match name {
            "framed" => FocusMode::Framed,
            "wallpaper" => FocusMode::Wallpaper,
            _ => FocusMode::Off,
        }
    }

    /// The next mode when the focus key is pressed: the cycle
    /// Off -> Framed -> Wallpaper -> Off.
    pub fn next(&self) -> Self {
        match self {
            FocusMode::Off => FocusMode::Framed,
            FocusMode::Framed => FocusMode::Wallpaper,
            FocusMode::Wallpaper => FocusMode::Off,
        }
    }
}

/// The right panel's expanded section: a link from paragraph `main_line`
/// of the main note to paragraph `line` of `page`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expanded {
    pub page: NodeId,
    pub main_line: usize,
    pub line: usize,
    pub pinned: bool,
}

/// A note pinned on the map's screen: it stays at `at`, its top left
/// corner as a fraction of the window's width and height, wherever the
/// map pans or zooms, until unpinned. Its place in the file is unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub note: NodeId,
    pub at: (f64, f64),
}

/// Where the canvas view was looking.
#[derive(Debug, Clone, PartialEq)]
pub struct MapView {
    /// The canvas point at the window's centre, in canvas units.
    pub centre: (f64, f64),
    pub zoom: f64,
    /// The note being typed into or selected.
    pub note: Option<NodeId>,
    /// How far scrolled notes are scrolled, in canvas units.
    pub scroll: Vec<(NodeId, f64)>,
}

/// The app's state worth coming back to. The open notes themselves, and
/// their order, are kept by `notegraph.open`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    pub view: View,
    /// The main note's cursor.
    pub cursor: Option<Cursor>,
    pub expanded: Option<Expanded>,
    /// The map, if it was open (shown, or behind a menu or picker).
    pub map: Option<MapView>,
    /// The settings view's cursor, while it shows.
    pub settings_cursor: Option<Cursor>,
    /// Notes pinned on the map's screen, kept while the map is closed.
    pub pins: Vec<Pin>,
    /// The editor's focus mode, while it is on.
    pub focus: FocusMode,
}

impl Session {
    /// Whether this is a fresh start's state, and so need not be saved.
    pub fn is_fresh(&self) -> bool {
        *self == Self::default()
    }

    /// Reads a session from its JSON object; what is missing or not
    /// understood takes the fresh start's value.
    pub fn from_value(value: &Value) -> Self {
        let get = |key: &str| value.get(key);
        let view = get("view")
            .and_then(Value::as_str)
            .map_or(View::Editor, View::from_name);
        let expanded = get("expanded").and_then(|e| {
            Some(Expanded {
                page: NodeId::from(e.get("page")?.as_str()?),
                main_line: e.get("main_line")?.as_u64()? as usize,
                line: e.get("line")?.as_u64()? as usize,
                pinned: e.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            })
        });
        let map = get("map").and_then(|m| {
            let number = |key: &str| m.get(key).and_then(Value::as_f64);
            let scroll = m
                .get("scroll")
                .and_then(Value::as_object)
                .map(|scroll| {
                    scroll
                        .iter()
                        .filter_map(|(id, by)| Some((NodeId::from(id.as_str()), by.as_f64()?)))
                        .collect()
                })
                .unwrap_or_default();
            Some(MapView {
                centre: (number("x")?, number("y")?),
                zoom: number("zoom").filter(|z| *z > 0.0)?,
                note: m.get("note").and_then(Value::as_str).map(NodeId::from),
                scroll,
            })
        });
        let pins = get("pins")
            .and_then(Value::as_array)
            .map(|pins| {
                pins.iter()
                    .filter_map(|p| {
                        let number = |key: &str| p.get(key).and_then(Value::as_f64);
                        Some(Pin {
                            note: NodeId::from(p.get("note")?.as_str()?),
                            at: (number("x")?, number("y")?),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            view,
            cursor: get("cursor").and_then(cursor_from),
            expanded,
            map,
            settings_cursor: get("settings_cursor").and_then(cursor_from),
            pins,
            focus: get("focus")
                .and_then(Value::as_str)
                .map_or(FocusMode::Off, FocusMode::from_name),
        }
    }

    /// The session as a JSON object, leaving out what a fresh start has.
    pub fn to_value(&self) -> Value {
        let mut out = Map::new();
        if let Some(view) = self.view.name() {
            out.insert("view".into(), view.into());
        }
        if let Some(cursor) = self.cursor.filter(|c| *c != Cursor::default()) {
            out.insert("cursor".into(), cursor_value(cursor));
        }
        if let Some(e) = &self.expanded {
            let mut expanded = json!({
                "page": e.page.as_str(),
                "main_line": e.main_line,
                "line": e.line,
            });
            if e.pinned {
                expanded["pinned"] = true.into();
            }
            out.insert("expanded".into(), expanded);
        }
        if let Some(m) = &self.map {
            let mut map = json!({ "x": m.centre.0, "y": m.centre.1, "zoom": m.zoom });
            if let Some(note) = &m.note {
                map["note"] = note.as_str().into();
            }
            let scroll: Map<String, Value> = m
                .scroll
                .iter()
                .filter(|(_, by)| *by > 0.0)
                .map(|(id, by)| (id.as_str().to_owned(), json!(by)))
                .collect();
            if !scroll.is_empty() {
                map["scroll"] = Value::Object(scroll);
            }
            out.insert("map".into(), map);
        }
        if let Some(cursor) = self.settings_cursor {
            out.insert("settings_cursor".into(), cursor_value(cursor));
        }
        if !self.pins.is_empty() {
            // To four places: a fraction of a pixel on any screen.
            let fraction = |v: f64| (v * 1e4).round() / 1e4;
            let pins: Vec<Value> = self
                .pins
                .iter()
                .map(|p| json!({ "note": p.note.as_str(), "x": fraction(p.at.0), "y": fraction(p.at.1) }))
                .collect();
            out.insert("pins".into(), Value::Array(pins));
        }
        if let Some(focus) = self.focus.name() {
            out.insert("focus".into(), focus.into());
        }
        Value::Object(out)
    }
}

fn cursor_value(cursor: Cursor) -> Value {
    json!([cursor.line, cursor.col])
}

fn cursor_from(value: &Value) -> Option<Cursor> {
    match value.as_array()?.as_slice() {
        [line, col] => Some(Cursor {
            line: line.as_u64()? as usize,
            col: col.as_u64()? as usize,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Session {
        Session {
            view: View::Map,
            cursor: Some(Cursor { line: 3, col: 7 }),
            expanded: Some(Expanded {
                page: NodeId::from("b"),
                main_line: 2,
                line: 1,
                pinned: true,
            }),
            map: Some(MapView {
                centre: (120.5, -40.0),
                zoom: 0.75,
                note: Some(NodeId::from("a")),
                scroll: vec![(NodeId::from("a"), 300.0)],
            }),
            settings_cursor: Some(Cursor { line: 9, col: 1 }),
            pins: vec![Pin {
                note: NodeId::from("a"),
                at: (0.25, 0.5),
            }],
            focus: FocusMode::Wallpaper,
        }
    }

    #[test]
    fn a_session_reads_back_as_it_was_written() {
        let session = full();
        assert_eq!(Session::from_value(&session.to_value()), session);
        for view in [View::Settings(Scope::File), View::Settings(Scope::Defaults)] {
            let session = Session { view, ..full() };
            assert_eq!(Session::from_value(&session.to_value()), session);
        }
    }

    #[test]
    fn every_view_round_trips_through_its_saved_name() {
        for (view, name) in [
            (View::Map, "map"),
            (View::Checklist, "checklist"),
            (View::Settings(Scope::File), "settings"),
            (View::Settings(Scope::Defaults), "default_settings"),
        ] {
            let session = Session {
                view,
                ..Session::default()
            };
            let value = session.to_value();
            assert_eq!(value["view"], json!(name));
            assert_eq!(Session::from_value(&value), session);
        }
        // The editor is the fresh start: no `view` written at all.
        let value = Session::default().to_value();
        assert!(value.get("view").is_none());
        assert_eq!(Session::from_value(&value), Session::default());
    }

    #[test]
    fn an_unknown_view_name_reads_as_the_editor_and_is_not_written_back() {
        // A view from a newer (or removed) build: the session still opens.
        for odd in [
            json!({"view": "focus", "focus": {"note": "a"}}),
            json!({"view": "board", "board": [1, 2]}),
        ] {
            let session = Session::from_value(&odd);
            assert_eq!(session.view, View::Editor, "{odd}");
        }
        // A known view without its state (or with a malformed one) reads
        // with the fresh start's state.
        for odd in [json!({"view": "map"}), json!({"view": "map", "map": null})] {
            let session = Session::from_value(&odd);
            assert_eq!(session.view, View::Map, "{odd}");
            assert_eq!(session.map, None);
        }
        assert_eq!(
            Session::from_value(&json!({"view": "map"})).to_value(),
            json!({"view": "map"})
        );
    }

    #[test]
    fn focus_mode_round_trips_and_older_files_read_as_off() {
        for (mode, name) in [
            (FocusMode::Framed, "framed"),
            (FocusMode::Wallpaper, "wallpaper"),
        ] {
            let session = Session {
                focus: mode,
                ..Session::default()
            };
            let value = session.to_value();
            assert_eq!(value["focus"], json!(name));
            assert_eq!(Session::from_value(&value), session);
        }
        // Off is the fresh start: no `focus` written at all.
        assert_eq!(Session::default().to_value(), json!({}));
        // Missing or unknown names read as Off, as do the names of the
        // modes this build replaced.
        for odd in [
            json!({}),
            json!({"focus": null}),
            json!({"focus": "wide"}),
            json!({"focus": "text_only"}),
            json!({"focus": "text_with_background"}),
        ] {
            assert_eq!(Session::from_value(&odd).focus, FocusMode::Off, "{odd}");
        }
        assert_eq!(
            Session::from_value(&json!({"focus": "framed"})).focus,
            FocusMode::Framed
        );
    }

    #[test]
    fn focus_mode_cycles_off_framed_wallpaper() {
        assert_eq!(FocusMode::Off.next(), FocusMode::Framed);
        assert_eq!(FocusMode::Framed.next(), FocusMode::Wallpaper);
        assert_eq!(FocusMode::Wallpaper.next(), FocusMode::Off);
    }

    #[test]
    fn a_fresh_start_writes_an_empty_object_and_reads_from_anything() {
        assert!(Session::default().is_fresh());
        assert_eq!(Session::default().to_value(), json!({}));
        for odd in [
            json!(null),
            json!([1, 2]),
            json!({"view": 3, "map": {"x": 1}}),
            json!({"pins": [{"note": "a", "x": 0.5}, 7]}),
        ] {
            assert_eq!(Session::from_value(&odd), Session::default(), "{odd}");
        }
    }

    #[test]
    fn only_what_differs_from_a_fresh_start_is_written() {
        let session = Session {
            view: View::Map,
            map: Some(MapView {
                centre: (0.0, 0.0),
                zoom: 1.0,
                note: None,
                scroll: vec![(NodeId::from("a"), 0.0)],
            }),
            ..Session::default()
        };
        let value = session.to_value();
        assert_eq!(
            value,
            json!({"view": "map", "map": {"x": 0.0, "y": 0.0, "zoom": 1.0}})
        );
    }
}
