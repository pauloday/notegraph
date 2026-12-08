//! Vim-style modal editing: keys in, editing actions out.
//!
//! [`Vim`] holds the mode and any half-typed command (a count, an
//! operator, a search) and turns each key into [`Action`]s for the
//! frontend to carry out on the focused text. Insert mode hands keys back
//! untouched ([`Action::Pass`]); the clipboard, search and leaving the
//! editor stay the frontend's.
//!
//! Supported: `h j k l`, `w b e`, `0 ^ $`, `gg G`, counts, `i a I A o O`,
//! `x X D C s r`, `d c y` with a motion or doubled for the paragraph, `p P`,
//! `u` and Ctrl+R, `v` with `y d x c`, and `/` or `?` searches (a small
//! regex: `.`, `*`, `^`, `$`, `\` escapes; case-insensitive unless the
//! pattern has a capital) repeated with `n` and `N`.

use crate::buffer::{Cursor, EditCommand, Motion};

/// Which keys do what.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
}

impl Mode {
    /// The letter the frontend shows for the mode.
    pub fn letter(self) -> char {
        match self {
            Mode::Normal => 'N',
            Mode::Insert => 'I',
            Mode::Visual => 'V',
        }
    }
}

/// A key press, as far as vim cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A typed character.
    Char(char),
    /// A letter with Ctrl held.
    Ctrl(char),
    Escape,
    Enter,
    Backspace,
    /// Any other key (arrows, Home, Tab...).
    Other,
}

/// What the frontend does for a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Edit(EditCommand),
    /// Copy the selection.
    Copy,
    /// Copy the selection, then delete it.
    Cut,
    /// Insert the clipboard at the cursor.
    Paste,
    /// Drop the selection, keeping the cursor.
    Collapse,
    /// Move to the next match of `pattern` after the cursor (before it
    /// unless `forward`), wrapping around.
    Search {
        pattern: String,
        forward: bool,
    },
    /// Handle the key as without vim.
    Pass,
    /// Escape in normal mode: the frontend's own Escape.
    Escape,
}

/// The modal editing state.
#[derive(Debug, Clone, Default)]
pub struct Vim {
    mode: Mode,
    /// A typed count, 0 for none.
    count: usize,
    /// An operator (`d`, `c`, `y`) or `g` waiting for its second key.
    pending: Option<char>,
    /// The search being typed, with its direction.
    search: Option<(String, bool)>,
    last_search: Option<(String, bool)>,
    /// Whether the last yank or delete took whole paragraphs (`yy`, `dd`):
    /// they are put as paragraphs of their own.
    linewise: bool,
}

fn edit(command: EditCommand) -> Action {
    Action::Edit(command)
}

fn moving(motion: Motion) -> Action {
    edit(EditCommand::Move(motion))
}

fn selecting(motion: Motion) -> Action {
    edit(EditCommand::Select(motion))
}

/// The motion a key stands for in normal and visual mode.
fn motion_for(key: Key) -> Option<Motion> {
    Some(match key {
        Key::Char('h') | Key::Backspace => Motion::Left,
        Key::Char('l') | Key::Char(' ') => Motion::Right,
        Key::Char('j') | Key::Enter => Motion::Down,
        Key::Char('k') => Motion::Up,
        Key::Char('w') => Motion::NextWord,
        Key::Char('b') => Motion::WordLeft,
        Key::Char('e') => Motion::WordRight,
        Key::Char('0' | '^') => Motion::LineStart,
        Key::Char('$') => Motion::LineEnd,
        Key::Char('G') => Motion::End,
        _ => return None,
    })
}

impl Vim {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Back to normal mode, forgetting anything half typed.
    pub fn reset(&mut self) {
        *self = Self {
            last_search: self.last_search.take(),
            linewise: self.linewise,
            ..Self::default()
        };
    }

    /// Starts typing in insert mode, as after a click into a new note.
    pub fn insert(&mut self) {
        self.reset();
        self.mode = Mode::Insert;
    }

