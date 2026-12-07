//! Markdown pipe tables, kept aligned as they are edited.
//!
//! A table is a run of consecutive paragraphs that start with `|`; each
//! paragraph is one row. A row whose cells are all dashes (`|---|:--:|`)
//! separates the header from the body. Rows are stored aligned, like
//! org-mode tables: every cell is padded with spaces to its column's
//! width, so the markdown reads well in any plain-text editor too.
//!
//! The functions here work on row texts; [`crate::Page`] applies them as
//! the table is edited. Columns are counted in `char`s, like everywhere
//! else in the core.

use std::ops::Range;

/// The narrowest a column is laid out, so an empty cell has room to be
/// clicked and its separator is plainly a rule.
pub const MIN_WIDTH: usize = 3;

/// An empty row, to be padded to the table's columns by [`align`].
pub const EMPTY_ROW: &str = "|";

/// A separator row, to be padded to the table's columns by [`align`].
pub const SEPARATOR_ROW: &str = "|---|";

/// Whether `line` is a table row: it starts with a pipe.
pub fn is_row(line: &str) -> bool {
    line.starts_with('|')
}

/// The columns of the pipes that delimit `line`'s cells; `\|` is text.
pub fn pipes(line: &str) -> Vec<usize> {
    let mut pipes = Vec::new();
    let mut escaped = false;
    for (i, c) in line.chars().enumerate() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '|' => pipes.push(i),
            _ => {}
        }
    }
    pipes
}

/// One cell of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Everything between the cell's pipes.
    pub raw: Range<usize>,
    /// The cell's text, without the spaces around it.
    pub text: Range<usize>,
}

/// The cells of a row: one between each pair of pipes, and one after the
/// last pipe if text follows it (its closing pipe not typed yet). Empty
/// for a line that is not a row.
pub fn cells(line: &str) -> Vec<Cell> {
    let chars: Vec<char> = line.chars().collect();
    let pipes = pipes(line);
    if pipes.first() != Some(&0) {
        return Vec::new();
    }
    let mut cells: Vec<Cell> = pipes
        .windows(2)
        .map(|w| cell(&chars, w[0] + 1..w[1]))
        .collect();
    let last = pipes[pipes.len() - 1] + 1;
    if chars[last..].iter().any(|c| !c.is_whitespace()) {
        cells.push(cell(&chars, last..chars.len()));
    }
    cells
}

fn cell(chars: &[char], raw: Range<usize>) -> Cell {
    let slice = &chars[raw.clone()];
    let lead = slice.iter().take_while(|c| c.is_whitespace()).count();
    let trail = slice[lead..]
        .iter()
        .rev()
        .take_while(|c| c.is_whitespace())
        .count();
    // An empty cell's text sits after the space that pads its pipe.
    let text = if lead == slice.len() {
        let at = (raw.start + 1).min(raw.end);
        at..at
    } else {
        raw.start + lead..raw.end - trail
    };
    Cell { text, raw }
}

/// Whether `line` is a separator row: every cell is dashes, with an
/// optional colon at either end.
pub fn is_separator(line: &str) -> bool {
    let cells = cells(line);
    !cells.is_empty() && cells.iter().all(|c| is_rule(&char_slice(line, &c.text)))
}

fn is_rule(text: &str) -> bool {
    let text = text.strip_prefix(':').unwrap_or(text);
    let text = text.strip_suffix(':').unwrap_or(text);
    !text.is_empty() && text.chars().all(|c| c == '-')
}

/// Where a column of a row falls, by cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// Before the first pipe.
    Before,
    /// In cell `.0`, `.1` chars into its text.
    Cell(usize, usize),
    /// After the last pipe.
    After,
}

/// Where column `col` of a row with `cells` falls. A column on a pipe
/// belongs to the cell before it. Just after the last pipe of a row whose
/// last cell is empty is in that cell: a pipe typed at the end of a row
/// opens a cell to type in.
pub fn spot(cells: &[Cell], col: usize) -> Spot {
    if col == 0 {
        return Spot::Before;
    }
    if let Some(i) = cells
        .iter()
        .position(|c| c.raw.start <= col && col <= c.raw.end)
    {
        return Spot::Cell(i, col.saturating_sub(cells[i].text.start));
    }
    match cells.last() {
        Some(last) if last.text.is_empty() && col == last.raw.end + 1 => {
            Spot::Cell(cells.len() - 1, 0)
        }
        _ => Spot::After,
    }
}

/// A row taken apart.
struct Row {
    cells: Vec<String>,
    separator: bool,
}

impl Row {
    /// Parses `line`; the cell at `keep` keeps that many chars of its
    /// text, trailing spaces included, so a space just typed at the end
    /// of a cell stays.
    fn parse(line: &str, keep: Option<(usize, usize)>) -> Self {
        let cells = cells(line)
            .into_iter()
            .enumerate()
            .map(|(i, cell)| {
                let end = match keep {
                    Some((at, len)) if at == i => {
                        cell.text.end.max(cell.text.start + len).min(cell.raw.end)
                    }
                    _ => cell.text.end,
                };
                char_slice(line, &(cell.text.start..end))
            })
            .collect();
        Self {
            cells,
            separator: is_separator(line),
        }
    }

