//! A plain-text buffer with a single cursor.
//!
//! Text is stored as one `String` per line; in notegraph each line is a
//! paragraph. Every line also has a [`ParagraphKey`] that travels with its
//! text through splits and joins, so links can name a paragraph without
//! breaking when lines above it are added or removed.
//!
//! Column positions are counted in `char`s (Unicode scalar values), never
//! bytes, so frontends can map them to screen cells or glyphs without
//! worrying about UTF-8 boundaries.

/// Names one paragraph of a buffer for as long as the buffer exists.
/// When lines are joined, the keys of the removed lines resolve to the
/// line they were joined into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParagraphKey(u32);

impl ParagraphKey {
    /// A key no buffer has ever issued: for tests.
    #[cfg(test)]
    pub(crate) fn never_issued() -> Self {
        Self(u32::MAX)
    }
}

/// A position in the buffer: zero-based line and `char` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

/// A cursor movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// To the start of the previous word.
    WordLeft,
    /// To the end of the next word.
    WordRight,
    /// To the start of the next word (vim's `w`).
    NextWord,
    LineStart,
    LineEnd,
    /// To the start of the buffer.
    Start,
    /// To the end of the buffer.
    End,
}

/// A frontend-independent editing action.
///
/// Frontends map their native key events to these commands and hand them to
/// [`TextBuffer::apply`] (or [`crate::Page::apply`] for wrapped text).
/// Typing, Enter, Backspace and Delete replace the selection if there is
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditCommand {
    Insert(String),
    Newline,
    Backspace,
    Delete,
    /// Moves the cursor, dropping the selection.
    Move(Motion),
    /// Moves the cursor, extending the selection from where it started.
    Select(Motion),
    SelectAll,
    /// Tab: to the next table cell, adding a row past the last; in a
    /// list item, nests it one level deeper. Plain text ignores it.
    NextCell,
    /// Shift+Tab: to the previous table cell; in a list item, nests it
    /// one level shallower. Plain text ignores it.
    PreviousCell,
    /// Reverts the last edit.
    Undo,
    /// Reapplies the last undone edit.
    Redo,
    /// Replaces this many characters from the cursor with copies of one,
    /// leaving the cursor on the last; nothing when the paragraph has
    /// fewer left (vim's `r`).
    Replace(char, usize),
    /// Ticks or clears the checkbox of the cursor's paragraph, adding
    /// one to a list item or plain paragraph (Ctrl+Enter). Only a page
    /// has checkboxes: a bare buffer ignores it.
    ToggleCheck,
    /// Sorts the run of unordered checkbox items around the cursor,
    /// completed ones last, or first when they were last (Ctrl+Shift+Enter).
    /// Only a page has lists: a bare buffer ignores it.
    SortChecks,
}

/// Undo steps kept per buffer.
const MAX_UNDO_STEPS: usize = 200;
/// Bytes of text kept in one buffer's undo and redo stacks together,
/// beyond which the oldest steps are dropped.
const MAX_UNDO_BYTES: usize = 512 * 1024;

/// The kinds of edit that merge into one undo step when repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    /// Typing a word.
    Word,
    /// Typing spaces after a word: they join the word's step.
    Space,
    Backspace,
    Delete,
}

impl Group {
    /// Whether an edit of this kind joins a step of kind `last`.
    fn continues(self, last: Option<Group>) -> bool {
        match (self, last) {
            (Group::Space, Some(Group::Word | Group::Space)) => true,
            (_, Some(last)) => self == last,
            (_, None) => false,
        }
    }

    /// The group typing `text` belongs to; `None` for pastes and other
    /// multi-character inserts, which are steps of their own.
    fn typing(text: &str) -> Option<Group> {
        let mut chars = text.chars();
        let c = chars.next()?;
        if chars.next().is_some() || c == '\n' {
            None
        } else if c.is_whitespace() {
            Some(Group::Space)
        } else {
            Some(Group::Word)
        }
    }
}

/// The buffer's text and cursor at one point in its history.
#[derive(Debug, Clone)]
struct Snapshot {
    lines: Vec<String>,
    keys: Vec<ParagraphKey>,
    cursor: Cursor,
    anchor: Option<Cursor>,
}

impl Snapshot {
    fn bytes(&self) -> usize {
        self.lines.iter().map(String::len).sum()
    }
}

/// Undo and redo stacks.
#[derive(Debug, Clone, Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The kind of the last edit, while further edits may join its step.
    group: Option<Group>,
    /// Set while an edit runs, so the edits it is made of are not
    /// recorded on their own.
    nested: bool,
}

impl History {
    fn bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(&self.redo)
            .map(Snapshot::bytes)
            .sum()
    }

    /// Drops the oldest undo steps beyond the limits.
    fn trim(&mut self) {
        let excess = self.undo.len().saturating_sub(MAX_UNDO_STEPS);
        self.undo.drain(..excess);
        let mut bytes = self.bytes();
        while bytes > MAX_UNDO_BYTES && !self.undo.is_empty() {
            bytes -= self.undo.remove(0).bytes();
        }
    }
}

/// A buffer's state at one moment, from [`TextBuffer::checkpoint`].
#[derive(Debug, Clone)]
pub struct Checkpoint {
    snapshot: Snapshot,
    next_key: u32,
    merged: Vec<(ParagraphKey, ParagraphKey)>,
    preferred_col: usize,
    undo_len: usize,
    redo: Vec<Snapshot>,
    group: Option<Group>,
}