    /// The search being typed, as shown: `/pattern` or `?pattern`.
    pub fn prompt(&self) -> Option<String> {
        let (text, forward) = self.search.as_ref()?;
        Some(format!("{}{text}", if *forward { '/' } else { '?' }))
    }

    /// The actions for `key`.
    pub fn key(&mut self, key: Key) -> Vec<Action> {
        if self.search.is_some() {
            return self.search_key(key);
        }
        match self.mode {
            Mode::Insert => match key {
                Key::Escape => {
                    self.mode = Mode::Normal;
                    vec![Action::Collapse]
                }
                _ => vec![Action::Pass],
            },
            Mode::Normal => self.normal_key(key),
            Mode::Visual => self.visual_key(key),
        }
    }

    fn search_key(&mut self, key: Key) -> Vec<Action> {
        match (key, self.search.as_mut()) {
            (Key::Char(c), Some((text, _))) => text.push(c),
            (Key::Backspace, Some((text, _))) if !text.is_empty() => {
                text.pop();
            }
            (Key::Enter, _) => {
                self.last_search = self.search.take().filter(|(t, _)| !t.is_empty());
                return self.repeat_search(false);
            }
            (Key::Backspace | Key::Escape, _) => self.search = None,
            _ => {}
        }
        Vec::new()
    }

    /// The last search again, the other way with `reverse`.
    fn repeat_search(&self, reverse: bool) -> Vec<Action> {
        match &self.last_search {
            Some((pattern, forward)) => vec![Action::Search {
                pattern: pattern.clone(),
                forward: *forward != reverse,
            }],
            None => Vec::new(),
        }
    }

    /// The typed count (at least 1), cleared.
    fn take_count(&mut self) -> usize {
        std::mem::take(&mut self.count).max(1)
    }

    fn normal_key(&mut self, key: Key) -> Vec<Action> {
        if let Key::Char(c @ '0'..='9') = key {
            if c != '0' || self.count > 0 {
                let digit = c as usize - '0' as usize;
                self.count = self.count.saturating_mul(10).saturating_add(digit);
                return Vec::new();
            }
        }
        if let Some(pending) = self.pending.take() {
            return self.second_key(pending, key);
        }
        if let Some(motion) = motion_for(key) {
            let n = self.take_count();
            return vec![moving(motion); n];
        }
        let n = self.take_count();
        let insert = |this: &mut Self, mut actions: Vec<Action>| {
            this.mode = Mode::Insert;
            actions.insert(0, Action::Collapse);
            actions
        };
        match key {
            Key::Char('i') => insert(self, vec![]),
            Key::Char('a') => insert(self, vec![moving(Motion::Right)]),
            Key::Char('I') => insert(self, vec![moving(Motion::LineStart)]),
            Key::Char('A') => insert(self, vec![moving(Motion::LineEnd)]),
            Key::Char('o') => insert(
                self,
                vec![moving(Motion::LineEnd), edit(EditCommand::Newline)],
            ),
            Key::Char('O') => insert(
                self,
                vec![
                    moving(Motion::LineStart),
                    edit(EditCommand::Newline),
                    moving(Motion::Up),
                ],
            ),
            Key::Char('x') => vec![edit(EditCommand::Delete); n],
            Key::Char('X') => vec![edit(EditCommand::Backspace); n],
            Key::Char('D') => vec![selecting(Motion::LineEnd), Action::Cut],
            Key::Char('C') => insert(self, vec![selecting(Motion::LineEnd), Action::Cut]),
            Key::Char('s') => {
                let mut actions = vec![selecting(Motion::Right); n];
                actions.push(Action::Cut);
                insert(self, actions)
            }
            Key::Char('p') if self.linewise => vec![
                moving(Motion::LineEnd),
                edit(EditCommand::Insert("\n".into())),
                Action::Paste,
            ],
            Key::Char('P') if self.linewise => vec![
                moving(Motion::LineStart),
                edit(EditCommand::Insert("\n".into())),
                moving(Motion::Up),
                Action::Paste,
            ],
            Key::Char('p') => vec![moving(Motion::Right), Action::Paste],
            Key::Char('P') => vec![Action::Paste],
            Key::Char('u') => vec![edit(EditCommand::Undo); n],
            Key::Ctrl('r') => vec![edit(EditCommand::Redo); n],
            Key::Char('v') => {
                self.mode = Mode::Visual;
                Vec::new()
            }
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
            Key::Char(c @ ('d' | 'c' | 'y' | 'g' | 'r')) => {
                self.count = n;
                self.pending = Some(c);
                Vec::new()
            }
            Key::Escape => vec![Action::Escape],
            Key::Other | Key::Ctrl(_) => vec![Action::Pass],
            _ => Vec::new(),
        }
    }

