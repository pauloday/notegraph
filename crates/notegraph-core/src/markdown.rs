//! The markdown a paragraph is drawn with: its block kind (heading, list
//! item or plain) and its runs of styled text.
//!
//! Notes are edited as raw text, so nothing here changes it: syntax
//! characters keep their place and are reported as runs of their own, for
//! a frontend to draw dimmed (or hide). Positions are `char` columns of
//! the paragraph, like everywhere else in the core.
//!
//! Supported, per paragraph (one line of a page):
//!
//! - headings `# ` to `#### ` (`#####` and deeper are plain text);
//! - list items: `- `, `* ` or `+ ` bullets and `1. ` or `1) ` numbers,
//!   after optional leading spaces; every [`LIST_INDENT`] of them nests
//!   the item one level deeper (see [`list_depth`]);
//! - checkboxes: a list item whose text starts `[ ] ` (open) or `[x] `
//!   (done; `[X]` too) is a task, its box part of the marker;
//! - emphasis anywhere: `**bold**` or `__bold__`, `*italic*` or
//!   `_italic_`, `***both***`, nested freely. An `_` inside a word
//!   (`snake_case`) is not emphasis.

use std::ops::Range;

/// The deepest heading level; more `#`s make plain text.
pub const MAX_HEADING: u8 = 4;

/// How a run of text is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl Style {
    /// This style with `other`'s attributes added.
    fn with(self, other: Style) -> Style {
        Style {
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            underline: self.underline || other.underline,
        }
    }

    /// The style of a heading's text at `level` (1 to [`MAX_HEADING`]).
    /// Each level has fewer or weaker cues than the one above: bold
    /// outranks underline, which outranks italic.
    pub fn heading(level: u8) -> Style {
        let (bold, italic, underline) = match level {
            1 => (true, false, true),
            2 => (true, false, false),
            3 => (false, false, true),
            _ => (false, true, false),
        };
        Style {
            bold,
            italic,
            underline,
        }
    }
}

/// The spaces one level of list nesting adds before an item's marker.
pub const LIST_INDENT: usize = 2;

/// How deeply a list item whose marker is at column `col` is nested:
/// 0 at the left edge, one more for every [`LIST_INDENT`] spaces.
pub fn list_depth(col: usize) -> usize {
    col / LIST_INDENT
}

/// Whether paragraph `text` is a list item (bulleted or numbered).
pub fn is_list_item(text: &str) -> bool {
    matches!(
        block(&text.chars().collect::<Vec<_>>()).0,
        Block::Bullet { .. } | Block::Numbered
    )
}

/// The level of paragraph `text` if it is a heading, with its text
/// after the `#`s and their space.
pub fn heading(text: &str) -> Option<(u8, &str)> {
    let hashes = text.chars().take_while(|&c| c == '#').count();
    let rest = text[hashes..].strip_prefix(' ')?;
    (1..=MAX_HEADING as usize)
        .contains(&hashes)
        .then_some((hashes as u8, rest))
}

/// What kind of block a paragraph is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Plain,
    /// A heading of level 1 to [`MAX_HEADING`].
    Heading(u8),
    /// A bulleted list item; `bullet` is the column of its `-`, `*` or
    /// `+`.
    Bullet {
        bullet: usize,
    },
    Numbered,
}

/// A stretch of a paragraph drawn one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub cols: Range<usize>,
    pub style: Style,
    /// Markdown syntax (a marker or emphasis delimiters) rather than text.
    pub syntax: bool,
}

/// A paragraph's markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paragraph {
    pub block: Block,
    /// Columns a wrapped row after the first is indented by, so it lines
    /// up with the text after a heading's or list item's marker.
    pub hang: usize,
    /// Runs covering the whole paragraph, in order.
    pub runs: Vec<Run>,
    /// The checkbox of a task list item.
    pub check: Option<Check>,
}

/// A list item's checkbox: `[ ]` or `[x]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    /// The column of its `[`.
    pub col: usize,
    pub checked: bool,
}