/// Editable text with a cursor and an optional selection.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    lines: Vec<String>,
    /// One key per line.
    keys: Vec<ParagraphKey>,
    /// The next unused key.
    next_key: u32,
    /// Keys of lines that were joined into another line: (gone, into).
    merged: Vec<(ParagraphKey, ParagraphKey)>,
    cursor: Cursor,
    /// Where the selection started; the selection runs from here to the
    /// cursor. `None` (or equal to the cursor) means nothing is selected.
    anchor: Option<Cursor>,
    /// Column the cursor tries to return to when moving vertically through
    /// shorter lines, like every desktop text editor does.
    preferred_col: usize,
    history: History,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextBuffer {
    /// An empty buffer: one empty line, cursor at the origin.
    pub fn new() -> Self {
        Self::from_lines(vec![String::new()])
    }

    /// A buffer holding `text`, cursor at the origin. Accepts `\n` and
    /// `\r\n` line endings.
    pub fn from_text(text: &str) -> Self {
        Self::from_lines(
            text.split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
                .collect(),
        )
    }

    /// A buffer holding `lines` (at least one empty line). Line `i` gets
    /// key `i`.
    pub fn from_lines(mut lines: Vec<String>) -> Self {
        if lines.is_empty() {
            lines.push(String::new());
        }
        let count = lines.len() as u32;
        Self {
            lines,
            keys: (0..count).map(ParagraphKey).collect(),
            next_key: count,
            merged: Vec::new(),
            cursor: Cursor::default(),
            anchor: None,
            preferred_col: 0,
            history: History::default(),
        }
    }

    /// The whole text, lines joined with `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn line(&self, line: usize) -> &str {
        &self.lines[line]
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Length of `line` in chars.
    pub fn line_len(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    /// The key of `line`.
    pub fn key(&self, line: usize) -> ParagraphKey {
        self.keys[line]
    }

    /// The line `key` names now: its own line, or the line it was joined
    /// into. `None` for a key this buffer never had.
    pub fn line_of(&self, key: ParagraphKey) -> Option<usize> {
        let mut key = key;
        // Each join is recorded once, so this follows a finite chain. A
        // key that is back after an undo resolves to its own line.
        loop {
            if let Some(line) = self.keys.iter().position(|k| *k == key) {
                return Some(line);
            }
            key = self.merged.iter().rev().find(|(gone, _)| *gone == key)?.1;
        }
    }

    fn fresh_key(&mut self) -> ParagraphKey {
        let key = ParagraphKey(self.next_key);
        self.next_key += 1;
        key
    }

    /// Records that the lines with `gone` keys were joined into `into`.
    fn merge_keys(&mut self, gone: Vec<ParagraphKey>, into: ParagraphKey) {
        self.merged.extend(gone.into_iter().map(|key| (key, into)));
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Moves the cursor to `pos`, clamped to the buffer contents, and drops
    /// the selection.
    pub fn set_cursor(&mut self, pos: Cursor) {
        self.move_to(pos, false);
    }

    /// Moves the cursor to `pos` (clamped). With `select`, the selection is
    /// extended to it; otherwise it is dropped.
    pub fn move_to(&mut self, pos: Cursor, select: bool) {
        self.history.group = None;
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.place(pos);
    }

    /// Moves the cursor without touching the selection.
    fn place(&mut self, pos: Cursor) {
        let line = pos.line.min(self.lines.len() - 1);
        let col = pos.col.min(self.line_len(line));
        self.cursor = Cursor { line, col };
        self.preferred_col = col;
    }

    /// The selected range, start before end, if anything is selected.
    pub fn selection(&self) -> Option<(Cursor, Cursor)> {
        let anchor = self.anchor.filter(|&a| a != self.cursor)?;
        Some(if anchor < self.cursor {
            (anchor, self.cursor)
        } else {
            (self.cursor, anchor)
        })
    }

    /// The selected text, lines joined with `\n`.
    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection()?;
        if start.line == end.line {
            return Some(char_slice(&self.lines[start.line], start.col, end.col).to_owned());
        }
        let mut text = char_slice(&self.lines[start.line], start.col, usize::MAX).to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(char_slice(&self.lines[end.line], 0, end.col));
        Some(text)
    }

    /// Selects everything.
    pub fn select_all(&mut self) {
        self.history.group = None;
        self.anchor = Some(Cursor::default());
        let last = self.lines.len() - 1;
        self.place(Cursor {
            line: last,
            col: usize::MAX,
        });
    }

    /// Selects the word (or run of spaces or punctuation) around `pos`.
    pub fn select_word(&mut self, pos: Cursor) {
        self.set_cursor(pos);
        let chars: Vec<char> = self.lines[self.cursor.line].chars().collect();
        if chars.is_empty() {
            return;
        }
        let col = self.cursor.col.min(chars.len() - 1);
        let class = char_class(chars[col]);
        let start = (0..col)
            .rev()
            .take_while(|&i| char_class(chars[i]) == class)
            .last()
            .unwrap_or(col);
        let end = (col..chars.len())
            .take_while(|&i| char_class(chars[i]) == class)
            .last()
            .map_or(col, |i| i + 1);
        let line = self.cursor.line;
        self.anchor = Some(Cursor { line, col: start });
        self.place(Cursor { line, col: end });
    }

    /// Deletes the selection, if any. Returns whether anything was deleted.
    pub fn delete_selection(&mut self) -> bool {
        if self.selection().is_none() {
            return false;
        }
        self.edit(None, |b| {
            b.remove_selection();
        });
        true
    }

    /// Deletes the selection, if any, without recording an undo step.
    fn remove_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        self.delete_range(start, end);
        true
    }

    /// Runs `change`, recording the text before it as an undo step unless
    /// it continues the last step's `group`. Changes that leave the text
    /// as it was record nothing.
    fn edit(&mut self, group: Option<Group>, change: impl FnOnce(&mut Self)) {
        if self.history.nested {
            change(self);
            return;
        }
        let joins = group.is_some_and(|g| g.continues(self.history.group));
        let before = (!joins).then(|| self.snapshot());
        self.history.nested = true;
        change(self);
        self.history.nested = false;
        if let Some(before) = before {
            if before.lines == self.lines && before.keys == self.keys {
                return;
            }
            self.history.undo.push(before);
        }
        self.history.redo.clear();
        self.history.group = group;
        self.history.trim();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            lines: self.lines.clone(),
            keys: self.keys.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.lines = snapshot.lines;
        self.keys = snapshot.keys;
        self.anchor = snapshot.anchor;
        self.place(snapshot.cursor);
        self.history.group = None;
    }

    /// Runs `change` as one undo step, whatever edits it is made of.
    pub fn step(&mut self, change: impl FnOnce(&mut Self)) {
        self.edit(None, change);
    }

    /// Replaces the text of `line`, keeping its key, and drops the
    /// selection. The cursor is kept, within the new text.
    pub fn set_line(&mut self, line: usize, text: String) {
        self.edit(None, |b| {
            b.lines[line] = text;
            b.anchor = None;
            b.place(b.cursor);
        });
    }

    /// Replaces the lines from `start` with `(key, text)` pairs, each
    /// line keeping the key it is given, so links follow their
    /// paragraph when lines are reordered. As part of a [`Self::step`],
    /// the whole reorder is one undo step.
    pub fn set_lines_with_keys(&mut self, start: usize, lines: Vec<(ParagraphKey, String)>) {
        for (i, (key, text)) in lines.into_iter().enumerate() {
            self.keys[start + i] = key;
            self.lines[start + i] = text;
        }
        self.anchor = None;
        self.place(self.cursor);
    }

    /// Inserts a line with `text` and a new key before line `at`.
    pub fn insert_line(&mut self, at: usize, text: String) {
        self.edit(None, |b| {
            let key = b.fresh_key();
            b.lines.insert(at, text);
            b.keys.insert(at, key);
            b.anchor = None;
            b.place(b.cursor);
        });
    }

    /// Removes `line`, unless it is the only one; its key resolves to the
    /// line before it (or after, for the first line) from then on.
    pub fn remove_line(&mut self, line: usize) {
        if self.lines.len() < 2 {
            return;
        }
        self.edit(None, |b| {
            b.lines.remove(line);
            let gone = b.keys.remove(line);
            let into = b.keys[line.saturating_sub(1)];
            b.merge_keys(vec![gone], into);
            b.anchor = None;
            b.place(b.cursor);
        });
    }

    /// The buffer as it is now, to [`Self::roll_back`] to if an edit
    /// turns out not to be allowed.
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            snapshot: self.snapshot(),
            next_key: self.next_key,
            merged: self.merged.clone(),
            preferred_col: self.preferred_col,
            undo_len: self.history.undo.len(),
            redo: self.history.redo.clone(),
            group: self.history.group,
        }
    }

    /// Puts the text, cursor and history back as they were at
    /// `checkpoint`, as if the edits since never happened.
    pub fn roll_back(&mut self, checkpoint: Checkpoint) {
        self.restore(checkpoint.snapshot);
        self.next_key = checkpoint.next_key;
        self.merged = checkpoint.merged;
        self.preferred_col = checkpoint.preferred_col;
        self.history.undo.truncate(checkpoint.undo_len);
        self.history.redo = checkpoint.redo;
        self.history.group = checkpoint.group;
    }

    /// Replaces the text of `line` outside the history: undo neither
    /// records nor reverts it. For text the program keeps up to date
    /// itself.
    pub fn set_line_quietly(&mut self, line: usize, text: String) {
        self.lines[line] = text;
        self.place(self.cursor);
    }

    /// Replaces the lines from `start` on with `lines` (at least one)
    /// outside the history. Lines keep their keys by position; extra ones
    /// get new keys, and the keys of lines gone resolve to the last one
    /// left.
    pub fn replace_lines_quietly(&mut self, start: usize, mut lines: Vec<String>) {
        if lines.is_empty() {
            lines.push(String::new());
        }
        let old = self.lines.len() - start;
        if lines.len() < old {
            let gone = self.keys.drain(start + lines.len()..).collect();
            self.merge_keys(gone, self.keys[start + lines.len() - 1]);
        }
        for _ in old..lines.len() {
            let key = self.fresh_key();
            self.keys.push(key);
        }
        self.lines.truncate(start);
        self.lines.extend(lines);
        self.anchor = None;
        self.place(self.cursor);
    }

    /// Inserts a line with `text` and a new key before line `at`, outside
    /// the history, which it clears: older steps would not fit.
    pub fn insert_line_quietly(&mut self, at: usize, text: String) {
        let key = self.fresh_key();
        self.lines.insert(at, text);
        self.keys.insert(at, key);
        self.shift_cursor(at, 1);
        self.clear_history();
    }

    /// Removes `line` (not the only one) outside the history, which it
    /// clears; its key resolves to the line before it.
    pub fn remove_line_quietly(&mut self, line: usize) {
        if self.lines.len() < 2 {
            return;
        }
        self.lines.remove(line);
        let gone = self.keys.remove(line);
        let into = self.keys[line.saturating_sub(1)];
        self.merge_keys(vec![gone], into);
        self.shift_cursor(line + 1, -1);
        self.clear_history();
    }

    /// Moves the cursor (and the selection's start) down `by` lines if
    /// it is at or below `from`, as when lines are added or taken above.
    fn shift_cursor(&mut self, from: usize, by: isize) {
        let shift = |c: Cursor| match c.line >= from {
            true => Cursor {
                line: c.line.saturating_add_signed(by),
                col: c.col,
            },
            false => c,
        };
        self.anchor = self.anchor.map(shift);
        let cursor = shift(self.cursor);
        self.place(cursor);
    }

    /// Forgets every undo and redo step.
    pub fn clear_history(&mut self) {
        self.history.undo.clear();
        self.history.redo.clear();
        self.history.group = None;
    }

    /// Reverts the last edit, putting the cursor where it was before it.
    /// Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.history.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.history.redo.push(current);
        self.restore(snapshot);
        true
    }

    /// Reapplies the last undone edit. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.history.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.history.undo.push(current);
        self.restore(snapshot);
        true
    }

    /// Deletes the text from `start` to `end` (start first). The keys of
    /// the removed lines resolve to the joined line.
    fn delete_range(&mut self, start: Cursor, end: Cursor) {
        let tail = char_slice(&self.lines[end.line], end.col, usize::MAX).to_owned();
        let head_end = byte_index(&self.lines[start.line], start.col);
        self.lines[start.line].truncate(head_end);
        self.lines[start.line].push_str(&tail);
        if end.line > start.line {
            self.lines.drain(start.line + 1..=end.line);
            let removed = self.keys.drain(start.line + 1..=end.line).collect();
            self.merge_keys(removed, self.keys[start.line]);
        }
        self.anchor = None;
        self.place(start);
    }

    /// Applies one editing command. `Up`/`Down` move by whole lines; use
    /// [`crate::Page::apply`] to move by wrapped rows.
    pub fn apply(&mut self, command: EditCommand) {
        self.apply_and(command, |_| {});
    }

    /// Applies `command` like [`Self::apply`]; if it edits the text, runs
    /// `then` afterwards as part of the same undo step.
    pub fn apply_and(&mut self, command: EditCommand, then: impl FnOnce(&mut Self)) {
        match command {
            EditCommand::Insert(text) => self.insert_and(&text, then),
            EditCommand::Newline => self.edit(None, |b| {
                b.remove_selection();
                b.split_line();
                then(b);
            }),
            EditCommand::Backspace => {
                let group = self.selection().is_none().then_some(Group::Backspace);
                self.edit(group, |b| {
                    if !b.remove_selection() {
                        b.delete_back();
                    }
                    then(b);
                });
            }
            EditCommand::Delete => {
                let group = self.selection().is_none().then_some(Group::Delete);
                self.edit(group, |b| {
                    if !b.remove_selection() {
                        b.delete_forward();
                    }
                    then(b);
                });
            }
            EditCommand::NextCell
            | EditCommand::PreviousCell
            | EditCommand::ToggleCheck
            | EditCommand::SortChecks => {}
            EditCommand::Replace(c, n) => {
                let Cursor { line, col } = self.cursor;
                if n == 0 || col + n > self.line_len(line) {
                    return;
                }
                self.edit(None, |b| {
                    b.delete_range(Cursor { line, col }, Cursor { line, col: col + n });
                    b.anchor = None;
                    b.place(Cursor { line, col });
                    b.insert_inline(&c.to_string().repeat(n));
                    b.place(Cursor {
                        line,
                        col: col + n - 1,
                    });
                    then(b);
                });
            }
            EditCommand::Undo => {
                self.undo();
            }
            EditCommand::Redo => {
                self.redo();
            }
            EditCommand::Move(motion) => {
                self.history.group = None;
                // With a selection, Left and Right go to its edges.
                match (self.selection(), motion) {
                    (Some((start, _)), Motion::Left) => self.set_cursor(start),
                    (Some((_, end)), Motion::Right) => self.set_cursor(end),
                    _ => {
                        self.anchor = None;
                        self.motion(motion);
                    }
                }
            }
            EditCommand::Select(motion) => {
                self.history.group = None;
                self.anchor.get_or_insert(self.cursor);
                self.motion(motion);
            }
            EditCommand::SelectAll => self.select_all(),
        }
    }

    /// Moves the cursor by `motion`, leaving the selection anchor alone.
    fn motion(&mut self, motion: Motion) {
        match motion {
            Motion::Left => self.move_left(),
            Motion::Right => self.move_right(),
            Motion::Up => self.move_vertical(-1),
            Motion::Down => self.move_vertical(1),
            Motion::WordLeft => self.place(self.word_left()),
            Motion::WordRight => self.place(self.word_right()),
            Motion::NextWord => self.place(self.next_word()),
            Motion::LineStart => self.place(Cursor {
                col: 0,
                ..self.cursor
            }),
            Motion::LineEnd => self.place(Cursor {
                col: usize::MAX,
                ..self.cursor
            }),
            Motion::Start => self.place(Cursor::default()),
            Motion::End => self.place(Cursor {
                line: self.lines.len() - 1,
                col: usize::MAX,
            }),
        }
    }

    /// Inserts `text` at the cursor, replacing the selection. Embedded
    /// newlines split lines.
    pub fn insert(&mut self, text: &str) {
        self.insert_and(text, |_| {});
    }

    /// Inserts `text` like [`Self::insert`], then runs `then` as part of
    /// the same undo step.
    pub fn insert_and(&mut self, text: &str, then: impl FnOnce(&mut Self)) {
        let group = Group::typing(text).filter(|_| self.selection().is_none());
        self.edit(group, |b| {
            b.remove_selection();
            let mut pieces = text.split('\n');
            if let Some(first) = pieces.next() {
                b.insert_inline(first.strip_suffix('\r').unwrap_or(first));
            }
            for piece in pieces {
                b.split_line();
                b.insert_inline(piece.strip_suffix('\r').unwrap_or(piece));
            }
            then(b);
        });
    }

    /// Splits the current line at the cursor. The line's key stays with
    /// the text before the cursor, unless the cursor is at column 0 of a
    /// paragraph, in which case the whole paragraph (and its key) moves
    /// down. The title (line 0) always keeps its key.
    pub fn newline(&mut self) {
        self.edit(None, Self::split_line);
    }

    fn split_line(&mut self) {
        let Cursor { line, col } = self.cursor;
        let at = byte_index(&self.lines[line], col);
        let rest = self.lines[line].split_off(at);
        let fresh = self.fresh_key();
        let key = if col == 0 && line > 0 {
            std::mem::replace(&mut self.keys[line], fresh)
        } else {
            fresh
        };
        self.lines.insert(line + 1, rest);
        self.keys.insert(line + 1, key);
        self.anchor = None;
        self.place(Cursor {
            line: line + 1,
            col: 0,
        });
    }

    /// Deletes the character before the cursor, joining lines at column 0.
    pub fn backspace(&mut self) {
        self.edit(Some(Group::Backspace), Self::delete_back);
    }

    fn delete_back(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            self.delete_range(Cursor { line, col: col - 1 }, self.cursor);
        } else if line > 0 {
            let join_col = self.line_len(line - 1);
            self.join_with_next(line - 1);
            self.anchor = None;
            self.place(Cursor {
                line: line - 1,
                col: join_col,
            });
        }
    }

    /// Deletes the character after the cursor, joining lines at line end.
    pub fn delete(&mut self) {
        self.edit(Some(Group::Delete), Self::delete_forward);
    }

    fn delete_forward(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.line_len(line) {
            self.delete_range(self.cursor, Cursor { line, col: col + 1 });
        } else if line + 1 < self.lines.len() {
            self.join_with_next(line);
        }
    }

    /// Appends line `line + 1` to `line`; the next line's key resolves to
    /// `line` from then on.
    fn join_with_next(&mut self, line: usize) {
        let next = self.lines.remove(line + 1);
        let next_key = self.keys.remove(line + 1);
        self.lines[line].push_str(&next);
        self.merge_keys(vec![next_key], self.keys[line]);
    }

    fn insert_inline(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Cursor { line, col } = self.cursor;
        let at = byte_index(&self.lines[line], col);
        self.lines[line].insert_str(at, text);
        self.set_cursor(Cursor {
            line,
            col: col + text.chars().count(),
        });
    }

    fn move_left(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col > 0 {
            self.place(Cursor { line, col: col - 1 });
        } else if line > 0 {
            self.place(Cursor {
                line: line - 1,
                col: self.line_len(line - 1),
            });
        }
    }

    fn move_right(&mut self) {
        let Cursor { line, col } = self.cursor;
        if col < self.line_len(line) {
            self.place(Cursor { line, col: col + 1 });
        } else if line + 1 < self.lines.len() {
            self.place(Cursor {
                line: line + 1,
                col: 0,
            });
        }
    }

    /// Start of the word before the cursor (or the end of the previous
    /// line, from column 0).
    fn word_left(&self) -> Cursor {
        let Cursor { line, col } = self.cursor;
        if col == 0 {
            return if line > 0 {
                Cursor {
                    line: line - 1,
                    col: self.line_len(line - 1),
                }
            } else {
                self.cursor
            };
        }
        let chars: Vec<char> = self.lines[line].chars().collect();
        let mut i = col;
        while i > 0 && !is_word(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(chars[i - 1]) {
            i -= 1;
        }
        Cursor { line, col: i }
    }

    /// End of the word after the cursor (or the start of the next line,
    /// from the end of a line).
    fn word_right(&self) -> Cursor {
        let Cursor { line, col } = self.cursor;
        let chars: Vec<char> = self.lines[line].chars().collect();
        if col >= chars.len() {
            return if line + 1 < self.lines.len() {
                Cursor {
                    line: line + 1,
                    col: 0,
                }
            } else {
                self.cursor
            };
        }
        let mut i = col;
        while i < chars.len() && !is_word(chars[i]) {
            i += 1;
        }
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
        Cursor { line, col: i }
    }

    /// The start of the next word: past the rest of this one and the gap
    /// after it, onto the next line if this one has no more words.
    fn next_word(&self) -> Cursor {
        let Cursor { mut line, col } = self.cursor;
        let chars: Vec<char> = self.lines[line].chars().collect();
        let mut i = col;
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
        loop {
            let chars: Vec<char> = self.lines[line].chars().collect();
            while i < chars.len() && !is_word(chars[i]) {
                i += 1;
            }
            if i < chars.len() || line + 1 >= self.lines.len() {
                return Cursor { line, col: i };
            }
            line += 1;
            i = 0;
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let Some(line) = self.cursor.line.checked_add_signed(delta) else {
            return;
        };
        if line >= self.lines.len() {
            return;
        }
        let preferred = self.preferred_col;
        self.cursor = Cursor {
            line,
            col: preferred.min(self.line_len(line)),
        };
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Words, spaces and other characters, for double-click selection.
fn char_class(c: char) -> u8 {
    if is_word(c) {
        0
    } else if c.is_whitespace() {
        1
    } else {
        2
    }
}

/// The chars of `s` from column `start` to `end` (clamped).
fn char_slice(s: &str, start: usize, end: usize) -> &str {
    &s[byte_index(s, start)..byte_index(s, end.max(start))]
}

/// Byte offset of the `col`-th char in `s` (or `s.len()` past the end).
fn byte_index(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, col: usize) -> Cursor {
        Cursor { line, col }
    }

    #[test]
    fn new_buffer_is_one_empty_line() {
        let buf = TextBuffer::new();
        assert_eq!(buf.text(), "");
        assert_eq!(buf.line_count(), 1);
        assert_eq!(buf.cursor(), at(0, 0));
        assert_eq!(TextBuffer::from_lines(vec![]).line_count(), 1);
    }

    #[test]
    fn typing_inserts_at_cursor() {
        let mut buf = TextBuffer::new();
        buf.apply(EditCommand::Insert("helo".into()));
        buf.apply(EditCommand::Move(Motion::Left));
        buf.apply(EditCommand::Insert("l".into()));
        assert_eq!(buf.text(), "hello");
        assert_eq!(buf.cursor(), at(0, 4));
    }

    #[test]
    fn newline_splits_line() {
        let mut buf = TextBuffer::from_text("helloworld");
        buf.set_cursor(at(0, 5));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["hello", "world"]);
        assert_eq!(buf.cursor(), at(1, 0));
    }

    #[test]
    fn insert_with_newlines_splits_lines() {
        let mut buf = TextBuffer::from_text("ad");
        buf.set_cursor(at(0, 1));
        buf.insert("b\r\nc");
        assert_eq!(buf.lines(), ["ab", "cd"]);
        assert_eq!(buf.cursor(), at(1, 1));
    }

    #[test]
    fn backspace_removes_char_and_joins_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(1, 0));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "abcd");
        assert_eq!(buf.cursor(), at(0, 2));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "acd");
        assert_eq!(buf.cursor(), at(0, 1));
    }

    #[test]
    fn backspace_at_origin_is_noop() {
        let mut buf = TextBuffer::from_text("x");
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "x");
        assert_eq!(buf.cursor(), at(0, 0));
    }

    #[test]
    fn delete_removes_char_and_joins_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "a\ncd");
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "acd");
        assert_eq!(buf.cursor(), at(0, 1));
    }

    #[test]
    fn delete_at_end_is_noop() {
        let mut buf = TextBuffer::from_text("x");
        buf.apply(EditCommand::Move(Motion::LineEnd));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "x");
    }

    #[test]
    fn horizontal_movement_wraps_across_lines() {
        let mut buf = TextBuffer::from_text("ab\ncd");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::Move(Motion::Right));
        assert_eq!(buf.cursor(), at(1, 0));
        buf.apply(EditCommand::Move(Motion::Left));
        assert_eq!(buf.cursor(), at(0, 2));
    }

    #[test]
    fn movement_stops_at_buffer_edges() {
        let mut buf = TextBuffer::from_text("ab");
        buf.apply(EditCommand::Move(Motion::Left));
        buf.apply(EditCommand::Move(Motion::Up));
        assert_eq!(buf.cursor(), at(0, 0));
        buf.apply(EditCommand::Move(Motion::LineEnd));
        buf.apply(EditCommand::Move(Motion::Right));
        buf.apply(EditCommand::Move(Motion::Down));
        assert_eq!(buf.cursor(), at(0, 2));
    }

    #[test]
    fn vertical_movement_remembers_preferred_column() {
        let mut buf = TextBuffer::from_text("long line\nab\nanother line");
        buf.set_cursor(at(0, 7));
        buf.apply(EditCommand::Move(Motion::Down));
        assert_eq!(buf.cursor(), at(1, 2));
        buf.apply(EditCommand::Move(Motion::Down));
        assert_eq!(buf.cursor(), at(2, 7));
    }

    #[test]
    fn home_and_end() {
        let mut buf = TextBuffer::from_text("hello");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::Move(Motion::LineEnd));
        assert_eq!(buf.cursor(), at(0, 5));
        buf.apply(EditCommand::Move(Motion::LineStart));
        assert_eq!(buf.cursor(), at(0, 0));
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        let mut buf = TextBuffer::from_text("héllo");
        buf.set_cursor(at(0, 2));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "hllo");
        buf.apply(EditCommand::Insert("é".into()));
        buf.apply(EditCommand::Insert("✓".into()));
        assert_eq!(buf.text(), "hé✓llo");
        assert_eq!(buf.cursor(), at(0, 3));
    }

    #[test]
    fn set_cursor_clamps_to_contents() {
        let mut buf = TextBuffer::from_text("ab\nc");
        buf.set_cursor(at(9, 9));
        assert_eq!(buf.cursor(), at(1, 1));
    }

    #[test]
    fn keys_stay_with_text_before_a_split() {
        let mut buf = TextBuffer::from_text("title\nparagraph");
        let key = buf.key(1);
        buf.set_cursor(at(1, 4));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["title", "para", "graph"]);
        assert_eq!(buf.line_of(key), Some(1));
        assert_ne!(buf.key(2), key);
    }

    #[test]
    fn keys_move_down_when_splitting_at_line_start() {
        let mut buf = TextBuffer::from_text("title\nparagraph");
        let (title, key) = (buf.key(0), buf.key(1));
        buf.set_cursor(at(1, 0));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["title", "", "paragraph"]);
        assert_eq!(buf.line_of(key), Some(2));
        buf.set_cursor(at(0, 0));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.line_of(title), Some(0), "the title keeps its key");
    }

    #[test]
    fn joined_keys_resolve_to_the_joined_line() {
        let mut buf = TextBuffer::from_text("a\nb\nc");
        let (b, c) = (buf.key(1), buf.key(2));
        buf.set_cursor(at(2, 0));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.lines(), ["a", "bc"]);
        assert_eq!(buf.line_of(c), Some(1));

        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.lines(), ["abc"]);
        assert_eq!((buf.line_of(b), buf.line_of(c)), (Some(0), Some(0)));
    }

    #[test]
    fn shift_movement_selects_and_typing_replaces() {
        let mut buf = TextBuffer::from_text("hello world");
        buf.apply(EditCommand::Select(Motion::WordRight));
        assert_eq!(buf.selected_text().as_deref(), Some("hello"));
        buf.apply(EditCommand::Insert("goodbye".into()));
        assert_eq!(buf.text(), "goodbye world");
        assert_eq!(buf.selection(), None);
    }

    #[test]
    fn next_word_goes_to_the_start_of_the_next_word_across_lines() {
        let mut buf = TextBuffer::from_text("one, two\n  three");
        buf.apply(EditCommand::Move(Motion::NextWord));
        assert_eq!(buf.cursor(), at(0, 5));
        buf.apply(EditCommand::Move(Motion::NextWord));
        assert_eq!(buf.cursor(), at(1, 2), "past the line end and indent");
        buf.apply(EditCommand::Move(Motion::NextWord));
        assert_eq!(buf.cursor(), at(1, 7), "the end of the last word");
    }

    #[test]
    fn selection_spans_lines_and_deletes_with_backspace() {
        let mut buf = TextBuffer::from_text("ab\ncd\nef");
        let e = buf.key(2);
        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Select(Motion::Down));
        buf.apply(EditCommand::Select(Motion::Down));
        assert_eq!(buf.selected_text().as_deref(), Some("b\ncd\ne"));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.text(), "af");
        assert_eq!(buf.cursor(), at(0, 1));
        assert_eq!(buf.line_of(e), Some(0), "joined lines keep their keys");
    }

    #[test]
    fn selecting_backwards_orders_the_range() {
        let mut buf = TextBuffer::from_text("abcd");
        buf.set_cursor(at(0, 3));
        buf.apply(EditCommand::Select(Motion::Left));
        buf.apply(EditCommand::Select(Motion::Left));
        assert_eq!(buf.selection(), Some((at(0, 1), at(0, 3))));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "ad");
    }

    #[test]
    fn plain_movement_collapses_the_selection_to_its_edge() {
        let mut buf = TextBuffer::from_text("abcd");
        buf.set_cursor(at(0, 1));
        buf.apply(EditCommand::Select(Motion::Right));
        buf.apply(EditCommand::Select(Motion::Right));
        buf.apply(EditCommand::Move(Motion::Left));
        assert_eq!((buf.cursor(), buf.selection()), (at(0, 1), None));
        buf.apply(EditCommand::Select(Motion::LineEnd));
        buf.apply(EditCommand::Move(Motion::Right));
        assert_eq!((buf.cursor(), buf.selection()), (at(0, 4), None));
    }

    #[test]
    fn select_all_and_newline_replace_everything() {
        let mut buf = TextBuffer::from_text("a\nb");
        buf.apply(EditCommand::SelectAll);
        assert_eq!(buf.selected_text().as_deref(), Some("a\nb"));
        buf.apply(EditCommand::Newline);
        assert_eq!(buf.lines(), ["", ""]);
    }

    #[test]
    fn word_motions_skip_punctuation_and_cross_lines() {
        let mut buf = TextBuffer::from_text("one, two\nthree");
        buf.apply(EditCommand::Move(Motion::WordRight));
        assert_eq!(buf.cursor(), at(0, 3));
        buf.apply(EditCommand::Move(Motion::WordRight));
        assert_eq!(buf.cursor(), at(0, 8));
        buf.apply(EditCommand::Move(Motion::WordRight));
        assert_eq!(buf.cursor(), at(1, 0));
        buf.apply(EditCommand::Move(Motion::WordLeft));
        assert_eq!(buf.cursor(), at(0, 8));
        buf.apply(EditCommand::Move(Motion::WordLeft));
        assert_eq!(buf.cursor(), at(0, 5));
        buf.apply(EditCommand::Move(Motion::End));
        assert_eq!(buf.cursor(), at(1, 5));
        buf.apply(EditCommand::Move(Motion::Start));
        assert_eq!(buf.cursor(), at(0, 0));
    }

    #[test]
    fn double_click_selects_a_word() {
        let mut buf = TextBuffer::from_text("say héllo, world");
        buf.select_word(at(0, 6));
        assert_eq!(buf.selected_text().as_deref(), Some("héllo"));
        buf.select_word(at(0, 9));
        assert_eq!(buf.selected_text().as_deref(), Some(","));
    }

    fn typed(text: &str) -> TextBuffer {
        let mut buf = TextBuffer::new();
        for c in text.chars() {
            match c {
                '\n' => buf.apply(EditCommand::Newline),
                c => buf.apply(EditCommand::Insert(c.to_string())),
            }
        }
        buf
    }

    #[test]
    fn undo_removes_typing_a_word_at_a_time() {
        let mut buf = typed("hello big world");
        buf.apply(EditCommand::Undo);
        assert_eq!(buf.text(), "hello big ");
        buf.apply(EditCommand::Undo);
        assert_eq!(buf.text(), "hello ");
        buf.apply(EditCommand::Undo);
        assert_eq!(buf.text(), "");
        assert!(!buf.undo(), "nothing is left to undo");
    }

    #[test]
    fn redo_reapplies_undone_edits_until_a_new_edit() {
        let mut buf = typed("one two");
        buf.undo();
        buf.undo();
        buf.apply(EditCommand::Redo);
        assert_eq!(buf.text(), "one ");
        assert_eq!(buf.cursor(), at(0, 4));
        buf.redo();
        assert_eq!(buf.text(), "one two");
        assert!(!buf.redo());
        buf.undo();
        buf.insert("x");
        assert!(!buf.redo(), "a new edit drops the redo steps");
        assert_eq!(buf.text(), "one x");
    }

    #[test]
    fn moving_the_cursor_starts_a_new_step() {
        let mut buf = typed("ab");
        buf.apply(EditCommand::Move(Motion::Left));
        buf.insert("c");
        buf.undo();
        assert_eq!(buf.text(), "ab");
        assert_eq!(buf.cursor(), at(0, 1), "the cursor goes back too");
    }

    #[test]
    fn runs_of_backspace_undo_together() {
        let mut buf = typed("abc def");
        buf.apply(EditCommand::Move(Motion::End));
        for _ in 0..3 {
            buf.apply(EditCommand::Backspace);
        }
        buf.apply(EditCommand::Move(Motion::Start));
        buf.apply(EditCommand::Delete);
        assert_eq!(buf.text(), "bc ");
        buf.undo();
        assert_eq!(buf.text(), "abc ");
        buf.undo();
        assert_eq!(buf.text(), "abc def");
    }

    #[test]
    fn edits_that_change_nothing_are_not_steps() {
        let mut buf = TextBuffer::from_text("x");
        buf.apply(EditCommand::Backspace);
        buf.apply(EditCommand::Move(Motion::End));
        buf.apply(EditCommand::Delete);
        assert!(!buf.undo());
    }

    #[test]
    fn a_paste_and_a_selection_edit_are_single_steps() {
        let mut buf = typed("ab");
        buf.insert("one\ntwo");
        buf.apply(EditCommand::SelectAll);
        buf.insert("z");
        buf.insert("y");
        buf.undo();
        assert_eq!(buf.text(), "z");
        buf.undo();
        assert_eq!(buf.text(), "abone\ntwo");
        assert_eq!(buf.selection(), Some((at(0, 0), at(1, 3))));
        buf.undo();
        assert_eq!(buf.text(), "ab");
    }

    #[test]
    fn keys_come_back_with_an_undone_join() {
        let mut buf = TextBuffer::from_text("a\nb\nc");
        let b = buf.key(1);
        buf.set_cursor(at(2, 0));
        buf.apply(EditCommand::Backspace);
        buf.set_cursor(at(1, 0));
        buf.apply(EditCommand::Backspace);
        assert_eq!(buf.line_of(b), Some(0));
        buf.undo();
        buf.undo();
        assert_eq!(buf.text(), "a\nb\nc");
        assert_eq!(buf.line_of(b), Some(1), "the key names its own line again");
        buf.redo();
        assert_eq!(buf.line_of(b), Some(1));
        buf.redo();
        assert_eq!(buf.line_of(b), Some(0));
    }

    #[test]
    fn history_is_capped() {
        let mut buf = TextBuffer::new();
        for _ in 0..MAX_UNDO_STEPS + 10 {
            buf.insert("ab");
        }
        let mut steps = 0;
        while buf.undo() {
            steps += 1;
        }
        assert_eq!(steps, MAX_UNDO_STEPS);

        let mut big = TextBuffer::new();
        let chunk = "x".repeat(MAX_UNDO_BYTES / 4);
        for _ in 0..8 {
            big.insert(&chunk);
        }
        assert!(big.history.bytes() <= MAX_UNDO_BYTES);
    }

    #[test]
    fn a_step_and_an_edit_with_a_follow_up_undo_at_once() {
        let mut buf = TextBuffer::from_text("a\nb");
        buf.step(|b| {
            b.set_line(1, "B".into());
            b.insert_line(2, "c".into());
        });
        assert_eq!(buf.text(), "a\nB\nc");
        buf.apply_and(EditCommand::Insert("x".into()), |b| {
            b.set_line(0, "z".into())
        });
        assert_eq!(buf.text(), "z\nB\nc");
        buf.undo();
        assert_eq!(buf.text(), "a\nB\nc");
        buf.undo();
        assert_eq!(buf.text(), "a\nb");
    }

    #[test]
    fn lines_keep_or_get_keys() {
        let mut buf = TextBuffer::from_text("a\nb\nc");
        let (b, c) = (buf.key(1), buf.key(2));
        buf.set_line(1, "bee".into());
        assert_eq!(buf.key(1), b);
        buf.insert_line(1, "new".into());
        assert_eq!(buf.line_of(b), Some(2));
        assert!(![b, c].contains(&buf.key(1)));
        buf.remove_line(2);
        assert_eq!(buf.text(), "a\nnew\nc");
        assert_eq!(
            buf.line_of(b),
            Some(1),
            "a removed line's key goes to the line before"
        );
        let mut one = TextBuffer::from_text("only");
        one.remove_line(0);
        assert_eq!(one.text(), "only");
    }
}