    /// The key after `g` or an operator.
    fn second_key(&mut self, first: char, key: Key) -> Vec<Action> {
        let n = self.take_count();
        if first == 'r' {
            return match key {
                Key::Char(c) => vec![edit(EditCommand::Replace(c, n))],
                _ => Vec::new(),
            };
        }
        if first == 'g' {
            return match key {
                Key::Char('g') => vec![moving(Motion::Start)],
                _ => Vec::new(),
            };
        }
        // The operator's span: doubled, whole paragraphs; else a motion
        // (`cw` changes to the word's end, as in vim).
        let whole = key == Key::Char(first);
        let mut actions = if whole {
            let mut span = vec![moving(Motion::LineStart)];
            span.extend(std::iter::repeat_n(selecting(Motion::Down), n - 1));
            span.push(selecting(Motion::LineEnd));
            span
        } else {
            let motion = match (first, motion_for(key)) {
                ('c', Some(Motion::NextWord)) => Motion::WordRight,
                (_, Some(motion)) => motion,
                (_, None) => return Vec::new(),
            };
            vec![selecting(motion); n]
        };
        self.linewise = whole && first != 'c';
        match first {
            // Whole paragraphs take their break with them, uncopied.
            'd' if whole => actions.extend([
                Action::Copy,
                selecting(Motion::Right),
                edit(EditCommand::Delete),
            ]),
            'd' => actions.push(Action::Cut),
            'c' => {
                actions.push(Action::Cut);
                self.mode = Mode::Insert;
            }
            _ => actions.extend([Action::Copy, Action::Collapse]),
        }
        actions
    }

    fn visual_key(&mut self, key: Key) -> Vec<Action> {
        if let Key::Char(c @ '1'..='9') = key {
            self.count = self.count * 10 + (c as usize - '0' as usize);
            return Vec::new();
        }
        if self.pending.take() == Some('g') {
            return match key {
                Key::Char('g') => vec![selecting(Motion::Start)],
                _ => Vec::new(),
            };
        }
        if let Some(motion) = motion_for(key) {
            let n = self.take_count();
            return vec![selecting(motion); n];
        }
        self.count = 0;
        let done = |this: &mut Self, mode: Mode, actions: Vec<Action>| {
            this.mode = mode;
            actions
        };
        match key {
            Key::Char('g') => {
                self.pending = Some('g');
                Vec::new()
            }
            Key::Char('y' | 'd' | 'x' | 'c' | 's') => {
                self.linewise = false;
                match key {
                    Key::Char('y') => {
                        done(self, Mode::Normal, vec![Action::Copy, Action::Collapse])
                    }
                    Key::Char('d' | 'x') => done(self, Mode::Normal, vec![Action::Cut]),
                    _ => done(self, Mode::Insert, vec![Action::Cut]),
                }
            }
            Key::Char('p') => done(self, Mode::Normal, vec![Action::Paste]),
            Key::Escape | Key::Char('v') => done(self, Mode::Normal, vec![Action::Collapse]),
            Key::Other | Key::Ctrl(_) => vec![Action::Pass],
            _ => Vec::new(),
        }
    }
}

/// A search pattern: literal characters with `.` (any character), `*`
/// (any number of the one before), `^` and `$` (line start and end) and
/// `\` (the next character literally).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    atoms: Vec<(Atom, bool)>,
    start: bool,
    end: bool,
    ignore_case: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atom {
    Any,
    Char(char),
}