/// The checkbox at column `col` of `chars`, right after a list marker,
/// with the length it adds to the marker (its space included).
fn check(chars: &[char], col: usize) -> Option<(Check, usize)> {
    let checked = match chars.get(col..col + 3)? {
        ['[', ' ', ']'] => false,
        ['[', 'x' | 'X', ']'] => true,
        _ => return None,
    };
    let length = match chars.get(col + 3) {
        None => 3,
        Some(' ') => 4,
        Some(_) => return None,
    };
    Some((Check { col, checked }, length))
}

/// Parses paragraph `text`.
pub fn parse(text: &str) -> Paragraph {
    let chars: Vec<char> = text.chars().collect();
    let (block, mut marker) = block(&chars);
    let check = match block {
        Block::Bullet { .. } | Block::Numbered => check(&chars, marker),
        _ => None,
    };
    let check = check.map(|(check, length)| {
        marker += length;
        check
    });
    let base = match block {
        Block::Heading(level) => Style::heading(level),
        _ => Style::default(),
    };
    let mut runs = Vec::new();
    if marker > 0 {
        runs.push(Run {
            cols: 0..marker,
            style: Style::default(),
            syntax: true,
        });
    }
    inline(&chars, marker..chars.len(), base, &mut runs);
    Paragraph {
        block,
        hang: marker,
        runs,
        check,
    }
}

/// The emphasis runs of columns `cols` of `text` (a table cell, say) in
/// `style`, with no block markers.
pub fn inline_runs(text: &str, cols: Range<usize>, style: Style) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    let mut runs = Vec::new();
    inline(&chars, cols, style, &mut runs);
    runs
}

/// The paragraph's block kind and the length of its marker (with its
/// leading spaces and the space after it).
fn block(chars: &[char]) -> (Block, usize) {
    let hashes = chars.iter().take_while(|&&c| c == '#').count();
    if (1..=MAX_HEADING as usize).contains(&hashes) && chars.get(hashes) == Some(&' ') {
        return (Block::Heading(hashes as u8), hashes + 1);
    }
    let indent = chars.iter().take_while(|&&c| c == ' ').count();
    let rest = &chars[indent..];
    if matches!(rest, ['-' | '*' | '+', ' ', ..]) {
        return (Block::Bullet { bullet: indent }, indent + 2);
    }
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && matches!(rest[digits..], ['.' | ')', ' ', ..]) {
        return (Block::Numbered, indent + digits + 2);
    }
    (Block::Plain, 0)
}

/// Splits `range` of `chars` into runs in `style`, with emphasis.
fn inline(chars: &[char], range: Range<usize>, style: Style, runs: &mut Vec<Run>) {
    let mut text_start = range.start;
    let mut i = range.start;
    while i < range.end {
        let len = delimiter_len(chars, i, range.end);
        if len == 0 {
            i += 1;
            continue;
        }
        let Some(close) = emphasis_close(chars, i, len, range.end) else {
            // Not emphasis: the whole run of delimiters is text.
            i += len;
            continue;
        };
        push_text(runs, text_start..i, style);
        let syntax = |cols| Run {
            cols,
            style,
            syntax: true,
        };
        runs.push(syntax(i..i + len));
        let inner = style.with(Style {
            bold: len >= 2,
            italic: len != 2,
            underline: false,
        });
        inline(chars, i + len..close, inner, runs);
        runs.push(syntax(close..close + len));
        i = close + len;
        text_start = i;
    }
    push_text(runs, text_start..range.end, style);
}

fn push_text(runs: &mut Vec<Run>, cols: Range<usize>, style: Style) {
    if !cols.is_empty() {
        runs.push(Run {
            cols,
            style,
            syntax: false,
        });
    }
}

