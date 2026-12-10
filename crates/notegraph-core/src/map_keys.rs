//! Vim-style keys for getting about the map: keys in, map actions out.
//!
//! [`MapKeys`] holds what is half typed (a count, a `g`, `z` or `d`
//! waiting for its second key, a search) and whether a note is being
//! moved (`m`), and turns each key into [`MapAction`]s for the frontend
//! to carry out on its map. It knows nothing of notes or the screen.
//!
//! Keys: `h j k l` select the nearest note that way, `H J K L` pan,
//! `w b` the next and previous note in grid order, `] [` the next and
//! previous note linked to the selected one, `gg G` the first and last,
//! `zz` centres, `+ -` zoom, `zo` switches between the overview and full
//! size, `/` and `?` find a note by title as it is typed, `n N` again,
//! `gd` opens the note in the editor, Enter edits it in normal mode, `i`
//! and `a` in insert mode, `o` makes a new note, `m` then `h j k l` moves
//! the note until Enter or Esc, `gp` pins it, `dd` deletes it, `:` opens
//! the command palette and Esc steps back. Counts repeat (`3l`).

use crate::vim::{Key, Pattern};

/// A way across the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Down,
    Up,
    Right,
}

impl Dir {
    /// The way `h j k l` (any case) stands for.
    fn of(c: char) -> Option<Self> {
        Some(match c.to_ascii_lowercase() {
            'h' => Dir::Left,
            'j' => Dir::Down,
            'k' => Dir::Up,
            'l' => Dir::Right,
            _ => return None,
        })
    }

    /// One step this way, as (across, down).
    pub fn step(self) -> (i64, i64) {
        match self {
            Dir::Left => (-1, 0),
            Dir::Down => (0, 1),
            Dir::Up => (0, -1),
            Dir::Right => (1, 0),
        }
    }
}

/// What the frontend does on the map for a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapAction {
    /// Select the nearest note this way from the selected one.
    Select(Dir),
    /// Pan a part of the window this way.
    Pan(Dir),
    /// Select the next note in grid order, or the previous one.
    Step { forward: bool },
    /// Select the next note linked to the selected one, or the previous.
    Linked { forward: bool },
    /// Select the first note in grid order.
    First,
    /// Select the last note in grid order.
    Last,
    /// Centre the selected note.
    Centre,
    /// Zoom in, or out.
    Zoom { closer: bool },
    /// Switch between the overview and full size.
    Overview,
    /// Select a note whose title matches `pattern`, the next in grid
    /// order (the previous unless `forward`), wrapping around: from the
    /// selected note itself, or with `again` from the one after it.
    Find {
        pattern: String,
        forward: bool,
        again: bool,
    },
    /// Open the selected note in the editor.
    Open,
    /// Edit the selected note on the map, in normal mode.
    Edit,
    /// Edit the selected note in insert mode, after the cursor with
    /// `after`.
    Insert { after: bool },
    /// Make a new note.
    NewNote,
    /// Start moving the selected note.
    StartMove,
    /// Move the note being moved one cell this way.
    Move(Dir),
    /// Pin the selected note, or unpin it.
    Pin,
    /// Delete the selected note.
    Delete,
    /// Open the command palette.
    Palette,
    /// Undo the last move on the map at this zoom.
    Undo,
    /// Esc: drop the selection, or leave the map.
    Escape,
    /// Not a map key: handle it as without these keys.
    Pass,
}

/// The map's key state.
#[derive(Debug, Clone, Default)]
pub struct MapKeys {
    /// A typed count, 0 for none.
    count: usize,
    /// `g`, `z` or `d` waiting for its second key.
    pending: Option<char>,
    /// Whether a note is being moved.
    moving: bool,
    /// The search being typed, with its direction.
    search: Option<(String, bool)>,
    last_search: Option<(String, bool)>,
}

impl MapKeys {
    /// Whether `h j k l` move the selected note rather than select.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Forgets anything half typed and stops moving.
    pub fn reset(&mut self) {
        *self = Self {
            last_search: self.last_search.take(),
            ..Self::default()
        };
    }

    /// What to show while typing: the search, `/pattern` or `?pattern`,
    /// or that a note is being moved.
    pub fn prompt(&self) -> Option<String> {
        if let Some((text, forward)) = &self.search {
            return Some(format!("{}{text}", if *forward { '/' } else { '?' }));
        }
        self.moving
            .then(|| "move: h j k l, Enter when done".to_string())
    }

