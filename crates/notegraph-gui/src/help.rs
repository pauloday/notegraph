//! The help page: what the mouse and keys do, over the window until a
//! click or a key closes it. The command keys are listed with their
//! active chords (a `keys.<action>` override if there is one), so the
//! page always says what the keys do.

use notegraph_core::settings::{KeyBindings, Scripts};
use notegraph_core::Theme;

use crate::canvas::Canvas;
use crate::keymap::{key_for_command, COMMAND_KEYS, MENU_KEYS};
use crate::view::{border_width, draw_chars, truncate, Fonts, Metrics, Rect};

/// Space around the text, in pixels before scaling.
const PAD: f32 = 16.0;
/// The widest the page gets, in columns.
const MAX_COLUMNS: usize = 76;

/// The help page's sections: a heading, then lines of keys or gestures
/// and what they do. The command keys come from `keymap::COMMAND_KEYS`.
const SECTIONS: &[(&str, &[&str])] = &[
    (
        "Mouse:",
        &[
            "Right-click: the menu for what is under the pointer; type in it to find any command.",
            "Click the gutter beside a paragraph to link it to a note; click a section to expand it, its header links to edit or pin it.",
            "Double-click a note anywhere to open it in the main panel or map.",
            "Middle-drag in the editor to pan the map from where the note is.",
        ],
    ),
    (
        "Menus:",
        &[
            "Type to find a command, Up/Down or Ctrl+J/K and Left or Ctrl+H to choose, Enter to run, Esc to clear or close. Dialogs (pickers, the checklist, the switcher) take Ctrl+H/J as left/down too.",
        ],
    ),
    (
        "Editor keys:",
        &[
            "Ctrl+H: the main panel.",
            "Ctrl+J / Ctrl+K: next / previous section, or linked paragraph.",
            "Ctrl+C X V A S: copy, cut, paste, select all, save.",
            "Ctrl+Z / Ctrl+Y: undo / redo; Esc closes a section or leaves.",
            "Ctrl+Enter: tick or clear a checkbox (- [ ] task), or make the paragraph a task; with a selection over several paragraphs, make each of them a task.",
            "Ctrl+Shift+Enter: sort the list of checkboxes around the cursor by its text; again, back to the original order.",
            "Ctrl+D / Ctrl+Shift+D: the paragraph as its own note (linked / unlinked).",
            "Ctrl+T: the checklist, every checkbox in every note; Space ticks or clears the highlighted one, Enter opens its note at that paragraph, Esc closes.",
            "Log notes (+Log): click input file: (or Enter on it) to pick the file it reads, (n) session: to pick a session.",
            "File notes (+File): edit a file that already exists; input file: picks it.",
        ],
    ),
    (
        "Vim keys (vim: true in Settings; the cursor is a block, a bar inserting, a highlight selecting):",
        &[
            "h j k l, w b e, 0 ^ $, gg G: move, with a count before (3w).",
            "i a I A o O: insert; Esc back to normal.",
            "x X, D C s, r, p P, u: delete, change, replace, put, undo (Ctrl+Y redoes).",
            "d c y + motion, or dd cc yy: on whole paragraphs (3dd).",
            "v + motion, then y d c: select, copy, delete or change.",
            "/text ?text, n N: search forward or back and repeat; . is any character, * repeats, ^ $ anchor, \\ escapes; a capital makes it match case.",
        ],
    ),
    (
        "Settings:",
        &[
            "note_border, group_border, chrome_border: the border style of notes, groups and the chrome (panels, dialogs, scrollbars) — rounded, square or ornate.",
        ],
    ),
    (
        "Map:",
        &[
            "Drag to pan (free through empty space while you hold; releasing snaps back to a note), wheel or Ctrl+=/Ctrl+- to zoom; below 50% the overview (drag a note to move it), below 15% the group overview, below 10% the canvas overview (drag a group or its note to move the group, elsewhere to move the canvas: onto another's middle to swap, left or right to go beside it, top or bottom to go above or below). Linked canvases sit round this one; drag a note across a border to move it into that file.",
            "Click text or a link's label to type into it, a shared curve to cycle its links; Esc steps back out of the map.",
            "Arrows: select the next note that way; Shift+arrows pan; Enter types into the selected note.",
            "Shift-click a note to add or remove it from the selection; Shift-drag from empty space selects a rubber-band area; Ctrl+G selects every note in the group under the pointer; Esc clears the selection. Selected notes are dashed; dragging or deleting acts on them all.",
        ],
    ),
    (
        "Map vim keys:",
        &[
            "h j k l: select the note that way; H J K L pan; w b, gg G: next / previous, first / last note.",
            "] [: round the notes linked to the selected one; zz centre; + - zoom; zo overview or full size.",
            "/text ?text, n N: find a note by title as you type, and again.",
            "Enter: edit in normal mode; i a: insert; gd: open in the editor; o: new note under the pointer.",
            "m then h j k l: move the note on the grid (Enter when done); u (or Ctrl+Z) undo a move at this zoom; gp pin; dd delete (the selection, when there is one); : palette.",
            "Shift-click a note to add or remove it from the selection; Shift-drag from empty space selects a rubber-band area; Ctrl+Alt+G selects every note in the group under the pointer; Esc clears the selection.",
            "Right-click a note to color, pin (it stays put on screen) or delete it; a group to color, name, give a background or delete it; the background for +Note (under the pointer), +Group (overview), sizes and backgrounds.",
            "Ctrl+G the checklist (every checkbox in every note).",
            "A group's name sits on its border: click it to type a new one, Enter or Esc when done.",
            "Right-click a note to color, pin (it stays put on screen) or delete it; a group to color, name, give a background, set its kind (freeform, row, column, stack) or delete it; the background for +Note (under the pointer), +Group (overview), sizes and backgrounds.",
            "A group's name sits on its border: click it to type a new one, Enter or Esc when done. Its kind sets how its notes sit in the box (a row across the top, a column down the left, a stack piled at the top left) and its border's style.",
        ],
    ),
];

