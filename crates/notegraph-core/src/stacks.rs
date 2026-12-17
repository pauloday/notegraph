//! The editor's side panel as two stacks of sections: the **recent**
//! stack (the notes edited most recently besides the main one) above the
//! **linked** stack (the notes linked to the current paragraph or the
//! main note). Each stack can be shown or hidden, and lays its sections
//! out as an even split or as one main section with the rest smaller;
//! while both show, one of them can have the bigger share of the panel.
//! Together these make the panel's viewing modes: linked notes only,
//! recent notes only, or both.
//!
//! The state is editor-local and kept in the session (see
//! [`crate::session::Session::stacks`]); the arithmetic that shares the
//! panel's height between the two stacks is here so it can be tested
//! without a window.

use serde_json::{json, Map, Value};

/// One of the side panel's two stacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stack {
    /// The notes edited most recently, besides the main one.
    Recent,
    /// The notes linked to the main note's current paragraph, or to the
    /// main note as a whole.
    Linked,
}

impl Stack {
    /// Both stacks, in the order the panel shows them, top to bottom.
    pub const ALL: [Stack; 2] = [Stack::Recent, Stack::Linked];

    /// The stack's name in its header and in `notegraph.state`.
    pub fn name(&self) -> &'static str {
        match self {
            Stack::Recent => "recent",
            Stack::Linked => "linked",
        }
    }

    /// The other stack.
    pub fn other(&self) -> Stack {
        match self {
            Stack::Recent => Stack::Linked,
            Stack::Linked => Stack::Recent,
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "recent" => Some(Stack::Recent),
            "linked" => Some(Stack::Linked),
            _ => None,
        }
    }
}

/// How a stack shares its height among the sections it shows in full.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Split {
    /// The first section is the main one, taking all the others leave
    /// it; the others share a third. In the recent stack the first is
    /// always the most recently edited note.
    #[default]
    Main,
    /// Every section as tall as its note, as the space allows.
    Even,
}

impl Split {
    fn name(&self) -> &'static str {
        match self {
            Split::Main => "main",
            Split::Even => "even",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "main" => Some(Split::Main),
            "even" => Some(Split::Even),
            _ => None,
        }
    }

    /// The other split.
    pub fn other(&self) -> Split {
        match self {
            Split::Main => Split::Even,
            Split::Even => Split::Main,
        }
    }
}

/// One stack's state: whether its sections show, and how they share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackState {
    /// Shown: its sections are in the panel. Hidden, only its header is.
    pub open: bool,
    pub split: Split,
}

impl Default for StackState {
    fn default() -> Self {
        Self {
            open: true,
            split: Split::Main,
        }
    }
}

/// The side panel's viewing mode: both stacks' states, and which (if
/// either) has the bigger share of the panel while both show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stacks {
    pub recent: StackState,
    pub linked: StackState,
    /// The stack with the main share of the panel (two thirds) while
    /// both show; `None` shares it evenly.
    pub focus: Option<Stack>,
}

impl Default for Stacks {
    /// Both stacks shown, each with a main section, and the recent stack
    /// focused: the most recently edited note is the biggest section in
    /// the panel.
    fn default() -> Self {
        Self {
            recent: StackState::default(),
            linked: StackState::default(),
            focus: Some(Stack::Recent),
        }
    }
}

/// The share of the panel the focused stack takes while both show.
pub const FOCUS_SHARE: f32 = 2.0 / 3.0;

impl Stacks {
    /// `stack`'s state.
    pub fn get(&self, stack: Stack) -> StackState {
        match stack {
            Stack::Recent => self.recent,
            Stack::Linked => self.linked,
        }
    }

    fn get_mut(&mut self, stack: Stack) -> &mut StackState {
        match stack {
            Stack::Recent => &mut self.recent,
            Stack::Linked => &mut self.linked,
        }
    }

    /// Whether `stack`'s sections show.
    pub fn is_open(&self, stack: Stack) -> bool {
        self.get(stack).open
    }