    fn format(&self, widths: &[usize]) -> String {
        let mut out = String::from("|");
        for (j, &width) in widths.iter().enumerate() {
            let text = self.cells.get(j).map_or("", String::as_str);
            if self.separator {
                let left = if text.starts_with(':') { ':' } else { '-' };
                let right = if text.len() > 1 && text.ends_with(':') {
                    ':'
                } else {
                    '-'
                };
                out.push(left);
                out.extend(std::iter::repeat_n('-', width));
                out.push(right);
            } else {
                out.push(' ');
                out.push_str(text);
                let pad = width - text.chars().count();
                out.extend(std::iter::repeat_n(' ', pad + 1));
            }
            out.push('|');
        }
        out
    }
}

/// Column widths: each the widest text in it, at least [`MIN_WIDTH`].
fn widths(rows: &[Row]) -> Vec<usize> {
    let lengths: Vec<Vec<Option<usize>>> = rows
        .iter()
        .filter(|r| !r.separator)
        .map(|r| r.cells.iter().map(|t| Some(t.chars().count())).collect())
        .collect();
    let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let mut widths = column_widths(&lengths, MIN_WIDTH);
    widths.resize(columns, MIN_WIDTH);
    widths
}

/// The width of each column of `rows`, given as the length of each cell
/// (`None` for a cell left empty): the longest in it, at least `min`.
/// Shared by tables and anything else laid out in columns.
pub fn column_widths(rows: &[Vec<Option<usize>>], min: usize) -> Vec<usize> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..columns)
        .map(|j| {
            rows.iter()
                .filter_map(|r| r.get(j).copied().flatten())
                .max()
                .unwrap_or(0)
                .max(min)
        })
        .collect()
}

/// The column cell `j`'s text starts at in an aligned row.
fn text_start(widths: &[usize], j: usize) -> usize {
    2 + widths[..j].iter().map(|w| w + 3).sum::<usize>()
}

/// `rows` aligned: every row gets the same cells, each padded to its
/// column's width. `cursor` (row index, column) is a cursor in one of the
/// rows; its new column is returned, in the same cell and as far into
/// its text. A table with no cells yet is returned as it is.
pub fn align(rows: &[&str], cursor: Option<(usize, usize)>) -> (Vec<String>, Option<usize>) {
    let spot = cursor.map(|(row, col)| {
        let cells = cells(rows[row]);
        // A row with no cells yet (just `|`) gets its first.
        let spot = match spot(&cells, col) {
            Spot::After if cells.is_empty() => Spot::Cell(0, 0),
            spot => spot,
        };
        (row, spot)
    });
    let parsed: Vec<Row> = rows
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let keep = match spot {
                Some((row, Spot::Cell(j, len))) if row == i => Some((j, len)),
                _ => None,
            };
            Row::parse(line, keep)
        })
        .collect();
    let widths = widths(&parsed);
    if widths.is_empty() {
        let col = cursor.map(|(_, col)| col);
        return (rows.iter().map(|r| r.to_string()).collect(), col);
    }
    let lines: Vec<String> = parsed.iter().map(|r| r.format(&widths)).collect();
    let col = spot.map(|(row, spot)| match spot {
        Spot::Before => 0,
        Spot::After => lines[row].chars().count(),
        Spot::Cell(j, into) => {
            let room = if parsed[row].separator {
                widths[j]
            } else {
                parsed[row].cells.get(j).map_or(0, |t| t.chars().count())
            };
            text_start(&widths, j) + into.min(room)
        }
    });
    (lines, col)
}

/// `rows` with an empty column inserted before column `at`, aligned.
pub fn insert_column(rows: &[&str], at: usize) -> Vec<String> {
    edit_columns(rows, |cells, separator| {
        let filler = if separator { "---" } else { "" };
        cells.insert(at.min(cells.len()), filler.to_owned());
    })
}

/// `rows` without column `at`, aligned.
pub fn remove_column(rows: &[&str], at: usize) -> Vec<String> {
    edit_columns(rows, |cells, _| {
        if at < cells.len() {
            cells.remove(at);
        }
    })
}

/// Applies `change` to every row's cells, padded to the same count first,
/// and aligns the result.
fn edit_columns(rows: &[&str], change: impl Fn(&mut Vec<String>, bool)) -> Vec<String> {
    let mut parsed: Vec<Row> = rows.iter().map(|r| Row::parse(r, None)).collect();
    let columns = widths(&parsed).len();
    for row in &mut parsed {
        let filler = if row.separator { "---" } else { "" };
        row.cells.resize(columns, filler.to_owned());
        change(&mut row.cells, row.separator);
    }
    let widths = widths(&parsed);
    parsed.iter().map(|r| r.format(&widths)).collect()
}