/// The length of the run of `*` or `_` starting at `i` (before `end`); 0
/// when there is none.
fn delimiter_len(chars: &[char], i: usize, end: usize) -> usize {
    match chars[i] {
        c @ ('*' | '_') => chars[i..end].iter().take_while(|&&d| d == c).count(),
        _ => 0,
    }
}

/// Where the emphasis opened by the `len` delimiters at `i` closes: the
/// start of the next run of exactly as many, before `end`. `None` when
/// they open nothing.
fn emphasis_close(chars: &[char], i: usize, len: usize, end: usize) -> Option<usize> {
    let c = chars[i];
    let next = *chars.get(i + len).filter(|_| i + len < end)?;
    let in_word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    if len > 3 || next.is_whitespace() || (c == '_' && in_word(i.checked_sub(1).map(|p| &chars[p])))
    {
        return None;
    }
    let mut j = i + len;
    while j < end {
        let run = if chars[j] == c {
            chars[j..end].iter().take_while(|&&d| d == c).count()
        } else {
            0
        };
        if run == 0 {
            j += 1;
            continue;
        }
        let after = chars.get(j + run).filter(|_| j + run <= end);
        let closes = run == len
            && j > i + len
            && !chars[j - 1].is_whitespace()
            && !(c == '_' && in_word(after));
        if closes {
            return Some(j);
        }
        j += run;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paragraph's runs as (text, style letters, syntax), with `b`,
    /// `i` and `u` for bold, italic and underline.
    fn runs(text: &str) -> Vec<(String, String, bool)> {
        let chars: Vec<char> = text.chars().collect();
        parse(text)
            .runs
            .into_iter()
            .map(|r| {
                let mut letters = String::new();
                for (on, letter) in [
                    (r.style.bold, 'b'),
                    (r.style.italic, 'i'),
                    (r.style.underline, 'u'),
                ] {
                    if on {
                        letters.push(letter);
                    }
                }
                (chars[r.cols].iter().collect(), letters, r.syntax)
            })
            .collect()
    }

    fn run(text: &str, style: &str, syntax: bool) -> (String, String, bool) {
        (text.to_owned(), style.to_owned(), syntax)
    }

    #[test]
    fn plain_text_is_one_run() {
        assert_eq!(runs("just text"), [run("just text", "", false)]);
        assert_eq!(runs(""), []);
        assert_eq!(parse("just text").block, Block::Plain);
    }

    #[test]
    fn emphasis_marks_bold_italic_and_both() {
        assert_eq!(
            runs("a **b** c"),
            [
                run("a ", "", false),
                run("**", "", true),
                run("b", "b", false),
                run("**", "", true),
                run(" c", "", false),
            ]
        );
        assert_eq!(runs("*i*")[1], run("i", "i", false));
        assert_eq!(runs("_i_")[1], run("i", "i", false));
        assert_eq!(runs("__b__")[1], run("b", "b", false));
        assert_eq!(runs("***bi***")[1], run("bi", "bi", false));
    }

    #[test]
    fn emphasis_nests() {
        assert_eq!(
            runs("**a *b* c**"),
            [
                run("**", "", true),
                run("a ", "b", false),
                run("*", "b", true),
                run("b", "bi", false),
                run("*", "b", true),
                run(" c", "b", false),
                run("**", "", true),
            ]
        );
    }

    #[test]
    fn unmatched_or_spaced_delimiters_are_text() {
        for text in ["a ** b", "**open", "a * b * c", "2*3", "****x****"] {
            let all = runs(text);
            assert!(
                all.iter().all(|r| !r.2 && r.1.is_empty()),
                "{text:?}: {all:?}"
            );
        }
        assert!(!runs("**a*")[0].2, "no half bold");
    }

    #[test]
    fn underscores_inside_words_are_not_emphasis() {
        assert_eq!(runs("snake_case_name"), [run("snake_case_name", "", false)]);
        assert_eq!(runs("a _b_ c")[2], run("b", "i", false));
    }

    #[test]
    fn headings_one_to_four_are_styled() {
        let heading = |text: &str| {
            let p = parse(text);
            (p.block, p.hang, runs(text))
        };
        assert_eq!(
            heading("# One"),
            (
                Block::Heading(1),
                2,
                vec![run("# ", "", true), run("One", "bu", false)]
            )
        );
        assert_eq!(heading("## Two").2[1], run("Two", "b", false));
        assert_eq!(heading("### Three").2[1], run("Three", "u", false));
        assert_eq!(heading("#### Four").2[1], run("Four", "i", false));
        assert_eq!(parse("##### Five").block, Block::Plain);
        assert_eq!(parse("#tag").block, Block::Plain, "needs a space");
        assert_eq!(heading("## a *b*").2[3], run("b", "bi", false));
    }

    #[test]
    fn list_items_have_a_marker_and_hang_under_their_text() {
        let bullet = parse("- item");
        assert_eq!(bullet.block, Block::Bullet { bullet: 0 });
        assert_eq!(bullet.hang, 2);
        assert_eq!(runs("- item")[0], run("- ", "", true));
        assert_eq!(parse("  * nested").block, Block::Bullet { bullet: 2 });
        assert_eq!(parse("  * nested").hang, 4);
        assert_eq!(parse("+ plus").block, Block::Bullet { bullet: 0 });
        assert_eq!(list_depth(0), 0);
        assert_eq!(list_depth(2), 1);
        assert_eq!(list_depth(5), 2);
        assert!(is_list_item("  - a") && is_list_item("3) b"));
        assert!(!is_list_item("# a") && !is_list_item("plain") && !is_list_item("-no"));
        let numbered = parse("12. twelfth");
        assert_eq!((numbered.block, numbered.hang), (Block::Numbered, 4));
        assert_eq!(parse("3) third").block, Block::Numbered);
        assert_eq!(runs("1. **b**")[2], run("b", "b", false));
        for plain in ["-not a list", "1.5 apples", "*italic*", "  text"] {
            assert_eq!(parse(plain).block, Block::Plain, "{plain:?}");
        }
    }

    #[test]
    fn runs_cover_the_whole_paragraph_in_order() {
        for text in ["- a **b _c_ d** e", "### x *y*", "1) ***z*** w", "plain"] {
            let p = parse(text);
            let mut at = 0;
            for r in &p.runs {
                assert_eq!(r.cols.start, at, "{text:?}");
                at = r.cols.end;
            }
            assert_eq!(at, text.chars().count(), "{text:?}");
        }
    }

    #[test]
    fn inline_runs_cover_only_their_columns() {
        let text = "| *a* | - b |";
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let runs = inline_runs(text, 2..5, bold);
        assert_eq!(runs.len(), 3);
        assert_eq!((runs[1].cols.clone(), runs[1].style.italic), (3..4, true));
        assert!(runs[1].style.bold);
        let plain = inline_runs(text, 8..11, Style::default());
        assert_eq!(plain.len(), 1, "no bullet in a cell");
        assert!(!plain[0].syntax);
    }

    #[test]
    fn tasks_are_list_items_with_a_checkbox() {
        let open = parse("- [ ] milk");
        assert_eq!(open.block, Block::Bullet { bullet: 0 });
        assert_eq!(
            open.check,
            Some(Check {
                col: 2,
                checked: false
            })
        );
        assert_eq!(open.hang, 6);
        assert_eq!(runs("- [ ] milk")[0], run("- [ ] ", "", true));
        let done = parse("  3. [X] eggs");
        assert_eq!(
            done.check,
            Some(Check {
                col: 5,
                checked: true
            })
        );
        assert_eq!(done.hang, 9);
        // At the end of the line, with no text yet.
        assert_eq!(parse("* [x]").hang, 5);
        // Not a box: no space after it, another letter, or no list.
        for text in ["- [ ]x", "- [y] a", "[ ] a", "# [ ] a"] {
            assert_eq!(parse(text).check, None, "{text}");
        }
    }
}