    /// The actions for `key`.
    pub fn key(&mut self, key: Key) -> Vec<MapAction> {
        if self.search.is_some() {
            return self.search_key(key);
        }
        if let Key::Char(c @ '0'..='9') = key {
            if c != '0' || self.count > 0 {
                let digit = c as usize - '0' as usize;
                self.count = self.count.saturating_mul(10).saturating_add(digit);
                return Vec::new();
            }
        }
        let n = std::mem::take(&mut self.count).max(1);
        if self.moving {
            return self.moving_key(key, n);
        }
        if let Some(first) = self.pending.take() {
            return second_key(first, key);
        }
        use MapAction as A;
        let repeat = |action: MapAction| vec![action; n];
        match key {
            Key::Char(c @ ('h' | 'j' | 'k' | 'l')) => repeat(A::Select(Dir::of(c).unwrap())),
            Key::Char(c @ ('H' | 'J' | 'K' | 'L')) => repeat(A::Pan(Dir::of(c).unwrap())),
            Key::Char('w') => repeat(A::Step { forward: true }),
            Key::Char('b') => repeat(A::Step { forward: false }),
            Key::Char(']') => repeat(A::Linked { forward: true }),
            Key::Char('[') => repeat(A::Linked { forward: false }),
            Key::Char('G') => vec![A::Last],
            Key::Char('+' | '=') => repeat(A::Zoom { closer: true }),
            Key::Char('-') => repeat(A::Zoom { closer: false }),
            Key::Char('/') => {
                self.search = Some((String::new(), true));
                Vec::new()
            }
            Key::Char('?') => {
                self.search = Some((String::new(), false));
                Vec::new()
            }
            Key::Char('n') => self.repeat_search(false),
            Key::Char('N') => self.repeat_search(true),
            Key::Enter => vec![A::Edit],
            Key::Char('i') => vec![A::Insert { after: false }],
            Key::Char('a') => vec![A::Insert { after: true }],
            Key::Char('o') => vec![A::NewNote],
            Key::Char('m') => {
                self.moving = true;
                vec![A::StartMove]
            }
            Key::Char(':') => vec![A::Palette],
            Key::Char('u') => vec![A::Undo],
            Key::Char(c @ ('g' | 'z' | 'd')) => {
                self.pending = Some(c);
                Vec::new()
            }
            Key::Escape => vec![A::Escape],
            Key::Other | Key::Ctrl(_) => vec![A::Pass],
            _ => Vec::new(),
        }
    }

    /// While moving: `h j k l` move the note, Enter, Esc or `m` stop.
    fn moving_key(&mut self, key: Key, n: usize) -> Vec<MapAction> {
        match key {
            Key::Char(c) if Dir::of(c).is_some() => {
                vec![MapAction::Move(Dir::of(c).unwrap()); n]
            }
            Key::Enter | Key::Escape | Key::Char('m') => {
                self.moving = false;
                Vec::new()
            }
            Key::Other | Key::Ctrl(_) => vec![MapAction::Pass],
            _ => Vec::new(),
        }
    }

    fn search_key(&mut self, key: Key) -> Vec<MapAction> {
        let Some((text, forward)) = self.search.as_mut() else {
            return Vec::new();
        };
        let forward = *forward;
        match key {
            Key::Char(c) => text.push(c),
            Key::Backspace if !text.is_empty() => {
                text.pop();
            }
            Key::Enter => {
                self.last_search = self.search.take().filter(|(t, _)| !t.is_empty());
                return Vec::new();
            }
            Key::Backspace | Key::Escape => {
                self.search = None;
                return Vec::new();
            }
            _ => return Vec::new(),
        }
        // Live: the selection follows what is typed.
        if text.is_empty() {
            return Vec::new();
        }
        vec![MapAction::Find {
            pattern: text.clone(),
            forward,
            again: false,
        }]
    }

    /// The last search again, the other way with `reverse`.
    fn repeat_search(&self, reverse: bool) -> Vec<MapAction> {
        match &self.last_search {
            Some((pattern, forward)) => vec![MapAction::Find {
                pattern: pattern.clone(),
                forward: *forward != reverse,
                again: true,
            }],
            None => Vec::new(),
        }
    }
}

/// The action for `first` (`g`, `z` or `d`) then `key`.
fn second_key(first: char, key: Key) -> Vec<MapAction> {
    use MapAction as A;
    let action = match (first, key) {
        ('g', Key::Char('g')) => A::First,
        ('g', Key::Char('d')) => A::Open,
        ('g', Key::Char('p')) => A::Pin,
        ('z', Key::Char('z')) => A::Centre,
        ('z', Key::Char('o')) => A::Overview,
        ('d', Key::Char('d')) => A::Delete,
        _ => return Vec::new(),
    };
    vec![action]
}