impl Atom {
    fn matches(self, c: char, ignore_case: bool) -> bool {
        match self {
            Atom::Any => true,
            Atom::Char(a) if ignore_case => a.to_lowercase().eq(c.to_lowercase()),
            Atom::Char(a) => a == c,
        }
    }
}

impl Pattern {
    /// `text` as a pattern; it ignores case unless it has a capital.
    pub fn new(text: &str) -> Self {
        let mut chars: Vec<char> = text.chars().collect();
        let start = chars.first() == Some(&'^');
        if start {
            chars.remove(0);
        }
        let escaped_end = chars.len() >= 2 && chars[chars.len() - 2] == '\\';
        let end = chars.last() == Some(&'$') && !escaped_end;
        if end {
            chars.pop();
        }
        let mut atoms: Vec<(Atom, bool)> = Vec::new();
        let mut iter = chars.into_iter();
        while let Some(c) = iter.next() {
            let atom = match c {
                '\\' => Atom::Char(iter.next().unwrap_or('\\')),
                '.' => Atom::Any,
                '*' if !atoms.is_empty() => {
                    if let Some(last) = atoms.last_mut() {
                        last.1 = true;
                    }
                    continue;
                }
                c => Atom::Char(c),
            };
            atoms.push((atom, false));
        }
        Self {
            atoms,
            start,
            end,
            ignore_case: !text.chars().any(char::is_uppercase),
        }
    }

    /// The end of a match of the atoms from `at` in `line`, if any.
    fn match_here(&self, atoms: &[(Atom, bool)], line: &[char], at: usize) -> Option<usize> {
        let Some(&(atom, repeat)) = atoms.first() else {
            return (!self.end || at == line.len()).then_some(at);
        };
        if repeat {
            // Longest first, as regexes do.
            let mut most = at;
            while most < line.len() && atom.matches(line[most], self.ignore_case) {
                most += 1;
            }
            return (at..=most)
                .rev()
                .find_map(|i| self.match_here(&atoms[1..], line, i));
        }
        let c = *line.get(at)?;
        if atom.matches(c, self.ignore_case) {
            self.match_here(&atoms[1..], line, at + 1)
        } else {
            None
        }
    }

    /// Whether `line` has a match.
    pub fn is_in(&self, line: &str) -> bool {
        !self.starts(line).is_empty()
    }

    /// The columns where a match starts in `line`, in order.
    fn starts(&self, line: &str) -> Vec<usize> {
        let chars: Vec<char> = line.chars().collect();
        let last = if self.start { 0 } else { chars.len() };
        (0..=last)
            .filter(|&at| {
                self.match_here(&self.atoms, &chars, at)
                    .is_some_and(|end| end > at || self.atoms.is_empty())
            })
            .collect()
    }
}