fn char_slice(text: &str, cols: &Range<usize>) -> String {
    text.chars()
        .skip(cols.start)
        .take(cols.end - cols.start)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aligned(rows: &[&str]) -> Vec<String> {
        align(rows, None).0
    }

    #[test]
    fn rows_start_with_a_pipe() {
        assert!(is_row("| a |"));
        assert!(is_row("|"));
        assert!(!is_row(" | a |"));
        assert!(!is_row("a | b"));
    }

    #[test]
    fn cells_lie_between_pipes_and_escaped_pipes_are_text() {
        let texts = |line: &str| -> Vec<String> {
            cells(line)
                .iter()
                .map(|c| char_slice(line, &c.text))
                .collect()
        };
        assert_eq!(texts("| a | bb |"), ["a", "bb"]);
        assert_eq!(texts("|a|b"), ["a", "b"], "an unclosed last cell counts");
        assert_eq!(texts("| a |  "), ["a"]);
        assert_eq!(texts(r"| a \| b | c |"), [r"a \| b", "c"]);
        assert_eq!(texts("|  |"), [""]);
        assert!(texts("|").is_empty());
    }

    #[test]
    fn separators_are_dashes_with_optional_colons() {
        assert!(is_separator("|---|:--|--:|:-:|"));
        assert!(is_separator("| --- |"));
        assert!(!is_separator("| --- | a |"));
        assert!(!is_separator("|   |"));
        assert!(!is_separator("|"));
    }

    #[test]
    fn align_pads_every_cell_to_its_column() {
        assert_eq!(
            aligned(&["|Name|Qty|", "|-|-|", "|Apple|3|", "|Pear|12|"]),
            [
                "| Name  | Qty |",
                "|-------|-----|",
                "| Apple | 3   |",
                "| Pear  | 12  |",
            ]
        );
    }

    #[test]
    fn align_gives_every_row_the_same_cells() {
        assert_eq!(
            aligned(&["| a |", "| b | c | d"]),
            ["| a   |     |     |", "| b   | c   | d   |"]
        );
        assert_eq!(
            aligned(&["| a | b |", "|"]),
            ["| a   | b   |", "|     |     |"]
        );
    }

    #[test]
    fn align_keeps_separator_colons() {
        assert_eq!(
            aligned(&["| left | mid | right |", "|:-|:-:|-:|"]),
            ["| left | mid | right |", "|:-----|:---:|------:|"]
        );
    }

    #[test]
    fn a_lone_pipe_with_other_rows_becomes_an_empty_row() {
        let (lines, col) = align(&["| a | b |", "|"], Some((1, 1)));
        assert_eq!(lines[1], "|     |     |");
        assert_eq!(col, Some(2));
    }

    #[test]
    fn a_table_without_cells_is_left_alone() {
        assert_eq!(align(&["|"], Some((0, 1))), (vec!["|".to_owned()], Some(1)));
    }

    #[test]
    fn the_cursor_stays_in_its_cell() {
        // Typing the last char of "Apple" widens its column.
        let (lines, col) = align(&["| Name | Qty |", "| Apple| 3 |"], Some((1, 7)));
        assert_eq!(lines, ["| Name  | Qty |", "| Apple | 3   |"]);
        assert_eq!(col, Some(7));
        // In the second cell, one char in.
        let (_, col) = align(&["| a | bc |"], Some((0, 7)));
        assert_eq!(col, Some(9));
        assert_eq!(align(&["| a |"], Some((0, 0))).1, Some(0), "before the row");
        assert_eq!(
            align(&["|a|b|"], Some((0, 4))).1,
            Some(9),
            "on the last pipe"
        );
        assert_eq!(align(&["|a|b|"], Some((0, 5))).1, Some(13), "after the row");
    }

    #[test]
    fn typing_a_row_from_scratch_closes_and_pads_it() {
        assert_eq!(
            align(&["|a"], Some((0, 2))),
            (vec!["| a   |".into()], Some(3))
        );
        // A pipe typed at the end opens a new cell: the cursor waits
        // after it until something is typed.
        assert_eq!(align(&["| a   ||"], Some((0, 8))).1, Some(8));
        assert_eq!(
            align(&["| a   |b"], Some((0, 8))),
            (vec!["| a   | b   |".into()], Some(9))
        );
    }

    #[test]
    fn a_space_typed_at_the_end_of_a_cell_stays_while_the_cursor_is_there() {
        let (lines, col) = align(&["| ab  |"], Some((0, 5)));
        assert_eq!((lines[0].as_str(), col), ("| ab  |", Some(5)));
        let (lines, col) = align(&["| ab   |"], Some((0, 6)));
        assert_eq!((lines[0].as_str(), col), ("| ab   |", Some(6)));
        assert_eq!(aligned(&["| ab    |"]), ["| ab  |"], "and goes later");
    }

    #[test]
    fn columns_are_inserted_and_removed_in_every_row() {
        let rows = ["| a | b |", "|---|---|", "| c |"];
        assert_eq!(
            insert_column(&rows, 1),
            [
                "| a   |     | b   |",
                "|-----|-----|-----|",
                "| c   |     |     |"
            ]
        );
        assert_eq!(remove_column(&rows, 0), ["| b   |", "|-----|", "|     |"]);
    }
}