    /// Shows `stack` if it is hidden, or hides it.
    pub fn toggle_open(&mut self, stack: Stack) {
        let state = self.get_mut(stack);
        state.open = !state.open;
    }

    /// Switches `stack` between a main section and an even split.
    pub fn toggle_split(&mut self, stack: Stack) {
        let state = self.get_mut(stack);
        state.split = state.split.other();
    }

    /// Gives `stack` the main share of the panel, or, if it has it,
    /// shares the panel evenly.
    pub fn toggle_focus(&mut self, stack: Stack) {
        self.focus = if self.focus == Some(stack) {
            None
        } else {
            Some(stack)
        };
    }

    /// The next viewing mode: both stacks, then linked notes only, then
    /// recent notes only, and back to both. Splits and focus are kept.
    pub fn next_view(&mut self) {
        let (recent, linked) = match (self.recent.open, self.linked.open) {
            (true, true) => (false, true),
            (false, true) => (true, false),
            _ => (true, true),
        };
        self.recent.open = recent;
        self.linked.open = linked;
    }

    /// What the current viewing mode shows, for a status line.
    pub fn view_name(&self) -> &'static str {
        match (self.recent.open, self.linked.open) {
            (true, true) => "Side panel: recent and linked notes",
            (false, true) => "Side panel: linked notes",
            (true, false) => "Side panel: recent notes",
            (false, false) => "Side panel: both stacks hidden",
        }
    }

    /// Shares `space` between the two stacks (recent first), each
    /// wanting `(least, natural)` and `None` while it shows nothing. A
    /// stack gets at least its least (the panel scrolls instead); while
    /// both show, the focused one is offered [`FOCUS_SHARE`] of the space
    /// (half without focus) and what either does not need goes to the
    /// other.
    pub fn share(&self, wants: [Option<(f32, f32)>; 2], space: f32) -> [f32; 2] {
        match wants {
            [None, None] => [0.0, 0.0],
            [Some((least, _)), None] => [space.max(least), 0.0],
            [None, Some((least, _))] => [0.0, space.max(least)],
            [Some(recent), Some(linked)] => {
                let offer = match self.focus {
                    Some(Stack::Recent) => FOCUS_SHARE,
                    Some(Stack::Linked) => 1.0 - FOCUS_SHARE,
                    None => 0.5,
                } * space;
                // Each takes its offer, bounded by what it can use; the
                // other has what is left, bounded the same way, and any
                // remainder goes back to the first.
                let fit = |(least, natural): (f32, f32), room: f32| room.min(natural).max(least);
                let mut r = fit(recent, offer);
                let l = fit(linked, space - r);
                r = fit(recent, space - l).max(r.min(recent.1));
                [r, l]
            }
        }
    }

    /// The state as a JSON object for `notegraph.state`.
    pub fn to_value(&self) -> Value {
        let stack = |s: StackState| json!({ "open": s.open, "split": s.split.name() });
        let mut out = Map::new();
        out.insert("recent".into(), stack(self.recent));
        out.insert("linked".into(), stack(self.linked));
        out.insert(
            "focus".into(),
            self.focus.map_or(Value::Null, |s| s.name().into()),
        );
        Value::Object(out)
    }

    /// Reads the state from its JSON object; what is missing or not
    /// understood keeps the default.
    pub fn from_value(value: &Value) -> Self {
        let defaults = Self::default();
        let stack = |key: &str, default: StackState| {
            let Some(v) = value.get(key) else {
                return default;
            };
            StackState {
                open: v
                    .get("open")
                    .and_then(Value::as_bool)
                    .unwrap_or(default.open),
                split: v
                    .get("split")
                    .and_then(Value::as_str)
                    .and_then(Split::from_name)
                    .unwrap_or(default.split),
            }
        };
        let focus = match value.get("focus") {
            Some(Value::Null) => None,
            Some(Value::String(name)) => Stack::from_name(name).or(defaults.focus),
            _ => defaults.focus,
        };
        Self {
            recent: stack("recent", defaults.recent),
            linked: stack("linked", defaults.linked),
            focus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_default_both_stacks_show_with_the_recent_one_focused() {
        let stacks = Stacks::default();
        assert!(stacks.is_open(Stack::Recent) && stacks.is_open(Stack::Linked));
        assert_eq!(stacks.focus, Some(Stack::Recent));
        assert_eq!(stacks.recent.split, Split::Main);
        assert_eq!(stacks.linked.split, Split::Main);
    }

    #[test]
    fn viewing_modes_cycle_both_linked_recent() {
        let mut stacks = Stacks::default();
        stacks.next_view();
        assert!(!stacks.is_open(Stack::Recent) && stacks.is_open(Stack::Linked));
        stacks.next_view();
        assert!(stacks.is_open(Stack::Recent) && !stacks.is_open(Stack::Linked));
        stacks.next_view();
        assert!(stacks.is_open(Stack::Recent) && stacks.is_open(Stack::Linked));
        // From both hidden, the next mode shows both.
        stacks.toggle_open(Stack::Recent);
        stacks.toggle_open(Stack::Linked);
        stacks.next_view();
        assert!(stacks.is_open(Stack::Recent) && stacks.is_open(Stack::Linked));
    }

    #[test]
    fn toggles_flip_split_focus_and_visibility() {
        let mut stacks = Stacks::default();
        stacks.toggle_split(Stack::Linked);
        assert_eq!(stacks.linked.split, Split::Even);
        stacks.toggle_focus(Stack::Linked);
        assert_eq!(stacks.focus, Some(Stack::Linked));
        stacks.toggle_focus(Stack::Linked);
        assert_eq!(stacks.focus, None);
        stacks.toggle_open(Stack::Recent);
        assert!(!stacks.is_open(Stack::Recent));
    }

    #[test]
    fn a_lone_stack_takes_the_whole_space() {
        let stacks = Stacks::default();
        assert_eq!(
            stacks.share([None, Some((10.0, 50.0))], 300.0),
            [0.0, 300.0]
        );
        assert_eq!(
            stacks.share([Some((10.0, 50.0)), None], 300.0),
            [300.0, 0.0]
        );
        // Never less than its least: the panel scrolls instead.
        assert_eq!(
            stacks.share([Some((400.0, 500.0)), None], 300.0),
            [400.0, 0.0]
        );
    }

    #[test]
    fn the_focused_stack_gets_two_thirds_and_even_halves() {
        let mut stacks = Stacks::default();
        let big = Some((10.0, 1000.0));
        assert_eq!(stacks.share([big, big], 300.0), [200.0, 100.0]);
        stacks.focus = Some(Stack::Linked);
        assert_eq!(stacks.share([big, big], 300.0), [100.0, 200.0]);
        stacks.focus = None;
        assert_eq!(stacks.share([big, big], 300.0), [150.0, 150.0]);
    }

    #[test]
    fn space_a_stack_does_not_need_goes_to_the_other() {
        let stacks = Stacks::default();
        // The focused recent stack needs only 50: linked gets the rest.
        let shares = stacks.share([Some((10.0, 50.0)), Some((10.0, 1000.0))], 300.0);
        assert_eq!(shares, [50.0, 250.0]);
        // The linked stack needs only 40: recent gets the rest.
        let shares = stacks.share([Some((10.0, 1000.0)), Some((10.0, 40.0))], 300.0);
        assert_eq!(shares, [260.0, 40.0]);
    }

    #[test]
    fn the_state_round_trips_and_reads_leniently() {
        let mut stacks = Stacks::default();
        stacks.toggle_open(Stack::Recent);
        stacks.toggle_split(Stack::Linked);
        stacks.focus = None;
        assert_eq!(Stacks::from_value(&stacks.to_value()), stacks);
        assert_eq!(Stacks::from_value(&json!({})), Stacks::default());
        let odd = json!({"recent": {"open": "yes", "split": "sideways"}, "focus": "left"});
        assert_eq!(Stacks::from_value(&odd), Stacks::default());
    }
}