/// The next match of `pattern` in `lines` after `from` (before it unless
/// `forward`), wrapping around the end; `None` if there is none.
pub fn find(lines: &[String], from: Cursor, pattern: &Pattern, forward: bool) -> Option<Cursor> {
    let all: Vec<Cursor> = lines
        .iter()
        .enumerate()
        .flat_map(|(line, text)| {
            pattern
                .starts(text)
                .into_iter()
                .map(move |col| Cursor { line, col })
        })
        .collect();
    let key = |c: &Cursor| (c.line, c.col);
    if forward {
        all.iter()
            .find(|c| key(c) > key(&from))
            .or(all.first())
            .copied()
    } else {
        all.iter()
            .rev()
            .find(|c| key(c) < key(&from))
            .or(all.last())
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextBuffer;

    /// Runs `keys` through `vim` on `buffer`, carrying out the actions
    /// with `clipboard` as the clipboard, as a frontend would.
    fn run(vim: &mut Vim, buffer: &mut TextBuffer, clipboard: &mut String, keys: &str) {
        for c in keys.chars() {
            let key = match c {
                '\u{1b}' => Key::Escape,
                '\n' => Key::Enter,
                '\u{12}' => Key::Ctrl('r'),
                c => Key::Char(c),
            };
            for action in vim.key(key) {
                match action {
                    Action::Edit(command) => buffer.apply(command),
                    Action::Copy | Action::Cut => {
                        if let Some(text) = buffer.selected_text() {
                            *clipboard = text;
                            if action == Action::Cut {
                                buffer.apply(EditCommand::Delete);
                            }
                        }
                    }
                    Action::Paste => buffer.apply(EditCommand::Insert(clipboard.clone())),
                    Action::Collapse => buffer.set_cursor(buffer.cursor()),
                    Action::Search { pattern, forward } => {
                        let lines = buffer.lines().to_vec();
                        let pattern = Pattern::new(&pattern);
                        if let Some(at) = find(&lines, buffer.cursor(), &pattern, forward) {
                            buffer.set_cursor(at);
                        }
                    }
                    Action::Pass => {
                        if let Key::Char(c) = key {
                            buffer.apply(EditCommand::Insert(c.to_string()));
                        }
                    }
                    Action::Escape => {}
                }
            }
        }
    }

    fn typed(text: &str, keys: &str) -> (TextBuffer, Vim, String) {
        let mut buffer = TextBuffer::from_text(text);
        let (mut vim, mut clipboard) = (Vim::default(), String::new());
        run(&mut vim, &mut buffer, &mut clipboard, keys);
        (buffer, vim, clipboard)
    }

    fn at(line: usize, col: usize) -> Cursor {
        Cursor { line, col }
    }

    #[test]
    fn r_replaces_characters_under_the_cursor() {
        let (buffer, vim, _) = typed("cat dog", "rb");
        assert_eq!(
            (buffer.text().as_str(), buffer.cursor()),
            ("bat dog", at(0, 0))
        );
        assert_eq!(vim.mode(), Mode::Normal);
        let (buffer, ..) = typed("cat dog", "w2rx");
        assert_eq!(
            (buffer.text().as_str(), buffer.cursor()),
            ("cat xxg", at(0, 5))
        );
        // Too few characters left: nothing changes, as in vim.
        let (buffer, ..) = typed("cat\ndog", "$4rx");
        assert_eq!(buffer.text(), "cat\ndog");
        // Esc cancels it; u undoes it in one step.
        let (buffer, ..) = typed("cat", "r\u{1b}x");
        assert_eq!(buffer.text(), "at");
        let (buffer, ..) = typed("cat", "3rzu");
        assert_eq!(buffer.text(), "cat");
    }

    #[test]
    fn normal_mode_moves_and_insert_mode_types() {
        let (buffer, vim, _) = typed("one two\nthree", "wiX \u{1b}");
        assert_eq!(buffer.text(), "one X two\nthree");
        assert_eq!(vim.mode(), Mode::Normal);
        let (buffer, ..) = typed("one two\nthree", "jA!\u{1b}ggIgo \u{1b}");
        assert_eq!(buffer.text(), "go one two\nthree!");
        let (buffer, ..) = typed("one two\nthree", "Gb");
        assert_eq!(buffer.cursor(), at(1, 0));
        let (buffer, ..) = typed("one\ntwo", "oend\u{1b}");
        assert_eq!(buffer.text(), "one\nend\ntwo");
        let (buffer, ..) = typed("one\ntwo", "jOmid\u{1b}");
        assert_eq!(buffer.text(), "one\nmid\ntwo");
    }

    #[test]
    fn counts_repeat_motions_and_edits() {
        let (buffer, ..) = typed("abcdef", "2l3x");
        assert_eq!(buffer.text(), "abf");
        let (buffer, ..) = typed("a b c d e", "3w");
        assert_eq!(buffer.cursor(), at(0, 6));
        let (buffer, ..) = typed("0123456789abc", "10l");
        assert_eq!(buffer.cursor(), at(0, 10), "a count can hold a 0");
        let (buffer, ..) = typed("x\ny", "j$0");
        assert_eq!(buffer.cursor(), at(1, 0), "0 alone is the line start");
    }

    #[test]
    fn operators_take_a_motion_or_the_whole_paragraph() {
        let (buffer, _, clipboard) = typed("one two three", "dw");
        assert_eq!(buffer.text(), "two three");
        assert_eq!(clipboard, "one ");
        let (buffer, vim, _) = typed("one two three", "wcwbig\u{1b}");
        assert_eq!(buffer.text(), "one big three");
        assert_eq!(vim.mode(), Mode::Normal);
        let (buffer, _, clipboard) = typed("a\nb\nc", "jddp");
        assert_eq!(clipboard, "b");
        assert_eq!(buffer.text(), "a\nc\nb", "put below the cursor's paragraph");
        let (buffer, ..) = typed("a\nb", "jyyP");
        assert_eq!(buffer.text(), "a\nb\nb", "or above it");
        let (buffer, ..) = typed("one two", "dw$P");
        assert_eq!(buffer.text(), "twoone ", "a word is put in the text");
        let (buffer, _, clipboard) = typed("a\nb\nc", "2yyG$p");
        assert_eq!(clipboard, "a\nb");
        assert_eq!(buffer.text(), "a\nb\nc\na\nb");
        let (buffer, ..) = typed("keep cut", "wD");
        assert_eq!(buffer.text(), "keep ");
        let (buffer, ..) = typed("undo me", "xxu");
        assert_eq!(buffer.text(), "undo me", "deletes in a row undo as one");
        let (buffer, ..) = typed("undo me", "xxu\u{12}");
        assert_eq!(buffer.text(), "do me");
    }

    #[test]
    fn visual_mode_selects_for_yank_delete_and_change() {
        let (buffer, vim, clipboard) = typed("one two", "vey");
        assert_eq!((clipboard.as_str(), vim.mode()), ("one", Mode::Normal));
        assert_eq!(buffer.selection(), None);
        let (buffer, ..) = typed("one two", "wvd");
        assert_eq!(
            buffer.text(),
            "one two",
            "an empty selection deletes nothing"
        );
        let (buffer, ..) = typed("one two", "wv$d");
        assert_eq!(buffer.text(), "one ");
        let (buffer, vim, _) = typed("one two", "vecsix\u{1b}");
        assert_eq!(
            (buffer.text().as_str(), vim.mode()),
            ("six two", Mode::Normal)
        );
    }

    #[test]
    fn searches_wrap_and_repeat_both_ways() {
        let text = "alpha\nbeta Alpha\ngamma alpha";
        let (buffer, ..) = typed(text, "/alpha\n");
        assert_eq!(buffer.cursor(), at(1, 5), "case is ignored");
        let (buffer, ..) = typed(text, "/alpha\nn");
        assert_eq!(buffer.cursor(), at(2, 6));
        let (buffer, ..) = typed(text, "/alpha\nnn");
        assert_eq!(buffer.cursor(), at(0, 0), "wrapping");
        let (buffer, ..) = typed(text, "/alpha\nN");
        assert_eq!(buffer.cursor(), at(0, 0));
        let (buffer, ..) = typed(text, "/Alpha\nn");
        assert_eq!(buffer.cursor(), at(1, 5), "a capital matches case");
        let (buffer, ..) = typed(text, "?a$\n");
        assert_eq!(buffer.cursor(), at(2, 10));
        let mut vim = Vim::default();
        assert_eq!(
            vim.key(Key::Ctrl('c')),
            [Action::Pass],
            "shortcuts go through"
        );
        vim.key(Key::Char('/'));
        vim.key(Key::Char('x'));
        assert_eq!(vim.prompt().as_deref(), Some("/x"));
        vim.key(Key::Escape);
        assert_eq!((vim.prompt(), vim.mode()), (None, Mode::Normal));
    }

    #[test]
    fn patterns_have_dots_stars_anchors_and_escapes() {
        let starts = |p: &str, line: &str| Pattern::new(p).starts(line);
        assert_eq!(starts("a.c", "abc axc ac"), [0, 4]);
        assert_eq!(starts("ab*c", "ac abbbc abd"), [0, 3]);
        assert_eq!(starts("^ab", "ab ab"), [0]);
        assert_eq!(starts("ab$", "ab ab"), [3]);
        assert_eq!(starts("a\\.b", "axb a.b"), [4]);
        assert_eq!(starts("x", ""), Vec::<usize>::new());
    }
}