/// For [`MapAction::Find`]: of `titles`, in grid order, the index of
/// the next one `pattern` matches, from `current` (after it with
/// `again`; before it unless `forward`), wrapping around.
pub fn find_title(
    titles: &[&str],
    current: Option<usize>,
    pattern: &str,
    forward: bool,
    again: bool,
) -> Option<usize> {
    let count = titles.len();
    if count == 0 {
        return None;
    }
    let pattern = Pattern::new(pattern);
    let start = current.unwrap_or(if forward { 0 } else { count - 1 });
    let skip = usize::from(again && current.is_some());
    (skip..skip + count)
        .map(|i| {
            if forward {
                (start + i) % count
            } else {
                (start + count * 2 - i) % count
            }
        })
        .find(|&i| pattern.is_in(titles[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use MapAction as A;

    /// The actions for typing `keys` (`\u{1b}` Esc, `\n` Enter).
    fn typed(keys: &mut MapKeys, text: &str) -> Vec<MapAction> {
        text.chars()
            .flat_map(|c| {
                keys.key(match c {
                    '\u{1b}' => Key::Escape,
                    '\n' => Key::Enter,
                    '\u{8}' => Key::Backspace,
                    c => Key::Char(c),
                })
            })
            .collect()
    }

    fn run(text: &str) -> Vec<MapAction> {
        typed(&mut MapKeys::default(), text)
    }

    #[test]
    fn u_undoes_the_last_move() {
        let mut keys = MapKeys::default();
        assert_eq!(keys.key(Key::Char('u')), vec![MapAction::Undo]);
    }

    #[test]
    fn find_title_goes_round_from_the_selected_note() {
        let titles = ["Plans", "Groceries", "plants", "Trip"];
        // From the selection itself while typing, after it with n.
        assert_eq!(find_title(&titles, Some(0), "pl", true, false), Some(0));
        assert_eq!(find_title(&titles, Some(0), "pl", true, true), Some(2));
        assert_eq!(find_title(&titles, Some(2), "pl", true, true), Some(0));
        assert_eq!(find_title(&titles, Some(0), "pl", false, true), Some(2));
        assert_eq!(find_title(&titles, None, "tr", true, true), Some(3));
        assert_eq!(find_title(&titles, Some(1), "zzz", true, false), None);
    }

    #[test]
    fn hjkl_select_and_shifted_they_pan_with_counts() {
        assert_eq!(
            run("h3jkL"),
            [
                A::Select(Dir::Left),
                A::Select(Dir::Down),
                A::Select(Dir::Down),
                A::Select(Dir::Down),
                A::Select(Dir::Up),
                A::Pan(Dir::Right),
            ]
        );
        assert_eq!(run("2w"), vec![A::Step { forward: true }; 2]);
        assert_eq!(
            run("]["),
            [A::Linked { forward: true }, A::Linked { forward: false }]
        );
    }

    #[test]
    fn two_key_commands_wait_for_their_second_key() {
        assert_eq!(run("gg"), [A::First]);
        assert_eq!(run("G"), [A::Last]);
        assert_eq!(run("zzzo"), [A::Centre, A::Overview]);
        assert_eq!(run("gdgp"), [A::Open, A::Pin]);
        assert_eq!(run("dd"), [A::Delete]);
        // An unknown second key drops both.
        assert_eq!(run("gxj"), [A::Select(Dir::Down)]);
    }

    #[test]
    fn enter_edits_in_normal_mode_and_i_a_insert() {
        assert_eq!(run("\n"), [A::Edit]);
        assert_eq!(
            run("ia"),
            [A::Insert { after: false }, A::Insert { after: true }]
        );
        assert_eq!(run("\u{1b}"), [A::Escape]);
        assert_eq!(run(":"), [A::Palette]);
    }

    #[test]
    fn m_moves_the_note_until_enter_or_esc() {
        let mut keys = MapKeys::default();
        assert_eq!(typed(&mut keys, "m"), [A::StartMove]);
        assert!(keys.moving());
        assert!(keys.prompt().is_some());
        assert_eq!(
            typed(&mut keys, "l2j"),
            [A::Move(Dir::Right), A::Move(Dir::Down), A::Move(Dir::Down)]
        );
        // Enter stops moving without editing; Esc after it steps back.
        assert_eq!(typed(&mut keys, "\n"), []);
        assert!(!keys.moving());
        assert_eq!(typed(&mut keys, "m\u{1b}\u{1b}"), [A::StartMove, A::Escape]);
    }

    #[test]
    fn a_search_finds_as_it_is_typed_and_n_repeats_it() {
        let mut keys = MapKeys::default();
        let find = |pattern: &str, forward, again| A::Find {
            pattern: pattern.into(),
            forward,
            again,
        };
        assert_eq!(
            typed(&mut keys, "/pl"),
            [find("p", true, false), find("pl", true, false)]
        );
        assert_eq!(keys.prompt().as_deref(), Some("/pl"));
        // Backspace takes a character back; Enter keeps the search.
        assert_eq!(typed(&mut keys, "\u{8}\n"), [find("p", true, false)]);
        assert_eq!(keys.prompt(), None);
        assert_eq!(
            typed(&mut keys, "nN"),
            [find("p", true, true), find("p", false, true)]
        );
        // Esc gives a search up; the keys are the map's again.
        assert_eq!(
            typed(&mut keys, "?x\u{1b}j"),
            [find("x", false, false), A::Select(Dir::Down)]
        );
    }
}