/// The help page's text: lines not indented are headings. The command
/// keys are listed with their active chords, from `keys`, then the
/// script shortcuts from `scripts`.
pub fn text(keys: &KeyBindings, scripts: &Scripts) -> String {
    let mut lines = vec!["Keys anywhere:".to_owned()];
    for command in COMMAND_KEYS {
        lines.push(format!(
            "  {}: {}.",
            key_for_command(&command.action, keys),
            command.does
        ));
    }
    lines.push(format!(
        "  {MENU_KEYS}: the menu for the cursor's place or the selected note."
    ));
    lines.push(
        "  Remap any of them in Settings: click a keys.* line, press the new chord.".to_owned(),
    );
    for script in scripts.iter() {
        lines.push(format!(
            "  {}: run {} with sh, the notes file's path as its argument.",
            script.chord, script.command
        ));
    }
    if !scripts.is_empty() {
        lines.push(
            "  Script shortcuts (Settings, + Script shortcut) run after the command keys above; scripts run with your own permissions.".to_owned(),
        );
    }
    for (heading, items) in SECTIONS {
        lines.push((*heading).to_owned());
        lines.extend(items.iter().map(|item| format!("  {item}")));
    }
    lines.join("\n")
}

/// The help text's rows wrapped at `columns`, each with whether it is a
/// heading. A wrapped line's further rows hang under its text.
pub fn wrapped(columns: usize, keys: &KeyBindings, scripts: &Scripts) -> Vec<(bool, String)> {
    let columns = columns.max(8);
    let mut rows = Vec::new();
    for line in text(keys, scripts).lines() {
        let heading = !line.starts_with(' ');
        if line.chars().count() <= columns {
            rows.push((heading, line.to_owned()));
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let hang = " ".repeat(indent + 2);
        let mut row = " ".repeat(indent);
        let mut empty = true;
        for word in line.split_whitespace() {
            let fits = row.chars().count() + 1 + word.chars().count() <= columns;
            if !empty && !fits {
                rows.push((heading, std::mem::replace(&mut row, hang.clone())));
                empty = true;
            }
            if !empty {
                row.push(' ');
            }
            row.push_str(word);
            empty = false;
        }
        rows.push((heading, row));
    }
    rows
}

/// The help page, scrolled `scroll` lines down, listing the keys with
/// their active chords and the script shortcuts.
#[derive(Debug, Clone, Default)]
pub struct Help {
    scroll: usize,
    keys: KeyBindings,
    scripts: Scripts,
}

impl Help {
    /// The page with the active keybindings `keys`.
    pub fn with_keys(mut self, keys: KeyBindings) -> Self {
        self.keys = keys;
        self
    }

    /// The page with the script shortcuts `scripts`.
    pub fn with_scripts(mut self, scripts: Scripts) -> Self {
        self.scripts = scripts;
        self
    }

    /// The rows shown in a page as wide as the window allows.
    fn rows(&self, width: f32, m: &Metrics) -> Vec<(bool, String)> {
        let fit = ((width - 2.0 * m.px(PAD)) / m.advance()).max(1.0) as usize;
        wrapped(fit.min(MAX_COLUMNS), &self.keys, &self.scripts)
    }

    /// The page's box in a `width`×`height` window: centred, as large as
    /// the text or the window allows.
    pub fn frame(&self, width: f32, height: f32, m: &Metrics) -> Rect {
        let pad = m.px(PAD);
        let rows = self.rows(width, m);
        let columns = rows
            .iter()
            .map(|(_, r)| r.chars().count())
            .max()
            .unwrap_or(0);
        let w = (columns as f32 * m.advance() + 2.0 * pad).min(width);
        let h = (rows.len() as f32 * m.line_height() + 2.0 * pad).min(height);
        Rect {
            x: ((width - w) / 2.0).round(),
            y: ((height - h) / 2.0).round(),
            w,
            h,
        }
    }

    /// Scrolls by `lines` (negative up), within the page as shown in a
    /// `width`×`height` window.
    pub fn scroll(&mut self, lines: isize, (width, height): (f32, f32), m: &Metrics) {
        let frame = self.frame(width, height, m);
        let shown = ((frame.h - 2.0 * m.px(PAD)) / m.line_height()).max(1.0) as usize;
        let most = self.rows(width, m).len().saturating_sub(shown);
        self.scroll = self.scroll.saturating_add_signed(lines).min(most);
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        m: &Metrics,
        theme: &Theme,
        (width, height): (f32, f32),
    ) {
        let r = self.frame(width, height, m);
        r.fill(canvas, theme.background.0);
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        canvas.stroke_border(
            (x, y, w, h),
            border_width(m) as i32,
            m.borders().chrome,
            theme.border.0,
        );
        let pad = m.px(PAD);
        let max = ((r.w - 2.0 * pad) / m.advance()).max(1.0) as usize;
        let inner = Rect {
            x: r.x + pad,
            y: r.y + pad,
            w: r.w - 2.0 * pad,
            h: r.h - 2.0 * pad,
        };
        inner.clip(canvas);
        for (i, (heading, line)) in self
            .rows(width, m)
            .into_iter()
            .skip(self.scroll)
            .enumerate()
        {
            let top = inner.y + i as f32 * m.line_height();
            if top > inner.bottom() {
                break;
            }
            let (font, color) = if heading {
                (fonts.title(), theme.info.0)
            } else {
                (&mut fonts.regular, theme.text.0)
            };
            draw_chars(canvas, font, m, &truncate(&line, max), inner.x, top, color);
        }
        canvas.reset_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_fits_its_text_or_the_window_and_scrolls_within_it() {
        let m = crate::view::test_metrics();
        let keys = KeyBindings::default();
        let scripts = Scripts::default();
        let help = Help::default();
        let big = help.frame(2000.0, 2400.0, &m);
        let rows = wrapped(MAX_COLUMNS, &keys, &scripts).len() as f32;
        assert!((big.h - rows * m.line_height() - 2.0 * m.px(PAD)).abs() < 0.5);
        assert!(big.w <= MAX_COLUMNS as f32 * m.advance() + 2.0 * m.px(PAD) + 0.5);
        let small = help.frame(300.0, 200.0, &m);
        assert!(small.w <= 300.0 && small.h <= 200.0);
        assert!(small.x < m.advance() && small.y == 0.0, "wrapped to fit");
        let mut help = Help::default();
        help.scroll(1000, (300.0, 200.0), &m);
        let shown = ((200.0 - 2.0 * m.px(PAD)) / m.line_height()) as usize;
        let rows = help.rows(300.0, &m).len();
        assert_eq!(help.scroll, rows - shown, "stops at the end");
        help.scroll(-1000, (300.0, 200.0), &m);
        assert_eq!(help.scroll, 0);
    }

    #[test]
    fn the_text_wraps_to_a_narrow_panel_keeping_its_headings() {
        let keys = KeyBindings::default();
        let scripts = Scripts::default();
        let rows = wrapped(30, &keys, &scripts);
        assert!(
            rows.iter().all(|(_, r)| r.chars().count() <= 30),
            "{rows:?}"
        );
        assert!(rows.len() > text(&keys, &scripts).lines().count());
        assert_eq!(rows[0], (true, "Keys anywhere:".to_owned()));
        assert!(rows[1].1.starts_with("  F1"));
        let long = rows
            .iter()
            .position(|(_, r)| r.starts_with("  Ctrl+Shift+P"))
            .unwrap();
        assert!(rows[long + 1].1.starts_with("    "), "hangs under its text");
        assert!(wrapped(MAX_COLUMNS, &keys, &scripts)
            .iter()
            .all(|(_, r)| r.chars().count() <= MAX_COLUMNS));
        let words = |text: String| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let all: Vec<_> = rows.into_iter().flat_map(|(_, r)| words(r)).collect();
        assert_eq!(all, words(text(&keys, &scripts)), "no word lost");
        assert_eq!(
            wrapped(400, &keys, &scripts).len(),
            text(&keys, &scripts).lines().count()
        );
    }

    #[test]
    fn the_page_lists_every_command_key_the_menu_keys_and_the_scripts() {
        let keys = KeyBindings::default();
        let mut scripts = Scripts::default();
        scripts.set("backup", "Ctrl+Alt+B", "./b.sh").unwrap();
        let page = text(&keys, &scripts);
        for command in COMMAND_KEYS {
            assert!(page.contains(&format!("{}: {}", command.key, command.does)));
        }
        assert!(page.contains(MENU_KEYS));
        assert!(page.contains("keys.*"), "mentions remapping");
        assert!(
            page.contains("  Ctrl+Alt+B: run ./b.sh with sh"),
            "the script shortcut: {page}"
        );
        assert!(page.contains("after the command keys"), "the precedence");
        assert!(page.contains("your own permissions"), "the security note");
        for (_, key) in crate::keymap::EDIT_KEYS.iter().take(3) {
            let letter = key.trim_start_matches("Ctrl+");
            assert!(page.contains(letter), "{key}");
        }
        // An override is what the page shows.
        let mut keys = KeyBindings::default();
        assert!(keys.set("help", "ctrl+h"));
        let page = text(&keys, &Scripts::default());
        assert!(page.contains("  Ctrl+H: this help."), "{page}");
        assert!(!page.contains("  F1: this help."), "{page}");
        assert!(!page.contains("run "), "no scripts, no line");
    }
}
